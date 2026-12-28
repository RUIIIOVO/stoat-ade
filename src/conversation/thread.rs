use crate::spacing as sp;
mod markdown;

use super::{Entry, Session};
use crate::{
    app::{App, Status},
    settings::Settings,
    visual::{Palette, agent, icon, palette},
};
use egui::{
    Align2, FontId, Frame, Id, Label, Rect, RichText, ScrollArea, Sense, Ui, UiBuilder, vec2,
};

fn user(ui: &mut Ui, text: &str, size: f32, c: Palette) -> Rect {
    let font = FontId::proportional(size);
    let natural = ui.fonts_mut(|f| f.row_height(&font));
    let leading = (size * 1.45 - natural).max(0.);
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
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
    ui.painter().rect_filled(bubble, 20., c.soft.blend(c.hover));
    ui.place(
        Rect::from_min_size(
            bubble.min + vec2(sp::BUBBLE_INSET, sp::BUBBLE_VERTICAL),
            size,
        ),
        Label::new(galley).selectable(true),
    );
    ui.advance_cursor_after_rect(bubble);
    ui.add_space(sp::REPLY_GAP);
    bubble
}

fn reply(ui: &mut Ui, text: &str, prefs: &Settings, c: Palette) {
    markdown::show(ui, text, prefs.chat_size, prefs, c);
    let (button, response) = ui.allocate_exact_size(vec2(28., 28.), Sense::click());
    let response = response.on_hover_text(prefs.t("复制回复", "Copy response"));
    ui.painter()
        .rect_filled(button, 8, crate::visual::tint(&response, c.hover));
    icon(ui.painter(), button.center(), "copy", 16., c.muted);
    if response.clicked() {
        ui.ctx().copy_text(text.to_owned());
    }
}

fn detail(ui: &mut Ui, key: Id, entry: &Entry, prefs: &Settings, c: Palette) -> bool {
    let (title, contents, symbol): (&str, &str, _) = match entry {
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
    let open = ui.data(|d| d.get_temp::<bool>(key).unwrap_or(false));
    let mut job = egui::text::LayoutJob::simple_singleline(
        title.lines().next().unwrap_or_default().to_owned(),
        if thinking {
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
            8.,
            egui::TextFormat::simple(FontId::monospace(12.), c.negative),
        );
        ui.painter().layout_job(counts)
    });
    let extra = totals.as_ref().map_or(0., |g| g.size().x + sp::ITEM_GAP);
    let side = sp::DETAIL_GAP + 16. + sp::CONTROL_GAP;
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
        row.left_center() + vec2(sp::DETAIL_GAP + 8., 0.),
        symbol,
        16.,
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
    icon(
        ui.painter(),
        row.right_center() - vec2(sp::DETAIL_GAP + 8., 0.),
        if open {
            "chevron-down"
        } else {
            "chevron-right"
        },
        12.,
        c.muted,
    );
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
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
            .corner_radius(8)
            .inner_margin(sp::ROW_INSET as i8)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if thinking {
                    markdown::show(ui, contents, (prefs.chat_size - 1.).max(12.), prefs, c);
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
                    ui.add(Label::new(job).wrap().selectable(true));
                } else {
                    let payload = if contents.is_empty() {
                        title.to_owned()
                    } else {
                        format!("{title}\n\n{contents}")
                    };
                    ui.add(
                        Label::new(RichText::new(payload).monospace().size(13.).color(c.ink))
                            .wrap()
                            .selectable(true),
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
    let host = app.host(pane.host).map_or("", |h| h.label(prefs));
    let greeting = if prefs.zh() {
        format!("与 {name} 开始对话")
    } else {
        format!("Chat with {name}")
    };
    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
    let center = rect.center();
    agent(&p, center - vec2(0., 36.), pane.kind.icon(), 36., true);
    p.text(
        center + vec2(0., 12.),
        Align2::CENTER_CENTER,
        greeting,
        FontId::proportional(18.),
        c.ink,
    );
    let mut job = egui::text::LayoutJob::simple_singleline(
        format!("{host} · {}", pane.cwd),
        FontId::proportional(14.),
        c.muted,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let path = p.layout_job(job);
    p.galley(center + vec2(-path.size().x / 2., 32.), path, c.muted);
}

pub(super) fn show(ui: &mut Ui, app: &mut App, id: u64, mut rect: Rect, session: &mut Session) {
    let c = palette(ui.ctx());
    let pane = &app.state.panes[&id];
    let prefs = &app.state.settings;
    let running = pane.status == Status::Running;
    let waiting = pane.status == Status::Waiting || session.terminal.interactive_prompt();
    let note = if pane.kind == crate::app::Kind::Codex && session.terminal.resume_locked() {
        Some(prefs.t("这条对话仍被占用。请在另一窗口关闭它，再从标签栏切到终端重试。","This conversation is in use. Close it in the other window, then switch to Terminal to retry."))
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
        let pos = rect.center_bottom() - vec2(galley.size().x / 2., galley.size().y + 6.);
        ui.painter()
            .with_clip_rect(ui.clip_rect().intersect(rect))
            .galley(pos, galley, c.muted);
        rect.max.y = pos.y - 12.;
        if !rect.is_positive() {
            return;
        }
    }
    if session.entries.is_empty() && !running {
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
    let follow = !std::mem::take(&mut session.hold_scroll);
    let output = ScrollArea::vertical()
        .id_salt(("messages", id))
        .stick_to_bottom(follow)
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut child, |ui| {
            ui.add_space(sp::ITEM_GAP);
            let mut start = session.entries.len();
            let mut bytes = 0;
            for entry in session.entries.iter().rev().take(48 + session.earlier) {
                let size = match entry {
                    Entry::User(text) | Entry::Reply(text) | Entry::Thinking(text) => text.len(),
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
                ui.push_id(key, |ui| match entry {
                    Entry::User(text) => {
                        user(ui, text, prefs.chat_size, c);
                    }
                    Entry::Reply(text) => reply(ui, text, prefs, c),
                    _ => session.hold_scroll |= detail(ui, key, entry, prefs, c),
                });
                if !matches!(entry, Entry::User(_)) {
                    let gap = match session.entries.get(n + 1) {
                        Some(Entry::User(_)) => sp::TURN_GAP,
                        Some(Entry::Tool { .. } | Entry::File { .. } | Entry::Thinking(_)) => {
                            sp::DETAIL_GAP
                        }
                        _ => sp::ITEM_GAP,
                    };
                    ui.add_space(gap);
                }
            }
            if running {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(16.).color(c.muted));
                    ui.label(
                        RichText::new(prefs.t("处理中", "Working"))
                            .size(14.)
                            .color(c.muted),
                    );
                });
            }
        });
    let max_scroll = output.content_size.y - output.inner_rect.height();
    if max_scroll - output.state.offset.y > 64. && rect.height() > 100. {
        let button = Rect::from_center_size(rect.center_bottom() - vec2(0., 24.), vec2(32., 32.));
        let response = ui
            .interact(button, Id::new(("latest", id)), Sense::click())
            .on_hover_text(prefs.t("回到最新消息", "Jump to latest"));
        ui.painter().circle_filled(
            button.center(),
            16.,
            c.surface.blend(crate::visual::tint(&response, c.hover)),
        );
        ui.painter()
            .circle_stroke(button.center(), 16., (1., c.outline));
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
