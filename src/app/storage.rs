//! Private per-session metadata. Never store terminal output or authentication data.
use super::model::State;
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
};

struct WriteJob {
    bytes: Vec<u8>,
    reply: Sender<io::Result<()>>,
    checkpoint: Option<Sender<bool>>,
}

pub(super) struct Storage {
    pub workspace_path: PathBuf,
    sender: Sender<Option<WriteJob>>,
    receipt: Option<Receiver<io::Result<()>>>,
    checkpoint: Option<(u64, Receiver<bool>)>,
    worker: Option<std::thread::JoinHandle<()>>,
    last: Vec<u8>,
    pub error: Option<io::Error>,
}
impl Storage {
    pub fn load() -> io::Result<(Self, State, Option<String>)> {
        let dir = env::var_os("STOAT_DATA_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                directories::ProjectDirs::from("dev", "Stoat", "Stoat")
                    .map(|p| p.data_local_dir().to_path_buf())
            })
            .unwrap_or_else(|| PathBuf::from(super::model::home()).join(".stoat"));
        let suffix = env::var("STOAT_HERDR_SESSION")
            .ok()
            .filter(|s| s != "stoat")
            .map(|s| {
                format!(
                    "-{}",
                    s.replace(
                        |c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_',
                        "_"
                    )
                )
            })
            .unwrap_or_default();
        let path = dir.join(format!("workspace{suffix}.json"));
        Self::open(path)
    }
    fn open(path: PathBuf) -> io::Result<(Self, State, Option<String>)> {
        // Lock a stable sibling before *reading* a snapshot. A second window
        // may retry, but can never replay a stale copy over the first one.
        fs::create_dir_all(path.parent().unwrap())?;
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.try_lock()?;

        let mut last = Vec::new();
        let mut warning = None;
        let state = match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<State>(&bytes) {
                Ok(state) => {
                    last = bytes;
                    state
                }
                Err(e) => {
                    let backup = path.with_extension(format!("invalid-{}", std::process::id()));
                    if backup.try_exists()? {
                        return Err(io::Error::new(io::ErrorKind::InvalidData, e));
                    }
                    fs::rename(&path, &backup)?;
                    warning = Some(format!("{}: {e}", backup.display()));
                    State::default()
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => State::default(),
            Err(e) => return Err(e),
        };
        let (sender, rx) = mpsc::channel::<Option<WriteJob>>();
        let workspace_path = path.clone();
        let worker = std::thread::Builder::new()
            .name("workspace-save".into())
            .spawn(move || {
                let _lease = lock;
                while let Ok(Some(job)) = rx.recv() {
                    let result = write(&path, &job.bytes);
                    let saved = result.is_ok();
                    let _ = job.reply.send(result);
                    if let Some(ack) = job.checkpoint {
                        let _ = ack.send(saved);
                    }
                }
            })?;
        Ok((
            Self {
                workspace_path,
                sender,
                receipt: None,
                checkpoint: None,
                worker: Some(worker),
                last,
                error: None,
            },
            state,
            warning,
        ))
    }
    fn observe(&mut self, wait: bool) {
        let Some(rx) = &self.receipt else { return };
        let result = if wait {
            rx.recv().ok()
        } else {
            match rx.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => None,
            }
        };
        self.receipt = None;
        self.error = result
            .unwrap_or_else(|| Err(io::Error::other("Workspace writer stopped")))
            .err();
        if self.error.is_some() {
            self.last.clear();
        }
    }
    pub fn save(&mut self, state: &State) {
        self.submit(state, None);
    }

    // Use a separate receipt for this exact snapshot. Autosaves can supersede
    // the ordinary error display, but they cannot release a pending upload.
    pub fn checkpoint(&mut self, ticket: u64, state: &State) -> Option<bool> {
        if self.checkpoint.as_ref().is_none_or(|(id, _)| *id != ticket) {
            let (tx, rx) = mpsc::channel();
            self.submit(state, Some(tx));
            self.checkpoint = Some((ticket, rx));
        }
        let saved = match self.checkpoint.as_ref()?.1.try_recv() {
            Ok(ok) => ok,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => false,
        };
        self.checkpoint = None;
        self.observe(false);
        Some(saved && self.error.is_none())
    }

    fn submit(&mut self, state: &State, checkpoint: Option<Sender<bool>>) {
        self.observe(false);
        if let Err(error) = self.queue(state, checkpoint) {
            // A successful receipt for an older snapshot cannot clear this error.
            self.receipt = None;
            self.last.clear();
            self.error = Some(error);
        }
    }
    fn queue(&mut self, state: &State, checkpoint: Option<Sender<bool>>) -> io::Result<()> {
        let bytes = serde_json::to_vec(state)?;
        if checkpoint.is_none() && bytes == self.last {
            return Ok(());
        }
        // Each write is a complete snapshot. Only the final receipt matters,
        // and FIFO ordering makes it a barrier when the user closes the window.
        let (tx, rx) = mpsc::channel();
        self.sender
            .send(Some(WriteJob {
                bytes: bytes.clone(),
                reply: tx,
                checkpoint,
            }))
            .map_err(|_| io::Error::other("Workspace writer stopped"))?;
        self.receipt = Some(rx);
        self.last = bytes;
        Ok(())
    }
    pub fn flush(&mut self, state: &State) -> bool {
        self.save(state);
        self.observe(true);
        self.error.is_none()
    }
}
impl Drop for Storage {
    fn drop(&mut self) {
        let _ = self.sender.send(None);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn isolated(test: fn(PathBuf)) {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!(
                "workspace-lock-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
        fs::create_dir_all(dir.parent().unwrap()).unwrap();
        fs::create_dir(&dir).unwrap();
        let result = std::panic::catch_unwind(|| test(dir.join("workspace.json")));
        fs::remove_dir_all(dir).unwrap();
        if let Err(panic) = result {
            std::panic::resume_unwind(panic);
        }
    }

    #[test]
    fn lock_contention_prevents_editing_until_latest_state_can_load() {
        isolated(|path| {
            let (mut owner, mut state, _) = Storage::open(path.clone()).unwrap();
            let second = Storage::open(path.clone());
            assert!(matches!(second, Err(ref err) if err.kind() == io::ErrorKind::WouldBlock));
            state.settings.chat_size = 17.;
            owner.save(&state);
            drop(owner);
            let (_, loaded, _) = Storage::open(path).unwrap();
            assert_eq!(loaded.settings.chat_size, 17.);
        });
    }

    #[test]
    fn unreadable_workspace_never_opens_as_empty_writable_state() {
        isolated(|path| {
            fs::create_dir(&path).unwrap();
            assert!(Storage::open(path.clone()).is_err());
            assert!(path.is_dir());
        });
    }

    #[test]
    fn checkpoint_receipts_are_ticket_specific_and_nonblocking() {
        // Keep the writer disconnected from disk so that an autosave and an
        // old receipt can be delivered in any order relative to a UI poll.
        let (sender, writes) = mpsc::channel();
        let mut storage = Storage {
            workspace_path: PathBuf::new(),
            sender,
            receipt: None,
            checkpoint: None,
            worker: None,
            last: Vec::new(),
            error: None,
        };
        let mut state = State::default();
        assert_eq!(storage.checkpoint(1, &state), None);
        let old = writes.try_recv().unwrap().unwrap();
        // A cancelled request followed by a retry needs another write even
        // though its pending revision and local preferences did not change.
        assert_eq!(storage.checkpoint(2, &state), None);
        let retry = writes.try_recv().unwrap().unwrap();
        assert_eq!(old.bytes, retry.bytes);
        assert!(old.checkpoint.unwrap().send(true).is_err());
        state.settings.chat_size = 20.;
        storage.save(&state);
        let auto = writes.try_recv().unwrap().unwrap();
        assert!(auto.checkpoint.is_none());
        auto.reply.send(Ok(())).unwrap();
        assert_eq!(storage.checkpoint(2, &state), None);
        retry.checkpoint.unwrap().send(false).unwrap();
        assert_eq!(storage.checkpoint(2, &state), Some(false));
        assert!(matches!(writes.try_recv(), Err(TryRecvError::Empty)));
    }

    #[test]
    fn repeated_checkpoint_requires_actual_file_replacement() {
        isolated(|path| {
            let (mut storage, state, _) = Storage::open(path.clone()).unwrap();
            let mut persist = |ticket| {
                let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
                loop {
                    if let Some(saved) = storage.checkpoint(ticket, &state) {
                        return saved;
                    }
                    assert!(std::time::Instant::now() < end);
                    std::thread::yield_now();
                }
            };
            assert!(persist(1));
            let saved = fs::read(&path).unwrap();
            let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
            fs::write(&tmp, b"untouched").unwrap();
            assert!(!persist(2));
            assert_eq!(fs::read(&tmp).unwrap(), b"untouched");
            assert_eq!(fs::read(&path).unwrap(), saved);
            fs::remove_file(tmp).unwrap();
            assert!(persist(3));
            assert!(storage.error.is_none());
        });
    }

    #[test]
    fn failed_close_preserves_original_and_retries_the_same_changes() {
        isolated(|path| {
            let (mut owner, mut state, _) = Storage::open(path.clone()).unwrap();
            state.settings.chat_size = 15.;
            assert!(owner.flush(&state));
            let bytes = fs::read(&path).unwrap();
            let temp = path.with_extension(format!("{}.tmp", std::process::id()));
            fs::write(&temp, b"untouched").unwrap();
            state.settings.chat_size = 17.;
            owner.save(&state);
            assert!(!owner.flush(&state));
            assert!(owner.error.is_some());
            assert_eq!(fs::read(&path).unwrap(), bytes);
            assert_eq!(fs::read(&temp).unwrap(), b"untouched");
            fs::remove_file(temp).unwrap();
            assert!(owner.flush(&state));
            assert!(owner.error.is_none());
            assert_eq!(
                serde_json::from_slice::<State>(&fs::read(path).unwrap())
                    .unwrap()
                    .settings
                    .chat_size,
                17.
            );
        });
    }
}
