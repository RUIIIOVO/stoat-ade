//! A child is a separate workspace tab, never another owner of the parent's PTY.
use super::{Kind, Layout, State};
use crate::conversation::{AgentState, Entry};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct Subagent {
    pub parent: u64,
    pub key: String,
    pub name: String,
    pub state: AgentState,
    // Native logs own all conversation content, including tool results.
    #[serde(skip)]
    pub details: String,
}

impl State {
    pub fn child_id(&self, parent: u64, key: &str) -> Option<u64> {
        self.children
            .iter()
            .find(|(_, child)| child.parent == parent && child.key == key)
            .map(|(&id, _)| id)
    }

    pub(super) fn sync_children(&mut self, parent: u64, entries: &[Entry]) {
        let Some(pane) = self.panes.get(&parent) else {
            return;
        };
        if pane.host != 0
            || pane.shell
            || pane.launch_id.is_none()
            || !matches!(pane.kind, Kind::Codex | Kind::Claude | Kind::Pi)
        {
            return;
        }
        let Some((space, index)) = self.locate(parent) else {
            return;
        };
        for entry in entries {
            let Entry::Agent {
                id: key,
                name,
                state,
                details,
            } = entry
            else {
                continue;
            };
            if key.is_empty() || key.len() > 256 {
                continue;
            }
            let name = name.strip_prefix("/root/").unwrap_or(name);
            let name: String = name
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(160)
                .collect();
            if name.is_empty() {
                continue;
            }
            let id = if let Some(id) = self.child_id(parent, key) {
                id
            } else {
                let id = self.next_id();
                let tabs = &mut self.spaces[space].tabs;
                let sibling_count = tabs[index + 1..]
                    .iter()
                    .take_while(|tab| match tab {
                        Layout::Pane(k) => self.children.get(k).is_some_and(|c| c.parent == parent),
                        _ => false,
                    })
                    .count();
                let at = index + 1 + sibling_count;
                tabs.insert(at, Layout::Pane(id));
                id
            };
            self.children.insert(
                id,
                Subagent {
                    parent,
                    key: key.clone(),
                    name,
                    state: *state,
                    details: details.chars().take(64 * 1024).collect(),
                },
            );
        }
    }
    pub(super) fn clear_children(&mut self, parent: u64) {
        let ids: Vec<_> = self
            .children
            .iter()
            .filter_map(|(&id, c)| (c.parent == parent).then_some(id))
            .collect();
        for id in ids {
            self.children.remove(&id);
            self.forget(id);
        }
    }
}
