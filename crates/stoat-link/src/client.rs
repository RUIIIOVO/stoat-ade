use crate::{
    LinkPath, LinkStatus, RelayStatus, Request, Response,
    relay::{Profile, automatic::Automatic},
    transport::*,
};
use iroh::{
    Endpoint, SecretKey,
    endpoint::{Connection, presets},
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    net::Ipv4Addr,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::time::timeout;
use zeroize::{Zeroize, Zeroizing};

#[derive(Serialize, Deserialize)]
struct Saved {
    route: Route,
    secret: [u8; 32],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profile: Option<Profile>,
}
impl Drop for Saved {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

#[derive(Clone)]
pub struct Client(Arc<Inner>);
/// A read-only observer for UI threads and platform network callbacks. It
/// neither grants terminal control nor keeps credentials or sockets alive.
#[derive(Clone, Default)]
pub struct LinkMonitor(Weak<Inner>);
impl LinkMonitor {
    pub fn status(&self) -> (LinkStatus, RelayStatus) {
        self.0.upgrade().map_or_else(Default::default, |inner| {
            let client = Client(inner);
            (client.link_status(), client.relay_status())
        })
    }

    pub fn network_change(&self) {
        if let Some(inner) = self.0.upgrade() {
            Client(inner).network_change();
        }
    }
}

struct Inner {
    endpoint: Endpoint,
    route: Route,
    computer: String,
    profile: Option<Profile>,
    connection: Mutex<Option<Connection>>,
    requests: Mutex<()>,
    automatic: Option<Automatic>,
}
impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(conn) = self.connection.get_mut().ok().and_then(Option::take) {
            conn.close(0u32.into(), b"disconnect");
        }
        if let Ok(rt) = runtime() {
            let endpoint = self.endpoint.clone();
            rt.spawn(async move {
                endpoint.close().await;
            });
        }
    }
}

async fn relay_expiration(expires: Option<u64>) {
    use std::time::{SystemTime, UNIX_EPOCH};
    let Some(at) = expires else {
        return std::future::pending().await;
    };
    loop {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let remaining = Duration::from_secs(at).saturating_sub(now);
        if remaining.is_zero() {
            return;
        }
        tokio::time::sleep(remaining.min(Duration::from_secs(3600))).await;
    }
}

async fn connect(
    ep: &Endpoint,
    route: &Route,
    msg: Message,
) -> Result<(Connection, String), String> {
    let target = route.target()?;
    let conn = timeout(Duration::from_secs(12), ep.connect(target, ALPN))
        .await
        .map_err(|_| "offline: cannot reach desktop")?
        .map_err(|_| "offline: secure connection failed")?;
    match exchange(&conn, msg).await? {
        Answer::Welcome { computer } => Ok((conn, computer)),
        _ => Err("invalid: missing authorization".into()),
    }
}

impl Client {
    pub fn uses_relay(code: &str) -> Result<bool, String> {
        let ticket: Ticket = decode(
            code.trim()
                .strip_prefix(PREFIX)
                .ok_or("invalid: expected Stoat pairing code")?,
        )?;
        ticket.route.target()?;
        Ok(ticket.route.relay)
    }

    pub fn pair(code: &str, name: &str) -> Result<Self, String> {
        Self::pair_with_code(code, name, |_| {})
    }
    pub fn pair_with_code(
        code: &str,
        name: &str,
        report: impl FnOnce(String),
    ) -> Result<Self, String> {
        Self::pair_with_config(code, name, None, report)
    }

    pub fn pair_with_config(
        code: &str,
        name: &str,
        config: Option<&str>,
        report: impl FnOnce(String),
    ) -> Result<Self, String> {
        Self::pair_cancellable(code, name, config, Arc::new(AtomicBool::new(false)), report)
    }

    pub fn pair_cancellable(
        code: &str,
        name: &str,
        config: Option<&str>,
        cancelled: Arc<AtomicBool>,
        report: impl FnOnce(String),
    ) -> Result<Self, String> {
        let ticket: Ticket = decode(
            code.trim()
                .strip_prefix(PREFIX)
                .ok_or("invalid: expected Stoat pairing code")?,
        )?;
        if ticket.nonce.len() != 32 {
            return Err("invalid: incorrect pairing code".into());
        }
        let profile = if let Some(host) = &ticket.route.custom {
            let p = Profile::parse(
                config.ok_or("invalid: import the matching private relay configuration first")?,
            )?;
            if &p.url != host {
                return Err("invalid: private relay address mismatch".into());
            }
            Some(p)
        } else {
            None
        };
        let key = SecretKey::generate();
        let id = key.public().to_string();
        report(id[id.len() - 8..].into());
        Self::open(
            ticket.route,
            key,
            profile,
            Some(&|| cancelled.load(Ordering::Acquire)),
            Message::Pair {
                nonce: ticket.nonce,
                name: name.trim().to_string(),
            },
        )
    }
    /// Read only the canonical private origin and local expiry, even when
    /// the expired profile can no longer open a network connection.
    pub fn private_relay(credentials: &str) -> Result<Option<(String, Option<u64>)>, String> {
        let saved: Saved = decode(credentials)?;
        saved.route.target()?;
        match (&saved.route.custom, &saved.profile) {
            (None, None) => Ok(None),
            (Some(origin), Some(p)) if p.url == *origin => Ok(Some((origin.clone(), p.expires_at))),
            _ => Err("invalid: private relay profile mismatch".into()),
        }
    }

    /// Build an in-memory candidate only. Neither endpoint nor route can be
    /// supplied by the JSON import. The caller must get an authenticated
    /// welcome from the saved desktop before replacing its secured credential.
    pub fn renew_private_relay(
        credentials: &str,
        config: &str,
    ) -> Result<Zeroizing<String>, String> {
        let mut saved: Saved = decode(credentials)?;
        saved.route.target()?;
        let profile = saved.profile.as_ref().ok_or("invalid: no private relay")?;
        if saved.route.custom.as_ref() != Some(&profile.url) {
            return Err("invalid: private relay profile mismatch".into());
        }
        saved.profile = Some(profile.replacement(config)?);
        let candidate = Zeroizing::new(encode(&saved));
        if candidate.len() > 16384 {
            return Err("invalid: private relay profile too large".into());
        }
        Ok(candidate)
    }
    pub fn restore(credentials: &str) -> Result<Self, String> {
        Self::resume(credentials, None)
    }
    /// Stop a stale foreground restore promptly, unless a pending device
    /// revocation still needs this connection.
    pub fn restore_cancellable(
        credentials: &str,
        cancelled: impl Fn() -> bool,
    ) -> Result<Self, String> {
        Self::resume(credentials, Some(&cancelled))
    }
    fn resume(credentials: &str, cancelled: Option<&dyn Fn() -> bool>) -> Result<Self, String> {
        let saved: Saved = decode(credentials)?;
        Self::open(
            saved.route.clone(),
            SecretKey::from_bytes(&saved.secret),
            saved.profile.clone(),
            cancelled,
            Message::Resume,
        )
    }
    pub fn relay_url(&self) -> Option<String> {
        self.0.route.custom.clone()
    }

    fn open(
        route: Route,
        key: SecretKey,
        profile: Option<Profile>,
        cancelled: Option<&dyn Fn() -> bool>,
        msg: Message,
    ) -> Result<Self, String> {
        if profile.as_ref().map(|p| &p.url) != route.custom.as_ref() {
            return Err("invalid: missing private relay profile".into());
        }
        route.target()?;
        runtime()?.block_on(async move {
            if cancelled.is_some_and(|signal| signal()) {
                return Err("cancelled".into());
            }
            let mut builder = Endpoint::builder(presets::Minimal).secret_key(key);
            if let Some(p) = &profile {
                builder = p.configure(builder)?;
            } else if route.loopback() {
                builder = builder
                    .clear_ip_transports()
                    .bind_addr((Ipv4Addr::LOCALHOST, 0))
                    .map_err(|_| "offline: local bind failed")?;
            }
            let (endpoint, automatic) = if route.relay && profile.is_none() {
                let (ep, auto) = Automatic::bind(builder, Some(route.id), None).await?;
                (ep, Some(auto))
            } else {
                (
                    builder
                        .bind()
                        .await
                        .map_err(|_| "offline: unable to initialize network")?,
                    None,
                )
            };
            let cancel = async {
                if let Some(cancelled) = cancelled {
                    while !cancelled() {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                } else {
                    std::future::pending::<()>().await;
                }
            };
            let expires = profile.as_ref().and_then(|p| p.expires_at);
            let (conn, computer) = tokio::select! {
                biased;
                _ = cancel => {
                    endpoint.close().await;
                    return Err("cancelled".into());
                }
                _ = relay_expiration(expires) => {
                    endpoint.close().await;
                    return Err("expired: private relay expired".into());
                }
                result = connect(&endpoint, &route, msg) => result?,
            };
            if profile.as_ref().is_some_and(Profile::expired) {
                conn.close(0u32.into(), b"expired");
                endpoint.close().await;
                return Err("expired: private relay expired".into());
            }
            let client = Client(Arc::new(Inner {
                endpoint,
                route,
                computer,
                profile,
                connection: Mutex::new(Some(conn)),
                requests: Mutex::new(()),
                automatic,
            }));
            if expires.is_some() {
                // End idle connections without waiting for the next UI wake,
                // and never keep credentials alive after a manual disconnect.
                let closed = client.0.endpoint.closed();
                let weak = Arc::downgrade(&client.0);
                tokio::spawn(async move {
                    tokio::select! {
                        _ = closed => {},
                        _ = relay_expiration(expires) => {
                            if let Some(inner) = weak.upgrade() {
                                inner.endpoint.close().await;
                            }
                        }
                    }
                });
            }
            Ok(client)
        })
    }
    pub fn computer(&self) -> String {
        self.0.computer.clone()
    }
    /// Protect the returned value in the OS credential store. Never print or log it.
    pub fn credentials(&self) -> String {
        encode(&Saved {
            route: self.0.route.clone(),
            secret: self.0.endpoint.secret_key().to_bytes(),
            profile: self.0.profile.clone(),
        })
    }
    /// Local draft ownership follows both authenticated endpoints, not a
    /// mutable address list, relay token, or the serialized credentials.
    /// Never send this fingerprint to peers, cloud sync, or the UI.
    pub fn pairing_scope(&self) -> String {
        use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
        use ring::digest::{Context, SHA256};
        let mut digest = Context::new(&SHA256);
        digest.update(b"stoat/mobile/pair/v1");
        digest.update(self.0.route.id.as_bytes());
        digest.update(self.0.endpoint.id().as_bytes());
        URL_SAFE_NO_PAD.encode(digest.finish())
    }
    pub fn monitor(&self) -> LinkMonitor {
        LinkMonitor(Arc::downgrade(&self.0))
    }

    /// Non-blocking even while another thread awaits an RPC.
    pub fn link_status(&self) -> LinkStatus {
        let current = self.0.connection.lock().unwrap();
        if let Some(conn) = current.as_ref() {
            return LinkStatus::observe(conn, self.0.profile.is_some());
        }
        if self.0.requests.try_lock().is_err() {
            return LinkStatus {
                path: LinkPath::Reconnecting,
                ..Default::default()
            };
        }
        LinkStatus::default()
    }

    pub fn relay_status(&self) -> RelayStatus {
        if !self.0.route.relay {
            return RelayStatus::default();
        }
        RelayStatus::observe(
            &self.0.endpoint,
            self.0.profile.is_some(),
            self.0
                .automatic
                .as_ref()
                .is_some_and(Automatic::unavailable),
        )
    }

    /// Call on an OS network-change notification (especially Android).
    /// No unacknowledged messages or terminal input are ever replayed.
    pub fn network_change(&self) {
        if let Some(auto) = &self.0.automatic {
            auto.network_change();
        }
        if let Ok(rt) = runtime() {
            let endpoint = self.0.endpoint.clone();
            rt.spawn(async move {
                endpoint.network_change().await;
            });
        }
    }

    /// Serialized calls preserve terminal input order. Never replay a write whose
    /// acknowledgement may have been lost in transit.
    pub fn request(&self, request: Request) -> Result<Response, String> {
        if self.0.profile.as_ref().is_some_and(Profile::expired) {
            return Err("expired: private relay expired".into());
        }
        let _ordered = self
            .0
            .requests
            .lock()
            .map_err(|_| "offline: client closed")?;
        runtime()?.block_on(async {
            let current = {
                let mut slot = self.0.connection.lock().unwrap();
                if let Some(conn) = slot.as_ref() {
                    if conn.close_reason().is_some() {
                        *slot = None;
                    } else if self
                        .0
                        .automatic
                        .as_ref()
                        .is_some_and(|a| a.replace_failed_path(&self.0.endpoint, conn))
                    {
                        // No action is in flight while holding the request gate.
                        // Resume first and deliver this request at most once.
                        conn.close(0u32.into(), b"relay unavailable");
                        *slot = None;
                    }
                }
                slot.clone()
            };
            let conn = match current {
                Some(c) => c,
                None => {
                    let (c, _) = connect(&self.0.endpoint, &self.0.route, Message::Resume).await?;
                    *self.0.connection.lock().unwrap() = Some(c.clone());
                    c
                }
            };
            // An ordered request may have waited for another RPC or a
            // reconnect long enough for this device's own profile to expire.
            if self.0.profile.as_ref().is_some_and(Profile::expired) {
                return Err("expired: private relay expired".into());
            }
            match exchange(&conn, Message::Action(request)).await {
                Ok(Answer::Data(response)) => Ok(response),
                Ok(_) => Err("invalid: unexpected authorization response".into()),
                Err(error) => {
                    if error.starts_with("offline") || error.starts_with("revoked") {
                        conn.close(0u32.into(), b"reset");
                        *self.0.connection.lock().unwrap() = None;
                    }
                    Err(error)
                }
            }
        })
    }
}
