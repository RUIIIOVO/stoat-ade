use super::{Dialog, Settings, SettingsUi, agents::Launch, controls::*};
use crate::dialog::{self, Button, Size};
use crate::spacing as sp;
use crate::{
    app::App,
    visual::{self, palette},
};
use egui::{Align2, Context, Event, Key, Modifiers, Rect, Ui, vec2};
use serde::{Deserialize, Serialize};

const CTRL: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;
const CMD: u8 = if cfg!(target_os = "macos") { 8 } else { CTRL };

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Chord {
    modifiers: u8,
    #[serde(with = "key_name")]
    key: Key,
}

// Persist stable names ("Comma", "Left") rather than a platform UI label.
mod key_name {
    use egui::Key;
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(k: &Key, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(k.name())
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Key, D::Error> {
        let s = String::deserialize(d)?;
        Key::from_name(&s).ok_or_else(|| serde::de::Error::custom("unsupported key"))
    }
}

impl Chord {
    pub(super) fn plain(key: Key) -> Self {
        Self { key, modifiers: 0 }
    }

    pub(crate) fn from_event(key: Key, m: Modifiers) -> Self {
        let mut modifiers = 0;
        if m.ctrl {
            modifiers |= CTRL;
        }
        if m.alt {
            modifiers |= ALT;
        }
        if m.shift {
            modifiers |= SHIFT;
        }
        if m.mac_cmd || m.command {
            modifiers |= CMD;
        }
        Self { modifiers, key }
    }
    pub(crate) fn label(self) -> String {
        let mut label = String::new();
        for (flag, mac, other) in [
            (CTRL, "⌃", "Ctrl+"),
            (ALT, "⌥", "Alt+"),
            (SHIFT, "⇧", "Shift+"),
            (8, "⌘", "Ctrl+"),
        ] {
            if self.modifiers & flag != 0 {
                label.push_str(if cfg!(target_os = "macos") {
                    mac
                } else {
                    other
                });
            }
        }
        label.push_str(match self.key {
            Key::ArrowLeft => "←",
            Key::ArrowRight => "→",
            Key::ArrowUp => "↑",
            Key::ArrowDown => "↓",
            key => key.symbol_or_name(),
        });
        label
    }
    fn valid(self) -> bool {
        self.modifiers & !SHIFT != 0 || (Key::F1..=Key::F35).contains(&self.key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Action {
    id: &'static str,
    zh: &'static str,
    en: &'static str,
    default: Option<Chord>,
}
const fn binding(
    id: &'static str,
    zh: &'static str,
    en: &'static str,
    modifiers: u8,
    key: Key,
) -> Action {
    Action {
        id,
        zh,
        en,
        default: Some(Chord { modifiers, key }),
    }
}
const fn unbound(id: &'static str, zh: &'static str, en: &'static str) -> Action {
    Action {
        id,
        zh,
        en,
        default: None,
    }
}
const ACTIONS: &[Action] = &[
    binding("new", "新对话", "New chat", CMD, Key::T),
    binding("right", "向右分屏", "Split right", CMD, Key::D),
    binding("down", "向下分屏", "Split down", CMD | SHIFT, Key::D),
    binding("space", "添加项目", "Add project", CMD, Key::N),
    binding(
        "focusSwitch",
        "在侧栏和主区域间切换焦点",
        "Switch focus between sidebar and content",
        CMD,
        Key::E,
    ),
    binding(
        "focusEditor",
        "聚焦输入框",
        "Focus message input",
        if cfg!(target_os = "macos") {
            CMD
        } else {
            CTRL | SHIFT
        },
        Key::L,
    ),
    binding(
        "paneLeft",
        "聚焦左侧窗格",
        "Focus pane to the left",
        CMD | ALT,
        Key::ArrowLeft,
    ),
    binding(
        "paneRight",
        "聚焦右侧窗格",
        "Focus pane to the right",
        CMD | ALT,
        Key::ArrowRight,
    ),
    binding(
        "paneUp",
        "聚焦上方窗格",
        "Focus pane above",
        CMD | ALT,
        Key::ArrowUp,
    ),
    binding(
        "paneDown",
        "聚焦下方窗格",
        "Focus pane below",
        CMD | ALT,
        Key::ArrowDown,
    ),
    binding(
        "prev",
        "上一个标签页",
        "Previous tab",
        CTRL | SHIFT,
        Key::Tab,
    ),
    binding("next", "下一个标签页", "Next tab", CTRL, Key::Tab),
    binding("search", "搜索", "Search", CMD, Key::K),
    unbound("codex", "新建 Codex 对话", "New Codex chat"),
    unbound("claude", "新建 Claude Code 对话", "New Claude Code chat"),
    unbound("pi", "新建 Pi 对话", "New Pi chat"),
    unbound("terminal", "新建终端", "New terminal"),
    unbound("focusTree", "聚焦侧栏", "Focus sidebar"),
    unbound("nextPane", "下一个窗格", "Next pane"),
    binding(
        "zoom",
        "放大或还原窗格",
        "Zoom or restore",
        CMD | SHIFT,
        Key::Enter,
    ),
    binding("close", "关闭会话窗口", "Close session window", CMD, Key::W),
    binding("toggle", "切换侧边栏", "Toggle sidebar", CMD, Key::B),
    binding("settings", "打开设置", "Open settings", CMD, Key::Comma),
    unbound("account", "账号与同步", "Account & sync"),
    binding(
        "terminalKey",
        "将下一次按键发送到终端",
        "Send next key to terminal",
        CTRL | SHIFT,
        Key::Space,
    ),
    binding(
        "view",
        "切换对话与终端",
        "Toggle conversation view",
        CMD | SHIFT,
        Key::J,
    ),
];
// Old v1 backups may still contain these keys. Keep them round-trippable,
// but never reserve a chord for a command that is no longer dispatched.
fn retired(id: &str) -> bool {
    matches!(id, "commands" | "prevAgent" | "nextAgent")
}

impl Settings {
    pub fn commands(&self) -> Vec<(&'static str, &'static str)> {
        ACTIONS
            .iter()
            .filter(|a| a.id != "terminalKey")
            .map(|a| (a.id, self.t(a.zh, a.en)))
            .collect()
    }

    fn binding(&self, action: &Action) -> Option<Chord> {
        // An existing custom shortcut takes precedence over new defaults.
        self.bindings.get(action.id).copied().unwrap_or_else(|| {
            action.default.filter(|key| {
                !self
                    .bindings
                    .iter()
                    .any(|(id, v)| !retired(id) && v.as_ref() == Some(key))
            })
        })
    }
    fn set_binding(&mut self, action: &Action, key: Option<Chord>) {
        if action.default == key {
            self.bindings.remove(action.id);
        } else {
            self.bindings.insert(action.id.to_owned(), key);
        }
    }
    pub fn key(&self, id: &str) -> String {
        if let Some(key) = ACTIONS
            .iter()
            .find(|a| a.id == id)
            .and_then(|a| self.binding(a))
        {
            return key.label();
        }
        String::new()
    }
    fn lookup(&self, chord: Chord) -> Option<&'static Action> {
        ACTIONS.iter().find(|a| self.binding(a) == Some(chord))
    }
    /// Consume only the exact modifier combination. egui's consume_key allows
    /// extra shift or alt, which would conflate split down with split right.
    pub fn action(&self, ctx: &Context) -> Option<&'static str> {
        self.take_action(ctx, |_| true)
    }

    pub(super) fn focus_action(&self, ctx: &Context) -> Option<&'static str> {
        self.take_action(ctx, |id| {
            matches!(id, "focusSwitch" | "focusTree" | "focusEditor")
        })
    }

    fn take_action(&self, ctx: &Context, accept: impl Fn(&str) -> bool) -> Option<&'static str> {
        ctx.input_mut(|i| {
            let mut triggered = None;
            i.events.retain(|event| {
                if let Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    repeat,
                    ..
                } = event
                    && let Some(a) = self.lookup(Chord::from_event(*key, *modifiers))
                    && accept(a.id)
                {
                    if !*repeat && triggered.is_none() {
                        triggered = Some(a.id);
                    }
                    return false;
                }
                true
            });
            triggered
        })
    }
}

fn terminal_focus(ctx: &Context, app: &App) -> Option<u64> {
    let id = app.state.active?;
    let pane = app.state.panes.get(&id)?;
    let focused = !app.blocked()
        && app.focus.is_none()
        && app.online(pane.host)
        && pane.cli
        && ctx.memory(|m| m.has_focus(egui::Id::new(("terminal", id))))
        && ctx.input(|i| {
            i.focused
                && !i.pointer.any_pressed()
                && !i
                    .events
                    .iter()
                    .any(|e| matches!(e, Event::WindowFocused(false)))
        });
    focused.then_some(id)
}

// Leave the event in the input queue for the active terminal's own encoder.
// Escape disarms without sending Escape to the child process.
fn forward_one(ctx: &Context) -> bool {
    ctx.input_mut(|i| {
        let Some(index) = i.events.iter().position(|e| {
            matches!(
                e,
                Event::Key {
                    pressed: true,
                    repeat: false,
                    ..
                } | Event::Text(_)
                    | Event::Copy
                    | Event::Paste(_)
                    | Event::Cut
                    | Event::Ime(egui::ImeEvent::Commit(_))
            )
        }) else {
            return false;
        };
        let event = &mut i.events[index];
        if matches!(
            event,
            Event::Key {
                key: Key::Escape,
                ..
            }
        ) {
            i.events.remove(index);
        } else if !cfg!(target_os = "macos") {
            // egui-winit emits clipboard actions instead of Ctrl+C/X/V.
            let key = match event {
                Event::Copy => Key::C,
                Event::Cut => Key::X,
                Event::Paste(_) => Key::V,
                _ => return true,
            };
            *event = Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::CTRL,
            };
        }
        true
    })
}

pub fn dispatch(ctx: &Context, app: &mut App) {
    let now = ctx.input(|i| i.time);
    if let Some((id, until)) = app.settings_ui.terminal_key {
        if now >= until || terminal_focus(ctx, app) != Some(id) {
            app.settings_ui.cancel_terminal_key();
        } else if forward_one(ctx) {
            app.settings_ui.cancel_terminal_key();
            return;
        }
    }
    if let Some(action) = app.state.settings.action(ctx) {
        if action != "terminalKey" {
            app.action(action);
            return;
        }
        if let Some(id) = terminal_focus(ctx, app) {
            app.settings_ui.terminal_key = Some((id, now + 5.));
        }
    }
    if let Some((_, until)) = app.settings_ui.terminal_key {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(until - now));
        let p = palette(ctx);
        let hint = app.state.settings.t(
            "下一次按键将发送到当前终端，按 Esc 取消",
            "Next key goes to this terminal. Esc cancels.",
        );
        egui::Area::new(egui::Id::new("terminal-key-hint"))
            .order(egui::Order::Tooltip)
            .interactable(false)
            .anchor(Align2::CENTER_TOP, [0., 64.])
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(p.ink)
                    .corner_radius(12)
                    .inner_margin(sp::ROW_INSET as i8)
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(hint).size(14.).color(p.canvas));
                    });
            });
    }
}

pub(super) struct Change {
    action: &'static Action,
    previous: &'static Action,
    key: Chord,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Target {
    Global(&'static Action),
    Local(Launch),
}

fn conflict(s: &Settings, key: Chord, owner: &str) -> String {
    let key = key.label();
    if s.zh() {
        format!("{key} 已用于“{owner}”，请换一个快捷键。")
    } else {
        format!("{key} is assigned to “{owner}”. Choose another shortcut.")
    }
}

impl Target {
    fn label(self, s: &Settings) -> &'static str {
        match self {
            Self::Global(a) => s.t(a.zh, a.en),
            Self::Local(t) => t.label(s),
        }
    }

    fn assign(self, s: &mut Settings, editor: &mut SettingsUi, value: Option<Chord>) {
        if let Some(key) = value
            && let Some(owner) = s.launch_owner(key)
            && self != Self::Local(owner)
        {
            editor.key_error = Some(conflict(s, key, owner.label(s)));
            return;
        }
        match self {
            Self::Global(action) => change(s, editor, action, value),
            Self::Local(action) => {
                if let Some(key) = value {
                    let single = key.modifiers == 0
                        && ((Key::A..=Key::Z).contains(&key.key)
                            || (Key::Num0..=Key::Num9).contains(&key.key));
                    let reserved = matches!(
                        key.key,
                        Key::Escape
                            | Key::Enter
                            | Key::Tab
                            | Key::ArrowUp
                            | Key::ArrowDown
                            | Key::Plus
                            | Key::Equals
                            | Key::Delete
                            | Key::Backspace
                    ) || (cfg!(windows)
                        && key.modifiers == SHIFT
                        && matches!(key.key, Key::P | Key::Num0));
                    if reserved || (!single && !key.valid()) {
                        editor.key_error = Some(
                            s.t(
                                "此按键不可用，请按数字、字母或组合键。",
                                "Use a different digit, letter or key combination.",
                            )
                            .into(),
                        );
                        return;
                    }
                    if let Some(global) = s.lookup(key) {
                        editor.key_error = Some(conflict(s, key, s.t(global.zh, global.en)));
                        return;
                    }
                }
                action.assign(s, value);
                editor.recording = None;
            }
        }
    }
}

fn change(s: &mut Settings, editor: &mut SettingsUi, action: &'static Action, key: Option<Chord>) {
    editor.recording = None;
    if let Some(key) = key
        && let Some(previous) = s.lookup(key)
        && previous.id != action.id
    {
        editor.dialog = Some(Dialog::Replace(Change {
            action,
            previous,
            key,
        }));
        return;
    }
    s.set_binding(action, key);
}

#[derive(Clone, Copy, Hash)]
enum Edit {
    Restore,
    Clear,
    Cancel,
}

impl Edit {
    fn options(s: &Settings, target: Target) -> &'static [Self] {
        let action = match target {
            Target::Global(action) => action,
            Target::Local(local) => {
                return match (local.modified(s), local.fixed(s)) {
                    (true, Some(_)) => &[Self::Restore, Self::Clear],
                    (true, None) => &[Self::Restore],
                    (false, _) => &[Self::Clear],
                };
            }
        };
        // Clearing a shortcut with no default is already a full reset.
        match (action.default, s.binding(action)) {
            (Some(default), Some(current)) if current != default => &[Self::Restore, Self::Clear],
            (Some(_), None) => &[Self::Restore],
            (_, Some(_)) => &[Self::Clear],
            (None, None) => &[Self::Cancel],
        }
    }

    fn id(self, action: Target) -> egui::Id {
        egui::Id::new(("shortcut-edit", action, self))
    }

    fn apply(self, s: &mut Settings, editor: &mut SettingsUi, target: Target) {
        match self {
            Self::Restore => match target {
                Target::Global(action) => target.assign(s, editor, action.default),
                Target::Local(local) => {
                    if let Some(key) = local.default_key() {
                        target.assign(s, editor, Some(Chord::plain(key)));
                    } else {
                        local.restore(s);
                        editor.recording = None;
                    }
                }
            },
            Self::Clear => target.assign(s, editor, None),
            Self::Cancel => editor.recording = None,
        }
    }
}

fn edit_menu(key: &egui::Response, s: &mut Settings, editor: &mut SettingsUi, action: Target) {
    let p = palette(&key.ctx);
    let mut open = true;
    let mut selected = None;
    let options = Edit::options(s, action);
    // Non-macOS key names such as Ctrl+Shift+Space need more room.
    let width = if cfg!(target_os = "macos") {
        sp::SESSION_MENU_WIDTH
    } else {
        sp::SESSION_MENU_WIDTH + 64.
    };
    egui::Popup::from_response(key)
        .open_bool(&mut open)
        .align(egui::RectAlign::BOTTOM_END)
        .align_alternatives(&[egui::RectAlign::TOP_END])
        .gap(sp::MENU_GAP)
        .width(width)
        .frame(menu_frame(&key.ctx.style(), p.panel))
        .show(|ui| {
            ui.set_width(width - 2. * sp::MENU_INSET);
            ui.spacing_mut().item_spacing.y = 0.;
            for &option in options {
                let (glyph, title, hint) = match option {
                    Edit::Restore => (
                        "rotate-ccw",
                        s.t("恢复默认", "Restore default"),
                        match action {
                            Target::Global(a) => a.default.map(Chord::label).unwrap_or_default(),
                            Target::Local(local) => local.default_label(s).to_owned(),
                        },
                    ),
                    Edit::Clear => (
                        "x",
                        s.t("清除快捷键", "Clear shortcut"),
                        if cfg!(target_os = "macos") {
                            "⌫"
                        } else {
                            "Del"
                        }
                        .to_owned(),
                    ),
                    Edit::Cancel => ("x", s.t("取消录制", "Cancel recording"), "Esc".to_owned()),
                };
                let row = row_rect(ui, sp::MENU_ROW);
                let response = ui
                    .interact(row, option.id(action), egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title)
                });
                let hover = visual::hover(&response);
                ui.painter().rect_filled(
                    visual::list_highlight(row),
                    sp::CHOICE_RADIUS,
                    p.surface.gamma_multiply(hover),
                );
                let content = row.shrink2(vec2(sp::OPTION_INSET, 0.));
                visual::icon(
                    ui.painter(),
                    content.left_center() + vec2(sp::SESSION_MENU_ICON / 2., 0.),
                    glyph,
                    sp::SESSION_MENU_ICON,
                    p.muted,
                );
                text(
                    ui,
                    content.left_center() + vec2(sp::SESSION_MENU_ICON + sp::ITEM_GAP, 0.),
                    Align2::LEFT_CENTER,
                    title,
                    14.,
                    p.ink,
                );
                text(
                    ui,
                    content.right_center(),
                    Align2::RIGHT_CENTER,
                    &hint,
                    13.,
                    p.muted,
                );
                if response.clicked() {
                    selected = Some(option);
                }
            }
        });
    if let Some(option) = selected {
        option.apply(s, editor, action);
    } else if !open {
        editor.recording = None;
    }
    if editor.recording.is_none() {
        key.ctx.request_repaint();
    }
}

pub(super) fn capture(app: &mut App, ctx: &Context) {
    let Some(action) = app.settings_ui.recording else {
        return;
    };
    if ctx.input(|i| {
        i.events
            .iter()
            .any(|event| matches!(event, Event::WindowFocused(false)))
    }) {
        app.settings_ui.recording = None;
        return;
    }
    let mut clipboard = false;
    let input = ctx.input_mut(|i| {
        let mut chord = None;
        i.events.retain(|event| match event {
            Event::Key {
                key,
                modifiers,
                pressed: true,
                repeat: false,
                ..
            } => {
                chord.get_or_insert(Chord::from_event(*key, *modifiers));
                false
            }
            Event::Paste(_) | Event::Copy | Event::Cut => {
                clipboard = true;
                false
            }
            Event::Text(_) => false,
            _ => true,
        });
        chord
    });
    if clipboard {
        app.notice(app.state.settings.t(
            "请避开复制、剪切和粘贴快捷键。",
            "Choose a shortcut other than copy, cut or paste.",
        ));
        return;
    }
    let Some(chord) = input else {
        return;
    };
    // Leave modified arrows and Tab combinations available for recording.
    ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
    let options = Edit::options(&app.state.settings, action);
    let focused = ctx.memory(|m| {
        options
            .iter()
            .position(|option| m.has_focus(option.id(action)))
    });
    let backward = chord.key == Key::ArrowUp || chord.modifiers == SHIFT;
    if (chord.modifiers == 0 && matches!(chord.key, Key::ArrowDown | Key::ArrowUp | Key::Tab))
        || (chord.modifiers == SHIFT && chord.key == Key::Tab)
    {
        let count = options.len();
        let next = if backward {
            (focused.unwrap_or(0) + count - 1) % count
        } else {
            focused.map_or(0, |i| (i + 1) % count)
        };
        ctx.memory_mut(|m| m.request_focus(options[next].id(action)));
        ctx.request_repaint();
        return;
    }
    if chord.modifiers == 0
        && matches!(chord.key, Key::Enter | Key::Space)
        && let Some(i) = focused
    {
        options[i].apply(&mut app.state.settings, &mut app.settings_ui, action);
        return;
    }
    match chord.key {
        Key::Escape => app.settings_ui.recording = None,
        Key::Delete | Key::Backspace => {
            action.assign(&mut app.state.settings, &mut app.settings_ui, None)
        }
        _ if chord.valid() || matches!(action, Target::Local(_)) => {
            action.assign(&mut app.state.settings, &mut app.settings_ui, Some(chord))
        }
        _ => app.notice(
            app.state
                .settings
                .t("请同时按下修饰键", "Include a modifier key"),
        ),
    }
}

fn normalise(value: &str) -> String {
    value
        .to_lowercase()
        .replace("command", "cmd")
        .replace("control", "ctrl")
        .replace('⌘', "cmd")
        .replace('⇧', "shift")
        .replace('⌃', "ctrl")
        .replace('⌥', "alt")
        .replace("option", "alt")
        .replace('←', "left")
        .replace('→', "right")
        .replace('↑', "up")
        .replace('↓', "down")
        .replace([' ', '+'], "")
}

#[derive(Clone, Copy, PartialEq)]
enum Group {
    Create,
    Launcher,
    Navigation,
    Panes,
    View,
}
impl Action {
    fn group(&self) -> Group {
        match self.id {
            "new" | "space" | "right" | "down" | "codex" | "claude" | "pi" | "terminal" => {
                Group::Create
            }
            "focusSwitch" | "focusEditor" | "focusTree" | "prev" | "next" | "search" => {
                Group::Navigation
            }
            "paneLeft" | "paneRight" | "paneUp" | "paneDown" | "nextPane" | "zoom" | "close" => {
                Group::Panes
            }
            _ => Group::View,
        }
    }
}

pub(super) fn show(
    ui: &mut Ui,
    s: &mut Settings,
    editor: &mut SettingsUi,
    choices: &[(super::Program, Option<Chord>)],
    local: bool,
) {
    let p = palette(ui.ctx());

    let toolbar = row_rect(ui, sp::FORM_HEIGHT);
    let query = search_field(
        ui,
        toolbar,
        &mut editor.query,
        s.t("搜索操作或按键", "Find action or key"),
    );
    if query.has_focus() {
        editor.recording = None;
    }
    let filter = normalise(editor.query.trim());
    ui.add_space(if filter.is_empty() {
        sp::SETTINGS_GAP
    } else {
        sp::ITEM_GAP
    });
    let mut found = false;
    for (category, title) in [
        (Group::Create, s.t("新建与打开", "Create and open")),
        (Group::Launcher, s.t("新对话选择页", "New chat picker")),
        (
            Group::Navigation,
            s.t("搜索与导航", "Search and navigation"),
        ),
        (Group::Panes, s.t("窗格与分屏", "Panes and splits")),
        (Group::View, s.t("视图与设置", "View and settings")),
    ] {
        let mut matches = Vec::new();
        if category == Group::Launcher {
            for local_action in s.launcher.targets() {
                let action = Target::Local(local_action);
                let mut hint = "";
                let current = match local_action {
                    Launch::Project => s.project_key(),
                    Launch::Program(program) => {
                        let choice = choices.iter().find(|(p, _)| *p == program);
                        if choice.is_none() {
                            hint = s.t("当前项目未显示", "Hidden for this project");
                        } else if cfg!(windows)
                            && local
                            && let Some(admin) = program.shell_key()
                        {
                            hint = if admin == Key::P {
                                s.t("管理员 · Shift+P", "Admin · Shift+P")
                            } else {
                                s.t("管理员 · Shift+0", "Admin · Shift+0")
                            };
                        }
                        choice
                            .and_then(|(_, key)| *key)
                            .or_else(|| local_action.fixed(s))
                    }
                };
                let binding = current.map(Chord::label).unwrap_or_else(|| {
                    if local_action.modified(s) || local_action.default_key().is_some() {
                        String::new()
                    } else {
                        s.t("自动分配", "Automatic").to_owned()
                    }
                });
                if filter.is_empty()
                    || normalise(&format!(
                        "{} {} {} {}",
                        title,
                        action.label(s),
                        hint,
                        binding
                    ))
                    .contains(&filter)
                {
                    matches.push((action, binding, hint));
                }
            }
        } else {
            for action in ACTIONS.iter().filter(|a| a.group() == category) {
                if action.default.is_none()
                    && s.binding(action).is_none()
                    && (filter.is_empty() || crate::app::Kind::parse(action.id).is_some())
                {
                    continue;
                }
                let binding = s.key(action.id);
                if filter.is_empty()
                    || normalise(&format!(
                        "{} {} {} {}",
                        title, action.zh, action.en, binding
                    ))
                    .contains(&filter)
                {
                    matches.push((Target::Global(action), binding, ""));
                }
            }
        }
        if matches.is_empty() {
            continue;
        }
        found = true;
        if filter.is_empty() || category == Group::Launcher {
            let header = row_rect(ui, 20.);
            heading(ui, header, title, 13.);
            if category == Group::Launcher {
                if std::mem::take(&mut editor.reveal_launch_keys) {
                    ui.scroll_to_rect_animation(
                        header.expand2(vec2(0., sp::ITEM_GAP)),
                        Some(egui::Align::Min),
                        egui::style::ScrollAnimation::none(),
                    );
                }
                ui.add_space(sp::DETAIL_GAP);
                let hint = s.t(
                    "仅智能体按显示顺序分配 1–9，终端和手动设置的快捷键保持不变。",
                    "Only agents are numbered 1–9 in display order. Terminal and custom shortcuts stay fixed.",
                );
                dialog::detail(ui, hint);
            }
            ui.add_space(sp::CONTROL_GAP);
        }
        card(ui, |ui| {
            for (index, (action, binding, hint)) in matches.into_iter().enumerate() {
                let label = action.label(s);
                let rect = row_rect(ui, sp::SETTINGS_ROW);
                if index != 0 {
                    rule(ui, rect, 0.);
                }
                let recording = editor.recording == Some(action);
                let display = if recording {
                    s.t("请按快捷键", "Press keys")
                } else if binding.is_empty() {
                    s.t("设置按键", "Assign key")
                } else {
                    &binding
                };
                let w = ui
                    .painter()
                    .layout_no_wrap(display.to_string(), egui::FontId::proportional(14.), p.ink)
                    .size()
                    .x
                    + 24.;
                let key_box = right_box(rect, sp::ceil_to_grid(w).max(48.));
                title_detail(
                    ui,
                    Rect::from_min_max(
                        rect.min,
                        egui::pos2(key_box.left() - sp::ITEM_GAP, rect.bottom()),
                    ),
                    label,
                    hint,
                );
                let key = hit(ui, key_box, ("key", action), label);
                if key.clicked() || key.secondary_clicked() {
                    query.surrender_focus();
                    editor.recording = if recording { None } else { Some(action) };
                    ui.ctx().request_repaint();
                }
                let active = editor.recording == Some(action);
                field(ui, key_box, visual::hover(&key));
                if active {
                    ui.painter().rect_stroke(
                        key_box,
                        sp::RADIUS,
                        (1., p.focus),
                        egui::StrokeKind::Inside,
                    );
                }
                text(
                    ui,
                    key_box.center(),
                    Align2::CENTER_CENTER,
                    display,
                    14.,
                    if recording { p.accent } else { p.ink },
                );
                if active {
                    edit_menu(&key, s, editor, action);
                }
            }
        });
    }
    if !found {
        let r = row_rect(ui, sp::SETTINGS_ROW);
        text(
            ui,
            r.left_center(),
            Align2::LEFT_CENTER,
            s.t("没有匹配的快捷键", "No shortcuts found"),
            14.,
            p.muted,
        );
    }
}

pub(super) fn modified(s: &Settings) -> impl Iterator<Item = &'static str> + '_ {
    ACTIONS
        .iter()
        .filter(|a| s.binding(a) != a.default)
        .map(|a| a.id)
}

pub(super) fn reset(s: &mut Settings) {
    s.bindings.retain(|id, _| retired(id));
    s.launcher.pinned.clear();
}

pub(super) fn confirm(ctx: &Context, app: &mut App, change: &Change) -> bool {
    let s = &mut app.state.settings;
    let Change {
        previous,
        action,
        key,
    } = change;
    let choice = dialog::confirm(
        ctx,
        "confirm-binding",
        Size::Compact,
        s.t("替换快捷键？", "Replace shortcut?"),
        s.t("取消", "Cancel"),
        Button::primary(s.t("替换", "Replace")),
        |ui| {
            let p = palette(ctx);
            let label = key.label();
            let key_row = row_rect(ui, sp::DIALOG_ACTION);
            let w = sp::ceil_to_grid(
                ui.painter()
                    .layout_no_wrap(label.clone(), egui::FontId::proportional(14.), p.ink)
                    .size()
                    .x,
            ) + sp::BLOCK_GAP;
            let keycap = Rect::from_min_size(key_row.min, vec2(w, key_row.height()));
            ui.painter().rect(
                keycap,
                sp::RADIUS,
                p.soft,
                (1., p.outline),
                egui::StrokeKind::Inside,
            );
            text(
                ui,
                keycap.center(),
                Align2::CENTER_CENTER,
                &label,
                14.,
                p.ink,
            );
            ui.add_space(sp::CONTROL_GAP);
            let msg = if s.zh() {
                format!("快捷键将从“{}”改为“{}”。", previous.zh, action.zh)
            } else {
                format!(
                    "Reassign this shortcut from “{}” to “{}”.",
                    previous.en, action.en
                )
            };
            dialog::paragraph(ui, &msg, p.ink);
        },
    );
    if choice == Some(true) {
        s.set_binding(previous, None);
        s.set_binding(action, Some(*key));
    }
    choice.is_some()
}

impl Settings {
    pub(super) fn shortcut_name(&self, id: &str) -> Option<&'static str> {
        ACTIONS
            .iter()
            .find(|a| a.id == id)
            .map(|a| self.t(a.zh, a.en))
    }

    pub(super) fn shortcut_default(&self, id: &str) -> Option<String> {
        ACTIONS
            .iter()
            .find(|a| a.id == id)
            .and_then(|a| a.default)
            .map(Chord::label)
    }

    pub(super) fn shortcut_label(binding: &stoat_link::preferences::Binding) -> Option<String> {
        Some(
            Chord {
                key: Key::from_name(&binding.key)?,
                modifiers: binding.modifiers,
            }
            .label(),
        )
    }

    pub(super) fn shortcut_set(&self) -> stoat_link::preferences::Shortcuts {
        let bindings = self
            .bindings
            .iter()
            .map(|(id, chord)| {
                (
                    id.clone(),
                    chord.map(|c| stoat_link::preferences::Binding {
                        key: c.key.name().to_string(),
                        modifiers: c.modifiers,
                    }),
                )
            })
            .collect();
        [(std::env::consts::OS.to_string(), bindings)].into()
    }

    pub(super) fn import_shortcuts(
        &mut self,
        sets: &stoat_link::preferences::Shortcuts,
    ) -> Result<(), ()> {
        let Some(bindings) = sets.get(std::env::consts::OS) else {
            return Ok(());
        };
        let mut next = self.clone();
        next.bindings.clear();
        for (id, value) in bindings {
            if !retired(id) && !ACTIONS.iter().any(|a| a.id == id) {
                return Err(());
            }
            let chord = if let Some(b) = value {
                let chord = Chord {
                    modifiers: b.modifiers,
                    key: Key::from_name(&b.key).ok_or(())?,
                };
                if !chord.valid() || (!cfg!(target_os = "macos") && chord.modifiers & 8 != 0) {
                    return Err(());
                }
                Some(chord)
            } else {
                None
            };
            next.bindings.insert(id.clone(), chord);
        }
        let mut used = Vec::new();
        for key in ACTIONS.iter().filter_map(|a| next.binding(a)) {
            if used.contains(&key) || self.launch_owner(key).is_some() {
                return Err(());
            }
            used.push(key);
        }
        self.bindings = next.bindings;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_english_filter_keeps_focus_until_recording() {
        let ctx = Context::default();
        let mut s = Settings {
            language: super::super::Language::English,
            ..Default::default()
        };
        let mut ui_state = SettingsUi::default();
        // A 760–960 point window still leaves at least 488 points for the form.
        let mut render = |events| {
            let input = egui::RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(488., 600.))),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        show(ui, &mut s, &mut ui_state, &[], true);
                        assert!(ui.min_rect().width() <= 488.);
                    });
            });
        };
        let click = |x, y| {
            let pos = egui::pos2(x, y);
            let button = |pressed| Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            vec![Event::PointerMoved(pos), button(true), button(false)]
        };
        render(vec![]);
        render(click(120., 20.));
        render(vec![Event::Text("split down".into())]);
        render(vec![]);
        render(click(405., 80.));
        assert_eq!(ui_state.query, "split down");
        assert!(matches!(ui_state.recording,Some(Target::Global(a)) if a.id=="down"));
    }

    #[test]
    fn terminal_key_can_be_cancelled_without_forwarding_escape() {
        let ctx = Context::default();
        ctx.begin_pass(egui::RawInput {
            events: vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        });
        assert!(forward_one(&ctx));
        assert!(!ctx.input(|i| i.key_pressed(Key::Escape)));
        assert!(!forward_one(&ctx));
        let _ = ctx.end_pass();
    }

    #[test]
    fn split_bindings_do_not_shadow_each_other_or_send_keys_to_terminal() {
        let ctx = Context::default();
        let s = Settings::default();
        let events = [
            (Modifiers::COMMAND, "right"),
            (Modifiers::COMMAND | Modifiers::SHIFT, "down"),
        ];
        for (modifiers, action) in events {
            let input = egui::RawInput {
                events: vec![Event::Key {
                    key: Key::D,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            };
            ctx.begin_pass(input);
            assert_eq!(s.action(&ctx), Some(action));
            assert_eq!(s.action(&ctx), None);
            let _ = ctx.end_pass();
            ctx.begin_pass(egui::RawInput {
                events: vec![Event::Key {
                    key: Key::D,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            });
            let _ = ctx.end_pass();
        }
    }

    #[test]
    fn replacement_and_reset_persist_without_duplicate_dispatch() {
        let mut s = Settings::default();
        let key = Chord {
            modifiers: CMD,
            key: Key::K,
        };
        let original = s.lookup(key).unwrap();
        assert_eq!(original.id, "search");
        let target = ACTIONS.iter().find(|a| a.id == "codex").unwrap();
        let old_hint = s.key(target.id);
        let mut editor = SettingsUi::default();
        change(&mut s, &mut editor, target, Some(key));
        let Some(Dialog::Replace(conflict)) = editor.dialog else {
            panic!("conflict was not detected")
        };
        assert_eq!(s.lookup(key).unwrap().id, original.id);
        s.set_binding(conflict.previous, None);
        s.set_binding(conflict.action, Some(conflict.key));
        let mut saved: Settings = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(saved.lookup(key).unwrap().id, target.id);
        assert!(saved.key(original.id).is_empty());
        assert_eq!(saved.key(target.id), key.label());
        saved.set_binding(target, target.default);
        saved.set_binding(original, original.default);
        assert_eq!(saved.key(target.id), old_hint);
        assert!(saved.bindings.is_empty());
    }
}
