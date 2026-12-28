//! The OS keychain owns authentication material. Only display preferences,
//! workspace selection and unsent drafts belong in this app-private file.
use crate::model::Preferences;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
};

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Local {
    pub prefs: Preferences,
    owner: String,
    pub active: String,
    pub panes: BTreeMap<String, LocalPane>,
}
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct LocalPane {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch_id: Option<String>,
    pub draft: String,
    #[serde(skip)]
    pub mirror: stoat_link::DraftMirror,
    pub recipient: String,
    pub terminal: bool,
    pub unread: bool,
    pub status: String,
}
impl Local {
    pub fn bind(&mut self, secret: &str) {
        let owner = blake3::hash(secret.as_bytes()).to_hex().to_string();
        if self.owner != owner {
            self.clear();
            self.owner = owner;
        }
    }
    pub fn clear(&mut self) {
        self.owner.clear();
        self.prefs.default_agents.clear();
        self.panes.clear();
        self.active.clear();
    }
}

pub struct Store {
    pending: Arc<Mutex<Option<Vec<u8>>>>,
    signal: Option<SyncSender<()>>,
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
            while rx.recv().is_ok() {
                let next = slot.lock().ok().and_then(|mut d| d.take());
                if writable
                    && let Some(bytes) = next
                    && save(&file, &bytes).is_err()
                {
                    let _ = err.try_send(());
                }
            }
        });
        (
            Self {
                pending,
                signal: Some(signal),
                errors,
                worker: Some(worker),
            },
            local,
        )
    }

    pub fn changed(&self, data: &Local) {
        if let Ok(mut pending) = self.pending.lock() {
            *pending = serde_json::to_vec(data).ok();
            if let Some(signal) = &self.signal {
                let _ = signal.try_send(());
            }
        }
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
fn save(file: &Path, data: &[u8]) -> io::Result<()> {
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
        local.bind("first-secret");
        local.panes.entry("t1".into()).or_default().draft = "未发送内容".into();
        local.active = "t1".into();
        local.prefs.language = "en".into();
        store.changed(&local);
        drop(store);
        let path = dir.path().join("mobile-v1.json");
        assert!(!fs::read_to_string(&path).unwrap().contains("first-secret"));
        let (store, mut local) = Store::load(dir.path().into());
        local.bind("first-secret");
        assert_eq!(local.panes["t1"].draft, "未发送内容");
        local.bind("second-secret");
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
}
