use crate::{
    layout::{Axis, Layout},
    settings::Settings,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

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
    pub created_ms: u64,
    pub cwd: String,
    pub title: String,
    pub kind: Kind,
    pub status: Status,
    pub cli: bool,
    pub read: bool,
    pub renamed: bool,
    pub draft: String,
    #[serde(skip)]
    pub mirror: stoat_link::DraftMirror,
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
    pub recipient: Option<u64>,
    pub text: String,
    pub error: String,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub settings: Settings,
    pub spaces: Vec<Space>,
    pub panes: BTreeMap<u64, Pane>,
    pub active: Option<u64>,
    pub zoom: Option<u64>,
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
    // Do not replay an uncertain submission. The process may have stopped
    // between Core accepting the message and the UI receiving its reply.
    pub fn recover_messages(&mut self) {
        self.unsent.extend(std::mem::take(&mut self.pending_messages).into_values());
    }
    pub fn remove_host_messages(&mut self, ids: &[u64]) {
        let keep = |m:&Unsent| !ids.contains(&m.source) && !m.recipient.is_some_and(|id| ids.contains(&id));
        self.unsent.retain(keep);
        self.pending_messages.retain(|_,m|keep(m));
        // Keep a stale recipient bound to any remaining draft; never silently
        // redirect that draft to its source pane.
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
    pub fn layout(&self, id: u64) -> Option<&Layout> {
        let (s, t) = self.locate(id)?;
        Some(&self.spaces[s].tabs[t])
    }
    pub fn place(&mut self, pane: Pane, parent: Option<u64>, split: Option<(u64, Axis)>) {
        let id = pane.id;
        let host = pane.host;
        let path = pane.cwd.clone();
        self.panes.insert(id, pane);
        if let Some((target, axis)) = split
            && let Some((s, t)) = self.locate(target)
        {
            let branch = self.next_id();
            self.spaces[s].tabs[t].split(target, id, branch, axis);
            return;
        }
        if let Some(space) = self.spaces.iter_mut().find(|s| {
            s.host == host && (parent == Some(s.id) || (parent.is_none() && s.path == path))
        }) {
            space.tabs.push(Layout::Pane(id));
        } else {
            let space_id = self.next_id();
            self.spaces.push(Space {
                id: space_id,
                host,
                name: directory_name(&path),
                name_locked: false,
                path,
                tabs: vec![Layout::Pane(id)],
            });
        }
    }
    pub fn forget(&mut self, id: u64) {
        self.panes.remove(&id);
        if let Some((s, t)) = self.locate(id) {
            let tabs = &mut self.spaces[s].tabs;
            let old = tabs.remove(t);
            let neighbor = old
                .neighbor(id, Axis::X, true)
                .or_else(|| old.neighbor(id, Axis::X, false))
                .or_else(|| old.neighbor(id, Axis::Y, true))
                .or_else(|| old.neighbor(id, Axis::Y, false));
            if let Some(rem) = old.remove(id) {
                tabs.insert(t, rem);
            }
            if self.active == Some(id) {
                self.active = neighbor
                    .or_else(|| tabs.get(t).or_else(|| tabs.last()).map(|v| v.leaves()[0]))
                    .or_else(|| self.panes.keys().next().copied());
            }
            if tabs.is_empty() {
                self.spaces.remove(s);
            }
        }
        if self.zoom == Some(id) {
            self.zoom = None;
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
            created_ms: id,
            cwd: "/work".into(),
            title: "sh".into(),
            status: Status::Idle,
            cli: true,
            read: false,
            renamed: false,
            draft: String::new(),
            mirror: Default::default(),
            recipient: None,
            shell: true,
        };
        state.place(pane, None, split);
        id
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
        assert_eq!(state.spaces.len(), 1);
    }

    #[test]
    fn restart_recovers_unacknowledged_messages_without_replaying_removed_hosts() {
        let mut state=State::default();
        for id in 1..=3 {
            state.pending_messages.insert(id,Unsent {source:id,recipient:Some(id+1),text:"unsure".into(),error:"unknown".into()});
        }
        state.remove_host_messages(&[2]);
        let mut restored: State=serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        restored.recover_messages();
        assert_eq!(restored.unsent.len(),1);
        assert_eq!(restored.unsent[0].source,3);
        assert!(restored.pending_messages.is_empty());
    }
}
