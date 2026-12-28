use super::*;
use crate::{Client, PaneId, Request, Response};
use std::thread;

fn wait_for<T>(mut value: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if let Some(v) = value() {
            return v;
        }
        assert!(Instant::now() < deadline, "operation timed out");
        thread::sleep(Duration::from_millis(20));
    }
}

fn write_echo_sample(c: &Client, p: &PaneId) {
    let start = Instant::now();
    let Response::Output { bytes: mut screen } = c
        .request(Request::WriteEcho {
            pane: p.clone(),
            bytes: b"printf 'echo-%d\\n' 9908\r".to_vec(),
        })
        .unwrap()
    else {
        panic!("no WriteEcho response")
    };
    let first = start.elapsed();
    let mut polls = 0;
    wait_for(|| {
        if String::from_utf8_lossy(&screen).contains("echo-9908") {
            return Some(());
        }
        if let Response::Output { bytes } = c.request(Request::Poll { pane: p.clone() }).unwrap() {
            polls += 1;
            screen.extend(bytes);
        }
        None
    });
    eprintln!(
        "WriteEcho first={first:?}, until marker={:?}, additional polls={polls}",
        start.elapsed()
    );
}

fn invitation(server: &Server) -> String {
    server.invite().unwrap();
    let code = server.view().code.unwrap();
    assert!(!Client::uses_relay(&code).unwrap());
    let ticket: Ticket = decode(code.strip_prefix(PREFIX).unwrap()).unwrap();
    assert!(ticket.route.loopback());
    code
}
fn approve(server: &Server) -> (String, Client) {
    let code = invitation(server);
    let (proof, rx) = std::sync::mpsc::channel();
    let pair =
        thread::spawn(move || Client::pair_with_code(&code, "Phone", |id| proof.send(id).unwrap()));
    let device = wait_for(|| server.view().pending);
    assert!(device.id.ends_with(&rx.recv().unwrap()));
    assert!(!pair.is_finished());
    assert!(server.view().code.is_none());
    assert!(server.approve("another device").is_err());
    server.approve(&device.id).unwrap();
    let c = pair.join().unwrap().unwrap();
    let view = server.view();
    assert!(view.devices[0].online);
    assert_eq!(c.link_status().path, crate::LinkPath::Direct);
    assert_eq!(view.devices[0].link.path, crate::LinkPath::Direct);
    assert!(view.local_available);
    assert_eq!(view.relay_status.state, crate::RelayState::Disabled);
    assert_eq!(c.relay_status().state, crate::RelayState::Disabled);
    (device.id, c)
}

#[test]
fn malformed_codes_and_external_targets_are_rejected_before_connecting() {
    assert!(Client::pair("invalid", "Phone").is_err());
    let route = Route {
        id: SecretKey::generate().public(),
        ips: vec!["192.0.2.1:5545".parse().unwrap()],
        relay: false,
        custom: None,
    };
    assert!(route.target().is_err());
}

#[test]
fn private_expiry_hides_invitation_before_shutdown_and_keeps_authorizations() {
    let server = Server::loopback();
    let mut profile = Profile::parse(
        &serde_json::json!({
            "url":"https://127.0.0.1/",
            "token":"a".repeat(32)
        })
        .to_string(),
    )
    .unwrap();
    profile.expires_at = Some(1);
    {
        let mut state = server.shared.state.lock().unwrap();
        state.custom = true;
        state.alive = true;
        state.relay = true;
        state.profile = Some(profile);
        state
            .vault
            .get_or_insert_with(vault::Vault::default)
            .devices
            .push(Device {
                id: "old".into(),
                ..Default::default()
            });
        state.invite = Some(Invite {
            code: "stale".into(),
            nonce: "stale".into(),
            expires: Instant::now() + EXPIRY,
        });
    }
    let view = server.view();
    assert!(!view.enabled && !view.local_available && view.relay_expired);
    assert!(view.code.is_none() && view.pending.is_none());
    assert_eq!(view.expires_in, 0);
    assert_eq!(view.devices.len(), 1);
    assert!(!view.devices[0].online);
}

#[test]
fn cancelled_expired_wrong_and_consumed_tickets_are_rejected() {
    let server = Server::loopback();
    server.start(true).unwrap();
    let old = invitation(&server);
    server.cancel();
    assert!(matches!(Client::pair(&old,"old"),Err(e) if e=="expired"));
    let old = invitation(&server);
    server
        .shared
        .state
        .lock()
        .unwrap()
        .invite
        .as_mut()
        .unwrap()
        .expires = Instant::now();
    assert!(matches!(Client::pair(&old,"old"),Err(e) if e=="expired"));
    let fresh = invitation(&server);
    assert!(matches!(Client::pair(&old,"wrong"),Err(e) if e=="expired"));
    let code = fresh.clone();
    let pair = thread::spawn(move || Client::pair(&code, "Denied"));
    let device = wait_for(|| server.view().pending);
    server.reject(&device.id).unwrap();
    assert!(matches!(pair.join().unwrap(),Err(e) if e=="denied"));
    assert!(matches!(Client::pair(&fresh,"replay"),Err(e) if e=="expired"));
    assert!(server.view().devices.is_empty());
}

#[test]
fn device_identity_survives_restart_and_revocation_closes_live_links() {
    let server = Server::loopback();
    server.start(false).unwrap();
    let (id, c) = approve(&server);
    let secret = c.credentials();
    let scope = c.pairing_scope();
    assert!(!scope.contains(&id));
    assert!(
        matches!(Client::restore_cancellable(&secret,||true),Err(reason) if reason=="cancelled")
    );
    let observer = c.monitor();
    assert_eq!(observer.status().0.path, crate::LinkPath::Direct);
    observer.network_change();
    let mut forged: serde_json::Value = decode(&secret).unwrap();
    forged["secret"] = serde_json::json!(SecretKey::generate().to_bytes());
    assert!(matches!(Client::restore(&encode(&forged)),Err(e) if e=="revoked"));
    server.stop().unwrap();
    assert!(!server.view().enabled);
    drop(c);
    assert_eq!(observer.status(), Default::default());
    observer.network_change();
    server.start(false).unwrap();
    // The same authenticated endpoints with a differently encoded v1 route
    // must retain local data. A second pairing must never inherit it.
    let mut legacy: serde_json::Value = decode(&secret).unwrap();
    legacy["route"]["custom"] = serde_json::Value::Null;
    let legacy = encode(&legacy);
    assert!(legacy != secret);
    let restored = Client::restore(&legacy).unwrap();
    assert_eq!(restored.pairing_scope(), scope);
    server.revoke(&id).unwrap();
    assert!(server.view().devices.is_empty());
    assert!(restored.request(Request::List).is_err());
    assert!(matches!(Client::restore(&secret),Err(e) if e=="revoked"));
    let (_, c2) = approve(&server);
    assert_ne!(c2.pairing_scope(), scope);
    assert!(matches!(c2.request(Request::Disconnect), Ok(Response::Ok)));
    assert!(server.view().devices.is_empty());
}

#[cfg(unix)]
#[test]
#[ignore = "requires disposable Herdr Core session and private XDG directories"]
fn terminal_authorization_and_reconnect() {
    let session = std::env::var("STOAT_HERDR_SESSION").unwrap();
    assert!(session.starts_with("sqa-"));
    for key in ["XDG_CONFIG_HOME", "XDG_STATE_HOME"] {
        assert!(std::env::var(key).unwrap().contains(&session));
    }
    let server = Server::loopback();
    server.start(false).unwrap();
    let (id, c) = approve(&server);
    let secret = c.credentials();
    assert!(
        matches!(c.request(Request::List).unwrap(),Response::Sessions{panes,..} if panes.is_empty())
    );
    let Response::Created { pane } = c
        .request(Request::Launch {
            host: None,
            cwd: Some("/tmp".into()),
            agent: None,
        })
        .unwrap()
    else {
        panic!()
    };
    let p = pane.id;
    let stale = PaneId {
        created_ms: p.created_ms + 1,
        address: p.address.clone(),
    };
    assert!(
        c.request(Request::Split {
            pane: stale.clone(),
            axis: "right".into(),
            agent: None
        })
        .is_err()
    );
    assert!(
        c.request(Request::Split {
            pane: p.clone(),
            axis: "diagonal".into(),
            agent: None
        })
        .is_err()
    );
    assert!(
        c.request(Request::Close {
            pane: stale,
            confirmed: false,
            confirm_task: None,
        })
        .is_err()
    );
    for axis in ["right", "down"] {
        let Response::Created { pane: child } = c
            .request(Request::Split {
                pane: p.clone(),
                axis: axis.into(),
                agent: None,
            })
            .unwrap()
        else {
            panic!("split failed")
        };
        let records = stoat_herdr::Client::connect().unwrap().list().unwrap();
        let t = records
            .terminals
            .iter()
            .find(|t| t.address == child.id.address)
            .unwrap();
        assert_eq!(t.labels["stoat-split-address"], p.address);
        assert_eq!(t.labels["stoat-split-created"], p.created_ms.to_string());
        assert_eq!(t.labels["stoat-split-axis"], axis);
        assert!(matches!(t.cwd.as_str(), "/tmp" | "/private/tmp"));
        c.request(Request::Close {
            pane: child.id,
            confirmed: true,
            confirm_task: None,
        })
        .unwrap();
    }
    assert!(
        c.request(Request::Keys {
            pane: p.clone(),
            keys: vec!["enter".into()]
        })
        .is_err()
    );
    assert!(
        c.request(Request::Send {
            pane: p.clone(),
            expected_agent: "codex".into(),
            expected_editor: None,
            text: "not shell input".into()
        })
        .is_err()
    );
    assert!(
        c.request(Request::Write {
            pane: p.clone(),
            bytes: b"pwd\r".to_vec()
        })
        .is_err()
    );
    c.request(Request::Rename {
        pane: p.clone(),
        title: "Live".into(),
    })
    .unwrap();
    c.request(Request::Attach {
        pane: p.clone(),
        cols: 84,
        rows: 24,
    })
    .unwrap();
    c.request(Request::Resize {
        pane: p.clone(),
        cols: 88,
        rows: 33,
    })
    .unwrap();
    let Response::Output { bytes: mut output } = c
        .request(Request::WriteEcho {
            pane: p.clone(),
            bytes: b"printf 'link-%d\\n' 4889; stty size\r".to_vec(),
        })
        .unwrap()
    else {
        panic!("missing write acknowledgment")
    };
    wait_for(|| {
        if let Response::Output { bytes } = c.request(Request::Poll { pane: p.clone() }).unwrap() {
            output.extend(bytes);
        }
        String::from_utf8_lossy(&output)
            .contains("33 88")
            .then_some(())
    });
    assert!(String::from_utf8_lossy(&output).contains("link-4889"));
    write_echo_sample(&c, &p);
    drop(c);
    let c = Client::restore(&secret).unwrap();
    assert!(
        matches!(c.request(Request::Read{pane:p.clone(),lines:0}).unwrap(),Response::Content{text,..} if text.contains("link-4889"))
    );
    assert!(
        matches!(c.request(Request::List).unwrap(),Response::Sessions{panes,..} if panes[0].title=="Live")
    );
    c.request(Request::Attach {
        pane: p.clone(),
        cols: 88,
        rows: 33,
    })
    .unwrap();
    c.request(Request::Write {
        pane: p.clone(),
        bytes: b"sleep 20\r".to_vec(),
    })
    .unwrap();
    wait_for(|| {
        matches!(c.request(Request::List).unwrap(),Response::Sessions{panes,..} if panes.iter().any(|v|v.id==p&&v.status=="working")).then_some(())
    });
    assert!(
        matches!(c.request(Request::Close{pane:p.clone(),confirmed:false,confirm_task:None}),Err(e) if e.starts_with("confirm:"))
    );
    c.request(Request::Close {
        pane: p,
        confirmed: true,
        confirm_task: None,
    })
    .unwrap();
    server.revoke(&id).unwrap();
    assert!(c.request(Request::List).is_err());
}

#[test]
fn mobile_cancel_withdraws_pending_authorization() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let server = Server::loopback();
    server.start(false).unwrap();
    let code = invitation(&server);
    let signal = Arc::new(AtomicBool::new(false));
    let stop = signal.clone();
    let client =
        thread::spawn(move || Client::pair_cancellable(&code, "Private", None, stop, |_| {}));
    let device = wait_for(|| server.view().pending);
    signal.store(true, Ordering::Release);
    wait_for(|| server.view().pending.is_none().then_some(()));
    assert!(matches!(client.join().unwrap(),Err(e) if e=="cancelled"));
    assert!(server.approve(&device.id).is_err());
    assert!(server.view().devices.is_empty());
}

fn profile_from_env(name: &str) -> zeroize::Zeroizing<String> {
    let path = std::env::var_os(name).expect("supply a private fixture path");
    let raw = std::fs::read_to_string(path).expect("read fixture");
    zeroize::Zeroizing::new(raw)
}

fn assert_relay(server: &Server, id: &str) {
    let state = server.shared.state.lock().unwrap();
    let link = state.connections.get(id).unwrap();
    let status = crate::LinkStatus::observe(&link.connection, true);
    assert_eq!(status.path, crate::LinkPath::Relay);
    assert_eq!(status.node, Some(crate::RelayNode::Private));
    let paths = link.connection.paths();
    assert!(paths.iter().all(|p| p.is_relay() && !p.is_ip()));
    assert!(paths.iter().any(|p| p.is_selected() && p.is_relay()));
    assert!(
        server
            .endpoint
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .bound_sockets()
            .is_empty()
    );
}

fn custom_server() -> Server {
    let server = Server::loopback();
    let path = std::env::var_os("STOAT_QA_DESKTOP").expect("supply desktop fixture");
    server.import_relay(std::path::Path::new(&path)).unwrap();
    server.start_custom().unwrap();
    server.invite().unwrap();
    server
}

#[cfg(unix)]
#[test]
#[ignore = "requires explicitly configured loopback relay profiles and disposable Herdr Core"]
fn private_relay_terminal() {
    let session = std::env::var("STOAT_HERDR_SESSION").unwrap();
    assert!(session.starts_with("sqa-"));
    for key in ["XDG_CONFIG_HOME", "XDG_STATE_HOME"] {
        assert!(std::env::var(key).unwrap().contains(&session));
    }
    let server = custom_server();
    let code = server.view().code.unwrap();
    let host = crate::relay_host(&code).unwrap().unwrap();
    assert!(host.starts_with("https://127.0.0.1:"));
    let decoded: serde_json::Value = decode(code.strip_prefix(PREFIX).unwrap()).unwrap();
    let encoded = decoded.to_string();
    assert!(
        !encoded.contains("token") && !encoded.contains("ca_der") && !encoded.contains("secret")
    );
    assert!(Client::pair(&code, "unconfigured").is_err());
    let config = profile_from_env("STOAT_QA_MOBILE");
    let pair = thread::spawn(move || {
        Client::pair_with_config(&code, "Relay test", Some(config.as_str()), |_| {})
    });
    let pending = wait_for(|| server.view().pending);
    server.approve(&pending.id).unwrap();
    let client = pair.join().unwrap().unwrap();
    assert_relay(&server, &pending.id);
    let secret = zeroize::Zeroizing::new(client.credentials());
    let Response::Created { pane } = client
        .request(Request::Launch {
            host: None,
            cwd: Some("/tmp".into()),
            agent: None,
        })
        .unwrap()
    else {
        panic!("create failed")
    };
    let p = pane.id;
    client
        .request(Request::Attach {
            pane: p.clone(),
            cols: 84,
            rows: 24,
        })
        .unwrap();
    client
        .request(Request::Write {
            pane: p.clone(),
            bytes: b"printf 'relay-%d\\n' 7022\r".to_vec(),
        })
        .unwrap();
    let mut screen = Vec::new();
    wait_for(|| {
        let Response::Output { bytes } = client.request(Request::Poll { pane: p.clone() }).unwrap()
        else {
            panic!("poll failed")
        };
        screen.extend(bytes);
        String::from_utf8_lossy(&screen)
            .contains("relay-7022")
            .then_some(())
    });
    assert_relay(&server, &pending.id);
    write_echo_sample(&client, &p);
    drop(client);
    server.stop().unwrap();
    server.start_custom().unwrap();
    let client = Client::restore(&secret).unwrap();
    assert_relay(&server, &pending.id);
    assert!(
        matches!(client.request(Request::Read{pane:p.clone(),lines:0}).unwrap(),
        Response::Content{text,..} if text.contains("relay-7022"))
    );
    client
        .request(Request::Close {
            pane: p,
            confirmed: true,
            confirm_task: None,
        })
        .unwrap();
    server.revoke(&pending.id).unwrap();
    assert!(matches!(Client::restore(&secret),Err(e) if e=="revoked"));
    server.stop().unwrap();
    server.clear_relay().unwrap();
    assert!(server.view().custom_host.is_none());
    assert!(server.start_custom().is_err());
    server.start(false).unwrap();
    assert!(!server.view().relay);
}

#[test]
#[ignore = "requires explicitly configured loopback relay profiles"]
fn private_relay_requires_trusted_tls_and_relay_token() {
    let server = custom_server();
    let raw = profile_from_env("STOAT_QA_MOBILE");
    for key in ["token", "ca_der"] {
        let mut config: serde_json::Value = serde_json::from_str(&raw).unwrap();
        if key == "token" {
            config["token"] = serde_json::json!("x".repeat(43));
        } else {
            assert!(config["ca_der"].is_string());
            config["ca_der"] = serde_json::Value::Null;
        }
        let code = server.view().code.unwrap();
        assert!(
            Client::pair_with_config(&code, "invalid", Some(&config.to_string()), |_| {}).is_err()
        );
        assert!(server.view().pending.is_none());
        assert!(server.view().code.is_some());
    }
}

#[test]
#[ignore = "uses ephemeral IDs on the configured Internet relay, no workspace or system credentials"]
fn direct_then_resume_via_relay_after_address_change() {
    let server = Server::loopback();
    let key = SecretKey::generate();
    let start = |direct| {
        let (ep, auto) = runtime().unwrap().block_on(async {
            if direct {
                bind(
                    true,
                    true,
                    key.clone(),
                    0,
                    None,
                    server.shared.notify.clone(),
                )
                .await
                .unwrap()
            } else {
                // The original LAN route has disappeared. Reuse only the same
                // endpoint identity and the previously granted mobile credentials.
                let builder = Endpoint::builder(presets::Minimal)
                    .secret_key(key.clone())
                    .clear_ip_transports()
                    .alpns(vec![ALPN.to_vec()]);
                let (ep, auto) = Automatic::bind(builder, None, None).await.unwrap();
                (ep, Some(auto))
            }
        });
        let mut state = server.shared.state.lock().unwrap();
        assert!(state.loopback);
        state.reload().unwrap();
        state.alive = true;
        state.relay = true;
        state.automatic = auto;
        *server.endpoint.lock().unwrap() = Some(ep.clone());
        runtime()
            .unwrap()
            .spawn(bridge::listen(server.shared.clone(), ep, state.generation));
    };
    let then = Instant::now();
    start(true);
    server.invite().unwrap();
    let code = server.view().code.unwrap();
    let phone = thread::spawn(move || Client::pair(&code, "Phone"));
    let pending = wait_for(|| server.view().pending);
    server.approve(&pending.id).unwrap();
    let c = phone.join().unwrap().unwrap();
    eprintln!("cold desktop + direct pairing {:?}", then.elapsed());
    assert_eq!(c.link_status().path, crate::LinkPath::Direct);
    assert_eq!(server.view().devices[0].link.path, crate::LinkPath::Direct);
    wait_for(|| {
        (c.relay_status().state == crate::RelayState::Ready
            && server.view().relay_status.state == crate::RelayState::Ready)
            .then_some(())
    });
    assert_eq!(c.link_status().path, crate::LinkPath::Direct);
    let secret = zeroize::Zeroizing::new(c.credentials());
    server.stop().unwrap();
    wait_for(|| (c.link_status().path == crate::LinkPath::Offline).then_some(()));
    drop(c);

    let then = Instant::now();
    start(false);
    let restored = Client::restore(&secret).unwrap();
    let status = restored.link_status();
    eprintln!(
        "stale direct address + relay resume {:?}, observed RTT {:?} ms",
        then.elapsed(),
        status.rtt_ms
    );
    assert_eq!(status.path, crate::LinkPath::Relay);
    assert_eq!(server.view().devices[0].link.path, crate::LinkPath::Relay);
    assert!(status.rtt_ms.is_some());
    assert!(restored.credentials() == *secret);
    server.revoke(&pending.id).unwrap();
    wait_for(|| (restored.link_status().path == crate::LinkPath::Offline).then_some(()));
    server.stop().unwrap();
}
