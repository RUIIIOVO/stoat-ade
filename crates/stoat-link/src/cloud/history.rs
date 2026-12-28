//! Optional encrypted preference history. Reading the catalog never enables it.
//! Jobs carry no login or pairing secrets. Discard a catalog or preview after an
//! account change, then request a fresh catalog before offering any actions.

use super::{Account, Error, URL, http};
use crate::preferences::Preferences;
use reqwest::{RequestBuilder, header};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Weak, mpsc};

pub const MAX_VERSIONS: usize = 20;
pub const RETENTION_DAYS: u64 = 30;
const MAX_AGE: u64 = RETENTION_DAYS * 86400;
const MAX_REVISION: u64 = 999_999_999_999_999;
pub type Job<T> = mpsc::Receiver<Result<T, Error>>;

/// Archive times are Unix seconds from the service, not the device clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Version {
    pub revision: u64,
    pub archived_at: u64,
    pub expires_at: u64,
}

#[derive(Clone, Deserialize)]
struct Metadata {
    enabled: bool,
    current_revision: u64,
    versions: Vec<Version>,
}

impl Metadata {
    fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let value: Self = serde_json::from_slice(bytes).map_err(|_| Error::Invalid)?;
        if value.current_revision > MAX_REVISION
            || value.versions.len() > MAX_VERSIONS
            || (!value.enabled && !value.versions.is_empty())
        {
            return Err(Error::Invalid);
        }
        let mut previous = value.current_revision;
        for item in &value.versions {
            if item.revision == 0
                || item.revision >= previous
                || item.archived_at == 0
                || item.expires_at.checked_sub(item.archived_at) != Some(MAX_AGE)
            {
                return Err(Error::Invalid);
            }
            previous = item.revision;
        }
        Ok(value)
    }
}

#[derive(Clone)]
pub struct Catalog {
    owner: Weak<Account>,
    etag: String,
    data: Metadata,
}

#[derive(Clone)]
pub struct Preview {
    owner: Weak<Account>,
    current: u64,
    version: Version,
    preferences: Preferences,
}

/// Returns the actual data acknowledged by the service for the new baseline.
#[derive(Clone)]
pub struct Restored {
    owner: Weak<Account>,
    pub revision: u64,
    pub preferences: Preferences,
}

fn check(owner: &Weak<Account>, account: &Arc<Account>) -> Result<(), Error> {
    if !account.is_active() {
        return Err(Error::Code);
    }
    if !owner.ptr_eq(&Arc::downgrade(account)) {
        // The UI changed sessions. Do not invalidate the new login.
        return Err(Error::Conflict);
    }
    Ok(())
}

fn spawn<T: Send + 'static, F: Future<Output = Result<T, Error>> + Send + 'static>(
    account: &Arc<Account>,
    op: impl FnOnce(Arc<Account>) -> F + Send + 'static,
) -> Result<Job<T>, Error> {
    if !account.is_active() {
        return Err(Error::Code);
    }
    let account = account.clone();
    let (tx, rx) = mpsc::channel();
    crate::transport::runtime()
        .map_err(|_| Error::Offline)?
        .spawn(async move {
            let result = op(account.clone()).await;
            let _ = tx.send(if account.is_active() {
                result
            } else {
                Err(Error::Code)
            });
        });
    Ok(rx)
}

async fn exchange(
    account: &Account,
    request: RequestBuilder,
    limit: usize,
) -> Result<(String, Vec<u8>), Error> {
    if !account.is_active() {
        return Err(Error::Code);
    }
    let mut response = request
        .bearer_auth(account.token.as_str())
        .send()
        .await
        .map_err(|_| Error::Offline)?;
    match response.status().as_u16() {
        200 => {}
        401 => {
            account.deactivate();
            return Err(Error::Code);
        }
        404 => return Err(Error::Missing),
        409 | 412 | 428 => return Err(Error::Conflict),
        429 => return Err(Error::Limited),
        400 | 413 => return Err(Error::Invalid),
        _ => return Err(Error::Offline),
    }
    let tag = response
        .headers()
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .filter(|tag| tag.len() <= 96 && tag.starts_with('"') && tag.ends_with('"'))
        .ok_or(Error::Invalid)?
        .to_owned();
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Error::Offline)? {
        if chunk.len() > limit - data.len() {
            return Err(Error::Invalid);
        }
        data.extend_from_slice(&chunk);
    }
    Ok((tag, data))
}

/// Fetch only policy and dates. A missing endpoint (e.g. an older server) is
/// reported as Missing, not silently treated as opt-in.
pub fn list(account: &Arc<Account>) -> Result<Job<Catalog>, Error> {
    spawn(account, |owner| async move {
        let req = http()?.get(format!("{URL}/history"));
        read_catalog(&owner, req).await
    })
}

async fn read_catalog(account: &Arc<Account>, request: RequestBuilder) -> Result<Catalog, Error> {
    let (etag, bytes) = exchange(account, request, 4096).await?;
    if !etag
        .strip_prefix("\"history-")
        .and_then(|tag| tag.strip_suffix('"'))
        .is_some_and(|scope| scope.len() == 64 && scope.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(Error::Invalid);
    }
    Ok(Catalog {
        owner: Arc::downgrade(account),
        etag,
        data: Metadata::parse(&bytes)?,
    })
}

impl Catalog {
    pub fn belongs_to(&self, account: &Arc<Account>) -> bool {
        check(&self.owner, account).is_ok()
    }
    pub fn enabled(&self) -> bool {
        self.data.enabled
    }
    /// Zero when no preferences have ever been uploaded.
    pub fn current_revision(&self) -> u64 {
        self.data.current_revision
    }
    pub fn versions(&self) -> &[Version] {
        &self.data.versions
    }

    /// Call only on an explicit opt-in. No earlier snapshots are backfilled.
    pub fn enable(&self, account: &Arc<Account>) -> Result<Job<Self>, Error> {
        self.change(account, true)
    }

    /// Call only after confirming permanent history erasure with the user.
    /// A concurrent edit or policy change requires a new catalog and consent.
    pub fn confirm_disable_and_erase(&self, account: &Arc<Account>) -> Result<Job<Self>, Error> {
        self.change(account, false)
    }

    fn change(&self, account: &Arc<Account>, enable: bool) -> Result<Job<Self>, Error> {
        check(&self.owner, account)?;
        if self.enabled() == enable {
            return Err(Error::Conflict);
        }
        let tag = self.etag.clone();
        spawn(account, move |owner| async move {
            let endpoint = format!("{URL}/history");
            let req = if enable {
                http()?.put(endpoint)
            } else {
                http()?
                    .delete(endpoint)
                    .header("X-Stoat-Confirm", "disable-and-erase")
            };
            let next = read_catalog(&owner, req.header(header::IF_MATCH, tag)).await?;
            if next.enabled() != enable || !next.versions().is_empty() {
                return Err(Error::Invalid);
            }
            Ok(next)
        })
    }

    /// Read one archived document. Never mutate the active settings here.
    pub fn preview(&self, account: &Arc<Account>, revision: u64) -> Result<Job<Preview>, Error> {
        check(&self.owner, account)?;
        let version = *self
            .versions()
            .iter()
            .find(|v| v.revision == revision)
            .ok_or(Error::Missing)?;
        let current = self.current_revision();
        spawn(account, move |owner| async move {
            let req = http()?.get(format!("{URL}/history/{revision}"));
            let (tag, data) = exchange(&owner, req, Preferences::LIMIT + 28).await?;
            if tag != format!(r#""{revision}""#) {
                return Err(Error::Invalid);
            }
            Ok(Preview {
                owner: Arc::downgrade(&owner),
                current,
                version,
                preferences: owner.open(data, revision)?,
            })
        })
    }
}

impl Preview {
    pub fn belongs_to(&self, account: &Arc<Account>) -> bool {
        check(&self.owner, account).is_ok()
    }
    pub fn version(&self) -> Version {
        self.version
    }
    pub fn current_revision(&self) -> u64 {
        self.current
    }
    pub fn preferences(&self) -> &Preferences {
        &self.preferences
    }

    /// First compare against current local AND cloud values. Build the approved
    /// document with the sync engine, preserving excluded settings and other
    /// platforms' shortcuts. Never auto-retry a restore after Conflict or Missing.
    pub fn confirm_restore(
        &self,
        account: &Arc<Account>,
        approved: Preferences,
    ) -> Result<Job<Restored>, Error> {
        check(&self.owner, account)?;
        let current = self.current;
        if current >= MAX_REVISION {
            return Err(Error::Conflict);
        }
        let source = self.version.revision;
        spawn(account, move |owner| async move {
            let revision = current + 1;
            let req = http()?
                .put(format!("{URL}/history/{source}"))
                .header(header::IF_MATCH, format!(r#""{current}""#))
                .body(owner.seal(&approved, revision)?);
            let (tag, _) = exchange(&owner, req, 0).await?;
            if tag != format!(r#""{revision}""#) {
                return Err(Error::Invalid);
            }
            Ok(Restored {
                owner: Arc::downgrade(&owner),
                revision,
                preferences: approved,
            })
        })
    }
}

impl Restored {
    pub fn belongs_to(&self, account: &Arc<Account>) -> bool {
        check(&self.owner, account).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn history_metadata_is_bounded_and_separate_from_the_current_revision() {
        let version =
            |revision: u64| json!({"revision":revision,"archived_at":100,"expires_at":100+MAX_AGE});
        let read = |enabled: bool, current: u64, versions: Vec<serde_json::Value>| {
            Metadata::parse(
                &serde_json::to_vec(&json!({
                    "enabled":enabled, "current_revision":current, "versions":versions
                }))
                .unwrap(),
            )
        };
        assert!(!read(false, 0, vec![]).unwrap().enabled);
        let entries: Vec<_> = (1..=20).rev().map(version).collect();
        let catalog = read(true, 21, entries.clone()).unwrap();
        assert_eq!(catalog.versions.len(), MAX_VERSIONS);
        assert_eq!(catalog.versions[0].revision, 20);
        assert!(read(false, 21, entries).is_err());
        assert!(read(true, 22, (1..=21).rev().map(version).collect()).is_err());
        for bad in [
            vec![version(0)],
            vec![version(3)],
            vec![version(2), version(2)],
            vec![version(1), version(2)],
        ] {
            assert!(read(true, 3, bad).is_err());
        }
        let mut invalid_date = version(2);
        invalid_date["expires_at"] = json!(95);
        assert!(read(true, 3, vec![invalid_date]).is_err());
    }
}
