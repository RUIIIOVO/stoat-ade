//! Uses only a short-lived, authenticated TLS relay on the local loopback.
//! The test never opens a terminal or touches an operating-system credential.
use super::*;
use std::{
    thread,
    time::{SystemTime, UNIX_EPOCH},
};
use stoat_link::{Client, desktop::Server};

fn wait(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(18);
    while !condition() {
        assert!(
            Instant::now() < deadline,
            "Timed out waiting for local relay"
        );
        thread::sleep(Duration::from_millis(30));
    }
}

#[test]
#[ignore = "requires an authenticated disposable loopback relay and fake Core"]
fn private_relay_renewal_keeps_account_and_drafts_but_honors_revocation() {
    assert_eq!(std::env::var("STOAT_HERDR_BIN").unwrap(), "/usr/bin/false");
    let load = |name: &str| {
        let data = std::fs::read(std::env::var_os(name).unwrap()).unwrap();
        let config: Value = serde_json::from_slice(&data).unwrap();
        assert!(
            config["url"]
                .as_str()
                .unwrap()
                .starts_with("https://127.0.0.1:")
        );
        config
    };
    let desktop = load("STOAT_QA_DESKTOP");
    let mut first = load("STOAT_QA_MOBILE");
    let second = load("STOAT_QA_RENEWAL");
    let server = Server::loopback();
    server.set_relay(&desktop.to_string()).unwrap();
    server.start_custom().unwrap();
    server.invite().unwrap();
    let code = server.view().code.unwrap();
    let until = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 4;
    first["expires_at"] = json!(until);
    let initial = first.to_string();
    let phone =
        thread::spawn(move || Client::pair_with_config(&code, "Phone", Some(&initial), |_| {}));
    wait(|| server.view().pending.is_some());
    let id = server.view().pending.unwrap().id;
    server.approve(&id).unwrap();
    let phone = phone.join().unwrap().unwrap();
    let original = Zeroizing::new(phone.credentials());
    let scope = phone.pairing_scope();
    let monitor = phone.monitor();
    assert_eq!(
        monitor.status().0.node,
        Some(stoat_link::RelayNode::Private)
    );
    // Idle expiry closes the actual endpoint, not just UI actions.
    wait(|| !server.view().devices[0].online);
    assert!(phone.request(Request::List).is_err());
    drop(phone);
    assert!(matches!(Client::restore(&original),Err(e) if e.starts_with("expired:")));
    assert!(Client::renew_private_relay(&original, &first.to_string()).is_err());

    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    app.local.bind(&scope, &[&original]);
    app.local
        .panes
        .entry("t1:1:codex".into())
        .or_default()
        .draft = "keep me".into();
    app.local.deliveries.push(model::Delivery {
        ticket: 1,
        target: "t1:1:codex".into(),
        caption: "test".into(),
        text: "unsure".into(),
    });
    app.save();
    let old = invoke(&mut app, json!({"op":"restore","secret":original.as_str()}));
    assert_eq!(old["connection"], "relay_expired");
    assert_eq!(old["forget_secret"], false);
    assert!(old["relay_url"] == desktop["url"]);
    assert!(!old.to_string().contains("keep me"));
    assert!(old["delivery"].is_null());

    let try_update = |app: &mut Mobile, profile: &Value| {
        invoke(
            app,
            json!({"op":"renew_relay","config":profile.to_string()}),
        )
    };
    for (field, value) in [
        ("url", json!("https://127.0.0.1:1/")),
        ("expires_at", json!(1)),
        ("token", first["token"].clone()),
        ("ca_der", json!("AQID")),
    ] {
        let mut invalid = second.clone();
        invalid[field] = value;
        let rejected = try_update(&mut app, &invalid);
        assert!(!rejected["error"].as_str().unwrap().is_empty());
        assert!(app.worker.is_none() && *app.secret == *original);
    }

    // Include a fresh certificate only when rotating it. Token-only updates
    // retain the private root and still require the relay to accept the token.
    let mut token_only = second.clone();
    token_only.as_object_mut().unwrap().remove("ca_der");
    let mut wrong = token_only.clone();
    wrong["token"] = json!("x".repeat(43));
    try_update(&mut app, &wrong);
    wait(|| {
        app.receive();
        app.worker.is_none()
    });
    assert!(app.renewal.is_none() && *app.secret == *original);
    assert_eq!(app.data.connection, "relay_expired");

    // If the phone goes to the background with a welcome already queued,
    // the abandoned rotation must not reach the native credential store.
    try_update(&mut app, &token_only);
    wait(|| {
        app.receive();
        app.data.relay_save.is_some()
    });
    let cancelled = invoke(
        &mut app,
        json!({"op":"sync_foreground","active":false,"suspend":true}),
    );
    assert_eq!(cancelled["connection"], "relay_expired");
    assert!(cancelled["relay_save"].is_null());
    assert_eq!(cancelled["secret"], "");
    assert!(*app.secret == *original);
    invoke(&mut app, json!({"op":"sync_foreground","active":true}));

    for success in [false, true] {
        let rotating = try_update(&mut app, &token_only);
        assert_eq!(rotating["relay_updating"], true);
        wait(|| {
            app.receive();
            app.data.relay_save.is_some()
        });
        let stamp = app.data.relay_save.unwrap();
        let saved = invoke(&mut app, json!({"op":"poll"}));
        assert_eq!(saved["connection"], "connecting");
        assert_eq!(saved["relay_save"], stamp);
        assert!(!saved["secret"].as_str().unwrap().is_empty());
        assert!(*app.secret == *original);
        app.command(Command::RelaySaved {
            id: stamp + 1,
            success: true,
        });
        assert!(*app.secret == *original);
        app.command(Command::RelaySaved { id: stamp, success });
        if success {
            assert_eq!(app.data.connection, "connected");
            assert!(app.secret.as_str() == saved["secret"].as_str().unwrap());
            assert_eq!(
                app.monitor.status().0.node,
                Some(stoat_link::RelayNode::Private)
            );
        } else {
            assert!(*app.secret == *original);
            assert_eq!(app.data.connection, "relay_expired");
        }
        assert_eq!(app.local.panes["t1:1:codex"].draft, "keep me");
        assert_eq!(app.local.deliveries.len(), 1);
    }
    app.command(Command::Disconnect);
    wait(|| !server.view().devices[0].online);
    assert_eq!(server.view().devices.len(), 1);
    let restored = Client::restore(&app.secret).unwrap();
    assert_eq!(restored.pairing_scope(), scope);
    drop(restored);
    server.revoke(&id).unwrap();
    app.command(Command::Reconnect);
    wait(|| {
        app.receive();
        app.data.connection == "revoked"
    });
    assert!(app.local.panes.is_empty() && app.local.deliveries.is_empty());
    assert!(app.secret.is_empty() && app.data.forget_secret);
    server.stop().unwrap();
}
