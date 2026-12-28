use super::*;
#[test]
fn local_and_synced_preferences_never_replace_hosts_or_safety_controls() {
    let mut s = Settings::default();
    s.hosts[0].address = "local-only.example".into();
    let mut p = s.portable();
    assert!(!p.json().contains("local-only"));
    p.language = "zh".into();
    p.chat_size = 20;
    assert!(s.accept(&p));
    assert_eq!(s.portable(), p);
    assert_eq!(s.hosts[0].address, "local-only.example");
    assert!(s.confirm);
}

#[test]
fn shortcuts_are_scoped_and_conflicts_are_atomic() {
    use stoat_link::preferences::Binding;
    let mut s = Settings::default();
    let mut sets = s.shortcut_set();
    let platform = std::env::consts::OS;
    let other = if platform == "macos" {
        "windows"
    } else {
        "macos"
    };
    let chord = Some(Binding {
        key: "F8".into(),
        modifiers: 0,
    });
    sets.insert(other.into(), [("close".into(), chord.clone())].into());
    s.import_shortcuts(&sets).unwrap();
    assert!(s.bindings.is_empty());
    sets.get_mut(platform)
        .unwrap()
        .insert("new".into(), chord.clone());
    s.import_shortcuts(&sets).unwrap();
    let original = s.bindings.clone();
    sets.get_mut(platform)
        .unwrap()
        .insert("close".into(), chord);
    assert!(s.import_shortcuts(&sets).is_err());
    assert_eq!(s.bindings, original);
}

use egui::{CentralPanel, Event, FullOutput, Pos2, RawInput};
use stoat_link::sync::{Change, Reason, Review, Value};

pub(super) fn frame(
    ctx: &Context,
    width: f32,
    click: Option<Pos2>,
    mut panel: impl FnMut(&mut Ui),
) -> FullOutput {
    let events = click
        .map(|pos| {
            let button = |pressed| Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            vec![Event::PointerMoved(pos), button(true), button(false)]
        })
        .unwrap_or_default();
    let input = RawInput {
        events,
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 1600.))),
        ..Default::default()
    };
    let out = ctx.run(input, |ctx| {
        CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                panel(ui);
                assert!(ui.min_rect().width() <= width);
            });
    });
    assert!(!out.shapes.is_empty());
    assert!(out.platform_output.commands.is_empty());
    out
}

pub(super) fn at(out: &FullOutput, label: &str) -> Pos2 {
    out.shapes
        .iter()
        .find_map(|s| {
            if let egui::Shape::Text(t) = &s.shape
                && t.galley.text() == label
            {
                return Some(t.pos + t.galley.size() * 0.5);
            }
            None
        })
        .unwrap_or_else(|| panic!("missing label {label}"))
}

pub(super) fn local() -> Settings {
    Settings {
        language: Language::English,
        ..Settings::default()
    }
}

fn diff() -> Review {
    Review {
        id: 10,
        reason: Reason::Conflict,
        revision: 8,
        history_revision: None,
        changes: vec![
            Change {
                field: "theme".into(),
                local: Value::Text("dark".into()),
                cloud: Value::Text("light".into()),
                conflict: true,
                choice: None,
            },
            Change {
                field: "terminal_size".into(),
                local: Value::Size(20),
                cloud: Value::Size(13),
                conflict: false,
                choice: Some(Side::Cloud),
            },
        ],
        cloud_changes: vec![],
        shortcuts_conflict: false,
    }
}

fn cloud<'a>(review: Option<&'a Review>) -> View<'a> {
    View {
        status: if review.is_none() {
            Status::Synced
        } else {
            Status::Review
        },
        revision: Some(8),
        synced_at: Some(1_800_000_000),
        automatic: false,
        shortcuts: true,
        pending_local: false,
        review,
        can_confirm: review.is_some_and(Review::ready),
        history: None,
    }
}

#[test]
fn cloud_controls_and_conflicts_act_on_the_rendered_review() {
    let s = local();
    let ctx = Context::default();
    let mut conflict = diff();
    let render = |review: Option<&Review>, label: &str| {
        let mut action = None;
        let mut draw = |ui: &mut Ui| {
            group(ui, "Cloud sync", |ui| {
                action = cloud_panel(ui, &s, &cloud(review), &mut history::Panel::default());
            });
        };
        let out = frame(&ctx, 478., None, &mut draw);
        frame(&ctx, 478., Some(at(&out, label)), draw);
        action
    };
    assert!(matches!(render(None, "Sync now"), Some(Action::Sync)));
    assert!(matches!(
        render(None, "Automatic sync"),
        Some(Action::Automatic(true))
    ));
    assert!(matches!(
        render(None, "Sync keyboard shortcuts"),
        Some(Action::Shortcuts(false))
    ));
    assert!(matches!(
        render(None, "View history"),
        Some(Action::History(HistoryAction::List))
    ));
    assert!(render(Some(&conflict), "Confirm sync").is_none());
    assert!(
        matches!(render(Some(&conflict),"Light"),Some(Action::Choose(10,Some(field),Side::Cloud)) if field=="theme")
    );
    assert!(matches!(
        render(Some(&conflict), "All local"),
        Some(Action::Choose(10, None, Side::Local))
    ));
    conflict.changes[0].choice = Some(Side::Local);
    assert!(matches!(
        render(Some(&conflict), "Confirm sync"),
        Some(Action::Confirm(10))
    ));
    conflict.shortcuts_conflict = true;
    assert!(render(Some(&conflict), "Confirm sync").is_none());
}

#[test]
fn history_requires_distinct_confirmation_and_current_catalog() {
    use stoat_link::cloud::history::Version;
    let ctx = Context::default();
    let mut history = history::Panel::default();
    let versions = [Version {
        revision: 7,
        archived_at: 1_800_000_000,
        expires_at: 1_802_592_000,
    }];
    let mut render = |id, enabled, label: &str| {
        let mut view = cloud(None);
        view.history = Some(HistoryView::Ready {
            id,
            enabled,
            current_revision: 8,
            versions: if enabled { &versions } else { &[] },
        });
        let mut action = None;
        let mut draw = |ui: &mut Ui| {
            group(ui, "Cloud", |ui| {
                action = cloud_panel(ui, &local(), &view, &mut history);
            })
        };
        let out = frame(&ctx, 460., None, &mut draw);
        frame(&ctx, 460., Some(at(&out, label)), draw);
        action
    };
    assert!(matches!(
        render(1, false, "Enable history"),
        Some(Action::History(HistoryAction::Enable { id: 1 }))
    ));
    assert!(matches!(
        render(2, true, "Preview"),
        Some(Action::History(HistoryAction::Preview {
            id: 2,
            revision: 7
        }))
    ));
    assert!(render(2, true, "Disable history").is_none());
    assert!(render(2, true, "Cancel").is_none());
    assert!(render(2, true, "Disable history").is_none());
    assert!(render(3, true, "Disable history").is_none());
    assert!(matches!(
        render(3, true, "Disable and erase history"),
        Some(Action::History(HistoryAction::ConfirmDisableAndErase {
            id: 3
        }))
    ));
}

#[test]
fn checkpoints_are_private_and_lost_auth_does_not_erase_the_workspace() {
    let mut settings = local();
    let record: Record = serde_json::from_value(serde_json::json!({
        "owner":"fixture-user","platform":std::env::consts::OS,
        "automatic":true,"shortcuts":false,"base":null
    }))
    .unwrap();
    settings.sync_record = Some(record.clone());
    let saved = serde_json::to_vec(&settings).unwrap();
    let mut restored: Settings = serde_json::from_slice(&saved).unwrap();
    assert_eq!(restored.sync_record, Some(record));
    let export = restored.portable().json();
    assert!(!export.contains("fixture-user"));
    assert!(!export.contains("automatic"));
    let mut panel = SyncUi::default();
    panel.session.state = State::Locked;
    panel.checkpoint(&mut restored);
    assert!(restored.sync_record.is_some());
    panel.session.state = State::Guest;
    panel.checkpoint(&mut restored);
    assert!(restored.sync_record.is_none());
    let legacy: Settings =
        serde_json::from_str(r#"{"chat_size":19,"sync_record":{"unknown":"future"}}"#).unwrap();
    assert_eq!(legacy.chat_size, 19.);
    assert!(legacy.sync_record.is_none());
}
