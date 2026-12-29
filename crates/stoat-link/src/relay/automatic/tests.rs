use super::*;
use crate::{LinkPath, LinkStatus, RelayState, RelayStatus};
use iroh::{
    SecretKey,
    endpoint::{Connection, presets},
};
use tokio::time::timeout;

#[test]
fn lookup_is_private_to_the_intended_peer_and_reacts_to_late_approval() {
    crate::transport::runtime().unwrap().block_on(async {
        let peer = SecretKey::generate().public();
        let (tx, routes) = watch::channel(Pool::default());
        let lookup = Lookup { peer, routes };
        assert!(lookup.resolve(SecretKey::generate().public()).is_none());
        let mut results = lookup.resolve(peer).unwrap();
        let url = super::super::url("https://relay.example.test/").unwrap();
        tx.send_modify(|v| {
            v.failed.insert(url.clone());
        });
        assert!(
            futures_lite::future::poll_once(results.next())
                .await
                .is_none()
        );
        tx.send_modify(|v| {
            v.ready.insert(url.clone());
        });
        let record = results.next().await.unwrap().unwrap().into_endpoint_addr();
        assert_eq!(record.id, peer);
        assert_eq!(record.relay_urls().collect::<Vec<_>>(), [&url]);
        assert!(record.ip_addrs().next().is_none());
    })
}
#[test]
fn official_status_is_only_for_trusted_origins_and_never_contains_an_address() {
    let url = super::super::url(super::super::US).unwrap();
    assert_eq!(RelayNode::classify(&url, false), RelayNode::Us);
    assert_eq!(RelayNode::classify(&url, true), RelayNode::Private);
    for other in [
        "https://relay-us.stoatade.com:8443/",
        "https://relay-us.stoatade.com.example.test/",
    ] {
        assert_eq!(
            RelayNode::classify(&super::super::url(other).unwrap(), false),
            RelayNode::Operator
        );
    }
    let status = LinkStatus {
        path: LinkPath::Relay,
        node: Some(RelayNode::Private),
        rtt_ms: None,
    };
    assert_eq!(
        serde_json::to_string(&status).unwrap(),
        r#"{"path":"relay","node":"private","rtt_ms":null}"#
    );
}

#[test]
fn per_relay_cache_never_grants_a_different_node_or_identity() {
    let me = SecretKey::generate().public();
    let a = super::super::url("https://one.example.test/").unwrap();
    let b = super::super::url("https://two.example.test/").unwrap();
    let mut lease = Lease {
        granted: Some(SystemTime::now()),
        ..Default::default()
    };
    remember(&(me, a.clone()), lease);
    let saved = LEASES.lock().unwrap();
    assert!(saved[&(me, a.clone())].fresh_for().is_some());
    assert!(!saved.contains_key(&(me, b)));
    assert!(!saved.contains_key(&(SecretKey::generate().public(), a)));
    drop(saved);
    lease.granted = Some(SystemTime::now() - RENEW);
    assert_eq!(lease.fresh_for(), None);
    let now = Instant::now();
    lease.failed(true);
    assert!(lease.retry.unwrap().until >= now + RATE_LIMIT);
}

#[test]
fn offline_registration_recovers_in_place() {
    crate::transport::runtime().unwrap().block_on(async {
        let ep = Endpoint::builder(presets::Minimal)
            .clear_ip_transports()
            .bind_addr((std::net::Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .relay_mode(RelayMode::Custom(RelayMap::empty()))
            .bind()
            .await
            .unwrap();
        let secret = ep.id();
        let (pool, mut routes) = watch::channel(Pool::default());
        let (_changes, changed) = watch::channel(());
        let stub = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let url = super::super::url(&format!("https://{}/", stub.local_addr().unwrap())).unwrap();
        let node = Node {
            endpoint: ep.clone(),
            url: url.clone(),
            official: true,
            pool,
            changed,
            notify: None,
        };
        let worker = tokio::spawn(ep.closed().run_until({
            let mut first = true;
            node.manage(move || {
                let failed = std::mem::take(&mut first);
                std::future::ready(if failed {
                    Admission::Failed
                } else {
                    Admission::Granted
                })
            })
        }));
        timeout(
            Duration::from_secs(1),
            routes.wait_for(|v| v.failed.contains(&url)),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(routes.borrow().ready.is_empty());
        timeout(
            Duration::from_secs(5),
            routes.wait_for(|v| v.ready.contains(&url)),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(ep.id(), secret);
        assert!(routes.borrow().failed.is_empty());
        ep.close().await;
        timeout(Duration::from_secs(2), worker)
            .await
            .unwrap()
            .unwrap();
    })
}

const PROTOCOL: &[u8] = b"stoat/check/1";
async fn ping(
    client: &Endpoint,
    server: &Endpoint,
    expected: &RelayUrl,
) -> (Connection, Connection) {
    let send = async {
        let conn = client
            .connect(EndpointAddr::new(server.id()), PROTOCOL)
            .await
            .unwrap();
        let (mut tx, mut rx) = conn.open_bi().await.unwrap();
        tx.write_all(b"mobile").await.unwrap();
        tx.finish().unwrap();
        assert_eq!(rx.read_to_end(16).await.unwrap(), b"desktop");
        conn
    };
    let receive = async {
        let conn = server.accept().await.unwrap().await.unwrap();
        let (mut tx, mut rx) = conn.accept_bi().await.unwrap();
        assert_eq!(rx.read_to_end(16).await.unwrap(), b"mobile");
        tx.write_all(b"desktop").await.unwrap();
        tx.finish().unwrap();
        let _ = tx.stopped().await;
        conn
    };
    let (a, b) = tokio::join!(send, receive);
    let port = assert_path(&a);
    assert_eq!(port, assert_path(&b));
    assert_eq!(expected.port(), Some(port));
    eprintln!("lab: ping dialled relay port {port}");
    (a, b)
}

fn assert_path(conn: &Connection) -> u16 {
    let status = LinkStatus::observe(conn, false);
    assert_eq!(status.path, LinkPath::Relay);
    assert_eq!(status.node, Some(RelayNode::Operator));
    assert!(status.rtt_ms.is_some());
    let paths = conn.paths();
    let path = paths.iter().find(|p| p.is_selected()).unwrap();
    let TransportAddr::Relay(url) = path.remote_addr() else {
        panic!("expected relay")
    };
    url.port().unwrap()
}

async fn home(ep: &Endpoint, url: &RelayUrl) {
    let mut watcher = ep.home_relay_status();
    while !watcher
        .get()
        .iter()
        .any(|r| r.is_connected() && r.url() == url)
    {
        watcher.updated().await.unwrap();
    }
    assert_eq!(
        RelayStatus::observe(ep, false, false).state,
        RelayState::Ready
    );
}

#[test]
#[ignore = "run scripts/test_relay_failover.py to provide two local TLS relays"]
fn switch_on_lost_home_relay() {
    use base64::Engine;
    let der = base64::engine::general_purpose::STANDARD
        .decode(std::env::var("STOAT_QA_LAB_CA").unwrap())
        .unwrap();
    let addresses = ["STOAT_QA_FAST", "STOAT_QA_SLOW"].map(|key| {
        let url = super::super::url(&std::env::var(key).unwrap()).unwrap();
        assert_eq!(url.host_str(), Some("127.0.0.1"));
        url
    });
    let [fast, slow] = addresses.clone();
    let base = || {
        iroh::Endpoint::builder(presets::Minimal)
            .clear_ip_transports()
            .ca_tls_config(iroh::tls::CaTlsConfig::custom_roots([
                rustls::pki_types::CertificateDer::from(der.clone()),
            ]))
            .alpns(vec![PROTOCOL.to_vec()])
    };
    crate::transport::runtime().unwrap().block_on(async {
        timeout(Duration::from_secs(35), async {
            let (desktop, _d) = Automatic::start(base(), None, None, addresses.to_vec())
                .await
                .unwrap();
            let (client, session) =
                Automatic::start(base(), Some(desktop.id()), None, addresses.to_vec())
                    .await
                    .unwrap();
            tokio::join!(home(&desktop, &fast), home(&client, &fast));
            let (old, peer) = timeout(Duration::from_secs(6), ping(&client, &desktop, &fast))
                .await
                .unwrap();
            eprintln!("lab: cut primary");
            let timer = Instant::now();
            tokio::join!(home(&desktop, &slow), home(&client, &slow));
            eprintln!("lab: replacement connected in {:?}", timer.elapsed());
            if old.close_reason().is_none() && assert_path(&old) == fast.port().unwrap() {
                assert!(session.replace_failed_path(&client, &old));
                let cached = LEASES.lock().unwrap()[&(client.id(), fast.clone())];
                assert!(
                    cached
                        .retry
                        .is_some_and(|retry| retry.until > Instant::now())
                );
                old.close(0u32.into(), b"relay unavailable");
            }
            drop((old, peer));
            timeout(Duration::from_secs(10), ping(&client, &desktop, &slow))
                .await
                .unwrap();
            tokio::join!(client.close(), desktop.close());
        })
        .await
        .expect("relay switchover timed out");
    });
}
