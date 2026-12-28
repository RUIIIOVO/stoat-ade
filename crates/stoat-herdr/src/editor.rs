//! The CLI owns the edit buffer. Read only the live editor and its footer, never
//! the transcript, a menu, a password prompt or a shell's command line.
use super::{Client, Terminal, interactive_prompt};

pub struct Editor<'a> {
    // None means the CLI has folded part of the draft into a placeholder.
    pub draft: Option<String>,
    pub footer: &'a str,
}

fn rule(line: &str) -> bool {
    let line = line.trim();
    line.starts_with("────────") && line.chars().all(|c| c == '─')
}

fn text(lines: &[&str], prefix: &str, indent: &str) -> Option<String> {
    let (first, rest) = lines.split_first()?;
    let first = first.trim_start().strip_prefix(prefix)?;
    let mut body = first.strip_prefix([' ', '\u{a0}']).unwrap_or(first).trim_end().to_owned();
    for line in rest {
        let line = line.trim_end();
        body.push('\n');
        if !line.is_empty() {
            body.push_str(line.strip_prefix(indent)?);
        }
    }
    body.truncate(body.trim_end().len());
    Some(body)
}

pub fn editor<'a>(agent: &str, screen: &'a str) -> Option<Editor<'a>> {
    if interactive_prompt(screen) {
        return None;
    }
    let lines = screen.trim_end().lines().collect::<Vec<_>>();
    let (mut body, footer) = match agent {
        "codex" => {
            let start = lines.iter().rposition(|s| s.trim_start().starts_with('›'))?;
            let after = &lines[start + 1..];
            // The status row follows the blank gutter below the editable area.
            // Allow wrapped shortcut/warning legends below it.
            let end = after.iter().enumerate().rev().take(6).find_map(|(i, s)| {
                let (name, _) = s.trim().split_once(" · ")?;
                (i > 0 && after[i - 1].trim().is_empty()
                    && !name.contains(['←', '?', '⚠', '›'])
                    && !name.is_empty() && name.len() < 160).then_some(start + 1 + i)
            })?;
            let mut draft = text(&lines[start..end], "›", "  ")?;
            if matches!(draft.as_str(), "Ask Codex to do anything" | "Ask Codex anything"
                | "Ask Codex to do something") {
                draft.clear();
            }
            (draft, lines[end].trim())
        }
        "claude" | "pi" => {
            let end = lines.iter().rposition(|s| rule(s))?;
            if lines.len() - end > 7 { return None; }
            let start = lines[..end].iter().rposition(|s| rule(s))?;
            let region = &lines[start + 1..end];
            let draft = if agent == "claude" {
                text(region, "❯", "  ")?
            } else {
                let mut draft = region.join("\n");
                draft.truncate(draft.trim_end().len());
                draft
            };
            (draft, lines.last()?.trim())
        }
        _ => return None,
    };
    if body.trim().is_empty() { body.clear(); }
    let folded = body.contains("[Pasted Content") || body.contains("[Pasted text")
        || body.contains("[Image #") || body.contains("[paste #") || body.contains("[Paste #")
        || body.len() > 128 * 1024;
    Some(Editor { draft: (!folded).then_some(body), footer })
}

impl Terminal {
    pub fn editor<'a>(&self, screen: &'a str) -> Option<Editor<'a>> {
        if self.state != "live" || self.has_active_task() || self.is_shell()
            || self.agent.as_ref() != self.labels.get("stoat-agent") {
            return None;
        }
        editor(self.agent.as_deref()?, screen)
    }
}

impl Client {
    // Only reconcile an edit at explicit submission. Switching views itself
    // never sends keys, changes the CLI selection, or submits the prompt.
    pub(super) fn submit_edit(&self, t: &Terminal, current: &str, text: &str) -> Result<(), String> {
        if current == text {
            return self.keys(&t.address, &["enter"]);
        }
        // Ctrl+U deletes to the beginning of the logical line. Never attempt
        // a partial replacement of a multi-line or collapsed native prompt.
        if current.contains('\n') {
            return Err("draft: review the multi-line edit in the terminal".into());
        }
        self.keys(&t.address, &["ctrl+e", "ctrl+u"])?;
        for _ in 0..15 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let screen = self.read(&t.address, 0)?;
            let Some(value) = t.editor(&screen).and_then(|v| v.draft) else {continue};
            if value.is_empty() {
                return self.send(&t.address, text);
            }
            if value != current {break;}
        }
        Err("draft: the terminal editor changed".into())
    }
}
