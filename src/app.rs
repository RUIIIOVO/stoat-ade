//! Desktop application controller. Layout and workspace state carry no egui IDs.
mod backend;
mod close;
mod model;
mod notice;
mod storage;
mod subagent;
mod sync;
mod window;
pub use window::Window;

use crate::dialog::{self, Button, Choice, Size};
use crate::spacing as sp;
use crate::{
    conversation::{self, ConversationUi},
    layout::{Axis, Layout},
    settings::{self, Host, SettingsUi},
    visual,
    workspace::{self, WorkspaceUi},
};
use backend::{Backend, Event, Input, Launch, Request};
use egui::{Context, Id};
pub use model::{Kind, Pane, State, Status};
use notice::{Kind as NoticeKind, Notice, Offline, Temporary};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use storage::Storage;

type AgentProbe = Result<Vec<Kind>, String>;

pub struct App {
    pub state: State,
    pub settings_open: bool,
    pub settings_ui: SettingsUi,
    pub phone: crate::phone::Phone,
    pub workspace_ui: WorkspaceUi,
    pub conversation_ui: ConversationUi,
    pub launching: HashSet<u64>,
    pub configuring: HashSet<u64>,
    preserving: HashMap<u64, String>,
    pub focus: Option<u64>,
    storage: Storage,
    next_save: Instant,
    backend: Backend,
    connected: HashSet<u64>,
    available: HashMap<u64, AgentProbe>,
    refreshing_agents: HashSet<u64>,
    attaching: HashSet<u64>,
    attached: HashSet<u64>,
    retry: HashMap<u64, Instant>,
    sizes: HashMap<u64, (u16, u16)>,
    last_focus: Option<u64>,
    visible: Vec<u64>,
    close_pending: Option<close::Pending>,
    permission_pending: Option<(u64, backend::Target, stoat_herdr::Permission)>,
    recovering: bool,
    notification: Option<Temporary>,
    offline: Option<Offline>,
    offline_expanded: bool,
    save_error_expanded: bool,
}

impl App {
    fn from_context(ctx: &Context) -> std::io::Result<Self> {
        visual::install(ctx);
        let (storage, mut state, warning) = Storage::load()?;
        state.recover_messages();
        state.settings.apply_theme(ctx);
        if !state.settings.restore {
            state.active = None;
            state.zoom = None;
        }
        let focus = state.auto_focus_target();
        let settings_ui = SettingsUi::for_workspace(&storage.workspace_path, &state.settings);
        let notification = warning.map(|reason| {
            let title = state.settings.t(
                "无法读取工作区，已备份原存档",
                "Workspace could not be read. The original file was backed up.",
            );
            Temporary::new(Notice::new(NoticeKind::Error, title).detail(reason))
        });
        Ok(Self {
            state,
            storage,
            launching: HashSet::new(),
            configuring: HashSet::new(),
            preserving: HashMap::new(),
            focus,
            settings_open: std::env::args_os().skip(1).any(|arg| arg == "--settings"),
            settings_ui,
            phone: crate::phone::Phone::new(ctx.clone()),
            workspace_ui: WorkspaceUi::default(),
            conversation_ui: ConversationUi::default(),
            backend: Backend::start(ctx.clone()),
            connected: HashSet::new(),
            available: HashMap::new(),
            refreshing_agents: HashSet::new(),
            attaching: HashSet::new(),
            attached: HashSet::new(),
            sizes: HashMap::new(),
            last_focus: None,
            visible: vec![],
            retry: HashMap::new(),
            close_pending: None,
            permission_pending: None,
            recovering: false,
            notification,
            offline: None,
            offline_expanded: false,
            save_error_expanded: false,
            next_save: Instant::now() + Duration::from_secs(1),
        })
    }
    pub fn blocked(&self) -> bool {
        self.workspace_ui.blocked()
            || self.conversation_ui.preview.is_some()
            || conversation::paste_pending(&self.conversation_ui)
            || self.settings_open
            || self.close_pending.is_some()
            || self.permission_pending.is_some()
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
        if !self.state.in_sidebar(id) {
            return;
        }
        if let Some(project) = self.state.project_of(id) {
            self.state.project = Some(project);
            self.state.closed.remove(&id);
            if let Some(p) = self.state.panes.get_mut(&id)
                && matches!(p.status, Status::Done | Status::Error)
            {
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
        if !self.state.is_split(id) {
            return;
        }
        let enabled = self.state.zoom != Some(id);
        self.activate(id);
        self.state.zoom = enabled.then_some(id);
    }
    pub fn answer_claude_folder(
        &self,
        id: u64,
        prompt: stoat_herdr::ClaudeFolderPrompt,
        trust: bool,
    ) {
        if let Some(p) = self.state.panes.get(&id)
            && p.kind == Kind::Claude
            && p.host == 0
            && !p.cli
            && !p.shell
            && let Some(launch_id) = &p.launch_id
        {
            self.backend.request(Request::ClaudeFolder {
                target: self.target(p),
                cwd: p.cwd.clone(),
                launch_id: launch_id.clone(),
                prompt,
                trust,
            });
        }
    }
    pub fn configure(&mut self, id: u64, model: String, effort: String) {
        self.change_setting(id, backend::Setting::Model(model, effort));
    }
    pub fn set_permission(&mut self, id: u64, mode: stoat_herdr::Permission) {
        if mode.unrestricted() {
            if let Some(p) = self.state.panes.get(&id) {
                self.permission_pending = Some((id, self.target(p), mode));
            }
        } else {
            self.change_setting(id, backend::Setting::Permission(mode));
        }
    }
    fn change_setting(&mut self, id: u64, setting: backend::Setting) {
        if let Some(p) = self.state.panes.get(&id)
            && self.configuring.insert(id)
        {
            self.backend
                .request(Request::Configure(id, self.target(p), setting));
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
        } else if self.state.selectors.contains_key(&id) {
            self.state.selector_titles.insert(id, title.to_owned());
        } else if let Some(s) = self.state.spaces.iter_mut().find(|s| s.id == id) {
            s.name = title.to_owned();
            s.name_locked = true;
        }
        self.save_workspace();
    }
    pub fn set_ratio(&mut self, id: u64, value: f32) {
        self.state.resize_split(id, value);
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
    pub fn empty_chat(&self, id: u64) -> bool {
        let Some(p) = self.state.panes.get(&id) else {
            return self.state.selectors.contains_key(&id);
        };
        !p.shell
            && p.kind != Kind::Terminal
            && p.status == Status::Idle
            && p.draft.is_empty()
            && p.references.is_empty()
            && p.recipient.is_none()
            && !p.mirror.pending
            && p.mirror.original.is_none()
            && !self.state.conversations.contains(&id)
            && !self.configuring.contains(&id)
            && !self.preserving.contains_key(&id)
            && !self
                .state
                .panes
                .values()
                .any(|other| other.recipient == Some(id) || other.references.contains(&id))
            && !self
                .state
                .unsent
                .iter()
                .chain(self.state.pending_messages.values())
                .any(|m| m.source == id || m.recipient == Some(id))
    }

    fn finish_close(&mut self, id: u64) {
        if self.state.closing_empty.contains(&id) {
            return;
        }
        if self.state.selectors.contains_key(&id) && !self.launching.contains(&id) {
            self.state.forget(id);
        } else {
            // Preserve the draft (including whitespace) in the same persisted
            // pane. A later terminal echo must not replace edits made in chat.
            if let Some(p) = self.state.panes.get_mut(&id)
                && !p.draft.is_empty()
            {
                p.mirror.pending = false;
            }
            self.state.close_view(id);
            if self.empty_chat(id)
                && let Some(p) = self.state.panes.get(&id)
                && self.online(p.host)
            {
                let target = self.target(p);
                self.state.closing_empty.insert(id);
                self.backend.request(Request::CloseEmpty(id, target));
            }
        }
        self.focus = self.state.auto_focus_target();
        self.save_workspace();
    }
    // The confirmation covers only the sessions belonging to this sidebar
    // entry. Do not follow a layout branch into a different project.
    pub fn remove_confirmed(&mut self, id: u64) -> bool {
        let ids = if let Some(s) = self.state.projects().find(|s| s.id == id) {
            s.tabs.iter().flat_map(Layout::leaves).collect::<Vec<_>>()
        } else {
            vec![id]
        };
        if ids.iter().any(|item| {
            self.launching.contains(item)
                || self.configuring.contains(item)
                || self.preserving.contains_key(item)
                || self
                    .state
                    .pending_messages
                    .values()
                    .any(|m| m.source == *item || m.recipient == Some(*item))
        }) {
            self.notice(self.state.settings.t(
                "会话正在启动、切换或发送消息，请稍后再移除。",
                "A session is starting, switching or sending. Try again shortly.",
            ));
            return false;
        }
        let mut targets = Vec::new();
        for item in ids {
            if let Some(pane) = self.state.panes.get(&item) {
                if !self.online(pane.host) {
                    self.notice(self.state.settings.t(
                        "主机已断开，无法结束会话。请重连后再移除。",
                        "Reconnect the host before removing its sessions.",
                    ));
                    return false;
                }
                targets.push((item, self.target(pane)));
            }
        }
        if targets.is_empty() {
            if self.state.selectors.contains_key(&id) {
                self.state.forget(id);
            } else {
                self.state.remove_project(id);
            }
            self.focus = self.state.auto_focus_target();
            self.save_workspace();
            return false;
        }
        self.backend.request(Request::Remove(id, targets));
        true
    }
    pub fn close_settings(&mut self) {
        self.settings_open = false;
        self.focus = self.state.auto_focus_target();
    }
    pub fn show_host_names(&self) -> bool {
        self.state.settings.hosts.len() > 1
    }
    pub fn project_path_label(&self, host: u64, path: &str) -> String {
        if self.show_host_names()
            && let Some(host) = self.host(host)
        {
            format!("{} · {path}", host.label(&self.state.settings))
        } else {
            path.to_owned()
        }
    }
    pub fn open_space(&mut self, host: u64) {
        let selector = self.state.active.filter(|id| {
            !self.settings_open
                && self.state.selectors.contains_key(id)
                && !self.launching.contains(id)
        });
        self.close_settings();
        self.workspace_ui.open_space(host, selector);
    }
    pub fn add_project(&mut self, host: u64, mut path: String, selector: Option<u64>) -> bool {
        if host == 0 {
            if path == "~" {
                path = model::home();
            } else if let Some(rest) = path.strip_prefix("~/") {
                path = std::path::PathBuf::from(model::home())
                    .join(rest)
                    .to_string_lossy()
                    .into_owned();
            }
            if !std::path::Path::new(&path).is_dir() {
                self.notice(
                    self.state
                        .settings
                        .t("目录不存在。", "Directory not found."),
                );
                return false;
            }
            if let Ok(absolute) = std::path::absolute(&path) {
                path = absolute.to_string_lossy().into_owned();
            }
        }
        let project = self.state.add_project(host, path);
        if let Some(id) = selector.filter(|id| self.state.selectors.contains_key(id)) {
            if self.state.project_of(id) != Some(project) {
                self.move_entry(id, project, None);
            }
            self.activate(id);
        } else {
            self.state.project = Some(project);
            self.state.active = None;
            self.state.zoom = None;
            self.focus = None;
        }
        self.workspace_ui.reveal_project(host, project);
        self.save_workspace();
        true
    }
    pub fn new_chat(
        &mut self,
        project: Option<u64>,
        preferred: Option<Kind>,
        split: Option<(u64, Axis, bool)>,
    ) {
        let Some(project) = project.or_else(|| self.state.current_project()) else {
            self.workspace_ui.create_for_chat(0, preferred);
            return;
        };
        let Some(host) = self
            .state
            .projects()
            .find(|s| s.id == project)
            .map(|s| s.host)
        else {
            return;
        };
        let kind = preferred.unwrap_or_else(|| self.default_kind(host));
        let id = self.state.new_selector(project, kind, split);
        self.activate(id);
    }
    pub fn move_entry(&mut self, id: u64, project: u64, anchor: Option<(u64, bool)>) {
        if self.launching.contains(&id) {
            return;
        }
        let previous_host = self
            .state
            .locate(id)
            .map(|(index, _)| self.state.spaces[index].host);
        if self.state.move_entry(id, project, anchor) {
            if let Some(s) = self.state.spaces.iter().find(|s| s.id == project) {
                if previous_host != Some(s.host) && self.state.selectors.contains_key(&id) {
                    let preferred = self.default_kind(s.host);
                    self.state.selectors.insert(id, preferred);
                }
                self.workspace_ui.reveal_project(s.host, project);
            }
            self.workspace_ui.reveal_active();
        }
    }
    pub fn split(&mut self, id: u64, axis: Axis) {
        if self.state.children.contains_key(&id) {
            return;
        }
        if let Some(project) = self.state.project_of(id) {
            self.activate(id);
            self.new_chat(Some(project), None, Some((id, axis, false)));
        }
    }
    pub fn start_session(&mut self, id: u64, kind: Kind, shell: Option<String>) {
        self.launch_session(id, kind, shell, false);
    }

    fn launch_session(&mut self, id: u64, kind: Kind, shell: Option<String>, history: bool) {
        let Some((index, _)) = self.state.locate(id) else {
            return;
        };
        let space = &self.state.spaces[index];
        let host = space.host;
        if !self.online(host) {
            self.reconnect(host);
            if self.service_offline() {
                return;
            }
            self.info(
                self.state
                    .settings
                    .t("正在连接，请稍后重试。", "Connecting. Try again shortly."),
            );
            return;
        }
        if !self.state.selectors.contains_key(&id) || !self.launching.insert(id) {
            return;
        }
        let path = space.path.clone();
        self.backend.request(Request::Launch(Launch {
            host,
            target: machine(host),
            path,
            kind,
            selector: id,
            shell,
            cli: history || self.state.settings.start_terminal,
            history,
        }));
    }
    #[cfg(all(test, unix))]
    fn open(&mut self, host: u64, path: String, kind: Kind) {
        let project = self.state.add_project(host, path);
        self.new_chat(Some(project), Some(kind), None);
        self.start_session(self.state.active.unwrap(), kind, None);
    }
    pub fn default_kind(&self, host: u64) -> Kind {
        let detected = self
            .available
            .get(&host)
            .and_then(|result| result.as_deref().ok());
        self.state.settings.preferred_agent(detected)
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
        // Older workspaces may still have a directed draft. Do not silently
        // deliver it to either conversation before the user clears that target.
        if p.recipient.is_some() {
            p.draft = text;
            return;
        }
        p.mirror.pending = false;
        let expected_editor = p.mirror.original.clone();
        if p.kind == Kind::Codex
            && p.host == 0
            && p.references.is_empty()
            && text.trim() == "/resume"
            && p.mirror.original.is_none()
            && let Some(project) = self.state.project_of(id)
        {
            let selector = self.state.new_selector(project, Kind::Codex, None);
            self.activate(selector);
            self.launch_session(selector, Kind::Codex, None, true);
            self.save_workspace();
            return;
        }
        let mut message = self.state.message(id, None, text);
        self.state.panes.get_mut(&id).unwrap().references.clear();
        let target = id;
        let Some(p) = self
            .state
            .panes
            .get(&target)
            .filter(|p| self.online(p.host) && p.kind != Kind::Terminal)
        else {
            message.error = self
                .state
                .settings
                .t("会话不可用。", "Conversation unavailable.")
                .into();
            self.reject(message);
            return;
        };
        let target = self.target(p);
        let references = message
            .references
            .iter()
            .map(|key| {
                let source = self.state.panes.get(key)?;
                (source.host == 0 && source.launch_id.is_some() && *key != id)
                    .then(|| (self.target(source), self.workspace_ui.title(source)))
            })
            .collect::<Option<Vec<_>>>();
        let Some(references) = references else {
            message.error = self
                .state
                .settings
                .t(
                    "引用的对话已关闭，请移除后重试。",
                    "Remove the closed conversation reference and try again.",
                )
                .into();
            self.reject(message);
            return;
        };
        let ticket = self.state.next_id();
        let request = Request::Send {
            ticket,
            pending: std::sync::Arc::downgrade(&message.pending),
            target,
            expected_editor,
            references,
            text: message.text.clone(),
        };
        self.state.pending_messages.insert(ticket, message);
        self.save_workspace();
        self.backend.request(request);
    }
    fn reject(&mut self, message: model::Unsent) {
        if message.can_restore(&self.state.panes)
            && let Some(p) = self.state.panes.get_mut(&message.source)
        {
            p.recipient = message.recipient;
            p.references = message.references;
            p.draft = message.text;
            self.notify(Notice::new(NoticeKind::Error, message.error));
            return;
        }
        self.state.unsent.push_back(message);
        self.recovering = true;
    }
    pub fn interrupt(&mut self, id: u64) {
        if let Some(p) = self.state.panes.get(&id) {
            self.backend.request(Request::Interrupt(self.target(p)));
        }
    }
    fn cycle(&mut self, action: &str) {
        let Some(active) = self.state.active else {
            return;
        };
        let Some((s, _)) = self.state.locate(active) else {
            return;
        };
        let tabs = if action == "nextPane" {
            self.state
                .layout(active)
                .map(Layout::leaves)
                .unwrap_or_default()
                .into_iter()
                .map(|id| vec![id])
                .collect()
        } else {
            self.state.tabs_in(s)
        };
        let Some(index) = tabs.iter().position(|tab| tab.contains(&active)) else {
            return;
        };
        let step = if action == "prev" { tabs.len() - 1 } else { 1 };
        if tabs.len() > 1
            && let Some(&id) = tabs[(index + step) % tabs.len()].first()
        {
            self.activate(id);
        }
    }
    pub fn action(&mut self, name: &str) {
        let active = self.state.active;
        match name {
            "settings" => {
                self.workspace_ui.close_tree();
                self.settings_open = true;
                self.settings_ui.open();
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
            "account" => {
                self.workspace_ui.close_tree();
                self.settings_open = true;
                self.settings_ui.open_account();
            }
            "mobile" => {
                self.workspace_ui.close_tree();
                self.settings_open = true;
                self.settings_ui.open_mobile();
            }
            "search" => self.workspace_ui.open_search(),
            "space" => self.open_space(
                self.state
                    .current_project()
                    .and_then(|id| self.state.projects().find(|s| s.id == id))
                    .map_or(0, |s| s.host),
            ),
            "toggle" => {
                self.workspace_ui.toggle_rail(&mut self.state.collapsed);
            }
            action if action == "new" || Kind::parse(action).is_some() => self.new_chat(
                self.workspace_ui.tree_project(&self.state),
                Kind::parse(name),
                None,
            ),
            "prev" | "next" | "nextPane" => self.cycle(name),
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
                    "right" | "down" => {
                        self.split(id, if name == "right" { Axis::X } else { Axis::Y })
                    }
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
                let target = msg.recipient.unwrap_or(msg.source);
                let pane = self.state.panes.get(&target);
                let can_restore = msg.can_restore(&self.state.panes);
                let modal = dialog::show(
                    ctx,
                    "recover-unsent",
                    Size::Wide,
                    t("请核对消息发送结果", "Check message delivery"),
                    |ui| {
                        if let Some(p) = pane {
                            let host = self
                                .host(p.host)
                                .map(|h| h.label(&self.state.settings))
                                .unwrap_or("");
                            dialog::detail(ui, &format!("{} · {}", host, p.title));
                        } else {
                            dialog::detail(
                                ui,
                                t("原会话已关闭", "The original conversation is closed"),
                            );
                        }
                        ui.add_space(sp::CONTROL_GAP);
                        dialog::paragraph(ui, &msg.error, visual::palette(ctx).ink);
                        dialog::preview(ui, |ui| {
                            let row = ui
                                .allocate_space(egui::vec2(ui.available_width(), sp::DIALOG_ACTION))
                                .1;
                            let copy = Button::link(t("复制", "Copy")).icon("copy");
                            ui.painter().text(
                                row.left_center(),
                                egui::Align2::LEFT_CENTER,
                                t("消息原文", "Message"),
                                egui::FontId::proportional(13.),
                                visual::palette(ctx).muted,
                            );
                            if copy.clicked_right(ui, row, "copy-message") {
                                ctx.copy_text(msg.text.clone());
                            }
                            ui.add_space(sp::DETAIL_GAP);
                            ui.add(egui::Label::new(&msg.text).wrap());
                        });
                        if !can_restore {
                            ui.add_space(sp::CONTROL_GAP);
                            dialog::detail(
                                ui,
                                t(
                                    "请先清空原会话的草稿或复制这条消息。",
                                    "Clear the original draft first, or copy this message.",
                                ),
                            );
                        }
                        dialog::footer(
                            ui,
                            Some(Button::discard(t("丢弃", "Discard")).icon("trash")),
                            t("稍后处理", "Later"),
                            Button::primary(t("恢复草稿", "Restore draft"))
                                .icon("undo-2")
                                .enabled(can_restore),
                        )
                    },
                );
                let decision = if modal.should_close() {
                    Some(Choice::Cancel)
                } else {
                    modal.inner
                };
                if decision.is_some() {
                    self.recovering = false;
                }
                if matches!(decision, Some(Choice::Accept | Choice::Extra))
                    && let Some(message) = self.state.unsent.pop_front()
                    && decision == Some(Choice::Accept)
                    && let Some(p) = self.state.panes.get_mut(&message.source)
                {
                    p.draft = message.text;
                    p.recipient = message.recipient;
                    p.references = message.references;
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
                                t("待处理", "Review"),
                                self.state.unsent.len()
                            ))
                            .clicked()
                        {
                            self.recovering = true;
                        }
                    });
            }
        }
        if let Some(pending) = &self.close_pending {
            let decision = close::dialog(ctx, self, pending);
            if let Some(pending) = &mut self.close_pending
                && matches!(pending.phase, close::Phase::Confirm { .. })
            {
                pending.first = false;
            }
            match decision {
                Some(true) => self.confirm_close(),
                Some(false) => {
                    self.close_pending = None;
                    self.focus = self.state.auto_focus_target();
                }
                None => {}
            }
        }
        if let Some((id, target, mode)) = &self.permission_pending {
            let (id, mode) = (*id, *mode);
            let valid = self
                .state
                .panes
                .get(&id)
                .is_some_and(|p| self.target(p) == *target);
            let (heading, body) = if mode == stoat_herdr::Permission::FullAccess {
                (
                    t("允许完全访问？", "Allow full access?"),
                    t(
                        "Codex 将能访问工作区外的文件和网络。仅在可信的环境中启用。",
                        "Codex will have access to files outside the workspace and to the network. Use only in trusted environments.",
                    ),
                )
            } else {
                (
                    t("跳过权限检查？", "Bypass permissions?"),
                    t(
                        "Claude Code 可直接修改文件和执行命令，不再询问。仅在可信的环境中启用。",
                        "Claude Code can edit files and run commands without asking. Use only in trusted environments.",
                    ),
                )
            };
            let decision = if valid {
                dialog::confirm(
                    ctx,
                    ("permission-confirm", id),
                    Size::Compact,
                    heading,
                    t("取消", "Cancel"),
                    Button::danger(t("确认启用", "Enable")),
                    |ui| dialog::paragraph(ui, body, visual::palette(ctx).ink),
                )
            } else {
                Some(false)
            };
            if let Some(accept) = decision {
                self.permission_pending = None;
                if accept {
                    self.change_setting(id, backend::Setting::Permission(mode));
                }
                self.focus = self.state.auto_focus_target();
            }
        }
        self.show_notices(ctx);
    }
    fn save_workspace(&mut self) {
        self.storage.save(&self.state);
    }
}
impl App {
    fn frame(&mut self, ctx: &Context) {
        if let Some(ticket) = self.settings_ui.poll_account(
            ctx,
            &mut self.state.settings,
            self.settings_open,
            self.storage.error.is_none(),
        ) {
            // The next poll rechecks foreground, session and edits before
            // sending. Keep rendering while the workspace writer syncs to disk.
            if let Some(saved) = self.storage.checkpoint(ticket, &self.state) {
                self.settings_ui.finish_checkpoint(ticket, saved);
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(Duration::from_millis(32));
            }
        }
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
        self.phone.sync(&self.state, |id| self.agents(id));
        if !self.workspace_ui.modal_open()
            && self.conversation_ui.preview.is_none()
            && !conversation::paste_pending(&self.conversation_ui)
            && self.close_pending.is_none()
            && self.permission_pending.is_none()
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
                ui.painter()
                    .rect_filled(ui.max_rect(), 0, visual::palette(ctx).panel);
                let dx = if self.settings_open { 16. } else { -16. };
                let offset =
                    visual::motion::page(ui, "main-page", self.settings_open, egui::vec2(dx, 0.));
                if self.settings_open {
                    settings::show(ui, self, offset);
                    if !self.settings_open {
                        ctx.request_discard("return from settings");
                    }
                } else {
                    workspace::show(ui, self, offset);
                }
            });
        self.overlays(ctx);
        if self
            .conversation_ui
            .preview
            .as_ref()
            .is_some_and(|preview| preview.show(ctx, &self.state.settings))
        {
            self.conversation_ui.preview = None;
            self.focus = self.state.auto_focus_target();
        }
        let now = Instant::now();
        if now >= self.next_save {
            self.save_workspace();
            self.next_save = now + Duration::from_secs(1);
        }
        ctx.request_repaint_after(self.next_save.saturating_duration_since(now));
    }
}
#[cfg(all(test, unix))]
mod integration;

#[cfg(all(test, unix))]
mod phone_test;
