//! Confirmation is only needed when closing would interrupt work or lose a draft.
use super::{App, Status};
use crate::{spacing as sp, visual};
use egui::{Align2, Color32, Context, FontFamily, FontId, Id, Rect, Sense, Ui, vec2};

pub(super) fn dialog(ctx: &Context, app: &App, id: u64, native_draft: bool) -> Option<bool> {
    let Some(pane) = app.state.panes.get(&id) else {
        return Some(false);
    };
    let s = &app.state.settings;
    let draft = native_draft || !pane.draft.trim().is_empty();
    // An empty draft gets here only after the backend found an active task.
    let task = !draft || matches!(pane.status, Status::Running | Status::Waiting);
    let description = match (task, draft) {
        (true, true) => s.t(
            "关闭会停止当前任务，未发送的草稿也会丢失。",
            "Closing will stop the task and discard your unsent draft.",
        ),
        (false, true) => s.t(
            "还有一条消息未发送，关闭后草稿将丢失。",
            "Your unsent draft will be discarded.",
        ),
        _ if pane.status == Status::Waiting => s.t(
            "任务正在等待确认，关闭后将停止。",
            "This task is waiting for input. Closing will stop it.",
        ),
        _ => s.t(
            "任务仍在运行，关闭后将停止。",
            "The task is still running. Closing will stop it.",
        ),
    };
    let action = if task {
        s.t("停止并关闭", "Stop and close")
    } else {
        s.t("丢弃并关闭", "Discard and close")
    };
    let c = visual::palette(ctx);
    let name = app.workspace_ui.title(pane);
    let title = if s.zh() {
        format!("关闭「{name}」？")
    } else {
        format!("Close “{name}”?")
    };
    let frame = visual::popup_frame(&ctx.style(), sp::DIALOG_INSET)
        .fill(c.surface)
        .corner_radius(16);
    let modal = egui::Modal::new(Id::new(("close-pane", id)))
        .frame(frame)
        .backdrop_color(Color32::from_black_alpha(
            if ctx.style().visuals.dark_mode {
                112
            } else {
                48
            },
        ))
        .show(ctx, |ui| {
            ui.set_width(344.);
            ui.spacing_mut().item_spacing.y = 0.;
            let header = ui.allocate_space(vec2(ui.available_width(), sp::HIT)).1;
            visual::agent(
                ui.painter(),
                header.left_center() + vec2(sp::ITEM_GAP, 0.),
                pane.kind.icon(),
                24.,
                true,
            );
            let inset = 24. + sp::ITEM_GAP;
            let mut job = egui::text::LayoutJob::simple_singleline(
                title.clone(),
                FontId::new(18., FontFamily::Name("Strong".into())),
                c.ink,
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(header.width() - inset);
            let label = ui.painter().layout_job(job);
            if label.elided {
                ui.interact(header, ui.id().with("name"), Sense::hover())
                    .on_hover_text(title);
            }
            ui.painter().galley(
                header.left_center() + vec2(inset, -label.size().y / 2.),
                label,
                c.ink,
            );
            ui.add_space(sp::ITEM_GAP);
            ui.add(
                egui::Label::new(egui::RichText::new(description).size(14.).color(c.muted)).wrap(),
            );
            ui.add_space(sp::GROUP_GAP);
            let footer = ui.allocate_space(vec2(ui.available_width(), sp::ROW)).1;
            let width = if s.zh() { 112. } else { 156. };
            let primary = Rect::from_min_size(
                footer.right_top() - vec2(width, 0.),
                vec2(width, footer.height()),
            );
            let cancel = Rect::from_min_size(
                primary.left_top() - vec2(80. + sp::CONTROL_GAP, 0.),
                vec2(80., footer.height()),
            );
            if button(ui, cancel, s.t("取消", "Cancel"), false) {
                return Some(false);
            }
            if button(ui, primary, action, true) {
                return Some(true);
            }
            None
        });
    modal
        .inner
        .or_else(|| modal.should_close().then_some(false))
}

fn button(ui: &Ui, rect: Rect, title: &str, destructive: bool) -> bool {
    let c = visual::palette(ui.ctx());
    let response = ui
        .interact(
            rect,
            ui.id().with(("close-action", destructive)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
    let hover = visual::hover(&response);
    let (fill, ink) = if destructive {
        (
            Color32::from_rgb(193, 55, 54).lerp_to_gamma(Color32::from_rgb(170, 40, 42), hover),
            Color32::WHITE,
        )
    } else {
        (c.soft.blend(c.hover.gamma_multiply(hover)), c.ink)
    };
    ui.painter().rect_filled(rect, 8, fill);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.),
            10,
            (1., c.accent),
            egui::StrokeKind::Outside,
        );
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        title,
        FontId::proportional(14.),
        ink,
    );
    response.clicked()
}
