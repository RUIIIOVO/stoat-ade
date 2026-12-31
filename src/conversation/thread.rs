use crate::spacing as sp;
mod markdown;
pub(crate) mod preview;
mod selection;
use selection::Blocks;
pub(super) use selection::Selection;

use super::{Entry, Message, Session};
use crate::{
    app::{App, Status},
    settings::Settings,
    visual::{Palette, agent, icon, palette},
};
use egui::{
    Align2, FontId, Frame, Id, Label, Rect, RichText, ScrollArea, Sense, Ui, UiBuilder, vec2,
};

const COPY_SIZE: f32 = sp::MESSAGE_ACTION;
const TIME_SPACE: f32 = sp::MESSAGE_TIME_WIDTH;

/// Keep the control in place while confirming a copy, including in previews.
fn copy_action(ui: &Ui, rect: Rect, id: Id, hint: &str, enabled: bool) -> bool {
    let now = ui.input(|i| i.time);
    let remaining = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or_default() - now;
    let glyph = if remaining > 0. {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(remaining));
        "check"
    } else {
        "copy"
    };
    let pressed = crate::controls::icon_button(ui, rect, id, glyph, hint, enabled).clicked();
    if pressed {
        ui.data_mut(|d| d.insert_temp(id, now + 1.2));
        ui.ctx().request_repaint();
    }
    pressed
}

fn copy_button(
    ui: &Ui,
    message: Rect,
    button: Rect,
    content: &Message,
    visible_text: &str,
    hint: &str,
    c: Palette,
) {
    let id = ui.make_persistent_id("copy-message");
    let response = ui
        .interact(button, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(hint);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, hint));
    let now = ui.input(|i| i.time);
    if response.clicked() {
        ui.ctx().copy_text(visible_text.to_owned());
        ui.data_mut(|d| d.insert_temp(id, now));
    }
    if !ui.is_rect_visible(button) {
        return;
    }
    let remaining = ui
        .data(|d| d.get_temp::<f64>(id))
        .map_or(0., |start| start + 1.2 - now);
    let copied = remaining > 0.;
    if copied {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(remaining));
    }
    let mut actions = button;
    if content.time.is_some() {
        actions.max.x += TIME_SPACE;
    }
    let hovered =
        ui.rect_contains_pointer(message.union(actions)) && ui.ctx().dragged_id().is_none();
    if let Some(time) = &content.time {
        let alpha = crate::visual::fade(ui.ctx(), id.with("time"), hovered || response.has_focus());
        if alpha > 0. {
            ui.painter().text(
                button.right_center() + vec2(sp::MESSAGE_META_GAP, 0.),
                Align2::LEFT_CENTER,
                time,
                FontId::proportional(12.),
                c.muted.gamma_multiply(alpha),
            );
        }
    }
    let visible = crate::visual::fade(
        ui.ctx(),
        id.with("visible"),
        hovered || response.has_focus() || copied,
    );
    ui.painter()
        .rect_filled(button, 8, crate::visual::tint(&response, c.hover));
    icon(
        ui.painter(),
        button.center(),
        if copied { "check" } else { "copy" },
        16.,
        if copied { c.positive } else { c.muted }.gamma_multiply(visible),
    );
}

fn user(
    ui: &mut Ui,
    message: &Message,
    size: f32,
    c: Palette,
    blocks: &mut Blocks,
    hint: &str,
) -> Rect {
    let font = FontId::proportional(size);
    let natural = ui.fonts_mut(|f| f.row_height(&font));
    let leading = (size * 1.45 - natural).max(0.);
    let quoted = crate::transcripts::quoted_message(&message.text);
    let body = if let Some((body, quotes)) = &quoted {
        for quote in quotes {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(quote.label())
                            .size(sp::COMPOSER_TOOL_FONT)
                            .color(c.accent),
                    )
                    .truncate(),
                )
                .on_hover_ui(|ui| {
                    ui.label(quote.preview());
                });
            });
            ui.add_space(sp::DETAIL_GAP);
        }
        *body
    } else {
        &message.text
    };
    let mut job = egui::text::LayoutJob::simple(
        body.to_owned(),
        font,
        c.ink,
        (ui.available_width() * 0.82 - 2. * sp::BUBBLE_INSET).max(1.),
    );
    for section in &mut job.sections {
        section.format.line_height = Some(natural + leading);
    }
    let galley = ui.painter().layout_job(job);
    let size = galley.size();
    // egui adds explicit leading below each row, including the final one.
    let bubble = Rect::from_min_size(
        ui.next_widget_position() + vec2(ui.available_width() - size.x - 2. * sp::BUBBLE_INSET, 0.),
        size + vec2(2. * sp::BUBBLE_INSET, 2. * sp::BUBBLE_VERTICAL - leading),
    );
    ui.painter()
        .rect_filled(bubble, sp::BUBBLE_RADIUS, c.message);
    blocks.place(
        ui,
        bubble,
        bubble.min + vec2(sp::BUBBLE_INSET, sp::BUBBLE_VERTICAL),
        galley,
    );
    let width = COPY_SIZE
        + if message.time.is_some() {
            TIME_SPACE
        } else {
            0.
        };
    // Anchor the actions below the trailing edge, even for one-line prompts.
    let button = Rect::from_min_size(
        bubble.right_bottom() + vec2(-width, sp::MESSAGE_META_GAP),
        egui::Vec2::splat(COPY_SIZE),
    );
    copy_button(ui, bubble, button, message, body, hint, c);
    ui.add_space(sp::REPLY_GAP.max(COPY_SIZE + 2. * sp::MESSAGE_META_GAP));
    bubble
}

fn reply(ui: &mut Ui, content: &Message, prefs: &Settings, c: Palette, blocks: &mut Blocks) {
    let top = ui.next_widget_position();
    markdown::show(ui, &content.text, prefs.chat_size, prefs, c, blocks);
    let message = Rect::from_min_max(top, ui.min_rect().right_bottom());
    let button = Rect::from_min_size(
        ui.next_widget_position() - vec2(0., sp::CONTROL_GAP),
        egui::Vec2::splat(COPY_SIZE),
    );
    ui.advance_cursor_after_rect(button);
    copy_button(
        ui,
        message,
        button,
        content,
        &content.text,
        prefs.t("复制回复", "Copy response"),
        c,
    );
}

fn detail(
    ui: &mut Ui,
    key: Id,
    entry: &Entry,
    prefs: &Settings,
    c: Palette,
    blocks: &mut Blocks,
) -> bool {
    let agent_title;
    let mut agent_status = None;
    let (title, contents, symbol): (&str, &str, _) = match entry {
        Entry::Agent {
            name,
            state,
            details,
            ..
        } => {
            let (status, color) = state.presentation(prefs, &c);
            let name = name.strip_prefix("/root/").unwrap_or(name);
            agent_title = format!("{} · {name}", prefs.t("子智能体", "Subagent"));
            agent_status = Some((status, color));
            (agent_title.as_str(), details.as_str(), "bot")
        }
        Entry::Thinking(summary) => (
            prefs.t("思考摘要", "Reasoning summary"),
            summary,
            "sparkles",
        ),
        Entry::Tool { command, output } => (command, output, "code"),
        Entry::File { path, diff } => (path, diff, "file-code"),
        _ => return false,
    };
    let diff = matches!(entry, Entry::File { .. });
    let thinking = matches!(entry, Entry::Thinking(_));
    let open = agent_status.is_none() && ui.data(|d| d.get_temp::<bool>(key).unwrap_or(false));
    let mut job = egui::text::LayoutJob::simple_singleline(
        title.lines().next().unwrap_or_default().to_owned(),
        if thinking || agent_status.is_some() {
            FontId::proportional(14.)
        } else {
            FontId::monospace(13.)
        },
        c.muted,
    );
    let totals = if diff {
        stoat_link::diff::counts(contents)
    } else {
        None
    }
    .map(|(added, removed)| {
        let mut counts = egui::text::LayoutJob::default();
        counts.append(
            &format!("+{added}"),
            0.,
            egui::TextFormat::simple(FontId::monospace(12.), c.positive),
        );
        counts.append(
            &format!("−{removed}"),
            sp::CONTROL_GAP,
            egui::TextFormat::simple(FontId::monospace(12.), c.negative),
        );
        ui.painter().layout_job(counts)
    });
    let totals = totals.or_else(|| {
        agent_status.map(|(status, color)| {
            ui.painter()
                .layout_no_wrap(status.into(), FontId::proportional(12.), color)
        })
    });
    let extra = totals.as_ref().map_or(0., |g| g.size().x + sp::ITEM_GAP);
    let side = sp::DETAIL_GAP + sp::MESSAGE_ICON + sp::CONTROL_GAP;
    job.wrap = egui::text::TextWrapping::truncate_at_width(
        (ui.available_width() - 2. * side - extra).max(10.),
    );
    let galley = ui.painter().layout_job(job);
    let clipped = galley.elided || title.lines().count() > 1;
    let (row, response) = ui.allocate_exact_size(
        vec2(galley.size().x + 2. * side + extra, sp::HIT),
        Sense::click(),
    );
    let fill = crate::visual::tint(&response, c.hover);
    ui.painter()
        .rect_filled(row, 8, if diff { c.panel.blend(fill) } else { fill });
    icon(
        ui.painter(),
        row.left_center() + vec2(sp::DETAIL_GAP + sp::MESSAGE_ICON / 2., 0.),
        symbol,
        sp::MESSAGE_ICON,
        c.muted,
    );
    ui.painter().galley(
        row.left_center() + vec2(side, -galley.size().y * 0.5),
        galley,
        c.muted,
    );
    if let Some(counts) = totals {
        ui.painter().galley(
            row.right_center() - vec2(side + counts.size().x, counts.size().y * 0.5),
            counts,
            c.muted,
        );
    }
    let accessible = agent_status.map_or_else(
        || title.to_string(),
        |(status, _)| format!("{title} · {status}"),
    );
    if agent_status.is_some() {
        icon(
            ui.painter(),
            row.right_center() - vec2(sp::DETAIL_GAP + sp::MESSAGE_ICON / 2., 0.),
            "arrow-right",
            sp::MESSAGE_ICON,
            c.muted,
        );
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &accessible));
        return response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!(
                "{} · {accessible}",
                prefs.t("打开子智能体窗口", "Open subagent window")
            ))
            .clicked();
    }
    crate::visual::chevron(
        ui.painter(),
        response.id,
        row.right_center() - vec2(sp::DETAIL_GAP + sp::MESSAGE_ICON / 2., 0.),
        crate::visual::Chevron::Disclosure,
        open,
        c.muted,
    );
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &accessible));
    let toggled = response.clicked();
    if clipped && !open {
        response.on_hover_text(title);
    }
    if toggled {
        ui.data_mut(|d| d.insert_temp(key, !open));
    }
    if open {
        ui.add_space(sp::CONTROL_GAP);
        Frame::new()
            .fill(c.panel)
            .corner_radius(sp::RADIUS_PANEL)
            .inner_margin(sp::CODE_INSET as i8)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if thinking {
                    markdown::show(
                        ui,
                        contents,
                        (prefs.chat_size - 1.).max(12.),
                        prefs,
                        c,
                        blocks,
                    );
                } else if diff {
                    let mut job = egui::text::LayoutJob::default();
                    for line in contents.split_inclusive('\n') {
                        let color = if line.starts_with('+') {
                            c.positive
                        } else if line.starts_with('-') {
                            c.negative
                        } else {
                            c.ink
                        };
                        job.append(
                            line,
                            0.,
                            egui::TextFormat::simple(FontId::monospace(12.), color),
                        );
                    }
                    blocks.label(ui, Label::new(job).wrap());
                } else {
                    let payload = if contents.is_empty() {
                        title.to_owned()
                    } else {
                        format!("{title}\n\n{contents}")
                    };
                    blocks.label(
                        ui,
                        Label::new(RichText::new(payload).monospace().size(13.).color(c.ink))
                            .wrap(),
                    );
                }
            });
    }
    toggled
}

fn welcome(ui: &Ui, app: &App, id: u64, rect: Rect, c: Palette) {
    let pane = &app.state.panes[&id];
    let name = pane.kind.name();
    let prefs = &app.state.settings;
    let greeting = if prefs.zh() {
        format!("与 {name} 开始对话")
    } else {
        format!("Chat with {name}")
    };
    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
    let title = p.layout(greeting, FontId::proportional(18.), c.ink, rect.width());
    let mut job = egui::text::LayoutJob::simple_singleline(
        app.project_path_label(pane.host, &pane.cwd),
        FontId::proportional(14.),
        c.muted,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let path = p.layout_job(job);
    let height =
        sp::WELCOME_ICON + sp::BLOCK_GAP + title.size().y + sp::CONTROL_GAP + path.size().y;
    let top = rect.center() - vec2(0., height / 2.);
    agent(
        &p,
        top + vec2(0., sp::WELCOME_ICON / 2.),
        pane.kind.icon(),
        sp::WELCOME_ICON,
        true,
    );
    let title_top = top + vec2(0., sp::WELCOME_ICON + sp::BLOCK_GAP);
    let path_top = title_top + vec2(0., title.size().y + sp::CONTROL_GAP);
    p.galley(title_top - vec2(title.size().x / 2., 0.), title, c.ink);
    p.galley(path_top - vec2(path.size().x / 2., 0.), path, c.muted);
}

// The prompt belongs to one pane. Use the dialog styling without a modal
// backdrop or global keyboard shortcuts that would block other sessions.
pub(super) fn folder_prompt(
    ui: &mut Ui,
    app: &App,
    id: u64,
    rect: Rect,
    c: Palette,
    prompt: stoat_herdr::ClaudeFolderPrompt,
) {
    use crate::dialog::{self, Button};
    let prefs = &app.state.settings;
    let pane = &app.state.panes[&id];
    let exit = Button::secondary(prefs.t("退出 Claude Code", "Exit Claude Code"));
    let trust = Button::primary(if prompt.temporary {
        prefs.t("仅本次信任", "Trust for this session")
    } else {
        prefs.t("信任此文件夹", "Trust this folder")
    });
    let width = rect.width().min(sp::DIALOG_WIDTH);
    let content = (width - 2. * sp::DIALOG_INSET).max(1.);
    let stacked = exit.width(ui) + sp::CONTROL_GAP + trust.width(ui) > content;
    let actions = sp::DIALOG_ACTION
        + if stacked {
            sp::DIALOG_ACTION + sp::CONTROL_GAP
        } else {
            0.
        };
    let message = prefs.t(
        "信任后，此文件夹中的代码可能会自动运行。",
        "Code in this folder may run without asking for permission.",
    );
    let path_inset = sp::DIALOG_ICON + sp::CONTROL_GAP;
    let path = ui.painter().layout(
        pane.cwd.clone(),
        FontId::proportional(14.),
        c.ink,
        (content - path_inset).max(1.),
    );
    let note = ui
        .painter()
        .layout(message.into(), FontId::proportional(14.), c.muted, content);
    let body = sp::DIALOG_HEADER
        + sp::CONTROL_GAP
        + path.size().y.max(sp::DIALOG_ICON)
        + sp::CONTROL_GAP
        + note.size().y;
    let reserved = 2. * sp::DIALOG_INSET + sp::DIALOG_ACTION_GAP + actions;
    let height = (reserved + body).min(rect.height());
    let area = Rect::from_center_size(rect.center(), vec2(width, height));
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(("claude-folder", id))
            .max_rect(area),
    );
    child.set_clip_rect(ui.clip_rect().intersect(rect.expand(sp::ITEM_GAP)));
    child.spacing_mut().item_spacing = vec2(sp::CONTROL_GAP, 0.);
    dialog::frame(ui.ctx(), sp::DIALOG_INSET).show(&mut child, |ui| {
        ui.set_width(content);
        ScrollArea::vertical()
            .max_height((height - reserved).max(1.))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                dialog::title(ui, prefs.t("信任此文件夹？", "Trust this folder?"));
                ui.add_space(sp::CONTROL_GAP);
                let row = ui
                    .allocate_space(vec2(content, path.size().y.max(sp::DIALOG_ICON)))
                    .1;
                icon(
                    ui.painter(),
                    row.left_top() + vec2(sp::DIALOG_ICON / 2., sp::DIALOG_ICON / 2.),
                    "folder-open",
                    sp::DIALOG_ICON,
                    c.muted,
                );
                ui.painter()
                    .galley(row.min + vec2(path_inset, 0.), path, c.ink);
                ui.add_space(sp::CONTROL_GAP);
                let row = ui.allocate_space(note.size()).1;
                ui.painter().galley(row.min, note, c.muted);
            });
        ui.add_space(sp::DIALOG_ACTION_GAP);
        let row = ui.allocate_space(vec2(content, actions)).1;
        let enabled = app.online(pane.host) && !app.blocked();
        let ok = Rect::from_min_size(
            row.max - vec2(trust.width(ui), sp::DIALOG_ACTION),
            vec2(trust.width(ui), sp::DIALOG_ACTION),
        );
        let end = if stacked {
            row.right()
        } else {
            ok.left() - sp::CONTROL_GAP
        };
        let back = Rect::from_min_size(
            egui::pos2(end - exit.width(ui), row.top()),
            vec2(exit.width(ui), sp::DIALOG_ACTION),
        );
        if exit.enabled(enabled).clicked_at(ui, back, "exit") {
            app.answer_claude_folder(id, prompt, false);
        }
        if trust.enabled(enabled).clicked_at(ui, ok, "trust") {
            app.answer_claude_folder(id, prompt, true);
        }
    });
}

pub(super) fn show(ui: &mut Ui, app: &mut App, id: u64, mut rect: Rect, session: &mut Session) {
    let c = palette(ui.ctx());
    let agent = app.state.children.get(&id);
    let parent = agent.map_or(id, |a| a.parent);
    let Some(pane) = app.state.panes.get(&parent) else {
        return;
    };
    let prefs = &app.state.settings;
    let running = agent.map_or(pane.status == Status::Running, |a| {
        a.state == super::AgentState::Active
    });
    let pending = app
        .state
        .pending_messages
        .values()
        .find(|m| m.source == id && !super::is_command(pane.kind, &m.text));
    let waiting = pane.status == Status::Waiting || session.terminal.interactive_prompt();
    let note = if agent.is_some() {
        None
    } else if pane.kind == crate::app::Kind::Codex && session.terminal.resume_locked() {
        Some(prefs.t("这条对话仍被占用。请在另一窗口关闭它，再从标签栏切到终端重试。","This conversation is in use. Close it in the other window, then switch to Terminal to retry."))
    } else if pane.kind == crate::app::Kind::Claude && session.terminal.login_required {
        Some(prefs.t(
            "Claude Code 尚未登录。请切换到终端运行 /login。",
            "Claude Code is signed out. Run /login in Terminal.",
        ))
    } else if waiting {
        Some(prefs.t(
            "请从标签栏切换到终端处理待确认项",
            "Use the tab bar to review the prompt in Terminal",
        ))
    } else if pane.status == Status::Error {
        Some(prefs.t(
            "任务出错，请从标签栏切换到终端查看详情",
            "Task failed. Switch to Terminal in the tab bar for details.",
        ))
    } else if session.entries.is_empty() && pane.host != 0 {
        Some(prefs.t(
            "远程主机未提供对话记录，请从标签栏切换到终端查看",
            "Remote conversation history is unavailable. Switch to Terminal in the tab bar.",
        ))
    } else if session.entries.is_empty() && (pane.shell || pane.status == Status::Done) {
        Some(prefs.t(
            "无法读取当前对话记录，请从标签栏切换到终端查看",
            "Conversation history is unavailable. Switch to Terminal in the tab bar.",
        ))
    } else {
        None
    };
    if let Some(note) = note {
        let galley = ui.painter().layout(
            note.to_owned(),
            FontId::proportional(13.),
            c.muted,
            rect.width(),
        );
        let pos = rect.center_bottom() - vec2(galley.size().x / 2., galley.size().y);
        let link = ui
            .interact(
                Rect::from_min_size(pos, galley.size()),
                Id::new(("conversation-terminal", id)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        link.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, note));
        ui.painter()
            .with_clip_rect(ui.clip_rect().intersect(rect))
            .galley(pos, galley, if link.hovered() { c.accent } else { c.muted });
        if link.clicked() {
            app.toggle_view(id);
            return;
        }
        rect.max.y = pos.y - sp::THREAD_EDGE_GAP;
        if !rect.is_positive() {
            return;
        }
    }
    if agent.is_none() && session.entries.is_empty() && !running && pending.is_none() {
        if note.is_none() {
            welcome(ui, app, id, rect, c);
        }
        return;
    }
    let mut child = ui.new_child(UiBuilder::new().id_salt(("thread", id)).max_rect(rect));
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    child.spacing_mut().item_spacing.y = 0.;
    // When a disclosure opens at the end of a thread, keep its header under
    // the pointer instead of moving it off screen to follow the new bottom.
    let follow = !std::mem::take(&mut session.hold_scroll) && !session.selection.dragging;
    let enabled = app.state.active == Some(id) && !app.blocked() && ui.is_enabled();
    if app.state.active != Some(id) {
        session.selection = Selection::default();
    }
    let mut jump = None;
    let output = ScrollArea::vertical()
        .id_salt(("messages", id))
        .stick_to_bottom(follow)
        .scroll_source(egui::scroll_area::ScrollSource::MOUSE_WHEEL)
        .animated(false)
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut child, |ui| {
            let mut blocks = Blocks::default();
            if pane.host == 0
                && !pane.shell
                && pane.launch_id.is_some()
                && pane.kind != crate::app::Kind::Terminal
            {
                blocks.root = app
                    .state
                    .project_of(id)
                    .and_then(|project| app.state.projects().find(|s| s.id == project))
                    .map(|s| s.path.clone().into());
            }
            if let Some(agent) = agent {
                if !agent.details.trim().is_empty()
                    && (session.entries.is_empty() || pane.kind == crate::app::Kind::Codex)
                {
                    blocks.begin_entry(Id::new(("child-details", id)));
                    markdown::show(ui, &agent.details, prefs.chat_size, prefs, c, &mut blocks);
                    ui.add_space(sp::BLOCK_GAP);
                } else if !running && session.entries.is_empty() {
                    ui.label(
                        RichText::new(prefs.t("暂无独立记录", "No child transcript available"))
                            .color(c.muted),
                    );
                }
            }
            let mut start = session.entries.len();
            let mut bytes = 0;
            for entry in session.entries.iter().rev().take(48 + session.earlier) {
                let size = match entry {
                    Entry::User(message) | Entry::Reply(message) => message.text.len(),
                    Entry::Thinking(text) => text.len(),
                    Entry::Image(_) => 0,
                    Entry::Agent { name, .. } => name.len(),
                    Entry::Tool { command, .. } => command.len(),
                    Entry::File { path, .. } => path.len(),
                };
                if bytes > 0 && bytes + size > (1 + session.earlier / 48) * 96 * 1024 {
                    break;
                }
                bytes += size;
                start -= 1;
            }
            if start > 0 {
                if ui
                    .link(prefs.t("加载更早的消息", "Load earlier messages"))
                    .clicked()
                {
                    session.earlier += 48;
                    session.hold_scroll = true;
                }
                ui.add_space(sp::BLOCK_GAP);
            }
            for (n, entry) in session.entries.iter().enumerate().skip(start) {
                let key = Id::new(("entry", id, n));
                blocks.begin_entry(key);
                ui.push_id(key, |ui| match entry {
                    Entry::User(text) => {
                        user(
                            ui,
                            text,
                            prefs.chat_size,
                            c,
                            &mut blocks,
                            prefs.t("复制消息", "Copy message"),
                        );
                    }
                    Entry::Reply(text) => reply(ui, text, prefs, c, &mut blocks),
                    Entry::Image(source) => {
                        preview::thumbnail(ui, &mut blocks, source.clone(), true, "", prefs)
                    }
                    Entry::Agent { id: agent_id, .. } => {
                        if detail(ui, key, entry, prefs, c, &mut blocks) {
                            jump = app.state.child_id(parent, agent_id);
                        }
                    }
                    _ => session.hold_scroll |= detail(ui, key, entry, prefs, c, &mut blocks),
                });
                if !matches!(entry, Entry::User(_)) {
                    let gap = match session.entries.get(n + 1) {
                        Some(Entry::User(_)) if matches!(entry, Entry::Reply(_)) => {
                            sp::TURN_GAP - COPY_SIZE
                        }
                        Some(Entry::User(_)) => sp::TURN_GAP,
                        Some(Entry::Tool { .. } | Entry::File { .. } | Entry::Thinking(_)) => {
                            sp::DETAIL_GAP
                        }
                        _ => sp::ITEM_GAP,
                    };
                    ui.add_space(gap);
                }
            }
            if let Some(message) = pending.filter(|m| {
                !running
                    && !matches!(session.entries.last(),
                Some(Entry::User(last)) if last.text==m.text)
            }) {
                let key = Id::new(("pending-message", id));
                blocks.begin_entry(key);
                ui.push_id(key, |ui| {
                    user(
                        ui,
                        &message.text.as_str().into(),
                        prefs.chat_size,
                        c,
                        &mut blocks,
                        prefs.t("复制消息", "Copy message"),
                    )
                });
            }
            if running || pending.is_some() {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(16.).color(c.muted));
                    ui.label(
                        RichText::new(if running {
                            prefs.t("处理中", "Working")
                        } else {
                            prefs.t("正在发送…", "Sending…")
                        })
                        .size(14.)
                        .color(c.muted),
                    );
                });
            }
            if let Some(preview) = blocks.preview.take() {
                app.conversation_ui.preview = Some(preview);
            }
            blocks.finish(
                ui,
                &mut session.selection,
                rect,
                Id::new(("draft", id)),
                enabled,
            )
        });
    if let Some(child) = jump {
        app.activate(child);
        ui.ctx().request_discard("open subagent");
        return;
    }
    if let Some(text) = output.inner {
        app.workspace_ui.offer_copy(id, text);
    }
    let max_scroll = output.content_size.y - output.inner_rect.height();
    if !session.selection.dragging
        && max_scroll - output.state.offset.y > 64.
        && rect.height() > 100.
    {
        let button = Rect::from_center_size(
            rect.center_bottom() - vec2(0., sp::HIT / 2. + sp::OVERLAY_GAP),
            egui::Vec2::splat(sp::HIT),
        );
        let response = ui
            .interact(button, Id::new(("latest", id)), Sense::click())
            .on_hover_text(prefs.t("回到最新消息", "Jump to latest"));
        ui.painter().circle_filled(
            button.center(),
            sp::HIT / 2.,
            c.surface.blend(crate::visual::tint(&response, c.hover)),
        );
        ui.painter()
            .circle_stroke(button.center(), sp::HIT / 2., (1., c.outline));
        icon(ui.painter(), button.center(), "arrow-down", 18., c.ink);
        if response.clicked() {
            let mut state = output.state;
            state.offset.y = max_scroll;
            state.store(ui.ctx(), output.id);
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests;
