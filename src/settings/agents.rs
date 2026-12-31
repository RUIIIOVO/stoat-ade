//! New-chat visibility is a workspace preference; detection belongs to a host.
//! Store stable IDs, never a snapshot of what happened to be installed.
mod shortcuts;
use super::{Section, Settings, SettingsUi, controls::*};
use crate::{
    app::{App, Kind},
    spacing as sp,
    visual::{self, palette},
};
use egui::{CursorIcon, Key, Rect, Sense, Ui, vec2};
use serde::{Deserialize, Serialize};
pub(super) use shortcuts::Launch;
pub(crate) use shortcuts::Program;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Launcher {
    order: Vec<String>,
    hidden: BTreeSet<String>,
    pub(super) pinned: BTreeMap<String, Option<shortcuts::Stored>>,
}

fn catalog() -> impl Iterator<Item = Kind> {
    stoat_herdr::AGENT_IDS
        .iter()
        .filter_map(|id| Kind::parse(id))
}

impl Launcher {
    pub(super) fn is_default(&self) -> bool {
        self.order.is_empty() && self.hidden.is_empty() && self.pinned.is_empty()
    }

    fn ordered(&self) -> Vec<Kind> {
        let mut kinds: Vec<_> = catalog().collect();
        // A stable sort appends new integrations in catalog order and ignores
        // duplicate or unknown saved IDs without discarding the workspace.
        if !self.order.is_empty() {
            kinds.sort_by_key(|k| {
                self.order
                    .iter()
                    .position(|id| id == k.id())
                    .unwrap_or(usize::MAX)
            });
        }
        kinds
    }

    fn visible(&self, kind: Kind) -> bool {
        !self.hidden.contains(kind.id())
    }

    fn reorder(&mut self, mut kinds: Vec<Kind>, from: usize, to: usize) {
        let moved = kinds.remove(from);
        kinds.insert(to, moved);
        self.order = if kinds.iter().copied().eq(catalog()) {
            Vec::new()
        } else {
            kinds.iter().map(|k| k.id().to_owned()).collect()
        };
    }

    pub(super) fn customized_order(&self) -> bool {
        !self.order.is_empty() && !self.ordered().into_iter().eq(catalog())
    }

    pub(super) fn reset_display(&mut self) {
        self.order.clear();
        self.hidden.clear();
    }

    pub(super) fn hidden_count(&self) -> usize {
        catalog().filter(|&k| !self.visible(k)).count()
    }
}

impl Settings {
    pub(crate) fn preferred_agent(&self, detected: Option<&[Kind]>) -> Kind {
        // Before detection completes, remember the intended selection. The
        // selector only offers programs with a positive detection result.
        let kinds = self.launcher.ordered();
        let available = |kind: &Kind| {
            self.launcher.visible(*kind) && detected.is_none_or(|list| list.contains(kind))
        };
        kinds.into_iter().find(available).unwrap_or(Kind::Terminal)
    }

    pub(crate) fn visible_agents(&self, detected: &[Kind]) -> Vec<Kind> {
        let mut kinds = self.launcher.ordered();
        kinds.retain(|&k| self.launcher.visible(k) && detected.contains(&k));
        kinds
    }
}

impl SettingsUi {
    pub(crate) fn open_agents(&mut self) {
        self.open();
        self.section = Section::Agents;
    }
}

#[derive(Clone, Copy)]
pub(super) struct Drag {
    kind: Kind,
    grab: f32,
}

fn status(app: &App, kind: Kind) -> &'static str {
    let s = &app.state.settings;
    if app.online(0) && app.agents(0).contains(&kind) {
        return s.t("本机可用", "Available locally");
    }
    if s.hosts
        .iter()
        .any(|h| h.id != 0 && app.online(h.id) && app.agents(h.id).contains(&kind))
    {
        return s.t("远程主机可用", "Available remotely");
    }
    if app.discovering(0) && !app.refreshing_agents() {
        s.t("正在检测…", "Detecting…")
    } else if app.discovery_error(0).is_some() || !app.online(0) {
        s.t("本机状态未知", "Local status unknown")
    } else {
        s.t("本机未检测到", "Not found locally")
    }
}

fn list(ui: &mut Ui, app: &mut App) {
    let s = &app.state.settings;
    let p = palette(ui.ctx());
    let header = row_rect(ui, sp::HIT);
    heading(
        ui,
        header,
        s.t("新对话中的智能体", "Agents in new chats"),
        13.,
    );
    let retry = s.t("重新检测", "Detect again");
    let connected = s.hosts.iter().any(|h| app.online(h.id));
    let refresh = crate::dialog::Button::link(retry)
        .icon("rotate-ccw")
        .enabled(connected);
    // Avoid toggling the link's disabled fill on every fast local refresh.
    if refresh.clicked_right(ui, header, "detect-agents") && !app.refreshing_agents() {
        let hosts: Vec<_> = s
            .hosts
            .iter()
            .map(|h| h.id)
            .filter(|&id| app.online(id) && !app.discovering(id))
            .collect();
        for id in hosts {
            app.reconnect(id);
        }
    }
    let s = &app.state.settings;
    crate::dialog::detail(
        ui,
        s.t(
            "拖动调整顺序，新对话默认选中第一个可用的智能体。",
            "Drag to reorder. New chats preselect the first available agent.",
        ),
    );
    ui.add_space(sp::CONTROL_GAP);
    let kinds = s.launcher.ordered();
    let count = kinds.len();
    let mut drag = app.settings_ui.agent_drag;
    let mut reorder = None;
    let mut toggle = None;
    card(ui, |ui| {
        let h = sp::SETTINGS_ROW;
        let bounds = row_rect(ui, h * count as f32);
        let slot = |index: usize| {
            Rect::from_min_size(
                bounds.min + vec2(0., index as f32 * h),
                vec2(bounds.width(), h),
            )
        };
        let mut handles = Vec::with_capacity(count);
        for (index, &kind) in kinds.iter().enumerate() {
            let area = left_box(slot(index), sp::HIT);
            let label = if s.zh() {
                format!("拖动或按 ↑ ↓ 移动 {}", kind.name())
            } else {
                format!("Drag or press ↑ ↓ to move {}", kind.name())
            };
            let handle = ui
                .interact(
                    area,
                    ui.make_persistent_id(("agent-grip", kind)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::Grab);
            handle
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
            if handle.drag_started_by(egui::PointerButton::Primary) {
                let origin = ui
                    .input(|i| i.pointer.press_origin())
                    .unwrap_or(area.center());
                drag = Some(Drag {
                    kind,
                    grab: origin.y - area.center().y,
                });
            }
            if handle.clicked() {
                handle.request_focus();
            }
            if handle.has_focus() && drag.is_none() {
                let step = ui.input_mut(|i| {
                    if i.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
                        -1
                    } else if i.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
                        1
                    } else {
                        0
                    }
                });
                if step != 0 {
                    ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                    reorder = Some((index, index.saturating_add_signed(step).min(count - 1)));
                }
            }
            let heat = visual::hover(&handle);
            let focus = handle.has_focus();
            if drag.is_none() {
                handle.on_hover_text(label);
            }
            handles.push((heat, focus));
        }
        let mut moving = None;
        if let Some(active) = drag {
            let (pos, down, released, blur) = ui.input(|i| {
                (
                    i.pointer.interact_pos(),
                    i.pointer.primary_down(),
                    i.pointer.primary_released(),
                    i.events
                        .iter()
                        .any(|e| matches!(e, egui::Event::WindowFocused(false))),
                )
            });
            if let Some(pos) = pos
                && !blur
                && let Some(from) = kinds.iter().position(|&k| k == active.kind)
            {
                let y = (pos.y - active.grab).clamp(slot(0).center().y, slot(count - 1).center().y);
                let to = ((y - slot(0).center().y) / h).round() as usize;
                let inside = bounds
                    .expand2(vec2(sp::SETTINGS_INSET, 0.))
                    .intersect(ui.clip_rect())
                    .contains(pos);
                if released && inside {
                    reorder = Some((from, to));
                } else if down {
                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                    moving = Some((from, if inside { to } else { from }, y));
                    if inside && !ui.clip_rect().contains_rect(slot(to)) {
                        ui.scroll_to_rect(slot(to), None);
                    }
                }
            }
            if moving.is_none() {
                drag = None;
            }
        }

        let draw = |ui: &mut Ui, index: usize, row: Rect, lifted: bool| {
            let kind = kinds[index];
            let (heat, focus) = handles[index];
            let grip = left_box(row, sp::HIT);
            if focus || heat > 0. {
                ui.painter()
                    .rect_filled(grip, sp::RADIUS, p.hover.gamma_multiply(heat));
            }
            for x in [-3., 3.] {
                for y in [-6., 0., 6.] {
                    ui.painter().circle_filled(
                        grip.center() + vec2(x, y),
                        1.35,
                        if focus || lifted {
                            p.accent
                        } else {
                            p.subtle.lerp_to_gamma(p.ink, heat)
                        },
                    );
                }
            }
            let logo = grip.right_center() + vec2(sp::CONTROL_GAP + sp::TREE_ICON / 2., 0.);
            visual::agent(
                ui.painter(),
                logo,
                kind.icon(),
                sp::TREE_ICON,
                s.launcher.visible(kind),
            );
            let mut name = row;
            name.min.x = logo.x + sp::TREE_ICON / 2. + sp::ITEM_GAP;
            name.max.x -= 56.;
            title_detail(ui, name, kind.name(), status(app, kind));
            let mut control = row;
            control.min.x = row.right() - 40.;
            switch(
                ui,
                control,
                kind.id(),
                kind.name(),
                s.launcher.visible(kind),
            )
            .clicked()
        };
        let duration = if visual::motion::enabled(ui) {
            0.135
        } else {
            0.
        };
        let movement = moving.map(|(from, to, _)| (from, to)).or(reorder);
        for (index, &kind) in kinds.iter().enumerate() {
            let position = ui.make_persistent_id(("agent-position", kind));
            if let Some((from, _, y)) = moving
                && index == from
            {
                // The final snap starts from the pointer, not from the old slot.
                ui.ctx()
                    .animate_value_with_time(position, (y - slot(0).center().y) / h, 0.);
                continue;
            }
            let target = match movement {
                Some((from, to)) if index == from => to,
                Some((from, to)) if from < index && index <= to => index - 1,
                Some((from, to)) if to <= index && index < from => index + 1,
                _ => index,
            };
            if moving.is_none() && index > 0 {
                rule(ui, slot(index), 0.);
            }
            let y = ui
                .ctx()
                .animate_value_with_time(position, target as f32, duration);
            let row = slot(0).translate(vec2(0., y * h));
            if draw(ui, index, row, false) && moving.is_none() {
                toggle = Some(kind);
            }
        }
        if let Some((from, to, y)) = moving {
            let gap = slot(to).shrink2(vec2(0., sp::DETAIL_GAP));
            ui.painter().rect_filled(gap, sp::RADIUS, p.selected);
            let offset = if duration > 0. { sp::CONTROL_GAP } else { 0. };
            let row = slot(from).translate(vec2(offset, y - slot(from).center().y));
            let face = row.shrink2(vec2(0., 2.)).expand2(vec2(sp::CONTROL_GAP, 0.));
            ui.painter().rect(
                face,
                sp::RADIUS_PANEL,
                p.surface,
                (1., p.focus),
                egui::StrokeKind::Inside,
            );
            draw(ui, from, row, true);
        }
    });
    app.settings_ui.agent_drag = drag;
    let launcher = &mut app.state.settings.launcher;
    if let Some(kind) = toggle {
        if !launcher.hidden.remove(kind.id()) {
            launcher.hidden.insert(kind.id().to_owned());
        }
        ui.ctx().request_repaint();
    }
    if let Some((from, to)) = reorder
        && from != to
    {
        launcher.reorder(kinds, from, to);
        ui.ctx().request_repaint();
    }
}

pub(super) fn show(ui: &mut Ui, app: &mut App) {
    let s = &mut app.state.settings;
    group(ui, s.t("新对话", "New conversations"), |ui| {
        let rect = row(ui, s.t("默认视图", "Default view"), true);
        let options = [
            (false, s.t("图形对话", "Chat")),
            (true, s.t("终端", "Terminal")),
        ];
        choose(
            ui,
            right_box(rect, sp::AGENT_FIELD),
            "view",
            &mut s.start_terminal,
            &options,
        );
    });
    list(ui, app);
    let s = &app.state.settings;
    let row = row_rect(ui, sp::HIT);
    let label = s.t("设置新对话快捷键", "Edit new chat shortcuts");
    let link = crate::dialog::Button::link(label).icon("keyboard");
    if link.clicked_at(ui, left_box(row, link.width(ui)), "launch-shortcuts") {
        app.settings_ui.open_shortcuts();
        app.settings_ui.reveal_launch_keys = true;
        ui.ctx().request_discard("show launch shortcuts");
    }
}
