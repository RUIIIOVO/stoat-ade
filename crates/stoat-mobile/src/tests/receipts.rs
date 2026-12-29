use super::*;

fn connected(
    app: &mut Mobile,
) -> (
    std::sync::mpsc::SyncSender<Reply>,
    std::sync::mpsc::Receiver<(Task, Request)>,
) {
    let (worker, events, tasks) = Worker::test_channels();
    app.worker = Some(worker);
    app.local.bind("temporary", &[]);
    app.secret = Zeroizing::new("temporary".into());
    app.data.connection = "connected".into();
    let source = session("codex");
    let mut target = session("pi");
    target.id.address = "stoat-42/t2".into();
    target.title = "other recipient".into();
    app.reconcile(vec![source, target], endpoint(true));
    app.next_list = Instant::now() + Duration::from_secs(60);
    app.next_read = app.next_list;
    (events, tasks)
}

fn stage_forward(app: &mut Mobile, tasks: &std::sync::mpsc::Receiver<(Task, Request)>) -> Task {
    let recipient = app.sessions[1].id.clone();
    invoke(app, json!({"op":"recipient","id":recipient}));
    let view = invoke(
        app,
        json!({"op":"send","text":"outbound","expected_recipient":recipient}),
    );
    assert_eq!(view["busy"], true);
    let (task, request) = tasks.try_recv().unwrap();
    assert!(
        matches!(request,Request::Send{pane,expected_agent,..} if pane.address=="stoat-42/t2" && expected_agent=="pi")
    );
    task
}

#[test]
fn late_receipt_after_disconnect_does_not_leave_a_resendable_draft() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (events, tasks) = connected(&mut app);
    let send = stage_forward(&mut app, &tasks);
    let offline = invoke(&mut app, json!({"op":"disconnect"}));
    assert_eq!(offline["link_wake_ms"], 250);
    assert!(app.worker.is_none() && app.reconnect_at.is_none());
    events.send(Reply::Data(send, Ok(Response::Ok))).unwrap();
    let view = invoke(&mut app, json!({"op":"poll"}));
    assert_eq!(view["link_wake_ms"], 0);
    assert!(app.local.deliveries.is_empty());
    assert_eq!(view["draft"], "");
    assert_eq!(view["recipient"], "");
    assert!(view["delivery"].is_null());
}

#[test]
fn missing_receipt_survives_restart_and_preserves_original_target() {
    let dir = tempfile::tempdir().unwrap();
    {
        let mut app = Mobile::new(dir.path().into(), "Phone");
        let (_events, tasks) = connected(&mut app);
        stage_forward(&mut app, &tasks);
        invoke(&mut app, json!({"op":"disconnect"}));
    }
    let mut restored = Mobile::new(dir.path().into(), "Phone");
    assert!(invoke(&mut restored, json!({"op":"poll"}))["delivery"].is_null());
    let (_events, tasks) = connected(&mut restored);
    let view = invoke(&mut restored, json!({"op":"poll"}));
    assert_eq!(view["draft"], "");
    assert_eq!(view["recipient"], "");
    assert_eq!(view["delivery"]["text"], "outbound");
    assert_eq!(view["delivery"]["target"], restored.sessions[1].id);
    assert!(tasks.try_recv().is_err());
}

#[test]
fn receipt_preserves_new_edit_even_when_it_matches_the_previous_text() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (events, tasks) = connected(&mut app);
    let send = stage_forward(&mut app, &tasks);
    invoke(&mut app, json!({"op":"draft","text":"new"}));
    invoke(&mut app, json!({"op":"draft","text":"outbound"}));
    events.send(Reply::Data(send, Ok(Response::Ok))).unwrap();
    let view = invoke(&mut app, json!({"op":"poll"}));
    assert_eq!(view["draft"], "outbound");
    assert_eq!(view["recipient"], app.sessions[1].id);
    assert!(view["delivery"].is_null());
}

#[test]
fn delayed_edit_keeps_the_recipient_after_a_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (events, tasks) = connected(&mut app);
    let source = app.sessions[0].id.clone();
    let recipient = app.sessions[1].id.clone();
    let send = stage_forward(&mut app, &tasks);
    events.send(Reply::Data(send, Ok(Response::Ok))).unwrap();
    invoke(&mut app, json!({"op":"poll"}));
    let view = invoke(
        &mut app,
        json!({"op":"draft","expected":source,"expected_recipient":recipient,"text":"next edit"}),
    );
    assert_eq!(view["draft"], "next edit");
    assert_eq!(view["recipient"], recipient);
}

#[test]
fn queued_receipt_is_drained_before_releasing_the_worker() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (events, tasks) = connected(&mut app);
    let send = stage_forward(&mut app, &tasks);
    events.send(Reply::Data(send, Ok(Response::Ok))).unwrap();
    invoke(&mut app, json!({"op":"disconnect"}));
    assert!(app.local.deliveries.is_empty());
    assert!(app.local.panes[&app.data.active].draft.is_empty());
}

#[test]
fn explicit_rejection_keeps_the_addressed_draft_for_manual_retry() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (events, tasks) = connected(&mut app);
    let send = stage_forward(&mut app, &tasks);
    events
        .send(Reply::Data(send, Err("blocked: approval".into())))
        .unwrap();
    let view = invoke(&mut app, json!({"op":"poll"}));
    assert_eq!(view["draft"], "outbound");
    assert_eq!(view["recipient"], app.sessions[1].id);
    assert!(view["delivery"].is_null());
    assert!(!view["error"].as_str().unwrap().is_empty());
    assert!(
        tasks
            .try_iter()
            .all(|(_, r)| !matches!(r, Request::Send { .. }))
    );
}

#[test]
fn interrupted_send_is_durable_and_review_never_replays_or_retargets() {
    let dir = tempfile::tempdir().unwrap();
    let snapshot = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (_events, tasks) = connected(&mut app);
    stage_forward(&mut app, &tasks);
    // Model termination before any lifecycle callback or Store::drop.
    std::fs::copy(
        dir.path().join("mobile-v1.json"),
        snapshot.path().join("mobile-v1.json"),
    )
    .unwrap();
    let mut restored = Mobile::new(snapshot.path().into(), "Phone");
    let (_events, tasks) = connected(&mut restored);
    let view = invoke(&mut restored, json!({"op":"poll"}));
    let target = restored.sessions[1].id.clone();
    let ticket = view["delivery"]["ticket"].as_u64().unwrap();
    assert!(ticket > 0);
    assert_eq!(view["draft"], "");
    assert_eq!(view["recipient"], "");
    assert_eq!(view["delivery"]["target"], target);
    let next = invoke(&mut restored, json!({"op":"open_delivery","ticket":ticket}));
    assert_eq!(next["active"], target);
    assert_eq!(next["draft"], "");
    invoke(&mut restored, json!({"op":"send","text":"outbound"}));
    assert!(
        tasks
            .try_iter()
            .all(|(_, r)| !matches!(r, Request::Send { .. }))
    );
    invoke(
        &mut restored,
        json!({"op":"dismiss_delivery","ticket":ticket+1}),
    );
    assert!(restored.data.delivery.is_some());
    invoke(
        &mut restored,
        json!({"op":"dismiss_delivery","ticket":ticket}),
    );
    assert!(restored.data.delivery.is_none());
    assert!(
        tasks
            .try_iter()
            .all(|(_, r)| !matches!(r, Request::Send { .. }))
    );
}

#[test]
fn failed_checkpoint_blocks_network_delivery() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("mobile-v1.json"), b"{invalid").unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (_events, tasks) = connected(&mut app);
    let view = invoke(&mut app, json!({"op":"send","text":"keep this"}));
    assert_eq!(view["draft"], "keep this");
    assert!(!view["error"].as_str().unwrap().is_empty());
    assert!(view["delivery"].is_null());
    assert!(tasks.try_recv().is_err());
}

#[test]
fn unpair_drops_uncertain_text_and_late_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (events, tasks) = connected(&mut app);
    let send = stage_forward(&mut app, &tasks);
    invoke(&mut app, json!({"op":"disconnect"}));
    invoke(&mut app, json!({"op":"forget"}));
    assert!(events.send(Reply::Data(send, Ok(Response::Ok))).is_err());
    assert!(app.local.deliveries.is_empty());
    drop(app);
    assert!(
        !std::fs::read_to_string(dir.path().join("mobile-v1.json"))
            .unwrap()
            .contains("outbound")
    );
}

#[test]
fn late_receipt_after_reconnect_never_clears_a_new_submission() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (first, previous) = connected(&mut app);
    let old = stage_forward(&mut app, &previous);
    invoke(&mut app, json!({"op":"disconnect"}));
    let (second, tasks) = connected(&mut app);
    let state = invoke(&mut app, json!({"op":"send","text":"different"}));
    let (send, _) = tasks.try_recv().unwrap();
    assert_eq!(state["delivery"]["text"], "outbound");
    first.send(Reply::Data(old, Ok(Response::Ok))).unwrap();
    let state = invoke(&mut app, json!({"op":"poll"}));
    assert!(state["delivery"].is_null());
    assert_eq!(state["draft"], "different");
    assert_eq!(state["busy"], true);
    second.send(Reply::Data(send, Ok(Response::Ok))).unwrap();
    let state = invoke(&mut app, json!({"op":"poll"}));
    assert_eq!(state["draft"], "");
    assert_eq!(state["busy"], false);
}

#[test]
fn unrecognized_editor_is_a_refusal_not_an_unknown_delivery() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (events, tasks) = connected(&mut app);
    let send = stage_forward(&mut app, &tasks);
    events
        .send(Reply::Data(
            send,
            Err("editor: cannot identify native input".into()),
        ))
        .unwrap();
    let view = invoke(&mut app, json!({"op":"poll"}));
    assert_eq!(view["draft"], "outbound");
    assert_eq!(view["recipient"], app.sessions[1].id);
    assert!(view["delivery"].is_null());
}

#[test]
fn uncertain_submission_follows_verified_model_replacement_without_resending() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (_events, tasks) = connected(&mut app);
    let mut current = session("codex");
    current.id.address = "t1".into();
    current.launch_id = Some("2f77965d-c02a-4ad7-bebb-14634b26ef4f".into());
    app.reconcile(vec![current.clone()], Vec::new());
    invoke(&mut app, json!({"op":"send","text":"pending"}));
    let (task, _) = tasks.try_recv().unwrap();
    let Task::Send(ticket) = task else {
        panic!("submission missing")
    };
    app.finish_send(ticket, Outcome::Unknown);
    app.mutation_pending = false;
    // A refresh can land between the old CLI exiting and its successor
    // becoming visible. Retain the identity of unresolved deliveries.
    app.reconcile(Vec::new(), Vec::new());
    current.previous = Some(PaneId {
        address: "t2".into(),
        created_ms: 124,
    });
    current.id.address = "t3".into();
    current.id.created_ms = 125;
    app.reconcile(vec![current.clone()], Vec::new());
    assert_eq!(app.review().unwrap().target, key(&current));
    invoke(&mut app, json!({"op":"send","text":"pending"}));
    assert!(
        tasks
            .try_iter()
            .all(|(_, r)| !matches!(r, Request::Send { .. }))
    );
}

#[test]
fn editing_review_never_exposes_an_in_flight_submission_as_a_lost_draft() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (_events, tasks) = connected(&mut app);
    let mut current = session("codex");
    current.id.address = "t1".into();
    app.reconcile(vec![current.clone()], Vec::new());
    invoke(&mut app, json!({"op":"send","text":"pending"}));
    let (task, _) = tasks.try_recv().unwrap();
    let Task::Send(ticket) = task else {
        panic!("submission missing")
    };
    app.reconcile(Vec::new(), Vec::new());
    assert!(app.data.recoverable.is_empty());
    app.finish_send(ticket, Outcome::Rejected);
    assert_eq!(app.data.recoverable, vec![key(&current)]);
}

#[test]
fn task_opt_out_never_claims_the_user_confirmed_discarding_a_draft() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (_events, tasks) = connected(&mut app);
    app.local.prefs.confirm = false;
    app.close_guard = true;
    app.data.terminal = true;
    let id = app.data.active.clone();
    invoke(&mut app, json!({"op":"close","expected":id}));
    let (Task::Close(source), request) = tasks.try_recv().unwrap() else {
        panic!("expected a live close check");
    };
    assert_eq!(source, id);
    let wire = serde_json::to_value(request).unwrap();
    assert_eq!(wire["Close"]["confirmed"], false);
    assert_eq!(wire["Close"]["confirm_task"], false);
}

#[test]
fn legacy_desktop_and_local_drafts_require_explicit_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (_events, tasks) = connected(&mut app);
    app.local.prefs.confirm = false;
    let id = app.data.active.clone();
    let old = invoke(&mut app, json!({"op":"close","expected":id}));
    assert_eq!(old["confirm_close"], id);
    assert_eq!(old["close_prompt"]["input"], "unknown");
    assert!(
        tasks
            .try_iter()
            .all(|(_, request)| !matches!(request, Request::Close { .. }))
    );
    app.close_guard = true;
    invoke(
        &mut app,
        json!({"op":"draft","expected":id,"text":"local only"}),
    );
    let local = invoke(&mut app, json!({"op":"close","expected":id}));
    assert_eq!(local["confirm_close"], id);
    assert_eq!(local["close_prompt"]["input"], "draft");
    assert_eq!(local["draft"], "local only");
    assert!(
        tasks
            .try_iter()
            .all(|(_, request)| !matches!(request, Request::Close { .. }))
    );
    invoke(
        &mut app,
        json!({"op":"close","expected":id,"confirmed":true}),
    );
    let (_, request) = tasks.try_recv().unwrap();
    assert!(matches!(
        request,
        Request::Close {
            confirmed: true,
            confirm_task: Some(false),
            ..
        }
    ));
}

#[test]
fn a_late_close_warning_must_not_apply_to_a_sibling() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (events, tasks) = connected(&mut app);
    app.close_guard = true;
    let source = app.data.active.clone();
    let other = app.sessions[1].id.clone();
    invoke(&mut app, json!({"op":"close","expected":source}));
    let (task, _) = tasks.try_recv().unwrap();
    invoke(&mut app, json!({"op":"select","id":other}));
    events
        .send(Reply::Data(
            task,
            Ok(Response::ConfirmClose(ClosePrompt {
                task: false,
                input: CloseInput::Draft,
            })),
        ))
        .unwrap();
    let after = invoke(&mut app, json!({"op":"poll"}));
    assert_eq!(after["confirm_close"], "");
    assert!(after["close_prompt"].is_null());
    invoke(
        &mut app,
        json!({"op":"close","confirmed":true,"expected":source}),
    );
    assert_eq!(app.data.active, other);
    assert!(
        tasks
            .try_iter()
            .all(|(_, request)| !matches!(request, Request::Close { .. }))
    );
}

#[test]
fn queued_input_and_untargeted_confirmation_cannot_bypass_close_guard() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (_events, tasks) = connected(&mut app);
    app.close_guard = true;
    app.data.terminal = true;
    let id = app.data.active.clone();
    app.attached = id.clone();
    invoke(
        &mut app,
        json!({"op":"write","expected":id,"text":"queued"}),
    );
    let closed = invoke(&mut app, json!({"op":"close","expected":id}));
    assert_eq!(closed["close_prompt"]["input"], "unknown");
    let stale = invoke(&mut app, json!({"op":"close","confirmed":true}));
    assert!(!stale["error"].as_str().unwrap().is_empty());
    assert!(
        tasks
            .try_iter()
            .all(|(_, request)| !matches!(request, Request::Close { .. }))
    );
}

#[test]
fn background_drains_sent_messages_then_schedules_one_resume() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (events, tasks) = connected(&mut app);
    let send = stage_forward(&mut app, &tasks);
    let paused = invoke(
        &mut app,
        json!({"op":"sync_foreground","active":false,"suspend":true}),
    );
    // No more work can be added; the existing submission still owns its receipt.
    assert_eq!(paused["link_wake_ms"], 0);
    assert!(matches!(
        tasks.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Disconnected)
    ));
    assert_eq!(app.local.deliveries.len(), 1);
    events.send(Reply::Data(send, Ok(Response::Ok))).unwrap();
    drop(events);
    let paused = invoke(&mut app, json!({"op":"poll"}));
    assert!(app.local.deliveries.is_empty());
    assert!(app.worker.is_none());
    assert!(app.reconnect_at.is_some());
    assert_eq!(paused["link_wake_ms"], 0);
    app.command(Command::Disconnect);
    let foreground = invoke(&mut app, json!({"op":"sync_foreground","active":true}));
    assert!(app.worker.is_none());
    assert_eq!(foreground["connection"], "offline");
    assert_eq!(foreground["link_wake_ms"], 0);
}

#[test]
fn quiet_transport_does_not_starve_an_interactive_write() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (events, tasks) = connected(&mut app);
    let id = app.data.active.clone();
    app.attached = id.clone();
    app.data.terminal = true;
    app.idle_polls = 32;
    app.next_read = Instant::now() + Duration::from_millis(930);
    let revision = app.data.revision;
    let idle = invoke(&mut app, json!({"op":"poll","if_revision":revision}));
    assert!(idle["link_wake_ms"].as_u64().unwrap() >= 750);
    let revision = app.data.revision;
    let edit = invoke(
        &mut app,
        json!({"op":"write","text":"x","expected":id,"if_revision":revision}),
    );
    assert_eq!(edit["unchanged"], true);
    assert!(edit["link_wake_ms"].as_u64().unwrap() <= 40);
    let (tag, request) = tasks.try_recv().unwrap();
    assert!(matches!(request, Request::WriteEcho { .. }));
    events
        .send(Reply::Data(
            tag,
            Ok(Response::Output {
                bytes: b"x".to_vec(),
            }),
        ))
        .unwrap();
    let echoed = invoke(&mut app, json!({"op":"poll","if_revision":revision}));
    assert!(echoed["screen"].as_str().unwrap().contains("x"));
}

#[test]
fn rotation_keeps_the_pairing_and_no_duplicate_refreshes_are_queued() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (_events, tasks) = connected(&mut app);
    app.next_list = Instant::now();
    app.next_read = Instant::now();
    invoke(&mut app, json!({"op":"sync_foreground","active":false}));
    invoke(&mut app, json!({"op":"sync_foreground","active":true}));
    assert_eq!(app.data.connection, "connected");
    assert_eq!(tasks.try_iter().count(), 1);
}

#[test]
fn offline_backoff_is_bounded_even_if_only_the_initial_welcome_succeeds() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    for attempt in 1..=9 {
        let (events, _tasks) = connected(&mut app);
        events
            .send(Reply::Open {
                computer: "local".into(),
                relay_url: String::new(),
                scope: "temporary".into(),
                monitor: Default::default(),
                secret: "temporary".to_string().into(),
            })
            .unwrap();
        events.send(Reply::Error("offline".into())).unwrap();
        let offline = invoke(&mut app, json!({"op":"poll"}));
        let delay = offline["link_wake_ms"].as_u64().unwrap();
        let expected = (1u64 << attempt.min(5)) * 1000;
        assert!(
            (expected - 100..=expected).contains(&delay),
            "unexpected delay {delay}"
        );
    }
}

#[test]
fn network_hints_never_send_commands_or_restart_a_manual_disconnect() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (_events, tasks) = connected(&mut app);
    let revision = app.data.revision;
    let hint = invoke(
        &mut app,
        json!({"op":"network_change","if_revision":revision}),
    );
    assert_eq!(hint["unchanged"], true);
    assert!(hint["link_wake_ms"].as_u64().unwrap() > 0);
    assert!(tasks.try_recv().is_err());
    app.command(Command::Disconnect);
    let offline = invoke(&mut app, json!({"op":"network_change"}));
    assert_eq!(offline["link"]["path"], "offline");
    assert_eq!(offline["relay_status"]["state"], "disabled");
    assert_eq!(offline["link_wake_ms"], 0);
    assert!(app.worker.is_none() && app.reconnect_at.is_none());
    app.reconnect_at = Some(Instant::now() + Duration::from_secs(30));
    let retry = invoke(&mut app, json!({"op":"network_change"}));
    assert!((1..=1000).contains(&retry["link_wake_ms"].as_u64().unwrap()));
    assert!(app.worker.is_none());
}

#[test]
fn background_cancels_restore_before_it_connects_without_cancelling_pairing() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Mobile::new(dir.path().into(), "Phone");
    let (_events, _tasks) = connected(&mut app);
    app.data.connection = "connecting".into();
    let paused = invoke(
        &mut app,
        json!({"op":"sync_foreground","active":false,"suspend":true}),
    );
    assert_eq!(paused["connection"], "offline");
    assert_eq!(paused["link_wake_ms"], 0);
    assert!(app.worker.is_none() && app.reconnect_at.is_some());
    app.command(Command::Disconnect);
    let (_events, _tasks) = connected(&mut app);
    app.data.connection = "pairing".into();
    let pairing = invoke(
        &mut app,
        json!({"op":"sync_foreground","active":false,"suspend":true}),
    );
    assert_eq!(pairing["connection"], "pairing");
    assert!(!app.worker.as_ref().unwrap().draining());
}
