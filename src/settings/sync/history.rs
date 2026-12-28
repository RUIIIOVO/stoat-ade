//! A catalog is read-only until an explicit enable, erase or preview click.
use super::*;
use egui::{Align2, Stroke, StrokeKind};
use stoat_link::cloud::history::{MAX_VERSIONS, RETENTION_DAYS};

#[derive(Default)]
pub(super) struct Panel {
    confirm_erase: Option<u64>,
}

impl Panel {
    pub fn dismiss(&mut self, engine: &mut Engine) {
        if self.confirm_erase.take().is_none() {
            self.close(engine);
        }
    }
    pub fn close(&mut self, engine: &mut Engine) {
        self.confirm_erase = None;
        engine.history(HistoryAction::Close);
    }
    pub fn show(
        &mut self,
        ui: &mut Ui,
        s: &Settings,
        catalog: &HistoryView<'_>,
    ) -> Option<HistoryAction> {
        let header = row_rect(ui, sp::SETTINGS_ROW);
        let p = palette(ui.ctx());
        let badge = left_box(header, sp::ROW);
        ui.painter().rect_filled(badge, 9, p.selected);
        icon(ui.painter(), badge.center(), "history", 20., p.accent);
        heading(
            ui,
            Rect::from_min_max(header.min + vec2(sp::ROW + sp::ITEM_GAP, 0.), header.max),
            s.t("历史版本", "Version history"),
            14.,
        );
        if !matches!(catalog, HistoryView::Updating)
            && button(
                ui,
                right_box(header, 112.),
                "back-sync",
                s.t("返回", "Back"),
                false,
            )
            .clicked()
        {
            self.confirm_erase = None;
            return Some(HistoryAction::Close);
        }
        let (id, active, current, versions) = match catalog {
            HistoryView::Ready {
                id,
                enabled,
                current_revision,
                versions,
            } => (*id, *enabled, *current_revision, *versions),
            HistoryView::Loading | HistoryView::Updating | HistoryView::Previewing => {
                let r = row_rect(ui, sp::SETTINGS_ROW);
                ui.place(left_box(r, sp::HIT), egui::Spinner::new().size(17.));
                let status = match catalog {
                    HistoryView::Updating => s.t("正在更新历史设置…", "Updating history settings…"),
                    HistoryView::Previewing => s.t("正在读取历史版本…", "Loading version…"),
                    _ => s.t("正在读取历史记录…", "Loading history…"),
                };
                text(
                    ui,
                    r.left_center() + vec2(sp::FORM_HEIGHT, 0.),
                    Align2::LEFT_CENTER,
                    status,
                    14.,
                    palette(ui.ctx()).muted,
                );
                return None;
            }
            HistoryView::Failed { error } => {
                let r = row_rect(ui, sp::SETTINGS_ROW);
                title_detail(
                    ui,
                    Rect::from_min_max(r.min, r.max - vec2(104., 0.)),
                    status_title(*error, s),
                    "",
                );
                return button(
                    ui,
                    right_box(r, 92.),
                    "retry-history",
                    s.t("重试", "Retry"),
                    false,
                )
                .clicked()
                .then_some(HistoryAction::List);
            }
        };
        let detail = if s.zh() {
            format!(
                "开启后，美国节点会在更新配置时保留之前的加密设置，最多 {MAX_VERSIONS} 个历史版本，最长 {RETENTION_DAYS} 天。"
            )
        } else {
            format!(
                "When enabled, the US server keeps up to {MAX_VERSIONS} prior encrypted versions for up to {RETENTION_DAYS} days."
            )
        };
        note(ui, &detail, false);
        let catalog = ui.push_id(("history", id), |ui| {
            if active && self.confirm_erase == Some(id) {
                return self.erase_prompt(ui, s, id);
            }
            let r = row_rect(ui, sp::SETTINGS_ROW);
            rule(ui, r, 0.);
            let status = if active {
                s.t("已开启", "Enabled")
            } else {
                s.t("未开启", "Disabled")
            };
            let version = if current == 0 {
                s.t("云端还没有配置", "No cloud copy yet").to_owned()
            } else {
                format!("{} · v{current}", s.t("当前版本", "Current version"))
            };
            title_detail(
                ui,
                Rect::from_min_max(r.min, r.max - vec2(168., 0.)),
                status,
                &version,
            );
            let toggle = right_box(r, 160.);
            if !active {
                let label = s.t("开启历史记录", "Enable history");
                return button(ui, toggle, "enable-history", label, true)
                    .clicked()
                    .then_some(HistoryAction::Enable { id });
            }
            let label = s.t("关闭历史记录", "Disable history");
            if button(ui, toggle, "disable-history", label, false).clicked() {
                self.confirm_erase = Some(id);
                return None;
            }
            if versions.is_empty() {
                let empty = s.t(
                    "下一次更新云端配置时，将在此保留旧版本。",
                    "The previous version will appear here after your next cloud update.",
                );
                note(ui, empty, false);
            }
            for v in versions {
                let r = row_rect(ui, sp::SETTINGS_ROW);
                rule(ui, r, 0.);
                let title = format!("v{} · {}", v.revision, timestamp(v.archived_at));
                let detail = format!("{} {}", s.t("到期时间", "Expires"), timestamp(v.expires_at));
                let slot = Rect::from_min_max(r.min, r.max - vec2(120., 0.));
                title_detail(ui, slot, &title, &detail);
                let open = button(
                    ui,
                    right_box(r, 104.),
                    ("preview", v.revision),
                    s.t("预览", "Preview"),
                    false,
                );
                if open.clicked() {
                    return Some(HistoryAction::Preview {
                        id,
                        revision: v.revision,
                    });
                }
            }
            None
        });
        catalog.inner
    }

    fn erase_prompt(&mut self, ui: &mut Ui, s: &Settings, id: u64) -> Option<HistoryAction> {
        let warning = s.t(
            "将永久删除此账号的全部云端历史，保留当前版本。此操作无法撤销。",
            "This permanently deletes all past cloud versions. The current version will remain.",
        );
        note(ui, warning, true);
        let r = row_rect(ui, sp::SETTINGS_ROW);
        if button(
            ui,
            left_box(r, 96.),
            "keep-history",
            s.t("取消", "Cancel"),
            false,
        )
        .clicked()
        {
            self.confirm_erase = None;
        }
        let remove = right_box(r, 208.);
        let title = s.t("关闭并删除历史", "Disable and erase history");
        let confirm = hit(ui, remove, "confirm-erase", title);
        let p = palette(ui.ctx());
        let fill = p
            .negative
            .gamma_multiply(0.1 + 0.08 * crate::visual::hover(&confirm));
        ui.painter().rect_filled(remove, 8, fill);
        if confirm.has_focus() {
            ui.painter().rect_stroke(
                remove,
                8,
                Stroke::new(1.0_f32, p.negative),
                StrokeKind::Inside,
            );
        }
        text(
            ui,
            remove.center(),
            Align2::CENTER_CENTER,
            title,
            14.,
            p.negative,
        );
        if confirm.clicked() {
            self.confirm_erase = None;
            return Some(HistoryAction::ConfirmDisableAndErase { id });
        }
        None
    }
}
