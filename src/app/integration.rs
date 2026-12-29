//! Exercise the controller and real Herdr through headless egui frames. Run
//! only in a disposable session, never with a normal workspace or live project.
use super::*;

fn render(app: &mut App, ctx: &Context) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1440., 900.),
        )),
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| app.frame(ctx));
}

fn key(app: &mut App, ctx: &Context, key: egui::Key, modifiers: egui::Modifiers) {
    for pressed in [true, false] {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1440., 900.),
            )),
            modifiers,
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| app.frame(ctx));
    }
}

fn until(app: &mut App, ctx: &Context, predicate: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        render(app, ctx);
        if predicate(app) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timeout: {:?}, {:?}",
            app.notification,
            app.offline
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
#[ignore = "requires Herdr Core and a dedicated empty sqa- session"]
fn desktop_lifecycle() {
    let session = std::env::var("STOAT_HERDR_SESSION").unwrap();
    assert!(session.starts_with("sqa-"));
    for key in ["XDG_CONFIG_HOME", "XDG_STATE_HOME", "STOAT_DATA_DIR"] {
        assert!(std::env::var(key).unwrap().contains(&session));
    }
    let core = stoat_herdr::Client::connect().unwrap();
    assert!(core.list().unwrap().terminals.is_empty());
    let ctx = Context::default();
    let mut app = App::from_context(&ctx).unwrap();
    until(&mut app, &ctx, |a| {
        a.online(0) && a.available.contains_key(&0)
    });
    app.open(0, "/tmp".into(), Kind::Terminal);
    until(&mut app, &ctx, |a| a.attached.len() == 1);
    let original = app.state.active.unwrap();
    let address = app.state.panes[&original].address.clone();
    app.write(original, b"printf 'stoat-%d\\n' 851\r".to_vec());
    until(&mut app, &ctx, |_| {
        core.read(&address, 0).unwrap().contains("stoat-851")
    });
    use egui::{Key, Modifiers};
    let cmd = Modifiers {
        command: true,
        mac_cmd: cfg!(target_os = "macos"),
        ctrl: !cfg!(target_os = "macos"),
        ..Default::default()
    };
    let forward = Modifiers::CTRL | Modifiers::SHIFT;
    key(&mut app, &ctx, Key::Space, forward);
    key(&mut app, &ctx, Key::Escape, Modifiers::NONE);
    key(&mut app, &ctx, Key::K, cmd);
    assert!(app.workspace_ui.modal_open());
    key(&mut app, &ctx, Key::Escape, Modifiers::NONE);
    render(&mut app, &ctx);
    assert!(!app.workspace_ui.modal_open());
    key(&mut app, &ctx, Key::Space, forward);
    key(&mut app, &ctx, Key::K, cmd);
    assert!(!app.workspace_ui.modal_open());
    key(&mut app, &ctx, Key::E, cmd);
    assert!(app.workspace_ui.tree_focused());
    key(&mut app, &ctx, Key::E, cmd);
    assert!(!app.workspace_ui.tree_focused());
    key(&mut app, &ctx, Key::D, cmd);
    key(&mut app, &ctx, Key::Num0, Modifiers::NONE);
    until(&mut app, &ctx, |a| a.attached.len() == 2);
    let right = app.state.active.unwrap();
    assert_ne!(original, right);
    app.action("down");
    key(&mut app, &ctx, Key::Num0, Modifiers::NONE);
    until(&mut app, &ctx, |a| a.attached.len() == 3);
    let bottom = app.state.active.unwrap();
    app.action("paneUp");
    assert_eq!(app.state.active, Some(right));
    app.action("paneLeft");
    assert_eq!(app.state.active, Some(original));
    app.action("zoom");
    assert_eq!(app.layout().unwrap().leaves(), vec![original]);
    app.action("zoom");
    assert_eq!(
        app.layout().unwrap().leaves(),
        vec![original, right, bottom]
    );
    app.action("terminal");
    key(&mut app, &ctx, Key::Enter, Modifiers::NONE);
    until(&mut app, &ctx, |a| {
        a.state.panes.len() == 4 && a.attached.len() == 1
    });
    let fourth = app.state.active.unwrap();
    app.action("prev");
    until(&mut app, &ctx, |a| a.attached.len() == 3);
    app.remove_confirmed(fourth);
    until(&mut app, &ctx, |a| a.state.panes.len() == 3);
    app.rename(original, "workspace terminal".into());
    app.action("settings");
    render(&mut app, &ctx);
    app.close_settings();
    app.save_workspace();
    drop(app);

    let ctx = Context::default();
    let mut app = App::from_context(&ctx).unwrap();
    until(&mut app, &ctx, |a| a.attached.len() == 3);
    assert_eq!(app.state.panes[&original].title, "workspace terminal");
    assert_eq!(
        app.layout().unwrap().leaves(),
        vec![original, right, bottom]
    );
    assert!(core.read(&address, 0).unwrap().contains("stoat-851"));
    app.write(original, b"sleep 25\r".to_vec());
    until(&mut app, &ctx, |_| {
        core.list().unwrap().terminals.iter().any(|t| {
            t.address == address
                && t.foreground
                    .as_ref()
                    .is_some_and(|fg| fg.name.contains("sleep"))
        })
    });
    app.close(original);
    until(&mut app, &ctx, |a| {
        a.close_pending
            .as_ref()
            .is_some_and(|p| p.id == original && matches!(p.phase, close::Phase::Confirm { .. }))
    });
    app.confirm_close();
    until(&mut app, &ctx, |a| a.state.closed.contains(&original));
    for id in [original, right, bottom] {
        app.remove_confirmed(id);
        until(&mut app, &ctx, |a| !a.state.panes.contains_key(&id));
    }
    assert_eq!(app.state.spaces.len(), 1);
    assert!(core.list().unwrap().terminals.is_empty());
}
