//! Workspace layout in logical pixels. The renderer owns transient UI state only.
mod dock;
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

const GAP: f32 = sp::CONTROL_GAP;
const BAR: f32 = sp::BAR;
const ROW: f32 = sp::ROW;
const KINDS: [Kind; 4] = [Kind::Codex, Kind::Claude, Kind::Pi, Kind::Terminal];

// Only the top-left corner overlaps native window controls in full-size mode.
pub(crate) fn window_controls(ui: &Ui) -> f32 {
    if cfg!(target_os = "macos") && !ui.input(|i| i.viewport().fullscreen.unwrap_or(false)) {
        76.
    } else {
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
    resize: Option<u64>,
}

impl WorkspaceUi {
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
    response.on_hover_text(hint)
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

fn minimum(node: &Layout, axis: Axis, preferred: bool) -> f32 {
    match node {
        Layout::Pane(_) => match axis {
            Axis::X if preferred => 384.,
            Axis::X => 288.,
            Axis::Y => 272.,
        },
        Layout::Split {
            axis: split, a, b, ..
        } => {
            let x = minimum(a, axis, preferred);
            let y = minimum(b, axis, preferred);
            if *split == axis {
                x + GAP + y
            } else {
                x.max(y)
            }
        }
    }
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
    // Present one pane when the full grid cannot fit. Leave the layout tree
    // and its split ratios untouched so expanding the window restores them.
    app.workspace_ui.stacked = layout.as_ref().is_some_and(|l| needs_stack(l, bounds));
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
    let narrow = app.workspace_ui.stacked || needs_drawer(layout.as_ref(), bounds, rail);
    let permanent = !narrow && !app.state.collapsed;
    app.workspace_ui.narrow = narrow;
    if permanent {
        app.workspace_ui.drawer = false;
    }
    if app.workspace_ui.tree_focused() && !permanent {
        app.workspace_ui.drawer = true;
    }
    let mut stage = bounds;
    if permanent {
        stage.min.x = bounds.left() + rail;
        sidebar::show(
            ui,
            app,
            rect(bounds.left(), bounds.top(), rail, stage.height()),
            &c,
        );
    }
    app.workspace_ui.pane_rects.clear();
    if app.workspace_ui.tree_focused()
        && permanent
        && ui.rect_contains_pointer(stage)
        && ui.input(|i| i.pointer.primary_pressed())
    {
        app.workspace_ui.close_tree();
    }
    if let Some(layout) = layout {
        app.workspace_ui.welcome = None;
        let mut body = within(ui, stage, "panes");
        let w = minimum(&layout, Axis::X, false).max(stage.width());
        let h = minimum(&layout, Axis::Y, false).max(stage.height());
        ScrollArea::both()
            .id_salt("workspace-panes")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .scroll_source(egui::scroll_area::ScrollSource {
                drag: false,
                ..Default::default()
            })
            .show(&mut body, |ui| {
                let area = Rect::from_min_size(ui.cursor().min, vec2(w, h));
                ui.allocate_rect(area, Sense::hover());
                split(
                    ui,
                    app,
                    &layout,
                    area,
                    !permanent,
                    matches!(layout, Layout::Split { .. }),
                    &c,
                );
            });
    } else {
        ui.painter().rect_filled(stage, 0, c.canvas);
        let drag_left = stage.left()
            + if permanent {
                0.
            } else {
                window_controls(ui) + 56.
            };
        drag_title(
            ui,
            rect(drag_left, stage.top(), stage.right() - drag_left, BAR),
        );
        if !permanent {
            unfold(ui, app, stage, &c);
        }
        popup::welcome(ui, app, stage, &c);
    }
    if app.workspace_ui.drawer {
        let area = rect(bounds.left(), bounds.top(), 320., bounds.height());
        let modal = egui::Modal::new(Id::new("tree-drawer"))
            .area(
                egui::Area::new(Id::new("tree-drawer"))
                    .fixed_pos(area.min)
                    .movable(false)
                    .order(egui::Order::Foreground),
            )
            .frame(Frame::NONE.fill(c.panel))
            .backdrop_color(Color32::from_black_alpha(40))
            .show(ui.ctx(), |ui| {
                ui.set_min_size(area.size());
                sidebar::show(ui, app, area, &c);
            });
        if modal.should_close() {
            app.workspace_ui.close_tree();
            app.focus = app.state.active;
        }
    }
    dock::show(ui, app, bounds, stage, rail, &c);
    popup::show(ui.ctx(), app, &c);
    picker::show(ui.ctx(), app, &c);
}

fn unfold(ui: &Ui, app: &mut App, area: Rect, c: &Palette) {
    let inset = window_controls(ui) + if area.width() <= 440. { 8. } else { 16. };
    if tool(
        ui,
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
    }
}

fn needs_stack(layout: &Layout, bounds: Rect) -> bool {
    matches!(layout, Layout::Split { .. })
        && (bounds.width() <= 760.
            || minimum(layout, Axis::X, false) > bounds.width() - 2. * GAP
            || minimum(layout, Axis::Y, false) > bounds.height() - 2. * GAP)
}

fn needs_drawer(layout: Option<&Layout>, bounds: Rect, rail: f32) -> bool {
    bounds.width() <= 960.
        || layout.is_some_and(|l| minimum(l, Axis::X, true) + rail + GAP > bounds.width())
}

// Rendering and the drag preview must agree on minimum sizes and dividers.
struct Division {
    first: Rect,
    second: Rect,
    min: f32,
    max: f32,
    cut: f32,
    span: f32,
}

fn divide(area: Rect, axis: Axis, ratio: f32, a: &Layout, b: &Layout) -> Division {
    let x = axis == Axis::X;
    let length = if x { area.width() } else { area.height() } - GAP;
    let min = minimum(a, axis, false);
    let max = (length - minimum(b, axis, false)).max(min);
    let span = length + 2. * GAP;
    let cut = (span * ratio - GAP).round().clamp(min, max);
    let mut first = area;
    let mut second = area;
    if x {
        first.max.x = area.left() + cut;
        second.min.x = first.right() + GAP;
    } else {
        first.max.y = area.top() + cut;
        second.min.y = first.bottom() + GAP;
    }
    Division { first, second, min, max, cut, span }
}

fn split(
    ui: &mut Ui,
    app: &mut App,
    node: &Layout,
    area: Rect,
    unfold: bool,
    multi: bool,
    c: &Palette,
) {
    match node {
        Layout::Pane(id) => {
            app.workspace_ui.pane_rects.push((*id, area));
            let mut child = within(ui, area, ("pane", id));
            pane(&mut child, app, *id, area, unfold, multi, c);
        }
        Layout::Split {
            id,
            axis,
            ratio,
            a,
            b,
        } => {
            let x = *axis == Axis::X;
            let Division { first, second, min, max, cut, span } =
                divide(area, *axis, *ratio, a, b);
            split(ui, app, a, first, unfold, multi, c);
            split(ui, app, b, second, false, multi, c);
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
                        app.set_ratio(*id, 0.5);
                    }
                    if matches!(key, Key::Enter | Key::Escape) {
                        app.workspace_ui.resize = None;
                        app.focus = app.state.active;
                    } else {
                        let step = if matches!(key, Key::ArrowLeft | Key::ArrowUp) {
                            -16.
                        } else {
                            16.
                        };
                        app.set_ratio(*id, ((cut + step).clamp(min, max) + GAP) / span);
                    }
                }
            }
            if resizing || drag.hovered() || drag.dragged() {
                let line = handle.shrink2(if x { vec2(3., 8.) } else { vec2(8., 3.) });
                ui.painter()
                    .rect_filled(line, 1, c.accent.gamma_multiply(0.6));
            }
            if drag.double_clicked() {
                app.set_ratio(*id, 0.5);
            } else if drag.dragged()
                && let Some(pos) = drag.interact_pointer_pos()
            {
                let d = if x {
                    pos.x - area.left()
                } else {
                    pos.y - area.top()
                };
                app.set_ratio(*id, ((d - GAP / 2.).clamp(min, max) + GAP) / span);
            }
        }
    }
}

fn pane(ui: &mut Ui, app: &mut App, id: u64, area: Rect, hidden: bool, multi: bool, c: &Palette) {
    let Some(p) = app.state.panes.get(&id) else {
        return;
    };
    let (kind, host, title, cli) = (p.kind, p.host, app.workspace_ui.title(p), p.cli);
    let generic = p.title.trim().eq_ignore_ascii_case(p.kind.name());
    let online = app.online(host);
    let active = app.state.active == Some(id);
    let compact = area.width() <= 440.;
    let controls = if hidden { window_controls(ui) } else { 0. };
    let left = area.left() + controls + if compact { 8. } else { 16. };
    let top = area.top();
    let mid = top + BAR / 2.;
    let mut body = area;
    body.min.y += BAR;
    let painter = ui.painter();
    painter.rect_filled(area, 0, c.canvas);
    let focused = active && multi;
    let line = if focused {
        c.accent.gamma_multiply(0.6)
    } else {
        c.line
    };
    let thickness = if focused { 2. } else { 1. };
    painter.rect_filled(
        rect(area.left(), body.top() - thickness, area.width(), thickness),
        0,
        line,
    );
    if hidden {
        unfold(ui, app, area, c);
    }
    let mut right = area.right() - if compact { 8. } else { 16. };
    let mut action = |glyph: &str, hint: &str, size: f32| {
        let button = rect(right - sp::HIT, mid - sp::HIT / 2., sp::HIT, sp::HIT);
        right -= if compact { 32. } else { 36. };
        (button, tool(ui, button, glyph, hint, size, c).clicked())
    };
    // In a narrow split, Close is also available from the pane menu.
    let close =
        area.width() - controls >= 276. && action("x", tr(app, "关闭窗格", "Close pane"), 16.).1;
    let zoomed = app.state.zoom == Some(id);
    if app.workspace_ui.stacked && action("list-tree", tr(app, "切换窗格", "Switch pane"), 18.).1
    {
        app.workspace_ui.picker = Some(picker::Picker::panes(id));
    }
    let zoom = (multi || zoomed)
        && if zoomed {
            action("shrink", tr(app, "还原窗格", "Restore pane"), 16.).1
        } else {
            action("expand", tr(app, "放大窗格", "Zoom pane"), 16.).1
        };
    if online {
        let (anchor, clicked) = action("columns-2", tr(app, "分屏", "Split pane"), 18.);
        if clicked {
            popup::open(app, anchor, popup::Target::Split(id));
        }
    }
    let x = left + if hidden { 40. } else { 0. };
    if kind != Kind::Terminal && online {
        let room = right - x - 56. - 2. * sp::CONTROL_GAP;
        if room >= 2. * sp::ROW {
            let full = if app.state.settings.zh() { 72. } else { 88. };
            let labels = area.width() >= 540. && room >= 2. * full;
            let width = if labels { full } else { sp::ROW };
            right -= 2. * (width + sp::CONTROL_GAP);
            let rail = rect(right + sp::CONTROL_GAP, mid - sp::ROW / 2., 2. * width, sp::ROW);
            let inner = rail.shrink(sp::DETAIL_GAP);
            let step = inner.width() / 2.;
            let progress = ui.ctx().animate_bool_with_time_and_easing(
                Id::new(("pane-view-slide", id)), cli, 0.19, |t| t * t * (3. - 2. * t)
            );
            painter.rect_filled(rail, sp::ROW / 2., c.panel);
            let thumb = rect(inner.left() + step * progress, inner.top(), step, inner.height());
            painter.rect(thumb, inner.height() / 2., c.surface, (1., c.line), StrokeKind::Inside);
            for (terminal, glyph, title) in [
                (false, "message-square", tr(app, "对话", "Chat")),
                (true, "terminal", tr(app, "终端", "Terminal")),
            ] {
                let offset = if terminal { 1. } else { 0. };
                let tab = rect(rail.left() + width * offset, rail.top(), width, rail.height());
                let center = inner.left_center() + vec2(step * (offset + 0.5), 0.);
                let r = hit(ui, tab, ("pane-view", id, terminal));
                r.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, ui.is_enabled(), cli == terminal, title));
                let weight = 1. - (progress - offset).abs();
                let color = c.muted.lerp_to_gamma(c.ink, weight.max(crate::visual::hover(&r) * 0.7));
                if labels {
                    let text = painter.layout_no_wrap(title.to_owned(), FontId::proportional(13.), color);
                    let start = center - vec2((text.size().x + 16. + sp::DETAIL_GAP) * 0.5, 0.);
                    icon(painter, start + vec2(8., 0.), glyph, 16., color);
                    painter.galley(start + vec2(16. + sp::DETAIL_GAP, -text.size().y * 0.5), text, color);
                } else {
                    icon(painter, center, glyph, 16., color);
                }
                if r.clicked() && cli != terminal {
                    app.toggle_view(id);
                    ui.ctx().request_repaint();
                }
            }
        } else {
            let (glyph, hint) = if cli {
                ("message-square", tr(app, "切换为对话", "Show chat"))
            } else {
                ("terminal", tr(app, "切换为终端", "Show terminal"))
            };
            let button = rect(right - sp::HIT, mid - sp::HIT / 2., sp::HIT, sp::HIT);
            right -= sp::HIT;
            if tool(ui, button, glyph, hint, 18., c).clicked() {
                app.toggle_view(id);
            }
        }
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
    let title_size = if cfg!(target_os = "macos") && name.is_ascii() {
        15.
    } else {
        14.
    };
    let text_width = measure(name, title_size)
        .max(if subtitle {
            measure(host_name, 12.)
        } else {
            0.
        })
        .ceil();
    let cap = if !compact && host != 0 { 100. } else { 0. };
    let w = (text_width + sp::TREE_ICON + sp::MENU_TRAILING + 4. * sp::CONTROL_GAP)
        .min((right - x - cap).max(56.));
    let height = if subtitle { 44. } else { 36. };
    let button = rect(x, mid - height / 2., w, height);
    drag_title(ui, rect(button.right(), top, right - button.right(), BAR));
    let hint = [name, &context]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let response = hit(ui, button, "pane-options");
    describe(ui, &response, &hint);
    painter.rect_filled(button, 8, crate::visual::tint(&response, c.hover));
    agent(painter, pos2(x + 18., mid), kind.icon(), 20., active);
    let start = x + sp::CONTROL_GAP + sp::TREE_ICON + sp::CONTROL_GAP;
    let available = button.right() - start - sp::MENU_TRAILING - 2. * sp::CONTROL_GAP;
    let (_, mut clipped) = draw_label(
        painter,
        rect(
            start,
            mid - if subtitle { 18. } else { 10. },
            available,
            20.,
        ),
        name,
        title_size,
        c.ink,
    );
    if subtitle {
        clipped |= draw_label(
            painter,
            rect(start, mid + 1., available, 16.),
            host_name,
            12.,
            c.muted,
        ).1;
    }
    icon(
        painter,
        pos2(
            button.right() - sp::CONTROL_GAP - sp::MENU_TRAILING / 2.,
            mid,
        ),
        "chevron-down",
        sp::MENU_TRAILING,
        c.muted,
    );
    if !compact && !context.is_empty() && right - button.right() > 36. {
        let x = button.right() + 4.;
        painter.rect_filled(rect(x, mid - 10., 1., 20.), 0, c.line);
        let slot = rect(x + sp::ITEM_GAP, mid - 10., right - x - sp::GROUP_GAP, 20.);
        if draw_label(painter, slot, &context, 13., c.muted).1 {
            ui.interact(slot, ui.make_persistent_id(("pane-subtitle", id)), Sense::hover()).on_hover_text(&context);
        }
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
    if ui.is_enabled()
        && ui.rect_contains_pointer(area)
        && ui.input(|i| i.pointer.primary_pressed())
    {
        if !active {
            app.activate(id);
        } else {
            mark_read(app, id);
        }
        app.workspace_ui.close_tree();
    }
    let mut content = within(ui, body, "body");
    if online {
        crate::conversation::show(&mut content, app, id);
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
