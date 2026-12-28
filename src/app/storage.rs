//! Private per-session metadata. Never store terminal output or authentication data.
use super::model::State;
use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
};

pub struct Storage {
    sender: std::sync::mpsc::Sender<Option<Vec<u8>>>,
    errors: std::sync::mpsc::Receiver<io::Error>,
    worker: Option<std::thread::JoinHandle<()>>,
    last: Vec<u8>,
}
impl Storage {
    pub fn load() -> (Self, State, Option<String>) {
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
        let mut last = Vec::new();
        let mut warning = None;
        // Lock a stable sibling: saving atomically replaces the JSON inode.
        let lock = fs::create_dir_all(&dir).and_then(|_| {
            let file = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path.with_extension("lock"))?;
            file.try_lock().map_err(io::Error::from)?;
            Ok(file)
        });
        let mut writable = lock.is_ok();
        if let Err(e) = &lock {
            warning = Some(format!("{}: {e}", path.display()));
        }
        let state = match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<State>(&bytes) {
                Ok(state) => {
                    last = bytes;
                    state
                }
                Err(e) => {
                    let backup = path.with_extension(format!("invalid-{}", std::process::id()));
                    warning = Some(format!("{}: {e}", path.display()));
                    writable = writable && !backup.exists() && fs::rename(&path, backup).is_ok();
                    State::default()
                }
            },
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    writable = false;
                    warning = Some(e.to_string());
                }
                State::default()
            }
        };
        if !writable {
            warning = Some(format!(
                "Workspace is read-only: {}",
                warning.unwrap_or_default()
            ));
        }
        let (sender, rx) = std::sync::mpsc::channel::<Option<Vec<u8>>>();
        let (err, errors) = std::sync::mpsc::channel();
        let worker = Some(std::thread::spawn(move || {
            let _lease = lock;
            while let Ok(Some(bytes)) = rx.recv() {
                if !writable {
                    continue;
                }
                if let Err(e) = write(&path, &bytes) {
                    let _ = err.send(e);
                }
            }
        }));
        (
            Self {
                sender,
                errors,
                worker,
                last,
            },
            state,
            warning,
        )
    }
    pub fn save(&mut self, state: &State) -> io::Result<()> {
        if let Ok(e) = self.errors.try_recv() {
            self.last.clear();
            return Err(e);
        }
        let bytes = serde_json::to_vec(state)?;
        if bytes == self.last {
            return Ok(());
        }
        self.sender
            .send(Some(bytes.clone()))
            .map_err(|_| io::Error::other("Could not write the workspace"))?;
        self.last = bytes;
        Ok(())
    }
}
impl Drop for Storage {
    fn drop(&mut self) {
        let _ = self.sender.send(None);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        if let Ok(e) = self.errors.try_recv() {
            eprintln!("Could not save workspace: {e}");
        }
    }
}
fn write(path: &std::path::Path, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = (|| {
        let mut file = options.open(&temp)?;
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
