//! Native controls drive a single, account-scoped foreground sync engine.
//! File previews, login credentials and terminal pairing have separate lifetimes.
use super::{Mobile, model::Preferences};
use serde::Deserialize;
use stoat_link::{
    preferences::Preferences as Shared,
    sync::{Device, Engine, HistoryAction, Record, Side, Status},
};
use zeroize::Zeroizing;

mod files;
mod presentation;
pub(super) use presentation::CloudView;

pub(super) struct Sync {
    engine: Engine,
    foreground: bool,
    // A local sequence number, never an account identifier or a token.
    epoch: u64,
    file: Option<Shared>,
    save_failed: bool,
}

impl Sync {
    pub(super) fn new(saved: Option<Record>) -> Self {
        Self {
            engine: Engine::new(Device::mobile(), saved),
            foreground: false,
            epoch: 1,
            file: None,
            save_failed: false,
        }
    }
    fn blocks_file(&self) -> bool {
        matches!(
            self.engine.status(),
            Status::Checking | Status::Uploading | Status::Review
        ) || self.engine.view().history.is_some()
    }
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum CloudAction {
    Sync,
    Automatic {
        enabled: bool,
    },
    Choose {
        id: u64,
        field: Option<String>,
        side: Side,
    },
    Confirm {
        id: u64,
    },
    Cancel {
        id: u64,
    },
    History,
    CloseHistory,
    EnableHistory {
        id: u64,
    },
    EraseHistory {
        id: u64,
    },
    Preview {
        id: u64,
        revision: u64,
    },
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
    fn clear_cloud(&mut self) {
        self.sync.engine.clear();
        self.sync.epoch = self.sync.epoch.wrapping_add(1);
        if self.local.sync.take().is_some() {
            self.store.changed(&self.local);
        }
        self.sync.save_failed = false;
    }

    pub(super) fn account_complete(&mut self, id: u64, ok: bool, bytes: &[u8]) {
        if self.account.complete(id, ok, bytes).is_some() {
            if self.account.discard_sync_record() {
                self.clear_cloud();
            }
            self.changed();
        }
    }

    pub(super) fn sync_foreground(&mut self, active: bool) {
        if self.sync.foreground != active {
            self.sync.foreground = active;
            self.changed();
        }
    }

    pub(super) fn sync_command(&mut self, action: &str, value: Zeroizing<String>) {
        if self.local_file_command(action, &value) {
            return;
        }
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
            ) || self.account.discard_sync_record()
            {
                self.clear_cloud();
            }
            self.changed();
        }
    }

    pub(super) fn cloud_command(&mut self, epoch: u64, request: CloudAction) {
        if epoch != self.sync.epoch
            || !self.sync.foreground
            || self.showing_local_file()
            || !self.account.account().is_some_and(|a| a.is_active())
        {
            return;
        }
        let engine = &mut self.sync.engine;
        use CloudAction::*;
        let changed = match request {
            Sync => engine.request(),
            Automatic { enabled } => engine.set_automatic(enabled),
            Choose { id, field, side } => engine.choose(id, field.as_deref(), side),
            Confirm { id } => engine.confirm(id),
            Cancel { id } if engine.review().is_some_and(|r| r.id == id) => {
                engine.cancel();
                true
            }
            Cancel { .. } => false,
            History => engine.history(HistoryAction::List),
            CloseHistory => engine.history(HistoryAction::Close),
            EnableHistory { id } => engine.history(HistoryAction::Enable { id }),
            EraseHistory { id } => engine.history(HistoryAction::ConfirmDisableAndErase { id }),
            Preview { id, revision } => engine.history(HistoryAction::Preview { id, revision }),
        };
        if changed {
            self.changed();
        }
    }

    pub(super) fn sync_poll(&mut self) {
        if self.account.poll() {
            if self.account.discard_sync_record() {
                self.clear_cloud();
            }
            self.changed();
        }
        let Some(account) = self.account.account() else {
            return;
        };
        let foreground = self.sync.foreground && !self.showing_local_file();
        let shared = self.local.prefs.shared();
        let engine = &mut self.sync.engine;
        let changed = engine.poll(Some(account), &shared, foreground, |candidate| {
            // The UI bridge runs on a private serial queue. First commit the
            // new settings without an obsolete baseline. If interrupted, the
            // next launch will review rather than upload an unconfirmed copy.
            let previous = self.local.prefs.clone();
            let record = self.local.sync.take();
            self.local.prefs.apply_shared(candidate.clone());
            if self.store.checkpoint(&self.local) {
                return true;
            }
            self.local.prefs = previous;
            self.local.sync = record;
            false
        });
        if engine.status() == Status::Expired || !account.is_active() {
            self.account.expire();
            self.clear_cloud();
            self.changed();
            return;
        }
        if let Some((ticket, intent)) = engine.pending_checkpoint() {
            // Each upload, even a retry at the same revision, needs its own
            // durable receipt. A subsequent wake rechecks visibility and edits.
            self.local.sync = Some(intent.clone());
            let saved = self.store.checkpoint(&self.local);
            self.sync.save_failed = !saved;
            engine.finish_checkpoint(ticket, saved);
            self.changed();
            return;
        }
        let save = self.local.sync.as_ref() != engine.record();
        if save {
            self.local.sync = engine.record().cloned();
            self.sync.save_failed = !self.store.checkpoint(&self.local);
        }
        if changed || save {
            self.changed();
        }
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn call(app: &mut Mobile, input: Value) -> Value {
        serde_json::from_str(&app.call(&input.to_string())).unwrap()
    }

    #[test]
    fn guests_have_no_cloud_operations_or_idle_network_timer() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = Mobile::new(temp.path().into(), "Phone");
        let active = call(&mut app, json!({"op":"sync_foreground","active":true}));
        assert!(active["cloud"].is_null());
        assert!(app.sync.foreground);
        for action in [
            json!({"action":"sync"}),
            json!({"action":"automatic","enabled":true}),
            json!({"action":"history"}),
            json!({"action":"choose","id":8,"side":"cloud"}),
            json!({"action":"erase_history","id":4}),
        ] {
            let view = call(
                &mut app,
                json!({"op":"sync_cloud","epoch":1,"request":action}),
            );
            assert!(view["cloud"].is_null());
            assert_eq!(view["error"], "");
            assert!(app.sync.engine.next_wake().is_none());
            assert!(app.local.sync.is_none());
        }
        let paused = call(&mut app, json!({"op":"sync_foreground","active":false}));
        assert!(!app.sync.foreground);
        let idle = call(
            &mut app,
            json!({"op":"poll","if_revision":paused["revision"]}),
        );
        assert_eq!(idle["unchanged"], true);
    }

    #[test]
    fn checkpoint_never_leaves_local_storage_and_does_not_follow_pairing_reset() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("mobile-v1.json");
        let recorded = json!({"owner":"fixture-private-account","platform":"mobile","automatic":true,
            "shortcuts":false,"base":null});
        std::fs::write(&path, json!({"sync":recorded}).to_string()).unwrap();
        let mut app = Mobile::new(temp.path().into(), "Phone");
        assert!(app.local.sync.is_some());
        app.local.bind("pair", &[]);
        app.local.clear();
        assert!(app.local.sync.is_some());
        let view = call(&mut app, json!({"op":"sync_settings","action":"export"}));
        assert!(!view.to_string().contains("fixture-private-account"));
        assert!(!view["sync_preview"].as_str().unwrap().contains("automatic"));
        app.account.load();
        let task = app.account.request().unwrap();
        app.account_complete(task.id, true, b"");
        assert!(app.local.sync.is_none());
        drop(app);
        let local: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(local.get("sync").is_none());
        std::fs::write(
            &path,
            json!({"sync":{"future":1}, "prefs":{"chat_size":22}}).to_string(),
        )
        .unwrap();
        let app = Mobile::new(temp.path().into(), "Phone");
        assert!(app.local.sync.is_none());
        assert_eq!(app.local.prefs.chat_size, 22);
    }
}
