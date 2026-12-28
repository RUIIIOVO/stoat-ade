use crate::{Request, Response, relay::Profile, transport::*};
use iroh::{
    Endpoint, SecretKey,
    endpoint::{Connection, presets},
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    net::Ipv4Addr,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::timeout;
use zeroize::Zeroize;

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
struct Inner {
    endpoint: Endpoint,
    route: Route,
    computer: String,
    profile: Option<Profile>,
    connection: Mutex<Option<Connection>>,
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
            Some(cancelled),
            Message::Pair {
                nonce: ticket.nonce,
                name: name.trim().to_string(),
            },
        )
    }
    pub fn restore(credentials: &str) -> Result<Self, String> {
        let saved: Saved = decode(credentials)?;
        Self::open(
            saved.route.clone(),
            SecretKey::from_bytes(&saved.secret),
            saved.profile.clone(),
            None,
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
        cancelled: Option<Arc<AtomicBool>>,
        msg: Message,
    ) -> Result<Self, String> {
        if profile.as_ref().map(|p| &p.url) != route.custom.as_ref() {
            return Err("invalid: missing private relay profile".into());
        }
        route.target()?;
        runtime()?.block_on(async move {
            let id = key.public();
            let mut builder = Endpoint::builder(presets::Minimal).secret_key(key);
            if let Some(p) = &profile {
                builder = p.configure(builder)?;
            } else if route.loopback() {
                builder = builder
                    .clear_ip_transports()
                    .bind_addr((Ipv4Addr::LOCALHOST, 0))
                    .map_err(|_| "offline: local bind failed")?;
            } else if route.relay {
                // A local address can still work even if enrollment is offline.
                let mode = match crate::relay::prepare(id).await {
                    Ok(mode) => mode,
                    Err(_) if !route.ips.is_empty() => iroh::RelayMode::Disabled,
                    Err(e) => return Err(e),
                };
                builder = builder.relay_mode(mode);
            }
            let endpoint = builder
                .bind()
                .await
                .map_err(|_| "offline: unable to initialize network")?;
            if route.relay && profile.is_none() {
                crate::relay::renew(&endpoint);
            }
            let cancel = async {
                if let Some(signal) = cancelled {
                    while !signal.load(Ordering::Acquire) {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                } else {
                    std::future::pending::<()>().await;
                }
            };
            let (conn, computer) = tokio::select! {
                result=connect(&endpoint,&route,msg)=>result?,
                _=cancel=>{ endpoint.close().await;return Err("cancelled".into()); }
            };
            Ok(Client(Arc::new(Inner {
                endpoint,
                route,
                computer,
                profile,
                connection: Mutex::new(Some(conn)),
            })))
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
    /// Serialized calls preserve terminal input order. Never replay a write whose
    /// acknowledgement may have been lost in transit.
    pub fn request(&self, request: Request) -> Result<Response, String> {
        if self.0.profile.as_ref().is_some_and(Profile::expired) {
            return Err("expired: private relay expired".into());
        }
        let mut current = self
            .0
            .connection
            .lock()
            .map_err(|_| "offline: client closed")?;
        runtime()?.block_on(async {
            if current.as_ref().is_none_or(|c| c.close_reason().is_some()) {
                *current = Some(
                    connect(&self.0.endpoint, &self.0.route, Message::Resume)
                        .await?
                        .0,
                );
            }
            let conn = current.as_ref().unwrap();
            match exchange(conn, Message::Action(request)).await {
                Ok(Answer::Data(response)) => Ok(response),
                Ok(_) => Err("invalid: unexpected authorization response".into()),
                Err(error) => {
                    if error.starts_with("offline") || error.starts_with("revoked") {
                        conn.close(0u32.into(), b"reset");
                        *current = None;
                    }
                    Err(error)
                }
            }
        })
    }
}
