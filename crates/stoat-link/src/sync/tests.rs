//! Deterministic transport: reads and acknowledgements cannot happen until
//! the test explicitly replies. No account, local file or real HTTPS request.
use super::*;
use crate::preferences::Binding;
use std::sync::mpsc;

const OS: &str = std::env::consts::OS;
fn defaults() -> Preferences {
    Preferences {
        version: 1,
        language: "auto".into(),
        theme: "auto".into(),
        chat_size: 16,
        terminal_size: 14,
        line_height: 1.5,
        cursor: "block".into(),
        ligatures: false,
        start_terminal: false,
        shortcuts: Default::default(),
    }
}
fn key(k: &str) -> Option<Binding> {
    Some(Binding {
        key: k.into(),
        modifiers: 1,
    })
}
fn change(p: &mut Preferences, platform: &str, id: &str, key: Option<Binding>) {
    p.shortcuts
        .entry(platform.into())
        .or_default()
        .insert(id.into(), key);
}
fn desktop() -> Device {
    Device::desktop(|sets| {
        // Also check conflicts with a default not represented by an override.
        !sets[OS]
            .iter()
            .any(|(action, b)| action != "new" && *b == key("T") && !sets[OS].contains_key("new"))
    })
}
struct Local {
    engine: Engine,
    prefs: Preferences,
    now: Instant,
    tx: Option<mpsc::Sender<Result<Reply, Error>>>,
    online: bool,
    applied: u32,
    reject: bool,
}
impl Local {
    fn new(device: Device) -> Self {
        let mut engine = Engine::new(device, None);
        engine.bind("person1");
        let mut app = Self {
            engine,
            prefs: defaults(),
            now: Instant::now(),
            tx: None,
            online: true,
            applied: 0,
            reject: false,
        };
        assert!(app.pump().is_none());
        app
    }
    fn checkpoint(&mut self) {
        self.engine.record.as_mut().unwrap().base = Some(Baseline {
            revision: 1,
            synced_at: 1,
            prefs: self.engine.device().project(&self.prefs).into_owned(),
        });
    }
    fn pump(&mut self) -> Option<Action> {
        let action = self.poll_once();
        if let Some((id, _)) = self.engine.pending_checkpoint() {
            assert!(action.is_none());
            assert!(self.engine.finish_checkpoint(id, true));
            return self.poll_once();
        }
        action
    }
    fn poll_once(&mut self) -> Option<Action> {
        let mut next = None;
        let mut updated = None;
        self.engine.advance(
            self.now,
            &self.prefs,
            self.online,
            |action| {
                let (tx, result) = mpsc::channel();
                self.tx = Some(tx);
                next = Some(action);
                Ok(Job {
                    result,
                    cancel: None,
                })
            },
            |prefs| {
                if self.reject {
                    return false;
                }
                self.applied += 1;
                updated = Some(prefs.clone());
                true
            },
        );
        if let Some(mut value) = updated {
            if value.shortcuts.is_empty() {
                value.shortcuts.clone_from(&self.prefs.shortcuts);
            }
            self.prefs = value;
        }
        next
    }
    fn request(&mut self) {
        // A real frame first reports the changed preference and then the click.
        assert!(self.pump().is_none());
        assert!(self.engine.request());
        assert!(!self.engine.request());
        assert!(matches!(self.pump(), Some(Action::Download)));
    }
    fn reply(&mut self, data: Result<Reply, Error>) -> Option<Action> {
        self.tx.take().unwrap().send(data).unwrap();
        self.pump()
    }
    fn get(&mut self, revision: u64, p: Preferences) -> Option<Action> {
        self.reply(Ok(Reply {
            preferences: Some(p),
            revision,
        }))
    }
    fn ack(&mut self, n: u64) {
        assert!(
            self.reply(Ok(Reply {
                preferences: None,
                revision: n
            }))
            .is_none()
        );
    }
    fn confirm(&mut self) {
        let id = self.engine.review().unwrap().id;
        assert!(self.engine.confirm(id));
        assert!(matches!(self.pump(), Some(Action::Download)));
    }
    fn status(&self) -> Status {
        self.engine.status()
    }
}

#[test]
fn first_sync_and_creation_require_explicit_consent() {
    let mut app = Local::new(Device::mobile());
    assert!(!app.engine.view().automatic);
    app.request();
    assert!(app.reply(Err(Error::Missing)).is_none());
    let review = app.engine.review().unwrap();
    assert_eq!(review.reason, Reason::FirstUpload);
    assert_eq!(review.changes.len(), 8);
    assert!(review.changes.iter().all(|v| v.cloud == Value::Missing));
    app.confirm();
    let Some(Action::Create(data)) = app.reply(Err(Error::Missing)) else {
        panic!()
    };
    assert_eq!(data, app.prefs);
    assert_eq!(app.engine.view().revision, None);
    app.ack(1);
    assert_eq!(app.engine.view().revision, Some(1));
    assert!(app.engine.view().synced_at.is_some_and(|t| t > 0));
    app.request();
    assert!(app.get(1, app.prefs.clone()).is_none());
    assert_eq!(app.applied, 0);
    assert_eq!(app.status(), Status::Synced);
    assert_eq!(app.engine.next_wake(), None);
}

#[test]
fn first_download_waits_and_rechecks_even_when_no_put_is_needed() {
    let mut app = Local::new(Device::mobile());
    let mut cloud = defaults();
    cloud.chat_size = 22;
    app.request();
    assert!(app.get(2, cloud.clone()).is_none());
    let review = app.engine.review().unwrap();
    assert_eq!(review.reason, Reason::FirstSync);
    assert_eq!(review.changes.len(), 1);
    let id = review.id;
    assert!(!app.engine.confirm(id));
    assert!(app.engine.choose(id, None, Side::Cloud));
    app.confirm();
    cloud.chat_size = 20;
    assert!(app.get(3, cloud.clone()).is_none());
    assert_eq!(app.applied, 0);
    assert_eq!(app.engine.review().unwrap().reason, Reason::Changed);
    assert!(!app.engine.choose(id, None, Side::Local));
    let id = app.engine.review().unwrap().id;
    assert!(app.engine.choose(id, None, Side::Cloud));
    app.confirm();
    assert!(app.get(3, cloud.clone()).is_none());
    assert_eq!(app.prefs, cloud);
    assert_eq!(app.engine.view().revision, Some(3));
}

#[test]
fn independent_fields_merge_and_concurrent_edits_require_a_choice() {
    let mut app = Local::new(Device::mobile());
    app.checkpoint();
    let mut cloud = defaults();
    cloud.theme = "light".into();
    cloud.language = "en".into();
    app.prefs.theme = "dark".into();
    app.prefs.chat_size = 18;
    app.request();
    assert!(app.get(2, cloud.clone()).is_none());
    let r = app.engine.review().unwrap();
    assert_eq!(r.reason, Reason::Conflict);
    let id = r.id;
    assert_eq!(r.changes.iter().filter(|c| c.conflict).count(), 1);
    let theme = r.changes.iter().find(|c| c.conflict).unwrap();
    assert_eq!(theme.field, "theme");
    assert_eq!(theme.local, Value::Text("dark".into()));
    assert_eq!(theme.cloud, Value::Text("light".into()));
    assert!(!app.engine.confirm(id));
    assert!(app.engine.choose(id, Some("theme"), Side::Local));
    app.confirm();
    let Some(Action::Upload(payload, 2)) = app.get(2, cloud) else {
        panic!()
    };
    assert_eq!(payload.theme, "dark");
    assert_eq!(payload.chat_size, 18);
    assert_eq!(payload.language, "en");
    assert_eq!(app.applied, 0);
    assert_eq!(app.engine.view().revision, Some(1));
    app.ack(3);
    assert_eq!(app.applied, 1);
    assert_eq!(app.prefs, payload);
    assert!(!app.engine.view().pending_local);
}

#[test]
fn mobile_and_opt_out_never_publish_or_apply_shortcuts() {
    let mut cloud = defaults();
    change(&mut cloud, OS, "new", key("K"));
    change(
        &mut cloud,
        if OS == "linux" { "windows" } else { "linux" },
        "search",
        None,
    );
    for device in [Device::mobile(), desktop()] {
        let mut app = Local::new(device);
        app.engine.set_shortcuts(false);
        change(&mut app.prefs, OS, "new", key("J"));
        let local_keys = app.prefs.shortcuts.clone();
        app.checkpoint();
        app.prefs.chat_size = 22;
        cloud.theme = "dark".into();
        app.request();
        let Some(Action::Upload(payload, 3)) = app.get(3, cloud.clone()) else {
            panic!()
        };
        assert_eq!(payload.shortcuts, cloud.shortcuts);
        assert_eq!(payload.chat_size, 22);
        app.ack(4);
        assert_eq!(app.prefs.theme, "dark");
        assert_eq!(app.prefs.shortcuts, local_keys);
        assert!(app.engine.baseline().unwrap().prefs.shortcuts.is_empty());
        assert!(!app.engine.view().shortcuts);
        if app.engine.set_shortcuts(true) {
            app.request();
            assert!(app.get(4, payload).is_none());
            assert_eq!(app.engine.review().unwrap().reason, Reason::FirstSync);
        }
    }
}

#[test]
fn shortcut_reset_unbind_and_per_action_change_are_distinct() {
    let mut app = Local::new(desktop());
    change(&mut app.prefs, OS, "new", key("K"));
    let mut cloud = app.prefs.clone();
    app.checkpoint();
    app.prefs.shortcuts.get_mut(OS).unwrap().remove("new");
    change(&mut app.prefs, OS, "zoom", key("R"));
    change(&mut cloud, OS, "new", None);
    change(&mut cloud, OS, "close", key("P"));
    app.request();
    app.get(2, cloud.clone());
    let review = app.engine.review().unwrap();
    let conflict = review.changes.iter().find(|c| c.conflict).unwrap();
    assert_eq!(conflict.field, "shortcut.new");
    assert_eq!(conflict.local, Value::Default);
    assert_eq!(conflict.cloud, Value::Unbound);
    app.engine
        .choose(review.id, Some("shortcut.new"), Side::Cloud);
    app.confirm();
    let Some(Action::Upload(p, 2)) = app.get(2, cloud) else {
        panic!()
    };
    assert_eq!(p.shortcuts[OS]["new"], None);
    assert_eq!(p.shortcuts[OS]["zoom"], key("R"));
    assert_eq!(p.shortcuts[OS]["close"], key("P"));
}

#[test]
fn collisions_can_be_skipped_without_losing_other_fields() {
    let mut app = Local::new(desktop());
    app.checkpoint();
    change(&mut app.prefs, OS, "new", key("K"));
    let mut cloud = defaults();
    change(&mut cloud, OS, "close", key("K"));
    cloud.language = "en".into();
    app.request();
    app.get(2, cloud.clone());
    let r = app.engine.review().unwrap();
    assert!(r.shortcuts_conflict);
    let id = r.id;
    assert!(!app.engine.confirm(id));
    assert!(app.engine.set_shortcuts(false));
    assert!(matches!(app.pump(), Some(Action::Download)));
    app.get(2, cloud.clone());
    let r = app.engine.review().unwrap();
    assert_eq!(r.changes.len(), 1);
    assert_eq!(r.changes[0].field, "language");
    assert!(r.ready());
    app.confirm();
    assert!(app.get(2, cloud).is_none());
    assert_eq!(app.prefs.language, "en");
    assert_eq!(app.prefs.shortcuts[OS]["new"], key("K"));
}

#[test]
fn import_checks_effective_defaults_and_respects_absent_os() {
    let mut local = defaults();
    change(&mut local, OS, "zoom", key("A"));
    let mut file = defaults();
    file.theme = "dark".into();
    let initial = desktop().import(&local, &file, true).unwrap();
    assert!(initial.candidate().unwrap().shortcuts.is_empty());
    assert_eq!(initial.changes.len(), 1);
    change(&mut file, OS, "zoom", key("T"));
    assert!(
        desktop()
            .import(&local, &file, true)
            .unwrap()
            .candidate()
            .is_none()
    );
    let skip = desktop().import(&local, &file, false).unwrap();
    assert_eq!(skip.candidate().unwrap().theme, "dark");
    assert!(skip.candidate().unwrap().shortcuts.is_empty());
}

#[test]
fn recheck_on_412_never_replays_a_write() {
    let mut app = Local::new(Device::mobile());
    app.checkpoint();
    app.prefs.terminal_size = 19;
    app.request();
    assert!(matches!(app.get(1, defaults()), Some(Action::Upload(_, 1))));
    assert!(app.reply(Err(Error::Conflict)).is_none());
    assert!(matches!(app.pump(), Some(Action::Download)));
    let mut cloud = defaults();
    cloud.language = "en".into();
    assert!(app.get(2, cloud).is_none());
    assert_eq!(app.engine.review().unwrap().reason, Reason::Changed);
    assert_eq!(app.engine.view().revision, Some(1));
    assert_eq!(app.applied, 0);
}

#[test]
fn edit_while_sending_and_cancelled_or_replaced_session_discard_late_results() {
    let mut app = Local::new(Device::mobile());
    app.checkpoint();
    app.prefs.terminal_size = 20;
    app.request();
    let mut cloud = defaults();
    cloud.chat_size = 23;
    let Some(Action::Upload(sent, 3)) = app.get(3, cloud) else {
        panic!()
    };
    app.prefs.terminal_size = 13;
    app.pump();
    app.ack(4);
    assert_eq!(app.engine.view().revision, Some(1));
    assert_eq!(app.prefs.chat_size, 16);
    app.now += DEBOUNCE;
    assert!(matches!(app.pump(), Some(Action::Download)));
    assert!(app.get(4, sent).is_none());
    assert_eq!(app.engine.review().unwrap().reason, Reason::Changed);
    app.engine.cancel();
    app.request();
    app.engine.bind("person2");
    assert!(
        app.tx
            .take()
            .unwrap()
            .send(Ok(Reply {
                revision: 55,
                preferences: Some(defaults())
            }))
            .is_err()
    );
    assert!(app.engine.view().revision.is_none());
    assert!(!app.engine.view().automatic);
    app.request();
    app.engine.clear();
    assert!(
        app.tx
            .take()
            .unwrap()
            .send(Ok(Reply {
                revision: 55,
                preferences: Some(defaults())
            }))
            .is_err()
    );
    assert!(app.engine.record().is_none());
}

#[test]
fn failed_local_application_cannot_advance_baseline() {
    let mut app = Local::new(Device::mobile());
    app.checkpoint();
    let mut cloud = defaults();
    cloud.language = "zh".into();
    app.reject = true;
    app.request();
    assert!(app.get(2, cloud).is_none());
    assert_eq!(app.status(), Status::ApplyFailed);
    assert_eq!(app.engine.view().revision, Some(1));
    assert_eq!(app.engine.view().synced_at, Some(1));
}

#[test]
fn auto_is_event_driven_debounced_and_bounded() {
    let mut app = Local::new(Device::mobile());
    app.checkpoint();
    app.now += Duration::from_secs(500);
    assert!(app.pump().is_none());
    app.online = false;
    app.engine.set_automatic(true);
    assert!(app.pump().is_none());
    assert!(app.engine.next_wake().is_none());
    app.online = true;
    assert!(matches!(app.pump(), Some(Action::Download)));
    app.get(1, defaults());
    app.now += Duration::from_secs(3600);
    assert!(app.pump().is_none());
    for size in 15..=22 {
        app.prefs.chat_size = size;
        app.now += Duration::from_secs(1);
        assert!(app.pump().is_none());
    }
    app.now += DEBOUNCE;
    assert!(matches!(app.pump(), Some(Action::Download)));
    for step in RETRY_SECONDS {
        app.reply(Err(Error::Offline));
        assert_eq!(app.status(), Status::Offline);
        app.now += Duration::from_secs(step - 1);
        assert!(app.pump().is_none());
        app.now += Duration::from_secs(1);
        assert!(matches!(app.pump(), Some(Action::Download)));
    }
    app.reply(Err(Error::Offline));
    assert!(app.engine.next_wake().is_none());
    app.request();
    app.reply(Err(Error::Limited));
    assert!(app.engine.next_wake().is_none());
    app.online = false;
    app.pump();
    app.online = true;
    assert!(matches!(app.pump(), Some(Action::Download)));
    let mut other = defaults();
    other.chat_size = 23;
    app.get(2, other);
    assert_eq!(app.status(), Status::Review);
    app.now += Duration::from_secs(7200);
    assert!(app.pump().is_none());
    assert!(app.engine.next_wake().is_none());
}

#[test]
fn history_restore_compares_current_head_and_keeps_foreign_shortcuts() {
    let mut app = Local::new(Device::mobile());
    let mut head = defaults();
    change(&mut head, "linux", "search", key("I"));
    let mut snapshot = defaults();
    snapshot.theme = "dark".into();
    change(&mut snapshot, "linux", "search", None);
    app.checkpoint();
    assert!(app.engine.queue_restore(snapshot.clone(), 1, 4));
    assert!(matches!(app.pump(), Some(Action::Download)));
    app.get(4, head.clone());
    assert_eq!(app.engine.review().unwrap().reason, Reason::Restore);
    app.confirm();
    let Some(Action::Restore {
        preferences: restored,
        source: 1,
        head: 4,
    }) = app.get(4, head.clone())
    else {
        panic!()
    };
    assert_eq!(restored.shortcuts, head.shortcuts);
    assert_eq!(restored.theme, "dark");
    app.ack(5);
    assert_eq!(app.prefs.theme, "dark");
    assert!(app.engine.queue_restore(snapshot, 1, 5));
    app.pump();
    app.get(6, head);
    assert_eq!(app.status(), Status::Outdated);
}

#[test]
fn serialized_baseline_is_local_and_scoped() {
    let mut app = Local::new(Device::mobile());
    app.checkpoint();
    app.engine.set_automatic(true);
    let bytes = serde_json::to_vec(app.engine.record().unwrap()).unwrap();
    let data: Record = serde_json::from_slice(&bytes).unwrap();
    let mut engine = Engine::new(Device::mobile(), Some(data.clone()));
    engine.bind("person1");
    assert_eq!(engine.view().revision, Some(1));
    assert!(engine.view().automatic);
    assert!(
        !serde_json::to_string(&engine.view())
            .unwrap()
            .contains("person1")
    );
    engine.bind("person2");
    assert_eq!(engine.view().revision, None);
    assert!(!engine.view().automatic);
    let mut engine = Engine::new(desktop(), Some(data));
    engine.bind("person1");
    assert!(engine.view().revision.is_none());
    assert!(!engine.view().automatic);
}

#[test]
fn backgrounded_reads_and_deferred_confirmations_cannot_apply_stale_data() {
    let mut app = Local::new(Device::mobile());
    app.checkpoint();
    app.request();
    app.online = false;
    app.pump();
    assert_eq!(app.engine.next_wake(), None);
    let mut from_old = defaults();
    from_old.theme = "light".into();
    assert!(
        app.tx
            .take()
            .unwrap()
            .send(Ok(Reply {
                revision: 2,
                preferences: Some(from_old)
            }))
            .is_err()
    );
    app.online = true;
    assert!(matches!(app.pump(), Some(Action::Download)));
    let mut new = defaults();
    new.theme = "dark".into();
    assert!(app.get(3, new).is_none());
    assert_eq!(app.prefs.theme, "dark");
    assert_eq!(app.applied, 1);
}

#[test]
fn restoring_history_without_this_platform_cannot_overwrite_its_shortcuts() {
    let mut app = Local::new(desktop());
    change(&mut app.prefs, OS, "close", key("A"));
    let mut cloud = defaults();
    change(&mut cloud, OS, "close", key("B"));
    cloud.language = "zh".into();
    assert!(app.engine.queue_restore(defaults(), 2, 4));
    app.pump();
    app.get(4, cloud.clone());
    let review = app.engine.review().unwrap();
    assert!(review.changes.is_empty());
    assert_eq!(review.cloud_changes.len(), 1);
    assert_eq!(review.cloud_changes[0].field, "language");
    app.confirm();
    let Some(Action::Restore {
        preferences: payload,
        source: 2,
        head: 4,
    }) = app.get(4, cloud.clone())
    else {
        panic!()
    };
    assert_eq!(payload.shortcuts, cloud.shortcuts);
    app.ack(5);
    assert_eq!(app.prefs.shortcuts[OS]["close"], key("A"));
    assert!(app.engine.view().pending_local);
}

#[test]
fn an_ambiguous_write_is_checked_again_not_replayed() {
    let mut app = Local::new(Device::mobile());
    app.checkpoint();
    app.engine.set_automatic(true);
    app.pump();
    app.get(1, defaults());
    app.prefs.chat_size = 19;
    app.pump();
    app.now += DEBOUNCE;
    app.pump();
    assert!(matches!(app.get(1, defaults()), Some(Action::Upload(_, 1))));
    app.reply(Err(Error::Offline));
    app.now += Duration::from_secs(RETRY_SECONDS[0]);
    assert!(matches!(app.pump(), Some(Action::Download)));
    assert!(app.get(1, defaults()).is_none());
    assert_eq!(app.engine.review().unwrap().reason, Reason::Changed);
    assert_eq!(app.engine.view().revision, Some(1));
}

#[test]
fn skip_colliding_keys_during_history_restore_keeps_the_selected_version() {
    let mut app = Local::new(desktop());
    app.checkpoint();
    let mut history = defaults();
    change(&mut history, OS, "close", key("T"));
    history.terminal_size = 17;
    let mut head = defaults();
    change(&mut head, OS, "new", key("A"));
    assert!(app.engine.queue_restore(history, 2, 4));
    app.pump();
    app.get(4, head.clone());
    assert!(app.engine.review().unwrap().shortcuts_conflict);
    assert!(app.engine.set_shortcuts(false));
    app.pump();
    app.get(4, head.clone());
    let review = app.engine.review().unwrap();
    assert!(review.ready());
    assert_eq!(review.history_revision, Some(2));
    assert_eq!(review.changes.len(), 1);
    app.confirm();
    let Some(Action::Restore {
        preferences: payload,
        source: 2,
        head: 4,
    }) = app.get(4, head.clone())
    else {
        panic!()
    };
    assert_eq!(payload.terminal_size, 17);
    assert_eq!(payload.shortcuts, head.shortcuts);
}

#[test]
fn restoring_when_cloud_is_already_equal_still_checks_archive() {
    let mut app = Local::new(Device::mobile());
    let snapshot = defaults();
    app.prefs.theme = "dark".into();
    assert!(app.engine.queue_restore(snapshot.clone(), 3, 4));
    app.pump();
    app.get(4, snapshot.clone());
    app.confirm();
    let action = app.get(4, snapshot);
    assert!(
        matches!(
            action,
            Some(Action::Restore {
                source: 3,
                head: 4,
                ..
            })
        ),
        "the archive may have expired while the user was choosing"
    );
    assert_eq!(app.applied, 0);
    app.reply(Err(Error::Missing));
    assert_eq!(app.status(), Status::Outdated);
    assert_eq!(app.applied, 0);
    assert_eq!(app.prefs.theme, "dark");
}

#[test]
fn stale_restore_never_becomes_a_regular_upload() {
    let mut app = Local::new(Device::mobile());
    app.checkpoint();
    let mut snapshot = defaults();
    snapshot.language = "zh".into();
    assert!(app.engine.queue_restore(snapshot, 2, 4));
    app.pump();
    app.get(4, defaults());
    app.confirm();
    app.get(4, defaults());
    app.reply(Err(Error::Conflict));
    assert_eq!(app.status(), Status::Outdated);
    assert!(app.engine.next_wake().is_none());
    assert_eq!(app.prefs.language, "auto");
    assert_eq!(app.engine.view().revision, Some(1));
}

#[test]
fn restore_without_keys_preserves_an_equal_live_platform_baseline() {
    let mut app = Local::new(desktop());
    change(&mut app.prefs, OS, "close", key("A"));
    app.checkpoint();
    let mut head = app.prefs.clone();
    let other = if OS == "linux" { "windows" } else { "linux" };
    change(&mut head, other, "new", key("P"));
    let mut history = defaults();
    history.theme = "dark".into();
    assert!(app.engine.queue_restore(history, 2, 4));
    app.pump();
    app.get(4, head.clone());
    app.confirm();
    let Some(Action::Restore { preferences, .. }) = app.get(4, head.clone()) else {
        panic!("missing restore");
    };
    assert_eq!(preferences.shortcuts, head.shortcuts);
    app.ack(5);
    assert_eq!(app.status(), Status::Synced);
    assert!(!app.engine.view().pending_local);
    assert_eq!(
        app.engine.baseline().unwrap().prefs.shortcuts,
        app.prefs.shortcuts
    );
    assert_eq!(app.prefs.theme, "dark");

    // The next edit must compare against the preserved, agreed key group.
    change(&mut app.prefs, OS, "close", key("B"));
    app.request();
    let Some(Action::Upload(next, 5)) = app.get(5, preferences) else {
        panic!("the agreed shortcuts lost their baseline");
    };
    assert_eq!(next.shortcuts[OS]["close"], key("B"));
    assert_eq!(next.shortcuts[other]["new"], key("P"));
}

#[test]
fn restart_during_upload_must_not_overwrite_the_last_edit() {
    let mut app = Local::new(Device::mobile());
    app.checkpoint();
    assert!(app.engine.set_automatic(true));
    assert!(matches!(app.pump(), Some(Action::Download)));
    app.get(1, defaults());
    app.prefs.theme = "dark".into();
    app.pump();
    app.now += DEBOUNCE;
    assert!(matches!(app.pump(), Some(Action::Download)));
    let Some(Action::Upload(sent, 1)) = app.get(1, defaults()) else {
        panic!("missing upload");
    };
    assert_eq!(sent.theme, "dark");
    // The server accepted the write, but we exited before seeing its reply.
    app.prefs.theme = "auto".into();
    app.pump();
    let bytes = serde_json::to_vec(&(app.engine.record(), &app.prefs)).unwrap();
    let (record, prefs) = serde_json::from_slice(&bytes).unwrap();
    app.engine = Engine::new(Device::mobile(), record);
    app.prefs = prefs;
    app.engine.bind("person1");
    assert!(matches!(app.pump(), Some(Action::Download)));
    assert!(app.get(2, sent).is_none());
    assert_eq!(app.prefs.theme, "auto");
    assert_eq!(app.applied, 0);
    assert_eq!(app.engine.review().unwrap().reason, Reason::Changed);
}

fn before_write(app: &mut Local, result: Result<Reply, Error>, expected: u64) -> u64 {
    app.tx.take().unwrap().send(result).unwrap();
    assert!(app.poll_once().is_none());
    assert!(app.poll_once().is_none());
    assert_eq!(app.engine.next_wake(), None);
    let (id, record) = app.engine.pending_checkpoint().unwrap();
    let bytes = serde_json::to_vec(record).unwrap();
    assert_eq!(
        serde_json::from_slice::<Record>(&bytes)
            .unwrap()
            .pending_revision,
        Some(expected)
    );
    assert!(app.tx.is_none());
    id
}

#[test]
fn create_requires_a_new_successful_storage_receipt_even_without_a_baseline() {
    let mut app = Local::new(Device::mobile());
    app.request();
    app.reply(Err(Error::Missing));
    app.confirm();
    let id = before_write(&mut app, Err(Error::Missing), 1);
    assert!(app.engine.finish_checkpoint(id, false));
    assert_eq!(app.status(), Status::ApplyFailed);
    assert!(!app.engine.finish_checkpoint(id, true));
    assert!(app.pump().is_none());
    assert!(app.engine.baseline().is_none());

    app.request();
    app.reply(Err(Error::Missing));
    app.confirm();
    let retry = before_write(&mut app, Err(Error::Missing), 1);
    assert!(!app.engine.finish_checkpoint(id, true));
    assert!(app.poll_once().is_none());
    assert!(app.engine.finish_checkpoint(retry, true));
    assert!(!app.engine.finish_checkpoint(retry, true));
    assert_eq!(app.engine.next_wake(), Some(Duration::ZERO));
    assert!(matches!(app.poll_once(), Some(Action::Create(_))));
    assert!(app.engine.pending_revision().is_some());
    app.ack(1);
    assert_eq!(app.engine.pending_revision(), None);
    let bytes = serde_json::to_string(app.engine.record().unwrap()).unwrap();
    // A settled record still has the original schema.
    assert!(!bytes.contains("pending_revision"));
    let clean: Record = serde_json::from_str(&bytes).unwrap();
    assert_eq!(clean.base.unwrap().revision, 1);
}

#[test]
fn restore_checkpoint_never_releases_a_superseded_write() {
    for event in ["edit", "suspend", "switch", "logout", "cancel"] {
        let mut app = Local::new(Device::mobile());
        app.checkpoint();
        let mut archive = defaults();
        archive.language = "en".into();
        assert!(app.engine.queue_restore(archive, 1, 2));
        app.pump();
        app.get(2, defaults());
        app.confirm();
        let id = before_write(
            &mut app,
            Ok(Reply {
                revision: 2,
                preferences: Some(defaults()),
            }),
            3,
        );
        match event {
            "edit" => {
                app.prefs.language = "zh".into();
            }
            "suspend" => {
                app.online = false;
            }
            "switch" => {
                app.engine.bind("person2");
            }
            "logout" => app.engine.clear(),
            "cancel" => app.engine.cancel(),
            _ => unreachable!(),
        }
        if event == "edit" || event == "suspend" {
            // The receipt raced a local edit or a foreground transition.
            assert!(app.engine.finish_checkpoint(id, true));
        }
        assert!(app.poll_once().is_none());
        assert!(!app.engine.finish_checkpoint(id, true));
        assert!(app.engine.pending_checkpoint().is_none());
        assert_eq!(app.applied, 0);
        if event == "switch" || event == "logout" {
            assert!(app.engine.pending_revision().is_none());
        }
    }
}

#[test]
fn a_get_before_a_late_put_cannot_drop_the_restart_guard() {
    let mut app = Local::new(Device::mobile());
    app.checkpoint();
    app.prefs.chat_size = 21;
    app.request();
    let id = before_write(
        &mut app,
        Ok(Reply {
            revision: 1,
            preferences: Some(defaults()),
        }),
        2,
    );
    let saved = serde_json::to_vec(app.engine.pending_checkpoint().unwrap().1).unwrap();
    assert!(app.engine.finish_checkpoint(id, true));
    let Some(Action::Upload(sent, 1)) = app.poll_once() else {
        panic!("missing upload")
    };
    app.prefs = defaults();
    app.engine = Engine::new(Device::mobile(), serde_json::from_slice(&saved).unwrap());
    app.engine.bind("person1");
    app.request();
    // This GET saw the old head while the upload was still in flight.
    assert!(app.get(1, defaults()).is_none());
    assert_eq!(app.engine.pending_revision(), Some(2));
    app.request();
    assert!(app.get(2, sent.clone()).is_none());
    assert_eq!(app.engine.review().unwrap().reason, Reason::Changed);
    assert_eq!(app.applied, 0);
    app.confirm();
    assert!(app.get(2, sent.clone()).is_none());
    assert_eq!(app.engine.pending_revision(), None);
    assert_eq!(app.prefs, sent);
}
