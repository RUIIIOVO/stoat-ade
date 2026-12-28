//! Sessions are independent of pairing credentials. Use a separate entry in
//! the OS vault. Never serialize a session or a pending sign-out into a view,
//! workspace, settings export or log.
use super::{Error, http};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ring::{
    aead::{AES_256_GCM, LessSafeKey, UnboundKey},
    digest::{SHA256, digest},
};
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

const SESSION: &str = "https://api.stoatade.com/v1/session";
const LOGIN: &str = "https://api.stoatade.com/login";
const CREDENTIAL: &str = "stoat.login.v1:";
const TICKET: &str = "stoat.logout.v1:";
const MAX_RESPONSE: usize = 4096;
const SESSION_TTL: u64 = 30 * 86400;

pub type SessionJob = mpsc::Receiver<Result<Arc<Account>, Error>>;
pub type LogoutJob = mpsc::Receiver<Result<(), Error>>;

/// Only these fields are suitable for an account settings display. The
/// account ID is stable across email and third-party authentication methods.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct AccountProfile {
    pub id: String,
    pub email_hint: String,
    /// Third-party identities linked to this account, independent of email OTP.
    pub providers: Vec<String>,
    /// Older servers do not advertise manual linking.
    #[serde(default)]
    pub linkable: Vec<String>,
    pub email_enabled: bool,
    /// Absolute expiration according to the server, in UTC Unix seconds.
    pub expires_at: u64,
}

pub(super) fn sha256_hex(data: &[u8]) -> String {
    digest(&SHA256, data)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

// If an in-flight exchange reached the server just before cancellation,
// dropping an unread result must also revoke the orphaned device session.
struct Unclaimed(Option<Arc<Account>>);
impl Drop for Unclaimed {
    fn drop(&mut self) {
        if let Some(account) = self.0.take() {
            drop(account.logout());
        }
    }
}

pub struct Login {
    pub url: String,
    pub check: String,
    result: mpsc::Receiver<Result<Unclaimed, Error>>,
    waiting: Arc<AtomicBool>,
    proof: Arc<Zeroizing<String>>,
}
impl Drop for Login {
    fn drop(&mut self) {
        // Stop polling even offline. Only the device holds the proof.
        // The browser alone cannot create an account or attach an identity.
        if self.waiting.swap(false, Ordering::AcqRel)
            && let Ok(rt) = crate::transport::runtime()
        {
            let header = Zeroizing::new(format!("Cancel {}", self.proof.as_str()));
            rt.spawn(async move {
                let _ = revoke(header).await;
            });
        }
    }
}
impl Login {
    pub fn begin() -> Result<Self, Error> {
        let mut seed = Zeroizing::new([0; 32]);
        getrandom::fill(&mut *seed).map_err(|_| Error::Invalid)?;
        let proof = Arc::new(Zeroizing::new(B64.encode(&seed[..])));
        let challenge = sha256_hex(proof.as_bytes());
        let (sender, result) = mpsc::channel();
        let waiting = Arc::new(AtomicBool::new(true));
        let active = waiting.clone();
        let device_proof = proof.clone();
        crate::transport::runtime()
            .map_err(|_| Error::Offline)?
            .spawn(async move {
                let outcome =
                    tokio::time::timeout(Duration::from_secs(600), login(&device_proof, &active))
                        .await
                        .unwrap_or(Err(Error::Code));
                active.store(false, Ordering::Release);
                let _ = sender.send(outcome.map(|account| Unclaimed(Some(account))));
            });
        Ok(Self {
            check: challenge[..8].to_ascii_uppercase(),
            url: format!("{LOGIN}?request={challenge}"),
            result,
            waiting,
            proof,
        })
    }
    pub fn poll(&self) -> Option<Result<Arc<Account>, Error>> {
        match self.result.try_recv() {
            Ok(reply) => Some(reply.and_then(|mut account| account.0.take().ok_or(Error::Invalid))),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Err(Error::Offline)),
        }
    }
}

async fn login(proof: &str, waiting: &AtomicBool) -> Result<Arc<Account>, Error> {
    let http = http()?;
    let mut failures = 0;
    loop {
        tokio::time::sleep(Duration::from_secs(3)).await;
        if !waiting.load(Ordering::Acquire) {
            return Err(Error::Code);
        }
        let response = match http.post(SESSION).bearer_auth(proof).send().await {
            Ok(r) => r,
            Err(_) if failures < 2 => {
                failures += 1;
                continue;
            }
            Err(_) => return Err(Error::Offline),
        };
        if response.status() == reqwest::StatusCode::ACCEPTED {
            failures = 0;
            continue;
        }
        return read_session(response, None, Arc::new(AtomicBool::new(true))).await;
    }
}

fn valid_secret(secret: &str) -> bool {
    let mut bytes = Zeroizing::new([0u8; 32]);
    secret.len() == 43
        && B64
            .decode_slice(secret, &mut bytes[..])
            .is_ok_and(|n| n == 32)
}

fn split_credential(value: &str) -> Result<(&str, &str), Error> {
    value
        .strip_prefix(CREDENTIAL)
        .and_then(|s| s.split_once(':'))
        .filter(|(token, ticket)| valid_secret(token) && valid_secret(ticket) && token != ticket)
        .ok_or(Error::Invalid)
}

pub struct Account {
    pub(super) token: Zeroizing<String>,
    pub(super) key: LessSafeKey,
    ticket: Zeroizing<String>,
    profile: AccountProfile,
    valid_until: Instant,
    active: Arc<AtomicBool>,
}
impl Account {
    // Refreshing the profile preserves this guard. Signing in again does
    // not, even if the next account happens to have the same ID.
    pub(crate) fn same_session(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.active, &other.active)
    }

    pub fn profile(&self) -> &AccountProfile {
        &self.profile
    }

    /// The server enforces expiration. The monotonic deadline avoids depending
    /// on the local clock while a session is open.
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire) && Instant::now() < self.valid_until
    }

    pub(super) fn deactivate(&self) {
        self.active.store(false, Ordering::Release);
    }

    /// Store only in the secure OS vault, separately from the phone pairing
    /// key. Contains no preference encryption key or personal data.
    /// Never save a live token from a stale handle after local sign-out.
    pub fn credentials(&self) -> Zeroizing<String> {
        if !self.is_active() {
            return self.logout_ticket();
        }
        Zeroizing::new(format!(
            "{CREDENTIAL}{}:{}",
            self.token.as_str(),
            self.ticket.as_str()
        ))
    }

    /// Validate the secure-store credential on the server before using it.
    /// Error::Code means expired or revoked. Preserve credentials on network
    /// errors and allow offline, signed-out use of the local workspace.
    pub fn restore(credential: &str) -> Result<SessionJob, Error> {
        let (token, ticket) = split_credential(credential)?;
        restore(
            Zeroizing::new(token.to_owned()),
            Zeroizing::new(ticket.to_owned()),
            Arc::new(AtomicBool::new(true)),
        )
    }

    /// Refresh linked identities without issuing a new session, changing the
    /// stored credential or extending the sign-in deadline.
    pub fn refresh(&self) -> Result<SessionJob, Error> {
        if !self.is_active() {
            return Err(Error::Code);
        }
        restore(self.token.clone(), self.ticket.clone(), self.active.clone())
    }

    pub(super) async fn linked_profile(
        &self,
        response: reqwest::Response,
        provider: &str,
    ) -> Result<Arc<Account>, Error> {
        let updated = read_session(
            response,
            Some((&self.token, &self.ticket)),
            self.active.clone(),
        )
        .await?;
        if updated.profile.id != self.profile.id
            || updated.profile.expires_at != self.profile.expires_at
            || !updated.profile.providers.iter().any(|p| p == provider)
        {
            return Err(Error::Invalid);
        }
        Ok(updated)
    }

    /// Replace the live credential with this delete-only ticket in the vault
    /// before logging out. Never pass it to restore(). Erase it on HTTP success.
    pub fn logout_ticket(&self) -> Zeroizing<String> {
        Zeroizing::new(format!("{TICKET}{}", self.ticket.as_str()))
    }

    /// Allow local logout even when a network failure prevented restoration.
    pub fn logout_ticket_from_credentials(stored: &str) -> Result<Zeroizing<String>, Error> {
        let (_, ticket) = split_credential(stored)?;
        Ok(Zeroizing::new(format!("{TICKET}{ticket}")))
    }

    /// A pending sign-out may replace the credential in the same vault entry.
    /// Check this before attempting to restore a saved value.
    pub fn is_logout_ticket(stored: &str) -> bool {
        stored.strip_prefix(TICKET).is_some_and(valid_secret)
    }

    /// Immediately disable this session and any refresh sharing its state.
    /// Poll the job. On failure show that server revocation is pending and
    /// retain only the delete-only ticket until retry_logout succeeds.
    pub fn logout(&self) -> LogoutJob {
        self.deactivate();
        Self::retry_logout(&self.logout_ticket())
    }

    /// Idempotent even if the previous request succeeded but its reply was lost.
    pub fn retry_logout(ticket: &str) -> LogoutJob {
        let (tx, rx) = mpsc::channel();
        let Some(value) = ticket.strip_prefix(TICKET).filter(|s| valid_secret(s)) else {
            let _ = tx.send(Err(Error::Invalid));
            return rx;
        };
        let Ok(rt) = crate::transport::runtime() else {
            let _ = tx.send(Err(Error::Offline));
            return rx;
        };
        let header = Zeroizing::new(format!("Revoke {value}"));
        rt.spawn(async move {
            let result = revoke(header).await;
            if tx.send(result).is_err() && result.is_err() {
                eprintln!("Stoat sign-out could not confirm server revocation.");
            }
        });
        rx
    }
}

async fn revoke(header: Zeroizing<String>) -> Result<(), Error> {
    use reqwest::header::{AUTHORIZATION, HeaderValue};
    let mut value = HeaderValue::from_str(&header).map_err(|_| Error::Invalid)?;
    value.set_sensitive(true);
    let response = http()?
        .delete(SESSION)
        .header(AUTHORIZATION, value)
        .send()
        .await
        .map_err(|_| Error::Offline)?;
    match response.status().as_u16() {
        204 => Ok(()),
        429 => Err(Error::Limited),
        _ => Err(Error::Offline),
    }
}

fn restore(
    token: Zeroizing<String>,
    ticket: Zeroizing<String>,
    active: Arc<AtomicBool>,
) -> Result<SessionJob, Error> {
    let (tx, rx) = mpsc::channel();
    crate::transport::runtime()
        .map_err(|_| Error::Offline)?
        .spawn(async move {
            let result = async {
                if !active.load(Ordering::Acquire) {
                    return Err(Error::Code);
                }
                let response = http()?
                    .get(SESSION)
                    .bearer_auth(token.as_str())
                    .send()
                    .await
                    .map_err(|_| Error::Offline)?;
                read_session(response, Some((&token, &ticket)), active).await
            }
            .await;
            let _ = tx.send(result);
        });
    Ok(rx)
}

async fn read_session(
    mut response: reqwest::Response,
    stored: Option<(&str, &str)>,
    active: Arc<AtomicBool>,
) -> Result<Arc<Account>, Error> {
    match response.status().as_u16() {
        200 => {}
        401 | 410 => {
            active.store(false, Ordering::Release);
            return Err(Error::Code);
        }
        429 => return Err(Error::Limited),
        _ => return Err(Error::Offline),
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(MAX_RESPONSE));
    while let Some(chunk) = response.chunk().await.map_err(|_| Error::Offline)? {
        if bytes.len() + chunk.len() > MAX_RESPONSE {
            return Err(Error::Invalid);
        }
        bytes.extend_from_slice(&chunk);
    }
    decode(&bytes, stored, active)
}

fn decode(
    bytes: &[u8],
    stored: Option<(&str, &str)>,
    active: Arc<AtomicBool>,
) -> Result<Arc<Account>, Error> {
    #[derive(Deserialize)]
    struct Wire<'a> {
        #[serde(borrow)]
        token: Option<&'a str>,
        #[serde(borrow)]
        ticket: Option<&'a str>,
        ticket_hash: &'a str,
        key: &'a str,
        profile: AccountProfile,
        expires_in: u64,
    }
    let data: Wire<'_> = serde_json::from_slice(bytes).map_err(|_| Error::Invalid)?;
    if !active.load(Ordering::Acquire) || data.expires_in == 0 {
        return Err(Error::Code);
    }
    let (token, ticket) = match (stored, data.token, data.ticket) {
        (Some(pair), None, None) => pair,
        (None, Some(token), Some(ticket)) => (token, ticket),
        _ => return Err(Error::Invalid),
    };
    if !valid_secret(token)
        || !valid_secret(ticket)
        || token == ticket
        || sha256_hex(ticket.as_bytes()) != data.ticket_hash
        || data.expires_in > SESSION_TTL
        || data.profile.id.len() != 32
        || !data.profile.id.bytes().all(|x| x.is_ascii_hexdigit())
        || data.profile.email_hint.is_empty()
        || data.profile.email_hint.len() > 260
        || data.profile.email_hint.chars().any(char::is_control)
        || data
            .profile
            .providers
            .iter()
            .chain(data.profile.linkable.iter())
            .any(|s| !matches!(s.as_str(), "google" | "github"))
    {
        return Err(Error::Invalid);
    }
    let secret = Zeroizing::new(B64.decode(data.key).map_err(|_| Error::Invalid)?);
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &secret).map_err(|_| Error::Invalid)?);
    Ok(Arc::new(Account {
        token: Zeroizing::new(token.to_owned()),
        ticket: Zeroizing::new(ticket.to_owned()),
        key,
        profile: data.profile,
        valid_until: Instant::now() + Duration::from_secs(data.expires_in),
        active,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cloud::{self, Action},
        preferences::Preferences,
    };
    use serde_json::{Value, json};

    fn random() -> String {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).unwrap();
        B64.encode(bytes)
    }

    fn wire() -> Value {
        let ticket = random();
        json!({
            "token":random(), "ticket":ticket, "ticket_hash":sha256_hex(ticket.as_bytes()),
            "profile":{"id":"af".repeat(16),"email_hint":"s***@example.org",
                "providers":["github","google"],"email_enabled":true,"expires_at":1_900_000_000},
            "key":random(), "expires_in":SESSION_TTL
        })
    }

    fn account(wire: &Value) -> Arc<Account> {
        decode(
            wire.to_string().as_bytes(),
            None,
            Arc::new(AtomicBool::new(true)),
        )
        .unwrap()
    }

    #[test]
    fn linking_is_opt_in_and_requires_a_live_session_and_an_available_method() {
        let legacy = account(&wire());
        assert!(legacy.profile().linkable.is_empty());
        assert!(matches!(legacy.link("github"), Err(Error::Conflict)));
        assert!(matches!(legacy.link("email"), Err(Error::Invalid)));
        let mut data = wire();
        data["profile"]["providers"] = json!(["google"]);
        data["profile"]["linkable"] = json!(["github"]);
        let user = account(&data);
        assert!(matches!(user.link("google"), Err(Error::Conflict)));
        user.deactivate();
        assert!(matches!(user.link("github"), Err(Error::Code)));
    }

    #[test]
    fn secure_record_and_revoke_ticket_are_distinct() {
        let issued = wire();
        let account = account(&issued);
        let flags = serde_json::to_string(account.profile()).unwrap();
        let stored = account.credentials();
        let ticket = account.logout_ticket();
        for key in ["key", "token", "ticket"] {
            assert!(!flags.contains(issued[key].as_str().unwrap()));
        }
        assert!(!stored.contains(issued["key"].as_str().unwrap()));
        assert!(!stored.contains("example.org"));
        assert!(!ticket.contains(issued["token"].as_str().unwrap()));
        assert!(Account::logout_ticket_from_credentials(&stored).unwrap() == ticket);
        assert!(Account::is_logout_ticket(&ticket));
        assert!(!Account::is_logout_ticket(&stored));
        assert!(matches!(Account::restore(&ticket), Err(Error::Invalid)));
        assert_eq!(
            Account::retry_logout(&stored).recv().unwrap(),
            Err(Error::Invalid)
        );
    }

    #[test]
    fn restore_requires_the_correct_vault_entry_and_sessions_expire() {
        let mut data = wire();
        let account = account(&data);
        let stored = account.credentials();
        let (token, ticket) = split_credential(&stored).unwrap();
        data.as_object_mut().unwrap().remove("token");
        data.as_object_mut().unwrap().remove("ticket");
        let response = data.to_string();
        let restore = |body: &str, value: &str| {
            decode(
                body.as_bytes(),
                Some((token, value)),
                account.active.clone(),
            )
        };
        let restored = restore(&response, ticket).unwrap();
        assert!(restored.credentials() == stored);
        assert!(matches!(restore(&response, &random()), Err(Error::Invalid)));
        data["expires_in"] = 0.into();
        assert!(matches!(
            restore(&data.to_string(), ticket),
            Err(Error::Code)
        ));
        account.deactivate();
        assert!(!restored.is_active());
        assert!(Account::is_logout_ticket(&restored.credentials()));
        assert!(matches!(
            cloud::start(&restored, Action::Download),
            Err(Error::Code)
        ));
        assert!(matches!(restored.refresh(), Err(Error::Code)));
        assert!(matches!(restore(&response, ticket), Err(Error::Code)));
    }

    #[test]
    fn sync_routing_never_accepts_a_late_response_from_a_different_session() {
        use crate::sync::{Device, Engine, Status};
        let user = account(&wire());
        let replacement = account(&wire());
        assert_eq!(user.profile().id, replacement.profile().id);
        let local = Preferences {
            version: 1,
            shortcuts: Default::default(),
            language: "en".into(),
            theme: "auto".into(),
            chat_size: 16,
            terminal_size: 14,
            line_height: 1.5,
            cursor: "bar".into(),
            ligatures: false,
            start_terminal: false,
        };
        let mut sync = Engine::new(Device::mobile(), None);
        // No foreground means no dispatch to a live server.
        assert!(sync.poll(Some(&user), &local, false, |_| panic!()));
        assert!(sync.restore(&user, local.clone(), 1, 2));
        assert!(sync.poll(Some(&replacement), &local, false, |_| panic!()));
        assert_eq!(sync.status(), Status::Idle);
        assert!(!sync.restore(&user, local.clone(), 1, 2));
        replacement.deactivate();
        assert!(sync.poll(Some(&replacement), &local, false, |_| panic!()));
        assert!(sync.record().is_none());
    }

    #[test]
    fn deferred_history_never_executes_after_switching_accounts() {
        use crate::sync::{Device, Engine, HistoryAction, HistoryView};
        let user = account(&wire());
        let other = account(&wire());
        let local = Preferences {
            version: 1,
            shortcuts: Default::default(),
            language: "en".into(),
            theme: "auto".into(),
            chat_size: 16,
            terminal_size: 14,
            line_height: 1.5,
            cursor: "bar".into(),
            ligatures: false,
            start_terminal: false,
        };
        let mut sync = Engine::new(Device::mobile(), None);
        assert!(!sync.history(HistoryAction::List));
        sync.poll(Some(&user), &local, true, |_| panic!());
        assert!(!sync.history(HistoryAction::Enable { id: 1 }));
        assert!(!sync.history(HistoryAction::ConfirmDisableAndErase { id: 1 }));
        assert!(sync.history(HistoryAction::List));
        assert!(!sync.history(HistoryAction::List));
        assert!(!sync.request());
        assert!(matches!(sync.view().history, Some(HistoryView::Loading)));
        assert_eq!(sync.next_wake(), Some(Duration::ZERO));
        // A new session arrives before a network request can be dispatched.
        sync.poll(Some(&other), &local, false, |_| panic!());
        assert!(sync.view().history.is_none());
        assert_eq!(sync.next_wake(), None);
        assert!(!sync.history(HistoryAction::List));
        sync.poll(Some(&other), &local, true, |_| panic!());
        assert!(sync.history(HistoryAction::List));
        assert!(sync.history(HistoryAction::Close));
        assert!(sync.request());
        assert!(!sync.history(HistoryAction::List));
    }

    #[test]
    fn account_settings_survive_new_login_sessions() {
        let first = wire();
        let mut next = wire();
        next["key"] = first["key"].clone();
        let a = account(&first);
        let b = account(&next);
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
        let restore = |source| {
            cloud::prepare(
                &b,
                Action::Restore {
                    preferences: p.clone(),
                    head: 9,
                    source,
                },
            )
        };
        assert!(matches!(restore(9), Err(Error::Invalid)));
        let (request, next) = restore(2).unwrap();
        assert_eq!(next, Some(10));
        let request = request.build().unwrap();
        assert_eq!(request.url().path(), "/v1/preferences/history/2");
        assert_eq!(request.method(), reqwest::Method::PUT);
        assert_eq!(request.headers()["if-match"], r#""9""#);
        let body = request.body().unwrap().as_bytes().unwrap().to_vec();
        assert_eq!(a.open(body, 10).unwrap(), p);
    }
}
