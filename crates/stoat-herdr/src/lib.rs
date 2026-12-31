//! Platform-independent Herdr Core client. A transport owns no terminal lifetime.
//! All RPCs are synchronous for use on a background worker. Clones multiplex the
//! same relay. On disconnect, discard the client, reconnect and list live terminals.
mod close;
mod configure;
mod delivery;
mod discovery;
mod editor;
pub use close::{CloseIntent, CloseWarning};
pub use discovery::{AGENT_IDS, CORE_NOT_FOUND, INVALID_CORE_PATH, INVALID_SESSION};
pub use editor::{Editor, claude_suggestion, editor};
mod model;
mod permission;
pub use permission::Permission;
mod recovery;
mod sessions;
mod wire;

pub use model::{Foreground, Machine, Snapshot, Status, Terminal};
pub use sessions::CodexResume;
pub use wire::Attachment;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::sync::{Arc, mpsc::Receiver};

#[derive(Clone)]
pub struct Client {
    transport: Arc<wire::Transport>,
    session: String,
}

fn decode<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| format!("Herdr response: {e}"))
}

fn labels() -> Value {
    json!({"stoat":"1"})
}

impl Client {
    pub fn connect() -> Result<Self, String> {
        Self::connect_session(
            &std::env::var("STOAT_HERDR_SESSION").unwrap_or_else(|_| "stoat".into()),
        )
    }

    pub fn connect_session(session: &str) -> Result<Self, String> {
        Ok(Self {
            transport: wire::Transport::connect(discovery::bridge(session)?)?,
            session: session.to_owned(),
        })
    }

    fn rpc(&self, method: &str, params: Value) -> Result<Value, String> {
        self.transport.rpc(method, params)
    }

    /// Cancel all operations on this dedicated stdio bridge. The Core server
    /// and its live terminals are unaffected. Discard this client after calling.
    pub fn disconnect(&self) {
        self.transport.disconnect();
    }

    pub fn agents(&self, on: Option<&str>) -> Result<Vec<String>, String> {
        let found = self.installed(on)?;
        Ok(AGENT_IDS
            .iter()
            .copied()
            .filter(|a| found.contains_key(*a))
            .map(str::to_owned)
            .collect())
    }

    pub fn list(&self) -> Result<Snapshot, String> {
        let _lock = configure::SWITCH.lock().unwrap();
        self.list_locked()
    }

    fn list_locked(&self) -> Result<Snapshot, String> {
        let mut snapshot: Snapshot =
            decode(self.rpc("terminal.list", json!({"labels":labels()}))?)?;
        snapshot
            .terminals
            .retain(|t| t.state == "live" && t.labels.get("stoat").is_some_and(|v| v == "1"));
        for t in &mut snapshot.terminals {
            self.normalize_and_pin(t);
        }
        Ok(snapshot)
    }

    fn normalize_and_pin(&self, t: &mut Terminal) {
        t.normalize();
        if let Some(id) = &t.thread
            && t.labels.get("stoat-thread") != Some(id)
        {
            // Preserve the complete native ID before Codex replaces it with
            // a generated chat title. A missing label leaves the native view.
            if self
                .rpc(
                    "terminal.label",
                    json!({"terminal":t.address,"labels":{"stoat-thread":id}}),
                )
                .is_ok()
            {
                t.labels.insert("stoat-thread".into(), id.clone());
            }
        }
    }

    /// Coalesced invalidation notices. Refresh the authoritative list after each notice.
    pub fn subscribe(&self) -> Result<Receiver<()>, String> {
        self.transport.subscribe(labels())
    }

    pub fn run(
        &self,
        on: Option<&str>,
        cwd: Option<&str>,
        agent: Option<&str>,
        cols: u16,
        rows: u16,
    ) -> Result<Terminal, String> {
        self.run_pane(on, cwd, agent, (cols, rows), None, None)
    }

    /// Start the native picker in its own process. Interactive /resume can
    /// keep the original writer locked even after switching conversations.
    pub fn codex_history(&self, cwd: &str) -> Result<Terminal, String> {
        let bin = self
            .installed(None)?
            .remove("codex")
            .ok_or("Codex not found in Herdr Core PATH")?;
        let mut argv = vec![bin];
        let mut meta = labels();
        meta["stoat-agent"] = json!("codex");
        sessions::identify_launch("codex", &mut argv, Some(cwd), &mut meta);
        argv.push("resume".into());
        self.create_terminal(None, Some(cwd), argv, (96, 28), meta)
    }

    /// Keep the relationship in the same terminal.run request as creation.
    /// A simultaneous desktop refresh can never see an unlabelled split.
    pub fn split(
        &self,
        source: &Terminal,
        axis: &str,
        agent: Option<&str>,
        cols: u16,
        rows: u16,
    ) -> Result<Terminal, String> {
        if !matches!(axis, "right" | "down") {
            return Err("invalid: unknown split axis".into());
        }
        let host = source.address.split_once('/').map(|(host, _)| host);
        let cwd = source
            .foreground
            .as_ref()
            .map(|fg| fg.cwd.as_str())
            .filter(|cwd| !cwd.is_empty())
            .unwrap_or(&source.cwd);
        self.run_pane(
            host,
            Some(cwd),
            agent,
            (cols, rows),
            Some((source, axis)),
            None,
        )
    }

    /// An interactive resume has already moved the running CLI to the
    /// selected thread. Only the original pane needs a new process.
    pub fn reopen_codex(
        &self,
        cwd: &str,
        previous: Option<&str>,
        size: (u16, u16),
    ) -> Result<Terminal, String> {
        if !std::path::Path::new(cwd).is_absolute() || !std::path::Path::new(cwd).is_dir() {
            return Err("Original workspace directory is unavailable".into());
        }
        // An empty, never-submitted Codex session has no rollout to resume.
        let previous =
            previous.filter(|id| id.len() == 36 && sessions::recorded_thread(id).is_some());
        self.run_pane(None, Some(cwd), Some("codex"), size, None, previous)
    }

    fn run_pane(
        &self,
        on: Option<&str>,
        cwd: Option<&str>,
        agent: Option<&str>,
        size: (u16, u16),
        split: Option<(&Terminal, &str)>,
        resume: Option<&str>,
    ) -> Result<Terminal, String> {
        let (cols, rows) = size;
        let mut argv = match agent {
            None => Vec::new(),
            Some(name) if AGENT_IDS.contains(&name) => vec![
                self.installed(on)?
                    .remove(name)
                    .ok_or_else(|| format!("{name} not found in Herdr Core PATH"))?,
            ],
            Some(_) => return Err("Unsupported agent".into()),
        };
        let home = if on.is_none() {
            std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).ok()
        } else {
            None
        };
        let cwd = cwd
            .filter(|s| !s.is_empty() && *s != "~")
            .or(home.as_deref());
        let mut launch_labels = labels();
        if let Some(name) = agent {
            launch_labels["stoat-agent"] = json!(name);
            if on.is_none() {
                sessions::identify_launch(name, &mut argv, cwd, &mut launch_labels);
            }
        }
        if let Some(id) = resume {
            argv.extend(["resume".to_owned(), id.to_owned()]);
            launch_labels["stoat-thread"] = json!(id);
        }
        if let Some((source, axis)) = split {
            let live = self.list()?.terminals.into_iter().any(|t| {
                t.address == source.address
                    && t.created_ms == source.created_ms
                    && t.reason.is_none()
            });
            if !live {
                return Err("missing: split source closed or unavailable".into());
            }
            launch_labels["stoat-split-address"] = json!(source.address);
            launch_labels["stoat-split-created"] = json!(source.created_ms.to_string());
            launch_labels["stoat-split-axis"] = json!(axis);
        }
        self.create_terminal(on, cwd, argv, (cols, rows), launch_labels)
    }

    pub fn run_local_shell(
        &self,
        cwd: &str,
        shell: &str,
        size: (u16, u16),
    ) -> Result<Terminal, String> {
        self.create_terminal(None, Some(cwd), vec![shell.to_owned()], size, labels())
    }

    fn create_terminal(
        &self,
        on: Option<&str>,
        cwd: Option<&str>,
        argv: Vec<String>,
        (cols, rows): (u16, u16),
        launch_labels: Value,
    ) -> Result<Terminal, String> {
        let mut t: Terminal = decode(self.rpc(
            "terminal.run",
            json!({
                "argv":argv, "on":on, "cwd":cwd,
                "size":{"cols":cols,"rows":rows}, "keep":true,
                "no_parent":true, "no_notify":true, "labels":launch_labels,
            }),
        )?)?;
        self.normalize_and_pin(&mut t);
        Ok(t)
    }

    pub fn attach(&self, id: &str, cols: u16, rows: u16) -> Result<Attachment, String> {
        self.attach_with_history(id, cols, rows, 1000)
    }

    pub fn attach_with_history(
        &self,
        id: &str,
        cols: u16,
        rows: u16,
        history: u16,
    ) -> Result<Attachment, String> {
        self.transport.attach(id, cols, rows, history, None)
    }

    /// Wake an external event loop on output or closure. The wake function runs on
    /// the connection thread: enqueue a nonblocking signal only, never call RPCs.
    pub fn attach_with_waker(
        &self,
        id: &str,
        cols: u16,
        rows: u16,
        on_ready: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Attachment, String> {
        self.transport.attach(id, cols, rows, 1000, Some(on_ready))
    }

    pub fn read(&self, id: &str, lines: usize) -> Result<String, String> {
        let mut result = self.rpc("terminal.read", json!({"terminal":id,"lines":lines}))?;
        decode(result["text"].take())
    }

    /// One submission path for desktop and mobile chat. Do not combine the
    /// message with an in-progress native edit or answer an interactive menu.
    pub fn send_message(
        &self,
        terminal: &Terminal,
        text: &str,
        require_idle: bool,
        expected_editor: Option<&str>,
    ) -> Result<(), String> {
        // A prompt submitted during startup can trigger auto-naming before
        // the first full UUID reaches the desktop's normal refresh loop.
        let refreshed = if terminal.awaiting_codex_title() {
            let mut current = terminal.clone();
            for _ in 0..12 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                current = decode(self.rpc("terminal.get", json!({"terminal":terminal.address}))?)?;
                self.normalize_and_pin(&mut current);
                if current.created_ms != terminal.created_ms
                    || current.agent != terminal.agent
                    || current.state != "live"
                {
                    return Err("missing: agent changed during startup".into());
                }
                if !current.awaiting_codex_title()
                    || current
                        .status
                        .as_ref()
                        .is_some_and(|s| s.state == "blocked")
                {
                    break;
                }
            }
            Some(current)
        } else {
            None
        };
        let terminal = refreshed.as_ref().unwrap_or(terminal);
        if terminal.agent.is_none()
            || terminal.status.as_ref().is_some_and(|s| {
                matches!(
                    s.state.as_str(),
                    "working" | "running" | "waiting" | "blocked"
                )
            })
        {
            return Err("blocked: agent is busy or waiting for input".into());
        }
        let _delivery = self.begin_delivery(terminal)?;
        let start = std::time::Instant::now();
        let mut retried = false;
        loop {
            // A concurrent model change or recovered shell may have replaced
            // the original process while this message waited in the queue.
            let mut live: Terminal =
                decode(self.rpc("terminal.get", json!({"terminal":terminal.address}))?)?;
            live.normalize();
            if live.state != "live"
                || live.address != terminal.address
                || live.created_ms != terminal.created_ms
                || live.agent != terminal.agent
                || (terminal.thread.is_some() && live.thread != terminal.thread)
                || live.labels.get("stoat-agent") != terminal.labels.get("stoat-agent")
                || live.labels.get("stoat-log") != terminal.labels.get("stoat-log")
            {
                return Err("missing: selected agent changed".into());
            }
            if live.has_active_task() {
                return Err("blocked: agent is busy or waiting for input".into());
            }
            let require_idle =
                require_idle || live.agent.as_ref() != live.labels.get("stoat-agent");
            if live.agent.as_deref() == Some("claude")
                && claude_login_required(&self.read(&live.address, 0)?)
            {
                return Err("login: Claude Code is signed out".into());
            }
            let native = match self.submission_input(&live) {
                Err(e)
                    if live.launch_id().is_some()
                        && matches!(live.agent.as_deref(), Some("codex" | "claude" | "pi"))
                        && e == "editor: cannot identify native input"
                        && start.elapsed() < std::time::Duration::from_secs(3) =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    continue;
                }
                result => result?,
            };
            if let Some(expected) = expected_editor.filter(|text| !text.is_empty()) {
                if !require_idle && native.as_deref() == Some(expected) {
                    return self.submit_edit(&live, expected, text);
                }
                return Err("draft: terminal draft has changed".into());
            }
            if native.as_deref() != Some("") {
                return Err("draft: the terminal has unsent text".into());
            }
            if require_idle {
                return self.send_idle(&terminal.address, text);
            }
            let result = self.send(&terminal.address, text);
            // Core explicitly guarantees no bytes were typed on this response.
            // Never retry timeouts, unknown results or an edit already submitted.
            if !retried
                && matches!(live.agent.as_deref(), Some("codex" | "claude" | "pi"))
                && live.launch_id().is_some()
                && result
                    .as_ref()
                    .is_err_and(|e| delivery::startup_refusal(e, &terminal.address))
            {
                retried = true;
                std::thread::sleep(std::time::Duration::from_millis(200));
                continue;
            }
            return result;
        }
    }

    /// Core pastes exactly this text and presses Enter. Omit caller (no agent tags)
    /// and force (never answer a blocked program through a conversational send).
    pub fn send(&self, id: &str, text: &str) -> Result<(), String> {
        self.rpc("terminal.send", json!({"terminal":id,"text":text}))
            .map(drop)
    }

    /// Ask Core to recheck the target's state immediately before delivery.
    pub fn send_idle(&self, id: &str, text: &str) -> Result<(), String> {
        self.rpc(
            "terminal.send",
            json!({"terminal":id,"text":text,"if":"idle"}),
        )
        .map(drop)
    }

    pub fn keys(&self, id: &str, keys: &[&str]) -> Result<(), String> {
        self.rpc("terminal.keys", json!({"terminal":id,"keys":keys}))
            .map(drop)
    }

    pub fn interrupt(&self, id: &str) -> Result<(), String> {
        let reply = self.rpc("terminal.interrupt", json!({"terminal":id,"timeout":3}))?;
        if reply["outcome"] == "still_working" {
            return Err("The program is still working after interrupt".into());
        }
        Ok(())
    }

    pub fn label(&self, id: &str, key: &str, value: &str) -> Result<(), String> {
        if key == "stoat" || key.starts_with("stoat-") {
            return Err("Reserved terminal label".into());
        }
        self.rpc(
            "terminal.label",
            json!({"terminal":id,"labels":{(key):value}}),
        )
        .map(drop)
    }

    pub fn kill(&self, id: &str) -> Result<(), String> {
        // Auto-removing a terminal races Core's final kill response. Remove it
        // explicitly once Core has confirmed the program finished.
        let result = self.rpc("terminal.kill", json!({"terminal":id}))?;
        if result["state"] != "finished" {
            return Err("Herdr has not confirmed that the terminal stopped".into());
        }
        self.rpc("terminal.rm", json!({"terminal":id})).map(drop)
    }

    pub fn add_machine(&self, target: &str, name: Option<&str>) -> Result<Machine, String> {
        if target.trim().is_empty()
            || target.starts_with('-')
            || target.contains(char::is_whitespace)
        {
            return Err("Expected an SSH alias or user@host:port".into());
        }
        let machine: Machine = decode(self.rpc(
            "machine.add",
            json!({"target":target,"name":name,"session":self.session}),
        )?)?;
        self.list()?
            .machines
            .into_iter()
            .find(|live| live.id == machine.id)
            .ok_or_else(|| "Herdr did not report the new SSH connection".into())
    }

    pub fn reconnect(&self, name: &str) -> Result<(), String> {
        let machine: Machine = decode(self.rpc("machine.connect", json!({"machine":name}))?)?;
        if machine.state == "connected" {
            Ok(())
        } else {
            Err(machine.why.unwrap_or(machine.state))
        }
    }

    pub fn remove_machine(&self, name: &str) -> Result<(), String> {
        self.rpc("machine.rm", json!({"machine":name})).map(drop)
    }
}

/// Look at the live footer only: an earlier warning may still be visible in
/// scrollback, or quoted in a conversation after a successful resume.
pub fn codex_resume_locked(content: &str) -> bool {
    if !content.contains("retry") {
        return false;
    }
    let lines: Vec<_> = content
        .lines()
        .rev()
        .filter(|l| !l.trim().is_empty())
        .take(10)
        .collect();
    let tail = lines.into_iter().rev().collect::<String>();
    let compact: String = tail.chars().filter(|c| !c.is_whitespace()).collect();
    let Some((_, banner)) = compact.rsplit_once("Thisconversationisopeninanotherapp") else {
        return false;
    };
    !banner.contains('›')
        && banner.contains("retry")
        && (banner.contains("CloseitthereandpressRtocontinuehere.")
            || banner.contains("rtoretry")
            || banner.contains("rretryffork"))
}

/// Only recognise Claude's live two-choice startup dialog, never an arbitrary
/// permission request or a mention of the prompt in the transcript.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ClaudeFolderPrompt {
    pub temporary: bool,
    yes_first: bool,
    selected_first: bool,
}

pub fn claude_folder_prompt(
    status: Option<&Status>,
    screen: &str,
    cwd: &str,
) -> Option<ClaudeFolderPrompt> {
    if !status.is_some_and(|s| {
        s.app == "claude-code"
            && s.state == "blocked"
            && s.kind.as_deref() == Some("permission")
            && s.msg.eq_ignore_ascii_case("trust this folder")
    }) || cwd.is_empty()
    {
        return None;
    }
    let (before, dialog) = screen.rsplit_once("Trust this folder?")?;
    if !before.rsplit('\n').next()?.trim().is_empty()
        || !dialog.split('\n').next()?.trim().is_empty()
    {
        return None;
    }
    if !dialog.lines().any(|l| l.trim() == cwd) {
        return None;
    }
    let mut lines = dialog
        .lines()
        .rev()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if !lines
        .next()?
        .eq_ignore_ascii_case("enter to confirm · esc to cancel")
    {
        return None;
    }
    let second = lines.next()?;
    let first = lines.next()?;
    if first.starts_with('❯') == second.starts_with('❯') {
        return None;
    }
    let label = |s: &str| match s.trim_start_matches('❯').trim() {
        "Yes, I trust this folder" => Some(true),
        "No, exit" => Some(false),
        _ => None,
    };
    let yes_first = label(first)?;
    (yes_first != label(second)?).then_some(ClaudeFolderPrompt {
        temporary: dialog
            .lines()
            .any(|l| l.trim() != cwd && l.contains("this session only")),
        yes_first,
        selected_first: first.starts_with('❯'),
    })
}

impl Client {
    pub fn answer_claude_folder(
        &self,
        terminal: &Terminal,
        cwd: &str,
        launch_id: &str,
        prompt: ClaudeFolderPrompt,
        trust: bool,
    ) -> Result<(), String> {
        let _lock = configure::SWITCH.lock().unwrap();
        let changed = "Claude Code folder prompt changed";
        let address = &terminal.address;
        let read_prompt = || -> Result<ClaudeFolderPrompt, String> {
            // The terminal can change while the CLI is moving the selection.
            let mut live: Terminal =
                decode(self.rpc("terminal.get", json!({"terminal": address}))?)?;
            live.normalize();
            if live.address != *address
                || live.state != "live"
                || live.created_ms != terminal.created_ms
                || live.cwd != cwd
                || live.agent.as_deref() != Some("claude")
                || live.labels.get("stoat").map(String::as_str) != Some("1")
                || live.launch_id() != Some(launch_id)
            {
                return Err(changed.into());
            }
            let frame = self.rpc("terminal.read", json!({"terminal":address, "lines":0}))?;
            if !live.usable_screen(&frame) {
                return Err(changed.into());
            }
            let screen = frame["text"].as_str().ok_or(changed)?;
            claude_folder_prompt(live.status.as_ref(), screen, cwd).ok_or_else(|| changed.into())
        };
        if read_prompt()? != prompt {
            return Err(changed.into());
        }
        let want_first = prompt.yes_first == trust;
        if want_first != prompt.selected_first {
            self.keys(
                address,
                &[if prompt.selected_first { "down" } else { "up" }],
            )?;
            let expected = ClaudeFolderPrompt {
                selected_first: want_first,
                ..prompt
            };
            for _ in 0..12 {
                std::thread::sleep(std::time::Duration::from_millis(30));
                let current = read_prompt()?;
                if current == expected {
                    return self.keys(address, &["enter"]);
                }
                if current != prompt {
                    break;
                }
            }
            return Err(changed.into());
        }
        self.keys(address, &["enter"])
    }
}

/// Check the status line immediately above the live Claude editor. A
/// previous error in the conversation is not evidence of a signed-out CLI.
pub fn claude_login_required(screen: &str) -> bool {
    let mut lines = screen.trim_end().lines().rev();
    if !lines
        .by_ref()
        .take(7)
        .any(|line| line.trim().starts_with("────────"))
    {
        return false;
    }
    if !lines
        .by_ref()
        .take(12)
        .any(|line| line.trim_start().starts_with('❯'))
    {
        return false;
    }
    lines
        .next()
        .is_some_and(|line| line.trim().starts_with("────────"))
        && lines
            .next()
            .is_some_and(|line| line.trim().ends_with("Not logged in · run /login"))
}

/// Some native menus await user input even before OSC status is available.
/// Never infer a choice or send Enter from the chat composer while one is open.
pub fn interactive_prompt(content: &str) -> bool {
    codex_resume_locked(content)
        || (menu_visible(content) && editor::empty_editor_tail(content).is_none_or(menu_visible))
}

fn menu_visible(content: &str) -> bool {
    (content.contains("Choose how you want to use Codex")
        && content.contains("Sign in with ChatGPT"))
        || (content.contains("Do you trust the contents of this directory")
            && content.contains("Yes, proceed"))
        || (content.contains("Would you like to run the following command")
            && content.contains("Yes, proceed"))
        || ((content.contains("Select Model and Effort")
            || content.contains("Select Reasoning Effort"))
            && (content.contains("Esc")
                || content.contains("esc back")
                || content.contains("esc to")))
        || content.contains("Trust this folder?")
        || (content.contains("Choose a login method") && content.contains("OAuth"))
        || (content.contains("Select a model") && content.contains("Esc"))
        || (content.contains("Select model")
            && content.contains("enter to save")
            && content.contains("esc to cancel"))
        || (content.contains("No models available") && content.contains("/login"))
        || (content.contains("Do you want to proceed?") && content.contains("Esc"))
}

#[cfg(test)]
mod prompt_tests {
    use super::*;

    #[test]
    fn claude_restored_text_must_not_be_appended_to() {
        let claude_draft = |screen: &str| {
            editor("claude", screen)
                .and_then(|e| e.draft)
                .is_some_and(|text| !text.is_empty())
        };
        let bar = "─".repeat(96);
        let before = format!("❯ prior message\nresponse\n{bar}\n");
        let after = format!("\n{bar}\n  ⏸ manual mode on · ? for shortcuts");
        assert!(!claude_draft(&format!("{before}❯{after}")));
        assert!(!claude_draft(&format!("{before}❯   {after}")));
        assert!(claude_draft(&format!("{before}❯ qa-hold{after}")));
        assert!(claude_draft(&format!("{before}❯\n  第二行{after}")));
        assert!(!claude_draft("❯ old message\n────────"));
    }
    #[test]
    fn claude_auth_banner_must_be_attached_to_the_live_editor() {
        let login = "Not logged in · run /login";
        let input = "────────\n❯ Try a prompt\n────────\n  ? for shortcuts";
        assert!(claude_login_required(&format!("{login}\n{input}")));
        assert!(!claude_login_required(&format!(
            "{login}\nSigned in\n{input}"
        )));
        assert!(!claude_login_required(login));
        assert!(interactive_prompt(
            "Select model\n❯ 5. Haiku\nenter to save · esc to cancel"
        ));
    }
    #[test]
    fn native_menus_never_receive_chat_input() {
        assert!(interactive_prompt(
            "Choose how you want to use Codex\nSign in with ChatGPT"
        ));
        assert!(interactive_prompt("Trust this folder?"));
        assert!(!interactive_prompt(
            "• Trust this folder?\n› Ask Codex anything\n\nmodel · /tmp"
        ));
        assert!(interactive_prompt(
            "› Ask Codex anything\n\nmodel · /tmp\nTrust this folder?"
        ));
        assert!(interactive_prompt("Select Model and Effort · Esc"));
        assert!(!interactive_prompt("› ordinary user message"));
    }
}
