//! Page resets only touch preferences. In particular, never replace Settings
//! wholesale: it also owns hosts and the workspace's sync checkpoint.
use super::{Appearance, Cursor, DEFAULTS, Dialog, Language, Section, controls::*, keys, sp};
use crate::{
    app::App,
    dialog::{self, Button, Size},
    visual::palette,
};
use egui::{Context, Rect, Ui};

impl Section {
    pub(super) fn can_reset(self) -> bool {
        matches!(
            self,
            Self::General | Self::Appearance | Self::Agents | Self::Terminal | Self::Shortcuts
        )
    }
}

fn modified(app: &App, section: Section) -> bool {
    let s = &app.state.settings;
    let d = &*DEFAULTS;
    match section {
        Section::General => {
            s.language != d.language
                || s.restore != d.restore
                || s.auto_focus_input != d.auto_focus_input
                || s.send_with_command != d.send_with_command
        }
        Section::Appearance => s.theme != d.theme || s.chat_size != d.chat_size,
        Section::Agents => {
            s.start_terminal != d.start_terminal
                || s.launcher.customized_order()
                || s.launcher.hidden_count() > 0
        }
        Section::Terminal => {
            s.terminal_size != d.terminal_size
                || s.line_height != d.line_height
                || s.ligatures != d.ligatures
                || s.cursor != d.cursor
        }
        Section::Shortcuts => {
            keys::modified(s).next().is_some()
                || s.launcher.targets().any(|target| target.modified(s))
        }
        _ => false,
    }
}

pub(super) fn button(ui: &Ui, header: Rect, app: &mut App, section: Section, compact: bool) {
    let id = "page-reset";
    let rect = right_box(header, sp::HIT);
    if !section.can_reset() {
        // The compact section picker takes this space as soon as we leave preferences.
        let opacity = icon_opacity(ui, ui.make_persistent_id(id), 0.);
        if !compact && opacity > 0. {
            crate::visual::row_action(
                ui.painter(),
                rect.center(),
                "rotate-ccw",
                0.,
                opacity,
                &palette(ui.ctx()),
            );
        }
        return;
    }
    let s = &app.state.settings;
    let enabled = modified(app, section);
    let hint = if enabled {
        s.t("恢复本页默认设置", "Restore page defaults")
    } else {
        s.t("本页已使用默认设置", "This page already uses defaults")
    };
    if icon_button(ui, rect, id, "rotate-ccw", hint, enabled).clicked() {
        app.settings_ui.recording = None;
        app.settings_ui.dialog = Some(Dialog::Reset(section));
    }
}

struct Change {
    label: String,
    current: String,
    default: String,
}

fn changes(app: &App, section: Section) -> Vec<Change> {
    let s = &app.state.settings;
    let d = &*DEFAULTS;
    let mut rows = Vec::new();
    let mut item = |label: &str, current: &str, default: &str| {
        if current != default {
            rows.push(Change {
                label: label.into(),
                current: current.into(),
                default: default.into(),
            });
        }
    };
    let system = s.t("跟随系统", "System");
    let toggle = |v: bool| {
        if v {
            s.t("开启", "On")
        } else {
            s.t("关闭", "Off")
        }
    };
    match section {
        Section::General => {
            let language = |v| match v {
                Language::Chinese => "简体中文",
                Language::English => "English",
                Language::System => system,
            };
            item(
                s.t("语言", "Language"),
                language(s.language),
                language(d.language),
            );
            item(
                s.t("启动时恢复上次会话", "Reopen last session"),
                toggle(s.restore),
                toggle(d.restore),
            );
            let send = |v| match v {
                true if cfg!(target_os = "macos") => "⌘Enter",
                true => "Ctrl+Enter",
                false => "Enter",
            };
            item(
                s.t("发送消息", "Send message"),
                send(s.send_with_command),
                send(d.send_with_command),
            );
            item(
                s.t("自动聚焦输入框", "Auto-focus input"),
                toggle(s.auto_focus_input),
                toggle(d.auto_focus_input),
            );
        }
        Section::Appearance => {
            let theme = |v| match v {
                Appearance::Light => s.t("浅色", "Light"),
                Appearance::Dark => s.t("深色", "Dark"),
                Appearance::System => system,
            };
            item(s.t("主题", "Theme"), theme(s.theme), theme(d.theme));
            item(
                s.t("对话字号", "Conversation font size"),
                &s.chat_size.to_string(),
                &d.chat_size.to_string(),
            );
        }
        Section::Agents => {
            let view = |v: bool| {
                if v {
                    s.t("终端", "Terminal")
                } else {
                    s.t("图形对话", "Chat")
                }
            };
            item(
                s.t("默认视图", "Default view"),
                view(s.start_terminal),
                view(d.start_terminal),
            );
            if s.launcher.customized_order() {
                item(
                    s.t("智能体顺序", "Agent order"),
                    s.t("自定义", "Custom"),
                    s.t("默认顺序", "Default"),
                );
            }
            let hidden = s.launcher.hidden_count();
            if hidden > 0 {
                let count = if s.zh() {
                    format!("隐藏 {hidden} 项")
                } else {
                    format!("{hidden} hidden")
                };
                item(
                    s.t("智能体显示", "Agent visibility"),
                    &count,
                    s.t("全部开启", "All enabled"),
                );
            }
        }
        Section::Terminal => {
            item(
                s.t("终端字号", "Terminal font size"),
                &s.terminal_size.to_string(),
                &d.terminal_size.to_string(),
            );
            item(
                s.t("行高", "Line height"),
                &s.line_height.to_string(),
                &d.line_height.to_string(),
            );
            item(
                s.t("连字", "Ligatures"),
                toggle(s.ligatures),
                toggle(d.ligatures),
            );
            let cursor = |v| match v {
                Cursor::Block => s.t("方块", "Block"),
                Cursor::Bar => s.t("竖线", "Bar"),
                Cursor::Underline => s.t("下划线", "Underline"),
            };
            item(
                s.t("光标形状", "Cursor shape"),
                cursor(s.cursor),
                cursor(d.cursor),
            );
        }
        Section::Shortcuts => {
            let none = s.t("未绑定", "Unbound");
            for target in s.launcher.targets().filter(|t| t.modified(s)) {
                let current = target.fixed(s).map(super::keys::Chord::label);
                item(
                    target.label(s),
                    current.as_deref().unwrap_or(none),
                    target.default_label(s),
                );
            }
            for id in keys::modified(s) {
                let current = s.key(id);
                item(
                    s.shortcut_name(id).unwrap_or(id),
                    if current.is_empty() { none } else { &current },
                    s.shortcut_default(id).as_deref().unwrap_or(none),
                );
            }
        }
        _ => {}
    }
    rows
}

fn preview(ui: &mut Ui, rows: &[Change]) {
    let p = palette(ui.ctx());
    let painter = ui.painter().clone();
    let measure = |value: &str| {
        painter
            .layout_no_wrap(value.to_owned(), egui::FontId::proportional(14.), p.ink)
            .size()
            .x
    };
    // Both columns share the widest value, with room for four Chinese glyphs
    // even when the only change is a pair of small numbers.
    let value_width = rows
        .iter()
        .flat_map(|row| [&row.current, &row.default])
        .map(|value| measure(value))
        .fold(56., f32::max);
    let middle = sp::DIALOG_ICON + 2. * sp::CONTROL_GAP;
    let width = 2. * value_width + middle;
    let step = egui::vec2((value_width + middle) / 2., 0.);
    for (index, change) in rows.iter().enumerate() {
        let stacked = measure(&change.label) + sp::ITEM_GAP + width > ui.available_width();
        let r = row_rect(
            ui,
            if stacked {
                sp::FORM_HEIGHT + sp::HIT
            } else {
                sp::FORM_HEIGHT
            },
        );
        if index > 0 {
            rule(ui, r, 0.);
        }
        let mut label = r;
        let mut values = r;
        if stacked {
            label.max.y -= sp::HIT;
            values.min.y += sp::HIT;
        } else {
            label.max.x -= width + sp::ITEM_GAP;
        }
        title_detail(ui, label, &change.label, "");
        let arrow = values.right_center() - egui::vec2(width / 2., 0.);
        text(
            ui,
            arrow - step,
            egui::Align2::CENTER_CENTER,
            &change.current,
            14.,
            p.muted,
        );
        crate::visual::icon(
            ui.painter(),
            arrow,
            "arrow-right",
            sp::DIALOG_ICON,
            p.subtle,
        );
        text(
            ui,
            arrow + step,
            egui::Align2::CENTER_CENTER,
            &change.default,
            14.,
            p.ink,
        );
    }
}

fn apply(app: &mut App, section: Section) {
    let d = &*DEFAULTS;
    let s = &mut app.state.settings;
    match section {
        Section::General => {
            s.language = d.language;
            s.restore = d.restore;
            s.auto_focus_input = d.auto_focus_input;
            s.send_with_command = d.send_with_command;
        }
        Section::Appearance => {
            s.theme = d.theme;
            s.chat_size = d.chat_size;
        }
        Section::Agents => {
            s.start_terminal = d.start_terminal;
            s.launcher.reset_display();
        }
        Section::Terminal => {
            s.terminal_size = d.terminal_size;
            s.line_height = d.line_height;
            s.ligatures = d.ligatures;
            s.cursor = d.cursor;
        }
        Section::Shortcuts => keys::reset(s),
        _ => {}
    }
}

pub(super) fn confirm(ctx: &Context, app: &mut App, section: Section) -> bool {
    let s = &app.state.settings;
    let rows = changes(app, section);
    if rows.is_empty() {
        return true;
    }
    let sync = app.settings_ui.sync.engine.view();
    let automatic = sync.automatic
        && match section {
            Section::Shortcuts => sync.shortcuts && keys::modified(s).next().is_some(),
            Section::Agents => s.start_terminal != DEFAULTS.start_terminal,
            Section::General => s.language != DEFAULTS.language,
            _ => true,
        };
    let choice = dialog::confirm(
        ctx,
        ("restore-page", section),
        Size::Standard,
        s.t("恢复默认设置？", "Restore default settings?"),
        s.t("取消", "Cancel"),
        Button::primary(s.t("恢复默认", "Restore defaults")),
        |ui| {
            if section == Section::Shortcuts && !app.settings_ui.query.trim().is_empty() {
                let hint = s.t(
                    "将恢复所有自定义快捷键，包括搜索结果以外的快捷键。",
                    "All custom shortcuts will be reset, including those outside the search results.",
                );
                dialog::detail(ui, hint);
                ui.add_space(sp::CONTROL_GAP);
            }
            preview(ui, &rows);
            if automatic {
                ui.add_space(sp::ITEM_GAP);
                dialog::detail(
                    ui,
                    s.t(
                        "自动同步已开启，可同步的更改会应用到其他设备。",
                        "Auto-sync is on. Shared preferences will sync to other devices.",
                    ),
                );
            }
        },
    );
    if choice == Some(true) {
        apply(app, section);
        app.success(
            app.state
                .settings
                .t("已恢复本页默认设置", "Page defaults restored"),
        );
        ctx.request_repaint();
    }
    choice.is_some()
}
