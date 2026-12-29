//! Desktop application controller. Layout and workspace state carry no egui IDs.
mod backend;
mod close;
mod model;
mod storage;
mod sync;

use crate::{
    conversation::{self, ConversationUi},
    layout::{Axis, Layout},
    settings::{self, Host, SettingsUi},
    visual,
    workspace::{self, WorkspaceUi},
};
use backend::{Backend, Event, Input, Launch, Request};
use egui::{Context, Id, Modal};
pub use model::{Kind, Pane, State, Status};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use storage::Storage;

pub struct App {
    pub state: State,
    pub settings_open: bool,
    pub settings_ui: SettingsUi,
    pub phone: crate::phone::Phone,
    pub workspace_ui: WorkspaceUi,
    pub conversation_ui: ConversationUi,
    pub configuring: HashSet<u64>,
    preserving: HashMap<u64, String>,
    pub focus: Option<u64>,
    storage: Storage,
    next_save: Instant,
    backend: Backend,
    connected: HashSet<u64>,
    available: HashMap<u64, Vec<Kind>>,
    attaching: HashSet<u64>,
    attached: HashSet<u64>,
    retry: HashMap<u64, Instant>,
    sizes: HashMap<u64, (u16, u16)>,
    last_focus: Option<u64>,
    visible: Vec<u64>,
    close_pending: Option<(u64, bool)>,
    recovering: bool,
    notification: Option<(String, Instant)>,
    offline: Option<String>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::from_context(&cc.egui_ctx)
    }
    fn from_context(ctx: &Context) -> Self {
        let (storage, mut state, warning) = Storage::load();
        state.settings.apply_theme(ctx);
        visual::install(ctx);
        if !state.settings.restore {
            state.active = None;
            state.zoom = None;
        }
        let focus = state.auto_focus_target();
        Self {
            state,
            storage,
            configuring: HashSet::new(),
            preserving: HashMap::new(),
            focus,
            settings_open: false,
            settings_ui: SettingsUi::default(),
            phone: crate::phone::Phone::new(ctx.clone()),
            workspace_ui: WorkspaceUi::default(),
            conversation_ui: ConversationUi::default(),
            backend: Backend::start(ctx.clone()),
            connected: HashSet::new(),
            available: HashMap::new(),
            attaching: HashSet::new(),
            attached: HashSet::new(),
            sizes: HashMap::new(),
            last_focus: None,
            visible: vec![],
            retry: HashMap::new(),
            close_pending: None,
            recovering: false,
            notification: warning.map(|msg| (msg, Instant::now() + Duration::from_secs(10))),
            offline: None,
            next_save: Instant::now() + Duration::from_secs(1),
        }
    }
    pub fn notice(&mut self, message: impl Into<String>) {
        self.notification = Some((message.into(), Instant::now() + Duration::from_secs(6)));
    }
    pub fn blocked(&self) -> bool {
        self.workspace_ui.blocked()
            || conversation::paste_pending(&self.conversation_ui)
            || self.settings_open
            || self.close_pending.is_some()
            || self.recovering
    }
    pub fn layout(&self) -> Option<Layout> {
        let id = self.state.active?;
        if self.state.zoom == Some(id) {
            return Some(Layout::Pane(id));
        }
        self.state.layout(id).cloned()
    }
    pub fn activate(&mut self, id: u64) {
        if let Some(p) = self.state.panes.get_mut(&id) {
            if matches!(p.status, Status::Done | Status::Error) {
                p.read = true;
            }
            if self.state.zoom != Some(id) {
                self.state.zoom = None;
            }
            self.state.active = Some(id);
            self.workspace_ui.close_tree();
            self.focus = self.state.auto_focus_target();
        }
    }
    pub fn toggle_zoom(&mut self, id: u64) {
        let enabled = self.state.zoom != Some(id)
            && self
                .state
                .layout(id)
                .is_some_and(|l| matches!(l, Layout::Split { .. }));
        self.activate(id);
        self.state.zoom = enabled.then_some(id);
    }
    pub fn configure(&mut self, id: u64, model: String, effort: String) {
        if let Some(p) = self.state.panes.get(&id)
            && self.configuring.insert(id)
        {
            self.backend
                .request(Request::Configure(id, self.target(p), model, effort));
        }
    }
    pub fn retry_resume(&self, id: u64) {
        if let Some(p) = self.state.panes.get(&id)
            && p.kind == Kind::Codex
            && p.host == 0
            && !p.shell
            && !self.configuring.contains(&id)
        {
            self.backend.request(Request::RetryResume(self.target(p)));
        }
    }
    pub fn toggle_view(&mut self, id: u64) {
        if let Some(p) = self.state.panes.get_mut(&id)
            && p.kind != Kind::Terminal
        {
            p.cli = !p.cli;
            p.mirror.pending = !p.cli && !p.shell && p.recipient.is_none();
            if !p.cli {
                self.backend.request(Request::Refresh);
                conversation::begin_handoff(&mut self.conversation_ui, id);
            }
            self.activate(id);
        }
    }
    pub fn rename(&mut self, id: u64, title: String) {
        let title = title.trim();
        if title.is_empty() || title.len() > 256 || title.contains(char::is_control) {
            self.notice(
                self.state
                    .settings
                    .t("请输入有效的名称。", "Enter a valid name."),
            );
            return;
        }
        if let Some(p) = self.state.panes.get(&id) {
            let target = self.target(p);
            if self.online(p.host) {
                self.backend
                    .request(Request::Rename(target, title.to_owned()));
            }
            let p = self.state.panes.get_mut(&id).unwrap();
            p.title = title.to_owned();
            p.renamed = true;
        } else if let Some(s) = self.state.spaces.iter_mut().find(|s| s.id == id) {
            s.name = title.to_owned();
            s.name_locked = true;
        }
    }
    pub fn set_ratio(&mut self, id: u64, value: Option<f32>) {
        for space in &mut self.state.spaces {
            if space.tabs.iter_mut().any(|l| l.set_ratio(id, value)) {
                break;
            }
        }
    }
    fn target(&self, p: &Pane) -> backend::Target {
        backend::Target {
            address: p.address.clone(),
            created_ms: p.created_ms,
            shell: p.shell,
            codex_thread: p.codex_thread.clone(),
            kind: p.kind,
            remote: machine(p.host)
                .and_then(|name| self.host(p.host).map(|h| (name, ssh_target(h)))),
        }
    }
    pub fn close(&mut self, id: u64) {
        let Some(p) = self.state.panes.get(&id) else {
            return;
        };
        if !p.draft.trim().is_empty() {
            self.close_pending = Some((id, false));
        } else {
            // Check the live process at close time, not a cached UI status.
            self.close_terminal(id, self.state.settings.confirm);
        }
    }
    fn close_terminal(&mut self, id: u64, confirm: bool) {
        let Some(p) = self.state.panes.get(&id) else {
            return;
        };
        if self.online(p.host) {
            self.backend
                .request(Request::Close(id, self.target(p), confirm));
        } else {
            self.notice(
                self.state
                    .settings
                    .t("请先重连主机。", "Reconnect the host first."),
            );
        }
    }
    pub fn close_settings(&mut self) {
        self.settings_open = false;
        self.focus = self.state.auto_focus_target();
    }
    pub fn open_space(&mut self, host: u64) {
        self.close_settings();
        self.workspace_ui.open_space(host);
    }
    pub fn open(&mut self, host: u64, path: String, kind: Kind) {
        self.launch(
            host,
            path,
            kind,
            None,
            None,
            self.state.settings.start_terminal,
        );
    }
    pub fn new_tab(&mut self, space: u64, kind: Kind) {
        if let Some(s) = self.state.spaces.iter().find(|v| v.id == space) {
            let active = self
                .state
                .active
                .filter(|id| s.tabs.iter().any(|l| l.contains(*id)));
            let path = active
                .and_then(|id| self.state.panes.get(&id))
                .map(|p| p.cwd.clone())
                .unwrap_or_else(|| s.path.clone());
            self.launch(
                s.host,
                path,
                kind,
                Some(space),
                None,
                self.state.settings.start_terminal,
            );
        }
    }
    pub fn split(&mut self, id: u64, axis: Axis, kind: Kind) {
        let Some(p) = self.state.panes.get(&id) else {
            return;
        };
        let cli = if kind == p.kind {
            p.cli
        } else {
            self.state.settings.start_terminal
        };
        self.launch(p.host, p.cwd.clone(), kind, None, Some((id, axis)), cli);
    }
    fn launch(
        &mut self,
        host: u64,
        mut path: String,
        kind: Kind,
        space: Option<u64>,
        split: Option<(u64, Axis)>,
        cli: bool,
    ) {
        if !self.online(host) {
            self.reconnect(host);
            self.notice(
                self.state
                    .settings
                    .t("正在连接，请稍后重试。", "Connecting. Try again shortly."),
            );
            return;
        }
        if host == 0 {
            if path.is_empty() || path == "~" {
                path = model::home();
            } else if let Some(rest) = path.strip_prefix("~/") {
                path = std::path::PathBuf::from(model::home())
                    .join(rest)
                    .to_string_lossy()
                    .into_owned();
            }
        }
        let target = machine(host);
        self.backend.request(Request::Launch(Launch {
            host,
            target,
            path,
            kind,
            space,
            split,
            cli,
        }));
    }
    pub fn default_kind(&self, host: u64) -> Kind {
        let agents = self.agents(host);
        self.host(host)
            .and_then(|h| h.agent)
            .filter(|k| agents.contains(k))
            .or_else(|| agents.first().copied())
            .unwrap_or(Kind::Terminal)
    }
    fn quick_new(&mut self, kind: Option<Kind>) {
        let Some(p) = self
            .state
            .active
            .and_then(|id| self.state.panes.get(&id))
            .filter(|p| self.online(p.host))
        else {
            if let Some(k) = kind {
                self.workspace_ui.open_kind(0, k);
            } else {
                self.open_space(0);
            }
            return;
        };
        let host = p.host;
        let Some((s, _)) = self.state.locate(p.id) else {
            return;
        };
        if kind.is_none() && self.agents(host).is_empty() {
            self.open_space(host);
            return;
        }
        self.new_tab(
            self.state.spaces[s].id,
            kind.unwrap_or_else(|| self.default_kind(host)),
        );
    }
    pub fn write(&mut self, id: u64, bytes: Vec<u8>) {
        if self.attached.contains(&id) {
            self.backend.input(Input::Write(id, bytes));
        } else {
            self.notice(
                self.state
                    .settings
                    .t("终端连接尚未就绪。", "Terminal is not connected yet."),
            );
        }
    }
    pub fn resize(&mut self, id: u64, cols: u16, rows: u16) {
        if cols > 0
            && rows > 0
            && self.sizes.insert(id, (cols, rows)) != Some((cols, rows))
            && self.attached.contains(&id)
        {
            self.backend.input(Input::Resize(id, cols, rows));
        }
    }
    pub fn send(&mut self, id: u64, text: String) {
        let Some(p) = self.state.panes.get_mut(&id) else {
            return;
        };
        let recipient = p.recipient.take();
        p.mirror.pending = false;
        let expected_editor = if recipient.is_none() {
            p.mirror.original.clone()
        } else {
            None
        };
        let target = recipient.unwrap_or(id);
        let Some(p) = self
            .state
            .panes
            .get(&target)
            .filter(|p| self.online(p.host) && p.kind != Kind::Terminal)
        else {
            self.reject(
                id,
                recipient,
                text,
                self.state
                    .settings
                    .t("会话不可用。", "Conversation unavailable.")
                    .to_owned(),
            );
            return;
        };
        self.backend.request(Request::Send {
            source: id,
            recipient,
            target: self.target(p),
            expected_editor,
            text,
        });
    }
    fn reject(&mut self, id: u64, recipient: Option<u64>, text: String, error: String) {
        if let Some(p) = self.state.panes.get_mut(&id)
            && p.draft.is_empty()
            && (p.recipient.is_none() || p.recipient == recipient)
        {
            p.recipient = recipient;
            p.draft = text;
            self.notice(error);
            return;
        }
        self.state.unsent.push_back(model::Unsent {
            source: id,
            recipient,
            text,
            error,
        });
        self.recovering = true;
    }
    pub fn interrupt(&mut self, id: u64) {
        if let Some(p) = self.state.panes.get(&id) {
            self.backend.request(Request::Interrupt(self.target(p)));
        }
    }
    fn cycle(&mut self, action: &str) {
        let next = matches!(action, "next" | "nextPane" | "nextAgent");
        let Some(active) = self.state.active else {
            return;
        };
        let Some((s, t)) = self.state.locate(active) else {
            return;
        };
        let mut tabs: Vec<Vec<u64>> = match action {
            "next" | "prev" => self.state.spaces[s]
                .tabs
                .iter()
                .map(Layout::leaves)
                .collect(),
            "nextPane" => self.state.spaces[s].tabs[t]
                .leaves()
                .into_iter()
                .map(|id| vec![id])
                .collect(),
            _ => self
                .state
                .spaces
                .iter()
                .flat_map(|s| s.tabs.iter().flat_map(Layout::leaves))
                .map(|id| vec![id])
                .collect(),
        };
        let index = tabs
            .iter()
            .position(|v| v.contains(&active))
            .unwrap_or_default();
        tabs.rotate_left(index);
        if !next {
            tabs[1..].reverse();
        }
        for tab in &tabs[1..] {
            if let Some(id) = tab.iter().find(|id| {
                let p = &self.state.panes[id];
                !action.ends_with("Agent") || (p.kind != Kind::Terminal && self.online(p.host))
            }) {
                self.activate(*id);
                break;
            }
        }
    }
    pub fn action(&mut self, name: &str) {
        let active = self.state.active;
        match name {
            "settings" => {
                self.workspace_ui.close_tree();
                self.settings_open = true;
                self.settings_ui = SettingsUi::default();
            }
            "keyboard" | "shortcuts" => {
                self.workspace_ui.close_tree();
                self.settings_open = true;
                self.settings_ui.open_shortcuts();
            }
            "hosts" => {
                self.workspace_ui.close_tree();
                self.settings_open = true;
                self.settings_ui.open_hosts();
            }
            "mobile" => {
                self.workspace_ui.close_tree();
                self.settings_open = true;
                self.settings_ui.open_mobile();
            }
            "search" => self.workspace_ui.open_search(),
            "commands" => self.workspace_ui.open_commands(),
            "space" => self.open_space(
                active
                    .and_then(|id| self.state.panes.get(&id))
                    .map_or(0, |p| p.host),
            ),
            "toggle" => {
                self.workspace_ui.toggle_rail(&mut self.state.collapsed);
            }
            "new" => self.quick_new(None),
            "codex" | "claude" | "pi" | "terminal" => self.quick_new(Kind::parse(name)),
            "prev" | "next" | "prevAgent" | "nextAgent" | "nextPane" => self.cycle(name),
            "focusTree" | "focusSwitch" | "focusEditor" => {
                if name == "focusEditor"
                    || (name == "focusSwitch" && self.workspace_ui.tree_focused())
                {
                    self.workspace_ui.close_tree();
                    self.focus = active;
                } else {
                    self.workspace_ui.focus_tree();
                    self.focus = None;
                }
            }
            _ => {
                let Some(id) = active else { return };
                match name {
                    "right" | "down" => self.split(
                        id,
                        if name == "right" { Axis::X } else { Axis::Y },
                        self.state.panes[&id].kind,
                    ),
                    "zoom" => self.toggle_zoom(id),
                    "view" => self.toggle_view(id),
                    "close" => self.close(id),
                    "paneLeft" | "paneRight" | "paneUp" | "paneDown" => {
                        if self.workspace_ui.tree_focused() {
                            if name == "paneRight" {
                                self.action("focusEditor");
                            }
                            return;
                        }
                        let axis = if matches!(name, "paneLeft" | "paneRight") {
                            Axis::X
                        } else {
                            Axis::Y
                        };
                        if let Some(other) = self.state.layout(id).and_then(|l| {
                            l.neighbor(id, axis, matches!(name, "paneRight" | "paneDown"))
                        }) {
                            self.activate(other);
                        } else if name == "paneLeft" {
                            self.action("focusTree");
                        }
                    }
                    _ => (),
                }
            }
        }
    }
}
fn ssh_target(host: &Host) -> String {
    if host.port == 22 {
        host.address.clone()
    } else {
        format!("{}:{}", host.address, host.port)
    }
}
fn remote_matches(machine: &stoat_herdr::Machine, target: &str) -> bool {
    machine
        .target
        .strip_prefix("ssh://")
        .unwrap_or(&machine.target)
        == target
}
fn machine(id: u64) -> Option<String> {
    (id != 0).then(|| format!("stoat-{id}"))
}

impl App {
    fn overlays(&mut self, ctx: &Context) {
        let chinese = self.state.settings.zh();
        let t = |zh: &'static str, en: &'static str| if chinese { zh } else { en };
        if let Some(msg) = self.state.unsent.front() {
            if self.recovering {
                let mut restore = false;
                let mut discard = false;
                let mut later = false;
                let target = msg.recipient.unwrap_or(msg.source);
                let pane = self.state.panes.get(&target);
                let can_restore = pane.is_some()
                    && self.state.panes.get(&msg.source).is_some_and(|p| {
                        p.draft.is_empty()
                            && (p.recipient.is_none() || p.recipient == msg.recipient)
                    });
                let modal = Modal::new(Id::new("recover-unsent")).show(ctx, |ui| {
                    ui.set_width(380.);
                    ui.spacing_mut().item_spacing.y = crate::spacing::ITEM_GAP;
                    ui.heading(t("消息未发出", "Message not sent"));
                    if let Some(p) = pane {
                        let host = self
                            .host(p.host)
                            .map(|h| h.label(&self.state.settings))
                            .unwrap_or("");
                        ui.label(format!("{} · {}", host, p.title));
                    } else {
                        ui.label(t("原会话已关闭", "The original conversation is closed"));
                    }
                    ui.label(&msg.error);
                    egui::ScrollArea::vertical()
                        .max_height(140.)
                        .show(ui, |ui| {
                            ui.label(&msg.text);
                        });
                    if !can_restore {
                        ui.label(t(
                            "请先清空原会话的草稿或复制这条消息。",
                            "Clear the original draft first, or copy this message.",
                        ));
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(t("复制", "Copy")).clicked() {
                            ctx.copy_text(msg.text.clone());
                        }
                        later = ui.button(t("稍后处理", "Later")).clicked();
                        discard = ui.button(t("丢弃", "Discard")).clicked();
                        restore = ui
                            .add_enabled(
                                can_restore,
                                egui::Button::new(t("恢复草稿", "Restore draft")),
                            )
                            .clicked();
                    });
                });
                if restore || discard || later || modal.should_close() {
                    self.recovering = false;
                }
                if (restore || discard)
                    && let Some(message) = self.state.unsent.pop_front()
                    && restore
                    && let Some(p) = self.state.panes.get_mut(&message.source)
                {
                    p.draft = message.text;
                    p.recipient = message.recipient;
                    self.activate(message.source);
                }
            } else {
                egui::Area::new(Id::new("unsent"))
                    .anchor(egui::Align2::RIGHT_TOP, [-24., 64.])
                    .movable(false)
                    .order(egui::Order::Foreground)
                    .show(ctx, |ui| {
                        if ui
                            .button(format!(
                                "{} · {}",
                                t("未发送", "Unsent"),
                                self.state.unsent.len()
                            ))
                            .clicked()
                        {
                            self.recovering = true;
                        }
                    });
            }
        }
        if let Some((id, native_draft)) = self.close_pending
            && let Some(decision) = close::dialog(ctx, self, id, native_draft)
        {
            self.close_pending = None;
            self.focus = self.state.auto_focus_target();
            if decision {
                self.close_terminal(id, false);
            }
        }
        if self
            .notification
            .as_ref()
            .is_some_and(|(_, until)| Instant::now() >= *until)
        {
            self.notification = None;
        }
        if let Some((_, until)) = &self.notification {
            ctx.request_repaint_after(until.saturating_duration_since(Instant::now()));
        }
        let message = self
            .notification
            .as_ref()
            .map(|(s, _)| s)
            .or(self.offline.as_ref());
        if let Some(msg) = message {
            let mut retry = false;
            egui::Area::new(Id::new("notification"))
                .anchor(egui::Align2::CENTER_BOTTOM, [0., -20.])
                .order(egui::Order::Tooltip)
                .movable(false)
                .show(ctx, |ui| {
                    visual::popup_frame(ui.style(), crate::spacing::ROW_INSET).show(ui, |ui| {
                        ui.set_max_width(480.);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(msg);
                            if self.offline.is_some() {
                                retry = ui.link(t("重连", "Reconnect")).clicked();
                            }
                        });
                    });
                });
            if retry {
                self.reconnect(0);
            }
        }
    }
    fn save_workspace(&mut self) {
        if let Err(e) = self.storage.save(&self.state) {
            self.notice(e.to_string());
        }
    }
}
impl App {
    fn frame(&mut self, ctx: &Context) {
        self.state.settings.apply_theme(ctx);
        visual::apply(ctx);
        self.pump(ctx);
        if !self.blocked()
            && !egui::Popup::is_any_open(ctx)
            && ctx.input(|i| {
                i.focused
                    && i.events
                        .iter()
                        .any(|e| matches!(e, egui::Event::WindowFocused(true)))
            })
        {
            self.focus = self.state.auto_focus_target();
        }
        self.phone.sync(&self.state, &self.available);
        if !self.workspace_ui.modal_open()
            && !conversation::paste_pending(&self.conversation_ui)
            && self.close_pending.is_none()
            && !self.recovering
            && !self.settings_open
        {
            settings::dispatch(ctx, self);
        } else {
            self.settings_ui.cancel_terminal_key();
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                if self.settings_open {
                    settings::show(ui, self);
                } else {
                    workspace::show(ui, self);
                }
            });
        self.overlays(ctx);
        let now = Instant::now();
        if now >= self.next_save {
            self.save_workspace();
            self.next_save = now + Duration::from_secs(1);
        }
        ctx.request_repaint_after(self.next_save.saturating_duration_since(now));
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        #[cfg(target_os = "macos")]
        crate::macos::update(ctx, _frame);
        self.frame(ctx);
    }
    fn on_exit(&mut self) {
        self.save_workspace();
    }
}

#[cfg(all(test, unix))]
mod integration;

#[cfg(all(test, unix))]
mod phone_test;
