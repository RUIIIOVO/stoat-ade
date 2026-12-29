//! Internet mode only. Bring up UDP first. The in-memory address lookup feeds
//! approved routes into that same iroh dial, never a second pairing or write.
use crate::RelayNode;
use futures_lite::{StreamExt, stream};
use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayConfig, RelayMap, RelayMode, RelayUrl, TransportAddr,
    Watcher,
    address_lookup::{AddressLookup, Error, Item},
    endpoint::{Builder, NetReportConfig},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant, SystemTime},
};
use tokio::{sync::watch, task::JoinSet, time::sleep};

type Notify = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Debug, Default, PartialEq)]
struct Pool {
    ready: BTreeSet<RelayUrl>,
    failed: BTreeSet<RelayUrl>,
}

/// A private feed bound to the paired desktop. No DNS address publishing.
#[derive(Debug)]
struct Lookup {
    peer: EndpointId,
    routes: watch::Receiver<Pool>,
}

impl AddressLookup for Lookup {
    fn resolve(&self, id: EndpointId) -> Option<stream::Boxed<Result<Item, Error>>> {
        if id != self.peer {
            return None;
        }
        let mut rx = self.routes.clone();
        rx.mark_changed();
        Some(
            stream::unfold(rx, move |mut rx| async move {
                loop {
                    rx.changed().await.ok()?;
                    let urls = rx.borrow_and_update().ready.clone();
                    if urls.is_empty() {
                        continue;
                    }
                    let addr =
                        EndpointAddr::from_parts(id, urls.into_iter().map(TransportAddr::Relay));
                    return Some((Ok(Item::new(addr.into(), "stoat-relays", None)), rx));
                }
            })
            .boxed(),
        )
    }
}

// A permit lasts 24h. The service returns an existing permit when more than
// 12h remain. Renew after 6h and never extend a cache hit across reconnects.
const RENEW: Duration = Duration::from_secs(6 * 3600);
const RATE_LIMIT: Duration = Duration::from_secs(60);

#[derive(Clone, Copy)]
struct Retry {
    until: Instant,
    early_on_network_change: bool,
}

impl Retry {
    fn cooldown() -> Self {
        Self {
            until: Instant::now() + RATE_LIMIT,
            early_on_network_change: false,
        }
    }
    async fn wait(self, node: &mut Node) {
        let Some(delay) = self.until.checked_duration_since(Instant::now()) else {
            return;
        };
        if !node.pool.borrow().ready.contains(&node.url) {
            node.available(false).await;
        }
        // A real network switch can end an outage early. Always honor a
        // service rate limit and a demoted relay's cooldown across callbacks.
        let floor = Duration::from_secs(3);
        if self.early_on_network_change && delay > floor {
            let mut addresses = node.endpoint.watch_addr();
            addresses.get();
            tokio::select! {
                _=sleep(delay)=>return,
                _=node.changed.changed()=>{},
                _=addresses.updated()=>{},
            }
            sleep(floor.min(self.until.saturating_duration_since(Instant::now()))).await;
        } else {
            sleep(delay).await;
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Lease {
    granted: Option<SystemTime>,
    retry: Option<Retry>,
    failures: u8,
}

impl Lease {
    fn fresh_for(self) -> Option<Duration> {
        let elapsed = self.granted?.elapsed().ok()?;
        RENEW.checked_sub(elapsed).filter(|left| !left.is_zero())
    }

    fn failed(&mut self, limited: bool) {
        let delay = if limited {
            RATE_LIMIT
        } else {
            Duration::from_secs([3, 8, 20, 60, 120, 300][usize::from(self.failures.min(5))])
        };
        self.failures = self.failures.saturating_add(1);
        self.retry = Some(Retry {
            until: Instant::now() + delay,
            early_on_network_change: !limited,
        });
    }
}

type LeaseKey = (EndpointId, RelayUrl);
static LEASES: LazyLock<Mutex<BTreeMap<LeaseKey, Lease>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));

fn remember(key: &LeaseKey, lease: Lease) {
    let mut cache = LEASES.lock().unwrap();
    if cache.len() >= 32 && !cache.contains_key(key) {
        cache.pop_first();
    }
    cache.insert(key.clone(), lease);
}

#[derive(Clone, Copy, PartialEq)]
enum Admission {
    Granted,
    Limited,
    Failed,
}

async fn register(url: &RelayUrl, id: EndpointId) -> Admission {
    let (Ok(http), Ok(endpoint)) = (crate::cloud::http(), url.join("v1/relay")) else {
        return Admission::Failed;
    };
    match http
        .post(endpoint)
        .header("X-Iroh-Endpoint-Id", id.to_string())
        .timeout(Duration::from_secs(4))
        .send()
        .await
    {
        Ok(response) if response.status().as_u16() == 204 => Admission::Granted,
        Ok(response) if response.status().as_u16() == 429 => Admission::Limited,
        _ => Admission::Failed,
    }
}

struct Node {
    endpoint: Endpoint,
    url: RelayUrl,
    official: bool,
    pool: watch::Sender<Pool>,
    changed: watch::Receiver<()>,
    notify: Option<Notify>,
}

impl Node {
    async fn available(&self, enabled: bool) {
        if self.pool.borrow().ready.contains(&self.url) != enabled {
            if enabled {
                // Stoat exposes /ping and WebSocket over TLS, not QAD/UDP.
                let config = if self.official {
                    RelayConfig::new(self.url.clone(), None)
                } else {
                    self.url.clone().into()
                };
                self.endpoint
                    .insert_relay(self.url.clone(), Arc::new(config))
                    .await;
            } else {
                self.endpoint.remove_relay(&self.url).await;
            }
        }
        let changed = self.pool.send_if_modified(|state| {
            if enabled {
                state.failed.remove(&self.url);
                state.ready.insert(self.url.clone())
            } else {
                state.ready.remove(&self.url);
                state.failed.insert(self.url.clone())
            }
        });
        if changed && let Some(notify) = &self.notify {
            notify();
        }
    }

    async fn run(self) {
        let url = self.url.clone();
        let id = self.endpoint.id();
        self.manage(|| register(&url, id)).await;
    }

    async fn manage<F: Future<Output = Admission>>(mut self, mut enroll: impl FnMut() -> F) {
        let key = (self.endpoint.id(), self.url.clone());
        let mut lease = LEASES
            .lock()
            .unwrap()
            .get(&key)
            .copied()
            .unwrap_or_default();
        let mut status = self.endpoint.home_relay_status();
        let mut routes = self.pool.subscribe();
        loop {
            if let Some(retry) = lease.retry.take() {
                retry.wait(&mut self).await;
            }
            if self.official && lease.fresh_for().is_none() {
                let admission = enroll().await;
                if admission != Admission::Granted {
                    // A failed refresh is not a revocation of a healthy WebSocket.
                    lease.failed(admission == Admission::Limited);
                    remember(&key, lease);
                    continue;
                }
                lease = Lease {
                    granted: Some(SystemTime::now()),
                    ..Default::default()
                };
                remember(&key, lease);
            }
            self.available(true).await;
            loop {
                let now = status.get();
                let home = now.iter().find(|entry| entry.url() == &self.url);
                let fallback = routes.borrow_and_update().ready.len() > 1;
                let denied = home.is_some_and(|s| s.auth_denied_reason().is_some());
                // /ping may work while WebSocket access is down. Exclude that
                // node briefly so iroh can choose another healthy home relay.
                if (denied && self.official)
                    || (fallback && home.is_some_and(|s| s.last_error().is_some()))
                {
                    self.available(false).await;
                    if denied && self.official {
                        lease.granted = None;
                        lease.failed(false);
                    } else {
                        lease.retry = Some(Retry::cooldown());
                    }
                    // A phone reconnect creates a new Node. Keep the failed
                    // route out of selection for the rest of its cooldown.
                    remember(&key, lease);
                    break;
                }
                let delay = if self.official {
                    let Some(remaining) = lease.fresh_for() else {
                        break;
                    };
                    remaining
                } else {
                    RENEW
                };
                tokio::select! {
                    _=sleep(delay)=>break,
                    _=status.updated()=>{},
                    _=routes.changed()=>{},
                    _=self.changed.changed()=>{},
                }
            }
        }
    }
}

/// The owner holds the tasks, so failing an open, cancelling a pair, or
/// stopping mobile access also cancels detached lookups and outstanding HTTP.
pub(crate) struct Automatic {
    routes: watch::Receiver<Pool>,
    changed: watch::Sender<()>,
    _workers: JoinSet<Option<()>>,
    started: Instant,
}

impl Automatic {
    pub(crate) async fn bind(
        builder: Builder,
        peer: Option<EndpointId>,
        notify: Option<Notify>,
    ) -> Result<(Endpoint, Self), String> {
        Self::start(builder, peer, notify, super::nodes()?).await
    }
    async fn start(
        mut builder: Builder,
        peer: Option<EndpointId>,
        notify: Option<Notify>,
        urls: Vec<RelayUrl>,
    ) -> Result<(Endpoint, Self), String> {
        let (pool, routes) = watch::channel(Pool::default());
        if let Some(peer) = peer {
            builder = builder.address_lookup(Lookup {
                peer,
                routes: routes.clone(),
            });
        }
        let mut probes = NetReportConfig::default();
        probes.captive_portal_check = false;
        // Keep the relay transport installed even with zero granted nodes.
        // iroh 1.7 supports adding its first live relay with insert_relay.
        let ep = builder
            .relay_mode(RelayMode::Custom(RelayMap::empty()))
            .net_report_config(probes)
            .bind()
            .await
            .map_err(|_| "offline: unable to initialize network")?;
        let mut workers = JoinSet::new();
        let (changed, _) = watch::channel(());
        for url in urls {
            let official = matches!(
                RelayNode::classify(&url, false),
                RelayNode::Us | RelayNode::Beijing
            );
            let node = Node {
                endpoint: ep.clone(),
                url,
                official,
                pool: pool.clone(),
                changed: changed.subscribe(),
                notify: notify.clone(),
            };
            workers.spawn(ep.closed().run_until(node.run()));
        }
        let started = Instant::now();
        if let Some(notify) = notify {
            // A probe timeout can leave home_relay_status empty without
            // producing a change event. Refresh the view once in that case.
            let mut home = ep.home_relay_status();
            workers.spawn(ep.closed().run_until(async move {
                sleep(Duration::from_secs(iroh::NET_REPORT_TIMEOUT)).await;
                if home.get().is_empty() {
                    notify();
                }
            }));
        }
        Ok((
            ep,
            Self {
                routes,
                changed,
                _workers: workers,
                started,
            },
        ))
    }
    pub(crate) fn unavailable(&self) -> bool {
        let state = self.routes.borrow();
        (state.ready.is_empty() && !state.failed.is_empty())
            || self.started.elapsed() >= Duration::from_secs(iroh::NET_REPORT_TIMEOUT)
    }
    /// Only retire a failed relay-only path once a replacement has actually
    /// connected. Leave direct and migrating IP paths to iroh's selector.
    pub(crate) fn replace_failed_path(
        &self,
        ep: &Endpoint,
        conn: &iroh::endpoint::Connection,
    ) -> bool {
        let state = self.routes.borrow();
        if state.failed.is_empty() || state.ready.is_empty() {
            return false;
        }
        let paths = conn.paths();
        if paths.iter().any(|p| p.is_ip()) {
            return false;
        }
        paths.iter().any(|p| {
            p.is_selected()
                && matches!(p.remote_addr(),TransportAddr::Relay(url) if state.failed.contains(url))
        }) && ep
            .home_relay_status()
            .get()
            .iter()
            .any(|r| r.is_connected() && state.ready.contains(r.url()))
    }

    pub(crate) fn network_change(&self) {
        self.changed.send_replace(());
    }
}

#[cfg(test)]
mod tests;
