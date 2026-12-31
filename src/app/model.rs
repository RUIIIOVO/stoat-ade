use crate::{
    layout::{Axis, Layout},
    settings::Settings,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum Kind {
    Codex,
    Claude,
    Pi,
    Terminal,
}
impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
            Self::Pi => "Pi",
            Self::Terminal => "Terminal",
        }
    }
    pub fn icon(self) -> &'static str {
        self.id()
    }
    pub fn id(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Pi => "pi",
            Self::Terminal => "terminal",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "codex" => Some(Self::Codex),
            "claude" | "claude-code" | "claude code" => Some(Self::Claude),
            "pi" => Some(Self::Pi),
            "terminal" => Some(Self::Terminal),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Status {
    Idle,
    Running,
    Waiting,
    Done,
    Error,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Pane {
    pub id: u64,
    pub host: u64,
    pub address: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_id: Option<String>,
    pub created_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_thread: Option<String>,
    pub cwd: String,
    pub title: String,
    pub kind: Kind,
    pub status: Status,
    // Program prompts are transient and may contain private command details.
    #[serde(skip)]
    pub waiting: Option<stoat_herdr::Status>,
    pub cli: bool,
    pub read: bool,
    pub renamed: bool,
    pub draft: String,
    #[serde(skip)]
    pub mirror: stoat_link::DraftMirror,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<u64>,
    pub recipient: Option<u64>,
    pub shell: bool,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Space {
    pub id: u64,
    pub host: u64,
    pub name: String,
    #[serde(default)]
    pub name_locked: bool,
    pub path: String,
    pub tabs: Vec<Layout>,
}
#[derive(Serialize, Deserialize)]
pub struct Unsent {
    pub source: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<u64>,
    pub recipient: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_host: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recipient_host: Option<u64>,
    pub text: String,
    pub error: String,
    // The backend holds only a weak reference while the message is queued.
    #[serde(skip)]
    pub(super) pending: std::sync::Arc<()>,
}

impl Unsent {
    // Old records may only identify panes. Resolve them while they still
    // exist. Never infer a host from a reused title, path or display name.
    fn remember_hosts(&mut self, panes: &BTreeMap<u64, Pane>) {
        if self.source_host.is_none() {
            self.source_host = panes.get(&self.source).map(|p| p.host);
        }
        if self.recipient_host.is_none() {
            self.recipient_host = self.recipient.and_then(|id| panes.get(&id)).map(|p| p.host);
        }
    }
    pub(super) fn can_restore(&self, panes: &BTreeMap<u64, Pane>) -> bool {
        panes.get(&self.source).is_some_and(|p| {
            self.source_host == Some(p.host)
                && p.draft.is_empty()
                && p.references.is_empty()
                && (p.recipient.is_none() || p.recipient == self.recipient)
        }) && self.recipient.is_none_or(|id| {
            panes
                .get(&id)
                .is_some_and(|p| self.recipient_host == Some(p.host))
        })
    }
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub settings: Settings,
    pub spaces: Vec<Space>,
    // A dragged layout can span hosts. Its sidebar entries stay in their
    // original folders as individual leaves, independent of screen order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    docked: Vec<Layout>,
    pub panes: BTreeMap<u64, Pane>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub children: BTreeMap<u64, super::subagent::Subagent>,
    // A selection page occupies a real layout slot, but has no Herdr terminal.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub selectors: BTreeMap<u64, Kind>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub selector_titles: BTreeMap<u64, String>,
    // History can outlive the visible transcript cache, even across restarts.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub conversations: BTreeSet<u64>,
    #[serde(skip)]
    pub closing_empty: BTreeSet<u64>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub closed: BTreeSet<u64>,
    pub project: Option<u64>,
    pub active: Option<u64>,
    pub zoom: Option<u64>,
    #[serde(skip)]
    pub collapsed: bool,
    pub unsent: std::collections::VecDeque<Unsent>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pending_messages: BTreeMap<u64, Unsent>,
    serial: u64,
}
pub fn directory_name(path: &str) -> String {
    path.rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or(path)
        .to_owned()
}
pub fn home() -> String {
    directories::UserDirs::new()
        .map(|d| d.home_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
        .to_string_lossy()
        .into_owned()
}

impl State {
    pub(super) fn message(&self, source: u64, recipient: Option<u64>, text: String) -> Unsent {
        let mut m = Unsent {
            source,
            recipient,
            references: self
                .panes
                .get(&source)
                .map(|p| p.references.clone())
                .unwrap_or_default(),
            source_host: None,
            recipient_host: None,
            text,
            error: self
                .settings
                .t(
                    "发送结果未知，请核对会话后再决定是否重发。",
                    "Delivery unknown. Check the conversation before resending.",
                )
                .into(),
            pending: Default::default(),
        };
        m.remember_hosts(&self.panes);
        m
    }
    // Do not replay an uncertain submission. The process may have stopped
    // between Core accepting the message and the UI receiving its reply.
    pub fn recover_messages(&mut self) {
        let stale_children: Vec<_> = self
            .children
            .iter()
            .filter_map(|(&id, c)| {
                (!self.panes.contains_key(&c.parent) || self.locate(id).is_none()).then_some(id)
            })
            .collect();
        for id in stale_children {
            self.forget(id);
        }

        // Older versions kept closed pickers as tabs without a terminal.
        let stale: Vec<_> = self
            .selectors
            .keys()
            .copied()
            .filter(|id| self.closed.contains(id))
            .collect();
        for id in stale {
            self.forget(id);
        }
        self.unsent
            .extend(std::mem::take(&mut self.pending_messages).into_values());
        for message in &mut self.unsent {
            message.remember_hosts(&self.panes);
        }
    }
    pub(super) fn take_unmatched_drafts(&mut self, ids: &[u64]) -> Vec<Unsent> {
        let mut drafts = Vec::new();
        for &id in ids {
            let Some(pane) = self
                .panes
                .get_mut(&id)
                .filter(|p| p.host == 0 && !p.draft.is_empty())
            else {
                continue;
            };
            let recipient = pane.recipient;
            let text = std::mem::take(&mut pane.draft);
            let mut message = self.message(id, recipient, text);
            message.error = self.settings.t(
                "无法确认原会话，已保留草稿。请核对后复制到正确的会话。",
                "The original session could not be identified. Check the draft before copying it to another conversation.",
            ).into();
            drafts.push(message);
        }
        drafts
    }
    pub fn remove_host_messages(&mut self, host: u64) {
        let keep = |m: &mut Unsent| {
            m.remember_hosts(&self.panes);
            m.source_host != Some(host) && m.recipient_host != Some(host)
        };
        self.unsent.retain_mut(keep);
        self.pending_messages.retain(|_, m| keep(m));
        // Keep a stale recipient bound to any remaining draft; never silently
        // redirect that draft to its source pane.
    }
    pub fn auto_focus_target(&self) -> Option<u64> {
        let id = self.active?;
        let pane = self.panes.get(&id)?;
        // Terminal input is independent of the chat composer preference.
        (self.settings.auto_focus_input || pane.cli || pane.kind == Kind::Terminal).then_some(id)
    }

    pub fn next_id(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }
    pub fn locate(&self, id: u64) -> Option<(usize, usize)> {
        self.spaces
            .iter()
            .enumerate()
            .find_map(|(s, v)| v.tabs.iter().position(|t| t.contains(id)).map(|t| (s, t)))
    }
    pub fn project_of(&self, id: u64) -> Option<u64> {
        self.locate(id).map(|(s, _)| self.spaces[s].id)
    }
    pub fn projects(&self) -> impl Iterator<Item = &Space> {
        self.spaces.iter()
    }
    pub fn current_project(&self) -> Option<u64> {
        self.active
            .and_then(|id| self.project_of(id))
            .or_else(|| {
                self.project
                    .filter(|id| self.projects().any(|s| s.id == *id))
            })
            .or_else(|| self.projects().next().map(|s| s.id))
    }
    pub fn add_project(&mut self, host: u64, path: String) -> u64 {
        if let Some(space) = self
            .spaces
            .iter()
            .find(|s| s.host == host && s.path == path)
        {
            return space.id;
        }
        let id = self.next_id();
        self.spaces.push(Space {
            id,
            host,
            name: directory_name(&path),
            name_locked: false,
            path,
            tabs: Vec::new(),
        });
        id
    }
    pub fn new_selector(
        &mut self,
        project: u64,
        kind: Kind,
        split: Option<(u64, Axis, bool)>,
    ) -> u64 {
        let id = self.next_id();
        self.selectors.insert(id, kind);
        self.spaces
            .iter_mut()
            .find(|s| s.id == project)
            .unwrap()
            .tabs
            .push(Layout::Pane(id));
        if let Some((target, axis, before)) = split {
            self.dock_pane(id, target, axis, before);
        }
        id
    }
    pub fn selector_title(&self, id: u64) -> &str {
        self.selector_titles
            .get(&id)
            .map(String::as_str)
            .unwrap_or_else(|| self.settings.t("新对话", "New chat"))
    }

    pub fn in_sidebar(&self, id: u64) -> bool {
        !self.closing_empty.contains(&id)
            && !(self.selectors.contains_key(&id) && self.closed.contains(&id))
    }
    // Reorder sidebar leaves independently from the split tree. Only unstarted
    // sessions can change project, since a running shell owns its directory.
    pub fn move_entry(&mut self, id: u64, project: u64, anchor: Option<(u64, bool)>) -> bool {
        if self.children.contains_key(&id) {
            return false;
        }
        let Some(source) = self.project_of(id) else {
            return false;
        };
        if (source != project && !self.selectors.contains_key(&id))
            || !self.projects().any(|s| s.id == project)
            || anchor
                .is_some_and(|(other, _)| other == id || self.project_of(other) != Some(project))
        {
            return false;
        }
        self.promote(id);
        if let Some((other, _)) = anchor {
            self.promote(other);
        }
        let (s, t) = self.locate(id).unwrap();
        let item = self.spaces[s].tabs.remove(t);
        let tabs = &mut self
            .spaces
            .iter_mut()
            .find(|s| s.id == project)
            .unwrap()
            .tabs;
        let position = anchor
            .and_then(|(other, after)| {
                tabs.iter()
                    .position(|l| l.contains(other))
                    .map(|i| i + usize::from(after))
            })
            .unwrap_or(tabs.len());
        tabs.insert(position, item);
        if self.active == Some(id) {
            self.project = Some(project);
        }
        true
    }
    fn dock(&self, id: u64) -> Option<usize> {
        self.docked.iter().position(|layout| layout.contains(id))
    }
    pub fn layout(&self, id: u64) -> Option<&Layout> {
        if let Some(index) = self.dock(id) {
            return Some(&self.docked[index]);
        }
        let (s, t) = self.locate(id)?;
        Some(&self.spaces[s].tabs[t])
    }
    pub fn is_split(&self, id: u64) -> bool {
        matches!(self.layout(id), Some(Layout::Split { .. }))
    }
    fn layouts_mut(&mut self) -> impl Iterator<Item = &mut Layout> {
        self.docked
            .iter_mut()
            .chain(self.spaces.iter_mut().flat_map(|s| &mut s.tabs))
    }
    pub(super) fn move_conversation(&mut self, old: u64, new: u64) {
        for child in self.children.values_mut().filter(|c| c.parent == old) {
            child.parent = new;
        }
        if self.conversations.remove(&old) {
            self.conversations.insert(new);
        }
        if self.closed.contains(&old) {
            self.closed.insert(new);
        }
        for layout in self.layouts_mut() {
            layout.replace_pane(old, new);
        }
        // An interrupted delivery belongs to the original thread even
        // though the resumed thread keeps the live terminal and its ID.
        for pane in self.panes.values_mut() {
            for id in &mut pane.references {
                if *id == old {
                    *id = new;
                }
            }
            if pane.recipient == Some(old) {
                pane.recipient = Some(new);
            }
        }
        for message in self
            .unsent
            .iter_mut()
            .chain(self.pending_messages.values_mut())
        {
            if message.source == old {
                message.source = new;
            }
            for id in &mut message.references {
                if *id == old {
                    *id = new;
                }
            }
            if message.recipient == Some(old) {
                message.recipient = Some(new);
            }
        }
    }
    pub fn resize_split(&mut self, branch: u64, ratio: f32) {
        self.layouts_mut().any(|tab| tab.set_ratio(branch, ratio));
    }
    pub fn equalize_split(&mut self, branch: u64) {
        self.layouts_mut().any(|tab| tab.equalize(branch));
    }

    pub fn tabs_in(&self, space: usize) -> Vec<Vec<u64>> {
        // Visiting another folder's tab must not change the host used for
        // the next new terminal. Cycle only through this folder's entries.
        let mut tabs: Vec<Vec<u64>> = Vec::new();
        let mut positions = BTreeMap::new();
        for tab in &self.spaces[space].tabs {
            if matches!(tab, Layout::Pane(id) if self.closed.contains(id)) {
                continue;
            }
            if let Layout::Pane(id) = tab
                && let Some(group) = self.dock(*id)
            {
                let slot = *positions.entry(group).or_insert_with(|| {
                    tabs.push(Vec::new());
                    tabs.len() - 1
                });
                tabs[slot].push(*id);
            } else {
                tabs.push(tab.leaves());
            }
        }
        tabs
    }

    /// Simulate the same insertion used by place without consuming persistent IDs.
    pub fn split_preview(&self, target: u64, axis: Axis, before: bool) -> Option<(Layout, u64)> {
        let pane = self.serial.checked_add(1)?;
        let mut layout = self.layout(target)?.clone();
        layout
            .split_at(target, pane, pane.checked_add(1)?, axis, before)
            .then_some((layout, pane))
    }

    pub fn drop_layout(
        &self,
        source: u64,
        target: u64,
        axis: Axis,
        before: bool,
    ) -> Option<Layout> {
        if source == target
            || !(self.panes.contains_key(&source) || self.selectors.contains_key(&source))
            || !(self.panes.contains_key(&target) || self.selectors.contains_key(&target))
        {
            return None;
        }
        if self.children.contains_key(&source) || self.children.contains_key(&target) {
            return None;
        }
        self.locate(source)?;
        let mut layout = self.layout(target)?.clone();
        if layout.contains(source) {
            layout = layout.remove(source)?;
        }
        layout
            .split_at(target, source, self.serial.checked_add(1)?, axis, before)
            .then_some(layout)
    }

    // Promote native tabs only when first rearranged. Older saved workspaces
    // therefore need no migration, and sidebar ordering is stable on every drop.
    fn promote(&mut self, id: u64) {
        let Some((s, t)) = self.locate(id) else {
            return;
        };
        let tabs = &mut self.spaces[s].tabs;
        if matches!(tabs[t], Layout::Split { .. }) {
            let layout = tabs.remove(t);
            tabs.splice(t..t, layout.leaves().into_iter().map(Layout::Pane));
            self.docked.push(layout);
        }
    }
    fn detach_from_dock(&mut self, id: u64) {
        if let Some(i) = self.dock(id)
            && let Some(rest @ Layout::Split { .. }) = self.docked.swap_remove(i).remove(id)
        {
            self.docked.push(rest);
        }
    }
    /// Detach the original pane without closing its terminal or moving
    /// its sidebar entry to a different folder or host.
    pub fn undock_pane(&mut self, id: u64) -> bool {
        if !self.is_split(id) {
            return false;
        }
        self.promote(id);
        self.detach_from_dock(id);
        self.zoom = None;
        true
    }

    pub fn dock_pane(&mut self, source: u64, target: u64, axis: Axis, before: bool) -> bool {
        let Some(new) = self.drop_layout(source, target, axis, before) else {
            return false;
        };
        self.closed.remove(&source);
        self.promote(source);
        self.promote(target);
        self.detach_from_dock(source);
        self.docked.retain(|tab| !tab.contains(target));
        self.docked.push(new);
        self.next_id();
        self.zoom = None;
        true
    }
    pub fn place(&mut self, pane: Pane, parent: Option<u64>, split: Option<(u64, Axis)>) {
        let id = pane.id;
        let host = pane.host;
        let path = pane.cwd.clone();
        self.panes.insert(id, pane);
        if self.selectors.remove(&id).is_some() {
            return;
        }
        if let Some((target, axis)) = split
            && !self.closed.contains(&target)
            && let Some((s, t)) = self.locate(target)
        {
            let branch = self.next_id();
            if let Some(group) = self.dock(target) {
                self.docked[group].split(target, id, branch, axis);
                self.spaces[s].tabs.insert(t + 1, Layout::Pane(id));
            } else {
                self.spaces[s].tabs[t].split(target, id, branch, axis);
            }
            return;
        }
        let project = parent
            .or_else(|| split.and_then(|(source, _)| self.project_of(source)))
            .filter(|id| self.spaces.iter().any(|s| s.host == host && s.id == *id))
            .unwrap_or_else(|| self.add_project(host, path));
        self.spaces
            .iter_mut()
            .find(|s| s.id == project)
            .unwrap()
            .tabs
            .push(Layout::Pane(id));
    }

    pub fn close_view(&mut self, id: u64) {
        let Some((s, _)) = self.locate(id) else {
            return;
        };
        let neighbor = self.layout(id).and_then(|old| {
            old.neighbor(id, Axis::X, true)
                .or_else(|| old.neighbor(id, Axis::X, false))
                .or_else(|| old.neighbor(id, Axis::Y, true))
                .or_else(|| old.neighbor(id, Axis::Y, false))
        });
        self.undock_pane(id);
        self.closed.insert(id);
        if self.active == Some(id) {
            self.project = Some(self.spaces[s].id);
            let tabs: Vec<_> = self.spaces[s]
                .tabs
                .iter()
                .flat_map(Layout::leaves)
                .collect();
            let pos = tabs.iter().position(|v| *v == id).unwrap();
            self.active = neighbor.or_else(|| {
                tabs[pos + 1..]
                    .iter()
                    .chain(tabs[..pos].iter().rev())
                    .copied()
                    .chain(
                        self.spaces
                            .iter()
                            .flat_map(|s| &s.tabs)
                            .flat_map(Layout::leaves),
                    )
                    .find(|v| !self.closed.contains(v))
            });
        }
        if self.zoom == Some(id) {
            self.zoom = None;
        }
    }
    // Never discard a project while it still owns a live terminal. A split
    // on screen can contain panes owned by other projects or other hosts.
    pub fn remove_project(&mut self, project: u64) -> bool {
        let Some(space) = self.spaces.iter().find(|s| s.id == project) else {
            return false;
        };
        let ids: Vec<_> = space.tabs.iter().flat_map(Layout::leaves).collect();
        if ids.iter().any(|id| !self.selectors.contains_key(id)) {
            return false;
        }
        for id in ids {
            self.forget(id);
        }
        self.spaces.retain(|s| s.id != project);
        if self.project == Some(project) {
            self.project = None;
        }
        true
    }
    pub fn forget(&mut self, id: u64) {
        if self.panes.contains_key(&id) {
            self.clear_children(id);
        }
        self.children.remove(&id);
        for message in self
            .unsent
            .iter_mut()
            .chain(self.pending_messages.values_mut())
        {
            if message.source == id || message.recipient == Some(id) {
                message.remember_hosts(&self.panes);
            }
        }
        self.close_view(id);
        self.panes.remove(&id);
        self.selectors.remove(&id);
        self.selector_titles.remove(&id);
        self.conversations.remove(&id);
        self.closing_empty.remove(&id);
        self.closed.remove(&id);
        if let Some((s, t)) = self.locate(id) {
            self.spaces[s].tabs.remove(t);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terminal(state: &mut State, host: u64, split: Option<(u64, Axis)>) -> u64 {
        let id = state.next_id();
        let pane = Pane {
            id,
            host,
            kind: Kind::Terminal,
            address: format!("t{id}"),
            launch_id: None,
            created_ms: id,
            codex_thread: None,
            cwd: "/work".into(),
            title: "sh".into(),
            status: Status::Idle,
            waiting: None,
            cli: true,
            read: false,
            renamed: false,
            draft: String::new(),
            mirror: Default::default(),
            references: Vec::new(),
            recipient: None,
            shell: true,
        };
        state.place(pane, None, split);
        id
    }
    #[test]
    fn child_tabs_follow_the_parent_without_inheriting_a_terminal() {
        use crate::conversation::{AgentState, Entry};
        let mut state = State::default();
        let parent = terminal(&mut state, 0, None);
        state.active = Some(parent);
        let p = state.panes.get_mut(&parent).unwrap();
        p.shell = false;
        p.kind = Kind::Codex;
        p.launch_id = Some("managed".into());
        let activity = |status| Entry::Agent {
            id: "native-child".into(),
            name: "/root/reader".into(),
            state: status,
            details: "secret-output".into(),
        };
        state.sync_children(parent, &[activity(AgentState::Active)]);
        let child = state.child_id(parent, "native-child").unwrap();
        assert_ne!(child, parent);
        assert_eq!(state.active, Some(parent));
        state.sync_children(parent, &[activity(AgentState::Complete)]);
        assert_eq!(state.children.len(), 1);
        assert_eq!(state.children[&child].name, "reader");
        assert_eq!(state.children[&child].state, AgentState::Complete);
        assert!(!state.panes.contains_key(&child));
        state.active = Some(child);
        let json = serde_json::to_string(&state).unwrap();
        assert!(!json.contains("secret-output"));
        let mut state: State = serde_json::from_str(&json).unwrap();
        state.recover_messages();
        assert_eq!(state.active, Some(child));
        assert_eq!(state.child_id(parent, "native-child"), Some(child));
        state.close_view(child);
        assert!(state.in_sidebar(child));
        assert_eq!(state.active, Some(parent));
        state.forget(parent);
        assert!(state.children.is_empty());
        assert!(state.locate(child).is_none());
    }

    #[test]
    fn hosts_are_isolated_and_layout_survives_restart() {
        let mut state = State::default();
        let root = terminal(&mut state, 0, None);
        let other = terminal(&mut state, 0, None);
        let remote = terminal(&mut state, 23, None);
        let split = terminal(&mut state, 0, Some((root, Axis::Y)));
        state.active = Some(split);
        state.zoom = Some(split);
        state.panes.get_mut(&split).unwrap().draft = "中文输入".into();
        let mut state: State =
            serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        assert_eq!(state.spaces.len(), 2);
        assert_eq!(state.panes[&split].draft, "中文输入");
        assert_eq!(state.layout(split).unwrap().leaves(), vec![root, split]);
        assert_eq!(state.layout(remote).unwrap().leaves(), vec![remote]);
        state.forget(split);
        assert_eq!(state.zoom, None);
        assert_eq!(state.active, Some(root));
        state.forget(root);
        assert_eq!(state.active, Some(other));
        state.forget(other);
        assert_eq!(state.active, Some(remote));
        assert_eq!(state.spaces.len(), 2);
    }

    #[test]
    fn move_across_hosts_then_undock_keeps_the_original_sessions() {
        let mut s = State::default();
        let local = terminal(&mut s, 0, None);
        let remote = terminal(&mut s, 23, None);
        let sibling = terminal(&mut s, 23, Some((remote, Axis::Y)));
        let original = s.panes.get_mut(&remote).unwrap();
        original.draft = "unsent".into();
        original.recipient = Some(local);
        let remote_folder = s.locate(remote).unwrap().0;
        assert!(s.dock_pane(remote, local, Axis::X, true));
        assert_eq!(s.layout(local).unwrap().leaves(), [remote, local]);
        assert_eq!(s.layout(sibling).unwrap().leaves(), [sibling]);
        let other = terminal(&mut s, 0, Some((local, Axis::X)));
        assert_eq!(s.layout(local).unwrap().leaves(), [remote, local, other]);
        assert!(s.dock_pane(local, remote, Axis::X, true));
        assert_eq!(s.layout(other).unwrap().leaves(), [local, remote, other]);
        assert_eq!(s.tabs_in(s.locate(local).unwrap().0).len(), 1);
        s.active = Some(remote);
        s.zoom = Some(remote);
        let mut s: State = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert!(s.undock_pane(remote));
        assert!(!s.undock_pane(remote));
        assert_eq!(s.active, Some(remote));
        assert_eq!(s.zoom, None);
        assert_eq!(s.panes.len(), 4);
        assert_eq!(s.locate(remote).unwrap().0, remote_folder);
        assert_eq!(s.tabs_in(remote_folder), [vec![remote], vec![sibling]]);
        assert_eq!(s.panes[&remote].host, 23);
        assert_eq!(s.panes[&remote].address, format!("t{remote}"));
        assert_eq!(s.panes[&remote].draft, "unsent");
        assert_eq!(s.panes[&remote].recipient, Some(local));
        assert_eq!(s.layout(remote).unwrap().leaves(), [remote]);
        assert_eq!(s.layout(other).unwrap().leaves(), [local, other]);
        s.forget(local);
        assert_eq!(s.layout(other).unwrap().leaves(), [other]);
        assert!(s.docked.is_empty());
    }

    #[test]
    fn restart_recovers_unacknowledged_messages_without_replaying_removed_hosts() {
        let mut state = State::default();
        let local = terminal(&mut state, 0, None);
        let removed = terminal(&mut state, 42, None);
        let keep = terminal(&mut state, 43, None);
        for (id, to) in [(local, removed), (removed, keep), (keep, local)] {
            let msg = state.message(id, Some(to), "unsure".into());
            state.pending_messages.insert(id, msg);
        }
        state.remove_host_messages(42);
        let mut restored: State =
            serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        restored.recover_messages();
        assert_eq!(restored.unsent.len(), 1);
        assert_eq!(restored.unsent[0].source, keep);
        assert!(restored.pending_messages.is_empty());
    }

    #[test]
    fn remove_host_after_closing_panes_purges_only_related_messages() {
        let mut state = State::default();
        let local = terminal(&mut state, 0, None);
        let source = terminal(&mut state, 42, None);
        let destination = terminal(&mut state, 42, None);
        let other = terminal(&mut state, 43, None);
        // Older workspaces only have pane IDs. Bind them while the pane metadata exists.
        let legacy = |src: u64, to: Option<u64>, title: &str| {
            serde_json::from_value::<Unsent>(serde_json::json!({
                "source":src,"recipient":to,"text":title,"error":"unknown"
            }))
            .unwrap()
        };
        state
            .unsent
            .push_back(legacy(source, Some(local), "remote source"));
        state
            .unsent
            .push_back(legacy(local, Some(destination), "remote target"));
        state.unsent.push_back(legacy(local, Some(other), "keep"));
        state
            .unsent
            .push_back(legacy(990, None, "unknown ownership"));
        state.recover_messages();
        state
            .pending_messages
            .insert(100, legacy(source, None, "queued"));
        state
            .pending_messages
            .insert(101, legacy(local, Some(destination), "directed"));
        state
            .pending_messages
            .insert(102, legacy(local, Some(other), "unrelated"));
        state.panes.get_mut(&local).unwrap().draft = "local edit".into();
        state.panes.get_mut(&local).unwrap().recipient = Some(destination);
        state.forget(source);
        state.forget(destination);
        let mut state: State =
            serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        let pending = std::sync::Arc::downgrade(&state.pending_messages[&101].pending);
        state.remove_host_messages(42);
        assert!(pending.upgrade().is_none());
        assert_eq!(
            state
                .unsent
                .iter()
                .map(|m| m.text.as_str())
                .collect::<Vec<_>>(),
            ["keep", "unknown ownership"]
        );
        assert_eq!(
            state.pending_messages.keys().copied().collect::<Vec<_>>(),
            [102]
        );
        assert_eq!(state.panes[&local].draft, "local edit");
        assert_eq!(state.panes[&local].recipient, Some(destination));
    }

    #[test]
    fn draft_restore_checks_both_hosts_and_does_not_replace_an_edit() {
        let mut state = State::default();
        let source = terminal(&mut state, 0, None);
        let destination = terminal(&mut state, 42, None);
        let original = state.message(source, Some(destination), "draft".into());
        assert!(original.can_restore(&state.panes));
        state.panes.get_mut(&source).unwrap().draft = "new".into();
        assert!(!original.can_restore(&state.panes));
        state.panes.get_mut(&source).unwrap().draft.clear();
        state.panes.get_mut(&source).unwrap().host = 43;
        assert!(!original.can_restore(&state.panes));
        state.panes.get_mut(&source).unwrap().host = 0;
        state.panes.get_mut(&destination).unwrap().host = 43;
        assert!(!original.can_restore(&state.panes));
        state.unsent.push_back(original);
        state.remove_host_messages(43);
        assert_eq!(state.unsent.len(), 1);
        state.remove_host_messages(42);
        assert!(state.unsent.is_empty());
    }

    #[test]
    fn drafts_remember_both_hosts_if_source_and_recipient_disappear_together() {
        let mut state = State::default();
        let local = terminal(&mut state, 0, None);
        let destination = terminal(&mut state, 42, None);
        let keep = terminal(&mut state, 0, None);
        state.panes.get_mut(&local).unwrap().draft = "to remote".into();
        state.panes.get_mut(&local).unwrap().recipient = Some(destination);
        state.panes.get_mut(&keep).unwrap().draft = "keep".into();
        let gone = [destination, local, keep];
        let drafts = state.take_unmatched_drafts(&gone);
        for id in gone {
            state.forget(id);
        }
        assert_eq!(drafts[0].source_host, Some(0));
        assert_eq!(drafts[0].recipient_host, Some(42));
        assert!(!drafts[0].can_restore(&state.panes));
        state.unsent.extend(drafts);
        let mut state: State =
            serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        state.remove_host_messages(42);
        assert_eq!(state.unsent.len(), 1);
        assert_eq!(state.unsent[0].text, "keep");
    }
}
