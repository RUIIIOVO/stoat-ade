//! Confirm removal once, including the impact on tasks and unsent input.
use super::*;

pub(super) struct Pending {
    id: u64,
    first: bool,
    stopping: bool,
}

impl Pending {
    pub(super) fn new(id: u64) -> Self {
        Self {
            id,
            first: true,
            stopping: false,
        }
    }
}

struct Prompt {
    title: String,
    detail: String,
    confirm: &'static str,
}

fn prompt(app: &App, id: u64) -> Option<Prompt> {
    let zh = app.state.settings.zh();
    let confirm = tr(app, "移除", "Remove");
    if app.state.selectors.contains_key(&id) {
        let detail = if app.state.closed.contains(&id) {
            tr(
                app,
                "移除后将清除当前的项目和智能体选择。",
                "This clears the selected project and agent.",
            )
        } else {
            tr(
                app,
                "移除后将关闭选择页面，并清除当前的项目和智能体选择。",
                "This closes the selection page and clears the selected project and agent.",
            )
        };
        return Some(Prompt {
            title: tr(
                app,
                "从侧边栏移除这条新对话？",
                "Remove this new chat from the sidebar?",
            )
            .into(),
            detail: detail.into(),
            confirm,
        });
    }
    if let Some(pane) = app.state.panes.get(&id) {
        let name = app.workspace_ui.title(pane);
        let title = if zh {
            format!("从侧边栏移除「{name}」？")
        } else {
            format!("Remove “{name}” from the sidebar?")
        };
        let detail = if pane.shell || pane.kind == Kind::Terminal {
            tr(
                app,
                "移除后将关闭终端，停止其中运行的任务。未发送的输入将丢失。",
                "This closes the terminal and stops its tasks. Unsent input will be lost.",
            )
        } else if matches!(pane.status, Status::Running | Status::Waiting) {
            tr(
                app,
                "移除后将停止当前任务并结束会话。未发送的草稿和终端输入将丢失。",
                "This stops the current task and ends the session. Unsent drafts and terminal input will be lost.",
            )
        } else {
            tr(
                app,
                "移除后将结束会话。未发送的草稿和终端输入将丢失。",
                "This ends the session. Unsent drafts and terminal input will be lost.",
            )
        };
        return Some(Prompt {
            title,
            detail: detail.into(),
            confirm,
        });
    }
    let project = app.state.projects().find(|s| s.id == id)?;
    let name = &project.name;
    let title = if zh {
        format!("移除项目「{name}」？")
    } else {
        format!("Remove project “{name}”?")
    };
    let mut count = 0;
    let mut active = 0;
    let mut new = 0;
    for entry in project.tabs.iter().flat_map(Layout::leaves) {
        if let Some(pane) = app.state.panes.get(&entry) {
            count += 1;
            active += usize::from(matches!(pane.status, Status::Running | Status::Waiting));
        } else if app.state.selectors.contains_key(&entry) {
            new += 1;
        }
    }
    let mut detail = String::new();
    if count > 0 {
        if zh {
            detail.push_str(&format!("移除后将结束该项目中的 {count} 个会话（含终端）"));
            if active > 0 {
                detail.push_str(&format!("，并停止其中 {active} 个正在运行或等待输入的任务"));
            }
            detail.push_str("。未发送的草稿和终端输入将丢失。");
        } else {
            detail.push_str(&format!(
                "This ends all sessions and terminals in the project ({count}). "
            ));
            if active > 0 {
                detail.push_str(&format!("Active or waiting tasks will stop ({active}). "));
            }
            detail.push_str("Unsent drafts and terminal input will be lost. ");
        }
    }
    if new > 0 {
        detail.push_str(&if zh {
            format!("将清除 {new} 条未启动的新对话。")
        } else {
            format!("Unstarted chats will be discarded ({new}). ")
        });
    }
    if detail.is_empty() {
        detail.push_str(tr(
            app,
            "该项目将从侧边栏移除。",
            "This removes the project from the sidebar. ",
        ));
    }
    detail.push_str(tr(
        app,
        "项目文件不会被删除。",
        "Project files will not be deleted.",
    ));
    Some(Prompt {
        title,
        detail,
        confirm: tr(app, "移除项目", "Remove project"),
    })
}

pub(super) fn show(ctx: &Context, app: &mut App, c: &Palette) {
    let Some(mut pending) = app.workspace_ui.removal.take() else {
        return;
    };
    if pending.stopping {
        egui::Modal::new(Id::new("stopping-sessions"))
            .frame(
                crate::visual::popup_frame(&ctx.style(), sp::DIALOG_INSET)
                    .fill(c.surface)
                    .corner_radius(sp::SESSION_DIALOG_RADIUS),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr(app, "正在结束会话…", "Ending sessions…"));
                });
            });
        app.workspace_ui.removal = Some(pending);
        return;
    }
    let Some(prompt) = prompt(app, pending.id) else {
        return;
    };
    let frame = crate::visual::popup_frame(&ctx.style(), sp::DIALOG_INSET)
        .corner_radius(sp::SESSION_DIALOG_RADIUS)
        .fill(c.surface);
    let modal = egui::Modal::new(Id::new(("remove-entry", pending.id)))
        .frame(frame)
        .backdrop_color(Color32::from_black_alpha(64))
        .show(ctx, |ui| {
            ui.set_width(sp::SESSION_DIALOG_WIDTH);
            ui.spacing_mut().item_spacing.y = 0.;
            ScrollArea::vertical()
                .max_height(
                    ctx.content_rect().height()
                        - 2. * sp::DIALOG_INSET
                        - sp::DIALOG_ACTION_GAP
                        - sp::FORM_HEIGHT
                        - 2. * sp::GUTTER,
                )
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(prompt.title)
                                .font(FontId::new(18., egui::FontFamily::Name("Strong".into())))
                                .color(c.ink),
                        )
                        .wrap(),
                    );
                    ui.add_space(sp::CONTROL_GAP);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(prompt.detail).size(14.).color(c.muted),
                        )
                        .wrap(),
                    );
                });
            ui.add_space(sp::DIALOG_ACTION_GAP);
            let footer = ui
                .allocate_space(vec2(ui.available_width(), sp::FORM_HEIGHT))
                .1;
            let width = if app.state.settings.zh() { 96. } else { 144. };
            let confirm = rect(footer.right() - width, footer.top(), width, footer.height());
            let cancel = rect(
                confirm.left() - sp::CONTROL_GAP - 80.,
                footer.top(),
                80.,
                footer.height(),
            );
            if pending.first {
                let cancel_id = ui.make_persistent_id("cancel-removal");
                ui.memory_mut(|m| m.request_focus(cancel_id));
            }
            if popup::button(
                ui,
                cancel,
                "cancel-removal",
                tr(app, "取消", "Cancel"),
                false,
                c,
            ) {
                return Some(false);
            }
            if popup::button(ui, confirm, "confirm-removal", prompt.confirm, true, c)
                && !pending.first
            {
                return Some(true);
            }
            None
        });
    if modal.should_close() || modal.inner == Some(false) {
        app.focus = app.state.auto_focus_target();
    } else if modal.inner == Some(true) {
        if app.remove_confirmed(pending.id) {
            pending.stopping = true;
            app.workspace_ui.removal = Some(pending);
        }
    } else {
        pending.first = false;
        app.workspace_ui.removal = Some(pending);
    }
}
