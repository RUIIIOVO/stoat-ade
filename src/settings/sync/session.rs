//! Desktop account lifecycle. Native credential prompts and network waits
//! run off the event loop. Only one operation can use the vault at a time.
use super::vault::{Record, Vault};
use egui::Context;
use std::{
    path::Path,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use stoat_link::cloud::{Account, Error, LinkEvent, Login, ProviderLink};
use zeroize::Zeroizing;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Persistence {
    Temporary,
    Remembered,
    SaveFailed,
}

pub(super) enum State {
    Guest,
    Browser(Login),
    Ready(Arc<Account>, Persistence),
    Locked,
    InvalidRecord,
    Unverified(Zeroizing<String>, Error),
    PendingLogout {
        ticket: Zeroizing<String>,
        saved: bool,
        durable: bool,
        error: Error,
    },
    Cleanup,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Task {
    Restore,
    Refresh,
    Save,
    Logout,
    Erase,
}

#[derive(Clone, Copy)]
pub(super) enum Notice {
    Refreshed,
    Linked,
}

pub(super) struct Session {
    pub state: State,
    pub remember: bool,
    pub link: Option<ProviderLink>,
    pub notice: Option<Result<Notice, Error>>,
    store: Option<Vault>,
    work: Option<(Task, mpsc::Receiver<Result<State, Error>>)>,
    retry_at: Option<Instant>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            state: State::Guest,
            remember: true,
            link: None,
            notice: None,
            store: None,
            work: None,
            retry_at: None,
        }
    }
}

impl Session {
    pub fn init(&mut self, path: &Path) {
        self.store = Some(Vault::for_workspace(path));
        self.restore(false);
    }
    pub fn account(&self) -> Option<&Arc<Account>> {
        match &self.state {
            State::Ready(account, _) if account.is_active() => Some(account),
            _ => None,
        }
    }
    pub fn task(&self) -> Option<Task> {
        self.work.as_ref().map(|(task, _)| *task)
    }

    fn run(
        &mut self,
        task: Task,
        background: impl FnOnce(Vault) -> Result<State, Error> + Send + 'static,
    ) {
        if self.work.is_some() {
            return;
        }
        let Some(vault) = self.store.clone() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.notice = None;
        self.retry_at = None;
        let job = std::thread::Builder::new()
            .name("account".into())
            .spawn(move || {
                let _ = tx.send(background(vault));
            });
        if job.is_ok() {
            self.work = Some((task, rx));
            if task != Task::Refresh && task != Task::Save {
                self.state = State::Guest;
            }
        } else {
            self.notice = Some(Err(Error::Offline));
        }
    }

    pub fn restore(&mut self, explicit: bool) {
        self.run(Task::Restore, move |vault| {
            Ok(match vault.read(explicit) {
                Record::Empty => State::Guest,
                Record::Locked => State::Locked,
                Record::Invalid => State::InvalidRecord,
                Record::Ticket(ticket) => revoke(&vault, ticket, true, None),
                Record::Credential(credential) => {
                    let job = Account::restore(&credential);
                    match job.and_then(|rx| rx.recv().unwrap_or(Err(Error::Offline))) {
                        Ok(user) => State::Ready(user, Persistence::Remembered),
                        Err(Error::Code) if vault.erase() => return Err(Error::Code),
                        Err(Error::Code) => State::Cleanup,
                        Err(error) => {
                            // Keep the live credential only in the OS store when offline.
                            let ticket = Account::logout_ticket_from_credentials(&credential)?;
                            State::Unverified(ticket, error)
                        }
                    }
                }
            })
        })
    }
    pub fn begin(&mut self, ctx: &Context) {
        self.notice = None;
        match Login::begin() {
            Ok(login) => {
                open_browser(ctx, &login.url);
                self.state = State::Browser(login);
            }
            Err(error) => self.notice = Some(Err(error)),
        }
    }
    pub fn cancel(&mut self) {
        if matches!(self.state, State::Browser(_)) {
            self.state = State::Guest;
        }
    }
    pub fn save(&mut self) {
        let Some(account) = self.account().cloned() else {
            return;
        };
        self.run(Task::Save, move |vault| {
            let persistence = if vault.save(&account.credentials()) {
                Persistence::Remembered
            } else {
                Persistence::SaveFailed
            };
            Ok(State::Ready(account, persistence))
        });
    }
    pub fn refresh(&mut self) {
        let State::Ready(account, mode) = &self.state else {
            return;
        };
        let (account, mode) = (account.clone(), *mode);
        self.run(Task::Refresh, move |_| {
            let updated = account.refresh()?.recv().map_err(|_| Error::Offline)??;
            if updated.profile().id != account.profile().id {
                return Err(Error::Invalid);
            }
            Ok(State::Ready(updated, mode))
        });
    }
    pub fn link_provider(&mut self, provider: &str) {
        if self.work.is_some() || self.link.is_some() {
            return;
        }
        let Some(account) = self.account() else {
            return;
        };
        match account.link(provider) {
            Ok(link) => {
                self.link = Some(link);
                self.notice = None;
            }
            Err(error) => self.notice = Some(Err(error)),
        }
    }

    pub fn logout(&mut self) {
        self.link = None;
        match &self.state {
            State::Ready(account, mode) => {
                let (user, saved) = (account.clone(), *mode == Persistence::Remembered);
                self.run(Task::Logout, move |vault| {
                    Ok(revoke(&vault, user.logout_ticket(), saved, Some(user)))
                });
            }
            State::Unverified(ticket, _) => {
                let ticket = ticket.clone();
                self.run(Task::Logout, move |vault| {
                    Ok(revoke(&vault, ticket, true, None))
                });
            }
            State::PendingLogout {
                ticket,
                saved,
                durable,
                ..
            } => {
                let (ticket, saved, durable) = (ticket.clone(), *saved, *durable);
                self.run(Task::Logout, move |vault| {
                    if saved && !durable {
                        return Ok(revoke(&vault, ticket, true, None));
                    }
                    let job = Account::retry_logout(&ticket);
                    Ok(finish_logout(&vault, ticket, saved, durable, job))
                });
            }
            State::Cleanup | State::InvalidRecord => {
                self.run(Task::Erase, |vault| Ok(erase(&vault)))
            }
            _ => {}
        }
    }

    fn expired(&mut self) {
        self.link = None;
        let saved = matches!(self.state, State::Ready(_, Persistence::Remembered));
        self.state = State::Guest;
        if saved {
            self.run(Task::Erase, |vault| Ok(erase(&vault)));
        }
        self.notice = Some(Err(Error::Code));
    }
    /// Return true on a fresh sign-in. Only the sync engine can schedule
    /// preference downloads. A silent restore never opens a browser.
    pub fn poll(&mut self, ctx: &Context) -> bool {
        if let Some((task, rx)) = &self.work {
            match rx.try_recv() {
                Ok(Ok(state)) => {
                    if *task == Task::Refresh {
                        self.notice = Some(Ok(Notice::Refreshed));
                    }
                    // Never retry a rejected OS prompt in the background.
                    if matches!(&state, State::PendingLogout { error: Error::Offline, saved, durable, .. } if !saved || *durable)
                    {
                        self.retry_at = Some(Instant::now() + Duration::from_secs(60));
                    }
                    self.state = state;
                }
                Ok(Err(e)) => self.notice = Some(Err(e)),
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(180));
                    return false;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.state = State::Locked,
            }
            self.work = None;
        }
        if let Some(link) = &mut self.link {
            if let Some(LinkEvent::Finished(result)) = link.poll() {
                self.link = None;
                if let State::Ready(current, _) = &mut self.state {
                    self.notice = Some(match result {
                        Ok(updated)
                            if updated.profile().id == current.profile().id
                                && current.is_active() =>
                        {
                            *current = updated;
                            Ok(Notice::Linked)
                        }
                        Ok(_) => Err(Error::Invalid),
                        Err(error) => Err(error),
                    });
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(350));
            }
        }
        match &self.state {
            State::Browser(login) => match login.poll() {
                Some(Ok(account)) => {
                    self.state = State::Ready(account, Persistence::Temporary);
                    if self.remember {
                        self.save();
                    }
                    return true;
                }
                Some(Err(error)) => {
                    self.state = State::Guest;
                    self.notice = Some(Err(error));
                }
                None => ctx.request_repaint_after(Duration::from_millis(250)),
            },
            State::Ready(user, _) if !user.is_active() => self.expired(),
            State::PendingLogout { .. }
                if self.retry_at.is_some_and(|t| t <= Instant::now())
                    && ctx.input(|i| i.focused && !i.viewport().minimized.unwrap_or(false)) =>
            {
                self.logout()
            }
            _ => {}
        }
        false
    }
}

pub(super) fn open_browser(ctx: &Context, url: &str) {
    // eframe enables egui-winit/links on native targets. Avoid a Hyperlink
    // widget here: no exposing the query in a hover label or copy menu.
    ctx.open_url(egui::OpenUrl::new_tab(url));
}

fn erase(vault: &Vault) -> State {
    if vault.erase() {
        State::Guest
    } else {
        State::Cleanup
    }
}
fn revoke(
    vault: &Vault,
    ticket: Zeroizing<String>,
    saved: bool,
    account: Option<Arc<Account>>,
) -> State {
    let durable = saved && vault.replace_with_ticket(&ticket);
    let job = match account {
        Some(account) => account.logout(),
        None => Account::retry_logout(&ticket),
    };
    finish_logout(vault, ticket, saved, durable, job)
}
fn finish_logout(
    vault: &Vault,
    ticket: Zeroizing<String>,
    saved: bool,
    durable: bool,
    job: stoat_link::cloud::LogoutJob,
) -> State {
    match job.recv().unwrap_or(Err(Error::Offline)) {
        Ok(()) if saved => erase(vault),
        Ok(()) => State::Guest,
        Err(error) => State::PendingLogout {
            ticket,
            saved,
            durable,
            error,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_signout_keeps_only_a_delete_ticket_until_success() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::for_workspace(&dir.path().join("workspace.json"));
        let cred = format!("stoat.login.v1:{}:{}", "A".repeat(43), "Q".repeat(43));
        let ticket = Account::logout_ticket_from_credentials(&cred).unwrap();
        assert!(vault.save(&cred));
        assert!(vault.replace_with_ticket(&ticket));
        let (tx, rx) = mpsc::channel();
        tx.send(Err(Error::Offline)).unwrap();
        assert!(matches!(
            finish_logout(&vault, ticket, true, true, rx),
            State::PendingLogout { durable: true, .. }
        ));
        let Record::Ticket(retry) = vault.read(false) else {
            panic!("expected pending sign-out")
        };
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(())).unwrap();
        assert!(matches!(
            finish_logout(&vault, retry, true, true, rx),
            State::Guest
        ));
        assert!(matches!(vault.read(false), Record::Empty));
    }

    #[test]
    fn restore_is_silent_and_login_uses_an_external_browser_command() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let mut session = Session::default();
        session.init(&dir.path().join("workspace.json"));
        let deadline = Instant::now() + Duration::from_secs(3);
        while session.task().is_some() {
            assert!(Instant::now() < deadline);
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                assert!(!session.poll(ctx));
            });
            assert!(
                !out.platform_output
                    .commands
                    .iter()
                    .any(|c| matches!(c, egui::OutputCommand::OpenUrl(_)))
            );
            std::thread::yield_now();
        }
        assert!(matches!(session.state, State::Guest));
        let url = "https://example.org/login";
        let out = ctx.run(egui::RawInput::default(), |ctx| open_browser(ctx, url));
        assert!(
            matches!(out.platform_output.commands.as_slice(),[egui::OutputCommand::OpenUrl(request)] if request.url==url && request.new_tab)
        );
    }
}
