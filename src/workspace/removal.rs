//! Confirm removal once, including the impact on tasks and unsent input.
use super::*;
use crate::dialog::{self, Button, Size};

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
    note: Option<&'static str>,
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
            note: None,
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
            note: None,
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
            "This removes the project from the sidebar.",
        ));
    }
    Some(Prompt {
        title,
        detail,
        confirm: tr(app, "移除项目", "Remove project"),
        note: Some(tr(app, "项目文件会保留。", "Project files will be kept.")),
    })
}

pub(super) fn show(ctx: &Context, app: &mut App) {
    let Some(mut pending) = app.workspace_ui.removal.take() else {
        return;
    };
    if pending.stopping {
        dialog::progress(
            ctx,
            "stopping-sessions",
            tr(app, "正在结束会话…", "Ending sessions…"),
        );
        app.workspace_ui.removal = Some(pending);
        return;
    }
    let Some(prompt) = prompt(app, pending.id) else {
        return;
    };
    let decision = dialog::confirm(
        ctx,
        ("remove-entry", pending.id),
        Size::Standard,
        &prompt.title,
        tr(app, "取消", "Cancel"),
        Button::danger(prompt.confirm).icon("trash"),
        |ui| {
            dialog::paragraph(ui, prompt.detail.trim(), palette(ctx).ink);
            if let Some(note) = prompt.note {
                ui.add_space(sp::CONTROL_GAP);
                dialog::detail(ui, note);
            }
        },
    );
    if decision == Some(false) {
        app.focus = app.state.auto_focus_target();
    } else if decision == Some(true) && !pending.first {
        if app.remove_confirmed(pending.id) {
            pending.stopping = true;
            app.workspace_ui.removal = Some(pending);
        }
    } else {
        pending.first = false;
        app.workspace_ui.removal = Some(pending);
    }
}
