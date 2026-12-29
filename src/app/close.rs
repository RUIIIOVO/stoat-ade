//! Closing a pane interrupts its task only after confirmation. Removing a
//! sidebar entry is a separate operation that owns terminal destruction.
use super::{App, Status, backend::Target};
use crate::{spacing as sp, visual};
use egui::{Align2, Color32, Context, FontFamily, FontId, Id, Rect, Sense, Ui, vec2};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Checking,
    Confirm { waiting: bool },
    Stopping,
}

pub(super) struct Pending {
    pub id: u64,
    pub target: Target,
    pub phase: Phase,
    pub first: bool,
}

impl Pending {
    pub fn current(&self, app: &App) -> bool {
        app.state
            .panes
            .get(&self.id)
            .is_some_and(|p| app.target(p) == self.target)
    }
}

pub(super) enum Outcome {
    Idle,
    Busy { waiting: bool },
    Interrupted,
}

impl App {
    pub fn close(&mut self, id: u64) {
        if self.close_pending.is_some() || self.state.closing_empty.contains(&id) {
            return;
        }
        let Some(pane) = self.state.panes.get(&id) else {
            if self.state.selectors.contains_key(&id) {
                self.finish_close(id);
            }
            return;
        };
        if !self.online(pane.host) {
            if matches!(pane.status, Status::Running | Status::Waiting) {
                self.notice(self.state.settings.t(
                    "主机已断开，请重连后停止任务并关闭窗口。",
                    "Reconnect the host to stop the task and close this window.",
                ));
            } else {
                self.finish_close(id);
            }
            return;
        }
        let target = self.target(pane);
        self.close_pending = Some(Pending {
            id,
            target: target.clone(),
            phase: Phase::Checking,
            first: true,
        });
        self.backend.request(super::Request::CloseWindow {
            id,
            target,
            confirmed: false,
        });
    }

    pub(super) fn confirm_close(&mut self) {
        let Some(pending) = self.close_pending.as_ref() else {
            return;
        };
        if !matches!(pending.phase, Phase::Confirm { .. }) || !pending.current(self) {
            self.close_pending = None;
            return;
        }
        let pending = self.close_pending.as_mut().unwrap();
        pending.phase = Phase::Stopping;
        self.backend.request(super::Request::CloseWindow {
            id: pending.id,
            target: pending.target.clone(),
            confirmed: true,
        });
    }

    pub(super) fn close_result(
        &mut self,
        id: u64,
        target: Target,
        result: Result<Outcome, String>,
    ) {
        let Some(pending) = self.close_pending.as_ref() else {
            return;
        };
        if pending.id != id || pending.target != target {
            return;
        }
        if !pending.current(self) {
            self.close_pending = None;
            return;
        }
        match result {
            Ok(Outcome::Busy { waiting }) => {
                self.close_pending.as_mut().unwrap().phase = Phase::Confirm { waiting };
            }
            Ok(outcome) => {
                self.close_pending = None;
                if matches!(outcome, Outcome::Interrupted) {
                    // An interrupted turn can precede the first transcript update.
                    self.state.conversations.insert(id);
                }
                self.finish_close(id);
            }
            Err(reason) => {
                self.close_pending = None;
                self.focus = self.state.auto_focus_target();
                let msg = self.state.settings.t(
                    "无法确认任务已停止，窗口已保留。",
                    "Could not verify the task has stopped. The window is still open.",
                );
                self.notice(format!("{msg} {reason}"));
            }
        }
    }
}

pub(super) fn dialog(ctx: &Context, app: &App, pending: &Pending) -> Option<bool> {
    if !pending.current(app) {
        return Some(false);
    }
    let waiting = match pending.phase {
        Phase::Checking => return None,
        Phase::Confirm { waiting } => waiting,
        Phase::Stopping => {
            egui::Modal::new(Id::new(("stop-task", pending.id)))
                .frame(visual::popup_frame(&ctx.style(), sp::DIALOG_INSET))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(app.state.settings.t("正在停止任务…", "Stopping task…"));
                    });
                });
            return None;
        }
    };
    let s = &app.state.settings;
    let pane = &app.state.panes[&pending.id];
    let title = s.t(
        "停止任务并关闭窗口？",
        "Stop the task and close this window?",
    );
    let name = app.workspace_ui.title(pane);
    let status = if waiting {
        s.t("正在等待确认", "is waiting for input")
    } else {
        s.t("正在运行", "is running")
    };
    let detail = if s.zh() {
        format!("「{name}」{status}。关闭窗口会中止当前任务，保留会话记录和草稿。")
    } else {
        format!(
            "“{name}” {status}. Closing the window stops the current task. Your history and draft will be kept."
        )
    };
    let c = visual::palette(ctx);
    let frame = visual::popup_frame(&ctx.style(), sp::DIALOG_INSET)
        .fill(c.surface)
        .corner_radius(sp::RADIUS_DIALOG);
    let modal = egui::Modal::new(Id::new(("close-pane", pending.id)))
        .frame(frame)
        .backdrop_color(Color32::from_black_alpha(64))
        .show(ctx, |ui| {
            ui.set_width(sp::DIALOG_WIDTH);
            ui.spacing_mut().item_spacing.y = 0.;
            ui.label(
                egui::RichText::new(title)
                    .font(FontId::new(18., FontFamily::Name("Strong".into())))
                    .color(c.ink),
            );
            ui.add_space(sp::CONTROL_GAP);
            ui.add(egui::Label::new(egui::RichText::new(detail).size(14.).color(c.muted)).wrap());
            ui.add_space(sp::DIALOG_ACTION_GAP);
            let footer = ui
                .allocate_space(vec2(ui.available_width(), sp::FORM_HEIGHT))
                .1;
            let width = if s.zh() { 128. } else { 156. };
            let primary = Rect::from_min_size(
                footer.right_top() - vec2(width, 0.),
                vec2(width, footer.height()),
            );
            let cancel = Rect::from_min_size(
                primary.left_top() - vec2(80. + sp::CONTROL_GAP, 0.),
                vec2(80., footer.height()),
            );
            if pending.first {
                ui.memory_mut(|m| m.request_focus(ui.id().with(("close-action", false))));
            }
            if button(ui, cancel, s.t("取消", "Cancel"), false) {
                return Some(false);
            }
            if button(ui, primary, s.t("停止并关闭", "Stop and close"), true) && !pending.first
            {
                return Some(true);
            }
            None
        });
    if modal.should_close() {
        Some(false)
    } else {
        modal.inner
    }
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
