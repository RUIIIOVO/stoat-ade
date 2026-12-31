//! Structured, user-visible activity and attachments.
use super::{Entry, Log, Value};
use crate::conversation::AgentState;

impl Log {
    pub(super) fn notification(&mut self, content: &Value) -> bool {
        let Some(text) = content.as_str() else {
            return false;
        };
        let value = |tag: &str| {
            text.split_once(&format!("<{tag}>"))?
                .1
                .split_once(&format!("</{tag}>"))
                .map(|(v, _)| v.trim())
        };
        let (Some(call), Some(task)) = (value("tool-use-id"), value("task-id")) else {
            return false;
        };
        if self.agent_ids.get(call).is_none_or(|id| id != task) {
            return false;
        }
        let Some(Entry::Agent { state, details, .. }) = self
            .pending
            .get(call)
            .and_then(|i| self.entries.get_mut(*i))
        else {
            return false;
        };
        *state = match value("status") {
            Some("completed") => AgentState::Complete,
            Some("failed" | "error") => AgentState::Failed,
            Some("cancelled" | "stopped" | "killed") => AgentState::Closed,
            _ => return false,
        };
        if let Some(result) = value("result").filter(|s| !s.is_empty()) {
            *details = result.to_string();
        }
        true
    }

    pub(super) fn activity(&mut self, item: &Value) -> bool {
        let Some(key) = item["agent_thread_id"].as_str().filter(|s| !s.is_empty()) else {
            return false;
        };
        let Some(name) = item["agent_path"].as_str().filter(|s| !s.is_empty()) else {
            return false;
        };
        let state = match item["kind"].as_str() {
            Some("started" | "interacted") => AgentState::Active,
            Some("completed") => AgentState::Complete,
            Some("failed" | "errored") => AgentState::Failed,
            Some("closed" | "cancelled") => AgentState::Closed,
            _ => return false,
        };
        let details = ["model", "reasoning_effort"]
            .iter()
            .filter_map(|k| item[*k].as_str())
            .collect::<Vec<_>>()
            .join(" · ");
        if let Some(Entry::Agent {
            state: old,
            details: previous,
            ..
        }) = self
            .entries
            .iter_mut()
            .rev()
            .find(|entry| matches!(entry,Entry::Agent{id,..} if id==key))
        {
            *old = state;
            if !details.is_empty() {
                *previous = details;
            }
        } else {
            self.entries.push(Entry::Agent {
                id: key.into(),
                name: name.into(),
                state,
                details,
            });
        }
        true
    }

    pub(super) fn attachment(&mut self, part: &Value) -> bool {
        let source = match part["type"].as_str() {
            Some("ImageView" | "local_image" | "localImage") => {
                part["path"].as_str().map(std::sync::Arc::from)
            }
            Some("image" | "Image" | "input_image") => {
                if let Some(url) = part["url"]
                    .as_str()
                    .or_else(|| part["image_url"].as_str())
                    .filter(|url| url.starts_with("data:image/"))
                {
                    Some(url.into())
                } else {
                    let src = if part["source"].is_object() {
                        &part["source"]
                    } else {
                        part
                    };
                    let (Some(mime), Some(data)) = (
                        src["media_type"]
                            .as_str()
                            .or_else(|| src["mimeType"].as_str()),
                        src["data"].as_str(),
                    ) else {
                        return false;
                    };
                    if !matches!(src["type"].as_str(), Some("base64" | "image"))
                        || !mime.starts_with("image/")
                    {
                        return false;
                    }
                    Some(format!("data:{mime};base64,{data}").into())
                }
            }
            _ => None,
        };
        let Some(source) = source else { return false };
        self.entries.push(Entry::Image(source));
        true
    }
}
