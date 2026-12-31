//! Read-only native histories. Never infer a session from a directory's most
//! recent file. Only explicitly visible messages, summaries and tool results belong here.
mod activity;
pub(crate) mod children;
mod codex;
mod quotes;
mod usage;
use crate::conversation::Entry;
pub(crate) use quotes::{append_quotes, quote, quoted_message};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::PathBuf,
};
use stoat_herdr::Snapshot;
#[cfg(test)]
use stoat_herdr::Terminal;
pub use usage::Usage;

const MAX_LINE: u64 = 2 * 1024 * 1024;
const MAX_BATCH: u64 = 4 * 1024 * 1024;
const MAX_HISTORY: usize = 4 * 1024 * 1024;
const MAX_MEDIA: usize = 16 * 1024 * 1024;

// A hidden pane has no visible transcript cache. Re-read only its own native
// log before disposing of an unused agent. A partial read is not proof of emptiness.
pub(crate) fn unused_launch(t: &stoat_herdr::Terminal) -> bool {
    let (Some(launch), Some(agent)) = (t.labels.get("stoat-log"), t.agent.as_deref()) else {
        return false;
    };
    if t.address.contains('/')
        || t.codex_resume.is_some()
        || t.argv
            .iter()
            .any(|arg| matches!(arg.as_str(), "resume" | "--resume" | "--continue"))
    {
        return false;
    }
    let Some(path) = t.transcript_path() else {
        // Codex creates its rollout lazily, after the first submission.
        return agent == "codex" && t.previous().is_none();
    };
    let metadata = match path.symlink_metadata() {
        Ok(meta) if meta.is_file() && meta.len() <= MAX_BATCH => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return true,
        _ => return false,
    };
    let mut cursor = Cursor {
        path,
        agent: agent.into(),
        launch: launch.clone(),
        thread: t.thread.clone(),
        ..Default::default()
    };
    cursor.read_updates().is_ok()
        && cursor.offset == metadata.len()
        && !cursor.oversized
        && cursor.log.entries.is_empty()
}

#[derive(Default)]
pub struct Transcripts {
    cursors: HashMap<String, Cursor>,
}

#[derive(Default)]
struct Cursor {
    created: u64,
    launch: String,
    agent: String,
    thread: Option<String>,
    child: Option<String>,
    path: PathBuf,
    offset: u64,
    oversized: bool,
    more: bool,
    reemit: bool,
    log: Log,
    // Recent Pi records in append order, including inactive sibling branches.
    branch: std::collections::VecDeque<(String, Option<String>, Vec<u8>)>,
    branch_bytes: usize,
}

#[derive(Default)]
struct Log {
    agent_ids: HashMap<String, String>,
    pi_limits: HashMap<(String, String), Option<u64>>,
    usage: Option<Usage>,
    entries: Vec<Entry>,
    pending: HashMap<String, usize>,
    // Native histories can contain both a structured event and a compatibility
    // record. Track stable IDs only for entries still in the history window.
    completed: HashMap<String, usize>,
    last_codex_item: Option<bool>,
    patches: HashMap<String, String>,
    edits: HashMap<String, (String, String)>,
}

impl Transcripts {
    pub(crate) fn reveal(&mut self, targets: &[(String, u64)]) {
        for (address, created) in targets {
            if let Some(cursor) = self.cursors.get_mut(address)
                && cursor.created == *created
            {
                cursor.reemit = true;
            }
        }
    }
    pub(crate) fn catching_up(&self) -> bool {
        self.cursors.values().any(|cursor| cursor.more)
    }
    pub(crate) fn entries(&self, address: &str) -> Vec<Entry> {
        self.cursors
            .get(address)
            .map(|c| c.log.entries.clone())
            .unwrap_or_default()
    }
    pub fn update(
        &mut self,
        snapshot: &Snapshot,
        mut emit: impl FnMut(String, Vec<Entry>, Option<Usage>),
    ) {
        let mut live = HashSet::new();
        for t in &snapshot.terminals {
            if t.address.contains('/') || t.labels.get("stoat").is_none_or(|s| s != "1") {
                continue;
            }
            let (Some(launch), Some(agent)) = (t.labels.get("stoat-log"), t.agent.as_deref())
            else {
                continue;
            };
            live.insert(t.address.clone());
            if self.cursors.get(&t.address).is_some_and(|c| {
                c.created != t.created_ms
                    || c.launch != *launch
                    || c.agent != agent
                    || c.thread != t.thread
            }) {
                self.cursors.remove(&t.address);
                emit(t.address.clone(), Vec::new(), None);
            }
            if !self.cursors.contains_key(&t.address) {
                let Some(path) = t.transcript_path() else {
                    continue;
                };
                self.cursors.insert(
                    t.address.clone(),
                    Cursor {
                        path,
                        created: t.created_ms,
                        launch: launch.clone(),
                        agent: agent.into(),
                        thread: t.thread.clone(),
                        ..Default::default()
                    },
                );
            }
            let cursor = self.cursors.get_mut(&t.address).unwrap();
            let reemit = std::mem::take(&mut cursor.reemit);
            match cursor.read_updates() {
                Ok(changed) if changed || reemit => emit(
                    t.address.clone(),
                    cursor.log.entries.clone(),
                    cursor.log.usage,
                ),
                Err(_) if cursor.offset != 0 => {
                    self.cursors.remove(&t.address);
                    emit(t.address.clone(), Vec::new(), None);
                }
                _ => {}
            }
        }
        self.cursors.retain(|address, _| {
            let present = live.contains(address);
            if !present {
                emit(address.clone(), Vec::new(), None);
            }
            present
        });
    }
}

impl Cursor {
    fn read_updates(&mut self) -> std::io::Result<bool> {
        self.more = false;
        let meta = std::fs::symlink_metadata(&self.path)?;
        if !meta.is_file() {
            return Err(std::io::Error::other("Invalid native transcript"));
        }
        if meta.len() == self.offset {
            return Ok(false);
        }
        let mut dirty = meta.len() < self.offset;
        if dirty {
            self.offset = 0;
            self.oversized = false;
            self.log = Log::default();
            self.branch.clear();
            self.branch_bytes = 0;
        }
        let mut stream = BufReader::new(File::open(&self.path)?);
        stream.seek(SeekFrom::Start(self.offset))?;
        let mut bytes = Vec::new();
        let batch_start = self.offset;
        while self.offset - batch_start < MAX_BATCH {
            bytes.clear();
            // Base64 image blocks can exceed the normal record limit.
            // Keep the usual bound for tool output and other large records.
            let mut n = (&mut stream).take(MAX_LINE).read_until(b'\n', &mut bytes)? as u64;
            let mut limit = MAX_LINE;
            if n == MAX_LINE
                && bytes.last() != Some(&b'\n')
                && !self.oversized
                && matches!(self.agent.as_str(), "claude" | "codex")
                && bytes[..8192]
                    .windows(6)
                    .any(|w| w == b"image/" || w == b"\"image")
            {
                limit = MAX_MEDIA as u64 + MAX_LINE;
                n += (&mut stream)
                    .take(limit - n)
                    .read_until(b'\n', &mut bytes)? as u64;
            }
            if n == 0 {
                break;
            }
            if bytes.last() != Some(&b'\n') {
                if n < limit || (self.offset == 0 && self.agent == "codex") {
                    break;
                }
                self.oversized = true;
                self.offset += n;
                continue;
            }
            if self.oversized {
                self.oversized = false;
                self.offset += n;
                continue;
            }
            let first = self.offset == 0;
            let record = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
            if first
                && self.agent == "codex"
                && (record["type"] != "session_meta"
                    || record["payload"]["id"].as_str() != self.thread.as_deref())
            {
                return Ok(dirty);
            }
            self.offset += n;
            dirty |= match self.agent.as_str() {
                "codex" => self.log.codex(&record),
                "pi" => self.pi(&record),
                "claude"
                    if record["sessionId"] == self.launch
                        && record["isMeta"] != true
                        && match self.child.as_deref() {
                            Some(child) => {
                                record["agentId"] == child && record["isSidechain"] == true
                            }
                            None => record["isSidechain"] != true,
                        }
                        && matches!(record["type"].as_str(), Some("user" | "assistant")) =>
                {
                    self.log.claude(&record)
                }
                _ => false,
            };
        }
        self.more = self.offset < meta.len() && self.offset - batch_start >= MAX_BATCH;
        if dirty {
            self.compact();
        }
        Ok(dirty)
    }

    fn compact(&mut self) {
        let mut size = 0;
        let mut media = 0;
        let mut keep = 0;
        let mut extra = HashMap::new();
        for (id, index) in &self.log.pending {
            let patch = self.log.patches.get(id).map_or(0, String::len);
            let edit = self
                .log
                .edits
                .get(id)
                .map_or(0, |(path, diff)| path.len() + diff.len());
            extra.insert(*index, id.len() + patch + edit);
        }
        for (id, index) in &self.log.completed {
            *extra.entry(*index).or_default() += id.len();
        }
        for (index, entry) in self.log.entries.iter().enumerate().rev().take(1024) {
            size += extra.get(&index).copied().unwrap_or_default();
            size += match entry {
                Entry::User(message) | Entry::Reply(message) => message.text.len(),
                Entry::Thinking(text) => text.len(),
                Entry::Image(source) => {
                    media += source.len();
                    0
                }
                Entry::Agent {
                    id, name, details, ..
                } => id.len() + name.len() + details.len(),
                Entry::Tool { command, output } => command.len() + output.len(),
                Entry::File { path, diff } => path.len() + diff.len(),
            };
            if size > MAX_HISTORY || media > MAX_MEDIA {
                break;
            }
            keep += 1;
        }
        let removed = self.log.entries.len() - keep;
        if removed != 0 {
            self.log.entries.drain(..removed);
            for ids in [&mut self.log.pending, &mut self.log.completed] {
                ids.retain(|_, i| {
                    if *i < removed {
                        false
                    } else {
                        *i -= removed;
                        true
                    }
                });
            }
            self.log
                .agent_ids
                .retain(|id, _| self.log.pending.contains_key(id));
            self.log
                .patches
                .retain(|id, _| self.log.pending.contains_key(id));
            self.log
                .edits
                .retain(|id, _| self.log.pending.contains_key(id));
        }
    }

    fn pi(&mut self, record: &Value) -> bool {
        if record["type"] == "session" {
            return false;
        }
        let Some(id) = record["id"].as_str() else {
            return false;
        };
        let parent = record["parentId"].as_str();
        let switched = self.branch.back().map(|v| v.0.as_str()) != parent;
        if switched {
            // Replay only the chosen ancestry, including tool calls/results.
            let mut want = parent;
            let mut lineage = Vec::new();
            for (key, prior, message) in self.branch.iter().rev() {
                if want.is_none() {
                    break;
                }
                if want == Some(key.as_str()) {
                    lineage.push(message);
                    want = prior.as_deref();
                }
            }
            self.log = Log::default();
            for message in lineage.into_iter().rev() {
                if let Ok(value) = serde_json::from_slice::<Value>(message) {
                    let before = self.log.entries.len();
                    self.log.message(&value["message"]);
                    self.log.stamp(before, &value);
                }
            }
        }
        let mut message = Vec::new();
        let dirty = record["type"] == "message" && {
            message = serde_json::to_vec(record).unwrap_or_default();
            let before = self.log.entries.len();
            let changed = self.log.message(&record["message"]);
            self.log.stamp(before, record);
            changed
        };
        self.branch_bytes += id.len() + parent.unwrap_or_default().len() + message.len();
        self.branch
            .push_back((id.to_owned(), parent.map(str::to_owned), message));
        while self.branch.len() > 4096 || self.branch_bytes > MAX_HISTORY {
            let Some((key, prior, data)) = self.branch.pop_front() else {
                break;
            };
            self.branch_bytes -= key.len() + prior.unwrap_or_default().len() + data.len();
        }
        dirty || switched
    }
}

fn message_time(value: &Value) -> Option<chrono::DateTime<chrono::Utc>> {
    if let Some(s) = value.as_str() {
        return chrono::DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|at| at.to_utc());
    }
    let raw = value.as_i64()?;
    if raw <= 0 {
        return None;
    }
    if raw < 10_000_000_000 {
        chrono::DateTime::from_timestamp(raw, 0)
    } else {
        chrono::DateTime::from_timestamp_millis(raw)
    }
}

impl Log {
    // Stamp only messages appended by this record, after branch changes and
    // deduplication. Missing timestamps must not turn into the time of reload.
    fn stamp(&mut self, before: usize, record: &Value) {
        let mut messages = self.entries[before..]
            .iter_mut()
            .filter_map(|entry| match entry {
                Entry::User(message) | Entry::Reply(message) => Some(message),
                _ => None,
            })
            .peekable();
        if messages.peek().is_none() {
            return;
        }
        let Some(at) = message_time(&record["timestamp"])
            .or_else(|| message_time(&record["message"]["timestamp"]))
            .or_else(|| message_time(&record["payload"]["timestamp"]))
        else {
            return;
        };
        let time = at.with_timezone(&chrono::Local).format("%H:%M").to_string();
        for message in messages {
            message.time = Some(time.clone());
        }
    }

    fn claude(&mut self, record: &Value) -> bool {
        if record["origin"]["kind"] == "task-notification" {
            return self.notification(&record["message"]["content"]);
        }
        let uuid = record["uuid"].as_str().unwrap_or("");
        if self.completed.contains_key(uuid)
            || record["isCompactSummary"] == true
            || (record["message"]["model"] == "<synthetic>"
                && record["isApiErrorMessage"] != true
                && record["message"]["content"][0]["text"] == "No response requested.")
        {
            return false;
        }
        let before = self.entries.len();
        let visible = !matches!(
            record["thinkingDisplay"].as_str(),
            Some("omitted" | "hidden" | "redacted")
        );
        if let Some(agent) = record["toolUseResult"]["agentId"].as_str()
            && let Some(parts) = record["message"]["content"].as_array()
            && let [part] = parts.as_slice()
            && part["type"] == "tool_result"
            && let Some(key) = part["tool_use_id"].as_str()
            && self
                .pending
                .get(key)
                .is_some_and(|n| matches!(self.entries.get(*n), Some(Entry::Agent { .. })))
        {
            self.agent_ids.insert(key.to_string(), agent.to_string());
            // Claude's asynchronous launch reply is internal control data.
            // It is neither a completion nor a public tool result.
            let result = &record["toolUseResult"];
            if result["isAsync"] == true || result["status"] == "async_launched" {
                if let Entry::Agent { details, .. } = &mut self.entries[self.pending[key]]
                    && let Some(model) = result["resolvedModel"].as_str()
                {
                    *details = model.to_string();
                }
                return true;
            }
        }
        let mut dirty = self.message_blocks(&record["message"], visible);
        if record["type"] == "assistant"
            && let Some(usage) = Usage::claude(&record["message"])
        {
            dirty |= self.usage != Some(usage);
            self.usage = Some(usage);
        }
        self.stamp(before, record);
        if self.entries.len() > before && !uuid.is_empty() {
            self.completed.insert(uuid.into(), before);
        }
        dirty
    }

    fn text(&mut self, role: &str, text: &str) -> bool {
        if text.trim().is_empty() {
            return false;
        }
        self.entries.push(match role {
            "user" => Entry::User(text.into()),
            "assistant" => Entry::Reply(text.into()),
            "summary" => Entry::Thinking(text.into()),
            _ => return false,
        });
        true
    }
    fn start(&mut self, id: &str, command: String) -> bool {
        if id.is_empty() || self.pending.contains_key(id) {
            return false;
        }
        self.pending.insert(id.to_owned(), self.entries.len());
        self.entries.push(Entry::Tool {
            command,
            output: String::new(),
        });
        true
    }
    fn finish(&mut self, id: &str, value: &Value) -> bool {
        let Some(index) = self.pending.get(id) else {
            return false;
        };
        let result = match value {
            Value::String(text) => text.clone(),
            Value::Array(items) => items
                .iter()
                .filter(|v| {
                    matches!(
                        v["type"].as_str(),
                        None | Some("text" | "input_text" | "output_text")
                    )
                })
                .filter_map(|v| v["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            Value::Null => String::new(),
            Value::Object(_) => value["text"].as_str().unwrap_or("").to_string(),
            _ => value.to_string(),
        };
        match &mut self.entries[*index] {
            Entry::Tool { output, .. } => *output = result,
            Entry::Agent { state, details, .. } => {
                if *state == crate::conversation::AgentState::Active {
                    *state = crate::conversation::AgentState::Complete;
                }
                if !result.is_empty() {
                    details.push('\n');
                    details.push_str(&result);
                }
            }
            _ => return false,
        }
        if let Some((path, diff)) = self.edits.remove(id) {
            self.entries.push(Entry::File { path, diff });
        }
        true
    }
    fn tool(&mut self, part: &Value) -> bool {
        let args = if part["arguments"].is_object() {
            &part["arguments"]
        } else {
            &part["input"]
        };
        let id = part["id"].as_str().unwrap_or("");
        let name = part["name"].as_str().unwrap_or("");
        if id.is_empty() || self.pending.contains_key(id) {
            return false;
        }
        if name == "SubagentHandback" {
            return args["message"]
                .as_str()
                .is_some_and(|text| self.text("assistant", text));
        }
        if matches!(name, "Task" | "Agent" | "spawn_agent" | "subagent") {
            let name = args["description"]
                .as_str()
                .or_else(|| args["task_name"].as_str())
                .unwrap_or(name);
            let details = args["subagent_type"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            self.pending.insert(id.into(), self.entries.len());
            self.entries.push(Entry::Agent {
                id: id.into(),
                name: name.into(),
                state: crate::conversation::AgentState::Active,
                details,
            });
            return true;
        }
        if matches!(name, "Edit" | "MultiEdit" | "Write" | "write" | "edit")
            && let Some(path) = args["file_path"].as_str().or_else(|| args["path"].as_str())
        {
            let diff = if let Some(content) = args["content"].as_str() {
                content.to_owned()
            } else if let Some(edits) = args["edits"].as_array() {
                edits
                    .iter()
                    .filter_map(edit_diff)
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                edit_diff(args).unwrap_or_default()
            };
            if !diff.is_empty() {
                self.edits.insert(id.into(), (path.into(), diff));
            }
        }
        let command = if let Some(command) = args["command"].as_str() {
            command.to_owned()
        } else if matches!(name, "Read" | "read")
            && let Some(path) = args["file_path"].as_str().or_else(|| args["path"].as_str())
        {
            format!("{name} {path}")
        } else {
            name.to_owned()
        };
        self.start(id, command)
    }
    fn message(&mut self, msg: &Value) -> bool {
        let changed = self.message_blocks(msg, true);
        if msg["role"] == "assistant"
            && let Some(mut usage) = Usage::pi(msg)
        {
            if usage.limit.is_none()
                && let (Some(provider), Some(model)) =
                    (msg["provider"].as_str(), msg["model"].as_str())
            {
                usage.limit = *self
                    .pi_limits
                    .entry((provider.into(), model.into()))
                    .or_insert_with(|| {
                        let dir = std::env::var_os("PI_CODING_AGENT_DIR")
                            .map(PathBuf::from)
                            .or_else(|| std::env::home_dir().map(|h| h.join(".pi/agent")))?;
                        let data: Value =
                            serde_json::from_slice(&std::fs::read(dir.join("models.json")).ok()?)
                                .ok()?;
                        data["providers"][provider]["models"]
                            .as_array()?
                            .iter()
                            .find(|m| m["id"] == model)?["contextWindow"]
                            .as_u64()
                            .filter(|v| *v > 0)
                    });
            }
            let dirty = self.usage != Some(usage);
            self.usage = Some(usage);
            return dirty || changed;
        }
        changed
    }
    fn message_blocks(&mut self, msg: &Value, visible_thinking: bool) -> bool {
        let Some(role) = msg["role"].as_str() else {
            return false;
        };
        if role == "toolResult" {
            let id = msg["toolCallId"].as_str().unwrap_or("");
            if msg["isError"] == true {
                self.edits.remove(id);
            }
            return self.finish(id, &msg["content"]);
        }
        if !matches!(role, "assistant" | "user") {
            return false;
        }
        if let Some(text) = msg["content"].as_str() {
            return self.text(role, text);
        }
        let mut dirty = false;
        for part in msg["content"].as_array().into_iter().flatten() {
            dirty |= match part["type"].as_str() {
                Some("text") => self.text(role, part["text"].as_str().unwrap_or("")),
                Some("image") => self.attachment(part),
                Some("thinking")
                    if role == "assistant" && visible_thinking && part["redacted"] != true =>
                {
                    self.text("summary", part["thinking"].as_str().unwrap_or(""))
                }
                Some("toolCall" | "tool_use") if role == "assistant" => self.tool(part),
                Some("tool_result") if role == "user" => {
                    let id = part["tool_use_id"].as_str().unwrap_or("");
                    if part["is_error"] == true {
                        if let Some(Entry::Agent { state, .. }) =
                            self.pending.get(id).and_then(|i| self.entries.get_mut(*i))
                        {
                            *state = crate::conversation::AgentState::Failed;
                        }
                        self.edits.remove(id);
                    }
                    self.finish(id, &part["content"])
                }
                _ => false,
            }
        }
        dirty
    }
}

fn edit_diff(edit: &Value) -> Option<String> {
    let old = edit["old_string"]
        .as_str()
        .or_else(|| edit["oldText"].as_str())?;
    let new = edit["new_string"]
        .as_str()
        .or_else(|| edit["newText"].as_str())?;
    Some(format!(
        "-{}\n+{}",
        old.replace('\n', "\n-"),
        new.replace('\n', "\n+")
    ))
}

#[cfg(test)]
mod tests;
