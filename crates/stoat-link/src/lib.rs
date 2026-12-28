//! Authenticated, device-bound remote access to explicitly shared Stoat terminals.
use serde::{Deserialize, Serialize};

pub mod continuity;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PaneId {
    pub address: String,
    pub created_ms: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pane {
    pub id: PaneId,
    #[serde(default)]
    pub previous: Option<PaneId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<PaneId>,
    pub cwd: String,
    pub title: String,
    pub agent: Option<String>,
    pub status: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Host {
    pub name: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub default_agent: Option<String>,
    pub online: bool,
    pub agents: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Entry {
    User(String),
    Reply(String),
    Thinking(String),
    Tool { command: String, output: String },
    File { path: String, diff: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Request {
    List,
    Read {
        pane: PaneId,
        lines: u32,
    },
    /// The caller already has the displayed transcript for this pane.
    ReadUpdates {
        pane: PaneId,
        lines: u32,
    },
    Conversation {
        pane: PaneId,
        #[serde(default)]
        include_draft: bool,
        incremental: bool,
    },
    Configure {
        pane: PaneId,
        model: String,
        effort: String,
    },
    Send {
        pane: PaneId,
        expected_agent: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_editor: Option<String>,
        text: String,
    },
    Keys {
        pane: PaneId,
        keys: Vec<String>,
    },
    Interrupt {
        pane: PaneId,
    },
    Launch {
        host: Option<String>,
        cwd: Option<String>,
        agent: Option<String>,
    },
    Split {
        pane: PaneId,
        axis: String,
        agent: Option<String>,
    },
    Rename {
        pane: PaneId,
        title: String,
    },
    Close {
        pane: PaneId,
        /// Only the destructive dialog's action sets this. The task
        /// preference is independent and cannot waive editor checks.
        #[serde(default)]
        confirmed: bool,
        /// Absent on older phones where "confirmed" also meant opt-out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        confirm_task: Option<bool>,
    },
    Attach {
        pane: PaneId,
        cols: u16,
        rows: u16,
    },
    Poll {
        pane: PaneId,
    },
    Write {
        pane: PaneId,
        bytes: Vec<u8>,
    },
    WriteEcho {
        pane: PaneId,
        bytes: Vec<u8>,
    },
    Resize {
        pane: PaneId,
        cols: u16,
        rows: u16,
    },
    Detach,
    Disconnect,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseInput {
    Empty,
    Draft,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosePrompt {
    pub task: bool,
    pub input: CloseInput,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Response {
    ConfirmClose(ClosePrompt),
    Sessions {
        #[serde(default)]
        close_guard: bool,
        panes: Vec<Pane>,
        hosts: Vec<Host>,
    },
    Content {
        text: String,
        entries: Vec<Entry>,
    },
    Screen {
        text: String,
    },
    Conversation {
        entries: Option<Vec<Entry>>,
        choices: Choices,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        native_draft: Option<String>,
        waiting: bool,
    },
    Created {
        pane: Box<Pane>,
    },
    Output {
        bytes: Vec<u8>,
    },
    Ok,
}

#[cfg(target_os = "android")]
pub use iroh::dns::install_android_jni_context;
mod client;
mod network;
mod relay;
mod transport;
pub use client::{Client, LinkMonitor};
pub use network::{LinkPath, LinkStatus, RelayNode, RelayState, RelayStatus};
pub use relay::{STOAT_RELAY, check_relay_config, relay_host};

#[cfg(feature = "desktop")]
pub mod desktop;

pub mod cloud;
pub mod diff;
pub mod preferences;
pub mod sync;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choices {
    pub models: Vec<Model>,
    pub model: String,
    pub effort: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    pub label: String,
    pub efforts: Vec<String>,
    pub default_effort: String,
}
impl Choices {
    pub fn current(&self) -> Option<&Model> {
        self.models.iter().find(|m| m.id == self.model)
    }
    pub fn allows(&self, model: &str, effort: &str) -> bool {
        self.models.iter().any(|m| {
            m.id == model
                && (m.efforts.iter().any(|e| e == effort)
                    || (effort.is_empty() && m.efforts.is_empty()))
        })
    }
}

// A per-pane, in-memory baseline. A late PTY frame can complete a handoff,
// but never overwrite edits typed in chat or a message addressed to a peer.
#[derive(Default, Clone)]
pub struct DraftMirror {
    pub original: Option<String>,
    pub pending: bool,
}

impl DraftMirror {
    pub fn capture(&mut self, local: &mut String, visible: String) -> bool {
        if !self.pending {
            return false;
        }
        let previous = self.original.as_deref().unwrap_or("");
        let edited_here = local != previous && *local != visible;
        if edited_here && (!local.is_empty() || visible == previous) {
            if visible.is_empty() {
                self.original = None;
            }
            self.pending = false;
            return false;
        }
        let changed = *local != visible;
        if changed {
            local.clone_from(&visible);
        }
        self.original = (!visible.is_empty()).then_some(visible);
        changed
    }
}

#[cfg(test)]
#[test]
fn delayed_terminal_echo_respects_local_edits() {
    let mut mirror = DraftMirror {
        pending: true,
        ..Default::default()
    };
    let mut draft = String::new();
    assert!(mirror.capture(&mut draft, "first".into()));
    assert!(mirror.capture(&mut draft, "first edit".into()));
    assert!(!mirror.capture(&mut draft, "first edit".into()));
    draft.push('!');
    assert!(!mirror.capture(&mut draft, "first edit".into()));
    assert_eq!(draft, "first edit!");
    assert_eq!(mirror.original.as_deref(), Some("first edit"));
    draft.clear();
    mirror.pending = true;
    assert!(!mirror.capture(&mut draft, "first edit".into()));
    assert!(draft.is_empty());
}
