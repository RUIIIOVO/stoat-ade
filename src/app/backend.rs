//! The UI never waits on a Herdr RPC. Byte streams are serviced separately so
//! a remote handshake cannot stall typing or repainting other sessions.
use super::Kind;
use crate::layout::Axis;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::{
    collections::HashMap,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError},
    thread,
    time::{Duration, Instant},
};
use stoat_herdr::{Attachment, Client, Snapshot, Terminal};

pub struct Target {
    pub address: String,
    pub created_ms: u64,
    pub shell: bool,
    pub codex_thread: Option<String>,
    pub remote: Option<(String, String)>,
    pub kind: Kind,
}
impl Target {
    fn live(&self, client: &Client) -> Result<Terminal, String> {
        self.resolve(client.list()?)
    }
    fn resolve(&self, snapshot: Snapshot) -> Result<Terminal, String> {
        if let Some((name, address)) = &self.remote {
            if !self.address.starts_with(&format!("{name}/"))
                || !snapshot.machines.iter().any(|m| {
                    m.name == *name && m.state == "connected" && super::remote_matches(m, address)
                })
            {
                return Err("Remote host is offline or has changed".into());
            }
        } else if self.address.contains('/') {
            return Err("Invalid local terminal address".into());
        }
        snapshot
            .terminals
            .into_iter()
            .find(|t| t.address == self.address && t.created_ms == self.created_ms)
            .ok_or_else(|| "The terminal has closed or changed".to_owned())
    }
    fn confirm_agent(&self, t: &Terminal) -> Result<(), String> {
        if self.kind == Kind::Terminal
            || t.agent.as_deref().and_then(Kind::parse) != Some(self.kind)
        {
            return Err("The agent is no longer running in this terminal".into());
        }
        if let Some(history) = &t.codex_resume
            && self.codex_thread.as_ref() != Some(&history.id)
        {
            return Err("Codex switched conversations. Wait for the history tab to open.".into());
        }
        if t.status.as_ref().is_some_and(|s| {
            matches!(
                s.state.as_str(),
                "working" | "blocked" | "waiting" | "running"
            )
        }) {
            return Err("Agent is busy or waiting for approval".into());
        }
        Ok(())
    }
}
#[derive(Debug)]
pub struct Launch {
    pub host: u64,
    pub target: Option<String>,
    pub path: String,
    pub kind: Kind,
    pub space: Option<u64>,
    pub split: Option<(u64, Axis)>,
    pub cli: bool,
}
pub enum Request {
    Configure(u64, Target, String, String),
    RetryResume(Target),
    PreserveCodex {
        pane: u64,
        target: Target,
        resumed: String,
        previous: Option<String>,
        cwd: String,
    },
    Refresh,
    Visible(Vec<(String, u64)>),
    Discover(u64, Option<String>),
    Launch(Launch),
    Send {
        source: u64,
        recipient: Option<u64>,
        target: Target,
        expected_editor: Option<String>,
        text: String,
    },
    Interrupt(Target),
    Close(u64, Target, bool),
    Rename(Target, String),
    Attach(u64, Target, u16, u16),
    Connect(u64, String, String),
    Disconnect(String, String),
}
pub enum Input {
    Stop,
    Ready,
    Attach(u64, Attachment, u16, u16),
    Detach(u64),
    ResetAll,
    Write(u64, Vec<u8>),
    Resize(u64, u16, u16),
    Focus(Option<u64>),
}
pub enum Event {
    Choices(String, u64, stoat_link::Choices),
    Configured(u64),
    Submitted(u64, u64),
    Snapshot(Snapshot),
    Transcript(String, u64, Vec<crate::conversation::Entry>),
    Agents(u64, Vec<Kind>),
    Created(Launch, Box<Terminal>),
    CodexPreserved {
        pane: u64,
        live: Box<Terminal>,
        original: Box<Terminal>,
    },
    PreserveFailed(u64, String),
    Closed(u64),
    ConfirmClose(u64, bool),

    InvalidPath(String),
    Failed(String),
    Offline(String),
    Rejected(u64, Option<u64>, String, String),
    Attached(u64, u16, u16),
    Detached(u64),
    Output(u64, Vec<u8>),
}

#[derive(Clone)]
struct Sink {
    tx: SyncSender<Event>,
    ctx: egui::Context,
}
impl Sink {
    fn emit(&self, event: Event) {
        if self.tx.send(event).is_ok() {
            self.ctx.request_repaint()
        }
    }
}

pub struct Backend {
    requests: Sender<Request>,
    input: Sender<Input>,
    pub events: Receiver<Event>,
}
impl Drop for Backend {
    fn drop(&mut self) {
        let _ = self.input.send(Input::Stop);
    }
}
#[derive(Clone)]
struct Wake {
    input: Sender<Input>,
    pending: Arc<AtomicBool>,
}
impl Wake {
    fn notify(&self) {
        if !self.pending.swap(true, Ordering::AcqRel) {
            let _ = self.input.send(Input::Ready);
        }
    }
}
impl Backend {
    pub fn start(ctx: egui::Context) -> Self {
        let (requests, rx) = mpsc::channel();
        let (input, inputs) = mpsc::channel();
        let (tx, events) = mpsc::sync_channel(256);
        let sink = Sink { tx, ctx };
        let pump_sink = sink.clone();
        let wake = Wake {
            input: input.clone(),
            pending: Arc::new(AtomicBool::new(false)),
        };
        let pump_wake = wake.clone();
        thread::spawn(move || stream_pump(inputs, pump_sink, pump_wake));
        let attach = input.clone();
        thread::spawn(move || control(rx, attach, sink, wake));
        Self {
            requests,
            input,
            events,
        }
    }
    pub fn request(&self, r: Request) {
        let _ = self.requests.send(r);
    }
    pub fn input(&self, i: Input) {
        let _ = self.input.send(i);
    }
}

fn stream_pump(rx: Receiver<Input>, sink: Sink, wake: Wake) {
    let mut streams = HashMap::<u64, Attachment>::new();
    let mut focus = None;
    while let Ok(input) = rx.recv() {
        let result = match input {
            Input::Stop => return,
            Input::Ready => {
                wake.pending.store(false, Ordering::Release);
                Ok(())
            }
            Input::ResetAll => {
                streams.clear();
                Ok(())
            }
            Input::Attach(id, channel, cols, rows) => {
                let _ = channel.focus(focus == Some(id));
                streams.insert(id, channel);
                sink.emit(Event::Attached(id, cols, rows));
                Ok(())
            }
            Input::Detach(id) => {
                streams.remove(&id);
                Ok(())
            }
            Input::Write(id, data) => streams
                .get(&id)
                .ok_or_else(|| "Terminal is not attached".to_owned())
                .and_then(|a| a.write(&data)),
            Input::Resize(id, w, h) => streams.get(&id).map_or(Ok(()), |a| a.resize(w, h)),
            Input::Focus(id) => {
                if let Some(old) = focus.and_then(|k| streams.get(&k)) {
                    let _ = old.focus(false);
                }
                focus = id;
                if let Some(current) = id.and_then(|k| streams.get(&k)) {
                    let _ = current.focus(true);
                }
                Ok(())
            }
        };
        if let Err(e) = result {
            sink.emit(Event::Failed(e));
        }
        streams.retain(|id, channel| {
            let mut data = Vec::new();
            let mut closed = false;
            while data.len() < 128 * 1024 {
                match channel.output.try_recv() {
                    Ok(mut buf) => data.append(&mut buf),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        closed = true;
                        break;
                    }
                }
            }
            if data.len() >= 128 * 1024 {
                wake.notify();
            }
            if !data.is_empty() {
                sink.emit(Event::Output(*id, data));
            }
            if closed {
                sink.emit(Event::Detached(*id));
            }
            !closed
        });
    }
}

fn transcripts(rx: Receiver<Snapshot>, sink: Sink) {
    let mut reader = crate::transcripts::Transcripts::default();
    let mut current = Snapshot::default();
    loop {
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(snapshot) => current = snapshot,
            Err(RecvTimeoutError::Timeout) => {
                if current.terminals.is_empty() {
                    continue;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
        reader.update(&current, |address, entries| {
            if let Some(t) = current.terminals.iter().find(|t| t.address == address) {
                sink.emit(Event::Transcript(address, t.created_ms, entries));
            }
        });
    }
}

struct Message {
    client: Client,
    source: u64,
    recipient: Option<u64>,
    target: Target,
    expected_editor: Option<String>,
    text: String,
}

fn send_queue(rx: Receiver<Message>, sink: Sink) {
    for message in rx {
        let result = message.target.live(&message.client).and_then(|terminal| {
            message.target.confirm_agent(&terminal)?;
            // Shell-launched agents can return to an ordinary shell. Ask
            // Core to recheck their reported state at delivery time.
            message.client.send_message(
                &terminal,
                &message.text,
                message.target.shell,
                message.expected_editor.as_deref(),
            )
        });
        if let Err(e) = result {
            sink.emit(Event::Rejected(
                message.source,
                message.recipient,
                message.text,
                e,
            ));
        } else if message.expected_editor.is_some() {
            sink.emit(Event::Submitted(message.source, message.target.created_ms));
        }
    }
}

fn control(rx: Receiver<Request>, input: Sender<Input>, sink: Sink, wake: Wake) {
    let notifier: Arc<dyn Fn() + Send + Sync> = Arc::new(move || wake.notify());
    let (history_tx, history_rx) = mpsc::channel();
    let (messages, message_rx) = mpsc::channel();
    let history_sink = sink.clone();
    let send_sink = sink.clone();
    thread::spawn(move || transcripts(history_rx, history_sink));
    thread::spawn(move || send_queue(message_rx, send_sink));
    let mut visible = Vec::<(String, u64)>::new();
    let mut client = None;
    let mut subscription = None::<Receiver<()>>;
    let mut refresh = Instant::now();
    let mut last_query = Instant::now();
    let mut next_retry = Duration::from_secs(1);
    loop {
        if subscription.as_ref().is_some_and(|s| s.try_recv().is_ok()) {
            refresh = refresh.min(last_query + Duration::from_millis(150));
        }
        if Instant::now() >= refresh {
            let result = (|| -> Result<Snapshot, String> {
                if client.is_none() {
                    let connected = Client::connect()?;
                    subscription = connected.subscribe().ok();
                    client = Some(connected);
                }
                client.as_ref().unwrap().list()
            })();
            last_query = Instant::now();
            match result {
                Ok(snapshot) => {
                    let history = Snapshot {
                        terminals: snapshot
                            .terminals
                            .iter()
                            .filter(|t| {
                                t.agent.is_some()
                                    && t.labels.contains_key("stoat-log")
                                    && !t.address.contains('/')
                                    && visible.iter().any(|(address, created)| {
                                        t.address == *address && t.created_ms == *created
                                    })
                            })
                            .cloned()
                            .collect(),
                        machines: vec![],
                    };
                    sink.emit(Event::Snapshot(snapshot));
                    for t in &history.terminals {
                        let choices =
                            stoat_link::desktop::models::choices(client.as_ref().unwrap(), t);
                        sink.emit(Event::Choices(t.address.clone(), t.created_ms, choices));
                    }
                    let _ = history_tx.send(history);
                    refresh = last_query
                        + Duration::from_secs(if subscription.is_some() { 5 } else { 2 });
                    next_retry = Duration::from_secs(1);
                }
                Err(e) => {
                    client = None;
                    subscription = None;
                    let _ = input.send(Input::ResetAll);
                    let _ = history_tx.send(Snapshot::default());
                    sink.emit(Event::Offline(e));
                    refresh = last_query + next_retry;
                    next_retry = (next_retry * 2).min(Duration::from_secs(30));
                }
            }
        }
        let timeout = refresh
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(125));
        let request = match rx.recv_timeout(timeout) {
            Ok(r) => r,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => continue,
        };
        if let Request::Visible(ids) = request {
            visible = ids;
            if client.is_some() {
                refresh = Instant::now();
            }
            continue;
        }
        if matches!(request, Request::Refresh) {
            refresh = Instant::now();
            continue;
        }
        let Some(client) = client.as_ref() else {
            let reason = "Herdr is offline".to_owned();
            match request {
                Request::Send {
                    source,
                    recipient,
                    text,
                    ..
                } => sink.emit(Event::Rejected(source, recipient, text, reason)),
                Request::Configure(id, ..) => {
                    sink.emit(Event::Configured(id));
                    sink.emit(Event::Failed(reason));
                }
                Request::Attach(id, ..) => sink.emit(Event::Detached(id)),
                Request::PreserveCodex { pane, .. } => {
                    sink.emit(Event::PreserveFailed(pane, reason))
                }
                _ => sink.emit(Event::Failed(reason)),
            }
            continue;
        };
        let mut invalidate = true;
        let result = match request {
            Request::Refresh | Request::Visible(_) => Ok(()),
            Request::PreserveCodex {
                pane,
                target,
                resumed,
                previous,
                cwd,
            } => {
                let result = target.live(client).and_then(|live| {
                    if live.agent.as_deref() != Some("codex")
                        || live
                            .codex_resume
                            .as_ref()
                            .is_none_or(|history| history.id != resumed)
                        || previous.as_ref() == Some(&resumed)
                    {
                        return Err("Codex changed while restoring the conversation".to_owned());
                    }
                    let original = client.reopen_codex(
                        &cwd,
                        previous.as_deref(),
                        (live.cols.max(1), live.rows.max(1)),
                    )?;
                    Ok(Event::CodexPreserved {
                        pane,
                        live: Box::new(live),
                        original: Box::new(original),
                    })
                });
                sink.emit(result.unwrap_or_else(|e| Event::PreserveFailed(pane, e)));
                Ok(())
            }
            Request::RetryResume(target) => target
                .live(client)
                .and_then(|t| client.retry_stale_resume(&t)),
            Request::Configure(id, target, model, effort) => {
                let result = target.live(client).and_then(|t| {
                    target.confirm_agent(&t)?;
                    stoat_link::desktop::models::configure(client, &t, &model, &effort)
                });
                sink.emit(Event::Configured(id));
                result.map_err(|e| format!("configure: {e}"))
            }
            Request::Discover(host, target) => {
                invalidate = false;
                client
                    .agents(target.as_deref())
                    .inspect_err(|_| sink.emit(Event::Agents(host, vec![])))
                    .map(|list| {
                        sink.emit(Event::Agents(
                            host,
                            list.iter()
                                .filter_map(|s| Kind::parse(s))
                                .filter(|k| *k != Kind::Terminal)
                                .collect(),
                        ))
                    })
            }
            Request::Launch(spec) => {
                if spec.host == 0 && !std::path::Path::new(&spec.path).is_dir() {
                    sink.emit(Event::InvalidPath(spec.path));
                    continue;
                }
                let agent = (spec.kind != Kind::Terminal).then(|| spec.kind.icon());
                let cwd = (!spec.path.is_empty() && spec.path != "~").then_some(spec.path.as_str());
                client
                    .run(spec.target.as_deref(), cwd, agent, 96, 28)
                    .map(|t| sink.emit(Event::Created(spec, Box::new(t))))
            }
            Request::Send {
                source,
                recipient,
                target,
                expected_editor,
                text,
            } => {
                let _ = messages.send(Message {
                    client: client.clone(),
                    source,
                    recipient,
                    target,
                    expected_editor,
                    text,
                });
                Ok(())
            }
            Request::Rename(target, title) => target
                .live(client)
                .and_then(|_| client.label(&target.address, "title", &title)),
            Request::Close(id, target, confirm) => target.live(client).and_then(|t| {
                let draft = confirm
                    && t.agent.is_some()
                    && client.read(&t.address, 0).ok().is_some_and(|screen| {
                        t.editor(&screen)
                            .is_some_and(|v| v.draft.as_deref() != Some(""))
                    });
                if confirm && (t.has_active_task() || draft) {
                    sink.emit(Event::ConfirmClose(id, draft));
                    Ok(())
                } else {
                    client
                        .kill(&target.address)
                        .map(|()| sink.emit(Event::Closed(id)))
                }
            }),
            Request::Interrupt(target) => target
                .live(client)
                .and_then(|_| client.interrupt(&target.address)),
            Request::Attach(id, target, w, h) => {
                invalidate = false;
                match target
                    .live(client)
                    .and_then(|_| client.attach_with_waker(&target.address, w, h, notifier.clone()))
                {
                    Ok(channel) => {
                        let _ = input.send(Input::Attach(id, channel, w, h));
                        Ok(())
                    }
                    Err(e) => {
                        sink.emit(Event::Detached(id));
                        Err(e)
                    }
                }
            }
            Request::Connect(_id, name, target) => client.list().and_then(|s| {
                if let Some(existing) = s.machines.iter().find(|m| m.name == name) {
                    if !super::remote_matches(existing, &target) {
                        return Err("SSH target mismatch".into());
                    }
                    client.reconnect(&name)
                } else {
                    client
                        .add_machine(&target, Some(&name))
                        .and_then(|machine| {
                            if matches!(machine.state.as_str(), "connected" | "connecting") {
                                Ok(())
                            } else {
                                Err(machine.why.unwrap_or(machine.state))
                            }
                        })
                }
            }),
            Request::Disconnect(name, target) => client.list().and_then(|s| {
                if s.machines
                    .iter()
                    .any(|m| m.name == name && super::remote_matches(m, &target))
                {
                    client.remove_machine(&name)
                } else {
                    Ok(())
                }
            }),
        };
        if let Err(reason) = result {
            sink.emit(Event::Failed(reason));
        }
        if invalidate {
            refresh = Instant::now();
        }
    }
}
