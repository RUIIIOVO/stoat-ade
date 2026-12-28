//! Launch-local identifiers for native history. Never select a conversation by
//! modification time or infer an association from shared working directories.
use crate::Terminal;
use chrono::{Local, TimeZone};
use serde_json::Value;
use std::{env, path::PathBuf};
use uuid::Uuid;

pub(super) const CODEX_TITLE: &str = r#"tui.terminal_title=["thread-title","session-id"]"#;

pub(crate) fn identify_launch(
    agent: &str,
    argv: &mut Vec<String>,
    cwd: Option<&str>,
    labels: &mut Value,
) {
    let id = Uuid::new_v4().to_string();
    match agent {
        "codex" => argv.extend(["-c".into(), CODEX_TITLE.into()]),
        "claude" => argv.extend(["--session-id".into(), id.clone()]),
        "pi" => {
            let Some(cwd) = cwd else { return };
            let root = env::var_os("PI_CODING_AGENT_SESSION_DIR")
                .map(PathBuf::from)
                .or_else(|| {
                    let agent = env::var_os("PI_CODING_AGENT_DIR")
                        .map(PathBuf::from)
                        .or_else(|| env::home_dir().map(|dir| dir.join(".pi/agent")))?;
                    let project = cwd
                        .trim_start_matches(['/', '\\'])
                        .replace(['/', '\\', ':'], "-");
                    Some(agent.join("sessions").join(format!("--{project}--")))
                });
            let Some(root) = root.filter(|p| p.is_absolute()) else {
                return;
            };
            let path = root.join(format!("stoat-{id}.jsonl"));
            let Some(path) = path.to_str() else { return };
            argv.extend(["--session".into(), path.into()]);
        }
        _ => return,
    };
    labels["stoat-log"] = Value::String(id);
}

impl Terminal {
    /// Only resolve local histories tied to the exact launch or resume ID.
    pub fn transcript_path(&self) -> Option<PathBuf> {
        if self.address.contains('/') {
            return None;
        }
        let id = self.labels.get("stoat-log")?;
        Uuid::parse_str(id).ok()?;
        let argument = |flags: &[&str]| {
            self.argv
                .windows(2)
                .find(|pair| flags.contains(&pair[0].as_str()))
                .map(|pair| &pair[1])
        };
        match self.agent.as_deref()? {
            "codex" => self.codex_log(),
            "claude" if argument(&["--session-id", "--resume"]) == Some(id) => {
                let root = env::var_os("CLAUDE_CONFIG_DIR")
                    .map(PathBuf::from)
                    .or_else(|| env::home_dir().map(|dir| dir.join(".claude")))?;
                let project = self
                    .cwd
                    .replace(|ch: char| !ch.is_ascii_alphanumeric(), "-");
                Some(
                    root.join("projects")
                        .join(project)
                        .join(format!("{id}.jsonl")),
                )
            }
            "pi" => {
                let path = PathBuf::from(argument(&["--session"])?);
                let name = format!("stoat-{id}.jsonl");
                (path.is_absolute() && path.file_name()?.to_str()? == name).then_some(path)
            }
            _ => None,
        }
    }

    pub(crate) fn awaiting_codex_title(&self) -> bool {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        self.agent.as_deref() == Some("codex")
            && !self.address.contains('/')
            && self.labels.contains_key("stoat-log")
            && !self.labels.contains_key("stoat-thread")
            && self.argv.get(2).is_some_and(|v| v == CODEX_TITLE)
            && now.saturating_sub(self.created_ms) < 10_000
    }

    pub(crate) fn extract_codex_id(&mut self) {
        if self.address.contains('/')
            || !self.labels.contains_key("stoat-log")
            || self.argv.get(2).is_none_or(|s| s != CODEX_TITLE)
        {
            return;
        }
        // Codex 0.180 truncates session-id at 32 columns. Before naming
        // the thread, thread-title contains its full UUID. After a rename,
        // accept only that same full ID and only with a matching suffix.
        let Some((name, short)) = self.title.rsplit_once(" | ") else {
            return;
        };
        let prefix = short.trim_end_matches("...").trim_end_matches('…');
        if prefix.len() < 28 {
            return;
        }
        let (token, display) = if Uuid::parse_str(name).is_ok() {
            (name, "")
        } else {
            let Some(saved) = self.labels.get("stoat-thread") else {
                self.title = name.to_owned();
                return;
            };
            (saved.as_str(), name)
        };
        let Ok(id) = Uuid::parse_str(token) else {
            return;
        };
        if id.get_version_num() != 7 || !token.starts_with(prefix) {
            return;
        }
        self.thread = Some(id.to_string());
        self.title = display.to_owned();
    }

    pub fn codex_log(&self) -> Option<PathBuf> {
        let id = self.thread.as_deref()?;
        let uuid = Uuid::parse_str(id).ok()?;
        // UUIDv7 supplies the directory date. Only the full thread ID identifies
        // the file; never open nearby files or follow a terminal-supplied path.
        let millis = u64::from_be_bytes(uuid.as_bytes()[0..8].try_into().ok()?) >> 16;
        let resumed = self.argv.get(3).is_some_and(|s| s == "resume")
            && self.argv.get(4).is_some_and(|s| s == id)
            && self.labels.get("stoat-thread").is_some_and(|s| s == id);
        if uuid.get_version_num() != 7 || (!resumed && millis + 1000 < self.created_ms) {
            return None;
        }
        let date = Local.timestamp_millis_opt(millis as i64).single()?;
        let root = env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| env::home_dir().map(|d| d.join(".codex")))?;
        let dir = root
            .join("sessions")
            .join(date.format("%Y/%m/%d").to_string());
        let suffix = format!("-{id}.jsonl");
        std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .find(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with("rollout-") && name.ends_with(&suffix))
            })
            .map(|entry| entry.path())
    }
}

// A terminal user may also change settings while GUI mode is hidden. Only
// consider records from this process, not prior turns from a resumed thread.
impl Terminal {
    pub fn recent_settings(&self) -> (Option<String>, Option<String>) {
        use std::io::{Read, Seek, SeekFrom};
        let mut result = (None, None);
        let Some(path) = self.transcript_path() else {
            return result;
        };
        let Ok(meta) = path.symlink_metadata() else {
            return result;
        };
        if !meta.is_file() {
            return result;
        }
        let Ok(mut file) = std::fs::File::open(path) else {
            return result;
        };
        let mut bytes = Vec::new();
        if file
            .seek(SeekFrom::Start(meta.len().saturating_sub(128 * 1024)))
            .is_err()
            || file.take(128 * 1024).read_to_end(&mut bytes).is_err()
        {
            return result;
        }
        for line in bytes.rsplit(|b| *b == b'\n') {
            if !line
                .windows(7)
                .any(|s| s == b"\"model\"" || s == b"modelId" || s == b"thinkin")
            {
                continue;
            }
            let Ok(record) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            let Some(time) = record["timestamp"]
                .as_str()
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            else {
                continue;
            };
            if time.timestamp_millis() < self.created_ms as i64 {
                break;
            }
            let p = &record["payload"];
            let (model, effort) = match (self.agent.as_deref(), record["type"].as_str()) {
                (Some("codex"), Some("turn_context")) => (&p["model"], &p["effort"]),
                (Some("codex"), Some("event_msg")) if p["type"] == "thread_settings_applied" => (
                    &p["thread_settings"]["model"],
                    &p["thread_settings"]["reasoning_effort"],
                ),
                (Some("claude"), Some("assistant")) if record["isSidechain"] != true => {
                    (&record["requestedModel"], &record["effort"])
                }
                (Some("pi"), Some("model_change" | "thinking_level_change")) => {
                    if result.0.is_none()
                        && let (Some(provider), Some(id)) =
                            (record["provider"].as_str(), record["modelId"].as_str())
                    {
                        result.0 = Some(format!("{provider}/{id}"));
                    }
                    (&Value::Null, &record["thinkingLevel"])
                }
                _ => continue,
            };
            if result.0.is_none() {
                result.0 = model.as_str().map(str::to_owned)
            }
            if result.1.is_none() {
                result.1 = effort.as_str().map(str::to_owned)
            }
            if result.0.is_some() && result.1.is_some() {
                break;
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn title_uuid_requires_our_own_launch_flags() {
        let mut t = Terminal {
            title: "01960f65-722a-71fd-bcac-d12c88a61035 | 01960f65-722a-71fd-bcac-d12c8...".into(),
            ..Default::default()
        };
        t.extract_codex_id();
        assert!(t.thread.is_none());
        t.argv = vec!["codex".into(), "-c".into(), CODEX_TITLE.into()];
        t.labels
            .insert("stoat-log".into(), Uuid::new_v4().to_string());
        t.extract_codex_id();
        assert!(t.title.is_empty());
        t.labels
            .insert("stoat-thread".into(), t.thread.take().unwrap());
        t.title = "Generate docs | 01960f65-722a-71fd-bcac-d12c8...".into();
        t.extract_codex_id();
        assert_eq!(t.title, "Generate docs");
        assert_eq!(
            t.thread.as_deref(),
            Some("01960f65-722a-71fd-bcac-d12c88a61035")
        );
    }
}
