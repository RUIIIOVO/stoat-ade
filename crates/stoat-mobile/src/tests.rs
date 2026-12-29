mod private_relay;
mod receipts;

use super::*;
use serde_json::{Value, json};
use stoat_link::Host;

fn invoke(app: &mut Mobile, v: Value) -> Value {
    serde_json::from_str(&app.call(&v.to_string())).unwrap()
}
fn session(name: &str) -> Pane {
    Pane {
        previous: None,
        origin: None,
        launch_id: None,
        id: PaneId {
            address: "stoat-42/t1".into(),
            created_ms: 123,
        },
        agent: Some(name.into()),
        cwd: "/work".into(),
        title: "remote task".into(),
        status: "idle".into(),
    }
}
fn endpoint(online: bool) -> Vec<Host> {
    vec![Host {
        name: "stoat-42".into(),
        label: "Mac mini".into(),
        default_agent: Some("codex".into()),
        online,
        agents: vec!["codex".into(), "pi".into()],
    }]
}

#[test]
fn shell_switch_drops_old_screen_and_refuses_stale_commands() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    app.reconcile(vec![session("codex")], endpoint(true));
    let old = app.data.active.clone();
    app.data.screen = "private".into();
    app.data.entries = vec![Entry {
        role: "user".into(),
        text: "private".into(),
        ..Default::default()
    }];
    app.local.panes.get_mut(&old).unwrap().draft = "old draft".into();
    app.reconcile(vec![session("pi")], endpoint(true));
    assert_ne!(app.data.active, old);
    let state = invoke(
        &mut app,
        json!({"op":"send","text":"not for Pi","expected":old}),
    );
    assert_eq!(state["screen"], "");
    assert_eq!(state["entries"], json!([]));
    assert_eq!(state["draft"], "");
    assert!(!state["error"].as_str().unwrap().is_empty());
    assert_eq!(app.local.panes[&old].draft, "old draft");
}

#[test]
fn offline_remote_is_not_writable_even_with_a_previous_attachment() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    app.reconcile(vec![session("codex")], endpoint(true));
    app.data.connection = "connected".into();
    app.attached = app.data.active.clone();
    app.local.panes.get_mut(&app.attached).unwrap().terminal = true;
    app.data.terminal = true;
    assert!(app.can_write());
    app.reconcile(Vec::new(), endpoint(false));
    assert!(!app.can_write());
    assert_eq!(app.sessions.len(), 1);
    assert!(!app.sessions[0].online);
    assert_eq!(app.data.hosts[0].label, "Mac mini");
}

#[test]
fn relay_configuration_and_expiry_never_echo_private_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let token = "z".repeat(43);
    let config = json!({"url":"https://relay.example.test:443/","token":token});
    let state = invoke(
        &mut app,
        json!({"op":"import_relay","config":config.to_string()}),
    );
    assert!(
        state["relay_url"]
            .as_str()
            .unwrap()
            .contains("relay.example.test")
    );
    assert!(!state.to_string().contains(&token));
    app.data.connection = "connected".into();
    app.secret = Zeroizing::new("paired-device".into());
    app.local.panes.entry("pane".into()).or_default().draft = "unsent".into();
    app.local.deliveries.push(model::Delivery {
        ticket: 42,
        target: "pane".into(),
        caption: "Terminal".into(),
        text: "uncertain".into(),
    });
    app.save();
    app.failed("expired: private relay expired");
    let preserved = invoke(&mut app, json!({"op":"poll"}));
    assert_eq!(preserved["forget_secret"], false);
    assert_eq!(preserved["connection"], "relay_expired");
    assert_eq!(preserved["relay_url"], state["relay_url"]);
    assert_eq!(preserved["link_wake_ms"], 0);
    assert!(app.worker.is_none() && app.reconnect_at.is_none());
    assert_eq!(app.local.panes["pane"].draft, "unsent");
    assert_eq!(app.local.deliveries.len(), 1);
    assert!(!preserved.to_string().contains(&token));
    assert!(!preserved.to_string().contains("paired-device"));
    drop(app);
    let stored = std::fs::read_to_string(dir.path().join("mobile-v1.json")).unwrap();
    assert!(!stored.contains(&token) && !stored.contains("relay.example.test"));
    assert!(stored.contains("unsent") && stored.contains("uncertain"));
    let mut next = Mobile::new(dir.path().into(), "Phone");
    next.failed("revoked");
    let removed = invoke(&mut next, json!({"op":"poll"}));
    assert_eq!(removed["forget_secret"], true);
    assert_eq!(removed["connection"], "revoked");
    assert!(next.local.panes.is_empty() && next.local.deliveries.is_empty());
}

#[test]
fn conditional_poll_preserves_changes_and_preferences() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let initial = invoke(&mut app, json!({"op":"poll"}));
    let id = initial["revision"].clone();
    assert_eq!(
        invoke(&mut app, json!({"op":"poll","if_revision":id})),
        json!({"unchanged":true})
    );
    invoke(
        &mut app,
        json!({"op":"prefs","prefs":{"cursor":"bar","line_height":1.75,"ligatures":true}}),
    );
    let changed = invoke(&mut app, json!({"op":"poll","if_revision":id}));
    assert_eq!(changed["prefs"]["line_height"], 1.75);
    drop(app);
    let mut restored = Mobile::new(dir.path().into(), "Phone");
    let state = invoke(&mut restored, json!({"op":"poll"}));
    assert_eq!(state["prefs"]["cursor"], "bar");
    assert_eq!(state["prefs"]["ligatures"], true);
}

#[test]
fn preferences_and_task_confirmation_stay_bound_to_the_chosen_host() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let mut pane = session("pi");
    pane.status = "working".into();
    app.reconcile(vec![pane.clone()], endpoint(true));
    let id = app.data.active.clone();
    let result = invoke(
        &mut app,
        json!({"op":"prefs","prefs":{"restore":false,
        "start_terminal":true,"confirm":true,"default_agents":{"stoat-42":"pi","nonexistent":"codex"}}}),
    );
    assert_eq!(result["prefs"]["default_agents"], json!({"stoat-42":"pi"}));
    let closed = invoke(&mut app, json!({"op":"close","expected":id}));
    assert_eq!(closed["confirm_close"], id);
    assert_eq!(invoke(&mut app, json!({"op":"poll"}))["confirm_close"], "");
    drop(app);
    let mut restored = Mobile::new(dir.path().into(), "Phone");
    restored.reconcile(vec![pane], endpoint(true));
    let list = invoke(&mut restored, json!({"op":"search","text":"mini task"}));
    assert_eq!(list["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(list["active"], "");
    assert_eq!(list["prefs"]["start_terminal"], true);
    assert_eq!(list["prefs"]["default_agents"]["stoat-42"], "pi");
    let resumed = invoke(&mut restored, json!({"op":"select","id":id}));
    assert_eq!(resumed["active"], id);
}

#[test]
fn incremental_reads_keep_the_transcript_and_diff_counts_require_complete_hunks() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    app.reconcile(vec![session("codex")], endpoint(true));
    let id = app.data.active.clone();
    let entries = vec![
        stoat_link::Entry::File {
            path: "code.rs".into(),
            diff: "@@ -1 +1,2 @@\n-old\n+new\n+second".into(),
        },
        stoat_link::Entry::File {
            path: "unknown.md".into(),
            diff: "- list item\n+ list item".into(),
        },
    ];
    app.accept(
        Task::Read(id.clone()),
        Response::Conversation {
            native_draft: None,
            entries: Some(entries),
            choices: Default::default(),
            waiting: false,
        },
    );
    app.accept(
        Task::Read(id),
        Response::Conversation {
            native_draft: None,
            entries: None,
            choices: Default::default(),
            waiting: false,
        },
    );
    assert_eq!(app.data.screen, "");
    assert_eq!(app.data.entries.len(), 2);
    assert_eq!(app.data.entries[0].added, Some(2));
    assert_eq!(app.data.entries[0].removed, Some(1));
    assert_eq!(app.data.entries[1].added, None);
}

#[test]
fn chat_is_structured_after_toggling_and_stale_outputs_are_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    app.reconcile(vec![session("codex")], endpoint(true));
    let id = app.data.active.clone();
    app.command(Command::ToggleView);
    app.data.screen = "native terminal".into();
    app.command(Command::ToggleView);
    app.accept(
        Task::Poll(id.clone()),
        Response::Output {
            bytes: b"terminal prompt".to_vec(),
        },
    );
    app.accept(
        Task::Read(id.clone()),
        Response::Conversation {
            native_draft: None,
            entries: Some(vec![
                stoat_link::Entry::Thinking("summary".into()),
                stoat_link::Entry::Tool {
                    command: "pwd".into(),
                    output: "/work".into(),
                },
                stoat_link::Entry::Reply("**done**".into()),
            ]),
            choices: stoat_link::Choices {
                model: "sample".into(),
                effort: "low".into(),
                ..Default::default()
            },
            waiting: false,
        },
    );
    let view = invoke(&mut app, json!({"op":"poll"}));
    assert_eq!(view["screen"], "");
    assert_eq!(view["entries"][0]["role"], "thinking");
    assert_eq!(view["entries"][1]["detail"], "/work");
    assert_eq!(view["entries"][2]["text"], "**done**");
    assert_eq!(view["choices"]["effort"], "low");
    assert!(app.data.runs.is_empty());
}

#[test]
fn model_change_keeps_draft_and_rejects_inputs_for_previous_pane() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let mut p = session("codex");
    p.id.address = "t1".into();
    app.reconcile(vec![p.clone()], endpoint(true));
    let old = app.data.active.clone();
    app.command(Command::Draft {
        text: "keep me".into(),
    });
    p.previous = Some(p.id.clone());
    p.id.created_ms += 1;
    p.id.address = "t2".into();
    app.reconcile(vec![p], endpoint(true));
    assert_ne!(app.data.active, old);
    assert_eq!(app.local.panes[&app.data.active].draft, "keep me");
    let view = invoke(&mut app, json!({"op":"send","text":"stale","expected":old}));
    assert!(!view["error"].as_str().unwrap().is_empty());
}

#[test]
fn model_change_while_phone_stopped_keeps_draft() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = session("codex");
    p.id.address = "t1".into();
    {
        let mut app = Mobile::new(dir.path().into(), "Phone");
        app.reconcile(vec![p.clone()], vec![]);
        app.command(Command::Draft {
            text: "unsent".into(),
        });
    }
    p.previous = Some(p.id.clone());
    p.id.created_ms += 1;
    p.id.address = "t2".into();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    assert_eq!(app.local.panes.values().next().unwrap().draft, "unsent");
    app.reconcile(vec![p], vec![]);
    assert_eq!(app.local.panes[&app.data.active].draft, "unsent");
}

#[test]
fn offline_multiple_model_changes_keep_draft_selection_recipients_and_unread() {
    let dir = tempfile::tempdir().unwrap();
    let make =
        |name: &str, address: &str, created: u64, previous: Option<(&str, u64)>, log: &str| {
            let pane = session(name);
            let mut value = serde_json::to_value(pane).unwrap();
            value["id"] = json!({"address":address,"created_ms":created});
            value["previous"] = json!(previous.map(|(address, created_ms)| PaneId {
                address: address.into(),
                created_ms
            }));
            value["launch_id"] = json!(log);
            serde_json::from_value::<Pane>(value).unwrap()
        };
    let log = "2f77965d-c02a-4ad7-bebb-14634b26ef4f";
    let other = "bae552ee-a18a-464a-a94c-9fb407044ee9";
    let a = make("codex", "t1", 1, None, log);
    let b = make("claude", "t2", 2, None, other);
    let mut app = Mobile::new(dir.path().into(), "Phone");
    app.local.bind("same-pair", &[]);
    app.reconcile(vec![a.clone(), b.clone()], vec![]);
    app.command(Command::Select { id: key(&a) });
    app.command(Command::Draft {
        text: "unsent".into(),
    });
    app.command(Command::Recipient { id: key(&b) });
    app.command(Command::ToggleView);
    app.local.panes.get_mut(&key(&b)).unwrap().unread = true;
    app.save();
    drop(app);
    let mut app = Mobile::new(dir.path().into(), "Phone");
    app.local.bind("same-pair", &[]);
    let x = make("codex", "t9", 9, Some(("t3", 3)), log);
    let y = make("claude", "t8", 8, Some(("t4", 4)), other);
    app.reconcile(vec![x.clone(), y.clone()], vec![]);
    assert_eq!(app.data.active, key(&x));
    assert_eq!(app.local.panes[&key(&x)].draft, "unsent");
    assert_eq!(app.local.panes[&key(&x)].recipient, key(&y));
    assert!(app.local.panes[&key(&y)].unread);
    assert!(app.data.terminal);
    assert!(!app.local.panes.contains_key(&key(&a)));
    let stale = invoke(
        &mut app,
        json!({"op":"send","expected":key(&a),"text":"unsafe"}),
    );
    assert!(!stale["error"].as_str().unwrap().is_empty());
    app.local.bind("second-pair", &[]);
    assert!(app.local.panes.is_empty());
}

#[test]
fn missing_local_pane_draft_is_recoverable_but_not_actionable() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let mut p = session("codex");
    p.id.address = "t1".into();
    app.local.bind("one-pair", &[]);
    app.reconcile(vec![p.clone()], Vec::new());
    app.command(Command::Draft {
        text: "not delivered".into(),
    });
    app.reconcile(Vec::new(), Vec::new());
    assert!(app.panes.is_empty());
    assert_eq!(app.local.panes[&key(&p)].draft, "not delivered");
    app.data.connection = "connected".into();
    let before = invoke(
        &mut app,
        json!({"op":"review_draft","id":key(&p),"discard":true}),
    );
    assert_eq!(before["recoverable"][0], key(&p));
    assert!(before["preview"].is_null());
    let preview = invoke(&mut app, json!({"op":"review_draft","id":key(&p)}));
    assert_eq!(preview["preview"]["text"], "not delivered");
    app.stop_worker();
    assert!(app.data.preview.is_none());
    assert!(app.data.recoverable.is_empty());
    app.local.bind("another-pair", &[]);
    assert!(app.local.panes.is_empty());
}

#[test]
fn account_storage_and_pairing_do_not_reset_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    app.account.load();
    let startup = invoke(&mut app, json!({"op":"poll"}));
    let id = startup["account_vault"]["id"].as_u64().unwrap();
    assert_eq!(startup["account_vault"]["op"], "load");
    assert!(app.account.value(id).is_none());
    app.account_complete(id, false, b"");
    let locked = invoke(
        &mut app,
        json!({"op":"poll","if_revision":startup["revision"]}),
    );
    assert_eq!(locked["account"]["status"], "locked");
    let export = invoke(&mut app, json!({"op":"sync_settings","action":"export"}));
    assert!(
        export["sync_preview"]
            .as_str()
            .unwrap()
            .contains("language")
    );
    let retry = invoke(
        &mut app,
        json!({"op":"sync_settings","action":"retry_account"}),
    );
    let next = retry["account_vault"]["id"].as_u64().unwrap();
    assert_ne!(id, next);
    let fake = "sensitive-account-fixture";
    app.account_complete(id, true, b"");
    app.account_complete(next, true, fake.as_bytes());
    let damaged = invoke(&mut app, json!({"op":"poll"}));
    assert!(!damaged.to_string().contains(fake));
    assert_eq!(damaged["account"]["status"], "damaged");
    let unpaired = invoke(&mut app, json!({"op":"forget"}));
    assert_eq!(unpaired["account"]["status"], "damaged");
    assert_eq!(unpaired["forget_secret"], true);
    app.data.connection = "offline".into();
    app.secret = Zeroizing::new("paired-secret-fixture".into());
    let remove = invoke(
        &mut app,
        json!({"op":"sync_settings","action":"remove_account"}),
    );
    app.account_complete(remove["account_vault"]["id"].as_u64().unwrap(), true, b"");
    let removed = invoke(&mut app, json!({"op":"poll"}));
    assert_eq!(removed["account"]["status"], "forgotten");
    assert_eq!(removed["connection"], "offline");
    assert_eq!(removed["forget_secret"], false);
    assert!(app.secret.as_str() == "paired-secret-fixture");
    drop(app);
    let bytes = std::fs::read_to_string(dir.path().join("mobile-v1.json")).unwrap();
    assert!(!bytes.contains(fake));
    assert!(!bytes.contains("paired-secret-fixture"));
}

#[test]
fn automatic_retry_is_inline_and_manual_disconnect_is_sticky() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    app.data.connection = "connected".into();
    app.secret = Zeroizing::new("fixture".into());
    app.failed("offline: closed");
    let now = invoke(&mut app, json!({"op":"poll"}));
    assert_eq!(now["error"], "");
    assert_eq!(now["connection"], "offline");
    assert!(now["retry_at_ms"].as_u64().unwrap() > 0);
    assert!(now["link_wake_ms"].as_u64().unwrap() <= 2000);
    let stopped = invoke(&mut app, json!({"op":"disconnect"}));
    assert!(stopped["retry_at_ms"].is_null());
    assert_eq!(stopped["link_wake_ms"], 0);
    let network = invoke(&mut app, json!({"op":"network_change"}));
    assert_eq!(network["connection"], "offline");
    assert!(app.reconnect_at.is_none() && app.worker.is_none());
}
