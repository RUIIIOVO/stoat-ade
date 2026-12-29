//! The OS keychain owns authentication material. Only display preferences,
//! workspace selection, drafts and unconfirmed submissions belong in this app-private file.
use crate::model::{Delivery, Preferences};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Local {
    pub prefs: Preferences,
    // Independent of pairing. A future/incompatible checkpoint must not
    // prevent loading unrelated terminal drafts saved in the same document.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_sync"
    )]
    pub sync: Option<stoat_link::sync::Record>,
    // Keep the original digest for older v1 clients; only consult it when
    // upgrading an archive that has no explicit authenticated pairing scope.
    owner: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pairing_scope: String,
    pub active: String,
    pub panes: BTreeMap<String, LocalPane>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub deliveries: Vec<Delivery>,
    pub last_ticket: u64,
}
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct LocalPane {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch_id: Option<String>,
    pub draft: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submitted: Option<u64>,
    #[serde(skip)]
    pub mirror: stoat_link::DraftMirror,
    pub recipient: String,
    pub terminal: bool,
    pub unread: bool,
    pub status: String,
}
fn read_sync<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<stoat_link::sync::Record>, D::Error> {
    let data = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(data).ok())
}

impl Local {
    /// Only called after an authenticated welcome. Older archives used the
    /// hash of the complete credential. Recognize both the bytes we restored
    /// and their normalized encoding, then store an endpoint-pair fingerprint.
    pub fn bind(&mut self, scope: &str, credentials: &[&str]) -> bool {
        let fingerprint = |value: &str| blake3::hash(value.as_bytes()).to_hex().to_string();
        let canonical = credentials.last().map(|v| fingerprint(v));
        if self.pairing_scope == scope && canonical.as_ref().is_none_or(|v| *v == self.owner) {
            return false;
        }
        let legacy_match = self.pairing_scope.is_empty()
            && credentials
                .iter()
                .any(|v| !v.is_empty() && fingerprint(v) == self.owner);
        if self.pairing_scope != scope && !legacy_match {
            self.clear();
        }
        self.pairing_scope = scope.to_owned();
        if let Some(canonical) = canonical {
            self.owner = canonical;
        }
        true
    }
    pub fn clear(&mut self) {
        self.owner.clear();
        self.pairing_scope.clear();
        self.prefs.default_agents.clear();
        self.panes.clear();
        self.deliveries.clear();
        self.active.clear();
    }
}

enum WriteRequest {
    Draft,
    Latest,
    Checkpoint(Vec<u8>, mpsc::Sender<bool>),
}

pub struct Store {
    dirty: Cell<bool>,
    pending: Arc<Mutex<Option<Vec<u8>>>>,
    signal: Option<SyncSender<WriteRequest>>,
    errors: Receiver<()>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Store {
    pub fn load(dir: PathBuf) -> (Self, Local) {
        let path = dir.join("mobile-v1.json");
        let (local, writable) = match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Local>(&bytes) {
                Ok(data) => (data, true),
                Err(_) => (Local::default(), false),
            },
            Err(e) => (Local::default(), e.kind() == io::ErrorKind::NotFound),
        };
        let (signal, rx) = mpsc::sync_channel(1);
        let (err, errors) = mpsc::sync_channel(1);
        if !writable {
            let _ = err.try_send(());
        }
        let pending = Arc::new(Mutex::new(None::<Vec<u8>>));
        let slot = pending.clone();
        let file = path.clone();
        let worker = thread::spawn(move || {
            while let Ok(mut request) = rx.recv() {
                // Collapse an editing burst into its most recent value. Bound
                // the window even during continuous input. Checkpoints,
                // foreground changes and shutdown cut the window short.
                let until = Instant::now() + Duration::from_millis(200);
                while matches!(request, WriteRequest::Draft) {
                    let remaining = until.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    let Ok(next) = rx.recv_timeout(remaining) else {
                        break;
                    };
                    request = next;
                }
                match request {
                    WriteRequest::Latest | WriteRequest::Draft => {
                        let next = slot.lock().ok().and_then(|mut d| d.take());
                        if let Some(bytes) = next
                            && writable
                            && save(&file, &bytes, false).is_err()
                        {
                            let _ = err.try_send(());
                        }
                    }
                    WriteRequest::Checkpoint(bytes, ack) => {
                        // The serial producer waits for this receipt. Any
                        // pending edit here necessarily precedes this snapshot.
                        if let Ok(mut pending) = slot.lock() {
                            *pending = None;
                        }
                        let _ = ack.send(writable && save(&file, &bytes, true).is_ok());
                    }
                }
            }
        });
        (
            Self {
                dirty: Cell::new(false),
                pending,
                signal: Some(signal),
                errors,
                worker: Some(worker),
            },
            local,
        )
    }

    pub fn changed(&self, data: &Local) {
        self.enqueue(data, WriteRequest::Latest);
    }

    pub fn draft(&self, data: &Local) {
        self.enqueue(data, WriteRequest::Draft);
    }

    /// The worker may already have taken the last edit for an unsynced
    /// write, or that write may have failed. Acknowledge the actual state.
    pub fn flush_edits(&self, data: &Local) -> bool {
        !self.dirty.get() || self.checkpoint(data)
    }

    fn enqueue(&self, data: &Local, request: WriteRequest) {
        self.dirty.set(true);
        if let Ok(mut pending) = self.pending.lock() {
            *pending = serde_json::to_vec(data).ok();
            if let Some(signal) = &self.signal {
                let _ = signal.try_send(request);
            }
        }
    }

    /// Queue in the same order as draft writes. The native serial I/O
    /// queue waits for the rename before any chat text can enter the network.
    pub fn checkpoint(&self, data: &Local) -> bool {
        let (Some(signal), Ok(bytes)) = (&self.signal, serde_json::to_vec(data)) else {
            return false;
        };
        let (tx, rx) = mpsc::channel();
        let saved =
            signal.send(WriteRequest::Checkpoint(bytes, tx)).is_ok() && rx.recv() == Ok(true);
        self.dirty.set(!saved);
        saved
    }

    pub fn failed(&self) -> bool {
        self.errors.try_recv().is_ok()
    }
}
impl Drop for Store {
    fn drop(&mut self) {
        self.signal.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
fn save(file: &Path, data: &[u8], durable: bool) -> io::Result<()> {
    fs::create_dir_all(
        file.parent()
            .ok_or_else(|| io::Error::other("Missing directory"))?,
    )?;
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = (|| {
        let mut f = options.open(&tmp)?;
        f.write_all(data)?;
        if durable {
            f.sync_all()?;
        }
        drop(f);
        fs::rename(&tmp, file)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;
    #[test]
    fn owner_changes_isolate_drafts_and_corrupt_data_is_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let (store, mut local) = Store::load(dir.path().into());
        local.bind("first-scope", &["first-secret"]);
        local.panes.entry("t1".into()).or_default().draft = "未发送内容".into();
        local.active = "t1".into();
        local.prefs.language = "en".into();
        store.changed(&local);
        drop(store);
        let path = dir.path().join("mobile-v1.json");
        assert!(!fs::read_to_string(&path).unwrap().contains("first-secret"));
        let (store, mut local) = Store::load(dir.path().into());
        local.bind("first-scope", &[]);
        assert_eq!(local.panes["t1"].draft, "未发送内容");
        local.bind("second-scope", &[]);
        assert!(local.panes.is_empty() && local.active.is_empty());
        assert_eq!(local.prefs.language, "en");
        drop(store);
        fs::write(&path, b"{corrupt").unwrap();
        let (store, local) = Store::load(dir.path().into());
        assert!(store.failed());
        store.changed(&local);
        drop(store);
        assert_eq!(fs::read(path).unwrap(), b"{corrupt");
    }

    #[test]
    fn v1_drafts_follow_the_authenticated_pair_across_credential_reencoding() {
        let original = "older-v1-credential";
        let normalized = "normalized-v1-credential";
        for credential in [original, normalized] {
            let mut local = Local {
                owner: blake3::hash(credential.as_bytes()).to_hex().to_string(),
                ..Default::default()
            };
            local.panes.entry("pane".into()).or_default().draft = "private".into();
            local.active = "pane".into();
            assert!(local.bind("first-pair", &[original, normalized]));
            let saved = serde_json::to_string(&local).unwrap();
            assert!(!saved.contains(original) && !saved.contains(normalized));
            let mut restored: Local = serde_json::from_str(&saved).unwrap();
            assert!(restored.bind("first-pair", &["different-route"]));
            assert!(!restored.bind("first-pair", &["different-route"]));
            assert!(restored.owner == blake3::hash(b"different-route").to_hex().as_str());
            assert_eq!(restored.panes["pane"].draft, "private");
            assert_eq!(restored.active, "pane");
            // Never accept an obsolete fallback hash if the pairing changed.
            assert!(restored.bind("other-pair", &["different-route", "other-secret"]));
            assert!(restored.panes.is_empty() && restored.active.is_empty());
        }
    }

    #[test]
    fn foreign_legacy_owner_never_migrates() {
        let mut local = Local {
            owner: blake3::hash(b"unrelated").to_hex().to_string(),
            ..Default::default()
        };
        local.panes.entry("pane".into()).or_default().draft = "private".into();
        assert!(local.bind("verified-pair", &["restored", "normalized"]));
        assert!(local.panes.is_empty());
    }

    #[test]
    fn a_background_flush_retries_an_edit_already_taken_by_the_writer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mobile-v1.json");
        let (store, mut data) = Store::load(dir.path().into());
        fs::create_dir(&path).unwrap();
        data.active = "edited".into();
        store.changed(&data);
        store.errors.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(!store.flush_edits(&data));
        fs::remove_dir(&path).unwrap();
        assert!(store.flush_edits(&data));
        let saved: Local = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(saved.active, "edited");
    }

    #[test]
    fn draft_bursts_never_undo_checkpoints_or_lose_the_final_edit() {
        let dir = tempfile::tempdir().unwrap();
        let (store, mut data) = Store::load(dir.path().into());
        for n in 1..=50 {
            data.panes.entry("pane".into()).or_default().draft = "edit".repeat(n);
            store.draft(&data);
        }
        data.panes.get_mut("pane").unwrap().draft = "submitted".into();
        assert!(store.checkpoint(&data));
        let read = || {
            let bytes = fs::read(dir.path().join("mobile-v1.json")).unwrap();
            let local = serde_json::from_slice::<Local>(&bytes).unwrap();
            local.panes["pane"].draft.clone()
        };
        assert_eq!(read(), "submitted");
        data.panes.get_mut("pane").unwrap().draft = "background".into();
        store.draft(&data);
        assert!(store.flush_edits(&data));
        assert_eq!(read(), "background");
        data.panes.get_mut("pane").unwrap().draft = "last".into();
        store.draft(&data);
        drop(store);
        assert_eq!(read(), "last");
    }
}
