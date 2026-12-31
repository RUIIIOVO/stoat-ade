//! Desktop adapter. Credential prompts, discovery and network startup stay off
//! the render thread. Opening the settings page never starts a listener.
use crate::{conversation, transcripts::Transcripts};
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
pub use stoat_link::desktop::{AccessMode, Device, View};
use stoat_link::{
    Entry,
    desktop::{History, Server},
};

enum Command {
    Load,
    StartCustom(zeroize::Zeroizing<String>),
    ClearRelay,
    Start(bool),
    Stop,
    Invite,
    Cancel,
    Decide(String, bool),
    Revoke(String),
    Refresh,
    Clear,
    Quit,
}

struct CachedHost {
    id: u64,
    address: String,
    port: u16,
    name: String,
    agent: Option<crate::app::Kind>,
    available: Vec<crate::app::Kind>,
}

// The server may hold a keychain or endpoint lock. Rendering uses only this
// short-lived snapshot lock, even when refreshing live path observations.
#[derive(Default)]
struct Snapshot {
    view: View,
    pending: usize,
    sampled: Option<Instant>,
}

impl Snapshot {
    fn update(&mut self, mut view: View, command: bool) {
        if command {
            self.pending -= 1;
        }
        view.busy = self.pending != 0;
        self.view = view;
        self.sampled = Some(Instant::now());
    }

    fn wants_refresh(&mut self, now: Instant) -> bool {
        if self.view.busy
            || !self.view.enabled
            || !self.view.devices.iter().any(|device| device.online)
            || self
                .sampled
                .is_some_and(|at| now.duration_since(at) < Duration::from_secs(2))
        {
            return false;
        }
        self.sampled = Some(now);
        true
    }
}

pub struct Phone {
    pub(crate) form: crate::settings::RelayForm,
    server: Arc<Server>,
    hosts: Mutex<Vec<CachedHost>>,
    ui: Arc<Mutex<Snapshot>>,
    tx: mpsc::Sender<Command>,
}

pub(crate) fn history() -> History {
    let mut reader = Transcripts::default();
    let mut active = None;
    Box::new(move |terminal, incremental| {
        let key = (terminal.address.clone(), terminal.created_ms);
        let switched = active.as_ref() != Some(&key);
        if switched {
            active = Some(key);
            reader = Transcripts::default();
        }
        let snapshot = stoat_herdr::Snapshot {
            terminals: vec![terminal.clone()],
            ..Default::default()
        };
        let mut update = None;
        reader.update(&snapshot, |_, entries, _| update = Some(entries));
        if update.is_none() && (!incremental || switched) {
            update = Some(reader.entries(&terminal.address));
        }
        update.map(|entries| {
            entries
                .into_iter()
                .map(|entry| match entry {
                    conversation::Entry::Image(_) => Entry::Tool {
                        command: "Image".into(),
                        output: String::new(),
                    },
                    conversation::Entry::Agent { name, details, .. } => Entry::Tool {
                        command: name,
                        output: details,
                    },
                    conversation::Entry::User(s) => Entry::User(s.text),
                    conversation::Entry::Thinking(s) => Entry::Thinking(s),
                    conversation::Entry::Reply(s) => Entry::Reply(s.text),
                    conversation::Entry::Tool { command, output } => {
                        Entry::Tool { command, output }
                    }
                    conversation::Entry::File { path, diff } => Entry::File { path, diff },
                })
                .collect()
        })
    })
}

impl Phone {
    pub fn new(ctx: egui::Context) -> Self {
        let ui = Arc::new(Mutex::new(Snapshot::default()));
        let state = ui.clone();
        let (tx, rx) = mpsc::channel();
        let notify = tx.clone();
        let isolated = std::env::var("STOAT_LINK_LOOPBACK").as_deref() == Ok("1");
        let server = Arc::new(Server::new(
            isolated,
            move || {
                let _ = notify.send(Command::Refresh);
            },
            history,
        ));
        let server_handle = server.clone();
        std::thread::spawn(move || {
            let mut countdown = false;
            let mut error = None;
            let mut failed_start = None;
            loop {
                let command = if countdown {
                    match rx.recv_timeout(Duration::from_secs(1)) {
                        Ok(cmd) => cmd,
                        Err(mpsc::RecvTimeoutError::Timeout) => Command::Refresh,
                        Err(_) => break,
                    }
                } else if let Ok(cmd) = rx.recv() {
                    cmd
                } else {
                    break;
                };
                // A transport notification must not mark a start/stop or
                // revocation complete before its command has actually run.
                let requested = !matches!(command, Command::Refresh);
                let starting = match &command {
                    Command::Start(false) => Some(AccessMode::Local),
                    Command::Start(true) => Some(AccessMode::Internet),
                    Command::StartCustom(_) => Some(AccessMode::Private),
                    _ => None,
                };
                if !matches!(command, Command::Refresh | Command::Cancel) {
                    failed_start = None;
                    error = None;
                }
                let result = match command {
                    Command::Refresh => Ok(()),
                    Command::Clear => Ok(()),
                    Command::Load => server.load_devices(),
                    Command::ClearRelay => server.clear_relay(),
                    Command::StartCustom(config) => stoat_link::check_relay_config(&config)
                        .and_then(|_| server.stop())
                        .and_then(|_| server.set_relay(&config))
                        .and_then(|_| server.start_custom()),
                    Command::Start(relay) => server.start(relay),
                    Command::Stop => server.stop(),
                    Command::Invite => server.invite(),
                    Command::Cancel => {
                        server.cancel();
                        Ok(())
                    }
                    Command::Decide(id, true) => server.approve(&id),
                    Command::Decide(id, false) => server.reject(&id),
                    Command::Revoke(id) => server.revoke(&id),
                    Command::Quit => break,
                };
                if let Err(reason) = result {
                    failed_start = starting;
                    error = Some(reason);
                }
                let mut view = server.view();
                countdown = view.expires_in > 0;
                view.error = error.clone();
                view.failed_start = failed_start;
                state.lock().unwrap().update(view, requested);
                ctx.request_repaint();
            }
        });
        Self {
            ui,
            form: Default::default(),
            tx,
            server: server_handle,
            hosts: Mutex::default(),
        }
    }
    pub fn sync<'a>(
        &self,
        state: &crate::app::State,
        available: impl Fn(u64) -> &'a [crate::app::Kind],
    ) {
        let mut hosts = self.hosts.lock().unwrap();
        if hosts.len() == state.settings.hosts.len()
            && hosts.iter().zip(&state.settings.hosts).all(|(a, b)| {
                a.id == b.id
                    && a.port == b.port
                    && a.name == b.name
                    && a.address == b.address
                    && a.agent == b.agent
                    && a.available.as_slice() == available(b.id)
            })
        {
            return;
        }
        *hosts = state
            .settings
            .hosts
            .iter()
            .map(|h| CachedHost {
                id: h.id,
                address: h.address.clone(),
                port: h.port,
                name: h.name.clone(),
                agent: h.agent,
                available: available(h.id).to_vec(),
            })
            .collect();
        self.server.set_hosts(
            hosts
                .iter()
                .map(|h| {
                    let target = if h.port == 22 {
                        h.address.clone()
                    } else {
                        format!("{}:{}", h.address, h.port)
                    };
                    let name = if h.id == 0 {
                        String::new()
                    } else {
                        format!("stoat-{}", h.id)
                    };
                    let label = if h.id == 0 || h.name == h.address || h.name == target {
                        String::new()
                    } else {
                        h.name.clone()
                    };
                    let metadata = stoat_link::Host {
                        name: name.clone(),
                        label,
                        online: false,
                        default_agent: h.agent.map(|k| k.icon().to_owned()),
                        agents: h.available.iter().map(|a| a.icon().to_owned()).collect(),
                    };
                    (name, stoat_link::desktop::HostBinding { target, metadata })
                })
                .collect(),
        );
    }
    pub fn view(&self) -> View {
        self.ui.lock().unwrap().view.clone()
    }

    /// Read existing QUIC counters only while the user is looking at the
    /// device list. The normal desktop repaint cadence supplies the clock.
    pub fn settings_view(&self, ctx: &egui::Context) -> View {
        let visible = ctx.input(|i| i.focused && !i.viewport().minimized.unwrap_or(false));
        let mut ui = self.ui.lock().unwrap();
        if visible && ui.wants_refresh(Instant::now()) {
            let _ = self.tx.send(Command::Refresh);
        }
        ui.view.clone()
    }

    fn send(&self, cmd: Command) {
        let mut ui = self.ui.lock().unwrap();
        if self.tx.send(cmd).is_ok() {
            ui.pending += 1;
            ui.view.busy = true;
        } else {
            ui.pending = 0;
            ui.view.busy = false;
            ui.view.error = Some("Mobile access unavailable".into());
        }
    }
    pub fn clear_relay(&mut self) {
        self.form = Default::default();
        self.send(Command::ClearRelay);
    }
    pub fn start_custom(&self, config: zeroize::Zeroizing<String>) {
        self.send(Command::StartCustom(config));
    }
    pub fn load_devices(&self) {
        self.send(Command::Load);
    }
    pub fn start(&self, relay: bool) {
        self.send(Command::Start(relay));
    }
    pub fn stop(&self) {
        self.send(Command::Stop);
    }
    pub fn invite(&self) {
        self.send(Command::Invite);
    }
    pub fn cancel(&self) {
        self.send(Command::Cancel);
    }
    pub fn approve(&self, id: &str) {
        self.send(Command::Decide(id.into(), true));
    }
    pub fn reject(&self, id: &str) {
        self.send(Command::Decide(id.into(), false));
    }
    pub fn revoke(&self, id: &str) {
        self.send(Command::Revoke(id.into()));
    }
    pub fn clear_error(&self) {
        self.send(Command::Clear);
    }
}
impl Drop for Phone {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Quit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transport_update_does_not_complete_a_queued_command() {
        let mut ui = Snapshot {
            pending: 2,
            ..Default::default()
        };
        ui.update(View::default(), false);
        assert!(ui.view.busy);
        ui.update(View::default(), true);
        assert!(ui.view.busy);
        ui.update(View::default(), true);
        assert!(!ui.view.busy);
    }

    #[test]
    fn only_sample_counters_for_active_devices_at_most_once_per_interval() {
        let mut ui = Snapshot::default();
        let now = Instant::now();
        assert!(!ui.wants_refresh(now));
        ui.view.enabled = true;
        ui.view.devices.push(Device::default());
        assert!(!ui.wants_refresh(now));
        ui.view.devices[0].online = true;
        assert!(ui.wants_refresh(now));
        assert!(!ui.wants_refresh(now + Duration::from_millis(1999)));
        assert!(ui.wants_refresh(now + Duration::from_secs(2)));
        ui.view.busy = true;
        assert!(!ui.wants_refresh(now + Duration::from_secs(4)));
        ui.view.busy = false;
        ui.view.enabled = false;
        assert!(!ui.wants_refresh(now + Duration::from_secs(8)));
    }
    #[cfg(unix)]
    #[test]
    #[ignore = "requires an isolated temporary HOME with a regular file blocking .stoat/locks"]
    fn unavailable_credentials_leave_listener_off_and_report_error() {
        let home = std::env::home_dir().unwrap();
        assert!(
            home.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("stoat-vault-test-")
        );
        assert!(home.join(".stoat/locks").is_file());
        assert_ne!(std::env::var("STOAT_LINK_LOOPBACK").as_deref(), Ok("1"));
        let phone = Phone::new(egui::Context::default());
        let wait = || {
            let deadline = Instant::now() + Duration::from_secs(5);
            while phone.view().busy {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(20));
            }
            let view = phone.view();
            assert!(!view.enabled);
            assert!(view.code.is_none());
            assert!(view.devices.is_empty());
            assert_eq!(
                view.error.as_deref(),
                Some("Cannot access Stoat device files")
            );
        };
        phone.load_devices();
        wait();
        phone.start(false);
        wait();
    }
}
