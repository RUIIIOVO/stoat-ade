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
pub(super) fn slot(
    ui: &Ui,
    app: &App,
    plan: &Layout,
    id: u64,
    bounds: Rect,
    rail: f32,
) -> Option<Rect> {
    if bounds.width() <= 760. {
        return None;
    }
    let permanent = !app.state.collapsed;
    let fraction = if permanent { 1. } else { 0. };
    let mut canvas = bounds;
    canvas.min.x += rail * fraction;
    let viewport = split_stage(ui, canvas, fraction);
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
    let visible = pane.translate(shift).intersect(viewport).shrink(4.);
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
    let online = |id| app.state.panes.get(&id).is_some_and(|p| app.online(p.host));
    if cancel || !online(source) || app.workspace_ui.modal_open() {
        DragAndDrop::clear_payload(ctx);
        return;
    }
    let Some(pos) = pos.filter(|p| bounds.contains(*p)) else {
        return;
    };
    // A drawer floats on top of the canvas. Releasing over the drawer is a
    // cancellation; the visible part of a pane still offers all four sides.
    let mut visible = stage;
    if app.workspace_ui.drawer {
        visible.min.x = visible.min.x.max(bounds.left() + 320.);
    }
    let target = app.workspace_ui.pane_rects.iter().find_map(|&(id, area)| {
        let area = area.intersect(visible);
        (id != source && online(id) && area.is_positive() && area.contains(pos))
            .then(|| (id, direction(area, pos)))
    });
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("session-drag")));
    let mut hint = None;
    let mut valid = false;
    if let Some((id, (axis, before))) = target
        && let Some(plan) = app.state.drop_layout(source, id, axis, before)
    {
        if let Some(slot) = slot(ui, app, &plan, source, bounds, rail) {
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
            painter.rect_filled(slot, 12, c.accent.gamma_multiply(0.15));
            painter.rect_stroke(slot, 12, Stroke::new(2.0_f32, c.accent), StrokeKind::Inside);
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
    let pane = &app.state.panes[&source];
    let title = app.workspace_ui.title(pane);
    let caption = hint.map_or_else(|| title.clone(), |action| format!("{action}  ·  {title}"));
    let size = vec2(220., 36.);
    let origin = pos2(
        (pos.x + 14.).min(bounds.right() - size.x - 6.),
        (pos.y + 16.).min(bounds.bottom() - size.y - 6.),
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
    agent(
        &painter,
        badge.left_center() + vec2(19., 0.),
        pane.kind.icon(),
        18.,
        true,
    );
    label(
        &painter,
        rect(badge.left() + 36., badge.top(), size.x - 46., size.y),
        &caption,
        13.,
        c.ink,
    );
}
