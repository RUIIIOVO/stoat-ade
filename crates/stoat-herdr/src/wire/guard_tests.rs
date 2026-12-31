//! Drive the real submission path over a local loopback pipe. No PTY,
//! user account, running agent, network, or Herdr daemon is involved.
use super::*;
use crate::{Client, Terminal};
use std::process::ChildStdout;

fn loopback() -> (Arc<Transport>, ChildStdout) {
    let mut child = Command::new("/bin/cat")
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let frames = child.stdout.take().unwrap();
    let conn = Arc::new(Transport {
        output: Mutex::new(child.stdin.take().unwrap()),
        child: Mutex::new(child),
        next: AtomicU64::new(2),
        routes: Mutex::new(Routes::default()),
    });
    (conn, frames)
}

fn submit(
    agent: &str,
    managed: bool,
    screen: &str,
    complete: bool,
    expected: Option<&str>,
) -> (Result<(), String>, Vec<Value>) {
    let (transport, mut frames) = loopback();
    let weak = Arc::downgrade(&transport);
    let client = Client {
        transport,
        session: format!("fixture-{}", uuid::Uuid::new_v4()),
    };
    let mut live = Terminal {
        address: "t1".into(),
        created_ms: 100,
        state: "live".into(),
        agent: Some(agent.into()),
        argv: vec![agent.into()],
        ..Terminal::default()
    };
    if managed {
        live.labels.insert("stoat-agent".into(), agent.into());
    }
    let snapshot = live.clone();
    let mut actions = vec![];
    let result = std::thread::scope(|scope| {
        let send = scope.spawn(move || client.send_message(&snapshot, "new", !managed, expected));
        while let Ok((_, _, data)) = read_frame(&mut frames) {
            let call: Value = serde_json::from_slice(&data).unwrap();
            let id = call["id"].as_u64().unwrap();
            let reply = match call["method"].as_str().unwrap() {
                "terminal.get" => json!(live),
                "terminal.read" => json!({"text":screen,"complete":complete,"how":"screen"}),
                _ => {
                    actions.push(call);
                    json!({})
                }
            };
            let response = json!({"id":id, "result":reply});
            receive(
                &weak.upgrade().unwrap(),
                0,
                DATA,
                &serde_json::to_vec(&response).unwrap(),
            );
        }
        send.join().unwrap()
    });
    (result, actions)
}

#[test]
fn uncertain_or_pending_text_never_reaches_core() {
    for (agent, screen, complete) in [
        ("codex", "› pending\n\n  branch-only", true),
        ("codex", "› Ask Codex anything\n\n  GPT-6 · /work", false),
        ("codex", "› edit partly clipped", true),
        (
            "codex",
            "› [Pasted Content 894 chars]\n\n  GPT-6 · /work",
            true,
        ),
        ("pi", "─── ↑ 1 more ──────\n\n────────\n/work", true),
        ("pi", "────────\n\n────────\n❯ 1. Yes", true),
        (
            "pi",
            "────────\nnot submitted\n────────\n/work\n0%/1M (auto)",
            true,
        ),
        ("claude", "❯ draft (lower border missing)", true),
        ("claude", "Trust this folder?\n❯ 1. Yes", true),
    ] {
        for managed in [true, false] {
            let (result, sent) = submit(agent, managed, screen, complete, None);
            assert!(
                result.is_err() && sent.is_empty(),
                "{agent}, managed={managed}: {sent:?}"
            );
        }
    }
}

#[test]
fn ordinary_sends_keep_native_idle_checks_and_mirrored_edits_are_explicit() {
    for (agent, screen) in [
        ("codex", "› Ask Codex anything\n\n  GPT-6 · /work"),
        ("claude", "────────\n❯\n────────\n  ? for shortcuts"),
        ("pi", "────────\n\n────────\n/work\n0%/1M (auto)"),
    ] {
        for managed in [true, false] {
            let (result, actions) = submit(agent, managed, screen, true, None);
            result.unwrap();
            assert_eq!(actions.len(), 1);
            assert_eq!(actions[0]["method"], "terminal.send");
            assert_eq!(actions[0]["params"]["text"], "new");
            if !managed {
                assert_eq!(actions[0]["params"]["if"], "idle");
            }
        }
    }
    let screen = "› new\n\n  GPT-6 · /work";
    let (result, actions) = submit("codex", true, screen, true, Some("new"));
    result.unwrap();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0]["params"]["keys"], json!(["enter"]));
    for (managed, expected) in [(true, "changed"), (false, "new")] {
        let (result, actions) = submit("codex", managed, screen, true, Some(expected));
        assert!(result.is_err() && actions.is_empty());
    }
}

// Pump a finite fixture through the production reader. EOF is expected.
fn receive(conn: &Arc<Transport>, channel: u32, kind: u8, body: &[u8]) {
    let mut bytes = Vec::new();
    write_frame(&mut bytes, channel, kind, body).unwrap();
    let mut input = bytes.as_slice();
    let end = listen(Arc::downgrade(conn), &mut input).unwrap_err();
    assert!(input.is_empty() && end.starts_with("Herdr disconnected:"));
}

fn attach(conn: &Arc<Transport>, frames: &mut ChildStdout, channel: u32) -> Attachment {
    std::thread::scope(|scope| {
        let client = scope.spawn(|| conn.attach("t1", 80, 24, 0, None));
        let (ch, kind, data) = read_frame(frames).unwrap();
        assert_eq!((ch, kind), (0, DATA));
        let call: Value = serde_json::from_slice(&data).unwrap();
        assert_eq!(call["method"], "terminal.attach");
        let reply = json!({"id":call["id"],"result":{"channel":channel}});
        receive(conn, 0, DATA, &serde_json::to_vec(&reply).unwrap());
        client.join().unwrap().unwrap()
    })
}

#[test]
fn full_view_detaches_without_replaying_input_or_closing_the_replacement() {
    let (conn, mut frames) = loopback();
    let first = attach(&conn, &mut frames, 8);
    for _ in 0..256 {
        receive(&conn, 8, DATA, b"x");
        assert_eq!(
            read_frame(&mut frames).unwrap(),
            (8, CREDIT, 1u32.to_le_bytes().to_vec())
        );
    }
    receive(&conn, 8, DATA, b"overflow");
    assert_eq!(read_frame(&mut frames).unwrap(), (8, CLOSE, vec![]));
    assert!(first.write(b"stale").is_err());
    assert!(first.resize(55, 23).is_err());
    assert!(first.focus(true).is_err());

    let next = attach(&conn, &mut frames, 8);
    assert!(first.write(b"still stale").is_err());
    drop(first);
    next.write(b"new").unwrap();
    assert_eq!(read_frame(&mut frames).unwrap(), (8, DATA, b"new".to_vec()));
}

#[test]
fn delivery_locks_only_one_terminal_across_connections() {
    let (transport, _rx) = loopback();
    let (other, _other_rx) = loopback();
    let session = format!("delivery-{}", uuid::Uuid::new_v4());
    let client = Client {
        transport,
        session: session.clone(),
    };
    let second = Client {
        transport: other,
        session,
    };
    let terminal = Terminal {
        address: "t1".into(),
        created_ms: 24,
        ..Default::default()
    };
    let delivery = client.begin_delivery(&terminal).unwrap();
    assert!(second.begin_delivery(&terminal).is_err());
    assert!(second.delivering(&terminal));
    let other = Terminal {
        address: "t2".into(),
        ..terminal.clone()
    };
    assert!(second.begin_delivery(&other).is_ok());
    drop(delivery);
    assert!(!second.delivering(&terminal));
    assert!(second.begin_delivery(&terminal).is_ok());
}
