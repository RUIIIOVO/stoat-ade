//! UI-facing observations. A connected home relay does not imply that a
//! particular peer's traffic uses it. Never expose IPs, keys, or arbitrary URLs.
use iroh::{Endpoint, RelayUrl, TransportAddr, Watcher, endpoint::Connection};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkPath {
    #[default]
    Offline,
    Reconnecting,
    /// Authenticated connection but no currently selected path.
    Unknown,
    Direct,
    Relay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RelayNode {
    Us,
    Beijing,
    Operator,
    Private,
}

impl RelayNode {
    pub(crate) fn classify(url: &RelayUrl, private: bool) -> Self {
        if private {
            return Self::Private;
        }
        match url.signature_canonical().as_deref() {
            Some("https://relay-us.stoatade.com/") => Self::Us,
            Some("https://relay-bj.stoatade.com/") => Self::Beijing,
            _ => Self::Operator,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LinkStatus {
    pub path: LinkPath,
    /// Actual selected relay for this peer, never inferred from the default.
    pub node: Option<RelayNode>,
    /// QUIC round-trip estimate to the peer, only after an acknowledgement.
    pub rtt_ms: Option<u64>,
}

impl LinkStatus {
    pub(crate) fn observe(connection: &Connection, private: bool) -> Self {
        if connection.close_reason().is_some() {
            return Self::default();
        }
        let paths = connection.paths();
        let Some(path) = paths.iter().find(|p| p.is_selected()) else {
            return Self {
                path: LinkPath::Unknown,
                ..Default::default()
            };
        };
        let (kind, node) = match path.remote_addr() {
            TransportAddr::Ip(_) => (LinkPath::Direct, None),
            TransportAddr::Relay(url) => (LinkPath::Relay, Some(RelayNode::classify(url, private))),
            _ => (LinkPath::Unknown, None),
        };
        let stats = path.stats();
        let rtt_ms = (stats.frame_rx.acks > 0 || stats.frame_rx.path_acks > 0)
            .then(|| stats.rtt.as_micros().div_ceil(1000) as u64)
            .filter(|ms| *ms != 0);
        Self {
            path: kind,
            node,
            rtt_ms,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RelayState {
    #[default]
    Disabled,
    Connecting,
    Ready,
    Degraded,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RelayStatus {
    pub state: RelayState,
    /// The endpoint's home relay (distinct from the end-to-end path).
    pub node: Option<RelayNode>,
}

impl RelayStatus {
    pub(crate) fn observe(ep: &Endpoint, private: bool, unavailable: bool) -> Self {
        let relays = ep.home_relay_status().get();
        if let Some(ready) = relays.iter().find(|r| r.is_connected()) {
            return Self {
                state: RelayState::Ready,
                node: Some(RelayNode::classify(ready.url(), private)),
            };
        }
        let failed =
            (unavailable && relays.is_empty()) || relays.iter().any(|r| r.last_error().is_some());
        Self {
            state: if failed {
                RelayState::Degraded
            } else {
                RelayState::Connecting
            },
            node: None,
        }
    }
}
