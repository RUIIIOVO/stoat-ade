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

// Codex paints an animated dot pattern into whitespace, including the
// gutter and the spaces between words. Only de-noise the decorated editor.
fn dot(ch: char) -> bool {
    matches!(ch, '⠁' | '⠂' | '⠄' | '⡀' | '⠈' | '⠐' | '⠠' | '⢀')
}
fn gutter(line: &str) -> bool {
    line.chars().all(|ch| ch.is_whitespace() || dot(ch))
}

fn text(lines: &[&str], prefix: &str, indent: &str) -> Option<String> {
    let (first, rest) = lines.split_first()?;
    let first = first.trim_start().strip_prefix(prefix)?;
    let mut body = first
        .strip_prefix([' ', '\u{a0}'])
        .unwrap_or(first)
        .trim_end()
        .to_owned();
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
            let start = lines
                .iter()
                .rposition(|s| s.trim_start().starts_with('›'))?;
            let after = &lines[start + 1..];
            // The status row follows the blank gutter below the editable area.
            // Allow wrapped shortcut/warning legends below it.
            let end = after.iter().enumerate().rev().take(6).find_map(|(i, s)| {
                let (name, _) = s.trim().split_once(" · ")?;
                (i > 0
                    && gutter(after[i - 1])
                    && !name.contains(['←', '?', '⚠', '›'])
                    && !name.is_empty()
                    && name.len() < 160)
                    .then_some(start + 1 + i)
            })?;
            let decorated = lines[end - 1].chars().any(dot)
                || (start > 0 && gutter(lines[start - 1]) && lines[start - 1].chars().any(dot));
            let mut draft = if decorated {
                let clean = lines[start..end]
                    .iter()
                    .map(|s| s.replace(dot, " "))
                    .collect::<Vec<_>>();
                text(
                    &clean.iter().map(String::as_str).collect::<Vec<_>>(),
                    "›",
                    "  ",
                )?
            } else {
                text(&lines[start..end], "›", "  ")?
            };
            if matches!(
                draft.as_str(),
                "Ask Codex to do anything" | "Ask Codex anything" | "Ask Codex to do something"
            ) {
                draft.clear();
            }
            (draft, lines[end].trim())
        }
        "claude" | "pi" => {
            let end = lines.iter().rposition(|s| rule(s))?;
            if lines.len() - end > 7 {
                return None;
            }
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
    if body.trim().is_empty() {
        body.clear();
    }
    let folded = body.contains("[Pasted Content")
        || body.contains("[Pasted text")
        || body.contains("[Image #")
        || body.contains("[paste #")
        || body.contains("[Paste #")
        || body.len() > 128 * 1024;
    Some(Editor {
        draft: (!folded).then_some(body),
        footer,
    })
}

impl Terminal {
    pub fn editor<'a>(&self, screen: &'a str) -> Option<Editor<'a>> {
        if self.state != "live"
            || self.has_active_task()
            || self.is_shell()
            || self.agent.as_ref() != self.labels.get("stoat-agent")
        {
            return None;
        }
        editor(self.agent.as_deref()?, screen)
    }
}

impl Client {
    // Only reconcile an edit at explicit submission. Switching views itself
    // never sends keys, changes the CLI selection, or submits the prompt.
    pub(super) fn submit_edit(
        &self,
        t: &Terminal,
        current: &str,
        text: &str,
    ) -> Result<(), String> {
        if current == text {
            return self.keys(&t.address, &["enter"]);
        }
        // In Codex, Ctrl+E moves to the line end. Ctrl+U removes a line's
        // contents and then its preceding newline in separate keystrokes.
        let breaks = current.matches('\n').count();
        if breaks > 0 && (t.agent.as_deref() != Some("codex") || breaks >= 32) {
            return Err("draft: review the multi-line edit in the terminal".into());
        }
        let mut keys = vec!["ctrl+e"];
        for _ in 0..breaks {
            keys.extend(["right", "ctrl+e"]);
        }
        keys.extend(std::iter::repeat_n("ctrl+u", 2 * breaks + 1));
        self.keys(&t.address, &keys)?;
        for _ in 0..15 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let screen = self.read(&t.address, 0)?;
            let Some(value) = t.editor(&screen).and_then(|v| v.draft) else {
                continue;
            };
            if value.is_empty() {
                return self.send(&t.address, text);
            }
            if !current.starts_with(&value) {
                break;
            }
        }
        Err("draft: the terminal editor changed".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_copy_the_live_prompt() {
        let screen = "› old\n\n• reply\n\n› 草稿 731 • 保留 draft\n  第二行\n\n  GPT-6.3 Astra high · ~ · Say hi\n  ← for agents · ? for shortcuts\n  ⚠ 1 warning · f2 to view";
        let edit = editor("codex", screen).unwrap();
        assert_eq!(edit.draft.as_deref(), Some("草稿 731 • 保留 draft\n第二行"));
        assert_eq!(edit.footer, "GPT-6.3 Astra high · ~ · Say hi");
        assert!(editor("terminal", screen).is_none());
        assert!(editor("codex", "› old prompt\n\n• reply").is_none());
        assert!(
            editor(
                "codex",
                &format!("{screen}\nSelect Model and Effort\nenter select · esc back")
            )
            .is_none()
        );
    }

    #[test]
    fn decoration_placeholders_and_folded_pastes_are_not_messages() {
        for (input, expected) in [
            ("⠁Ask Codex to do anything⡀", Some("")),
            (" 保留⠐draft⠈", Some("保留 draft")),
            (" [Pasted Content 1250 chars]", None),
        ] {
            let screen = format!("⠂ ⡀\n›{input}\n  ⢀\nGPT-6.2 Astra xhigh · /work");
            assert_eq!(editor("codex", &screen).unwrap().draft.as_deref(), expected);
        }
    }

    #[test]
    fn bounded_editors_ignore_history_and_trust_dialogs() {
        let claude = "❯ old\n────────\n❯ hello\n────────\n  ? for shortcuts";
        assert_eq!(
            editor("claude", claude).unwrap().draft.as_deref(),
            Some("hello")
        );
        assert!(editor("claude", &format!("Trust this folder?\n{claude}")).is_none());
        let pi = "────────\nfirst\nsecond\n────────\n/work\n0% (provider) family/model • high";
        assert_eq!(
            editor("pi", pi).unwrap().draft.as_deref(),
            Some("first\nsecond")
        );
    }
}
