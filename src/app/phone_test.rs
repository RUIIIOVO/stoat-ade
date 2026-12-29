//! Real desktop frames, a real isolated Herdr session and the same mobile
//! controller used by Swift and Kotlin. No test or production credentials logged.
use super::*;
use egui::{Event, FullOutput, PointerButton, Pos2, RawInput, Rect, Shape, pos2, vec2};
use serde_json::{Value, json};
use std::{path::PathBuf, thread::sleep};
use stoat_mobile::Mobile;

static EXCLUSIVE: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Desktop {
    app: App,
    ctx: Context,
    frame: FullOutput,
}

impl Desktop {
    fn new() -> Self {
        let ctx = Context::default();
        let app = App::from_context(&ctx).unwrap();
        let mut d = Self {
            ctx,
            app,
            frame: FullOutput::default(),
        };
        d.until(|app| app.online(0));
        d
    }
    fn render(&mut self, events: Vec<Event>) {
        let input = RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440., 900.))),
            ..Default::default()
        };
        self.frame = self.ctx.run(input, |ctx| self.app.frame(ctx));
    }
    #[track_caller]
    fn until(&mut self, predicate: impl Fn(&App) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(18);
        while Instant::now() < deadline {
            self.render(vec![]);
            if predicate(&self.app) {
                return;
            }
            sleep(Duration::from_millis(40));
        }
        let view = self.app.phone.view();
        panic!(
            "Desktop timeout: phone listener={}, pending={}, connected={}, error={}",
            view.enabled,
            view.pending.is_some(),
            view.devices.iter().filter(|d| d.online).count(),
            view.error.is_some()
        );
    }
    fn click(&mut self, labels: &[&str]) {
        let pos = self.position(labels);
        self.tap(pos);
    }
    fn position(&mut self, labels: &[&str]) -> Pos2 {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.render(vec![]);
            let found = self.frame.shapes.iter().rev().find_map(|item| {
                if let Shape::Text(shape) = &item.shape
                    && labels.contains(&shape.galley.text())
                {
                    let center = shape.pos + shape.galley.size() * 0.5;
                    if item.clip_rect.contains(center) {
                        return Some(center);
                    }
                }
                None
            });
            if let Some(pos) = found {
                return pos;
            }
            assert!(Instant::now() < deadline, "Missing control: {labels:?}");
            sleep(Duration::from_millis(20));
        }
    }
    fn tap(&mut self, pos: Pos2) {
        self.render(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.render(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            }]);
        }
    }
    fn code(&mut self) -> String {
        if !self.app.phone.view().enabled {
            self.click(&["允许手机连接", "Allow mobile access"]);
            self.until(|app| app.phone.view().enabled);
        }
        self.click(&["显示配对码", "Show code"]);
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            for (_, update) in &self.frame.textures_delta.set {
                let egui::ImageData::Color(img) = &update.image;
                let n = img.width();
                if n != img.height() || !(29..=185).contains(&n) || n % 4 != 1 {
                    continue;
                }
                let mut reader =
                    rqrr::PreparedImage::prepare_from_greyscale(n * 4, n * 4, |x, y| {
                        img[(x / 4, y / 4)].r()
                    });
                for grid in reader.detect_grids() {
                    if let Ok((_, text)) = grid.decode()
                        && text.starts_with("stoat://pair/v1/")
                    {
                        assert!(self.app.phone.view().code.as_deref() == Some(&text));
                        return text;
                    }
                }
            }
            self.render(vec![]);
            sleep(Duration::from_millis(30));
        }
        panic!("Could not scan the QR texture");
    }
}

fn environment() -> PathBuf {
    let session = std::env::var("STOAT_HERDR_SESSION").unwrap();
    assert!(session.starts_with("sqa-phone-"));
    for key in ["XDG_CONFIG_HOME", "XDG_STATE_HOME", "STOAT_DATA_DIR"] {
        assert!(std::env::var(key).unwrap().contains(&session));
    }
    assert_eq!(std::env::var("STOAT_LINK_LOOPBACK").unwrap(), "1");
    PathBuf::from(std::env::var_os("STOAT_DATA_DIR").unwrap())
}

struct Handset {
    app: Mobile,
    view: Value,
    credential: String,
    forgotten: bool,
}
impl Handset {
    fn new(dir: PathBuf, name: &str) -> Self {
        Self {
            app: Mobile::new(dir, name),
            view: Value::Null,
            credential: String::new(),
            forgotten: false,
        }
    }
    fn call(&mut self, command: Value) {
        self.view = serde_json::from_str(&self.app.call(&command.to_string())).unwrap();
        if let Some(secret) = self.view["secret"].as_str().filter(|s| !s.is_empty()) {
            self.credential = secret.to_owned();
        }
        self.forgotten |= self.view["forget_secret"] == true;
    }
    fn until(&mut self, d: &mut Desktop, reason: &str, condition: impl Fn(&Value) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(25);
        while !condition(&self.view) && Instant::now() < deadline {
            sleep(Duration::from_millis(120));
            d.render(vec![]);
            self.call(json!({"op":"poll"}));
        }
        assert!(
            condition(&self.view),
            "Mobile timeout: {reason}, connection = {}",
            self.view["connection"]
        );
    }
    fn screen(&mut self, d: &mut Desktop, needle: &str) {
        self.until(d, "terminal output", |v| {
            v["screen"].as_str().is_some_and(|s| s.contains(needle))
        });
    }
    fn authorize(&mut self, d: &mut Desktop, code: &str, accept: bool) {
        self.call(json!({"op":"pair","code":code}));
        d.until(|app| app.phone.view().pending.is_some());
        self.until(d, "verification", |v| {
            v["verification"].as_str().is_some_and(|s| s.len() == 8)
        });
        d.position(&["手机配对核对码", "Phone pairing code"]);
        let view = d.app.phone.view();
        assert!(view.code.is_none());
        assert!((1..=120).contains(&view.expires_in));
        assert!(
            d.frame
                .shapes
                .iter()
                .any(|item| matches!(&item.shape, Shape::Text(t) if
            t.galley.text().len() == 5 && t.galley.text().as_bytes()[2] == b':'))
        );
        let pending = view.pending.unwrap();
        assert!(
            pending
                .id
                .ends_with(self.view["verification"].as_str().unwrap())
        );
        assert!(self.view["sessions"].as_array().unwrap().is_empty());
        assert!(self.credential.is_empty());
        if accept {
            d.click(&["授权", "Allow"]);
            self.until(d, "authorization", |v| v["connection"] == "connected");
            assert!(!self.credential.is_empty());
        } else {
            d.click(&["拒绝", "Deny"]);
            self.until(d, "pairing refusal", |v| v["connection"] == "unpaired");
            assert!(self.credential.is_empty());
        }
    }
}

#[test]
#[ignore = "requires a fresh isolated sqa-phone-* workspace with STOAT_LINK_LOOPBACK=1"]
fn desktop_approval_reconnect_and_revocation() {
    let _lease = EXCLUSIVE.lock().unwrap();
    let dir = environment();
    let core = stoat_herdr::Client::connect().unwrap();
    assert!(core.list().unwrap().terminals.is_empty());
    std::fs::create_dir_all(&dir).unwrap();
    let mut desktop = Desktop::new();
    desktop
        .app
        .open(0, dir.to_string_lossy().to_string(), Kind::Terminal);
    desktop.until(|a| a.attached.len() == 1);
    let id = desktop.app.state.active.unwrap();
    let address = desktop.app.state.panes[&id].address.clone();
    desktop
        .app
        .write(id, b"printf 'from-desktop-%d\\n' 405\r".to_vec());
    desktop.until(|_| core.read(&address, 0).unwrap().contains("from-desktop-405"));
    desktop.app.action("settings");
    desktop.click(&["手机连接", "Mobile access"]);
    desktop.until(|a| !a.phone.view().busy);
    assert!(!desktop.app.phone.view().enabled);
    let mut first = Handset::new(dir.join("one"), "Phone A");
    let denied = desktop.code();
    first.authorize(&mut desktop, &denied, false);
    assert!(desktop.app.phone.view().devices.is_empty());
    let accepted = desktop.code();
    assert!(denied != accepted);
    first.authorize(&mut desktop, &accepted, true);
    desktop.until(|a| {
        a.phone
            .view()
            .devices
            .iter()
            .any(|device| device.online && device.link.path == stoat_link::LinkPath::Direct)
    });
    first.screen(&mut desktop, "from-desktop-405");
    let mut second = Handset::new(dir.join("two"), "Phone B");
    second.call(json!({"op":"pair","code":accepted}));
    second.until(&mut desktop, "replay blocked", |v| {
        v["connection"] == "unpaired"
    });
    assert!(second.credential.is_empty());
    assert!(desktop.app.phone.view().pending.is_none());
    let next = desktop.code();
    second.authorize(&mut desktop, &next, true);
    second.screen(&mut desktop, "from-desktop-405");
    first.call(json!({"op":"write","text":"printf 'from-first-%d\\n' 406\r"}));
    second.screen(&mut desktop, "from-first-406");
    desktop.until(|_| core.read(&address, 0).unwrap().contains("from-first-406"));
    assert_eq!(desktop.app.state.active, Some(id));
    let saved = first.credential.clone();
    drop(first);
    let mut first = Handset::new(dir.join("one"), "Phone A");
    first.call(json!({"op":"restore","secret":saved}));
    first.screen(&mut desktop, "from-first-406");
    desktop.tap(pos2(1134., 132.));
    desktop.until(|a| !a.phone.view().enabled);
    first.call(json!({"op":"disconnect"}));
    desktop.tap(pos2(1134., 132.));
    desktop.until(|a| a.phone.view().enabled && !a.phone.view().busy);
    first.call(json!({"op":"reconnect"}));
    first.until(&mut desktop, "reconnect", |v| {
        v["connection"] == "connected"
    });
    second.call(json!({"op":"disconnect"}));
    second.call(json!({"op":"reconnect"}));
    second.until(&mut desktop, "reconnect second", |v| {
        v["connection"] == "connected"
    });
    desktop.until(|a| a.phone.view().devices.iter().filter(|d| d.online).count() == 2);
    desktop
        .app
        .write(id, b"printf 'reconnected-%d\\n' 408\r".to_vec());
    first.screen(&mut desktop, "reconnected-408");
    second.screen(&mut desktop, "reconnected-408");
    // Revoke the first device by selecting its actual rendered row.
    let device = desktop
        .app
        .phone
        .view()
        .devices
        .into_iter()
        .find(|d| d.name == "Phone A")
        .unwrap();
    desktop.render(vec![]);
    let row = desktop
        .frame
        .shapes
        .iter()
        .find_map(|item| match &item.shape {
            Shape::Text(t) if t.galley.text() == "Phone A" => {
                Some(t.pos.y + t.galley.size().y / 2. + 10.)
            }
            _ => None,
        })
        .unwrap();
    desktop.tap(pos2(1110., row));
    desktop.click(&["撤销", "Revoke"]);
    desktop.until(|a| a.phone.view().devices.iter().all(|d| d.id != device.id));
    first.until(&mut desktop, "credential revoked", |v| {
        v["connection"] == "revoked"
    });
    assert!(first.forgotten);
    assert!(first.view["sessions"].as_array().unwrap().is_empty());
    second.call(json!({"op":"write","text":"printf 'still-authorized-%d\\n' 407\r"}));
    desktop.until(|_| {
        core.read(&address, 0)
            .unwrap()
            .contains("still-authorized-407")
    });
    second.call(json!({"op":"forget"}));
    desktop.until(|a| a.phone.view().devices.is_empty());
    assert_eq!(desktop.app.state.active, Some(id));
    desktop.app.phone.stop();
    desktop.until(|a| !a.phone.view().enabled);
    core.kill(&address).unwrap();
}

#[test]
#[ignore = "requires a fresh isolated sqa-phone-* workspace with STOAT_LINK_LOOPBACK=1"]
fn mobile_splits_keep_desktop_focus() {
    let _lease = EXCLUSIVE.lock().unwrap();
    let dir = environment();
    let core = stoat_herdr::Client::connect().unwrap();
    assert!(core.list().unwrap().terminals.is_empty());
    std::fs::create_dir_all(&dir).unwrap();
    let mut d = Desktop::new();
    d.app
        .open(0, dir.to_string_lossy().into_owned(), Kind::Terminal);
    d.until(|a| a.attached.len() == 1);
    let original = d.app.state.active.unwrap();
    let address = d.app.state.panes[&original].address.clone();
    d.app.action("mobile");
    d.until(|a| !a.phone.view().busy);
    let mut m = Handset::new(dir.join("splitting"), "Splitting phone");
    let invitation = d.code();
    m.authorize(&mut d, &invitation, true);
    m.until(&mut d, "first attached terminal", |v| {
        v["terminal_ready"] == true
    });
    d.app.close_settings();
    d.until(|a| a.last_focus == Some(original));
    let first = m.view["active"].as_str().unwrap().to_owned();
    m.call(json!({"op":"draft","expected":first,"text":"draft in original pane"}));
    m.call(json!({"op":"split","expected":first,"axis":"sideways","kind":"terminal"}));
    assert!(!m.view["error"].as_str().unwrap().is_empty());
    assert_eq!(core.list().unwrap().terminals.len(), 1);
    m.call(json!({"op":"clear_error"}));
    let mut selected = first.clone();
    for (axis, n) in [("right", 2), ("down", 3), ("right", 4), ("down", 5)] {
        // The second phone starts splitting at the left pane again. Its new
        // sessions appear before older ones in visual order.
        if n == 4 {
            selected.clone_from(&first);
            m.call(json!({"op":"select","id":first}));
            m.until(&mut d, "first pane reselected", |v| {
                v["active"] == first && v["terminal_ready"] == true
            });
        }
        m.call(json!({"op":"split","expected":selected,"kind":"terminal","axis":axis}));
        m.until(&mut d, "new split selected", |v| {
            v["active"] != selected
                && v["sessions"].as_array().unwrap().len() == n
                && v["terminal_ready"] == true
        });
        selected = m.view["active"].as_str().unwrap().to_owned();
        assert!(m.view["draft"].as_str().unwrap().is_empty());
        d.until(|a| a.layout().is_some_and(|l| l.leaves().len() == n));
        assert_eq!(d.app.state.active, Some(original));
        assert_eq!(d.app.last_focus, Some(original));
        assert_eq!(d.app.state.spaces.len(), 1);
        assert_eq!(d.app.state.spaces[0].tabs.len(), 1);
        assert!(
            d.app
                .state
                .panes
                .values()
                .all(|p| p.cwd == d.app.state.panes[&original].cwd)
        );
    }
    let Layout::Split {
        axis: Axis::X,
        a,
        b,
        ..
    } = d.app.layout().unwrap()
    else {
        panic!("Missing right split");
    };
    assert!(matches!(*a, Layout::Split { axis: Axis::X, .. }));
    assert!(matches!(*b, Layout::Split { axis: Axis::Y, .. }));
    let mut ordered = Vec::new();
    for (index, session) in m.view["sessions"].as_array().unwrap().iter().enumerate() {
        let address = session["id"].as_str().unwrap().split(':').next().unwrap();
        let pane = d
            .app
            .state
            .panes
            .values()
            .find(|p| p.address == address)
            .unwrap();
        assert_eq!(session["title"], pane.title);
        assert_eq!(
            d.app.workspace_ui.title(pane),
            format!("{} #{}", pane.title, index + 1)
        );
        ordered.push(pane.id);
    }
    assert_eq!(
        d.app.layout().unwrap().leaves(),
        vec![ordered[0], ordered[3], ordered[4], ordered[1], ordered[2]]
    );
    m.call(json!({"op":"select","id":first}));
    assert_eq!(m.view["draft"], "draft in original pane");
    // A stale closure callback cannot close the currently active sibling.
    m.call(json!({"op":"close","expected":selected,"confirmed":true}));
    assert!(!m.view["error"].as_str().unwrap().is_empty());
    assert_eq!(core.list().unwrap().terminals.len(), 5);
    m.call(json!({"op":"clear_error"}));
    for remaining in [4, 3, 2, 1] {
        let other = m.view["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|p| (p["id"] != first).then(|| p["id"].as_str().unwrap().to_owned()))
            .unwrap();
        m.call(json!({"op":"select","id":other}));
        m.until(&mut d, "terminal to close", |v| {
            v["active"] == other && v["terminal_ready"] == true
        });
        m.call(json!({"op":"close","expected":other,"confirmed":true}));
        m.until(&mut d, "closed pane", |v| {
            v["sessions"].as_array().unwrap().len() == remaining
        });
        d.until(|a| a.layout().is_some_and(|l| l.leaves().len() == remaining));
        assert_eq!(d.app.state.active, Some(original));
        assert_eq!(d.app.last_focus, Some(original));
    }
    assert!(matches!(d.app.layout(),Some(Layout::Pane(id)) if id==original));
    assert_eq!(m.view["active"], first);
    m.call(json!({"op":"forget"}));
    d.until(|a| a.phone.view().devices.is_empty());
    d.app.phone.stop();
    d.until(|a| !a.phone.view().enabled);
    core.kill(&address).unwrap();
}

#[test]
#[ignore = "requires a fresh isolated sqa-phone-* workspace with STOAT_LINK_LOOPBACK=1"]
fn sidebar_drop_moves_live_panes_without_sending_mouse_input() {
    let _lease = EXCLUSIVE.lock().unwrap();
    let dir = environment();
    let core = stoat_herdr::Client::connect().unwrap();
    assert!(core.list().unwrap().terminals.is_empty());
    std::fs::create_dir_all(&dir).unwrap();
    let mut d = Desktop::new();
    let mut open = |title: &str| {
        let n = d.app.state.panes.len();
        d.app
            .open(0, dir.to_string_lossy().into_owned(), Kind::Terminal);
        d.until(|a| {
            a.state.panes.len() > n && a.state.active.is_some_and(|id| a.attached.contains(&id))
        });
        let id = d.app.state.active.unwrap();
        d.app.rename(id, title.into());
        id
    };
    let source = open("Move this");
    let target = open("Keep this");
    let original_address = d.app.state.panes[&source].address.clone();
    d.app.state.panes.get_mut(&source).unwrap().draft = "keep draft".into();
    let pointer = |pos, button, pressed| Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Default::default(),
    };
    let primary = PointerButton::Primary;
    // A receiver with real mouse reporting catches spurious button releases.
    let capture = dir.join("mouse-data");
    assert!(!capture.exists());
    let path = shlex::try_quote(capture.to_str().unwrap()).unwrap();
    let command =
        format!("set -C; stty raw -echo; printf '\\033[?1000h\\033[?1006h'; cat > {path}\r");
    d.app.write(target, command.into_bytes());
    d.until(|_| capture.exists());
    let middle = pos2(830., 430.);
    d.tap(middle);
    d.app.write(target, b"!".to_vec());
    d.until(|_| std::fs::read(&capture).unwrap().ends_with(b"!"));
    let control = std::fs::read(&capture).unwrap();
    assert!(
        control.starts_with(b"\x1b[<0;") && control.ends_with(b"m!"),
        "{control:?}"
    );

    let drag = |d: &mut Desktop, dest: Pos2| {
        let row = d.position(&["Move this"]);
        d.render(vec![Event::PointerMoved(row)]);
        d.render(vec![pointer(row, primary, true)]);
        d.render(vec![Event::PointerMoved(dest)]);
        assert!(egui::DragAndDrop::has_any_payload(&d.ctx));
        row
    };
    let right = pos2(1350., 450.);
    let row = drag(&mut d, right);
    d.render(vec![Event::PointerMoved(row)]);
    d.render(vec![pointer(row, primary, false)]);
    assert_eq!(d.app.layout().unwrap().leaves(), [target]);
    drag(&mut d, right);
    d.render(vec![Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    }]);
    d.render(vec![pointer(right, primary, false)]);
    assert_eq!(d.app.layout().unwrap().leaves(), [target]);
    for (dest, expected_axis, before) in [
        (right, Axis::X, false),
        (pos2(856., 70.), Axis::Y, true),
        (pos2(300., 450.), Axis::X, true),
        (pos2(856., 860.), Axis::Y, false),
    ] {
        drag(&mut d, dest);
        let preview = d
            .frame
            .shapes
            .iter()
            .find_map(|item| {
                if let Shape::Rect(shape) = &item.shape
                    && shape.stroke.width == 2.
                    && shape.rect.width() > 250.
                    && shape.rect.height() > 250.
                {
                    return Some(shape.rect.expand(4.));
                }
                None
            })
            .expect("drag preview");
        d.render(vec![pointer(dest, primary, false)]);
        assert_eq!(d.app.state.active, Some(source));
        let layout = d.app.layout().unwrap();
        assert!(matches!(layout,Layout::Split{axis,..} if axis==expected_axis));
        assert_eq!(
            layout.leaves(),
            if before {
                [source, target]
            } else {
                [target, source]
            }
        );
        d.until(|a| a.attached.len() == 2 && a.last_focus == Some(source));
        let terminal = d.ctx.read_response(Id::new(("terminal", source))).unwrap();
        assert!(terminal.has_focus());
        let mut actual = terminal.rect;
        actual.min.y -= crate::spacing::BAR;
        assert_eq!(preview, actual);
        for pressed in [true, false] {
            d.render(vec![pointer(dest, PointerButton::Secondary, pressed)]);
        }
        d.click(&["移回独立标签页", "Move to separate tab"]);
        d.until(|a| {
            a.last_focus == Some(source) && a.layout().is_some_and(|l| l.leaves() == [source])
        });
        assert_eq!(d.app.state.panes[&source].draft, "keep draft");
        assert_eq!(d.app.state.panes[&source].address, original_address);
        assert_eq!(core.list().unwrap().terminals.len(), 2);
        d.app.activate(target);
        d.until(|a| a.attached.contains(&target) && a.last_focus == Some(target));
    }
    d.app.write(target, b"?".to_vec());
    d.until(|_| std::fs::read(&capture).unwrap().ends_with(b"?"));
    assert_eq!(
        std::fs::read(&capture).unwrap(),
        [control, b"?".to_vec()].concat()
    );
    core.kill(&d.app.state.panes[&target].address).unwrap();
    core.kill(&original_address).unwrap();
    std::fs::remove_file(capture).unwrap();
}

#[test]
#[ignore = "requires a fresh sqa-phone-close-* HOME and an isolated loopback Herdr Core"]
fn mobile_terminal_edit_requires_discard_even_when_task_warnings_are_off() {
    use std::{env, fs, os::unix::fs::PermissionsExt};

    let _lease = EXCLUSIVE.lock().unwrap();
    let dir = environment();
    let session = env::var("STOAT_HERDR_SESSION").unwrap();
    let home = PathBuf::from(env::var_os("HOME").unwrap());
    assert!(session.starts_with("sqa-phone-close-") && home.ends_with(&session));
    assert_eq!(env::var("HC_SESSION").unwrap(), session);
    assert!(dir.starts_with(&home));
    assert!(env::var_os("STOAT_HERDR_BIN").is_some());
    for key in ["XDG_CONFIG_HOME", "XDG_STATE_HOME"] {
        assert!(PathBuf::from(env::var_os(key).unwrap()).starts_with(&home));
    }
    fs::create_dir_all(&dir).unwrap();
    let fake = home.join("claude");
    assert!(!fake.exists());
    fs::write(&fake, r#"#!/usr/bin/python3
import os, tty
tty.setraw(0)
draft=b""
while True:
    os.write(1, "\033[2J\033[H────────────\r\n❯ ".encode()+draft+"\r\n────────────\r\n? for shortcuts".encode())
    draft+=os.read(0,64)
"#).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    let core = stoat_herdr::Client::connect().unwrap();
    assert!(core.list().unwrap().terminals.is_empty());
    assert_eq!(core.agents(None).unwrap(), ["claude"]);
    let mut d = Desktop::new();
    d.app.state.settings.confirm = false;
    d.app.state.settings.start_terminal = true;
    d.app
        .open(0, dir.to_string_lossy().into_owned(), Kind::Claude);
    d.until(|a| a.state.active.is_some_and(|id| a.attached.contains(&id)));
    let source = d.app.state.active.unwrap();
    let address = d.app.state.panes[&source].address.clone();
    assert_eq!(
        core.list().unwrap().terminals[0].argv[0],
        fake.display().to_string()
    );
    d.app.action("mobile");
    d.until(|a| !a.phone.view().busy);
    let mut m = Handset::new(dir.join("phone"), "Close guard");
    let code = d.code();
    m.authorize(&mut d, &code, true);
    m.until(&mut d, "first pane", |v| {
        v["active"].as_str().is_some_and(|id| !id.is_empty())
    });
    let first = m.view["active"].as_str().unwrap().to_owned();
    m.call(json!({"op":"prefs","prefs":{"confirm":false}}));
    if m.view["terminal"] != true {
        m.call(json!({"op":"toggle_view","expected":first}));
    }
    m.until(&mut d, "terminal attached", |v| v["terminal_ready"] == true);
    // A newly attached PTY can echo input before the fixture enters raw
    // mode. Wait for its first complete editor, not just the attachment.
    m.screen(&mut d, "? for shortcuts");
    m.call(json!({"op":"write","expected":first,"text":"hold-824"}));
    m.screen(&mut d, "hold-824");
    assert_eq!(m.view["draft"], "");
    m.call(json!({"op":"close","expected":first}));
    m.until(&mut d, "native draft prompt", |v| {
        v["confirm_close"] == first
    });
    assert_eq!(m.view["close_prompt"]["input"], "draft");
    assert_eq!(m.view["close_prompt"]["task"], false);
    assert!(core.read(&address, 0).unwrap().contains("hold-824"));
    d.app.close_settings();
    d.until(|a| a.attached.contains(&source));
    assert!(d.app.state.panes[&source].draft.is_empty());
    d.app.action("close");
    d.until(|a| a.close_pending.is_some());
    assert_eq!(
        d.app.close_pending.as_ref().unwrap().warning,
        stoat_herdr::CloseWarning::Draft { task: false }
    );
    d.click(&["取消", "Cancel"]);
    assert!(core.read(&address, 0).unwrap().contains("hold-824"));
    m.call(json!({"op":"close","expected":first,"confirmed":true}));
    m.until(&mut d, "explicit close", |v| {
        v["sessions"].as_array().unwrap().is_empty()
    });
    assert!(core.list().unwrap().terminals.is_empty());
    d.app.phone.stop();
    d.until(|a| !a.phone.view().enabled);
    fs::remove_file(fake).unwrap();
}

#[test]
#[ignore = "requires a fresh isolated sqa-phone-* workspace with STOAT_LINK_LOOPBACK=1"]
fn desktop_access_requires_explicit_selection() {
    let _lease = EXCLUSIVE.lock().unwrap();
    let _dir = environment();
    let mut d = Desktop::new();
    d.app.action("mobile");
    d.click(&["管理设备授权", "Manage device access"]);
    d.until(|a| !a.phone.view().busy);
    assert!(!d.app.phone.view().enabled);
    d.click(&["仅局域网", "LAN only"]);
    d.click(&["自动（允许跨网）", "Auto · Internet"]);
    d.click(&["允许手机连接", "Allow mobile access"]);
    d.position(&["允许跨网连接？", "Allow internet access?"]);
    assert!(!d.app.phone.view().enabled);
    d.click(&["取消", "Cancel"]);
    assert!(!d.app.phone.view().enabled);
    d.click(&["自动（允许跨网）", "Auto · Internet"]);
    d.click(&["自定义中继", "Custom relay"]);
    d.position(&["访问令牌", "Access token"]);
    d.click(&["允许手机连接", "Allow mobile access"]);
    d.position(&[
        "请填写中继地址和访问令牌。",
        "Enter the relay URL and token.",
    ]);
    assert!(!d.app.phone.view().enabled);
    d.click(&["自定义中继", "Custom relay"]);
    d.click(&["仅局域网", "LAN only"]);
    d.click(&["开启并配对手机", "Enable and pair"]);
    d.until(|a| a.phone.view().code.is_some());
    let view = d.app.phone.view();
    assert!(view.enabled && view.local_available && !view.relay);
    let code = view.code.unwrap();
    d.click(&["取消", "Cancel"]);
    d.until(|a| a.phone.view().code.is_none() && !a.phone.view().busy);
    assert!(stoat_link::Client::pair(&code, "Phone").is_err());
    d.click(&["允许手机连接", "Allow mobile access"]);
    d.until(|a| !a.phone.view().enabled);
}
