//! Workspace layout in logical pixels. The renderer owns transient UI state only.
mod picker;
mod popup;
mod sidebar;

use crate::app::{App, Kind, Pane, Status};
use crate::layout::{Axis, Layout};
use crate::spacing as sp;
use crate::visual::{Palette, agent, icon, palette};
use egui::{
    Align, Align2, Color32, Context, CursorIcon, FontId, Frame, Id, Key, Painter, Pos2, Rect,
    Response, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use std::collections::{HashMap, HashSet};

const GAP: f32 = sp::PANE_GAP;
const BAR: f32 = sp::BAR;
const ROW: f32 = sp::ROW;
const KINDS: [Kind; 4] = [Kind::Codex, Kind::Claude, Kind::Pi, Kind::Terminal];

// Only the top-left corner overlaps native window controls in full-size mode.
pub(crate) fn window_controls(_ui: &Ui) -> f32 {
    #[cfg(target_os = "macos")]
    {
        crate::macos::controls(_ui.ctx()).right
    }
    #[cfg(not(target_os = "macos"))]
    {
        0.
    }
}

pub(crate) fn native_row_height(_ctx: &Context) -> f32 {
    #[cfg(target_os = "macos")]
    {
        crate::macos::controls(_ctx).row_height
    }
    #[cfg(not(target_os = "macos"))]
    {
        0.
    }
}

pub(crate) fn drag_title(ui: &Ui, area: Rect) {
    if cfg!(target_os = "macos") && area.is_positive() {
        let drag = ui.interact(
            area,
            ui.make_persistent_id("window-drag"),
            Sense::click_and_drag(),
        );
        if drag.double_clicked() {
            let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        } else if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
    }
}

#[derive(Default)]
pub struct WorkspaceUi {
    drawer: bool,
    narrow: bool,
    rail_fraction: f32,
    pub(crate) stacked: bool,
    tree: Option<sidebar::Row>,
    scroll_to_tree: bool,
    folded_hosts: HashSet<u64>,
    folded_spaces: HashSet<u64>,
    expanded: HashSet<u64>,
    previous: Option<u64>,
    recent: Vec<u64>,
    duplicates: HashMap<u64, usize>,
    menu: Option<popup::Menu>,
    dialog: Option<popup::Dialog>,
    welcome: Option<popup::Dialog>,
    picker: Option<picker::Picker>,
    pane_rects: Vec<(u64, Rect)>,
    pane_viewport: Option<Rect>,
    last_view: Option<(u64, egui::Vec2, egui::Vec2)>,
    focus_on_click: Option<u64>,
    split_buttons: HashMap<u64, Rect>,
    resize: Option<u64>,
}

impl WorkspaceUi {
    pub(crate) fn reveal_active(&mut self) {
        // After a resume, the same live pane may now be in another folder.
        self.previous = None;
    }

    /// Use the same order as the phone. Inserting a split before an existing
    /// pane must not transfer that pane's number to the new session.
    fn index_titles(&mut self, state: &crate::app::State) {
        self.duplicates.clear();
        let mut panes: Vec<_> = state.panes.values().collect();
        panes.sort_unstable_by_key(|p| (p.created_ms, p.address.as_str()));
        let mut seen = HashMap::new();
        for p in panes {
            let key = (p.host, p.cwd.as_str(), p.title.as_str());
            let (first, count) = seen.entry(key).or_insert((p.id, 0));
            *count += 1;
            if *count > 1 {
                self.duplicates.insert(*first, 1);
                self.duplicates.insert(p.id, *count);
            }
        }
    }
    pub fn title(&self, pane: &Pane) -> String {
        self.duplicates.get(&pane.id).map_or_else(
            || pane.title.clone(),
            |number| format!("{} #{number}", pane.title),
        )
    }
    pub(crate) fn rail_moving(&self) -> bool {
        self.rail_fraction > 0. && self.rail_fraction < 1.
    }
    pub fn toggle_rail(&mut self, collapsed: &mut bool) {
        self.tree = None;
        if self.narrow {
            self.drawer = !self.drawer;
        } else {
            *collapsed = !*collapsed;
            self.drawer = false;
        }
    }
    pub fn open_search(&mut self) {
        let context = self.tree;
        self.close_tree();
        self.picker = Some(picker::Picker::new(false, None, context));
    }
    pub fn open_commands(&mut self) {
        let context = self.tree;
        self.close_tree();
        self.picker = Some(picker::Picker::new(true, None, context));
    }
    pub fn select_recipient(&mut self, id: u64) {
        self.close_tree();
        self.picker = Some(picker::Picker::new(false, Some(id), None));
    }
    pub fn open_space(&mut self, host: u64) {
        self.close_tree();
        self.dialog = Some(popup::Dialog::new(host));
    }
    pub fn open_kind(&mut self, host: u64, kind: Kind) {
        self.close_tree();
        self.dialog = Some(popup::Dialog::for_kind(host, Some(kind)));
    }
    pub fn focus_tree(&mut self) {
        self.tree = Some(sidebar::Row::Current);
        self.scroll_to_tree = true;
    }
    pub fn tree_focused(&self) -> bool {
        self.tree.is_some() && !self.modal_open()
    }
    pub fn modal_open(&self) -> bool {
        self.menu.is_some()
            || self.picker.is_some()
            || self.dialog.is_some()
            || self.resize.is_some()
    }
    pub fn sidebar_open(&self) -> bool {
        self.tree.is_some() || self.drawer
    }
    pub fn close_tree(&mut self) {
        self.tree = None;
        self.drawer = false;
    }
    pub fn blocked(&self) -> bool {
        self.sidebar_open() || self.modal_open()
    }
}

fn mark_read(app: &mut App, id: u64) {
    if let Some(p) = app.state.panes.get_mut(&id)
        && matches!(p.status, Status::Done | Status::Error)
    {
        p.read = true;
    }
}

// Pick the innermost divider that controls this pane.
fn divider(node: &Layout, pane: u64) -> Option<u64> {
    let Layout::Split { id, a, b, .. } = node else {
        return None;
    };
    let child = if a.contains(pane) {
        a
    } else if b.contains(pane) {
        b
    } else {
        return None;
    };
    Some(divider(child, pane).unwrap_or(*id))
}

// IMEs can deliver the final candidate and a Return key in either order.
// Keep the commit event for TextEdit but never use this Return as confirmation.
fn guard_ime(ctx: &Context, key: Id, first: bool) -> bool {
    let mut preedit = !first && ctx.data(|d| d.get_temp::<bool>(key).unwrap_or(false));
    let mut editing = preedit;
    ctx.input_mut(|input| {
        for event in &input.events {
            if let egui::Event::Ime(ime) = event {
                match ime {
                    egui::ImeEvent::Preedit(value) => {
                        preedit = !value.is_empty();
                        editing |= preedit;
                    }
                    egui::ImeEvent::Commit(_) => {
                        preedit = false;
                        editing = true;
                    }
                    egui::ImeEvent::Disabled => preedit = false,
                    egui::ImeEvent::Enabled => {}
                }
            }
        }
        if editing {
            input.events.retain(|e| {
                !matches!(
                    e,
                    egui::Event::Key {
                        key: Key::Enter,
                        pressed: true,
                        ..
                    }
                )
            });
        }
    });
    ctx.data_mut(|d| d.insert_temp(key, preedit));
    editing
}

fn tr<'a>(app: &App, zh: &'a str, en: &'a str) -> &'a str {
    app.state.settings.t(zh, en)
}

fn host_label(app: &App, host: u64) -> &str {
    app.host(host).map_or("", |h| h.label(&app.state.settings))
}

fn kind_label(app: &App, kind: Kind) -> &'static str {
    if kind == Kind::Terminal {
        tr(app, "终端", "Terminal")
    } else {
        kind.name()
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

fn within(ui: &mut Ui, area: Rect, id: impl std::hash::Hash) -> Ui {
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(area)
            .layout(egui::Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(area.intersect(ui.clip_rect()));
    child
}

// Keep the ellipsis inside the text slot, independent of action and status icons.
fn label(p: &Painter, area: Rect, content: &str, size: f32, color: Color32) -> f32 {
    draw_label(p, area, content, size, color).0
}

// Use the shaped text, including font fallback, to decide if there's anything to reveal.
fn draw_label(p: &Painter, area: Rect, content: &str, size: f32, color: Color32) -> (f32, bool) {
    if area.width() < 2. || !p.clip_rect().intersects(area) {
        return (0., !content.is_empty());
    }
    let mut job = egui::text::LayoutJob::simple_singleline(
        content.to_owned(),
        FontId::proportional(size),
        color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(area.width());
    let galley = p.layout_job(job);
    let metrics = (galley.size().x, galley.elided);
    // At 14 pt, SF and PingFang's ink center sits one point below
    // the center of the line box rendered by egui on macOS.
    let optical = if cfg!(target_os = "macos") && size == 14. {
        -1.
    } else {
        0.
    };
    p.galley(
        pos2(
            area.left(),
            area.center().y + optical - galley.size().y / 2.,
        ),
        galley,
        color,
    );
    metrics
}

fn hit(ui: &Ui, area: Rect, id: impl std::hash::Hash) -> Response {
    ui.interact(area, ui.make_persistent_id(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
}

fn tool(ui: &Ui, area: Rect, glyph: &str, hint: &str, size: f32, c: &Palette) -> Response {
    let response = hit(ui, area, glyph);
    describe(ui, &response, hint);
    let hot = crate::visual::hover(&response);
    ui.painter()
        .rect_filled(area, 8, c.hover.gamma_multiply(hot));
    icon(
        ui.painter(),
        area.center(),
        glyph,
        size,
        c.muted.lerp_to_gamma(c.ink, hot),
    );
    if glyph == "sidebar" {
        response
    } else {
        response.on_hover_text(hint)
    }
}

fn describe(ui: &Ui, response: &Response, name: &str) {
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), name));
}

fn status_label(app: &App, id: u64) -> Option<&'static str> {
    let p = app.state.panes.get(&id)?;
    if !app.online(p.host) {
        return Some(tr(app, "已断开", "Disconnected"));
    }
    match p.status {
        Status::Running => Some(tr(app, "执行中", "Running")),
        Status::Waiting => Some(tr(app, "等待输入", "Waiting for input")),
        Status::Done if !p.read => Some(tr(app, "已完成", "Completed")),
        Status::Error if !p.read => Some(tr(app, "报错", "Error")),
        _ => None,
    }
}

fn mark(ui: &Ui, center: Pos2, status: Status, read: bool, c: &Palette) {
    let color = match status {
        Status::Running => {
            let t = ui.input(|i| i.time as f32 * std::f32::consts::TAU / 0.8);
            ui.painter().circle_stroke(
                center,
                5.,
                Stroke::new(2.0_f32, c.done.gamma_multiply(0.2)),
            );
            let points = (0..=16)
                .map(|n| center + egui::Vec2::angled(t + n as f32 * 0.19) * 5.)
                .collect();
            ui.painter()
                .add(egui::Shape::line(points, Stroke::new(2.0_f32, c.done)));
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
            return;
        }
        Status::Waiting => c.waiting,
        Status::Done if !read => c.done,
        Status::Error if !read => c.error,
        _ => return,
    };
    ui.painter().circle_filled(center, 4., color);
}

fn minimum(node: &Layout, axis: Axis) -> f32 {
    let min = match axis {
        Axis::X => sp::PANE_MIN_WIDTH,
        Axis::Y => sp::PANE_MIN_HEIGHT,
    };
    node.tracks(axis) as f32 * (min + GAP) - GAP
}

fn grid_size(layout: &Layout, viewport: Rect) -> egui::Vec2 {
    vec2(minimum(layout, Axis::X), minimum(layout, Axis::Y)).max(viewport.size())
}

fn split_rects(node: &Layout, area: Rect) -> (Rect, Rect) {
    let Layout::Split { axis, a, b, .. } = node else {
        unreachable!()
    };
    let dim = usize::from(*axis == Axis::Y);
    let length = area.size()[dim] - GAP;
    let min = minimum(a, *axis);
    let max = (length - minimum(b, *axis)).max(min);
    // Assign one trailing gap per track, then remove the last gap. The
    // nested dividers consume space too, so scaling just 'length' is biased.
    let cut = match node.manual_ratio() {
        Some(ratio) => length * ratio,
        None => (length + 2. * GAP) * node.fraction() - GAP,
    };
    let mut first = area;
    let mut second = area;
    first.max[dim] = area.min[dim] + cut.round().clamp(min, max);
    second.min[dim] = first.max[dim] + GAP;
    (first, second)
}

fn split_preview(app: &App, target: u64, axis: Axis) -> Option<Rect> {
    let viewport = app.workspace_ui.pane_viewport?;
    let mut layout = app.state.layout(target)?.clone();
    let new = u64::MAX;
    if !layout.split(target, new, new, axis) {
        return None;
    }
    let origin = app.workspace_ui.pane_rects.first()?.1.min;
    let mut area = Rect::from_min_size(origin, grid_size(&layout, viewport));
    let mut node = &layout;
    while let Layout::Split { a, b, .. } = node {
        let (first, second) = split_rects(node, area);
        (node, area) = if a.contains(new) {
            (a, first)
        } else {
            (b, second)
        };
    }
    let visible = area.intersect(viewport);
    visible.is_positive().then_some(visible)
}

fn slide(ctx: &Context, id: &'static str, open: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(Id::new(id), open, 0.22, |t| t * t * (3. - 2. * t))
}

fn sliding_sidebar(ui: &mut Ui, app: &mut App, area: Rect, fraction: f32, open: bool, c: &Palette) {
    let mut content = within(ui, area, "sliding-sidebar");
    if !open {
        content.disable();
    }
    content.set_opacity(fraction);
    sidebar::show(&mut content, app, area, c);
}

pub fn show(ui: &mut Ui, app: &mut App) {
    app.workspace_ui.index_titles(&app.state);
    if let Some(id) = app.state.active
        && app.workspace_ui.recent.last() != Some(&id)
    {
        app.workspace_ui
            .recent
            .retain(|old| *old != id && app.state.panes.contains_key(old));
        app.workspace_ui.recent.push(id);
    }
    let c = palette(ui.ctx());
    let bounds = ui.available_rect_before_wrap();
    ui.painter().rect_filled(bounds, 0, c.panel);
    let rail = if bounds.width() <= 1160. { 244. } else { 268. };
    let mut layout = app.layout();
    // Opening a tab or splitting a pane never changes sidebar visibility.
    let narrow = bounds.width() <= 760.;
    app.workspace_ui.stacked = narrow && matches!(layout, Some(Layout::Split { .. }));
    if app.workspace_ui.stacked {
        layout = app.state.active.map(Layout::Pane);
    }
    if app.workspace_ui.resize.is_some()
        && (ui.input(|i| i.pointer.any_pressed())
            || app.workspace_ui.resize
                != app
                    .state
                    .active
                    .and_then(|id| layout.as_ref().and_then(|tree| divider(tree, id))))
    {
        app.workspace_ui.resize = None;
    }
    let permanent = !narrow && !app.state.collapsed;
    app.workspace_ui.narrow = narrow;
    if permanent {
        app.workspace_ui.drawer = false;
    }
    if app.workspace_ui.tree_focused() && !permanent {
        app.workspace_ui.drawer = true;
    }
    // Slide a full-width rail under the left clip. The tree keeps the same
    // text widths, scroll position and hit targets throughout the transition.
    let fraction = slide(ui.ctx(), "workspace-rail", permanent);
    app.workspace_ui.rail_fraction = fraction;
    let mut stage = bounds;
    stage.min.x += rail * fraction;
    if fraction > 0. {
        let area = rect(stage.left() - rail, bounds.top(), rail, stage.height());
        sliding_sidebar(ui, app, area, fraction, permanent, &c);
    }
    if ui.input(|i| i.pointer.primary_pressed() || !i.focused) {
        app.workspace_ui.focus_on_click = None;
    }
    app.workspace_ui.pane_rects.clear();
    app.workspace_ui.split_buttons.clear();
    if app.workspace_ui.tree_focused()
        && permanent
        && ui.rect_contains_pointer(stage)
        && ui.input(|i| i.pointer.primary_pressed())
    {
        app.workspace_ui.close_tree();
    }
    if let Some(layout) = layout {
        app.workspace_ui.welcome = None;
        let multi = matches!(layout, Layout::Split { .. });
        if multi {
            // The expanded rail already supplies the left gutter.
            stage = stage.shrink(GAP);
            stage.min.x -= GAP * fraction;
            // Keep the outline clear of the native window buttons when the rail folds.
            if window_controls(ui) > 0. {
                stage.min -= vec2(GAP, GAP) * (1. - fraction);
            }
        }
        let mut body = within(ui, stage, "panes");
        app.workspace_ui.pane_viewport = Some(stage);
        let size = grid_size(&layout, stage);
        let view = app.state.active.map(|id| (id, stage.size(), size));
        let reveal_active = app.workspace_ui.last_view != view;
        app.workspace_ui.last_view = view;
        ScrollArea::both()
            .id_salt("workspace-panes")
            .auto_shrink([false, false])
            .animated(false)
            .scroll_source(egui::scroll_area::ScrollSource {
                drag: false,
                ..Default::default()
            })
            .show(&mut body, |ui| {
                let area = Rect::from_min_size(ui.cursor().min, size);
                ui.allocate_rect(area, Sense::hover());
                split(ui, app, &layout, area, 1. - fraction, multi, &c);
                if reveal_active
                    && size != stage.size()
                    && let Some((_, active)) = app
                        .workspace_ui
                        .pane_rects
                        .iter()
                        .find(|(id, _)| Some(*id) == app.state.active)
                {
                    ui.scroll_to_rect(*active, None);
                }
            });
    } else {
        ui.painter().rect_filled(stage, 0, c.canvas);
        let drag_left = stage.left() + (window_controls(ui) + 56.) * (1. - fraction);
        drag_title(
            ui,
            rect(drag_left, stage.top(), stage.right() - drag_left, BAR),
        );
        unfold(ui, app, stage, 1. - fraction, &c);
        popup::welcome(ui, app, stage, &c);
    }
    let drawer = app.workspace_ui.drawer;
    let reveal = slide(ui.ctx(), "workspace-drawer", drawer);
    if reveal > 0. {
        let width = 320.;
        let area = rect(
            bounds.left() - width * (1. - reveal),
            bounds.top(),
            width,
            bounds.height(),
        );
        let backdrop = Color32::from_black_alpha((40. * reveal).round() as u8);
        if drawer {
            let id = Id::new("tree-drawer");
            let modal = egui::Modal::new(id)
                .area(
                    egui::Area::new(id)
                        .fixed_pos(area.min)
                        .constrain(false)
                        .fade_in(false)
                        .movable(false)
                        .order(egui::Order::Foreground),
                )
                .frame(Frame::NONE.fill(c.panel))
                .backdrop_color(backdrop)
                .show(ui.ctx(), |ui| {
                    ui.set_min_size(area.size());
                    sliding_sidebar(ui, app, area, reveal, true, &c);
                });
            if modal.should_close() {
                app.workspace_ui.close_tree();
                app.focus = app.state.auto_focus_target();
                ui.ctx().request_repaint();
            }
        } else if !permanent {
            // The outgoing drawer must not capture focus from a new dialog.
            ui.painter().rect_filled(bounds, 0, backdrop);
            ui.painter().rect_filled(area, 0, c.panel);
            sliding_sidebar(ui, app, area, reveal, false, &c);
        }
    }
    popup::show(ui.ctx(), app, &c);
    picker::show(ui.ctx(), app, &c);
    // A pane activates on press, but egui drops editor focus on release.
    // Restore it only for a single click, never for a text selection or menu.
    if ui.input(|i| i.pointer.primary_released())
        && let Some(id) = app.workspace_ui.focus_on_click.take()
        && app.state.auto_focus_target() == Some(id)
        && !app.blocked()
        && !egui::Popup::is_any_open(ui.ctx())
        && ui.input(|i| {
            let primary = egui::PointerButton::Primary;
            i.pointer.primary_clicked()
                && !i.pointer.button_double_clicked(primary)
                && !i.pointer.button_triple_clicked(primary)
                && !i.modifiers.shift
        })
    {
        app.focus = Some(id);
        ui.ctx().request_repaint();
    }
}

fn unfold(ui: &mut Ui, app: &mut App, area: Rect, reveal: f32, c: &Palette) {
    if reveal <= 0.5 {
        return;
    }
    let mut control = ui.new_child(UiBuilder::new().id_salt("unfold"));
    control.multiply_opacity(2. * reveal - 1.);
    let inset = window_controls(ui) * reveal + pane_inset(area);
    if tool(
        &control,
        rect(
            area.left() + inset,
            area.top() + (BAR - sp::HIT) / 2.,
            sp::HIT,
            sp::HIT,
        ),
        "sidebar",
        tr(app, "展开侧栏", "Show sidebar"),
        18.,
        c,
    )
    .clicked()
    {
        app.workspace_ui.toggle_rail(&mut app.state.collapsed);
        ui.ctx().request_repaint();
    }
}

fn split(
    ui: &mut Ui,
    app: &mut App,
    node: &Layout,
    area: Rect,
    unfold: f32,
    multi: bool,
    c: &Palette,
) {
    match node {
        Layout::Pane(id) => {
            app.workspace_ui.pane_rects.push((*id, area));
            let mut child = within(ui, area, ("pane", id));
            pane(&mut child, app, *id, area, unfold, multi, c);
        }
        Layout::Split { id, axis, a, b, .. } => {
            let x = *axis == Axis::X;
            let (first, second) = split_rects(node, area);
            split(ui, app, a, first, unfold, multi, c);
            split(ui, app, b, second, 0., multi, c);
            let handle = if x {
                rect(first.right(), area.top(), GAP, area.height())
            } else {
                rect(area.left(), first.bottom(), area.width(), GAP)
            };
            let drag = ui
                .interact(
                    handle,
                    ui.make_persistent_id(("split", id)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(if x {
                    CursorIcon::ResizeHorizontal
                } else {
                    CursorIcon::ResizeVertical
                });
            let resizing = app.workspace_ui.resize == Some(*id);
            let length = if x { area.width() } else { area.height() } - GAP;
            let cut = if x { first.width() } else { first.height() };
            let resize_ratio = |distance: f32| {
                let min = minimum(a, *axis);
                let max = (length - minimum(b, *axis)).max(min);
                (max > min).then(|| distance.clamp(min, max) / length)
            };
            if resizing {
                let key = ui.input_mut(|i| {
                    [
                        Key::ArrowLeft,
                        Key::ArrowRight,
                        Key::ArrowUp,
                        Key::ArrowDown,
                        Key::Enter,
                        Key::Escape,
                    ]
                    .into_iter()
                    .find(|&k| i.consume_key(egui::Modifiers::NONE, k))
                });
                if let Some(key) = key {
                    if key == Key::Enter {
                        app.set_ratio(*id, None);
                    }
                    if matches!(key, Key::Enter | Key::Escape) {
                        app.workspace_ui.resize = None;
                        app.focus = app.state.auto_focus_target();
                    } else {
                        let step = if matches!(key, Key::ArrowLeft | Key::ArrowUp) {
                            -16.
                        } else {
                            16.
                        };
                        if let Some(ratio) = resize_ratio(cut + step) {
                            app.set_ratio(*id, Some(ratio));
                        }
                    }
                }
            }
            if resizing || drag.hovered() || drag.dragged() {
                let line = handle.shrink2(if x { vec2(3., 8.) } else { vec2(8., 3.) });
                ui.painter()
                    .rect_filled(line, 1, c.accent.gamma_multiply(0.6));
            }
            if drag.double_clicked() {
                app.set_ratio(*id, None);
            } else if drag.dragged()
                && let Some(pos) = drag.interact_pointer_pos()
            {
                let d = if x {
                    pos.x - area.left()
                } else {
                    pos.y - area.top()
                };
                if let Some(ratio) = resize_ratio(d - GAP / 2.) {
                    app.set_ratio(*id, Some(ratio));
                }
            }
        }
    }
}

fn pane_inset(area: Rect) -> f32 {
    if area.width() <= 440. {
        sp::CONTROL_GAP
    } else {
        sp::ITEM_GAP
    }
}

fn view_button(ui: &Ui, app: &mut App, id: u64, button: Rect, cli: bool, c: &Palette) {
    let title = if cli {
        tr(app, "切换为对话", "Show chat")
    } else {
        tr(app, "切换为终端", "Show terminal")
    };
    let response = hit(ui, button, ("toggle-view", id));
    describe(ui, &response, title);
    let hover = crate::visual::hover(&response);
    ui.painter()
        .rect_filled(button, 8, c.hover.gamma_multiply(hover));
    // Keep one stable hit target and change the glyph at the midpoint.
    let progress =
        ui.ctx()
            .animate_bool_with_time_and_easing(response.id.with("mode"), cli, 0.16, |t| {
                t * t * (3. - 2. * t)
            });
    let offset = if progress < 0.5 {
        -progress
    } else {
        1. - progress
    };
    icon(
        ui.painter(),
        button.center() + vec2(0., offset * sp::CONTROL_GAP),
        if progress < 0.5 {
            "terminal"
        } else {
            "message-square"
        },
        18.,
        c.muted
            .lerp_to_gamma(c.ink, hover)
            .gamma_multiply(1. - offset.abs() * 1.6),
    );
    if response.on_hover_text(title).clicked() {
        app.toggle_view(id);
        ui.ctx().request_repaint();
    }
}

fn pane(ui: &mut Ui, app: &mut App, id: u64, area: Rect, reveal: f32, multi: bool, c: &Palette) {
    let Some(p) = app.state.panes.get(&id) else {
        return;
    };
    let (kind, host, title, cli) = (p.kind, p.host, app.workspace_ui.title(p), p.cli);
    let generic = p.title.trim().eq_ignore_ascii_case(p.kind.name());
    let online = app.online(host);
    let active = app.state.active == Some(id);
    let compact = area.width() <= 440.;
    let inset = pane_inset(area);
    let x = area.left() + inset + (window_controls(ui) + sp::HIT + sp::CONTROL_GAP) * reveal;
    let top = area.top();
    let mid = top + BAR / 2.;
    let mut body = area;
    body.min.y += BAR;
    let painter = ui.painter();
    let radius = if multi { sp::PANE_RADIUS as u8 } else { 0 };
    painter.rect_filled(area, radius, c.canvas);
    let emphasis = if multi {
        let emphasis = ui.ctx().animate_bool_with_time_and_easing(
            Id::new(("pane-emphasis", id)),
            active,
            ui.style().animation_time,
            |t| t * t * (3. - 2. * t),
        );
        let foreground = ui.input(|i| i.focused) && !app.workspace_ui.sidebar_open();
        let strength = emphasis * if foreground { 1. } else { 0.4 };
        let border = c.line.lerp_to_gamma(c.accent, 0.40 * strength);
        painter.rect_stroke(
            area,
            radius,
            (1. + 0.5 * strength, border),
            StrokeKind::Inside,
        );
        emphasis
    } else {
        1.
    };
    let title_color = c.muted.lerp_to_gamma(c.ink, emphasis);
    let context_color = if multi { title_color } else { c.muted };
    unfold(ui, app, area, reveal, c);
    let painter = ui.painter();
    let mut right = area.right() - inset;
    let stride = sp::HIT + sp::DETAIL_GAP;
    let can_switch = kind != Kind::Terminal && online;
    let zoomed = app.state.zoom == Some(id);
    // Always retain the pane menu and view toggle. In very narrow splits the
    // pane menu also offers zoom, split and close.
    let min_name = 2. * sp::CONTROL_GAP + sp::TREE_ICON + sp::DETAIL_GAP + sp::MENU_TRAILING;
    let slots = ((right - x - min_name - sp::CONTROL_GAP) / stride).floor() as usize;
    let required = usize::from(can_switch) + usize::from(app.workspace_ui.stacked);
    let show_split = online && slots > required;
    let show_zoom = (multi || zoomed) && slots > required + usize::from(show_split);
    let show_close = slots > required + usize::from(show_split) + usize::from(show_zoom);
    let mut next_button = || {
        let button = rect(right - sp::HIT, mid - sp::HIT / 2., sp::HIT, sp::HIT);
        right -= stride;
        button
    };
    let close = show_close
        && tool(
            ui,
            next_button(),
            "x",
            tr(app, "关闭窗格", "Close pane"),
            16.,
            c,
        )
        .clicked();
    if app.workspace_ui.stacked
        && tool(
            ui,
            next_button(),
            "list-tree",
            tr(app, "切换窗格", "Switch pane"),
            18.,
            c,
        )
        .clicked()
    {
        app.workspace_ui.picker = Some(picker::Picker::panes(id));
    }
    let zoom = show_zoom
        && if zoomed {
            tool(
                ui,
                next_button(),
                "shrink",
                tr(app, "还原窗格", "Restore pane"),
                16.,
                c,
            )
            .clicked()
        } else {
            tool(
                ui,
                next_button(),
                "expand",
                tr(app, "放大窗格", "Zoom pane"),
                16.,
                c,
            )
            .clicked()
        };
    if show_split {
        let anchor = next_button();
        app.workspace_ui.split_buttons.insert(id, anchor);
        if tool(
            ui,
            anchor,
            "columns-2",
            tr(app, "分屏", "Split pane"),
            18.,
            c,
        )
        .clicked()
        {
            popup::open(app, anchor, popup::Target::Split(id));
        }
    }
    if can_switch {
        view_button(ui, app, id, next_button(), cli, c);
    }
    let name = if kind == Kind::Terminal || generic {
        title.as_str()
    } else {
        kind.name()
    };
    let host_name = if host != 0 { host_label(app, host) } else { "" };
    let subtitle = compact && host != 0;
    let context = [
        host_name,
        if kind != Kind::Terminal && !generic {
            title.as_str()
        } else {
            ""
        },
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    let measure = |s: &str, size| {
        painter
            .layout_no_wrap(s.to_owned(), FontId::proportional(size), c.ink)
            .size()
            .x
    };
    let title_size = 14.;
    let text_width = measure(name, title_size).max(if subtitle {
        measure(host_name, 12.)
    } else {
        0.
    });
    let text_width = (text_width / sp::DETAIL_GAP).ceil() * sp::DETAIL_GAP;
    let padding = if compact {
        sp::CONTROL_GAP
    } else {
        sp::ROW_INSET
    };
    let fixed = 2. * padding + sp::TREE_ICON + 2. * sp::CONTROL_GAP + sp::MENU_TRAILING;
    let room = (right - x - sp::CONTROL_GAP).max(0.);
    let symbols_only = room < fixed + sp::GROUP_GAP;
    let cap = if !compact && !context.is_empty() {
        (room * 0.35).min(120.)
    } else {
        0.
    };
    let w = if symbols_only {
        min_name.min(room)
    } else {
        (fixed + text_width)
            .min((room - cap).max(fixed + sp::GROUP_GAP))
            .min(room)
    };
    let height = if subtitle && !symbols_only {
        44.
    } else {
        sp::ROW
    };
    let button = rect(x, mid - height / 2., w, height);
    if right > button.right() {
        drag_title(ui, rect(button.right(), top, right - button.right(), BAR));
    }
    let hint = [name, &context]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let response = hit(ui, button, "pane-options");
    describe(ui, &response, &hint);
    let hovered = crate::visual::hover(&response);
    let open = app
        .workspace_ui
        .menu
        .as_ref()
        .is_some_and(|menu| menu.target == popup::Target::Pane(id));
    let hot = if open { 1. } else { hovered };
    let pad = if symbols_only {
        sp::CONTROL_GAP
    } else {
        padding
    };
    let content = painter.with_clip_rect(button.intersect(ui.clip_rect()));
    agent(
        &content,
        button.left_center() + vec2(pad + sp::TREE_ICON / 2., 0.),
        kind.icon(),
        sp::TREE_ICON,
        active,
    );
    let start = button.left() + pad + sp::TREE_ICON + sp::CONTROL_GAP;
    let available = w - fixed;
    let mut clipped = symbols_only;
    if !symbols_only {
        clipped = draw_label(
            &content,
            rect(
                start,
                mid - if subtitle { 18. } else { 10. },
                available,
                20.,
            ),
            name,
            title_size,
            title_color,
        )
        .1;
        if subtitle {
            clipped |= draw_label(
                &content,
                rect(start, mid + 2., available, 16.),
                host_name,
                12.,
                context_color,
            )
            .1;
        }
    }
    icon(
        &content,
        button.right_center() - vec2(pad + sp::MENU_TRAILING / 2., 0.),
        if open { "chevron-up" } else { "chevron-down" },
        sp::MENU_TRAILING,
        c.muted.lerp_to_gamma(c.ink, hot),
    );
    let subtitle_left = button.right() + sp::DETAIL_GAP;
    let subtitle_width = right - subtitle_left - sp::CONTROL_GAP;
    if !context.is_empty() && !compact && subtitle_width >= sp::GROUP_GAP {
        let slot = rect(subtitle_left, mid - 10., subtitle_width, 20.);
        if draw_label(painter, slot, &context, 14., context_color).1 {
            ui.interact(
                slot,
                ui.make_persistent_id(("pane-subtitle", id)),
                Sense::hover(),
            )
            .on_hover_text(&context);
        }
    } else if !generic && kind != Kind::Terminal {
        clipped = true;
    }
    if response.clicked() {
        popup::open(app, button, popup::Target::Pane(id));
    } else if clipped {
        response.on_hover_text(hint);
    }
    if close {
        app.close(id);
        return;
    }
    if zoom {
        app.toggle_zoom(id);
    }
    // Handle the press before the PTY sees it. Alt + right click is reserved
    // for native terminal mouse reporting, including its matching release.
    let native = cli || kind == Kind::Terminal;
    if ui.is_enabled()
        && !app.workspace_ui.drawer
        && !app.workspace_ui.modal_open()
        && !egui::Popup::is_any_open(ui.ctx())
        && ui.rect_contains_pointer(area)
        && let Some(point) = ui.input(|i| {
            i.events.iter().find_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed: true,
                    modifiers,
                } if area.contains(*pos) && !(native && body.contains(*pos) && modifiers.alt) => {
                    Some(*pos)
                }
                _ => None,
            })
        })
    {
        app.workspace_ui.close_tree();
        if !app.blocked() {
            app.activate(id);
            popup::open(app, popup::Anchor::Pointer(point), popup::Target::Pane(id));
            ui.ctx().request_repaint();
        }
    }
    // A short click can press and release in one frame. Do not dismiss
    // the drawer just opened by this very click.
    if ui.is_enabled()
        && !app.workspace_ui.drawer
        && ui.rect_contains_pointer(area)
        && ui.input(|i| i.pointer.primary_pressed())
    {
        if !active {
            app.activate(id);
            ui.ctx().request_repaint();
        } else {
            mark_read(app, id);
        }
        app.workspace_ui.close_tree();
        if !native && online && app.focus == Some(id) {
            app.workspace_ui.focus_on_click = Some(id);
        }
    }
    let mut content = within(ui, body, "body");
    if online {
        crate::conversation::show(&mut content, app, id, multi);
    } else {
        icon(
            content.painter(),
            body.center() - vec2(0., 44.),
            "cloud-off",
            32.,
            c.muted,
        );
        let title = format!(
            "{} {}",
            host_label(app, host),
            tr(app, "已断开", "disconnected")
        );
        content.painter().text(
            body.center(),
            Align2::CENTER_CENTER,
            title,
            FontId::proportional(15.),
            c.ink,
        );
        if popup::button(
            &mut content,
            Rect::from_center_size(body.center() + vec2(0., 44.), vec2(128., 36.)),
            "reconnect",
            tr(app, "重新连接", "Reconnect"),
            true,
            c,
        ) {
            app.reconnect(host);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::State;

    #[test]
    fn repeated_titles_follow_creation_order_across_splits_and_hosts() {
        let mut state = State::default();
        let mut add = |host, created_ms, split| {
            let id = state.next_id();
            let pane = Pane {
                id,
                host,
                address: format!("t{id}"),
                created_ms,
                codex_thread: None,
                cwd: "/work".into(),
                title: "shell".into(),
                kind: Kind::Terminal,
                status: Status::Idle,
                cli: true,
                read: false,
                renamed: false,
                draft: String::new(),
                mirror: Default::default(),
                recipient: None,
                shell: true,
            };
            state.place(pane, None, split);
            id
        };
        let original = add(0, 10, None);
        let right = add(0, 20, Some((original, Axis::X)));
        let middle = add(0, 30, Some((original, Axis::X)));
        let remote = add(9, 15, None);
        assert_eq!(
            state.layout(original).unwrap().leaves(),
            vec![original, middle, right]
        );
        let mut ui = WorkspaceUi::default();
        ui.index_titles(&state);
        assert_eq!(ui.title(&state.panes[&original]), "shell #1");
        assert_eq!(ui.title(&state.panes[&right]), "shell #2");
        assert_eq!(ui.title(&state.panes[&middle]), "shell #3");
        assert_eq!(ui.title(&state.panes[&remote]), "shell");
        state.panes.get_mut(&middle).unwrap().cwd = "/other".into();
        ui.index_titles(&state);
        assert_eq!(ui.title(&state.panes[&middle]), "shell");
    }
}
