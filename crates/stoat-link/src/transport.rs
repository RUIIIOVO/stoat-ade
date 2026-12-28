use crate::{Request, Response};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use iroh::{EndpointAddr, EndpointId, TransportAddr, endpoint::Connection};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{net::SocketAddr, sync::OnceLock, time::Duration};
use tokio::{
    runtime::{Builder, Runtime},
    time::timeout,
};
use zeroize::Zeroizing;

pub(crate) const ALPN: &[u8] = b"stoat/link/1";
pub(crate) const PREFIX: &str = "stoat://pair/v1/";
pub(crate) const MAX_REQUEST: usize = 512 * 1024;
pub(crate) const MAX_RESPONSE: usize = 6 * 1024 * 1024;

pub(crate) fn runtime() -> Result<&'static Runtime, String> {
    static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            Builder::new_multi_thread()
                .enable_all()
                .worker_threads(2)
                .thread_name("stoat-link")
                .build()
                .map_err(|_| "offline: network runtime unavailable".into())
        })
        .as_ref()
        .map_err(Clone::clone)
}

#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct Route {
    pub id: EndpointId,
    pub ips: Vec<SocketAddr>,
    pub relay: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<String>,
}

impl Route {
    pub fn target(&self) -> Result<EndpointAddr, String> {
        // Invitations can never supply arbitrary relay URLs, DNS names or public IP targets.
        if self.ips.len()>8 || self.ips.iter().any(|s|s.port()==0 || !matches!(s.ip(),std::net::IpAddr::V4(ip) if ip.is_private()||ip.is_loopback()||ip.is_link_local())) {
            return Err("invalid: unsupported connection address".into());
        }
        if let Some(custom) = &self.custom {
            if !self.relay || !self.ips.is_empty() {
                return Err("invalid: private relay requires relay-only mode".into());
            }
            let url = crate::relay::url(custom)?;
            return Ok(EndpointAddr::from_parts(
                self.id,
                [TransportAddr::Relay(url)],
            ));
        }
        if self.ips.is_empty() && !self.relay {
            return Err("invalid: missing connection address".into());
        }
        let mut addrs = self
            .ips
            .iter()
            .copied()
            .map(TransportAddr::Ip)
            .collect::<Vec<_>>();
        if self.relay {
            addrs.extend(
                crate::relay::internet_mode()?
                    .relay_map()
                    .urls::<Vec<_>>()
                    .into_iter()
                    .map(TransportAddr::Relay),
            );
        }
        Ok(EndpointAddr::from_parts(self.id, addrs))
    }
    pub fn loopback(&self) -> bool {
        !self.relay && !self.ips.is_empty() && self.ips.iter().all(|ip| ip.ip().is_loopback())
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Ticket {
    pub route: Route,
    pub nonce: String,
}

pub(crate) fn encode<T: Serialize>(data: &T) -> String {
    let raw = Zeroizing::new(serde_json::to_vec(data).expect("link objects have string keys"));
    URL_SAFE_NO_PAD.encode(&*raw)
}

pub(crate) fn decode<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    if text.len() > 16384 {
        return Err("invalid: pairing information too long".into());
    }
    URL_SAFE_NO_PAD
        .decode(text)
        .ok()
        .and_then(|data| serde_json::from_slice(&Zeroizing::new(data)).ok())
        .ok_or_else(|| "invalid: malformed pairing information".into())
}

#[derive(Serialize, Deserialize)]
pub(crate) enum Message {
    Pair { nonce: String, name: String },
    Resume,
    Action(Request),
}
#[derive(Serialize, Deserialize)]
pub(crate) enum Answer {
    Welcome { computer: String },
    Data(Response),
}
pub(crate) type Reply = Result<Answer, String>;

pub(crate) async fn exchange(conn: &Connection, msg: Message) -> Reply {
    let limit = match &msg {
        Message::Pair { .. } => 128,
        Message::Action(Request::Send { .. } | Request::Keys { .. }) => 95,
        Message::Action(Request::Launch { .. } | Request::Split { .. } | Request::List) => 40,
        _ => 16,
    };
    let payload = serde_json::to_vec(&msg).map_err(|_| "invalid: unable to encode request")?;
    if payload.len() > MAX_REQUEST {
        return Err("invalid: request too large".into());
    }
    let offline = "offline: connection interrupted";
    timeout(Duration::from_secs(limit), async {
        let (mut tx, mut rx) = conn.open_bi().await.map_err(|_| offline)?;
        tx.write_all(&payload).await.map_err(|_| offline)?;
        tx.finish().map_err(|_| offline)?;
        let bytes = rx.read_to_end(MAX_RESPONSE).await.map_err(|_| offline)?;
        serde_json::from_slice::<Reply>(&bytes)
            .map_err(|_| "invalid: malformed response".to_owned())?
    })
    .await
    .unwrap_or_else(|_| Err("offline: request timed out".into()))
}
