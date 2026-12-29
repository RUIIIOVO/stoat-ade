//! The editor and Core bridge only start after acquiring the workspace lock.
use super::App;
use crate::{settings::Settings, spacing as sp, visual, workspace};
use egui::{Align2, Context, Id, ViewportCommand};
use std::io;

pub struct Window {
    editor: io::Result<App>,
    exit: Exit,
}

enum Exit {
    Open,
    ConfirmDiscard,
    Discard,
}

impl Window {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        #[cfg(target_os = "macos")]
        crate::macos::configure_titlebar(cc);
        Self {
            editor: App::from_context(&cc.egui_ctx),
            exit: Exit::Open,
        }
    }
}

impl eframe::App for Window {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        #[cfg(target_os = "macos")]
        crate::macos::update(ctx, _frame);

        let app = match &mut self.editor {
            Ok(app) => app,
            Err(error) => {
                let s = Settings::default();
                s.apply_theme(ctx);
                let locked = error.kind() == io::ErrorKind::WouldBlock;
                let message = if locked {
                    s.t(
                        "当前窗口无法编辑或保存草稿。请先关闭原窗口，再点“重新打开”读取最新存档。",
                        "Editing is disabled here. Close the other window, then reopen to load the latest saved changes.",
                    ).to_owned()
                } else {
                    format!(
                        "{}\n{error}",
                        s.t(
                            "请检查存档目录的权限后重试。",
                            "Check access to the workspace folder, then try again."
                        )
                    )
                };
                let title = if locked {
                    s.t("其他窗口正在使用此工作区", "Workspace in use")
                } else {
                    s.t("无法打开工作区", "Cannot open workspace")
                };
                match prompt(
                    ctx,
                    title,
                    &message,
                    s.t("重新打开", "Reopen"),
                    s.t("关闭窗口", "Close window"),
                ) {
                    Some(true) => {
                        self.editor = App::from_context(ctx);
                        ctx.request_repaint();
                    }
                    Some(false) => ctx.send_viewport_cmd(ViewportCommand::Close),
                    None => {}
                }
                return;
            }
        };
        let closing = ctx.input(|i| i.viewport().close_requested());
        match self.exit {
            Exit::Open => {
                app.frame(ctx);
                if closing && app.settings_ui.writing_account() {
                    ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                    app.notice(app.state.settings.t(
                        "正在更新登录信息，完成后请再关闭窗口。",
                        "Updating sign-in. Close the window again when finished.",
                    ));
                } else if closing && !app.storage.flush(&app.state) {
                    ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                    self.exit = Exit::ConfirmDiscard;
                    ctx.request_repaint();
                }
            }
            Exit::ConfirmDiscard => {
                if closing {
                    ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                }
                let s = &app.state.settings;
                let choice = prompt(
                    ctx,
                    s.t("工作区未保存", "Workspace not saved"),
                    s.t(
                        "现在退出将丢失未保存的草稿和设置。可以返回编辑，检查磁盘空间或目录权限后再试。",
                        "Quitting will discard unsaved drafts and settings. Return to the editor to check disk space or folder permissions and try again.",
                    ),
                    s.t("返回编辑", "Keep editing"),
                    s.t("放弃并退出", "Discard and quit"),
                );
                match choice {
                    Some(true) => {
                        self.exit = Exit::Open;
                        ctx.request_repaint();
                    }
                    Some(false) => {
                        self.exit = Exit::Discard;
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                    None => {}
                }
            }
            Exit::Discard => {}
        }
    }
    fn on_exit(&mut self) {
        if let Ok(app) = &mut self.editor
            && !matches!(self.exit, Exit::Discard)
            && !app.storage.flush(&app.state)
        {
            eprintln!("Could not save workspace on exit: {:?}", app.storage.error);
        }
    }
}

// No input may reach a draft, keyboard shortcut or terminal while blocked.
fn prompt(ctx: &Context, title: &str, message: &str, retry: &str, quit: &str) -> Option<bool> {
    visual::apply(ctx);
    let p = visual::palette(ctx);
    egui::CentralPanel::default().show(ctx, |ui| {
        let mut titlebar = ui.max_rect();
        titlebar.min.x += workspace::window_controls(ui);
        titlebar.set_height(sp::BAR);
        workspace::drag_title(ui, titlebar);
    });
    egui::Area::new(Id::new("workspace-error"))
        .anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .movable(false)
        .show(ctx, |ui| {
            visual::popup_frame(ui.style(), sp::DIALOG_INSET)
                .fill(p.surface)
                .show(ui, |ui| {
                    ui.set_width(360.);
                    ui.heading(title);
                    ui.add_space(sp::ITEM_GAP);
                    ui.label(message);
                    ui.add_space(sp::GROUP_GAP);
                    ui.horizontal(|ui| {
                        if ui.button(retry).clicked() {
                            return Some(true);
                        }
                        if ui.button(quit).clicked() {
                            return Some(false);
                        }
                        None
                    })
                    .inner
                })
                .inner
        })
        .inner
}
