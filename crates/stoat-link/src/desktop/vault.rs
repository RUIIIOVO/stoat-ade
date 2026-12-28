use super::Device;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

#[derive(Serialize, Deserialize)]
pub(super) struct Vault {
    pub secret: [u8; 32],
    pub port: u16,
    #[serde(skip)]
    pub saved: bool,
    pub devices: Vec<Device>,
}
impl Drop for Vault {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}
impl Default for Vault {
    fn default() -> Self {
        Self {
            secret: iroh::SecretKey::generate().to_bytes(),
            port: 0,
            saved: false,
            devices: Vec::new(),
        }
    }
}

const LOCKED: &str = "Cannot access the system credential store";
const FILE_ACCESS: &str = "Cannot access Stoat device files";
const INVALID: &str = "Invalid Stoat credential record";

// Return a stable reason, never credential contents or raw platform messages.
fn credential_error(error: keyring::Error) -> String {
    #[cfg(target_os = "macos")]
    if let keyring::Error::NoStorageAccess(source) | keyring::Error::PlatformFailure(source) =
        &error
        && let Some(status) = source.downcast_ref::<security_framework::base::Error>()
    {
        return match status.code() {
            -128 => "Keychain access cancelled".into(),
            -25293 => "Keychain authorization failed".into(),
            -25308 | -25315 => "Keychain interaction required".into(),
            -25291 | -25294 | -25295 => "Login keychain unavailable".into(),
            -25292 | -25309 => "Keychain is read-only".into(),
            -34018 => "Keychain entitlement missing".into(),
            -26275 => INVALID.into(),
            code => format!("Keychain error ({code})"),
        };
    }
    match error {
        keyring::Error::TooLong(..) => "Device record exceeds credential store limit",
        keyring::Error::Ambiguous(..) | keyring::Error::BadEncoding(..) => INVALID,
        _ => LOCKED,
    }
    .into()
}
fn entry() -> Result<keyring::Entry, String> {
    let session = std::env::var("STOAT_HERDR_SESSION").unwrap_or_else(|_| "stoat".into());
    keyring::Entry::new("dev.stoat.desktop.mobile.v1", &session).map_err(credential_error)
}

impl Vault {
    pub fn load() -> Result<Self, String> {
        match entry()?.get_secret() {
            Ok(data) => {
                let mut vault: Self = serde_json::from_slice(&Zeroizing::new(data))
                    .map_err(|_| "Invalid Stoat credential record")?;
                vault.saved = true;
                // A previous revocation may have completed while the system vault
                // was locked. Honor the local deny record before exposing a listener.
                for device in &mut vault.devices {
                    if marker(&device.id)?.try_exists().map_err(|_| FILE_ACCESS)? {
                        device.id.clear();
                    }
                }
                vault.devices.retain(|d| !d.id.is_empty());
                Ok(vault)
            }
            Err(keyring::Error::NoEntry) => Ok(Self::default()),
            Err(error) => Err(credential_error(error)),
        }
    }
    pub fn save(&self) -> Result<(), String> {
        let encoded = Zeroizing::new(serde_json::to_vec(self).map_err(|_| LOCKED)?);
        entry()?.set_secret(&encoded).map_err(credential_error)
    }
}

// A failed keychain write must not silently restore access at next startup.
// Deny records contain only the public endpoint ID, never a key or a code.
fn marker(id: &str) -> Result<std::path::PathBuf, String> {
    let public: iroh::EndpointId = id.parse().map_err(|_| INVALID)?;
    Ok(std::env::home_dir()
        .ok_or(FILE_ACCESS)?
        .join(".stoat")
        .join("revoked")
        .join(public.to_string()))
}

pub(super) fn block(id: &str) -> Result<(), String> {
    let path = marker(id)?;
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|_| FILE_ACCESS)?;
    match std::fs::File::create_new(&path) {
        Ok(file) => file.sync_all().map_err(|_| FILE_ACCESS.into()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(_) => Err(FILE_ACCESS.into()),
    }
}

/// Keep a single authority for each Herdr session. Never write the device list
/// from a stale window after another desktop process has revoked an identity.
pub(super) fn exclusive() -> Result<std::fs::File, String> {
    let session = std::env::var("STOAT_HERDR_SESSION").unwrap_or_else(|_| "stoat".into());
    if session.is_empty()
        || session.len() > 128
        || !session
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Err("Invalid Stoat session name".into());
    }
    let dir = std::env::home_dir()
        .ok_or(FILE_ACCESS)?
        .join(".stoat")
        .join("locks");
    std::fs::create_dir_all(&dir).map_err(|_| FILE_ACCESS)?;
    lock_file(&dir.join(format!("mobile-{session}.lock")))
}

fn lock_file(path: &std::path::Path) -> Result<std::fs::File, String> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|_| FILE_ACCESS)?;
    file.try_lock().map_err(|err| match err {
        std::fs::TryLockError::WouldBlock => "Another Stoat window is managing mobile access",
        std::fs::TryLockError::Error(_) => FILE_ACCESS,
    })?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::lock_file;
    #[test]
    fn cannot_replace_devices_from_another_window() {
        let path = std::env::temp_dir().join(format!("stoat-lock-test-{}", std::process::id()));
        let a = lock_file(&path).unwrap();
        assert!(lock_file(&path).is_err());
        drop(a);
        assert!(lock_file(&path).is_ok());
        std::fs::remove_file(path).unwrap();
    }
}
