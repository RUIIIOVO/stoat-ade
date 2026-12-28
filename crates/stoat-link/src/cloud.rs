//! The native app owns a single-use proof; the external browser only sees
//! its challenge. Device authorization never grants terminal access.
use crate::preferences::Preferences;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use std::{sync::mpsc, time::Duration};
use zeroize::Zeroizing;

const ORIGIN: &str = "https://api.stoatade.com";
const URL: &str = "https://api.stoatade.com/v1/preferences";
const SESSION: &str = "https://api.stoatade.com/v1/session";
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

pub struct Login {
    pub url: String,
    pub check: String,
    result: mpsc::Receiver<Result<std::sync::Arc<Account>, Error>>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Login {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl Login {
    pub fn begin() -> Result<Self, Error> {
        let mut seed = Zeroizing::new([0; 32]);
        getrandom::fill(&mut *seed).map_err(|_| Error::Invalid)?;
        let proof = Zeroizing::new(B64.encode(&seed[..]));
        let challenge = ring::digest::digest(&ring::digest::SHA256, proof.as_bytes())
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let (sender, result) = mpsc::channel();
        let task = crate::transport::runtime()
            .map_err(|_| Error::Offline)?
            .spawn(async move {
                let outcome = tokio::time::timeout(Duration::from_secs(600), login(proof))
                    .await
                    .unwrap_or(Err(Error::Code));
                let _ = sender.send(outcome);
            });
        Ok(Self {
            check: challenge[..8].to_ascii_uppercase(),
            url: format!("{ORIGIN}/login?request={challenge}"),
            result,
            task,
        })
    }
    pub fn poll(&self) -> Option<Result<std::sync::Arc<Account>, Error>> {
        match self.result.try_recv() {
            Ok(reply) => Some(reply),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Err(Error::Offline)),
        }
    }
}
async fn login(proof: Zeroizing<String>) -> Result<std::sync::Arc<Account>, Error> {
    let http = http()?;
    let mut failures = 0;
    loop {
        tokio::time::sleep(Duration::from_secs(3)).await;
        let response = match http.post(SESSION).bearer_auth(proof.as_str()).send().await {
            Ok(r) => r,
            Err(_) if failures < 2 => {
                failures += 1;
                continue;
            }
            Err(_) => return Err(Error::Offline),
        };
        match response.status().as_u16() {
            202 => {
                failures = 0;
                continue;
            }
            429 => return Err(Error::Limited),
            200 if response.content_length().is_some_and(|n| n <= 1024) => {}
            _ => return Err(Error::Offline),
        }
        let bytes = response.bytes().await.map_err(|_| Error::Offline)?;
        #[derive(serde::Deserialize)]
        struct Identity {
            token: String,
            key: String,
        }
        let data: Identity = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
        let secret = Zeroizing::new(
            B64.decode(Zeroizing::new(data.key).as_bytes())
                .map_err(|_| Error::Invalid)?,
        );
        return Account::new(data.token, &secret).map(std::sync::Arc::new);
    }
}
pub struct Account {
    token: Zeroizing<String>,
    key: LessSafeKey,
}
impl Account {
    fn new(token: String, secret: &[u8]) -> Result<Self, Error> {
        let key =
            LessSafeKey::new(UnboundKey::new(&AES_256_GCM, secret).map_err(|_| Error::Invalid)?);
        Ok(Self {
            token: Zeroizing::new(token),
            key,
        })
    }
    pub fn logout(&self) {
        if let Ok(rt) = crate::transport::runtime() {
            let token = self.token.clone();
            rt.spawn(async move {
                if let Ok(http) = http() {
                    let _ = http
                        .delete(SESSION)
                        .bearer_auth(token.as_str())
                        .send()
                        .await;
                }
            });
        }
    }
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
    let account = account.clone();
    let (tx, rx) = mpsc::channel();
    crate::transport::runtime()
        .map_err(|_| Error::Offline)?
        .spawn(async move {
            let _ = tx.send(exchange(account, action).await);
        });
    Ok(rx)
}
async fn exchange(account: std::sync::Arc<Account>, action: Action) -> Result<Reply, Error> {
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
    let mut response = req
        .bearer_auth(account.token.as_str())
        .send()
        .await
        .map_err(|_| Error::Offline)?;
    match response.status().as_u16() {
        200 | 201 => {}
        401 => return Err(Error::Code),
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn account_settings_survive_new_login_sessions() {
        let mut secret = [0; 32];
        getrandom::fill(&mut secret).unwrap();
        let a = Account::new("first".into(), &secret).unwrap();
        let b = Account::new("second".into(), &secret).unwrap();
        let p = Preferences {
            version: 1,
            shortcuts: Default::default(),
            language: "zh".into(),
            theme: "light".into(),
            chat_size: 15,
            terminal_size: 13,
            line_height: 1.25,
            cursor: "block".into(),
            ligatures: false,
            start_terminal: true,
        };
        let data = a.seal(&p, 2).unwrap();
        assert_eq!(b.open(data.clone(), 2).unwrap(), p);
        assert_eq!(b.open(data, 3), Err(Error::Invalid));
        assert!(http().is_ok());
    }
}
