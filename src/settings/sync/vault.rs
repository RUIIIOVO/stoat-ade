//! A non-secret marker beside the locked workspace controls automatic access.
//! The only place a reusable credential or a revocation ticket can live on
//! disk is the OS vault, independent of the phone pairing entry.
use keyring::{Entry, Error};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use stoat_link::cloud::Account;
use zeroize::Zeroizing;

pub(super) enum Record {
    Empty,
    Credential(Zeroizing<String>),
    Ticket(Zeroizing<String>),
    Locked,
    Invalid,
}

#[derive(Clone)]
pub(super) struct Vault {
    marker: PathBuf,
    #[cfg(test)]
    mock: Arc<Entry>,
}

impl Vault {
    pub fn for_workspace(path: &Path) -> Self {
        Self {
            marker: path.with_extension("account"),
            #[cfg(test)]
            mock: Arc::new(Entry::new_with_credential(Box::<
                keyring::mock::MockCredential,
            >::default())),
        }
    }

    // Do not construct an Entry (or prompt to unlock the keychain) on a
    // machine that has never explicitly remembered a Stoat sign-in.
    fn entry(&self) -> Result<Arc<Entry>, ()> {
        #[cfg(test)]
        {
            Ok(self.mock.clone())
        }
        #[cfg(not(test))]
        {
            let directory = self
                .marker
                .parent()
                .ok_or(())?
                .canonicalize()
                .map_err(|_| ())?;
            let path = directory.join(self.marker.file_name().ok_or(())?);
            let id = blake3::hash(path.as_os_str().as_encoded_bytes()).to_hex();
            Entry::new("dev.stoat.desktop.account.v1", &id)
                .map(Arc::new)
                .map_err(|_| ())
        }
    }

    fn mark(&self, value: &str) -> io::Result<()> {
        let tmp = self
            .marker
            .with_extension(format!("account-{}.tmp", std::process::id()));
        let mut file = fs::File::create_new(&tmp)?;
        let result = (|| {
            file.write_all(value.as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, &self.marker)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }

    fn intent(&self) -> Result<Option<String>, ()> {
        match fs::symlink_metadata(&self.marker) {
            Ok(meta) if meta.is_file() && meta.len() <= 32 => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            _ => return Err(()),
        }
        let mut value = String::new();
        match fs::File::open(&self.marker) {
            Ok(file) => file.take(32).read_to_string(&mut value).map_err(|_| ())?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(()),
        };
        Ok(Some(value))
    }

    pub fn read(&self, explicit: bool) -> Record {
        let intent = match self.intent() {
            Ok(Some(value)) => value,
            Ok(None) => return Record::Empty,
            Err(()) => return Record::Locked,
        };
        if intent.starts_with("paused:") && !explicit {
            return Record::Locked;
        }
        let revoke = match intent.strip_prefix("paused:").unwrap_or(&intent) {
            "login" => false,
            "logout" => true,
            _ => return Record::Invalid,
        };
        let credential = match self.entry().and_then(|entry| match entry.get_password() {
            Ok(value) => Ok(Some(Zeroizing::new(value))),
            Err(Error::NoEntry) => Ok(None),
            Err(_) => Err(()),
        }) {
            Ok(Some(value)) => value,
            Ok(None) => {
                let _ = fs::remove_file(&self.marker);
                return Record::Empty;
            }
            Err(()) => {
                // Respect a cancelled OS prompt across restarts. Only a user
                // action can retry the prompt, including for pending sign-out.
                let _ = self.mark(if revoke {
                    "paused:logout"
                } else {
                    "paused:login"
                });
                return Record::Locked;
            }
        };
        if Account::is_logout_ticket(&credential) {
            return Record::Ticket(credential);
        }
        let Ok(ticket) = Account::logout_ticket_from_credentials(&credential) else {
            return Record::Invalid;
        };
        if revoke {
            return Record::Ticket(ticket);
        }
        if explicit && intent == "paused:login" {
            let _ = self.mark("login");
        }
        Record::Credential(credential)
    }

    pub fn save(&self, credential: &str) -> bool {
        // A crash between these writes may discard a login but must not
        // restore stale access. Publish "login" only after the vault succeeds.
        if Account::logout_ticket_from_credentials(credential).is_err()
            || self.mark("logout").is_err()
        {
            return false;
        }
        if !self
            .entry()
            .is_ok_and(|entry| entry.set_password(credential).is_ok())
        {
            let _ = fs::remove_file(&self.marker);
            return false;
        }
        if self.mark("login").is_err() {
            let _ = self.erase();
            return false;
        }
        true
    }

    pub fn replace_with_ticket(&self, ticket: &str) -> bool {
        if !Account::is_logout_ticket(ticket) {
            return false;
        }
        let blocked = self.mark("logout").is_ok();
        let replaced = self
            .entry()
            .is_ok_and(|entry| entry.set_password(ticket).is_ok());
        // If keychain writes failed, the marker tells read() to extract
        // only the ticket. If only the marker failed the ticket is self-describing.
        blocked || replaced
    }

    pub fn erase(&self) -> bool {
        let _ = self.mark("logout");
        let Ok(entry) = self.entry() else {
            return false;
        };
        if !matches!(entry.delete_credential(), Ok(()) | Err(Error::NoEntry)) {
            return false;
        }
        fs::remove_file(&self.marker).is_ok() || !self.marker.try_exists().unwrap_or(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic Base64-alphabet fixture, never sent to a service.
    fn credential() -> String {
        format!("stoat.login.v1:{}:{}", "A".repeat(43), "Q".repeat(43))
    }

    fn unavailable(vault: &Vault) {
        vault
            .mock
            .get_credential()
            .downcast_ref::<keyring::mock::MockCredential>()
            .unwrap()
            .set_error(Error::Invalid("store".into(), "locked".into()));
    }

    #[test]
    fn fresh_launch_never_touches_the_vault() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::for_workspace(&dir.path().join("workspace.json"));
        unavailable(&vault);
        assert!(matches!(vault.read(false), Record::Empty));
        // The mock's one-shot error was not consumed by read(false).
        assert!(!vault.save(&credential()));
        assert!(!vault.marker.exists());
        assert!(vault.save(&credential()));
        assert_eq!(fs::read_to_string(&vault.marker).unwrap(), "login");
        assert!(matches!(vault.read(false),Record::Credential(value) if *value==credential()));
    }

    #[test]
    fn cancelled_os_prompt_requires_an_explicit_retry() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::for_workspace(&dir.path().join("workspace.json"));
        assert!(vault.save(&credential()));
        unavailable(&vault);
        assert!(matches!(vault.read(false), Record::Locked));
        assert!(matches!(vault.read(false), Record::Locked));
        assert!(matches!(vault.read(true), Record::Credential(_)));
        assert!(matches!(vault.read(false), Record::Credential(_)));
    }

    #[test]
    fn interrupted_logout_cannot_turn_into_a_restored_session() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::for_workspace(&dir.path().join("workspace.json"));
        let ticket = Account::logout_ticket_from_credentials(&credential()).unwrap();
        assert!(vault.save(&credential()));
        assert!(!vault.replace_with_ticket(&credential()));
        unavailable(&vault);
        assert!(vault.replace_with_ticket(&ticket));
        assert_eq!(fs::read_to_string(&vault.marker).unwrap(), "logout");
        assert!(matches!(vault.read(false),Record::Ticket(value) if *value==*ticket));
        assert!(vault.replace_with_ticket(&ticket));
        assert!(vault.mock.get_password().unwrap() == *ticket);
        vault.mark("login").unwrap();
        assert!(matches!(vault.read(false),Record::Ticket(value) if *value==*ticket));
        assert!(vault.erase());
        assert!(matches!(vault.read(false), Record::Empty));
        assert!(matches!(vault.mock.get_password(), Err(Error::NoEntry)));
    }
}
