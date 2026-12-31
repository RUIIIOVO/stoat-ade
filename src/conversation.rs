//! A pane has one attached terminal, regardless of the active view.
//! The transcript comes from the agent. Only the terminal view draws PTY output.
mod composer;
pub(crate) use composer::slash::is_command;
mod terminal;
mod thread;

use crate::app::{App, Kind};
use crate::spacing as sp;
use egui::{Color32, Rect, Ui};
use std::collections::HashMap;

#[derive(Default)]
pub struct ConversationUi {
    pub preview: Option<thread::preview::Preview>,
    sessions: HashMap<u64, Session>,
}

#[derive(Default)]
struct Session {
    terminal: terminal::Terminal,
    entries: Vec<Entry>,
    usage: Option<crate::transcripts::Usage>,
    composing: bool,
    commands: composer::slash::Menu,
    choices: stoat_link::Choices,
    permission: Option<stoat_herdr::Permission>,
    earlier: usize,
    hold_scroll: bool,
    selection: thread::Selection,
    tried_resume: bool,
    handoff_until: Option<std::time::Instant>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub text: String,
    pub time: Option<String>,
}

impl From<&str> for Message {
    fn from(text: &str) -> Self {
        Self {
            text: text.into(),
            time: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AgentState {
    Active,
    Complete,
    Failed,
    Closed,
}

impl AgentState {
    pub fn presentation(
        self,
        prefs: &crate::settings::Settings,
        c: &crate::visual::Palette,
    ) -> (&'static str, Color32) {
        match self {
            Self::Active => (prefs.t("处理中", "Working"), c.accent),
            Self::Complete => (prefs.t("已完成", "Completed"), c.positive),
            Self::Failed => (prefs.t("失败", "Failed"), c.negative),
            Self::Closed => (prefs.t("已结束", "Closed"), c.muted),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Agent {
        id: String,
        name: String,
        state: AgentState,
        details: String,
    },
    Image(std::sync::Arc<str>),
    User(Message),
    Reply(Message),
    Thinking(String),
    Tool {
        command: String,
        output: String,
    },
    File {
        path: String,
        diff: String,
    },
}

pub use stoat_herdr::interactive_prompt;

pub fn begin_handoff(state: &mut ConversationUi, id: u64) {
    // PTY echo can arrive a frame or two after switching via the keyboard.
    state.sessions.entry(id).or_default().handoff_until =
        Some(std::time::Instant::now() + std::time::Duration::from_millis(600));
}

pub fn choices(
    state: &mut ConversationUi,
    id: u64,
    choices: stoat_link::Choices,
    permission: Option<stoat_herdr::Permission>,
) {
    let session = state.sessions.entry(id).or_default();
    session.choices = choices;
    session.permission = permission;
}

pub fn transcript(
    state: &mut ConversationUi,
    id: u64,
    entries: Vec<Entry>,
    usage: Option<crate::transcripts::Usage>,
) {
    let session = state.sessions.entry(id).or_default();
    session.entries = entries;
    session.usage = usage;
}

pub fn reset(state: &mut ConversationUi, id: u64, cols: u16, rows: u16) {
    state.sessions.entry(id).or_default().terminal = terminal::Terminal::new(cols, rows);
}

pub fn paste_pending(state: &ConversationUi) -> bool {
    state
        .sessions
        .values()
        .any(|session| session.terminal.pending_paste.is_some())
}

pub fn detach(state: &mut ConversationUi, id: u64) {
    if let Some(session) = state.sessions.get_mut(&id) {
        session.terminal = terminal::Terminal::new(1, 1);
    }
}

pub fn remove(state: &mut ConversationUi, id: u64) {
    state.sessions.remove(&id);
}

pub fn ingest(state: &mut ConversationUi, id: u64, bytes: &[u8]) {
    state.sessions.entry(id).or_default().terminal.ingest(bytes);
}

fn gutter(width: f32) -> f32 {
    if width <= 440. {
        sp::COMPACT_GUTTER
    } else {
        sp::GUTTER
    }
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let channel = |a: u8, b: u8| (f32::from(a) * (1. - t) + f32::from(b) * t).round() as u8;
    Color32::from_rgb(
        channel(a.r(), b.r()),
        channel(a.g(), b.g()),
        channel(a.b(), b.b()),
    )
}

// ScrollArea ignores wheel events during a drag. Route them only to the
// selection owner, and keep scrolling while the pointer rests on an edge.
fn scroll_selection(ui: &Ui, viewport: Rect) {
    let Some(pointer) = ui.ctx().pointer_interact_pos() else {
        return;
    };
    let (wheel, dt) = ui.input_mut(|i| {
        (
            std::mem::take(&mut i.smooth_scroll_delta.y),
            i.stable_dt.min(0.05),
        )
    });
    let edge = (viewport.height() * 0.2).min(20.);
    let top = viewport.top() + edge - pointer.y;
    let bottom = pointer.y - (viewport.bottom() - edge);
    let speed = (top.max(0.) - bottom.max(0.)) * 16.;
    let delta = if wheel != 0. {
        wheel
    } else {
        speed.clamp(-900., 900.) * dt
    };
    let content = ui.min_rect();
    let delta = delta.clamp(
        (viewport.bottom() - content.bottom()).min(0.),
        (viewport.top() - content.top()).max(0.),
    );
    if delta != 0. {
        ui.scroll_with_delta(egui::vec2(0., delta));
    }
}

pub fn show(ui: &mut Ui, app: &mut App, id: u64) {
    let Some(pane) = app.state.panes.get(&id) else {
        return;
    };
    let terminal = pane.cli || pane.kind == Kind::Terminal;
    let request = app.focus == Some(id) && app.state.active == Some(id) && !app.blocked();
    if request {
        app.focus = None;
    }
    let mut session = app.conversation_ui.sessions.remove(&id).unwrap_or_default();
    if pane.kind == Kind::Codex && session.terminal.resume_locked() {
        if !session.tried_resume && !app.configuring.contains(&id) {
            session.tried_resume = true;
            app.retry_resume(id);
        }
    } else {
        session.tried_resume = false;
    }
    if terminal {
        session.terminal.show(ui, app, id, request);
    } else {
        // Text selection uses a distinct background, independent of pane focus.
        let c = crate::visual::palette(ui.ctx());
        let amount = if ui.visuals().dark_mode { 0.30 } else { 0.22 };
        let selection = &mut ui.visuals_mut().selection;
        selection.bg_fill = c.canvas.lerp_to_gamma(c.accent, amount);
        selection.stroke.color = c.ink;
        if let Some(deadline) = session.handoff_until {
            let pane = app.state.panes.get_mut(&id).unwrap();
            if pane.mirror.pending
                && pane.recipient.is_none()
                && !matches!(
                    pane.status,
                    crate::app::Status::Waiting | crate::app::Status::Running
                )
                && let Some(edit) =
                    stoat_herdr::editor(pane.kind.icon(), &session.terminal.live_screen())
            {
                stoat_link::desktop::models::apply_footer(
                    &mut session.choices,
                    pane.kind.icon(),
                    edit.footer,
                );
                if let Some(text) = edit.draft.map(|text| {
                    if pane.kind == Kind::Claude && session.terminal.claude_suggestion(&text) {
                        String::new()
                    } else {
                        text
                    }
                }) && pane.mirror.capture(&mut pane.draft, text)
                {
                    let key = egui::Id::new(("draft", id));
                    let mut state = egui::TextEdit::load_state(ui.ctx(), key).unwrap_or_default();
                    state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::one(
                            egui::text::CCursor::new(pane.draft.chars().count()),
                        )));
                    state.store(ui.ctx(), key);
                }
            }
            if !pane.mirror.pending || std::time::Instant::now() >= deadline {
                session.handoff_until = None;
                pane.mirror.pending = false;
            } else {
                ui.ctx().request_repaint_after(
                    deadline.saturating_duration_since(std::time::Instant::now()),
                );
            }
        }
        let area = ui.available_rect_before_wrap();
        let width = (area.width() - 2. * gutter(area.width())).clamp(1., sp::THREAD_WIDTH);
        let mut body = Rect::from_center_size(area.center(), egui::vec2(width, area.height()));
        let pane = &app.state.panes[&id];
        let folder = if pane.kind == Kind::Claude
            && pane.waiting.is_some()
            && pane.host == 0
            && !pane.shell
            && pane.launch_id.is_some()
        {
            let screen = session.terminal.live_screen();
            stoat_herdr::claude_folder_prompt(pane.waiting.as_ref(), &screen, &pane.cwd)
        } else {
            None
        };
        // Keep the trust decision reachable in short split panes, even if
        // the disabled composer contains a multi-line draft.
        if folder.is_none()
            || (body.height() >= sp::PANE_MIN_HEIGHT + sp::COMPOSER_LIMIT
                && pane.draft.is_empty()
                && pane.references.is_empty()
                && pane.recipient.is_none())
        {
            body.max.y =
                composer::show(ui, app, id, body, &mut session, request) - sp::THREAD_EDGE_GAP;
        }
        body.min.y += sp::THREAD_EDGE_GAP;
        if let Some(prompt) = folder {
            thread::folder_prompt(ui, app, id, body, c, prompt);
        } else if body.is_positive() {
            thread::show(ui, app, id, body, &mut session);
        }
    }
    if app.state.panes.contains_key(&id) {
        app.conversation_ui.sessions.insert(id, session);
    }
}

#[cfg(test)]
pub(crate) fn recorded_turns(
    ui: &ConversationUi,
    id: u64,
) -> Option<(&[Entry], crate::transcripts::Usage)> {
    let session = ui.sessions.get(&id)?;
    Some((&session.entries, session.usage?))
}

pub fn show_child(ui: &mut Ui, app: &mut App, id: u64) {
    let mut session = app.conversation_ui.sessions.remove(&id).unwrap_or_default();
    let area = ui.available_rect_before_wrap();
    let width = (area.width() - 2. * gutter(area.width())).clamp(1., sp::THREAD_WIDTH);
    let rect = Rect::from_center_size(
        area.center(),
        egui::vec2(width, (area.height() - 2. * sp::THREAD_EDGE_GAP).max(1.)),
    );
    thread::show(ui, app, id, rect, &mut session);
    app.conversation_ui.sessions.insert(id, session);
}
