//! File import, conflict resolution and history all use the same value labels.
use super::*;
use egui::{Align2, Pos2, Stroke, StrokeKind};
use stoat_link::sync::{Change, Reason, Review, Value};

fn name(s: &Settings, field: &str) -> &'static str {
    match field {
        "language" => s.t("语言", "Language"),
        "theme" => s.t("主题", "Theme"),
        "chat_size" => s.t("对话字号", "Chat font size"),
        "terminal_size" => s.t("终端字号", "Terminal font size"),
        "line_height" => s.t("终端行高", "Line height"),
        "cursor" => s.t("光标形状", "Cursor"),
        "ligatures" => s.t("连字", "Ligatures"),
        "start_terminal" => s.t("默认视图", "Default view"),
        _ => s
            .shortcut_name(field.trim_start_matches("shortcut."))
            .unwrap_or(s.t("快捷键", "Shortcut")),
    }
}
fn value(s: &Settings, field: &str, v: &Value) -> String {
    match v {
        Value::Text(word) => match word.as_str() {
            "zh" => "简体中文",
            "en" => "English",
            "auto" => s.t("跟随系统", "System"),
            "dark" => s.t("深色", "Dark"),
            "light" => s.t("浅色", "Light"),
            "block" => s.t("方块", "Block"),
            "bar" => s.t("竖线", "Bar"),
            "underline" => s.t("下划线", "Underline"),
            _ => "—",
        }
        .into(),
        Value::Size(size) => format!("{size} pt"),
        Value::Height(h) => format!("×{h}"),
        Value::Toggle(true) if field == "start_terminal" => s.t("终端", "Terminal").into(),
        Value::Toggle(false) if field == "start_terminal" => s.t("对话", "Chat").into(),
        Value::Toggle(yes) => if *yes {
            s.t("开启", "On")
        } else {
            s.t("关闭", "Off")
        }
        .into(),
        Value::Missing => s.t("暂无", "None").into(),
        Value::Key(key) => Settings::shortcut_label(key).unwrap_or_else(|| key.key.clone()),
        Value::Unbound => s.t("未绑定", "Unbound").into(),
        Value::Default => {
            let default = s.t("默认", "Default");
            s.shortcut_default(field.trim_start_matches("shortcut."))
                .map_or_else(|| default.to_owned(), |key| format!("{default} · {key}"))
        }
    }
}

fn columns(r: Rect) -> [Rect; 3] {
    let width = (r.width() * 0.30).min(180.);
    let right = right_box(r, width);
    let middle = right.translate(vec2(-width - sp::CONTROL_GAP, 0.));
    let title = Rect::from_min_max(
        r.min,
        Pos2::new(middle.left() - sp::CONTROL_GAP, r.bottom()),
    );
    [title, middle, right]
}

fn choice(ui: &Ui, area: Rect, value: &str, side: Side, selected: bool, hint: &str) -> bool {
    let p = palette(ui.ctx());
    let resp = hit(ui, area, side == Side::Cloud, hint);
    let hover = crate::visual::hover(&resp);
    ui.painter().rect_filled(
        area,
        8,
        if selected {
            p.selected
        } else {
            p.surface.lerp_to_gamma(p.hover, hover * 0.12)
        },
    );
    ui.painter().rect_stroke(
        area,
        8,
        Stroke::new(
            1.0_f32,
            if selected || resp.has_focus() {
                p.accent
            } else {
                p.outline
            },
        ),
        StrokeKind::Inside,
    );
    let inset = sp::CONTROL_GAP;
    let mut inner = area.shrink2(vec2(inset, 0.));
    if selected {
        icon(
            ui.painter(),
            inner.right_center() - vec2(7., 0.),
            "check",
            14.,
            p.accent,
        );
        inner.max.x -= 18.;
    }
    title_detail(ui, inner, value, "");
    resp.on_hover_text(hint).clicked()
}

fn field(ui: &Ui, s: &Settings, mut slot: Rect, change: &Change) {
    if change.conflict || change.field.starts_with("shortcut.") {
        let p = palette(ui.ctx());
        if change.conflict {
            ui.painter()
                .circle_filled(slot.left_center() + vec2(6., 0.), 3., p.waiting);
        } else {
            icon(
                ui.painter(),
                slot.left_center() + vec2(8., 0.),
                "keyboard",
                15.,
                p.muted,
            );
        }
        slot.min.x += sp::TREE_ICON;
    }
    title_detail(ui, slot, name(s, &change.field), "");
}

// Static side-by-side rows for an import or the impact on the live cloud copy.
pub(super) fn differences(ui: &mut Ui, s: &Settings, changes: &[Change], from: &str, to: &str) {
    if changes.is_empty() {
        note(
            ui,
            s.t("没有需要替换的设置。", "No settings would change."),
            false,
        );
        return;
    }
    let [_, a, b] = columns(row_rect(ui, sp::HIT));
    for (slot, label) in [(a, from), (b, to)] {
        text(
            ui,
            slot.left_center(),
            Align2::LEFT_CENTER,
            label,
            12.,
            palette(ui.ctx()).muted,
        );
    }
    for change in changes {
        let r = row_rect(ui, sp::FORM_HEIGHT);
        rule(ui, r, 0.);
        let [title, mut a, b] = columns(r);
        field(ui, s, title, change);
        a.max.x -= sp::TREE_ICON;
        title_detail(ui, a, &value(s, &change.field, &change.local), "");
        icon(
            ui.painter(),
            b.left_center() - vec2(14., 0.),
            "arrow-right",
            14.,
            palette(ui.ctx()).muted,
        );
        title_detail(ui, b, &value(s, &change.field, &change.cloud), "");
    }
}

pub(super) fn title(s: &Settings, review: &Review) -> String {
    let title = match review.reason {
        Reason::FirstUpload => s.t("首次上传", "First upload"),
        Reason::FirstSync => s.t("选择要保留的设置", "Choose what to keep"),
        Reason::Changed => s.t("设置已变化，请重新核对", "Settings changed. Review again."),
        Reason::Conflict => s.t("解决同步冲突", "Resolve conflicts"),
        Reason::Restore => s.t("恢复历史版本", "Restore settings"),
    };
    review
        .history_revision
        .map_or_else(|| title.to_owned(), |n| format!("{title} · v{n}"))
}

// Omit a duplicate table when exactly the same fields and values change
// on both sides. Never hide additional changes to the current cloud copy.
fn same_impact(review: &Review) -> bool {
    review
        .changes
        .iter()
        .filter(|c| c.choice == Some(Side::Cloud))
        .map(|c| (&c.field, &c.local, &c.cloud))
        .eq(review
            .cloud_changes
            .iter()
            .map(|c| (&c.field, &c.local, &c.cloud)))
}

pub(super) fn show(ui: &mut Ui, s: &Settings, review: &Review) -> Option<Action> {
    let mut event = None;
    // A rebase gets a new identity, so a release on a stale control cannot
    // choose or confirm in a different review, even at the same coordinates.
    ui.push_id(("review", review.id), |ui| {
        let head = row_rect(ui, sp::CONTROL_GAP);
        rule(ui, head, 0.);
        let first = ui.data_mut(|d| {
            let key = ui.id().with("seen");
            let new = d.get_temp::<bool>(key).is_none();
            if new {
                d.insert_temp(key, true);
            }
            new
        });
        if first && head.top() < ui.clip_rect().top() {
            let offset = sp::SETTINGS_ROW + sp::ITEM_GAP;
            ui.scroll_to_rect(head.translate(vec2(0., -offset)), Some(egui::Align::Min));
        }
        if review.reason == Reason::FirstUpload {
            note(
                ui,
                s.t(
                    "确认后，以下设置将加密保存到美国节点。",
                    "Confirm to upload these encrypted settings to the US server.",
                ),
                false,
            );
            for item in &review.changes {
                let r = row_rect(ui, sp::ROW);
                rule(ui, r, 0.);
                let slot = right_box(r, r.width() * 0.42);
                field(
                    ui,
                    s,
                    Rect::from_min_max(r.min, r.max - vec2(slot.width() + sp::CONTROL_GAP, 0.)),
                    item,
                );
                title_detail(ui, slot, &value(s, &item.field, &item.local), "");
            }
        } else if !review.changes.is_empty() {
            let remote = if review.history_revision.is_some() {
                s.t("历史版本", "History")
            } else {
                s.t("云端", "Cloud")
            };
            let local = s.t("本机", "Local");
            let count = review.changes.iter().filter(|c| c.choice.is_none()).count();
            let progress = if count == 0 {
                s.t("已选好", "Ready").into()
            } else if s.zh() {
                format!("待选择 {count} 项")
            } else {
                format!("{count} undecided")
            };
            let [title, a, b] = columns(row_rect(ui, sp::FORM_HEIGHT));
            title_detail(ui, title, &progress, "");
            for (slot, side, label) in [
                (a, Side::Local, s.t("全选本机", "All local")),
                (
                    b,
                    Side::Cloud,
                    if review.history_revision.is_some() {
                        s.t("全选历史", "All history")
                    } else {
                        s.t("全选云端", "All cloud")
                    },
                ),
            ] {
                if button(ui, slot, ("all", side == Side::Cloud), label, false).clicked() {
                    event = Some(Action::Choose(review.id, None, side));
                }
            }
            for item in &review.changes {
                ui.push_id(&item.field, |ui| {
                    let r = row_rect(ui, sp::FORM_HEIGHT + sp::DETAIL_GAP);
                    let [title, a, b] = columns(r);
                    field(ui, s, title, item);
                    for (slot, side, source, v) in [
                        (a, Side::Local, local, &item.local),
                        (b, Side::Cloud, remote, &item.cloud),
                    ] {
                        let label = value(s, &item.field, v);
                        if *v == Value::Missing {
                            title_detail(
                                ui,
                                slot.shrink2(vec2(sp::CONTROL_GAP, 0.)),
                                s.t("无对应值", "Not available"),
                                "",
                            );
                            continue;
                        }
                        let hint = format!("{} · {source} · {label}", name(s, &item.field));
                        if choice(ui, slot, &label, side, item.choice == Some(side), &hint) {
                            event = Some(Action::Choose(review.id, Some(item.field.clone()), side));
                        }
                    }
                });
            }
        } else {
            note(
                ui,
                s.t(
                    "本机设置与该历史版本一致。",
                    "Local settings match this version.",
                ),
                false,
            );
        }
        if review.history_revision.is_some() {
            let same=same_impact(review);
            let message=if same{
                s.t("确认后将按所选设置在云端生成新版本。","Your selection will become a new cloud version.")
            }else{
                s.t("恢复将生成新版本。请同时核对云端的变化。","Restoring creates a new version. Also review changes to the current cloud copy.")
            };
            note(ui,message,false);
            if !same {
                differences(
                    ui,s,&review.cloud_changes,s.t("当前云端", "Current cloud"),s.t("恢复后", "After restore"),
                );
            }
        }
        if review.reason != Reason::FirstUpload && review.changes.iter().any(|c| c.cloud==Value::Missing) {
            let message=s.t("云端没有本系统快捷键。确认后将上传本机快捷键，也可以在下方关闭快捷键同步。",
                "This system has no cloud shortcuts yet. Confirm to upload local shortcuts, or turn off shortcut sync below.");
            note(ui,message,false);
        }
        if review.shortcuts_conflict {
            note(
                ui,
                s.t(
                    "快捷键冲突。请调整选择，或关闭下方的快捷键同步。",
                    "Shortcuts conflict. Change your choices or turn off shortcut sync below.",
                ),
                true,
            );
        }
        let r = row_rect(ui, sp::SETTINGS_ROW);
        let confirm = match review.reason {
            Reason::Restore => s.t("确认恢复", "Restore"),
            Reason::FirstUpload => s.t("确认上传", "Upload"),
            _ => s.t("确认同步", "Confirm sync"),
        };
        if button(
            ui,
            left_box(r, 104.),
            "cancel-review",
            s.t("取消", "Cancel"),
            false,
        )
        .clicked()
        {
            event = Some(Action::Cancel);
            return;
        }
        ui.add_enabled_ui(review.ready(), |ui| {
            if button(ui, right_box(r, 144.), "accept-review", confirm, true).clicked() {
                event = Some(Action::Confirm(review.id));
            }
        });
    });
    event
}
