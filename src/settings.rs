//! Desktop preferences. Only `Settings` belongs to the saved workspace.
//! Dialogs, the search query and partially recorded shortcuts stay local to this view.
use crate::controls;
mod about;
mod agents;
pub(crate) use agents::Program;
mod hosts;
mod keys;
mod licenses;
mod mobile;
pub(crate) use mobile::RelayForm;
mod pages;
mod reset;
mod sync;
pub(crate) use keys::Chord;
pub use keys::dispatch;

use crate::spacing as sp;
use crate::{
    app::{App, Kind},
    visual::{icon, motion, palette},
};
use controls::*;
use egui::{
    Align2, Context, FocusDirection, Id, Key, Popup, Rect, ScrollArea, Ui, UiBuilder, pos2, vec2,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::LazyLock};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Host {
    pub id: u64,
    pub name: String,
    pub address: String,
    pub port: u16,
    pub agent: Option<Kind>,
}

impl Host {
    pub fn label<'a>(&'a self, settings: &Settings) -> &'a str {
        if self.id == 0 {
            settings.t("本机", "Local")
        } else {
            &self.name
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
enum Language {
    #[default]
    System,
    Chinese,
    English,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Block,
    Bar,
    Underline,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    language: Language,
    theme: Appearance,
    pub hosts: Vec<Host>,
    pub restore: bool,
    pub auto_focus_input: bool,
    pub send_with_command: bool,
    pub start_terminal: bool,
    #[serde(skip_serializing_if = "agents::Launcher::is_default")]
    launcher: agents::Launcher,
    pub chat_size: f32,
    pub terminal_size: f32,
    pub line_height: f32,
    pub ligatures: bool,
    pub cursor: Cursor,
    // Save overrides so new versions can extend the default key map.
    bindings: BTreeMap<String, Option<keys::Chord>>,
    // Never included in Settings::portable(). The baseline belongs to this
    // workspace and is usable only after restoring the same signed-in account.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "sync::read_record"
    )]
    sync_record: Option<stoat_link::sync::Record>,
}

static DEFAULTS: LazyLock<Settings> = LazyLock::new(Settings::default);

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::System,
            theme: Appearance::System,
            hosts: vec![Host {
                id: 0,
                name: "Local".into(),
                address: String::new(),
                port: 22,
                agent: None,
            }],
            restore: true,
            auto_focus_input: true,
            send_with_command: false,
            start_terminal: false,
            launcher: agents::Launcher::default(),
            chat_size: Self::DEFAULT_CHAT_SIZE,
            terminal_size: Self::DEFAULT_TERMINAL_SIZE,
            line_height: 1.5,
            ligatures: false,
            cursor: Cursor::Block,
            bindings: BTreeMap::new(),
            sync_record: None,
        }
    }
}

impl Settings {
    const DEFAULT_CHAT_SIZE: f32 = 16.;
    const DEFAULT_TERMINAL_SIZE: f32 = 14.;
    pub fn zh(&self) -> bool {
        static SYSTEM_ZH: LazyLock<bool> = LazyLock::new(|| {
            sys_locale::get_locale().is_some_and(|locale| {
                locale
                    .split(['-', '_'])
                    .next()
                    .is_some_and(|lang| lang.eq_ignore_ascii_case("zh"))
            })
        });
        match self.language {
            Language::System => *SYSTEM_ZH,
            Language::Chinese => true,
            Language::English => false,
        }
    }

    pub fn t<'a>(&self, zh: &'a str, en: &'a str) -> &'a str {
        if self.zh() { zh } else { en }
    }

    pub fn apply_theme(&self, ctx: &Context) {
        let key = egui::Id::new("native-window-theme");
        if ctx.cumulative_frame_nr() == 0
            || ctx.data(|d| d.get_temp::<Appearance>(key)) != Some(self.theme)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(match self.theme {
                Appearance::System => egui::SystemTheme::SystemDefault,
                Appearance::Light => egui::SystemTheme::Light,
                Appearance::Dark => egui::SystemTheme::Dark,
            }));
            ctx.data_mut(|d| d.insert_temp(key, self.theme));
        }
        ctx.set_theme(match self.theme {
            Appearance::System => egui::ThemePreference::System,
            Appearance::Light => egui::ThemePreference::Light,
            Appearance::Dark => egui::ThemePreference::Dark,
        });
    }
}

// Render common terminal operators in a single glyph without altering the
// underlying stream or its cell count. The caller advances by the second value.
pub fn ligature(s: &str) -> Option<(char, usize)> {
    Some(match s.as_bytes() {
        [b'<', b'=', b'>', ..] => ('⇔', 3),
        [b'<', b'-', b'>', ..] => ('↔', 3),
        [b'=', b'>', ..] => ('⇒', 2),
        [b'-', b'>', ..] => ('→', 2),
        [b'<', b'-', ..] => ('←', 2),
        [b'<', b'=', ..] => ('≤', 2),
        [b'>', b'=', ..] => ('≥', 2),
        [b'!', b'=', ..] => ('≠', 2),
        [b'.', b'.', b'.', ..] => ('…', 3),
        _ => return None,
    })
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
enum Section {
    #[default]
    General,
    Appearance,
    Agents,
    Terminal,
    Shortcuts,
    Hosts,
    Mobile,
    Account,
    About,
}

impl Section {
    const ALL: [Self; 9] = [
        Self::General,
        Self::Appearance,
        Self::Agents,
        Self::Terminal,
        Self::Shortcuts,
        Self::Hosts,
        Self::Mobile,
        Self::Account,
        Self::About,
    ];

    fn info(self, s: &Settings) -> (&'static str, &'static str) {
        match self {
            Self::General => ("sliders", s.t("通用", "General")),
            Self::Appearance => ("palette", s.t("外观", "Appearance")),
            Self::Agents => ("bot", s.t("智能体", "Agents")),
            Self::Terminal => ("terminal", s.t("终端", "Terminal")),
            Self::Shortcuts => ("keyboard", s.t("快捷键", "Shortcuts")),
            Self::Hosts => ("server", s.t("远程主机", "Remote hosts")),
            Self::Mobile => ("smartphone", s.t("手机连接", "Mobile access")),
            Self::Account => ("shield-check", s.t("账号与同步", "Account & sync")),
            Self::About => ("info", s.t("关于", "About")),
        }
    }
}

#[derive(Default)]
pub struct SettingsUi {
    section: Section,
    return_focus: Option<(Section, Id)>,
    query: String,
    recording: Option<keys::Target>,
    reveal_launch_keys: bool,
    key_error: Option<String>,
    shortcut_scroll: f32,
    agent_drag: Option<agents::Drag>,
    dialog: Option<Dialog>,
    open_when_connected: Option<u64>,
    terminal_key: Option<(u64, f64)>,
    relay: Option<mobile::Mode>,
    manage_devices: bool,
    sync: sync::SyncUi,
}

enum Dialog {
    Host(hosts::Form),
    ImportHosts(hosts::ImportHosts),
    Remove(u64),
    Reset(Section),
    Licenses(licenses::Reader),
    Replace(keys::Change),
    Mobile(mobile::Dialog),
}

impl SettingsUi {
    pub fn for_workspace(path: &std::path::Path, local: &Settings) -> Self {
        let mut settings = Self::default();
        settings.sync.init(path, local);
        settings
    }
    pub fn poll_account(
        &mut self,
        ctx: &Context,
        local: &mut Settings,
        settings_open: bool,
        writable: bool,
    ) -> Option<u64> {
        let foreground = ctx.input(|i| {
            i.focused && !i.viewport().minimized.unwrap_or(false) && !i.viewport().close_requested()
        });
        self.sync.poll(
            ctx,
            local,
            settings_open.then_some(self.section),
            foreground && self.dialog.is_none() && self.recording.is_none(),
            writable,
        );
        self.sync.engine.pending_checkpoint().map(|(id, _)| id)
    }
    pub fn finish_checkpoint(&mut self, ticket: u64, saved: bool) {
        self.sync.engine.finish_checkpoint(ticket, saved);
    }
    pub fn writing_account(&self) -> bool {
        self.sync.writing_account()
    }
    pub fn open_account(&mut self) {
        self.open();
        self.section = Section::Account;
    }

    // Use real widget focus so tabbing or clicking a control immediately
    // gives arrow keys back to the editor, dropdown or shortcut recorder.
    fn navigate(&mut self, ui: &Ui, settings: &Settings, compact: bool) -> bool {
        let ctx = ui.ctx();
        if self.recording.is_some() || self.dialog.is_some() || Popup::is_any_open(ctx) {
            return false;
        }
        let section_id = |section| {
            if compact {
                ui.make_persistent_id("section-menu")
            } else {
                ui.make_persistent_id(("section", section))
            }
        };
        let focus = ctx.memory(|m| m.focused());
        let index = Section::ALL.iter().position(|&section| {
            (!compact || section == self.section) && focus == Some(section_id(section))
        });
        let action = settings.focus_action(ctx);
        if action == Some("focusEditor") || (action == Some("focusSwitch") && index.is_some()) {
            return true;
        }
        if matches!(action, Some("focusSwitch" | "focusTree")) {
            if index.is_none() {
                self.return_focus = focus.map(|id| (self.section, id));
            }
        } else {
            let Some(index) = index else { return false };
            let key = ctx.input_mut(|i| {
                if !i.modifiers.is_none() {
                    return None;
                }
                [
                    Key::ArrowUp,
                    Key::ArrowDown,
                    Key::ArrowRight,
                    Key::Home,
                    Key::End,
                ]
                .into_iter()
                .find(|&k| i.consume_key(egui::Modifiers::NONE, k))
            });
            let count = Section::ALL.len();
            let next = match key {
                Some(Key::ArrowUp) => (index + count - 1) % count,
                Some(Key::ArrowDown) => (index + 1) % count,
                Some(Key::Home) => 0,
                Some(Key::End) => count - 1,
                Some(Key::ArrowRight) => {
                    self.section = Section::ALL[index];
                    return true;
                }
                _ => return false,
            };
            self.section = Section::ALL[next];
        }
        ctx.memory_mut(|m| {
            m.move_focus(FocusDirection::None);
            m.request_focus(section_id(self.section));
        });
        ctx.request_repaint();
        false
    }

    fn focus_body(&mut self, ctx: &Context) {
        let previous = self.return_focus.take().filter(|&(section, id)| {
            section == self.section
                && ctx.read_response(id).is_some_and(|r| {
                    r.enabled()
                        && r.rect.center().y
                            >= ctx.content_rect().top() + header_top(ctx) + HEADER_HEIGHT
                })
        });
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
            if let Some((_, id)) = previous {
                m.move_focus(FocusDirection::None);
                m.request_focus(id);
            } else {
                // Invoked after the navigation and before the section is drawn.
                m.move_focus(FocusDirection::Next);
            }
        });
        ctx.request_repaint();
    }

    pub fn open_shortcuts(&mut self) {
        *self = Self {
            sync: std::mem::take(&mut self.sync),
            section: Section::Shortcuts,
            ..Self::default()
        };
    }

    pub fn open(&mut self) {
        *self = Self {
            sync: std::mem::take(&mut self.sync),
            ..Self::default()
        };
    }
    pub fn cancel_terminal_key(&mut self) {
        self.terminal_key = None;
    }

    pub fn open_hosts(&mut self) {
        *self = Self {
            sync: std::mem::take(&mut self.sync),
            section: Section::Hosts,
            ..Self::default()
        };
    }

    pub fn open_mobile(&mut self) {
        *self = Self {
            sync: std::mem::take(&mut self.sync),
            section: Section::Mobile,
            ..Self::default()
        };
    }
}

fn header_top(ctx: &Context) -> f32 {
    sp::SECTION_GAP.max(crate::workspace::native_row_height(ctx))
}

const HEADER_HEIGHT: f32 = sp::SETTINGS_HEADER;

fn back_button(ui: &Ui, s: &Settings, back: Rect) -> bool {
    let p = palette(ui.ctx());
    let title = s.t("返回", "Back");
    let response = hit(ui, back, "settings-back", title);
    let hover = crate::visual::hover(&response);
    ui.painter()
        .rect_filled(back, sp::RADIUS, p.hover.gamma_multiply(hover));
    let color = p.muted.lerp_to_gamma(p.ink, hover);
    icon(
        ui.painter(),
        back.left_center() + vec2(sp::ROW_INSET + sp::TREE_ICON / 2., 0.),
        "chevron-left",
        sp::TREE_ICON,
        color,
    );
    text(
        ui,
        back.left_center() + vec2(sp::ROW_INSET + sp::TREE_ICON + sp::ITEM_GAP, 0.),
        Align2::LEFT_CENTER,
        title,
        14.,
        color,
    );
    response.clicked()
}

fn sidebar(ui: &mut Ui, app: &mut App, rect: Rect) -> (bool, bool) {
    let s = &app.state.settings;
    let p = palette(ui.ctx());
    let top = header_top(ui.ctx());
    let columns = crate::workspace::SidebarColumns::new(rect);
    let rect = columns.rows;
    let back_row = columns.row(rect.top() + top, HEADER_HEIGHT);
    let back = back_button(ui, s, back_row);
    let mut nav = ui.new_child(UiBuilder::new().id_salt("settings-sidebar").max_rect(
        Rect::from_min_max(
            rect.min + vec2(0., top + HEADER_HEIGHT + sp::SETTINGS_GAP),
            rect.max,
        ),
    ));
    let focus_body = ScrollArea::vertical()
        .id_salt("settings-rail")
        .auto_shrink([false, false])
        .show(&mut nav, |ui| {
            let focus_body = app.settings_ui.navigate(ui, s, false);
            let highlight = ui.painter().add(egui::Shape::Noop);
            let mut rows = Vec::with_capacity(Section::ALL.len());
            ui.spacing_mut().item_spacing.y = 0.;
            let (preferences, rest) = Section::ALL.split_at(5);
            let (connections, application) = rest.split_at(2);
            for (title, sections) in [
                (s.t("偏好设置", "Preferences"), preferences),
                (s.t("连接", "Connections"), connections),
                (s.t("应用", "Application"), application),
            ] {
                let h = row_rect(ui, 20.);
                text(
                    ui,
                    h.left_center() + vec2(sp::ROW_INSET, 0.),
                    Align2::LEFT_CENTER,
                    title,
                    12.,
                    p.muted,
                );
                ui.add_space(sp::CONTROL_GAP);
                for &section in sections {
                    let (glyph, title) = section.info(s);
                    let row = row_rect(ui, sp::ROW);
                    let resp = hit(ui, row, ("section", section), title);
                    if resp.clicked() {
                        resp.request_focus();
                        app.settings_ui.section = section;
                        app.settings_ui.recording = None;
                        ui.ctx().request_repaint();
                    }
                    rows.push((section, glyph, title, resp));
                    ui.add_space(sp::LIST_ROW_GAP);
                }
                ui.add_space(sp::SETTINGS_GAP - sp::LIST_ROW_GAP);
            }
            // Resolve the click before painting either row, in either direction.
            for (section, glyph, title, resp) in rows {
                let row = resp.rect;
                let active = app.settings_ui.section == section;
                let amount = crate::visual::fade(ui.ctx(), resp.id, ui.rect_contains_pointer(row));
                let weight = crate::visual::fade(ui.ctx(), resp.id.with("selected"), active);
                if active {
                    crate::visual::selection_background(
                        ui,
                        highlight,
                        resp.id,
                        row,
                        p.surface,
                        crate::visual::SelectionMotion::Slide,
                    );
                } else {
                    ui.painter()
                        .rect_filled(row, sp::RADIUS, p.hover.gamma_multiply(amount));
                    if resp.has_focus() {
                        ui.painter().rect_stroke(
                            row,
                            sp::RADIUS,
                            (1., p.focus),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
                icon(
                    ui.painter(),
                    pos2(columns.icon, row.center().y),
                    glyph,
                    sp::TREE_ICON,
                    p.muted.lerp_to_gamma(p.ink, weight),
                );
                text(
                    ui,
                    pos2(columns.text(), row.center().y),
                    Align2::LEFT_CENTER,
                    title,
                    14.,
                    p.muted.lerp_to_gamma(p.ink, weight),
                );
                if section == Section::Account && !active && app.settings_ui.sync.needs_review() {
                    ui.painter().circle_filled(
                        row.right_center() - vec2(sp::ROW_INSET, 0.),
                        3.5,
                        p.accent,
                    );
                    resp.on_hover_text(s.t("有同步变更待确认", "Review your sync changes"));
                }
            }
            focus_body
        })
        .inner;
    (back, focus_body)
}

pub fn show(ui: &mut Ui, app: &mut App, offset: egui::Vec2) {
    let ctx = ui.ctx().clone();
    let p = palette(&ctx);
    if app.settings_ui.recording.is_some() {
        keys::capture(app, &ctx);
    } else if app.settings_ui.dialog.is_none()
        && !Popup::is_any_open(&ctx)
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
    {
        if app.settings_ui.agent_drag.take().is_some()
            || cancel_number_edit(&ctx)
            || (app.settings_ui.section == Section::Account && app.settings_ui.sync.dismiss())
        {
            ctx.request_repaint();
        } else {
            app.close_settings();
            return;
        }
    }
    let rect = ui.available_rect_before_wrap();
    let width = match rect.width() {
        w if w > 1160. => sp::RAIL,
        w if w > 960. => sp::RAIL_COMPACT,
        w if w > 760. => sp::RAIL_NARROW,
        _ => 0.,
    };
    let controls = crate::workspace::window_controls(ui);
    crate::workspace::drag_title(
        ui,
        Rect::from_min_max(
            rect.min + vec2(controls, 0.),
            pos2(rect.right(), rect.top() + header_top(&ctx)),
        ),
    );
    let mut close = false;
    let mut focus_body = false;
    let previous = app.settings_ui.section;
    if width > 0. {
        let nav = Rect::from_min_max(
            rect.min,
            pos2(rect.left() + width, rect.bottom() - sp::RAIL_INSET),
        );
        (close, focus_body) = sidebar(ui, app, nav);
    }
    let body = crate::workspace::content_frame(rect, width, if width > 0. { 1. } else { 0. })
        .translate(offset);
    ui.painter().rect_filled(body, sp::PANE_RADIUS, p.canvas);
    let inner_width = (body.width()
        - if width == 0. {
            2. * sp::BLOCK_GAP
        } else {
            2. * sp::SECTION_GAP
        })
    .min(sp::SETTINGS_WIDTH);
    let inner = Rect::from_center_size(body.center(), vec2(inner_width, body.height()));
    let mut content = ui.new_child(UiBuilder::new().max_rect(inner));
    content.set_clip_rect(body.intersect(ui.clip_rect()));
    content.spacing_mut().item_spacing.y = 0.;
    // The body already owns the window inset. Keep its heading level with Back.
    content.add_space(header_top(&ctx) - sp::WINDOW_INSET);
    let header = row_rect(&mut content, HEADER_HEIGHT);
    let (_, title) = app.settings_ui.section.info(&app.state.settings);
    if width == 0. {
        let mut menu = right_box(header, 180.);
        if previous.can_reset() {
            menu = menu.translate(vec2(-sp::HIT - sp::CONTROL_GAP, 0.));
        }
        let back_width =
            (menu.left() - sp::CONTROL_GAP - header.left()).min(sp::RAIL - 2. * sp::RAIL_INSET);
        let back = Rect::from_min_size(header.min, vec2(back_width, header.height()));
        close = back_button(&content, &app.state.settings, back);
        focus_body = app
            .settings_ui
            .navigate(&content, &app.state.settings, true);
        let options = Section::ALL.map(|k| (k, k.info(&app.state.settings).1));
        choose(
            &mut content,
            menu,
            "section-menu",
            &mut app.settings_ui.section,
            &options,
        );
        if previous != app.settings_ui.section {
            app.settings_ui.recording = None;
        }
    }
    if close {
        app.settings_ui.recording = None;
        app.close_settings();
        return;
    }
    let section = app.settings_ui.section;
    if section != Section::Agents || app.settings_ui.dialog.is_some() {
        app.settings_ui.agent_drag = None;
    }
    if section != Section::Hosts {
        app.settings_ui.open_when_connected = None;
    } else if let Some(id) = app.settings_ui.open_when_connected
        && app.online(id)
        && app.settings_ui.dialog.is_none()
    {
        app.settings_ui.open_when_connected = None;
        app.open_space(id);
        return;
    }
    let opacity = motion::content_opacity(ui, "settings-section", section);
    if width > 0. || section == previous {
        reset::button(&content, header, app, section, width == 0.);
    }
    if width > 0. {
        content.multiply_opacity(opacity);
        content.painter().text(
            header.left_center(),
            Align2::LEFT_CENTER,
            title,
            egui::FontId::new(22., egui::FontFamily::Name("Strong".into())),
            p.ink,
        );
    }
    let mut scroll = ScrollArea::vertical()
        .id_salt(("settings", section))
        .scroll_source(egui::scroll_area::ScrollSource {
            drag: false,
            ..Default::default()
        })
        .auto_shrink([false, false]);
    // A captured shortcut may also be a platform scrolling command. Preserve
    // the edited row under the conflict dialog, including when it is cancelled.
    let lock = section == Section::Shortcuts
        && (app.settings_ui.recording.is_some() || app.settings_ui.dialog.is_some());
    if lock {
        scroll = scroll
            .vertical_scroll_offset(app.settings_ui.shortcut_scroll)
            .scroll_source(egui::scroll_area::ScrollSource::NONE);
    }
    // Keep the reading column centered, but let the entire pane own the wheel
    // and the scrollbar. The sidebar takes priority only when it can scroll.
    let viewport = Rect::from_min_max(pos2(body.left(), header.bottom()), body.max);
    let mut pane = ui.new_child(UiBuilder::new().max_rect(viewport));
    pane.set_clip_rect(ui.clip_rect().intersect(viewport));
    let forward = !lock
        && app.settings_ui.dialog.is_none()
        && !Popup::is_any_open(&ctx)
        && ui.rect_contains_pointer(rect)
        && !ui.rect_contains_pointer(viewport);
    let output = scroll.show(&mut pane, |outer| {
        if forward {
            let delta = outer.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            if delta != 0. {
                outer.scroll_with_delta_animation(
                    vec2(0., delta),
                    egui::style::ScrollAnimation::none(),
                );
            }
        }
        // Align with the fixed header. The page gutter already fits the scrollbar.
        let edge = inner.left() - viewport.left();
        let area = Rect::from_min_size(outer.cursor().min + vec2(edge, 0.), vec2(inner_width, 0.));
        outer.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            ui.multiply_opacity(opacity);
            ui.set_width(inner_width);
            ui.spacing_mut().item_spacing.y = 0.;
            ui.add_space(sp::SETTINGS_GAP);
            if focus_body {
                app.settings_ui.focus_body(ui.ctx());
            }
            match section {
                Section::General => pages::general(ui, &mut app.state.settings),
                Section::Account => app.settings_ui.sync.show(ui, &mut app.state.settings),
                Section::Appearance => pages::appearance(ui, &mut app.state.settings),
                Section::Agents => agents::show(ui, app),
                Section::Terminal => pages::terminal(ui, &mut app.state.settings),
                Section::Shortcuts => {
                    let project = app.state.current_project();
                    let host = app
                        .state
                        .projects()
                        .find(|p| Some(p.id) == project)
                        .map_or(0, |p| p.host);
                    let choices = app.state.settings.chat_choices(app.agents(host), host == 0);
                    keys::show(
                        ui,
                        &mut app.state.settings,
                        &mut app.settings_ui,
                        &choices,
                        host == 0,
                    );
                }
                Section::Hosts => hosts::show(ui, app),
                Section::Mobile => mobile::show(ui, app),
                Section::About => about::show(ui, app),
            }
            ui.add_space(2. * sp::SETTINGS_GAP);
        });
    });
    if let Some(message) = app.settings_ui.key_error.take() {
        app.notice(message);
    }
    if section == Section::Shortcuts && !lock && app.settings_ui.recording.is_none() {
        app.settings_ui.shortcut_scroll = output.state.offset.y;
    }
    if let Some(mut dialog) = app.settings_ui.dialog.take() {
        let done = match &mut dialog {
            Dialog::Host(form) => hosts::edit(&ctx, app, form),
            Dialog::ImportHosts(selection) => hosts::import_dialog(&ctx, app, selection),
            Dialog::Remove(id) => hosts::remove(&ctx, app, *id),
            Dialog::Licenses(reader) => reader.show(&ctx, &app.state.settings),
            Dialog::Reset(section) => reset::confirm(&ctx, app, *section),
            Dialog::Replace(change) => keys::confirm(&ctx, app, change),
            Dialog::Mobile(d) => mobile::dialog(&ctx, app, d),
        };
        if !done && app.settings_ui.dialog.is_none() {
            app.settings_ui.dialog = Some(dialog);
        }
    }
}
