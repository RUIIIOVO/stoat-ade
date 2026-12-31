//! Closing a pane interrupts its task only after confirmation. Removing a
//! sidebar entry is a separate operation that owns terminal destruction.
use super::{App, Status, backend::Target};
use crate::{
    dialog::{self, Button, Size},
    spacing as sp, visual,
};
use egui::Context;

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
        if let Some(child) = self.state.children.get(&id) {
            let parent = child.parent;
            let active = self.state.active == Some(id);
            self.state.close_view(id);
            if active {
                self.activate(parent);
            }
            self.save_workspace();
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
                self.failure(msg, reason);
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
            dialog::progress(
                ctx,
                ("stop-task", pending.id),
                app.state.settings.t("正在停止任务…", "Stopping task…"),
            );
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
        format!("「{name}」{status}。关闭窗口会中止当前任务。")
    } else {
        format!("“{name}” {status}. Closing the window stops the current task.")
    };
    dialog::confirm(
        ctx,
        ("close-pane", pending.id),
        Size::Standard,
        title,
        s.t("取消", "Cancel"),
        Button::danger(s.t("停止并关闭", "Stop and close")).icon("stop"),
        |ui| {
            dialog::paragraph(ui, &detail, visual::palette(ctx).ink);
            ui.add_space(sp::CONTROL_GAP);
            dialog::detail(
                ui,
                s.t(
                    "会话记录和草稿会保留。",
                    "Your history and draft will be kept.",
                ),
            );
        },
    )
    .filter(|accept| !accept || !pending.first)
}
