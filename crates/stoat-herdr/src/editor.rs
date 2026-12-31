//! The CLI owns the edit buffer. Read only the live editor and its footer, never
//! the transcript, a menu, a password prompt or a shell's command line.
use super::{Client, Terminal, decode, interactive_prompt, json};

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

fn codex_placeholder(input: &str) -> bool {
    matches!(
        input,
        "Ask Codex to do anything" | "Ask Codex anything" | "Ask Codex to do something"
    )
}

fn codex_status(line: &str) -> bool {
    let line = line.trim();
    // A single status item has no middle dot. Do not accept any indented
    // line as the footer: it might be a continuation of a multi-line edit.
    line == "? for shortcuts"
        || line
            .strip_suffix("% context left")
            .is_some_and(|n| n.parse::<u8>().is_ok())
        || line
            .strip_prefix("GPT-")
            .is_some_and(|name| name.starts_with(|c: char| c.is_ascii_digit()))
        || line.split_once(" · ").is_some_and(|(name, _)| {
            !name.contains(['←', '?', '⚠', '›']) && !name.is_empty() && name.len() < 160
        })
}

fn pi_footer(tail: &[&str]) -> bool {
    // Pi has no prompt glyph. Its two rules alone can belong to a table
    // or an approval dialog. Require the cwd and context-usage footer.
    let [cwd, stats, ..] = tail else {
        return false;
    };
    let path = cwd.trim();
    (path.starts_with(['~', '/']) || path.as_bytes().get(1) == Some(&b':'))
        && (stats.contains('%') || stats.contains("?/"))
}

pub fn editor<'a>(agent: &str, screen: &'a str) -> Option<Editor<'a>> {
    if interactive_prompt(screen) {
        return None;
    }
    let lines = screen.trim_end().lines().collect::<Vec<_>>();
    parse(agent, &lines).map(|(edit, _)| edit)
}

/// Narrow menu detection only when a complete empty editor and its footer
/// establish that earlier text belongs to the transcript. Keep the entire
/// tail, since an overlay can appear *after* a previously drawn editor.
pub(super) fn empty_editor_tail(screen: &str) -> Option<&str> {
    let lines = screen.trim_end().lines().collect::<Vec<_>>();
    for agent in ["codex", "claude", "pi"] {
        if let Some((edit, start)) = parse(agent, &lines)
            && edit.draft.as_deref() == Some("")
            && !rule(edit.footer)
        {
            let offset = screen
                .split_inclusive('\n')
                .take(start)
                .map(str::len)
                .sum::<usize>();
            return Some(&screen[offset..]);
        }
    }
    None
}

fn parse<'a>(agent: &str, lines: &[&'a str]) -> Option<(Editor<'a>, usize)> {
    let (mut body, footer, start) = match agent {
        "codex" => {
            let start = lines
                .iter()
                .rposition(|s| s.trim_start().starts_with('›'))?;
            let after = &lines[start + 1..];
            let has_hint = codex_placeholder(lines[start].trim_start().strip_prefix('›')?.trim());
            // The status row follows the blank gutter below the editable area.
            // Allow wrapped shortcut/warning legends below it.
            let end = after.iter().enumerate().rev().take(6).find_map(|(i, s)| {
                (i > 0
                    && gutter(after[i - 1])
                    && (codex_status(s) || (has_hint && i == 1 && after.len() == 2)))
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
            if codex_placeholder(&draft) {
                draft.clear();
            }
            (draft, lines[end].trim(), start)
        }
        "claude" | "pi" => {
            // Pi marks clipped input with a "↑/↓ N more" border. Skipping
            // that border would pair the last rule with a stale editor.
            let border = |s: &&str| s.trim_start().starts_with("───");
            let end = lines.iter().rposition(border)?;
            let start = lines[..end].iter().rposition(border)?;
            if lines.len() - end > 7 || start + 1 == end || !rule(lines[start]) || !rule(lines[end])
            {
                return None;
            }
            let region = &lines[start + 1..end];
            let (draft, footer) = if agent == "claude" {
                (text(region, "❯", "  ")?, lines.last()?.trim())
            } else {
                let tail = &lines[end + 1..];
                if !tail.is_empty() && !pi_footer(tail) {
                    return None;
                }
                let mut draft = region.join("\n");
                draft.truncate(draft.trim_end().len());
                // A third line can contain arbitrary extension status text.
                (draft, tail.get(1).copied().unwrap_or(lines[end]).trim())
            };
            (draft, footer, start)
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
    Some((
        Editor {
            draft: (!folded).then_some(body),
            footer,
        },
        start,
    ))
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

/// Claude paints suggestions in dim text, with the caret before the first
/// glyph. A literal "Try …" typed by the user must remain a real draft.
pub fn claude_suggestion(screen: &vt100::Screen, draft: &str) -> bool {
    let (row, col) = screen.cursor_position();
    if draft.is_empty()
        || draft.contains('\n')
        || col != 2
        || !screen
            .cell(row, 0)
            .is_some_and(|cell| cell.contents() == "❯")
    {
        return false;
    }
    let mut suggestion = String::new();
    for x in col..screen.size().1.get() {
        let Some(cell) = screen.cell(row, x) else {
            return false;
        };
        if !cell.contents().trim().is_empty() && !cell.dim() {
            return false;
        }
        suggestion.push_str(cell.contents());
    }
    suggestion.trim_end() == draft
}

impl Client {
    // terminal.read omits attributes. Inspect only a nonempty Claude input
    // via a short-lived, read-only attachment using the existing dimensions.
    pub(super) fn suggestion(&self, t: &Terminal, draft: &str) -> bool {
        use std::{num::NonZeroU16, time::Duration};
        let (Some(rows), Some(cols)) = (NonZeroU16::new(t.rows), NonZeroU16::new(t.cols)) else {
            return false;
        };
        if t.agent.as_deref() != Some("claude")
            || draft.is_empty()
            || draft.contains('\n')
            || t.rows > 500
            || t.cols > 1000
        {
            return false;
        }
        let Ok(stream) = self.attach_with_history(&t.address, t.cols, t.rows, 0) else {
            return false;
        };
        let Ok(first) = stream.output.recv_timeout(Duration::from_millis(250)) else {
            return false;
        };
        let mut parser = vt100::Parser::new(rows, cols, 0);
        parser.process(&first);
        for bytes in stream.output.try_iter().take(16) {
            parser.process(&bytes);
        }
        claude_suggestion(parser.screen(), draft)
    }

    // Core's draft protection expires after a quiet period. Its idle flag
    // alone cannot establish that a native editor is empty. Even for agents
    // launched in a shell we must inspect the editor, without mirroring it.
    pub(super) fn submission_input(&self, t: &Terminal) -> Result<Option<String>, String> {
        let mut snapshot = self.rpc("terminal.read", json!({"terminal":t.address,"lines":0}))?;
        if !t.usable_screen(&snapshot) {
            return Err("editor: incomplete terminal snapshot".into());
        }
        let screen: String = decode(snapshot["text"].take())?;
        if interactive_prompt(&screen) {
            return Err("blocked: finish the current prompt in the native terminal".into());
        }
        let agent = t.agent.as_deref().ok_or("missing: no active agent")?;
        let lines = screen.trim_end().lines().collect::<Vec<_>>();
        let (edit, _) = parse(agent, &lines)
            .filter(|(edit, _)| agent != "pi" || !rule(edit.footer))
            .ok_or("editor: cannot identify native input")?;
        if edit
            .draft
            .as_deref()
            .is_some_and(|text| self.suggestion(t, text))
        {
            return Ok(Some(String::new()));
        }
        if snapshot["complete"] != true && edit.draft.as_deref() != Some("") {
            return Err("draft: review the recovered terminal edit".into());
        }
        Ok(edit.draft)
    }

    /// Type into a verified CLI editor without a paste wrapper. Only known
    /// informational menus get Return. Extensions and arguments remain drafts.
    pub fn open_command(&self, t: &Terminal, command: &str) -> Result<(), String> {
        if !command.starts_with('/')
            || command.len() > 512
            || command.chars().any(char::is_control)
            || !matches!(t.agent.as_deref(), Some("codex" | "claude" | "pi"))
            || t.launch_id().is_none()
        {
            return Err("command: invalid command".into());
        }
        let _delivery = self.begin_delivery(t)?;
        let mut live: Terminal = decode(self.rpc("terminal.get", json!({"terminal":t.address}))?)?;
        live.normalize();
        if live.address != t.address
            || live.created_ms != t.created_ms
            || live.launch_id() != t.launch_id()
            || live.state != "live"
            || live.reason.is_some()
            || live.agent != t.agent
            || live.thread != t.thread
            || live.has_active_task()
            || live.labels.get("stoat").map(String::as_str) != Some("1")
        {
            return Err("blocked: session changed".into());
        }
        if self.submission_input(&live)?.as_deref() != Some("") {
            return Err("draft: terminal input is not empty".into());
        }
        let parts = command
            .chars()
            .map(|ch| {
                if ch == ' ' {
                    "space".into()
                } else {
                    ch.to_string()
                }
            })
            .collect::<Vec<_>>();
        let mut keys = parts.iter().map(String::as_str).collect::<Vec<_>>();
        if matches!(command, "/model" | "/resume")
            || (live.agent.as_deref() != Some("pi")
                && matches!(command, "/status" | "/permissions" | "/mcp"))
            || matches!(
                (live.agent.as_deref(), command),
                (Some("pi"), "/settings" | "/session" | "/tree" | "/fork")
                    | (Some("codex"), "/diff" | "/agent")
                    | (
                        Some("claude"),
                        "/help" | "/context" | "/agents" | "/config" | "/login"
                    )
            )
        {
            keys.push("enter");
        }
        self.keys(&t.address, &keys)
    }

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
            let Some(value) = self.submission_input(t)? else {
                break;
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
        assert_eq!(
            editor("pi", &format!("{pi}\nextension")).unwrap().footer,
            "0% (provider) family/model • high"
        );
    }

    #[test]
    fn codex_single_item_footer_still_identifies_the_editor() {
        for (input, status, expected) in [
            ("Ask Codex anything", "feature/branch", ""),
            ("", "? for shortcuts", ""),
            ("", "100% context left", ""),
            ("do not send", "GPT-6.3 Astra", "do not send"),
        ] {
            let screen = format!("› {input}\n\n  {status}");
            assert_eq!(
                editor("codex", &screen).unwrap().draft.as_deref(),
                Some(expected)
            );
        }
        assert!(editor("codex", "›\n\n  still typing").is_none());
    }

    #[test]
    fn an_empty_live_editor_disambiguates_quoted_history_from_a_current_dialog() {
        for (agent, input) in [
            ("codex", "›\n\n  GPT-6.3 Astra · /work"),
            ("claude", "────────\n❯\n────────\n  ? for shortcuts"),
            (
                "pi",
                "────────\n\n────────\n/work\n0% (provider) family/model • high",
            ),
        ] {
            let history = format!("• The dialog said “Trust this folder?”\n{input}");
            assert!(!interactive_prompt(&history), "{agent}");
            assert_eq!(editor(agent, &history).unwrap().draft.as_deref(), Some(""));
            let prompt = format!("{input}\nTrust this folder?");
            assert!(interactive_prompt(&prompt), "{agent}");
            assert!(editor(agent, &prompt).is_none());
        }
        assert!(interactive_prompt("Trust this folder?\n❯ 1. Yes\n  2. No"));
    }

    #[test]
    fn pi_clipped_borders_do_not_expose_a_previous_empty_editor() {
        let prior = "────────\n\n────────";
        for clipped in [
            "─── ↑ 8 more ─────\nhidden\n────────",
            "────────\ntext\n─── ↓ 2 more ────",
        ] {
            assert!(editor("pi", &format!("{prior}\n{clipped}\n/work")).is_none());
        }
        assert!(editor("pi", "────────\n────────\n/work").is_none());
    }

    #[test]
    fn a_box_in_an_active_prompt_is_not_the_pi_editor() {
        assert!(interactive_prompt(
            "Trust this folder?\n────────\n\n────────\n❯ 1. Yes\n  2. No"
        ));
        assert!(interactive_prompt(
            "Would you like to run the following command?\n‣ Yes, proceed\n────────\n\n────────\nEsc to cancel"
        ));
    }
}

#[test]
fn ghost_text_is_not_an_edit() {
    let mut parser = vt100::Parser::default();
    parser.process("❯ \x1b[2mTry \"refactor <filepath>\"\x1b[0m\x1b[1;3H".as_bytes());
    let hint = r#"Try "refactor <filepath>""#;
    assert!(claude_suggestion(parser.screen(), hint));
    assert!(!claude_suggestion(parser.screen(), "other"));
    parser.process(b"T\x1b[1;3H");
    assert!(!claude_suggestion(parser.screen(), hint));
}
