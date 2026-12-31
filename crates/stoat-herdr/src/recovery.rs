//! Reconcile a replacement that started but was never published. The only
//! mutation allowed during recovery is promoting an already-running CLI.
//! Never launch a second writer, kill a candidate, or send a key to its PTY.
use super::*;
use std::{
    fs,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) static CHECK_PENDING: AtomicBool = AtomicBool::new(true);

impl Client {
    /// The in-process SWITCH lock protects both the desktop and its phones.
    /// A second desktop must not adopt a candidate still owned by its creator.
    pub(super) fn switch_lease(&self) -> Result<fs::File, String> {
        let dir = std::env::home_dir()
            .ok_or("Missing home directory")?
            .join(".stoat")
            .join("locks");
        // The session has already passed discovery::bridge's filename checks.
        let lock = dir.join(format!("switch-{}.lock", self.session));
        let file = fs::create_dir_all(dir)
            .and_then(|()| {
                fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(lock)
            })
            .map_err(|_| "Cannot lock the workspace for model selection")?;
        file.try_lock()
            .map_err(|_| "Model selection is in progress in another window")?;
        Ok(file)
    }

    /// Called by the desktop's workspace refresh, never on each terminal
    /// read. The usual refresh still needs only the active terminal list.
    pub fn workspace(&self, reconnected: bool) -> Result<(Snapshot, Vec<String>), String> {
        let _switch = configure::SWITCH.lock().unwrap();
        let mut unresolved = Vec::new();
        if reconnected || CHECK_PENDING.load(Ordering::Relaxed) {
            let pending: Snapshot =
                decode(self.rpc("terminal.list", json!({"labels":{"stoat":"pending"}}))?)?;
            let local: Vec<_> = pending
                .terminals
                .into_iter()
                .filter(|t| {
                    !t.address.contains('/')
                        && t.state == "live"
                        && t.labels.get("stoat").is_some_and(|s| s == "pending")
                })
                .collect();
            if !local.is_empty() {
                let lease = self.switch_lease();
                for mut candidate in local {
                    candidate.normalize();
                    if lease.is_err() || !self.adopt(&candidate).unwrap_or(false) {
                        unresolved.push(candidate.address);
                    }
                }
            }
            CHECK_PENDING.store(!unresolved.is_empty(), Ordering::Relaxed);
        }
        Ok((self.list_locked()?, unresolved))
    }

    fn adopt(&self, t: &Terminal) -> Result<bool, String> {
        let (Some(log), Some((source, ms))) = (t.launch_id(), t.previous()) else {
            return Ok(false);
        };
        let other: Snapshot =
            decode(self.rpc("terminal.list", json!({"labels":{"stoat-log":log}}))?)?;
        let mut local = other.terminals.iter().filter(|x| !x.address.contains('/'));
        if !local
            .next()
            .is_some_and(|x| x.address == t.address && x.created_ms == t.created_ms)
            || local.next().is_some()
        {
            return Ok(false);
        }
        let mut old: Terminal = decode(self.rpc("terminal.get", json!({"terminal":source}))?)?;
        if old.address != source || old.created_ms != ms {
            return Ok(false);
        }
        old.normalize();
        if !successor(&old, t) {
            return Ok(false);
        }
        // Read the editor, then check the candidate's actual identity and state
        // again. If Core fell back to a shell or a dialog, leave it untouched.
        let screen = self.read(&t.address, 0)?;
        if !t
            .editor(&screen)
            .and_then(|editor| editor.draft)
            .is_some_and(|text| text.is_empty() || self.suggestion(t, &text))
        {
            return Ok(false);
        }
        let mut current: Terminal =
            decode(self.rpc("terminal.get", json!({"terminal":t.address}))?)?;
        current.normalize();
        if current.address != t.address
            || current.created_ms != t.created_ms
            || current.argv != t.argv
            || current.labels != t.labels
            || !successor(&old, &current)
        {
            return Ok(false);
        }
        self.rpc(
            "terminal.label",
            json!({"terminal":current.address,"labels":{"stoat":"1"}}),
        )?;
        Ok(true)
    }
}

fn successor(old: &Terminal, current: &Terminal) -> bool {
    let Some(agent) = current.agent.as_deref() else {
        return false;
    };
    if old.state != "finished"
        || old.reason.as_deref() != Some("killed")
        || old.labels.get("stoat").map(String::as_str) != Some("1")
        || current.labels.get("stoat").map(String::as_str) != Some("pending")
        || current.state != "live"
        || current.reason.is_some()
        || current.has_active_task()
        || current.launch_id().is_none()
        || current.launch_id() != old.launch_id()
        || current.previous() != Some((old.address.clone(), old.created_ms))
        || current.agent != old.agent
        || current.cwd != old.cwd
        || current.argv.first() != old.argv.first()
        || !current
            .argv
            .first()
            .is_some_and(|s| std::path::Path::new(s).is_absolute())
    {
        return false;
    }
    let Some(model) = current
        .labels
        .get("stoat-model")
        .filter(|s| !s.is_empty() || current.permission_override().is_some())
    else {
        return false;
    };
    let effort = current
        .labels
        .get("stoat-effort")
        .map(String::as_str)
        .unwrap_or("");
    let recorded = match agent {
        "codex" => {
            let Some(thread) = current.thread.as_deref() else {
                return false;
            };
            let resumed = current.argv.get(3).is_some_and(|v| v == "resume");
            if resumed
                && (old.labels.get("stoat-thread").map(String::as_str) != Some(thread)
                    || current.labels.get("stoat-thread").map(String::as_str) != Some(thread))
                || !resumed && old.argv.get(3).is_some_and(|v| v == "resume")
            {
                return false;
            }
            resumed
        }
        "claude" => current.argv.get(1).is_some_and(|flag| flag == "--resume"),
        "pi" => {
            if current.transcript_path() != old.transcript_path() {
                return false;
            }
            true
        }
        _ => return false,
    };
    configure::launch_flags(
        current,
        model,
        effort,
        current.permission_override(),
        recorded,
    )
    .is_ok_and(|expected| current.argv[1..] == expected)
}

#[cfg(test)]
mod tests {
    use super::*;
    const LOG: &str = "2f77965d-c02a-4ad7-bebb-14634b26ef4f";

    fn pair() -> (Terminal, Terminal) {
        let exe = if cfg!(windows) {
            r"C:\app\claude.exe"
        } else {
            "/opt/claude"
        };
        let mut old = Terminal {
            address: "t1".into(),
            created_ms: 1,
            agent: Some("claude".into()),
            state: "finished".into(),
            reason: Some("killed".into()),
            argv: vec![exe.into(), "--session-id".into(), LOG.into()],
            ..Default::default()
        };
        for (k, v) in [
            ("stoat", "1"),
            ("stoat-agent", "claude"),
            ("stoat-log", LOG),
        ] {
            old.labels.insert(k.into(), v.into());
        }
        let mut next = old.clone();
        next.address = "t2".into();
        next.created_ms = 2;
        next.reason = None;
        next.state = "live".into();
        next.argv.extend(["--model".into(), "m".into()]);
        for (k, v) in [
            ("stoat", "pending"),
            ("stoat-model", "m"),
            ("stoat-previous", "t1"),
            ("stoat-previous-ms", "1"),
        ] {
            next.labels.insert(k.into(), v.into());
        }
        (old, next)
    }

    #[test]
    fn recovery_requires_exact_source_agent_and_arguments() {
        let (old, next) = pair();
        assert!(successor(&old, &next));
        for (k, v) in [
            ("stoat", "1"),
            ("stoat-log", "3f77965d-c02a-4ad7-bebb-14634b26ef4f"),
            ("stoat-agent", "codex"),
            ("stoat-previous", "t3"),
            ("stoat-previous-ms", "0"),
            ("stoat-model", "other"),
        ] {
            let mut changed = next.clone();
            changed.labels.insert(k.into(), v.into());
            assert!(!successor(&old, &changed));
        }
        let mut changed = next.clone();
        changed.argv.push("--extra".into());
        assert!(!successor(&old, &changed));
        let mut changed = next.clone();
        changed.foreground = Some(Foreground {
            name: "zsh".into(),
            ..Default::default()
        });
        assert!(!successor(&old, &changed));
        let mut changed = next.clone();
        changed.address = "remote/t2".into();
        assert!(!successor(&old, &changed));
        assert!(!successor(
            &Terminal {
                state: "live".into(),
                ..old
            },
            &next
        ));
    }
}
