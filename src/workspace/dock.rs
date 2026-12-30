//! Rearrange panes or open a selector without launching or closing a terminal.
use super::*;
use egui::{DragAndDrop, LayerId, Order};

#[derive(Clone, Copy)]
pub(super) enum Session {
    Sidebar(u64),
    Pane(u64),
}

// A click still opens the sidebar entry or edits the pane title. Only start
// a move once egui has distinguished a primary drag from a click.
pub(super) fn drag_source(
    ui: &Ui,
    workspace: &mut WorkspaceUi,
    area: Rect,
    key: impl std::hash::Hash,
    source: Session,
) -> Response {
    let response = ui
        .interact(area, ui.make_persistent_id(key), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::Grab);
    #[cfg(target_os = "macos")]
    if matches!(source, Session::Pane(_)) && ui.rect_contains_pointer(area) {
        workspace.pane_drag_hovered = true;
    }
    if response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down()) {
        workspace.session_pointer = true;
    }
    if response.drag_started_by(egui::PointerButton::Primary) {
        response.dnd_set_drag_payload(source);
    } else if completed_drag(&response) {
        workspace.session_pointer = true;
        DragAndDrop::set_payload(ui.ctx(), source);
    }
    response
}

// AppKit can deliver an entire gesture between two paints. In that case
// egui no longer has a pressed widget, but both event positions are available.
fn completed_drag(response: &Response) -> bool {
    let ctx = &response.ctx;
    let Some((from, to)) = ctx.input(|i| {
        if !i.pointer.primary_pressed() || !i.pointer.primary_released() {
            return None;
        }
        let mut buttons = i.events.iter().filter_map(|event| match event {
            egui::Event::PointerButton {
                button: egui::PointerButton::Primary,
                pos,
                pressed,
                ..
            } => Some((*pos, *pressed)),
            _ => None,
        });
        match (buttons.next(), buttons.next(), buttons.next()) {
            (Some((from, true)), Some((to, false)), None) => Some((from, to)),
            _ => None,
        }
    }) else {
        return false;
    };
    response.enabled()
        && response.interact_rect.contains(from)
        && ctx.layer_id_at(from) == Some(response.layer_id)
        && from.distance(to) > ctx.options(|o| o.input_options.max_click_dist)
}

// Only drags started in the tree can reorder entries or change projects.
pub(super) fn sidebar_source(ctx: &Context) -> Option<u64> {
    match *DragAndDrop::payload::<Session>(ctx)? {
        Session::Sidebar(id) => Some(id),
        Session::Pane(_) => None,
    }
}

pub(super) fn grip(ui: &Ui, app: &mut App, id: u64, space: Rect, c: &Palette) {
    // Reserve a full-height strip so starting just above or below the dots
    // never hands a pane drag to the native window.
    let half = (sp::HIT + 2. * sp::CONTROL_GAP).min(space.width()) / 2.;
    let x = ui
        .max_rect()
        .center()
        .x
        .min(space.right() - half)
        .max(space.left() + half);
    let center = pos2(x, space.center().y);
    let area = Rect::from_center_size(center, vec2(2. * half, space.height()));
    let mut left = space;
    left.max.x = area.left();
    let mut right = space;
    right.min.x = area.right();
    window_drag_region(ui, left, "window-before-grip");
    window_drag_region(ui, right, "window-after-grip");
    let response = drag_source(
        ui,
        &mut app.workspace_ui,
        area,
        "move-pane",
        Session::Pane(id),
    );
    let hint = tr(app, "拖动窗格", "Drag pane");
    describe(ui, &response, hint);
    // Keep the hit target stable. During a drag the grip follows the pointer.
    let bar = Rect::from_x_y_ranges(ui.max_rect().x_range(), space.y_range());
    let show =
        !DragAndDrop::has_payload_of_type::<Session>(ui.ctx()) && pane_contains_pointer(ui, bar);
    let visible = if crate::visual::motion::enabled(ui) {
        crate::visual::fade(ui.ctx(), response.id.with("visible"), show)
    } else {
        f32::from(show)
    };
    let hot = crate::visual::fade(ui.ctx(), response.id, response.hovered());
    if visible > 0. {
        let face = Rect::from_center_size(center, vec2(sp::HIT, sp::ACTION_FACE));
        ui.painter()
            .rect_filled(face, sp::RADIUS, c.hover.gamma_multiply(hot * visible));
        let color = c.subtle.lerp_to_gamma(c.ink, hot).gamma_multiply(visible);
        grip_icon(ui.painter(), center, color);
    }
    if !app.workspace_ui.session_pointer {
        response.on_hover_text(hint);
    }
}

fn grip_icon(painter: &Painter, center: Pos2, color: Color32) {
    for dx in [-6., 0., 6.] {
        for dy in [-3., 3.] {
            painter.circle_filled(center + vec2(dx, dy), 1.25, color);
        }
    }
}

fn direction(area: Rect, at: Pos2) -> (Axis, bool) {
    let dx = (at.x - area.center().x) / area.width();
    let dy = (at.y - area.center().y) / area.height();
    if dx.abs() >= dy.abs() {
        (Axis::X, dx < 0.)
    } else {
        (Axis::Y, dy < 0.)
    }
}

pub(super) fn preview(layout: &Layout, id: u64, area: Rect) -> Rect {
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
    let Some(payload) = DragAndDrop::payload::<Session>(ctx) else {
        return;
    };
    let (Session::Sidebar(source) | Session::Pane(source)) = *payload;
    let (pos, released, cancel) = ctx.input(|i| {
        // A later pointer move in the same frame must not change the drop target.
        let release = i.events.iter().rev().find_map(|event| match event {
            egui::Event::PointerButton {
                button: egui::PointerButton::Primary,
                pos,
                pressed: false,
                ..
            } => Some(*pos),
            _ => None,
        });
        (
            release.or_else(|| i.pointer.latest_pos()),
            release.is_some(),
            (!i.focused && !(i.pointer.primary_pressed() && i.pointer.primary_released()))
                || i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::WindowFocused(false)))
                || i.pointer.secondary_pressed()
                || i.key_pressed(Key::Escape)
                || !(i.pointer.primary_down() || i.pointer.primary_released()),
        )
    });
    if cancel
        || app.state.locate(source).is_none()
        || !app.state.in_sidebar(source)
        || app.launching.contains(&source)
        || app.workspace_ui.modal_open()
        || (app.blocked() && !app.workspace_ui.sidebar_open())
        || matches!(*payload, Session::Pane(_))
            && !app.workspace_ui.pane_rects.iter().any(|p| p.0 == source)
    {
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
    let hovered = app.workspace_ui.pane_rects.iter().find_map(|&(id, area)| {
        let area = area.intersect(visible);
        // Assign half the divider to either neighbor, without reaching into the sidebar.
        (area.is_positive() && visible.contains(pos) && area.expand(GAP / 2.).contains(pos))
            .then(|| (id, direction(area, pos)))
    });
    // A tree entry can already be visible at the drop location. Split it
    // with a fresh selector instead of inserting the same session twice.
    // Returning a title grip to its own pane still cancels the move.
    let target = hovered.filter(|(id, _)| *id != source || matches!(*payload, Session::Sidebar(_)));
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("session-drag")));
    let mut hint = None;
    let mut valid = false;
    if let Some((id, (axis, before))) = target
        && let Some((plan, destination)) = if id == source {
            app.state.split_preview(id, axis, before)
        } else {
            app.state
                .drop_layout(source, id, axis, before)
                .map(|layout| (layout, source))
        }
    {
        if let Some(slot) = slot(app, &plan, destination, bounds, rail) {
            if released {
                if id == source {
                    let kind = app
                        .state
                        .selectors
                        .get(&id)
                        .copied()
                        .or_else(|| app.state.panes.get(&id).map(|pane| pane.kind));
                    app.new_chat(app.state.project_of(id), kind, Some((id, axis, before)));
                    ctx.request_repaint();
                } else if app.state.dock_pane(source, id, axis, before) {
                    // Reveal the moved pane at its destination even if switching
                    // axes kept the same leaf order. Other panes move from here.
                    app.workspace_ui.pane_rects.retain(|(pane, area)| {
                        *pane != source || area.intersect(visible).shrink(sp::DETAIL_GAP) == slot
                    });
                    app.workspace_ui.last_view = None;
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
            hint = Some(match (id == source, axis, before) {
                (true, Axis::X, true) => tr(app, "向左分屏", "Split left"),
                (true, Axis::X, false) => tr(app, "向右分屏", "Split right"),
                (true, Axis::Y, true) => tr(app, "向上分屏", "Split up"),
                (true, Axis::Y, false) => tr(app, "向下分屏", "Split down"),
                (false, Axis::X, true) => tr(app, "移到左侧", "Move left"),
                (false, Axis::X, false) => tr(app, "移到右侧", "Move right"),
                (false, Axis::Y, true) => tr(app, "移到上方", "Move above"),
                (false, Axis::Y, false) => tr(app, "移到下方", "Move below"),
            });
        } else {
            hint = Some(tr(app, "窗口太小，无法分屏", "Enlarge the window to split"));
        }
    }
    if released {
        return;
    }
    ctx.set_cursor_icon(
        if valid
            || hovered.is_some_and(|(id, _)| id == source)
            || (!visible.contains(pos) && matches!(*payload, Session::Sidebar(_)))
        {
            CursorIcon::Grabbing
        } else {
            CursorIcon::NotAllowed
        },
    );
    // The pane already identifies itself. Keep the preview unobstructed
    // while moving it, and retain the named badge for entries from the tree.
    if matches!(*payload, Session::Pane(_)) {
        let face = Rect::from_center_size(pos, vec2(sp::HIT, sp::ACTION_FACE));
        painter.rect_filled(face, sp::RADIUS, c.surface);
        painter.rect_stroke(face, sp::RADIUS, (1., c.outline), StrokeKind::Inside);
        grip_icon(&painter, pos, c.ink);
        return;
    }
    let creating = valid && hovered.is_some_and(|(id, _)| id == source);
    let pane = app.state.panes.get(&source).filter(|_| !creating);
    let title = if creating {
        tr(app, "新对话", "New chat").to_owned()
    } else {
        pane.map_or_else(
            || app.state.selector_title(source).to_owned(),
            |p| app.workspace_ui.title(p),
        )
    };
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
