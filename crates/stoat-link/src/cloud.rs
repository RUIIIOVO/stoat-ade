//! The native app owns a single-use proof; the external browser only sees
//! its challenge. Device authorization never grants terminal access.
use crate::preferences::Preferences;
use ring::aead::{Aad, Nonce};
use std::{sync::mpsc, time::Duration};
pub mod history;
mod linking;
mod session;
pub use linking::{LINK_URL, LinkEvent, ProviderLink};
pub use session::{Account, AccountProfile, Login, LogoutJob, SessionJob};

const URL: &str = "https://api.stoatade.com/v1/preferences";
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Error {
    Code,
    Offline,
    Conflict,
    Invalid,
    Limited,
    Missing,
}
impl Error {
    pub fn status(self) -> &'static str {
        match self {
            Error::Code => "code",
            Error::Offline => "offline",
            Error::Conflict => "conflict",
            Error::Invalid => "invalid",
            Error::Limited => "limited",
            Error::Missing => "missing",
        }
    }
}

impl Account {
    fn seal(&self, prefs: &Preferences, version: u64) -> Result<Vec<u8>, Error> {
        let mut nonce = [0; 12];
        getrandom::fill(&mut nonce).map_err(|_| Error::Invalid)?;
        let mut data = prefs.json().into_bytes();
        if Preferences::parse(&data).is_none() {
            return Err(Error::Invalid);
        }
        self.key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(version.to_be_bytes()),
                &mut data,
            )
            .map_err(|_| Error::Invalid)?;
        let mut out = nonce.to_vec();
        out.extend(data);
        Ok(out)
    }
    fn open(&self, mut data: Vec<u8>, version: u64) -> Result<Preferences, Error> {
        if data.len() <= 28 || data.len() > Preferences::LIMIT + 28 {
            return Err(Error::Invalid);
        }
        let (nonce, payload) = data.split_at_mut(12);
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| Error::Invalid)?;
        let text = self
            .key
            .open_in_place(nonce, Aad::from(version.to_be_bytes()), payload)
            .map_err(|_| Error::Invalid)?;
        Preferences::parse(text).ok_or(Error::Invalid)
    }
}

pub(crate) fn http() -> Result<reqwest::Client, Error> {
    let config = iroh::tls::CaTlsConfig::embedded()
        .client_config(iroh::tls::default_provider())
        .map_err(|_| Error::Offline)?;
    reqwest::Client::builder()
        .tls_backend_preconfigured(config)
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|_| Error::Offline)
}
pub enum Action {
    Create(Preferences),
    Upload(Preferences, u64),
    Download,
}
pub struct Reply {
    pub revision: u64,
    pub preferences: Option<Preferences>,
}
pub type Job = mpsc::Receiver<Result<Reply, Error>>;
pub fn start(account: &std::sync::Arc<Account>, action: Action) -> Result<Job, Error> {
    start_cancellable(account, action).map(|(job, _)| job)
}

pub(crate) fn start_cancellable(
    account: &std::sync::Arc<Account>,
    action: Action,
) -> Result<(Job, tokio::task::AbortHandle), Error> {
    if !account.is_active() {
        return Err(Error::Code);
    }
    let account = account.clone();
    let (tx, rx) = mpsc::channel();
    let task = crate::transport::runtime()
        .map_err(|_| Error::Offline)?
        .spawn(async move {
            let result = exchange(&account, action).await;
            let _ = tx.send(if account.is_active() {
                result
            } else {
                Err(Error::Code)
            });
        });
    Ok((rx, task.abort_handle()))
}
async fn exchange(account: &Account, action: Action) -> Result<Reply, Error> {
    let http = http()?;
    let (req, expected) = match action {
        Action::Create(p) => (
            http.put(URL)
                .header("If-None-Match", "*")
                .body(account.seal(&p, 1)?),
            Some(1),
        ),
        Action::Upload(p, n) => {
            if n == 0 || n >= 1_000_000_000_000_000 {
                return Err(Error::Conflict);
            }
            (
                http.put(URL)
                    .header("If-Match", format!(r#""{n}""#))
                    .body(account.seal(&p, n + 1)?),
                Some(n + 1),
            )
        }
        Action::Download => (http.get(URL), None),
    };
    if !account.is_active() {
        return Err(Error::Code);
    }
    let mut response = req
        .bearer_auth(account.token.as_str())
        .send()
        .await
        .map_err(|_| Error::Offline)?;
    match response.status().as_u16() {
        200 | 201 => {}
        401 => {
            account.deactivate();
            return Err(Error::Code);
        }
        412 => return Err(Error::Conflict),
        404 => return Err(Error::Missing),
        429 => return Err(Error::Limited),
        _ => return Err(Error::Offline),
    }
    let revision = response
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix('"')?.strip_suffix('"')?.parse::<u64>().ok())
        .filter(|n| *n > 0 && *n < 1_000_000_000_000_000)
        .ok_or(Error::Invalid)?;
    if let Some(n) = expected {
        if n != revision {
            return Err(Error::Invalid);
        }
        return Ok(Reply {
            revision,
            preferences: None,
        });
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Error::Offline)? {
        if bytes.len() + chunk.len() > Preferences::LIMIT + 28 {
            return Err(Error::Invalid);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(Reply {
        revision,
        preferences: Some(account.open(bytes, revision)?),
    })
}
