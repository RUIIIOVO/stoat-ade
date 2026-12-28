//! Attaching a sign-in method requires a live account, the original mailbox
//! and a final browser approval. Only this session can consume that approval.
use super::{Account, Error, http, session::sha256_hex};
use reqwest::Method;
use std::{
    sync::{Arc, mpsc},
    time::Duration,
};
use tokio::sync::oneshot;
use zeroize::Zeroizing;

const API: &str = "https://api.stoatade.com/v1/links";
/// Static navigation only. No device code, session credential or account ID.
pub const LINK_URL: &str = "https://api.stoatade.com/link";

pub enum LinkEvent {
    Ready,
    Finished(Result<Arc<Account>, Error>),
}

pub struct ProviderLink {
    provider: &'static str,
    code: Zeroizing<String>,
    ready: bool,
    events: mpsc::Receiver<LinkEvent>,
    cancel: Option<oneshot::Sender<()>>,
}

impl Drop for ProviderLink {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl ProviderLink {
    pub fn provider(&self) -> &'static str {
        self.provider
    }

    pub fn code(&self) -> Option<&str> {
        (self.ready && self.cancel.is_some()).then_some(self.code.as_str())
    }

    pub fn cancelling(&self) -> bool {
        self.cancel.is_none()
    }

    // Stop polling even if the server cannot be reached. A browser approval
    // alone can never commit a link. An already committed result wins a race.
    pub fn cancel(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
    }

    pub fn poll(&mut self) -> Option<LinkEvent> {
        match self.events.try_recv() {
            Ok(LinkEvent::Ready) => {
                self.ready = true;
                Some(LinkEvent::Ready)
            }
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(LinkEvent::Finished(Err(Error::Offline))),
        }
    }
}

fn device_code() -> Result<Zeroizing<String>, Error> {
    // Ten uniformly selected symbols with easily confused characters omitted.
    const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut bytes = Zeroizing::new([0; 10]);
    getrandom::fill(&mut *bytes).map_err(|_| Error::Invalid)?;
    Ok(Zeroizing::new(
        bytes
            .iter()
            .map(|b| ALPHABET[(b & 31) as usize] as char)
            .collect(),
    ))
}

impl Account {
    pub fn link(self: &Arc<Self>, provider: &str) -> Result<ProviderLink, Error> {
        if !self.is_active() {
            return Err(Error::Code);
        }
        let provider = match provider {
            "google" => "google",
            "github" => "github",
            _ => return Err(Error::Invalid),
        };
        let profile = self.profile();
        if !profile.email_enabled
            || profile.providers.iter().any(|p| p == provider)
            || !profile.linkable.iter().any(|p| p == provider)
        {
            return Err(Error::Conflict);
        }

        let mut code = device_code()?;
        let challenge = sha256_hex(code.as_bytes());
        code.insert(5, '-');
        let (send, events) = mpsc::channel();
        let (cancel, stop) = oneshot::channel();
        let owner = self.clone();
        crate::transport::runtime()
            .map_err(|_| Error::Offline)?
            .spawn(async move {
                let result = tokio::time::timeout(
                    Duration::from_secs(600),
                    run(&owner, provider, challenge, &send, stop),
                )
                .await
                // A response may be lost just as the device commits a link.
                // Report an unknown result instead of a definite cancellation.
                .unwrap_or(Err(Error::Offline));
                let _ = send.send(LinkEvent::Finished(result));
            });
        Ok(ProviderLink {
            provider,
            code,
            ready: false,
            events,
            cancel: Some(cancel),
        })
    }
}

async fn run(
    account: &Account,
    provider: &str,
    challenge: String,
    events: &mpsc::Sender<LinkEvent>,
    mut stop: oneshot::Receiver<()>,
) -> Result<Arc<Account>, Error> {
    let http = http()?;
    let request = |method| async {
        if !account.is_active() {
            return Err(Error::Code);
        }
        let response = http
            .request(method, API)
            .bearer_auth(account.token.as_str())
            .header("X-Stoat-Link", &challenge)
            .header("X-Stoat-Provider", provider)
            .send()
            .await
            .map_err(|_| Error::Offline)?;
        match response.status().as_u16() {
            200..=204 => Ok(response),
            401 => {
                account.deactivate();
                Err(Error::Code)
            }
            409 => Err(Error::Conflict),
            410 => Err(Error::Missing),
            429 => Err(Error::Limited),
            _ => Err(Error::Offline),
        }
    };
    if request(Method::PUT).await?.status().as_u16() != 201 {
        return Err(Error::Invalid);
    }
    let _ = events.send(LinkEvent::Ready);
    let mut failures = 0;
    loop {
        let method = tokio::select! {
            biased;
            _=&mut stop=>Method::DELETE,
            _=tokio::time::sleep(Duration::from_secs(3))=>Method::POST,
        };
        let cancelling = method == Method::DELETE;
        let response = match request(method).await {
            Ok(reply) => reply,
            Err(Error::Offline) if !cancelling && failures < 2 => {
                failures += 1;
                continue;
            }
            Err(e) => return Err(e),
        };
        match response.status().as_u16() {
            200 => return account.linked_profile(response, provider).await,
            202 if !cancelling => failures = 0,
            204 if cancelling => return Err(Error::Missing),
            _ => return Err(Error::Invalid),
        }
    }
}
