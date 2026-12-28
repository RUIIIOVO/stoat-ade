//! Opt in only with a separate, empty Herdr session and app data directory.
//! The network server binds exclusively to loopback. No model or relay calls.
#![cfg(any(target_os = "linux", target_os = "macos"))]
use serde_json::{Value, json};
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};
use stoat_link::desktop::Server;
use stoat_mobile::Mobile;

fn command(phone: &mut Mobile, command: Value) -> Value {
    serde_json::from_str(&phone.call(&command.to_string())).unwrap()
}
fn poll(phone: &mut Mobile) -> Value {
    command(phone, json!({"op":"poll"}))
}
fn wait(phone: &mut Mobile, step: &str, condition: impl Fn(&Value) -> bool) -> Value {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let state = poll(phone);
        if condition(&state) {
            return state;
        }
        assert!(
            Instant::now() < until,
            "Timed out at {step}. Link {}, error {}",
            state["connection"],
            state["error"]
        );
        thread::sleep(Duration::from_millis(70));
    }
}
fn prepare(phone: &mut Mobile, server: &Server) -> String {
    server.invite().unwrap();
    let code = server.view().code.unwrap();
    let state = command(phone, json!({"op":"pair","code":code}));
    assert_eq!(state["connection"], "pairing");
    let waiting = wait(phone, "verification", |v| {
        server.view().pending.is_some() && v["verification"].as_str().is_some_and(|s| !s.is_empty())
    });
    assert_eq!(waiting["sessions"], json!([]));
    let id = server.view().pending.unwrap().id;
    assert!(id.ends_with(waiting["verification"].as_str().unwrap()));
    id
}

#[test]
#[ignore = "requires an empty Herdr session with isolated storage and a loopback server"]
fn paired_phone_lifecycle() {
    assert_eq!(std::env::var("STOAT_LINK_LOOPBACK").unwrap(), "1");
    let session = std::env::var("STOAT_HERDR_SESSION").unwrap();
    assert!(session.starts_with("sqa-"));
    for key in ["XDG_CONFIG_HOME", "XDG_STATE_HOME", "STOAT_DATA_DIR"] {
        assert!(std::env::var(key).unwrap().contains(&session));
    }
    let core = stoat_herdr::Client::connect().unwrap();
    assert!(core.list().unwrap().terminals.is_empty());
    let dir = std::env::var("STOAT_DATA_DIR").unwrap();
    let server = Server::loopback();
    server.start(false).unwrap();
    assert!(!server.view().relay);
    let mut mobile = Mobile::new(dir.clone().into(), "phone");
    let cancelled = prepare(&mut mobile, &server);
    let cancelled_view = command(&mut mobile, json!({"op":"forget"}));
    assert_eq!(cancelled_view["forget_secret"], true);
    wait(&mut mobile, "cancelled pending request", |_| {
        server.view().pending.is_none()
    });
    assert!(server.approve(&cancelled).is_err());
    let denied = prepare(&mut mobile, &server);
    server.reject(&denied).unwrap();
    let state = wait(&mut mobile, "denial", |s| s["connection"] == "unpaired");
    assert!(state["sessions"].as_array().unwrap().is_empty());
    assert_eq!(state["secret"], "");
    assert!(server.view().devices.is_empty());
    let id = prepare(&mut mobile, &server);
    server.approve(&id).unwrap();
    let paired = wait(&mut mobile, "authorization", |s| {
        s["connection"] == "connected"
    });
    assert_eq!(paired["link"]["path"], "direct");
    assert!(paired["link"]["node"].is_null());
    assert_eq!(paired["relay_status"]["state"], "disabled");
    let observed = command(&mut mobile, json!({"op":"network_change"}));
    assert!(observed["error"].as_str().unwrap().is_empty());
    assert_eq!(observed["link"]["path"], "direct");
    let secret = paired["secret"].as_str().unwrap().to_string();
    assert!(!secret.is_empty());
    assert_eq!(poll(&mut mobile)["secret"], "");
    wait(&mut mobile, "host list", |s| {
        !s["hosts"].as_array().unwrap().is_empty()
    });
    command(
        &mut mobile,
        json!({"op":"open","kind":"terminal","cwd":dir}),
    );
    let view = wait(&mut mobile, "terminal startup", |s| {
        s["terminal"] == true && !s["screen"].as_str().unwrap().is_empty()
    });
    let first = view["active"].as_str().unwrap().to_owned();
    let address = core.list().unwrap().terminals[0].address.clone();
    command(
        &mut mobile,
        json!({"op":"write","text":"printf 'paired-%d\\n' 427\r"}),
    );
    wait(&mut mobile, "mobile to desktop", |s| {
        s["screen"].as_str().unwrap().contains("paired-427")
    });
    assert!(core.read(&address, 0).unwrap().contains("paired-427"));
    let desktop = core.attach(&address, 80, 24).unwrap();
    desktop.write(b"printf 'returned-%d\\n' 428\r").unwrap();
    wait(&mut mobile, "desktop to mobile", |s| {
        s["screen"].as_str().unwrap().contains("returned-428")
    });
    drop(desktop);
    command(&mut mobile, json!({"op":"resize","cols":38,"rows":32}));
    let line = "long-scrollback-line-1234567890123456789012345678901234567890";
    command(
        &mut mobile,
        json!({"op":"write","text":format!("printf '{line}-%d\\n' 941\r")}),
    );
    wait(&mut mobile, "long command output", |v| {
        v["screen"]
            .as_str()
            .unwrap()
            .contains(&format!("{line}-941"))
    });
    for _ in 0..6 {
        let _ = poll(&mut mobile);
        thread::sleep(Duration::from_millis(90));
    }
    assert!(
        core.read(&address, 256)
            .unwrap()
            .contains(&format!("{line}-941")),
        "Core lost the long line before resizing"
    );
    command(&mut mobile, json!({"op":"resize","cols":31,"rows":20}));
    wait(&mut mobile, "narrow screen restoration", |v| {
        v["screen"]
            .as_str()
            .unwrap()
            .contains(&format!("{line}-941"))
    });
    for _ in 0..6 {
        let _ = poll(&mut mobile);
        thread::sleep(Duration::from_millis(90));
    }
    assert!(
        core.read(&address, 256)
            .unwrap()
            .contains(&format!("{line}-941")),
        "Core lost the long line after resizing"
    );
    command(&mut mobile, json!({"op":"rename","title":"同步终端"}));
    wait(&mut mobile, "title", |s| {
        s["sessions"][0]["title"] == "同步终端"
    });
    assert_eq!(
        core.list().unwrap().terminals[0].labels["title"],
        "同步终端"
    );
    command(&mut mobile, json!({"op":"draft","text":"隔离的草稿"}));
    command(
        &mut mobile,
        json!({"op":"open","kind":"terminal","cwd":dir}),
    );
    let second = wait(&mut mobile, "new tab", |s| {
        s["sessions"].as_array().unwrap().len() == 2 && s["active"] != first
    });
    assert_eq!(second["draft"], "");
    let matches = command(&mut mobile, json!({"op":"search","text":"同步"}));
    assert_eq!(matches["sessions"].as_array().unwrap().len(), 1);
    let selected = command(&mut mobile, json!({"op":"select","id":first}));
    assert_eq!(selected["draft"], "隔离的草稿");
    assert_eq!(selected["sessions"].as_array().unwrap().len(), 2);
    let disconnected = command(&mut mobile, json!({"op":"disconnect"}));
    assert_eq!(disconnected["connection"], "offline");
    assert_eq!(disconnected["link"]["path"], "offline");
    assert!(disconnected["link"]["rtt_ms"].is_null());
    let manual = command(&mut mobile, json!({"op":"network_change"}));
    assert_eq!(manual["connection"], "offline");
    assert_eq!(manual["link_wake_ms"], 0);
    assert_eq!(core.list().unwrap().terminals.len(), 2);
    drop(mobile);
    std::thread::sleep(std::time::Duration::from_millis(400));
    let archive = Path::new(&dir).join("mobile-v1.json");
    let saved = std::fs::read_to_string(&archive).unwrap();
    assert!(!saved.contains(&secret) && !saved.contains("paired-427"));
    // Simulate upgrading an existing phone whose private store is still
    // keyed by the exact v1 credential string.
    let mut legacy: Value = serde_json::from_str(&saved).unwrap();
    let scope = legacy
        .as_object_mut()
        .unwrap()
        .remove("pairing_scope")
        .unwrap();
    assert!(scope.as_str().is_some_and(|s| !s.is_empty()));
    assert!(legacy["owner"] == blake3::hash(secret.as_bytes()).to_hex().as_str());
    std::fs::write(&archive, serde_json::to_vec(&legacy).unwrap()).unwrap();
    let mut resumed = Mobile::new(dir.into(), "phone");
    command(&mut resumed, json!({"op":"restore","secret":secret}));
    let restored = wait(&mut resumed, "restore", |s| {
        s["active"] == first && s["screen"].as_str().unwrap().contains("returned-428")
    });
    assert_eq!(restored["draft"], "隔离的草稿");
    wait(&mut resumed, "full line after reconnect", |v| {
        v["screen"]
            .as_str()
            .unwrap()
            .contains(&format!("{line}-941"))
    });
    // Backgrounding differs from an explicit disconnect. A command that
    // just entered the queue must reach its original pane once before resume.
    command(
        &mut resumed,
        json!({"op":"write","expected":first,"text":"printf 'suspend-%d\\n' 935\r"}),
    );
    command(
        &mut resumed,
        json!({"op":"sync_foreground","active":false,"suspend":true}),
    );
    let paused = wait(&mut resumed, "link suspended", |v| {
        v["connection"] == "offline" && !server.view().devices.iter().any(|d| d.online)
    });
    assert_eq!(paused["link_wake_ms"], 0);
    let migrated: Value = serde_json::from_slice(&std::fs::read(&archive).unwrap()).unwrap();
    assert!(migrated["pairing_scope"] == scope);
    assert!(migrated["owner"] == legacy["owner"]);
    command(&mut resumed, json!({"op":"sync_foreground","active":true}));
    let again = wait(&mut resumed, "foreground after write", |v| {
        v["terminal_ready"] == true && v["screen"].as_str().unwrap().contains("suspend-935")
    });
    assert_eq!(again["active"], first);
    assert_eq!(again["link"]["path"], "direct");
    assert_eq!(again["draft"], "隔离的草稿");
    assert_eq!(
        core.read(&address, 256)
            .unwrap()
            .matches("suspend-935")
            .count(),
        1
    );
    server.revoke(&id).unwrap();
    let revoked = wait(&mut resumed, "revocation", |s| s["connection"] == "revoked");
    assert_eq!(revoked["forget_secret"], true);
    assert_eq!(revoked["screen"], "");
    assert_eq!(revoked["draft"], "");
    assert_eq!(revoked["sessions"], json!([]));
    assert!(server.view().devices.is_empty());
    server.stop().unwrap();
    let remaining = core.list().unwrap().terminals;
    assert_eq!(remaining.len(), 2);
    for pane in remaining {
        core.kill(&pane.address).unwrap();
    }
}
