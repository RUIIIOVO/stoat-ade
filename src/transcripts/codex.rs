//! Read user-facing events in their recorded order. Response-item messages
//! can contain developer instructions, system context and private reasoning.
use super::{Entry, Log, Value};

impl Log {
    pub(super) fn codex(&mut self, record: &Value) -> bool {
        let before = self.entries.len();
        let dirty = self.codex_event(record);
        self.stamp(before, record);
        dirty
    }

    fn codex_event(&mut self, record: &Value) -> bool {
        let p = &record["payload"];
        let Some(kind) = p["type"].as_str() else {
            return false;
        };
        let id = p["call_id"].as_str().unwrap_or("");
        match (record["type"].as_str(), kind) {
            (Some("event_msg"), "token_count") => {
                if let Some(usage) = super::Usage::codex(&p["info"])
                    && self.usage != Some(usage)
                {
                    self.usage = Some(usage);
                    return true;
                }
                false
            }
            (Some("event_msg"), "item_completed") => {
                let item = &p["item"];
                self.codex_item(item["id"].as_str().unwrap_or(""), item)
            }
            (Some("event_msg"), "task_started") => {
                self.last_codex_item = None;
                false
            }
            (Some("event_msg"), "user_message" | "agent_message") => {
                let role = if kind == "user_message" {
                    "user"
                } else {
                    "assistant"
                };
                self.codex_text(role, p["message"].as_str().unwrap_or(""), false)
            }
            (Some("event_msg"), "agent_reasoning") => {
                self.codex_text("summary", p["text"].as_str().unwrap_or(""), false)
            }
            (Some("response_item"), "reasoning") => {
                // Only summary_text is public. Never read raw_content or encrypted_content.
                let summary = p["summary"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|part| part["type"] == "summary_text")
                    .filter_map(|part| part["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n\n");
                self.codex_text("summary", &summary, false)
            }
            (Some("response_item"), "function_call" | "custom_tool_call" | "local_shell_call") => {
                let name = p["name"].as_str().unwrap_or("shell");
                // The exec wrapper emits its own nested CommandExecution,
                // FileChange etc. with independent IDs. Agent actions have
                // their own SubAgentActivity rows and child tabs.
                if self.completed.contains_key(id)
                    || (kind == "custom_tool_call" && name == "exec")
                    || matches!(
                        name,
                        "spawn_agent"
                            | "wait_agent"
                            | "send_message"
                            | "followup_task"
                            | "interrupt_agent"
                    )
                {
                    return false;
                }
                let args = p["arguments"]
                    .as_str()
                    .and_then(|s| serde_json::from_str::<Value>(s).ok())
                    .unwrap_or_else(|| p["arguments"].clone());
                // Polling the wrapper does not represent another user-visible action.
                if name == "wait" && args.get("cell_id").is_some() {
                    return false;
                }
                let command = args["cmd"]
                    .as_str()
                    .or_else(|| args["command"].as_str())
                    .or_else(|| args["title"].as_str())
                    .unwrap_or(name);
                let dirty = self.start(id, command.into());
                if dirty
                    && name == "apply_patch"
                    && let Some(input) = p["input"].as_str().or_else(|| args["input"].as_str())
                {
                    self.patches.insert(id.into(), input.to_owned());
                }
                dirty
            }
            (Some("response_item"), "function_call_output" | "custom_tool_call_output") => {
                if self.completed.contains_key(id) {
                    return false;
                }
                let dirty = self.finish(id, &p["output"]);
                if let Some(input) = self.patches.remove(id)
                    && p["output"].as_str().is_some_and(|s| s.contains("Success."))
                {
                    self.patch(&input);
                    self.completed.insert(id.into(), self.entries.len() - 1);
                }
                dirty
            }
            (Some("event_msg"), "exec_command_end" | "patch_apply_end") => self.codex_item(id, p),
            _ => false,
        }
    }

    fn codex_text(&mut self, role: &str, text: &str, item: bool) -> bool {
        // Some versions write both the item and a compatibility event. A
        // repeated message in a later turn must remain a separate message.
        let duplicate = self.last_codex_item == Some(!item)
            && match (role, self.entries.last()) {
                ("summary", Some(Entry::Thinking(previous))) => previous == text,
                ("user", Some(Entry::User(previous)))
                | ("assistant", Some(Entry::Reply(previous))) => previous.text == text,
                _ => false,
            };
        if duplicate {
            self.last_codex_item = None;
            return false;
        }
        let dirty = self.text(role, text);
        if dirty {
            self.last_codex_item = Some(item);
        }
        dirty
    }

    fn codex_item(&mut self, id: &str, item: &Value) -> bool {
        if self.completed.contains_key(id) {
            return false;
        }
        let before = self.entries.len();
        let Some(kind) = item["type"].as_str() else {
            return false;
        };
        let dirty = match kind {
            "SubAgentActivity" | "subAgentActivity" | "sub_agent_activity" => self.activity(item),
            "ImageView" => self.attachment(item),
            "UserMessage" | "user_message" | "userMessage" | "AgentMessage" | "agent_message"
            | "agentMessage" => {
                let role = if kind.starts_with(['U', 'u']) {
                    "user"
                } else {
                    "assistant"
                };
                let text = item["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|part| matches!(part["type"].as_str(), Some("text" | "Text")))
                    .filter_map(|part| part["text"].as_str())
                    .collect::<String>();
                let mut changed = self.codex_text(role, &text, true);
                for part in item["content"].as_array().into_iter().flatten() {
                    changed |= self.attachment(part);
                }
                changed
            }
            "Reasoning" | "reasoning" => {
                let summary = item["summary_text"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("\n\n");
                self.codex_text("summary", &summary, true)
            }
            "CommandExecution" | "command_execution" | "commandExecution" | "exec_command_end" => {
                let argv = item["command"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>();
                let command = match argv.as_slice() {
                    [_, "-c" | "-lc" | "-Command", cmd] => cmd.to_string(),
                    [] => item["command"].as_str().unwrap_or("shell").to_owned(),
                    _ => argv.join(" "),
                };
                self.start(id, command);
                self.finish(id, &item["aggregated_output"])
            }
            "McpToolCall" | "mcp_tool_call" | "mcpToolCall" => {
                let server = item["server"].as_str().unwrap_or("MCP");
                let name = item["tool"].as_str().unwrap_or("");
                let command = format!("{server} · {name}");
                if let Some(i) = self.pending.get(id)
                    && let Entry::Tool { command: title, .. } = &mut self.entries[*i]
                    && title == name
                {
                    title.clone_from(&command);
                }
                self.start(id, command);
                let content = item["result"]
                    .get("content")
                    .or_else(|| item["error"].get("message"))
                    .unwrap_or(&item["status"]);
                self.finish(id, content)
            }
            "WebSearch" | "web_search" | "webSearch" | "Extension"
                if kind != "Extension" || item["kind"] == "web.search" =>
            {
                let query = item["query"].as_str().unwrap_or("");
                self.start(id, format!("Web · {query}"));
                let results = item["results"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|result| result["url"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                self.finish(id, &Value::String(results))
            }
            "FileChange" | "file_change" | "fileChange" | "patch_apply_end" => {
                self.patches.remove(id);
                let success = item["success"] == true || item["status"] == "completed";
                let result = if success {
                    &item["stdout"]
                } else {
                    &item["stderr"]
                };
                let output = if result.as_str().is_some_and(|s| !s.is_empty()) {
                    result
                } else {
                    &item["status"]
                };
                if !success {
                    self.start(id, "apply_patch".to_string());
                }
                let finished = self.finish(id, output);
                if success {
                    for (path, change) in item["changes"].as_object().into_iter().flatten() {
                        if let Some(diff) = change["unified_diff"]
                            .as_str()
                            .or_else(|| change["content"].as_str())
                        {
                            self.entries.push(Entry::File {
                                path: path.clone(),
                                diff: diff.to_owned(),
                            });
                        }
                    }
                }
                finished || self.entries.len() > before
            }
            _ => false,
        };
        if dirty && !id.is_empty() {
            let index = self
                .pending
                .get(id)
                .copied()
                .unwrap_or(before.min(self.entries.len().saturating_sub(1)));
            self.completed.insert(id.into(), index);
        }
        dirty
    }

    fn patch(&mut self, input: &str) {
        let mut current = None;
        for line in input.lines() {
            if let Some(path) = ["*** Update File: ", "*** Add File: ", "*** Delete File: "]
                .iter()
                .find_map(|prefix| line.strip_prefix(prefix))
            {
                self.entries.push(Entry::File {
                    path: path.to_owned(),
                    diff: String::new(),
                });
                current = self.entries.last_mut();
            } else if line != "*** End Patch"
                && let Some(Entry::File { diff, .. }) = &mut current
            {
                diff.push_str(line);
                diff.push('\n');
            }
        }
    }
}
