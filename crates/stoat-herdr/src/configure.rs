//! These CLIs expose per-session settings as launch options. Resume the exact
//! history without typing into the user's PTY or editing global preferences.
use super::*;
use std::{sync::Mutex, time::Duration};

pub(super) static SWITCH: Mutex<()> = Mutex::new(());

fn input_clear(agent: &str, screen: &str) -> bool {
    if screen.trim().is_empty() || interactive_prompt(screen) {
        return false;
    }
    if let Some(input) = editor(agent, screen) {
        return input.draft.as_deref() == Some("");
    }
    match agent {
        "claude" => false,
        "codex" => screen
            .lines()
            .rev()
            .find_map(|line| line.trim_start().strip_prefix('›'))
            .is_some_and(|text| {
                matches!(
                    text.trim(),
                    "" | "Ask Codex to do anything"
                        | "Ask Codex anything"
                        | "Ask Codex to do something"
                )
            }),
        "pi" => {
            let mut lines = screen
                .lines()
                .rev()
                .skip_while(|line| !line.contains("────────"));
            lines.next().is_some()
                && lines
                    .find(|l| !l.trim().is_empty())
                    .is_some_and(|l| l.contains("────────"))
        }
        _ => false,
    }
}

fn flags(
    t: &Terminal,
    model: &str,
    effort: &str,
    permission: Option<Permission>,
) -> Result<Vec<String>, String> {
    let history = t.transcript_path().filter(|p| {
        p.symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() > 0)
    });
    launch_flags(t, model, effort, permission, history.is_some())
}

// Recovery checks the exact same argv contract. A log file can appear after
// launch, so it supplies the mode recorded in the candidate's actual argv.
pub(super) fn launch_flags(
    t: &Terminal,
    model: &str,
    effort: &str,
    permission: Option<Permission>,
    recorded: bool,
) -> Result<Vec<String>, String> {
    let mut args = Vec::<String>::new();
    let log = t
        .labels
        .get("stoat-log")
        .filter(|v| uuid::Uuid::parse_str(v).is_ok())
        .ok_or("Unmanaged session")?;
    match t.agent.as_deref() {
        Some("codex") => {
            args.extend(["-c".into(), super::sessions::CODEX_TITLE.into()]);
            if let Some(id) = &t.thread {
                if recorded {
                    args.extend(["resume".into(), id.clone()])
                } else if t.argv.get(3).is_some_and(|s| s == "resume")
                    || t.status
                        .as_ref()
                        .is_some_and(|s| matches!(s.state.as_str(), "done" | "completed"))
                {
                    return Err("Could not identify the recorded conversation".into());
                }
            } else {
                return Err("Waiting for Codex session identity".into());
            }
        }
        Some("claude") => {
            args.push(if recorded { "--resume" } else { "--session-id" }.into());
            args.push(log.clone());
        }
        Some("pi") => {
            let path = t.transcript_path().ok_or("Missing Pi session")?;
            args.extend(["--session".into(), path.to_string_lossy().into_owned()]);
        }
        _ => return Err("Unmanaged agent".into()),
    }
    if !model.is_empty() {
        args.extend(["--model".into(), model.into()]);
    }
    if !effort.is_empty() {
        match t.agent.as_deref() {
            Some("codex") => {
                args.extend(["-c".into(), format!("model_reasoning_effort=\"{effort}\"")])
            }
            Some("pi") => args.extend(["--thinking".into(), effort.into()]),
            _ => args.extend(["--effort".into(), effort.into()]),
        }
    }
    if let Some(mode) = permission {
        mode.append(t.agent.as_deref().unwrap_or_default(), &mut args)?;
    }
    Ok(args)
}
impl Client {
    /// Earlier builds sometimes attached a read-only Codex viewer while the
    /// outgoing process was shutting down. Retry only that exact resume dialog.
    pub fn retry_stale_resume(&self, t: &Terminal) -> Result<(), String> {
        if t.agent.as_deref() != Some("codex")
            || t.previous().is_none()
            || t.labels.get("stoat-agent").map(String::as_str) != Some("codex")
            || t.argv.get(3).map(String::as_str) != Some("resume")
            || t.thread.is_none()
            || t.thread.as_ref() != t.argv.get(4)
            || t.thread.as_ref() != t.labels.get("stoat-thread")
        {
            return Ok(());
        }
        let _lock = SWITCH.lock().unwrap();
        let mut live: Terminal = decode(self.rpc("terminal.get", json!({"terminal":t.address}))?)?;
        live.normalize();
        if self.delivering(t)
            || live.created_ms != t.created_ms
            || live.state != "live"
            || live.thread != t.thread
            || live.agent != t.agent
            || live.argv != t.argv
            || live.labels.get("stoat-log") != t.labels.get("stoat-log")
            || live.status.as_ref().is_some_and(|s| {
                matches!(
                    s.state.as_str(),
                    "working" | "running" | "waiting" | "blocked"
                )
            })
        {
            return Ok(());
        }
        let screen = self.read(&t.address, 0)?;
        // Require the actual key legend as well as the lock message. Never send
        // Enter, fork a conversation or interact with a shell/approval prompt.
        if codex_resume_locked(&screen)
            && screen.lines().rev().take(3).any(|line| {
                let keys = line.split_whitespace().collect::<Vec<_>>();
                keys.starts_with(&["r", "retry", "f", "fork"])
            })
        {
            self.keys(&t.address, &["r"])?;
        }
        Ok(())
    }

    fn discard_candidate(&self, candidate: &Terminal, source: &Terminal) -> Result<(), String> {
        let mut current: Terminal =
            decode(self.rpc("terminal.get", json!({"terminal":candidate.address}))?)?;
        current.normalize();
        if current.address != candidate.address
            || current.created_ms != candidate.created_ms
            || current.argv != candidate.argv
            || current.previous() != Some((source.address.clone(), source.created_ms))
            || current.launch_id().is_none()
            || current.launch_id() != source.launch_id()
            || current.agent != source.agent
            || current.labels.get("stoat").map(String::as_str) != Some("pending")
        {
            return Err("Session changed during model selection".into());
        }
        if current.state == "finished" {
            self.rpc("terminal.rm", json!({"terminal":candidate.address}))
                .map(drop)
        } else if current.state == "live" && current.reason.is_none() && !current.has_active_task()
        {
            self.kill(&candidate.address)
        } else {
            Err("Session changed during model selection".into())
        }
    }

    fn clear_for_switch(&self, t: &Terminal, screen: &str) -> bool {
        let agent = t.agent.as_deref().unwrap_or_default();
        input_clear(agent, screen)
            || (agent == "claude"
                && editor(agent, screen)
                    .and_then(|edit| edit.draft)
                    .is_some_and(|draft| self.suggestion(t, &draft)))
    }

    fn idle_source(&self, t: &Terminal) -> Result<(), String> {
        let mut live: Terminal = decode(self.rpc("terminal.get", json!({"terminal":t.address}))?)?;
        self.normalize_and_pin(&mut live);
        if self.delivering(t)
            || live.address != t.address
            || live.created_ms != t.created_ms
            || live.state != "live"
            || live.reason.is_some()
            || live.agent != t.agent
            || live.thread != t.thread
            || live.labels.get("stoat-log") != t.labels.get("stoat-log")
            || live.labels.get("stoat-agent") != t.labels.get("stoat-agent")
            || live.labels.get("stoat").map(String::as_str) != Some("1")
            || live.argv != t.argv
            || live.status.as_ref().is_some_and(|s| {
                matches!(
                    s.state.as_str(),
                    "working" | "running" | "blocked" | "waiting"
                )
            })
        {
            return Err("Session changed or busy".into());
        }
        let screen = self.read(&t.address, 0)?;
        if !self.clear_for_switch(&live, &screen) {
            return Err("Finish the current prompt first".into());
        }
        Ok(())
    }
    pub fn configure(&self, t: &Terminal, model: &str, effort: &str) -> Result<(), String> {
        if model.is_empty() {
            return Err("Invalid model selection".into());
        }
        let mut mode = t.permission_override();
        if let Some(live) = t.recent_settings().2
            && !live.unrestricted()
        {
            // Respect restrictions chosen later in the terminal.
            mode = Some(live);
        }
        self.reconfigure(t, model, effort, mode)
    }

    pub fn set_permission(&self, t: &Terminal, mode: Permission) -> Result<(), String> {
        // A catalogue fallback is only a display suggestion. Pass through
        // CLI defaults unless an existing turn or launch supplied a model.
        let (actual, effort, _) = t.recent_settings();
        let model = actual
            .as_ref()
            .or_else(|| t.labels.get("stoat-model"))
            .map(String::as_str)
            .unwrap_or("");
        let effort = if model.is_empty() {
            ""
        } else {
            effort
                .as_ref()
                .or_else(|| t.labels.get("stoat-effort"))
                .map(String::as_str)
                .unwrap_or("")
        };
        self.reconfigure(t, model, effort, Some(mode))
    }

    fn reconfigure(
        &self,
        t: &Terminal,
        model: &str,
        effort: &str,
        permission: Option<Permission>,
    ) -> Result<(), String> {
        let Some(agent) = t
            .agent
            .as_deref()
            .filter(|a| Some(*a) == t.labels.get("stoat-agent").map(String::as_str))
        else {
            return Err("Unmanaged agent".into());
        };
        if t.launch_id().is_none()
            || (model.is_empty() && !effort.is_empty())
            || [model, effort].iter().any(|s| {
                s.starts_with('-')
                    || !s
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-._/:@[]".contains(&b))
            })
        {
            return Err("Invalid model selection".into());
        }
        let mut argv = vec![
            self.installed(None)?
                .remove(agent)
                .ok_or("Agent unavailable")?,
        ];
        self.idle_source(t)?;
        argv.extend(flags(t, model, effort, permission)?);
        let mut labels = t.labels.clone();
        labels.insert("stoat".into(), "pending".into());
        labels.insert("stoat-model".into(), model.into());
        labels.insert("stoat-effort".into(), effort.into());
        // Keep the original physical identity for clients upgrading from a
        // store which has never seen the stable launch UUID.
        let (address, created) = t
            .origin()
            .or_else(|| t.previous())
            .unwrap_or_else(|| (t.address.clone(), t.created_ms));
        labels.insert("stoat-origin".into(), address);
        labels.insert("stoat-origin-ms".into(), created.to_string());
        labels.insert("stoat-previous".into(), t.address.clone());
        labels.insert("stoat-previous-ms".into(), t.created_ms.to_string());
        if !argv.iter().any(|s| s == "resume") {
            labels.remove("stoat-thread");
        }
        // A recorded thread is exclusively owned by one CLI. Never start the
        // successor while the original process still holds the writer lock.
        let _lock = SWITCH.lock().unwrap();
        let _lease = self.switch_lease()?;
        // Animated gutters and warning counters change while the editor is
        // still empty. Recheck identity, status and draft, not painted pixels.
        self.idle_source(t)?;
        recovery::CHECK_PENDING.store(true, std::sync::atomic::Ordering::Relaxed);
        let closed = self.rpc("terminal.kill", json!({"terminal":t.address}))?;
        if closed["state"] != "finished" {
            return Err("Could not switch the active process".into());
        }
        // Core enforces uniqueness of names among live terminals. An RPC
        // timeout can leave a started process even before its reply arrives.
        let name = uuid::Uuid::new_v4().simple().to_string();
        let launch = |args: &[String],
                      labels: &std::collections::BTreeMap<String, String>|
         -> Result<Terminal, String> {
            decode(self.rpc(
                "terminal.run",
                json!({
                    "name":name,"argv":args,"cwd":t.cwd,"size":{"cols":t.cols.max(1),"rows":t.rows.max(1)},
                    "keep":true,"no_parent":true,"no_notify":true,"labels":labels
                }),
            )?)
        };
        let restore = || {
            let live: Snapshot = decode(self.rpc(
                "terminal.list",
                json!({"labels":{"stoat-log":labels["stoat-log"]}}),
            )?)?;
            if live
                .terminals
                .iter()
                .any(|term| !term.address.contains('/'))
            {
                return Err("Unconfirmed replacement is still running".into());
            }
            let mut original = labels.clone();
            original.insert("stoat".into(), "1".into());
            for key in ["stoat-model", "stoat-effort"] {
                if let Some(v) = t.labels.get(key) {
                    original.insert(key.into(), v.clone());
                } else {
                    original.remove(key);
                }
            }
            let settings_start = |args: &[String]| {
                args.iter().position(|s| {
                    matches!(s.as_str(), "--model" | "--sandbox" | "--permission-mode")
                })
            };
            let mut fallback = argv[..settings_start(&argv).unwrap_or(argv.len())].to_vec();
            if let Some(at) = settings_start(&t.argv) {
                fallback.extend_from_slice(&t.argv[at..]);
            }
            launch(&fallback, &original)
        };
        let mut next = match launch(&argv, &labels) {
            Ok(new) => new,
            Err(err) => {
                restore()?;
                let _ = self.rpc("terminal.rm", json!({"terminal":t.address}));
                return Err(err);
            }
        };
        let mut candidate_live = true;
        let result = (|| {
            let mut retried = false;
            let mut ready = false;
            for _ in 0..50 {
                std::thread::sleep(Duration::from_millis(120));
                let mut current: Terminal =
                    decode(self.rpc("terminal.get", json!({"terminal":next.address}))?)?;
                if current.created_ms != next.created_ms || current.state != "live" {
                    break;
                }
                self.normalize_and_pin(&mut current);
                if current.address != next.address
                    || current.argv != argv
                    || current.labels.get("stoat-log") != labels.get("stoat-log")
                    || current.labels.get("stoat-agent") != labels.get("stoat-agent")
                    || current.labels.get("stoat").map(String::as_str) != Some("pending")
                    || current.previous() != Some((t.address.clone(), t.created_ms))
                {
                    return Err("Session changed during model selection".into());
                }
                if current.agent != t.agent || current.reason.is_some() {
                    ready = false;
                    continue;
                }
                let text = self.read(&next.address, 0)?;
                if agent == "codex"
                    && labels.contains_key("stoat-thread")
                    && codex_resume_locked(&text)
                {
                    // The previous child may outlive its PTY briefly. Restart
                    // only our unpublished candidate once, with the same flags.
                    // The CLI's interactive retry can drop model overrides.
                    if retried {
                        return Err("Codex conversation still in use".into());
                    }
                    self.discard_candidate(&next, t)?;
                    candidate_live = false;
                    retried = true;
                    ready = false;
                    std::thread::sleep(Duration::from_millis(400));
                    next = launch(&argv, &labels)?;
                    candidate_live = true;
                    continue;
                }
                if agent == "codex"
                    && (current.thread.is_none()
                        || (labels.contains_key("stoat-thread") && current.thread != t.thread))
                {
                    ready = false;
                    continue;
                }
                // Home-folder trust expires on every Claude restart. Publish the
                // new session for the user to decide, without answering for them.
                let trust = agent == "claude"
                    && current.cwd == t.cwd
                    && claude_folder_prompt(current.status.as_ref(), &text, &t.cwd).is_some();
                if !trust && !self.clear_for_switch(&current, &text) {
                    ready = false;
                    continue;
                }
                // Codex can replay an old prompt before rendering a lock notice.
                if agent == "codex" && !ready {
                    ready = true;
                    continue;
                }
                self.rpc(
                    "terminal.label",
                    json!({"terminal":next.address,"labels":{"stoat":"1"}}),
                )?;
                let _ = self.rpc("terminal.rm", json!({"terminal":t.address}));
                return Ok(());
            }
            Err("Could not resume with the selected model".into())
        })();
        if result.is_err() {
            // Never start a fallback while another writer could still be alive.
            if candidate_live {
                self.discard_candidate(&next, t)?;
            }
            restore()?;
            let _ = self.rpc("terminal.rm", json!({"terminal":t.address}));
        }
        result
    }
}

impl Terminal {
    /// Stoat creates a distinct UUID on every managed local launch. Only a
    /// model switch copies it. Never infer continuity from the title or cwd.
    pub fn launch_id(&self) -> Option<&str> {
        if self.address.contains('/')
            || self.is_shell()
            || !matches!(self.agent.as_deref(), Some("codex" | "claude" | "pi"))
            || self.labels.get("stoat-agent") != self.agent.as_ref()
        {
            return None;
        }
        let id = self.labels.get("stoat-log")?;
        let uuid = uuid::Uuid::parse_str(id).ok()?;
        (uuid.get_version_num() == 4 && uuid.hyphenated().to_string() == *id).then_some(id)
    }

    pub fn origin(&self) -> Option<(String, u64)> {
        self.launch_id()?;
        self.ancestor("stoat-origin", "stoat-origin-ms")
    }

    pub fn previous(&self) -> Option<(String, u64)> {
        self.launch_id()?;
        self.ancestor("stoat-previous", "stoat-previous-ms")
    }

    fn ancestor(&self, key: &str, time_key: &str) -> Option<(String, u64)> {
        if self.address.contains('/') {
            return None;
        }
        let name = self.labels.get(key)?;
        let time = self.labels.get(time_key)?.parse().ok()?;
        (!name.is_empty() && !name.contains('/') && time < self.created_ms)
            .then(|| (name.clone(), time))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn never_replace_an_unsubmitted_prompt() {
        assert!(input_clear(
            "codex",
            "› previous
• reply
› Ask Codex to do anything
GPT"
        ));
        assert!(!input_clear(
            "codex",
            "› Ask Codex to do anything
› unsent"
        ));
        assert!(!input_clear(
            "codex",
            "› old message\nThis conversation is open in another app\nr to retry"
        ));
        assert!(!input_clear(
            "codex",
            "Select Model and Effort · Esc
› "
        ));
        assert!(!input_clear(
            "claude",
            "────────
❯ draft
────────"
        ));
        assert!(input_clear(
            "pi",
            "────────

────────"
        ));
        assert!(!input_clear(
            "pi",
            "────────
my input
────────"
        ));
    }
    #[test]
    fn cli_arguments_are_separate_from_conversation_text() {
        let mut t = Terminal {
            agent: Some("codex".into()),
            thread: Some(uuid::Uuid::new_v4().to_string()),
            ..Default::default()
        };
        assert!(flags(&t, "a", "low", None).is_err());
        let log = uuid::Uuid::new_v4().to_string();
        t.labels.insert("stoat-log".into(), log.clone());
        let args = flags(&t, "a", "low", None).unwrap();
        assert_eq!(
            &args[2..],
            ["--model", "a", "-c", "model_reasoning_effort=\"low\""]
        );
        t.agent = Some("claude".into());
        assert_eq!(
            flags(&t, "opus", "high", None).unwrap(),
            ["--session-id", &log, "--model", "opus", "--effort", "high"]
        );
        t.agent = Some("pi".into());
        t.argv = vec![
            "pi".into(),
            "--session".into(),
            std::env::temp_dir()
                .join(format!("stoat-{log}.jsonl"))
                .to_string_lossy()
                .into_owned(),
        ];
        assert_eq!(
            &flags(&t, "x/y", "medium", None).unwrap()[2..],
            ["--model", "x/y", "--thinking", "medium"]
        );
    }
}
