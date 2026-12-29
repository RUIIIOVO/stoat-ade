//! Move an existing session, never launch or close a terminal.
use super::*;
use egui::{DragAndDrop, LayerId, Order};

pub(super) struct Session(pub u64);

fn direction(area: Rect, at: Pos2) -> (Axis, bool) {
    let dx = (at.x - area.center().x) / area.width();
    let dy = (at.y - area.center().y) / area.height();
    if dx.abs() >= dy.abs() {
        (Axis::X, dx < 0.)
    } else {
        (Axis::Y, dy < 0.)
    }
}

fn preview(layout: &Layout, id: u64, area: Rect) -> Rect {
    match layout {
        Layout::Pane(_) => area,
        Layout::Split {
            axis, ratio, a, b, ..
        } => {
            let parts = divide(area, *axis, *ratio, a, b);
            if a.contains(id) {
                preview(a, id, parts.first)
            } else {
                preview(b, id, parts.second)
            }
        }
    }
}

// Menu and drag previews share the scrollable grid used after a split.
pub(super) fn slot(app: &App, plan: &Layout, id: u64, bounds: Rect, rail: f32) -> Option<Rect> {
    if bounds.width() <= 760. {
        return None;
    }
    let permanent = !app.state.collapsed;
    let fraction = if permanent { 1. } else { 0. };
    let viewport = content_frame(bounds, rail, fraction);
    let size = grid_size(plan, viewport);
    let offset = app
        .workspace_ui
        .pane_viewport
        .zip(app.workspace_ui.pane_rects.first())
        .map_or(egui::Vec2::ZERO, |(v, (_, first))| v.min - first.min)
        .clamp(egui::Vec2::ZERO, size - viewport.size());
    let area = Rect::from_min_size(viewport.min - offset, size);
    let pane = preview(plan, id, area);
    // The newly selected pane scrolls into view at either edge.
    let shift = (viewport.min - pane.min).max(egui::Vec2::ZERO)
        + (viewport.max - pane.max).min(egui::Vec2::ZERO);
    let visible = pane
        .translate(shift)
        .intersect(viewport)
        .shrink(sp::DETAIL_GAP);
    visible.is_positive().then_some(visible)
}

pub(super) fn show(ui: &Ui, app: &mut App, bounds: Rect, stage: Rect, rail: f32, c: &Palette) {
    let ctx = ui.ctx();
    let Some(source) = DragAndDrop::payload::<Session>(ctx).map(|s| s.0) else {
        return;
    };
    let (pos, released, cancel) = ctx.input(|i| {
        (
            i.pointer.latest_pos(),
            i.pointer.primary_released(),
            !i.focused
                || i.pointer.secondary_pressed()
                || i.key_pressed(Key::Escape)
                || !(i.pointer.primary_down() || i.pointer.primary_released()),
        )
    });
    let online = |id| {
        app.state.selectors.contains_key(&id)
            || app.state.panes.get(&id).is_some_and(|p| app.online(p.host))
    };
    if cancel || app.state.locate(source).is_none() || app.workspace_ui.modal_open() {
        DragAndDrop::clear_payload(ctx);
        return;
    }
    let Some(pos) = pos.filter(|p| bounds.contains(*p)) else {
        return;
    };
    // Sidebar drops are handled by the rows, including inside the drawer.
    let mut visible = stage;
    if app.workspace_ui.drawer {
        visible.min.x = visible.min.x.max(bounds.left() + sp::DRAWER_WIDTH);
    }
    let target = app.workspace_ui.pane_rects.iter().find_map(|&(id, area)| {
        let area = area.intersect(visible);
        (id != source && online(source) && online(id) && area.is_positive() && area.contains(pos))
            .then(|| (id, direction(area, pos)))
    });
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("session-drag")));
    let mut hint = None;
    let mut valid = false;
    if let Some((id, (axis, before))) = target
        && let Some(plan) = app.state.drop_layout(source, id, axis, before)
    {
        if let Some(slot) = slot(app, &plan, source, bounds, rail) {
            if released {
                if app.state.dock_pane(source, id, axis, before) {
                    app.workspace_ui.close_tree();
                    app.activate(source);
                    ctx.request_repaint();
                }
                DragAndDrop::clear_payload(ctx);
                return;
            }
            valid = true;
            painter.rect_filled(slot, sp::RADIUS_PANEL, c.accent.gamma_multiply(0.15));
            painter.rect_stroke(
                slot,
                sp::RADIUS_PANEL,
                Stroke::new(2.0_f32, c.accent),
                StrokeKind::Inside,
            );
            hint = Some(match (axis, before) {
                (Axis::X, true) => tr(app, "移到左侧", "Move left"),
                (Axis::X, false) => tr(app, "移到右侧", "Move right"),
                (Axis::Y, true) => tr(app, "移到上方", "Move above"),
                (Axis::Y, false) => tr(app, "移到下方", "Move below"),
            });
        } else {
            hint = Some(tr(app, "窗口太小，无法分屏", "Enlarge the window to split"));
        }
    }
    if released {
        return;
    }
    ctx.set_cursor_icon(if valid || !visible.contains(pos) {
        CursorIcon::Grabbing
    } else {
        CursorIcon::NotAllowed
    });
    let pane = app.state.panes.get(&source);
    let title = pane.map_or_else(
        || app.state.selector_title(source).to_owned(),
        |p| app.workspace_ui.title(p),
    );
    let caption = hint.map_or_else(|| title.clone(), |action| format!("{action}  ·  {title}"));
    let size = vec2(220., sp::ROW);
    let origin = pos2(
        (pos.x + sp::BLOCK_GAP).min(bounds.right() - size.x - sp::OVERLAY_GAP),
        (pos.y + sp::BLOCK_GAP).min(bounds.bottom() - size.y - sp::OVERLAY_GAP),
    );
    let badge = Rect::from_min_size(origin, size);
    painter.rect_filled(
        badge.translate(vec2(0., 2.)),
        9,
        Color32::from_black_alpha(30),
    );
    painter.rect_filled(badge, 9, c.surface);
    painter.rect_stroke(
        badge,
        9,
        Stroke::new(1.0_f32, if valid { c.accent } else { c.outline }),
        StrokeKind::Inside,
    );
    let center = badge.left_center() + vec2(sp::ITEM_GAP + sp::SESSION_MENU_ICON / 2., 0.);
    if let Some(pane) = pane {
        agent(&painter, center, pane.kind.icon(), 18., true);
    } else {
        icon(&painter, center, "square-pen", 18., c.muted);
    }
    let left = sp::ITEM_GAP + sp::SESSION_MENU_ICON + sp::CONTROL_GAP;
    label(
        &painter,
        rect(
            badge.left() + left,
            badge.top(),
            size.x - left - sp::ITEM_GAP,
            size.y,
        ),
        &caption,
        13.,
        c.ink,
    );
}
