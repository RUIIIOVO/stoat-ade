use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub host: String,
    pub kind: String,
    pub status: String,
    pub online: bool,
    pub unread: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub role: String,
    pub text: String,
    pub detail: String,
    pub added: Option<usize>,
    pub removed: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Preferences {
    pub language: String,
    pub theme: String,
    pub chat_size: u8,
    pub terminal_size: u8,
    pub send_on_enter: bool,
    pub line_height: f32,
    pub cursor: String,
    pub ligatures: bool,
    pub restore: bool,
    pub confirm: bool,
    pub start_terminal: bool,
    pub default_agents: std::collections::BTreeMap<String, String>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: "auto".into(),
            theme: "auto".into(),
            chat_size: 16,
            terminal_size: 14,
            send_on_enter: false,
            line_height: 1.5,
            cursor: "block".into(),
            ligatures: false,
            restore: true,
            confirm: true,
            start_terminal: false,
            default_agents: Default::default(),
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Run {
    pub start: usize,
    pub end: usize,
    pub fg: i32,
    pub bg: i32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
}
impl Run {
    pub fn same_style(&self, other: &Self) -> bool {
        self.fg == other.fg
            && self.bg == other.bg
            && self.bold == other.bold
            && self.italic == other.italic
            && self.underline == other.underline
            && self.inverse == other.inverse
    }
}

/// Only the paired device sees the captured text. The exact target key
/// includes the terminal creation time, so a reused address cannot match.
#[derive(Clone, Serialize, Deserialize)]
pub struct Delivery {
    pub ticket: u64,
    pub target: String,
    pub caption: String,
    pub text: String,
}

#[derive(Serialize)]
pub struct DraftPreview {
    pub id: String,
    pub text: String,
}

/// Public account details only. OAuth credentials, tickets and account IDs
/// are kept out of the state observed by the native UI.
#[derive(Serialize, Default)]
pub struct AccountView {
    pub status: &'static str,
    pub message: &'static str,
    pub can_login: bool,
    pub can_retry: bool,
    pub can_logout: bool,
    pub busy: bool,
    pub retry: bool,
    pub email_hint: String,
    pub providers: Vec<String>,
    pub linkable: Vec<String>,
    pub link_provider: &'static str,
    pub link_code: String,
    pub email_enabled: bool,
    pub expires_at: u64,
}

#[derive(Serialize)]
pub struct VaultRequest {
    pub id: u64,
    pub op: &'static str,
}

#[derive(Serialize, Default)]
pub struct View {
    /// Next native wake for the terminal link only. Zero indicates a
    /// manually disconnected or background link, independent of account sync.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link_wake_ms: Option<u64>,
    /// Selected end-to-end path and home relay availability are independent.
    pub link: stoat_link::LinkStatus,
    pub relay_status: stoat_link::RelayStatus,
    pub account: AccountView,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_vault: Option<VaultRequest>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<Delivery>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recoverable: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<DraftPreview>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cloud: Option<super::sync::CloudView>,
    pub sync_login: String,
    pub sync_check: String,
    pub sync_signed_in: bool,
    pub sync_status: String,
    pub sync_preview: String,
    pub connection: String,
    pub computer: String,
    pub verification: String,
    pub relay_url: String,
    pub relay_target: String,
    /// A credential rotation is committed only after the native secure store
    /// acknowledges the replacement. Never put its bytes in observable UI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relay_save: Option<u64>,
    pub retry_at_ms: Option<u64>,
    pub retrying: bool,
    pub relay_updating: bool,
    pub official_relay: bool,
    pub busy: bool,
    pub error: String,
    pub secret: String,
    pub forget_secret: bool,
    pub sessions: Vec<Session>,
    pub hosts: Vec<stoat_link::Host>,
    pub active: String,
    pub choices: stoat_link::Choices,
    pub entries: Vec<Entry>,
    pub screen: String,
    pub cursor: i32,
    pub runs: Vec<Run>,
    pub draft: String,
    pub recipient: String,
    pub terminal: bool,
    pub terminal_ready: bool,
    pub confirm_close: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub close_prompt: Option<stoat_link::ClosePrompt>,
    pub agents: Vec<String>,
    pub prefs: Preferences,
    pub revision: u64,
}

#[derive(Deserialize)]
pub(crate) struct Envelope {
    pub if_revision: Option<u64>,
    pub expected: Option<String>,
    pub expected_recipient: Option<String>,
    #[serde(flatten)]
    pub command: Command,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Command {
    SyncForeground {
        active: bool,
        #[serde(default)]
        suspend: bool,
    },
    SyncCloud {
        epoch: u64,
        request: super::sync::CloudAction,
    },
    SyncSettings {
        action: String,
        #[serde(default)]
        value: String,
    },
    Poll,
    NetworkChange,
    ReviewDraft {
        id: String,
        #[serde(default)]
        discard: bool,
    },
    Locale {
        language: String,
    },
    ConfirmRelay,
    ImportRelay {
        config: String,
    },
    RenewRelay {
        config: String,
    },
    RelaySaved {
        id: u64,
        success: bool,
    },
    ClearRelay,
    Pair {
        code: String,
    },
    Restore {
        secret: String,
    },
    Reconnect,
    Disconnect,
    Forget,
    ClearError,
    Select {
        id: String,
    },
    Search {
        text: String,
    },
    Draft {
        text: String,
    },
    Send {
        text: String,
    },
    OpenDelivery {
        ticket: u64,
    },
    DismissDelivery {
        ticket: u64,
    },
    Recipient {
        id: String,
    },
    Write {
        text: String,
    },
    Resize {
        cols: u16,
        rows: u16,
    },
    Interrupt,
    Approve {
        allow: bool,
    },
    Configure {
        model: String,
        effort: String,
    },
    ToggleView,
    Open {
        kind: String,
        cwd: String,
        host: Option<String>,
        terminal: Option<bool>,
    },
    Rename {
        title: String,
    },
    Split {
        axis: String,
        kind: String,
    },
    Close {
        #[serde(default)]
        confirmed: bool,
    },
    Prefs {
        prefs: Preferences,
    },
}
