//! Explicit sync jobs run independently of the paired terminal connection.
use super::{Mobile, model::Preferences};
use stoat_link::{
    cloud::{self, Action, Job, start},
    preferences::Preferences as Shared,
};
use zeroize::Zeroizing;

#[derive(Default)]
pub(super) struct Sync {
    remote_keys: stoat_link::preferences::Shortcuts,
    job: Option<Job>,
    preview: Option<(Shared, Option<u64>)>,
}
impl Preferences {
    fn shared(&self) -> Shared {
        Shared {
            version: 1,
            shortcuts: Default::default(),
            language: self.language.clone(),
            theme: self.theme.clone(),
            chat_size: self.chat_size,
            terminal_size: self.terminal_size,
            line_height: self.line_height,
            cursor: self.cursor.clone(),
            ligatures: self.ligatures,
            start_terminal: self.start_terminal,
        }
    }
    fn apply_shared(&mut self, p: Shared) {
        self.language = p.language;
        self.theme = p.theme;
        self.chat_size = p.chat_size;
        self.terminal_size = p.terminal_size;
        self.line_height = p.line_height;
        self.cursor = p.cursor;
        self.ligatures = p.ligatures;
        self.start_terminal = p.start_terminal;
    }
}
impl Mobile {
    // Dropping the receiver never replays a write. Ignore late results for
    // the old account and invalidate its version before another login.
    fn clear_cloud(&mut self) {
        self.sync = Sync::default();
        self.data.sync_ready = false;
        self.data.sync_version = 0;
        self.data.sync_preview.clear();
        self.data.sync_status.clear();
    }

    pub(super) fn account_complete(&mut self, id: u64, ok: bool, bytes: &[u8]) {
        if let Some(logged_in) = self.account.complete(id, ok, bytes) {
            self.changed();
            if logged_in
                && self.sync.job.is_none()
                && self.data.sync_preview.is_empty()
                && !self.data.sync_ready
            {
                self.sync_command("download", Zeroizing::default());
            }
        }
    }

    pub(super) fn sync_command(&mut self, action: &str, value: Zeroizing<String>) {
        if self.account.account().is_some_and(|a| !a.is_active()) {
            self.account.expire();
            self.clear_cloud();
            self.changed();
            return;
        }
        if self.account.command(action) {
            if matches!(
                action,
                "logout" | "login" | "cancel_login" | "remove_account"
            ) || self.account.account().is_none()
            {
                self.clear_cloud();
            }
            self.changed();
            return;
        }
        if self.sync.job.is_some() || self.account.login().is_some() {
            return;
        }
        self.changed();
        let request = match action {
            "download" if self.account.account().is_some() => Action::Download,
            "upload" if self.data.sync_ready && self.sync.preview.is_none() => {
                let mut prefs = self.local.prefs.shared();
                prefs.shortcuts = self.sync.remote_keys.clone();
                if self.data.sync_version == 0 {
                    Action::Create(prefs)
                } else {
                    Action::Upload(prefs, self.data.sync_version)
                }
            }
            "apply" | "cancel" | "keep" => {
                if let Some((prefs, version)) = self.sync.preview.take() {
                    if action != "cancel"
                        && let Some(n) = version
                    {
                        self.data.sync_version = n;
                        self.sync.remote_keys = prefs.shortcuts.clone();
                        self.data.sync_ready = true;
                    }
                    if action == "apply" {
                        self.local.prefs.apply_shared(prefs);
                        self.save();
                    }
                }
                self.data.sync_preview.clear();
                self.data.sync_status = if action == "apply" { "applied" } else { "" }.into();
                return;
            }
            "import" => {
                if let Some(p) = Shared::parse(value.as_bytes()) {
                    self.data.sync_preview = p.json();
                    self.sync.preview = Some((p, None));
                    self.data.sync_status = "import".into();
                } else {
                    self.data.sync_status = "invalid".into();
                }
                return;
            }
            "export" => {
                self.data.sync_status = "export".into();
                self.data.sync_preview = self.local.prefs.shared().json();
                return;
            }
            _ => return,
        };
        self.data.sync_preview.clear();
        self.sync.preview = None;
        let Some(account) = self.account.account() else {
            return;
        };
        match start(account, request) {
            Ok(job) => {
                self.sync.job = Some(job);
                self.data.sync_status = "busy".into();
            }
            Err(cloud::Error::Code) => {
                self.account.expire();
                self.clear_cloud();
            }
            Err(e) => self.data.sync_status = e.status().into(),
        }
    }
    pub(super) fn sync_poll(&mut self) {
        let was_signed_in = self.account.account().is_some();
        if self.account.poll() {
            if was_signed_in && self.account.account().is_none() {
                self.clear_cloud();
            }
            self.changed();
        }
        let Some(job) = &self.sync.job else { return };
        let status = match job.try_recv() {
            Ok(Ok(reply)) => {
                if let Some(p) = reply.preferences {
                    let mut preview = p.clone();
                    preview.shortcuts.clear();
                    self.data.sync_preview = preview.json();
                    self.sync.preview = Some((p, Some(reply.revision)));
                    "preview"
                } else {
                    self.data.sync_version = reply.revision;
                    "uploaded"
                }
            }
            Ok(Err(cloud::Error::Missing)) => {
                self.data.sync_ready = true;
                self.sync.remote_keys.clear();
                self.data.sync_version = 0;
                "missing"
            }
            Ok(Err(cloud::Error::Code)) => {
                self.account.expire();
                self.clear_cloud();
                self.changed();
                return;
            }
            Ok(Err(e)) => e.status(),
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => "offline",
        };
        self.sync.job = None;
        self.data.sync_status = status.into();
        self.changed();
    }
}
