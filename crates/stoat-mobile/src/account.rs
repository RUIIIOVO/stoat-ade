//! Authentication and credential storage are independent of terminal pairing.
//! Only a request number and operation cross the view boundary. Credentials
//! move as bytes on the serialized native worker, never as UI events.
use crate::model::{AccountView, VaultRequest};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};
use stoat_link::cloud::{Account, Error, LinkEvent, Login, LogoutJob, ProviderLink, SessionJob};
use zeroize::Zeroizing;

type Ticket = Zeroizing<String>;

enum Phase {
    Guest(&'static str),
    Load,
    Locked,
    Damaged,
    Browser(Login),
    Restore(Ticket, SessionJob),
    Offline(Ticket),
    Save(Arc<Account>),
    Signed(Arc<Account>, &'static str),
    Refresh(Arc<Account>, SessionJob),
    Linking(Arc<Account>, ProviderLink),
    // No cloud operations are permitted after sign-out starts. The account
    // is held only until we can call logout() after replacing the credential.
    Replace(Ticket, Option<Arc<Account>>),
    Revoke(Ticket, LogoutJob, bool),
    Pending(Ticket, bool),
    Clear(&'static str),
    ClearFailed(&'static str),
}

pub(super) struct Session {
    phase: Phase,
    serial: u64,
    marker: PathBuf,
    retry_at: Option<Instant>,
}

fn receive<T>(job: &Receiver<Result<T, Error>>) -> Option<Result<T, Error>> {
    match job.try_recv() {
        Ok(result) => Some(result),
        Err(TryRecvError::Disconnected) => Some(Err(Error::Offline)),
        Err(TryRecvError::Empty) => None,
    }
}

impl Session {
    pub fn new(dir: &Path) -> Self {
        Self {
            phase: Phase::Guest("guest"),
            serial: 0,
            marker: dir.join("account.logout-pending"),
            retry_at: None,
        }
    }

    fn set(&mut self, phase: Phase) {
        self.serial += 1;
        self.phase = phase;
    }

    // A native handle calls this once. A saved token must be checked by the
    // server before use, including after a crash, restore or background login.
    pub fn load(&mut self) {
        if self.serial == 0 {
            self.set(Phase::Load);
        }
    }

    pub fn account(&self) -> Option<&Arc<Account>> {
        match &self.phase {
            Phase::Save(a) | Phase::Signed(a, _) | Phase::Refresh(a, _) | Phase::Linking(a, _) => {
                Some(a)
            }
            _ => None,
        }
    }

    // Keep the saved baseline when offline or when a locked vault prevents
    // restoring this login. It is only usable after the server checks it.
    pub fn discard_sync_record(&self) -> bool {
        matches!(
            self.phase,
            Phase::Guest(_)
                | Phase::Replace(..)
                | Phase::Revoke(..)
                | Phase::Pending(..)
                | Phase::Clear(_)
                | Phase::ClearFailed(_)
        )
    }

    pub fn login(&self) -> Option<&Login> {
        match &self.phase {
            Phase::Browser(login) => Some(login),
            _ => None,
        }
    }

    pub fn view(&self, chinese: bool) -> AccountView {
        use Phase::*;
        let link = if let Linking(_, request) = &self.phase {
            Some(request)
        } else {
            None
        };
        let status = match &self.phase {
            Guest(status) | Signed(_, status) => status,
            Load | Restore(..) => "restoring",
            Offline(_) => "restore_offline",
            Locked => "locked",
            Damaged => "damaged",
            Browser(_) => "login",
            Save(_) => "saving",
            Refresh(..) => "refreshing",
            Linking(_, request) if request.cancelling() => "link_cancelling",
            Linking(_, request) if request.code().is_some() => "linking",
            Linking(..) => "link_start",
            Replace(..) | Revoke(..) => "signing_out",
            Pending(_, true) => "logout_pending",
            Pending(_, false) => "logout_unsaved",
            Clear(_) => "clearing",
            ClearFailed(_) => "clear_failed",
        };
        let profile = self.account().map(|a| a.profile());
        AccountView {
            status,
            message: message(status, chinese),
            can_login: matches!(self.phase, Guest(_)),
            can_retry: matches!(
                self.phase,
                Locked | Offline(_) | Pending(..) | ClearFailed(_) | Signed(_, "save_failed")
            ),
            can_logout: matches!(
                self.phase,
                Signed(..) | Offline(_) | Restore(..) | Refresh(..) | Linking(..)
            ),
            busy: matches!(
                self.phase,
                Load | Restore(..)
                    | Browser(_)
                    | Save(_)
                    | Refresh(..)
                    | Linking(..)
                    | Replace(..)
                    | Revoke(..)
                    | Clear(_)
            ),
            email_hint: profile.map(|p| p.email_hint.clone()).unwrap_or_default(),
            providers: profile.map(|p| p.providers.clone()).unwrap_or_default(),
            linkable: profile
                .filter(|_| matches!(self.phase, Signed(_, note) if note != "save_failed"))
                .map(|p| p.linkable.clone())
                .unwrap_or_default(),
            link_provider: link.map_or("", ProviderLink::provider),
            link_code: link
                .and_then(ProviderLink::code)
                .unwrap_or_default()
                .to_string(),
            email_enabled: profile.is_some_and(|p| p.email_enabled),
            expires_at: profile.map_or(0, |p| p.expires_at),
            retry: self.retry_at.is_some(),
        }
    }

    pub fn request(&self) -> Option<VaultRequest> {
        let op = match self.phase {
            Phase::Load => "load",
            Phase::Save(_) | Phase::Replace(..) => "store",
            Phase::Clear(_) => "clear",
            _ => return None,
        };
        Some(VaultRequest {
            id: self.serial,
            op,
        })
    }

    pub fn value(&self, id: u64) -> Option<Zeroizing<String>> {
        if id != self.serial {
            return None;
        }
        match &self.phase {
            Phase::Save(a) if a.is_active() => Some(a.credentials()),
            Phase::Replace(ticket, _) => Some(ticket.clone()),
            _ => None,
        }
    }

    fn schedule(&mut self, error: Error) {
        // Do not keep retrying throttled requests in the background.
        self.retry_at = (error == Error::Offline).then(|| Instant::now() + Duration::from_secs(60));
    }

    fn restore(&mut self, stored: &str) -> Phase {
        if stored.is_empty() {
            // The app may have exited during a sign-out with no saved ticket.
            // Do not silently claim that the server acknowledged it.
            return match fs::remove_file(&self.marker) {
                Ok(()) => Phase::Guest("unconfirmed"),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Phase::Guest("guest"),
                Err(_) => Phase::ClearFailed("unconfirmed"),
            };
        }
        if Account::is_logout_ticket(stored) {
            return Phase::Revoke(
                Zeroizing::new(stored.to_owned()),
                Account::retry_logout(stored),
                true,
            );
        }
        let Ok(ticket) = Account::logout_ticket_from_credentials(stored) else {
            return Phase::Damaged;
        };
        // An interrupted sign-out must never promote the old token back to
        // a signed-in account. The marker contains no identity or credential.
        match self.marker.try_exists() {
            Ok(true) => return Phase::Replace(ticket, None),
            Err(_) => return Phase::Locked,
            Ok(false) => {}
        }
        match Account::restore(stored) {
            Ok(job) => Phase::Restore(ticket, job),
            Err(Error::Code) => Phase::Clear("expired"),
            Err(error) => {
                self.schedule(error);
                Phase::Offline(ticket)
            }
        }
    }

    // Return whether a new login has completed its local save attempt. Startup
    // restoration itself never initiates a settings upload or download.
    pub fn complete(&mut self, id: u64, ok: bool, bytes: &[u8]) -> Option<bool> {
        if self.serial != id || self.request().is_none() {
            return None;
        }
        let mut logged_in = false;
        let next = match &self.phase {
            Phase::Load if !ok => Phase::Locked,
            Phase::Load => match std::str::from_utf8(bytes) {
                Ok(stored) => self.restore(stored),
                Err(_) => Phase::Damaged,
            },
            Phase::Save(a) if a.is_active() => {
                logged_in = true;
                Phase::Signed(a.clone(), if ok { "active" } else { "save_failed" })
            }
            Phase::Save(_) => Phase::Clear("expired"),
            Phase::Replace(ticket, account) => {
                let job = if let Some(a) = account {
                    a.logout()
                } else {
                    Account::retry_logout(ticket)
                };
                Phase::Revoke(ticket.clone(), job, ok)
            }
            Phase::Clear(cause) if ok => match fs::remove_file(&self.marker) {
                Ok(()) => Phase::Guest(cause),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Phase::Guest(cause),
                Err(_) => Phase::ClearFailed(cause),
            },
            Phase::Clear(cause) => Phase::ClearFailed(cause),
            _ => return None,
        };
        self.set(next);
        Some(logged_in)
    }

    pub fn command(&mut self, action: &str) -> bool {
        use Phase::*;
        if action == "cancel_link"
            && let Linking(_, link) = &mut self.phase
        {
            link.cancel();
            return true;
        }
        let next = match (&self.phase, action) {
            (Guest(_), "login") => match Login::begin() {
                Ok(request) => Browser(request),
                Err(e) => Guest(e.status()),
            },
            (Browser(_), "cancel_login" | "logout") => Guest("cancelled"),
            (Signed(account, "save_failed"), "retry_account") => Save(account.clone()),
            (Signed(account, note), "link_google" | "link_github") if *note != "save_failed" => {
                let provider = if action == "link_google" {
                    "google"
                } else {
                    "github"
                };
                match account.link(provider) {
                    Ok(link) => Linking(account.clone(), link),
                    Err(Error::Code) => Clear("expired"),
                    Err(Error::Conflict) => Signed(account.clone(), "link_conflict"),
                    Err(_) => Signed(account.clone(), "link_error"),
                }
            }
            (Signed(account, note), "refresh") if *note != "save_failed" => match account.refresh()
            {
                Ok(job) => Refresh(account.clone(), job),
                Err(Error::Code) => Clear("expired"),
                Err(_) => Signed(account.clone(), "refresh_failed"),
            },
            (Locked | Offline(_), "retry_account") => Load,
            (Locked | Damaged, "remove_account") => Clear("forgotten"),
            (ClearFailed(cause), "retry_account") => Clear(cause),
            (Pending(ticket, true), "retry_account") => {
                Revoke(ticket.clone(), Account::retry_logout(ticket), true)
            }
            (Pending(ticket, false), "retry_account") => Replace(ticket.clone(), None),
            (Signed(a, _) | Refresh(a, _) | Linking(a, _) | Save(a), "logout") => {
                Replace(a.logout_ticket(), Some(a.clone()))
            }
            (Offline(ticket) | Restore(ticket, _), "logout") => Replace(ticket.clone(), None),
            _ => return false,
        };
        if matches!(next, Replace(..)) {
            // Normally the OS vault's atomic replacement is sufficient. A
            // separate no-backup intent protects against a locked vault or
            // interruption between the tap and the native write.
            let _ = fs::File::create_new(&self.marker).and_then(|f| f.sync_all());
        }
        self.retry_at = None;
        self.set(next);
        true
    }

    pub fn expire(&mut self) {
        self.set(Phase::Clear("expired"));
    }

    pub fn poll(&mut self) -> bool {
        use Phase::*;
        if self.account().is_some_and(|a| !a.is_active()) {
            self.expire();
            return true;
        }
        if self.retry_at.is_some_and(|at| Instant::now() >= at) {
            self.retry_at = None;
            return self.command("retry_account");
        }
        let next = match &mut self.phase {
            Linking(account, link) => match link.poll() {
                Some(LinkEvent::Ready) => return true,
                Some(LinkEvent::Finished(Ok(updated)))
                    if account.profile().id == updated.profile().id && account.is_active() =>
                {
                    Signed(updated, "linked")
                }
                Some(LinkEvent::Finished(Err(Error::Code))) => Clear("expired"),
                Some(LinkEvent::Finished(Err(Error::Conflict))) => {
                    Signed(account.clone(), "link_conflict")
                }
                Some(LinkEvent::Finished(Err(Error::Missing))) => {
                    Signed(account.clone(), "link_ended")
                }
                Some(LinkEvent::Finished(_)) => Signed(account.clone(), "link_error"),
                None => return false,
            },
            Browser(login) => match login.poll() {
                Some(Ok(account)) => Save(account),
                Some(Err(e)) => Guest(e.status()),
                None => return false,
            },
            Restore(ticket, job) => match receive(job) {
                Some(Ok(account)) => Signed(account, "active"),
                Some(Err(Error::Code)) => Clear("expired"),
                Some(Err(e)) => {
                    let ticket = ticket.clone();
                    self.schedule(e);
                    Offline(ticket)
                }
                None => return false,
            },
            Refresh(account, job) => match receive(job) {
                Some(Ok(current)) if current.profile().id == account.profile().id => {
                    Signed(current, "refreshed")
                }
                Some(Ok(_)) | Some(Err(Error::Code)) => Clear("expired"),
                Some(Err(_)) => Signed(account.clone(), "refresh_failed"),
                None => return false,
            },
            Revoke(ticket, job, saved) => match receive(job) {
                Some(Ok(())) => Clear("signed_out"),
                Some(Err(error)) => {
                    let phase = Pending(ticket.clone(), *saved);
                    self.schedule(error);
                    phase
                }
                None => return false,
            },
            _ => return false,
        };
        self.set(next);
        true
    }
}

fn message(status: &str, chinese: bool) -> &'static str {
    let (zh, en) = match status {
        "guest" => (
            "登录后可在设备间同步配置。使用工作区和手机配对无需登录。",
            "Sign in to sync settings between devices. You can use the workspace and pair without an account.",
        ),
        "link_start" => ("正在获取绑定码…", "Requesting device code…"),
        "linking" => (
            "请在浏览器输入这 10 位绑定码，核对账号并验证原 Stoat 邮箱。请勿分享绑定码。",
            "Enter this 10-character code in your browser. Check the account and verify your original Stoat email. Do not share this code.",
        ),
        "link_cancelling" => ("正在取消绑定…", "Cancelling…"),
        "link_ended" => ("绑定已取消或已过期。", "Link cancelled or expired."),
        "link_conflict" => (
            "此登录方式已被使用，请刷新账号。已有账号不会合并。",
            "Sign-in method already in use. Refresh the account. Accounts are never merged.",
        ),
        "link_error" => (
            "无法确认绑定结果。请检查网络并刷新账号。",
            "Could not confirm the link. Check your connection and refresh the account.",
        ),
        "linked" => (
            "已添加登录方式。账号邮箱和设置保持不变。",
            "Sign-in method added. Your Stoat email and settings are unchanged.",
        ),
        "login" => (
            "请核对浏览器和此处的 8 位字符，再确认登录。",
            "Check that these 8 characters match your browser before signing in.",
        ),
        "cancelled" => ("已取消登录。", "Sign-in cancelled."),
        "expired" | "code" => (
            "登录已过期或已撤销，请重新登录。",
            "Sign-in expired or was revoked. Sign in again.",
        ),
        "offline" => (
            "登录服务暂时不可用，请稍后重试。",
            "Sign-in is unavailable. Try again later.",
        ),
        "limited" => (
            "请求过于频繁，请稍后重试。",
            "Too many attempts. Try again later.",
        ),
        "invalid" => (
            "无法验证登录结果，请重新登录。",
            "Could not verify sign-in. Try again.",
        ),
        "restoring" => ("正在恢复登录…", "Restoring account…"),
        "restore_offline" => (
            "暂时无法验证账号。登录信息已保留，可继续使用本机功能。",
            "Could not verify the account. Sign-in is saved and local features still work.",
        ),
        "locked" => (
            "无法读取账号凭据。请解锁设备后重试。",
            "Could not read sign-in. Unlock your device and retry.",
        ),
        "damaged" => (
            "本机登录记录无效。移除记录后可重新登录。",
            "The saved sign-in is invalid. Remove the record to sign in again.",
        ),
        "saving" => ("正在保存登录信息…", "Saving sign-in…"),
        "save_failed" => (
            "登录信息未能安全保存。退出应用后可能需要重新登录。",
            "Sign-in could not be saved securely. You may need to sign in again after closing the app.",
        ),
        "refreshing" => ("正在更新账号信息…", "Refreshing account…"),
        "refreshed" => ("账号信息已更新。", "Account refreshed."),
        "refresh_failed" => (
            "暂时无法更新账号信息，请稍后重试。",
            "Could not refresh the account. Try again later.",
        ),
        "signing_out" | "clearing" => ("正在清除登录信息…", "Clearing sign-in…"),
        "unconfirmed" => (
            "本机已无登录记录。上次退出是否在服务器生效尚未确认。",
            "No local sign-in remains. The last server sign-out could not be confirmed.",
        ),
        "logout_pending" => (
            "本机已退出，服务器尚未确认。请联网后重试。",
            "Signed out locally. Server confirmation is pending. Retry when online.",
        ),
        "logout_unsaved" => (
            "服务器尚未确认退出，本机也未能替换凭据。请解锁设备并重试。",
            "Server sign-out is pending and the local credential could not be replaced. Unlock your device and retry.",
        ),
        "clear_failed" => (
            "无法清除本机登录记录。请解锁设备后重试。",
            "Could not remove the saved sign-in. Unlock your device and retry.",
        ),
        "signed_out" => (
            "已退出登录。手机配对和本机设置已保留。",
            "Signed out. Pairing and local settings are unchanged.",
        ),
        "forgotten" => ("本机登录记录已移除。", "Saved sign-in removed."),
        _ => ("", ""),
    };
    if chinese { zh } else { en }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn interrupted_sign_out_never_restores_the_login_token() {
        let dir = tempfile::tempdir().unwrap();
        let token = "A".repeat(43);
        let stored = format!("stoat.login.v1:{token}:{}", "Q".repeat(43));
        let ticket = Account::logout_ticket_from_credentials(&stored).unwrap();
        let mut session = Session::new(dir.path());
        session.set(Phase::Offline(ticket.clone()));
        assert!(session.command("logout"));
        assert!(session.marker.exists());
        assert_eq!(fs::metadata(&session.marker).unwrap().len(), 0);
        drop(session);
        let mut next = Session::new(dir.path());
        next.load();
        let read = next.request().unwrap();
        assert_eq!(read.op, "load");
        next.complete(read.id, true, stored.as_bytes());
        let write = next.request().unwrap();
        assert_eq!(write.op, "store");
        let replacement = next.value(write.id).unwrap();
        assert!(Account::is_logout_ticket(&replacement));
        assert!(replacement == ticket);
        assert!(!replacement.contains(&token));
        assert!(next.value(read.id).is_none());
        assert!(next.complete(read.id, true, b"").is_none());
        assert!(!next.command("login"));
    }

    #[test]
    fn restore_preserves_offline_credentials_and_clears_expired_ones() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(dir.path());
        for error in [Error::Offline, Error::Limited, Error::Code] {
            let (tx, job) = channel();
            session.set(Phase::Restore(Zeroizing::default(), job));
            tx.send(Err(error)).unwrap();
            assert!(session.poll());
            assert!(session.account().is_none());
            if error == Error::Code {
                let request = session.request().unwrap();
                assert_eq!(request.op, "clear");
                session.complete(request.id, true, b"");
                assert_eq!(session.view(true).status, "expired");
                assert!(session.view(true).can_login);
            } else {
                assert!(session.request().is_none());
                let view = session.view(false);
                assert!(view.can_retry && view.can_logout && !view.can_login);
                assert_eq!(view.retry, error == Error::Offline);
                assert!(session.command("retry_account"));
                assert_eq!(session.request().unwrap().op, "load");
            }
        }
    }

    #[test]
    fn interrupted_removal_without_ticket_reports_uncertainty() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(dir.path());
        fs::File::create_new(&session.marker).unwrap();
        session.load();
        session.complete(session.request().unwrap().id, true, b"");
        assert_eq!(session.view(false).status, "unconfirmed");
        assert!(session.view(true).can_login);
        assert!(!session.marker.exists());
    }

    #[test]
    fn deleting_the_ticket_requires_server_confirmation() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(dir.path());
        let (tx, job) = channel();
        session.set(Phase::Revoke(Zeroizing::new("ticket".into()), job, true));
        tx.send(Err(Error::Offline)).unwrap();
        assert!(session.poll());
        assert!(session.request().is_none());
        assert!(!session.command("login"));
        assert_eq!(session.view(true).status, "logout_pending");
        let (tx, job) = channel();
        session.set(Phase::Revoke(Zeroizing::new("ticket".into()), job, true));
        tx.send(Ok(())).unwrap();
        assert!(session.poll());
        let id = session.request().unwrap().id;
        session.complete(id, false, b"");
        assert_eq!(session.view(false).status, "clear_failed");
        assert!(session.command("retry_account"));
        let retry = session.request().unwrap();
        assert_eq!(retry.op, "clear");
        session.complete(retry.id, true, b"");
        assert_eq!(session.view(false).status, "signed_out");
    }
}
