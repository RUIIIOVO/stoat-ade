//! Launch-local identifiers for native history. Never select a conversation by
//! modification time or infer an association from shared working directories.
use crate::Terminal;
use chrono::{Local, TimeZone};
use serde_json::Value;
use std::{
    env,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
};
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

/// Metadata of an interactive /resume in an existing local Codex process.
#[derive(Clone, Debug)]
pub struct CodexResume {
    pub id: String,
    pub cwd: String,
    pub previous: Option<String>,
    path: PathBuf,
}

fn sessions_dir() -> Option<PathBuf> {
    let root = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|d| d.join(".codex")))?;
    root.is_absolute().then(|| root.join("sessions"))
}

fn thread_millis(id: &str) -> Option<u64> {
    let uuid = Uuid::parse_str(id).ok()?;
    if uuid.get_version_num() != 7 || uuid.to_string() != id {
        return None;
    }
    Some(u64::from_be_bytes(uuid.as_bytes()[..8].try_into().ok()?) >> 16)
}

// Only consider UUIDv7 rollout names in the date bucket encoded in the ID.
// A shortened terminal title is a lookup key, never the final identity.
fn rollout(root: &Path, prefix: &str) -> Option<(String, PathBuf)> {
    if !(28..=36).contains(&prefix.len()) || !prefix.is_ascii() {
        return None;
    }
    let padded = format!("{prefix:0<36}");
    let millis = thread_millis(&padded)?;
    let date = Local
        .timestamp_millis_opt(millis as i64)
        .single()?
        .date_naive();
    let mut found = None;
    for day in [Some(date), date.pred_opt(), date.succ_opt()]
        .into_iter()
        .flatten()
    {
        let dir = root.join(day.format("%Y/%m/%d").to_string());
        let Ok(files) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in files {
            let entry = entry.ok()?;
            let name = entry.file_name();
            let Some(stem) = name
                .to_str()
                .and_then(|s| s.strip_prefix("rollout-"))
                .and_then(|s| s.strip_suffix(".jsonl"))
            else {
                continue;
            };
            let Some(id) = stem.get(stem.len().saturating_sub(36)..) else {
                continue;
            };
            if !id.starts_with(prefix) || thread_millis(id).is_none() {
                continue;
            }
            if found.is_some() || !entry.file_type().ok()?.is_file() {
                return None;
            }
            found = Some((id.to_owned(), entry.path()));
        }
    }
    found
}

pub(super) fn recorded_thread(id: &str) -> Option<CodexResume> {
    let (id, path) = rollout(&sessions_dir()?, id)?;
    read_header(id, path)
}

fn read_header(id: String, path: PathBuf) -> Option<CodexResume> {
    #[derive(serde::Deserialize)]
    struct Header {
        r#type: String,
        payload: Metadata,
    }
    #[derive(serde::Deserialize)]
    struct Metadata {
        id: String,
        cwd: String,
    }
    let mut first = Vec::new();
    BufReader::new(std::fs::File::open(&path).ok()?)
        .take(2 * 1024 * 1024)
        .read_until(b'\n', &mut first)
        .ok()?;
    if first.last() != Some(&b'\n') {
        return None;
    }
    let record: Header = serde_json::from_slice(&first).ok()?;
    let cwd = record.payload.cwd;
    (record.r#type == "session_meta" && record.payload.id == id && Path::new(&cwd).is_absolute())
        .then_some(CodexResume {
            id,
            cwd,
            path,
            previous: None,
        })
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
            || self
                .labels
                .get("stoat-log")
                .is_none_or(|id| Uuid::parse_str(id).is_err())
            || self.argv.get(2).is_none_or(|s| s != CODEX_TITLE)
        {
            return;
        }
        let Some((name, short)) = self.title.rsplit_once(" | ") else {
            return;
        };
        let prefix = short
            .strip_suffix("...")
            .or_else(|| short.strip_suffix('…'))
            .unwrap_or(short);
        if !(28..=36).contains(&prefix.len()) || !prefix.is_ascii() {
            return;
        }
        let named = thread_millis(name).is_none() || !name.starts_with(prefix);
        let saved = self.labels.get("stoat-thread").map(String::as_str);
        let known = [Some(name), Some(prefix), saved]
            .into_iter()
            .flatten()
            .find(|id| id.starts_with(prefix) && thread_millis(id).is_some());
        self.thread = None;
        self.codex_resume = None;
        let explicit = self.argv.get(3).is_some_and(|arg| arg == "resume");
        let resumed = |id: &str| {
            thread_millis(id).is_some_and(|ms| ms + 1000 < self.created_ms)
                && !(explicit && self.argv.get(4).is_some_and(|arg| arg == id))
        };
        // Named sessions can jump straight to a new truncated ID without
        // publishing the full title first. Never reuse a mismatched old pin.
        if let Some(id) = known.filter(|id| !resumed(id)) {
            self.thread = Some(id.to_owned());
        } else if let Some(mut history) = recorded_thread(known.unwrap_or(prefix)) {
            self.thread = Some(history.id.clone());
            if resumed(&history.id) {
                history.previous = saved
                    .filter(|id| *id != history.id && thread_millis(id).is_some())
                    .map(str::to_owned);
                self.codex_resume = Some(history);
            }
        }
        self.title = if named {
            name.to_owned()
        } else {
            String::new()
        };
    }

    pub fn codex_log(&self) -> Option<PathBuf> {
        if self.address.contains('/') {
            return None;
        }
        let id = self.thread.as_deref()?;
        if let Some(history) = &self.codex_resume
            && history.id == id
        {
            return Some(history.path.clone());
        }
        let millis = thread_millis(id)?;
        let resumed = self.argv.get(3).is_some_and(|s| s == "resume")
            && self.argv.get(4).is_some_and(|s| s == id)
            && self.labels.get("stoat-thread").is_some_and(|s| s == id);
        if !resumed && millis + 1000 < self.created_ms {
            return None;
        }
        rollout(&sessions_dir()?, id).map(|(_, path)| path)
    }
}

// A terminal user may also change settings while GUI mode is hidden. Only
// consider records from this process, not prior turns from a resumed thread.
impl Terminal {
    pub fn recent_settings(&self) -> (Option<String>, Option<String>, Option<super::Permission>) {
        use std::io::{Read, Seek, SeekFrom};
        let mut result = (None, None, None);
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
            if !line.windows(7).any(|s| {
                s == b"\"model\""
                    || s == b"modelId"
                    || s == b"thinkin"
                    || s == b"permiss"
                    || s == b"sandbox"
            }) {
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
            if result.2.is_none() {
                let agent = self.agent.as_deref().unwrap_or_default();
                let mode = match (agent, record["type"].as_str()) {
                    ("codex", Some("turn_context")) => &p["sandbox_policy"]["type"],
                    ("codex", Some("event_msg")) if p["type"] == "thread_settings_applied" => {
                        &p["thread_settings"]["sandbox_policy"]["type"]
                    }
                    ("claude", Some("user"))
                        if record["isSidechain"] != true
                            && record["sessionId"].as_str() == self.launch_id() =>
                    {
                        &record["permissionMode"]
                    }
                    _ => &Value::Null,
                };
                result.2 = mode
                    .as_str()
                    .and_then(|value| super::Permission::parse(agent, value));
            }
            let (model, effort) = match (self.agent.as_deref(), record["type"].as_str()) {
                (Some("codex"), Some("turn_context")) => (&p["model"], &p["effort"]),
                (Some("codex"), Some("event_msg")) if p["type"] == "thread_settings_applied" => (
                    &p["thread_settings"]["model"],
                    &p["thread_settings"]["reasoning_effort"],
                ),
                (Some("claude"), Some("assistant"))
                    if record["isSidechain"] != true
                        && record["sessionId"].as_str() == self.launch_id() =>
                {
                    (
                        &record["requestedModel"],
                        record.get("perTurnEffort").unwrap_or(&record["effort"]),
                    )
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
            if result.0.is_some()
                && result.1.is_some()
                && (result.2.is_some() || self.agent.as_deref() == Some("pi"))
            {
                break;
            }
        }
        result
    }
}

impl Terminal {
    /// A child path must be tied to this exact live session. Never infer a
    /// relationship from the current folder, a nickname or the latest log.
    pub fn child_log(&self, child: &str) -> Option<PathBuf> {
        self.launch_id()?;
        match self.agent.as_deref()? {
            "codex" => {
                let parent = self.thread.as_deref()?;
                thread_millis(parent)?;
                thread_millis(child)?;
                let (_, path) = rollout(&sessions_dir()?, child)?;
                let mut line = Vec::new();
                BufReader::new(std::fs::File::open(&path).ok()?)
                    .take(2 * 1024 * 1024)
                    .read_until(b'\n', &mut line)
                    .ok()?;
                let header: Value = serde_json::from_slice(&line).ok()?;
                let p = &header["payload"];
                let origin = &p["source"]["subagent"]["thread_spawn"];
                (header["type"] == "session_meta"
                    && p["id"] == child
                    && origin["parent_thread_id"] == parent
                    && p.get("parent_thread_id").is_none_or(|v| v == parent))
                .then_some(path)
            }
            "claude" => {
                if child.is_empty()
                    || child.len() > 100
                    || !child
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                {
                    return None;
                }
                let root = self.transcript_path()?.with_extension("");
                let file = root.join("subagents").join(format!("agent-{child}.jsonl"));
                if !root.symlink_metadata().ok()?.is_dir()
                    || !file.parent()?.symlink_metadata().ok()?.is_dir()
                {
                    return None;
                }
                file.symlink_metadata().ok()?.is_file().then_some(file)
            }
            _ => None,
        }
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
