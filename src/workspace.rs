//! Workspace layout in logical pixels. The renderer owns transient UI state only.
mod dock;
mod motion;
mod picker;
mod popup;
mod removal;
mod selector;
mod sidebar;
mod title;

pub(crate) use sidebar::Columns as SidebarColumns;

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
    window_drag_region(ui, area, "window-drag");
}

fn window_drag_region(ui: &Ui, area: Rect, key: &'static str) {
    if cfg!(target_os = "macos") && area.is_positive() {
        let drag = ui.interact(area, ui.make_persistent_id(key), Sense::click_and_drag());
        if drag.double_clicked() {
            let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        } else if drag.drag_started_by(egui::PointerButton::Primary) {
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
    title_edit: Option<title::Edit>,
    scroll_to_tree: bool,
    folded_hosts: HashSet<u64>,
    folded_spaces: HashSet<u64>,
    expanded: HashSet<u64>,
    previous: Option<u64>,
    recent: Vec<u64>,
    duplicates: HashMap<u64, usize>,
    menu: Option<popup::Menu>,
    dialog: Option<popup::Dialog>,
    removal: Option<removal::Pending>,
    welcome: Option<popup::Dialog>,
    picker: Option<picker::Picker>,
    // Capture the whole pointer gesture, even after Escape cancels the
    // drag payload. The terminal must not see a release it never started.
    pub(crate) session_pointer: bool,
    #[cfg(target_os = "macos")]
    pub(crate) pane_drag_hovered: bool,
    grid: motion::Grid,
    tab_opacity: f32,
    pane_rects: Vec<(u64, Rect)>,
    pane_viewport: Option<Rect>,
    last_view: Option<(u64, egui::Vec2, egui::Vec2)>,
    focus_on_click: Option<u64>,
    // Selector pane -> highlighted project. Keyboard focus is independent.
    folder_cursors: HashMap<u64, u64>,
    pending_project: Option<u64>,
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
    pub(crate) fn layout_moving(&self) -> bool {
        self.grid.moving() || (self.rail_fraction > 0. && self.rail_fraction < 1.)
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
        self.picker = Some(picker::Picker::new(None, context));
    }
    pub fn tree_project(&self, state: &crate::app::State) -> Option<u64> {
        match self.tree {
            Some(sidebar::Row::Folder(id) | sidebar::Row::More(id, _)) => Some(id),
            Some(sidebar::Row::Session(id)) => state.project_of(id),
            _ => None,
        }
    }
    pub fn reveal_project(&mut self, host: u64, id: u64) {
        self.folded_hosts.remove(&host);
        self.folded_spaces.remove(&id);
        self.pending_project = Some(id);
    }
    pub fn select_reference(&mut self, id: u64, anchor: Pos2, at: Option<usize>) {
        self.close_tree();
        self.picker = Some(picker::Picker::references(id, anchor, at));
    }
    pub fn open_space(&mut self, host: u64, selector: Option<u64>) {
        self.close_tree();
        let after = selector.map_or(popup::AfterAdd::Project, popup::AfterAdd::Select);
        self.dialog = Some(popup::Dialog::adding(host, after));
    }
    pub fn create_for_chat(&mut self, host: u64, preferred: Option<Kind>) {
        self.close_tree();
        self.dialog = Some(popup::Dialog::adding(
            host,
            popup::AfterAdd::Chat(preferred),
        ));
    }
    pub fn focus_tree(&mut self) {
        self.tree = Some(sidebar::Row::Current);
        self.scroll_to_tree = true;
    }
    pub(crate) fn finish_removal(&mut self) {
        self.removal = None;
    }
    pub fn tree_focused(&self) -> bool {
        self.tree.is_some() && !self.modal_open()
    }
    pub fn modal_open(&self) -> bool {
        self.title_edit.is_some()
            || self.menu.is_some()
            || self.picker.is_some()
            || self.dialog.is_some()
            || self.removal.is_some()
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

// A new-chat title and its sidebar shortcut share the same icon box,
// label gap, typeface and optical baseline, even in narrow panes.
fn navigation_label(
    p: &Painter,
    area: Rect,
    glyph: &str,
    name: &str,
    color: Color32,
    icon_color: Color32,
) -> bool {
    let lead = sp::TREE_ICON + sp::ITEM_GAP;
    icon(
        p,
        area.left_center() + vec2(sp::TREE_ICON / 2., 0.),
        glyph,
        sp::TREE_ICON,
        icon_color,
    );
    let slot = Rect::from_min_max(area.min + vec2(lead, 0.), area.max);
    draw_label(p, slot, name, 14., color).1
}

fn hit(ui: &Ui, area: Rect, id: impl std::hash::Hash) -> Response {
    ui.interact(area, ui.make_persistent_id(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
}

fn add_project_button(ui: &Ui, app: &App, area: Rect, c: &Palette) -> Response {
    let response = hit(ui, area, "new-workspace");
    let title = tr(app, "添加项目", "Add project");
    describe(ui, &response, title);
    let hover = crate::visual::hover(&response);
    crate::visual::row_action(ui.painter(), area.center(), "plus", hover, 1., c);
    response.on_hover_text(title)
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
        Status::Waiting => Some(tr(app, "正在等待你操作", "Waiting for your input")),
        Status::Done if !p.read => Some(tr(app, "已完成", "Completed")),
        Status::Error if !p.read => Some(tr(app, "报错", "Error")),
        _ => None,
    }
}

fn status_tip(app: &App, id: u64) -> Option<String> {
    let label = status_label(app, id)?;
    let pane = app.state.panes.get(&id)?;
    let Some(prompt) = pane
        .waiting
        .as_ref()
        .filter(|_| pane.status == Status::Waiting && app.online(pane.host))
    else {
        return Some(label.to_owned());
    };
    let message = prompt.msg.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = message.to_ascii_lowercase();
    let kind = prompt.kind.as_deref().unwrap_or("");
    if text.contains("trust this folder")
        || text.contains("trust the contents of this directory")
        || kind == "trust"
    {
        return Some(
            tr(
                app,
                "等待你确认是否信任当前文件夹",
                "Waiting for you to confirm whether you trust this folder",
            )
            .into(),
        );
    }
    let reason = match kind {
        "permission" | "approval" => tr(app, "等待你授权", "Waiting for your approval"),
        "login" | "auth" => tr(app, "等待你完成登录", "Waiting for you to sign in"),
        "question" | "input" => tr(app, "等待你输入", "Waiting for your input"),
        "choice" | "select" => tr(app, "等待你选择", "Waiting for your selection"),
        _ => label,
    };
    if message.is_empty()
        || message == reason
        || matches!(
            text.as_str(),
            "blocked" | "waiting" | "waiting for input" | "waiting for user input" | "permission"
        )
    {
        return Some(reason.to_owned());
    }
    Some(format!("{reason}\n{message}"))
}

// The status dot and the menu share a hit target. Keep alerts visible
// even when the pointer or keyboard focus is on the menu button.
fn keep_status_visible(pane: &Pane) -> bool {
    pane.status == Status::Waiting || (pane.status == Status::Error && !pane.read)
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

fn slide(ctx: &Context, id: &'static str, open: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(Id::new(id), open, 0.22, |t| t * t * (3. - 2. * t))
}

fn sliding_sidebar(ui: &mut Ui, app: &mut App, area: Rect, fraction: f32, open: bool, c: &Palette) {
    let mut content = within(ui, area, "sliding-sidebar");
    if !open {
        content.disable();
    }
    content.multiply_opacity(fraction);
    sidebar::show(&mut content, app, area, c);
}

pub fn show(ui: &mut Ui, app: &mut App, offset: egui::Vec2) {
    app.workspace_ui.index_titles(&app.state);
    app.workspace_ui
        .folder_cursors
        .retain(|id, _| app.state.selectors.contains_key(id));
    if let Some(id) = app.state.active
        && app.workspace_ui.recent.last() != Some(&id)
    {
        app.workspace_ui.recent.retain(|old| {
            *old != id
                && (app.state.panes.contains_key(old)
                    || app.state.children.contains_key(old)
                    || app.state.selectors.contains_key(old))
        });
        app.workspace_ui.recent.push(id);
    }
    let c = palette(ui.ctx());
    let bounds = ui.available_rect_before_wrap();
    let rail = if bounds.width() <= 1160. {
        sp::RAIL_COMPACT
    } else {
        sp::RAIL
    };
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
    // Only the rail and pane contents slide. The toggle belongs to the window.
    let fraction = slide(ui.ctx(), "workspace-rail", permanent);
    app.workspace_ui.rail_fraction = fraction;
    let toggle = sidebar_toggle_rect(ui);
    let first_action = bounds.left() + sp::WINDOW_INSET + sp::TITLE_INSET;
    let leading = (toggle.right() + sp::CONTROL_GAP - first_action) * (1. - fraction);
    let stage = content_frame(bounds, rail, fraction).translate(offset);
    if fraction > 0. {
        let area = rect(
            bounds.left() - rail * (1. - fraction),
            bounds.top(),
            rail,
            bounds.height(),
        );
        sliding_sidebar(ui, app, area, fraction, permanent, &c);
    }
    if ui.input(|i| i.pointer.primary_pressed() || !i.focused) {
        app.workspace_ui.focus_on_click = None;
    }
    let workspace = &mut app.workspace_ui;
    workspace
        .grid
        .update(ui, layout.as_ref(), &workspace.pane_rects);
    workspace.pane_rects.clear();
    let page = workspace.grid.page;
    let empty = if layout.is_none() {
        app.state.current_project()
    } else {
        None
    };

    if app.workspace_ui.tree_focused()
        && permanent
        && ui.rect_contains_pointer(stage)
        && ui.input(|i| i.pointer.primary_pressed())
    {
        app.workspace_ui.close_tree();
    }
    let drawer = app.workspace_ui.drawer;
    let reveal = slide(ui.ctx(), "workspace-drawer", drawer);
    let drawer_area = rect(
        bounds.left() - sp::DRAWER_WIDTH * (1. - reveal),
        bounds.top(),
        sp::DRAWER_WIDTH,
        bounds.height(),
    );
    // The drawer covers the grid without resizing terminals or changing split ratios.
    let mut panel = within(ui, stage, "workspace-page");
    if reveal > 0. && (drawer || !permanent) {
        let mut clip = panel.clip_rect();
        clip.min.x = clip.left().max(drawer_area.right());
        panel.set_clip_rect(clip);
    }
    app.workspace_ui.tab_opacity =
        crate::visual::motion::content_opacity(&panel, "tab", (page, empty));
    if let Some(layout) = layout {
        app.workspace_ui.welcome = None;
        let multi = matches!(layout, Layout::Split { .. });
        let mut body = within(&mut panel, stage, "panes");
        // The split grid is sized against the viewport on both axes. Reserving
        // space here would make a vertical overflow trigger a horizontal one.
        let list_scroll = body.spacing().scroll;
        body.spacing_mut().scroll.floating_allocated_width = 0.;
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
                ui.spacing_mut().scroll = list_scroll;
                let area = Rect::from_min_size(ui.cursor().min, size);
                ui.allocate_rect(area, Sense::hover());
                split(ui, app, &layout, area, leading, multi, &c);
                if reveal_active
                    && size != stage.size()
                    && let Some(active) = app.state.active.filter(|id| layout.contains(*id))
                {
                    ui.scroll_to_rect(dock::preview(&layout, active, area), None);
                }
            });
    } else {
        pane_surface(&panel, stage, &c, Stroke::NONE);
        let drag_left = stage.left().max(toggle.right());
        drag_title(
            ui,
            rect(drag_left, stage.top(), stage.right() - drag_left, BAR),
        );
        panel.multiply_opacity(app.workspace_ui.tab_opacity);
        selector::empty(&mut panel, app, stage, &c);
    }
    if reveal > 0. {
        let area = drawer_area;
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
                    sidebar_toggle(ui, app, toggle, true, &c);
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
    // A modal drawer owns all pointer events. In every other state the same
    // control stays on the workspace layer, outside the scrolling pane grid.
    if !drawer || reveal == 0. {
        sidebar_toggle(ui, app, toggle, permanent, &c);
    }
    title::finish(ui, app);
    dock::show(ui, app, bounds, stage, rail, &c);
    if !ui.input(|i| i.pointer.primary_down() && i.focused) {
        app.workspace_ui.session_pointer = false;
    }
    removal::show(ui.ctx(), app);
    popup::show(ui, app, bounds, rail, &c);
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

// The shell supplies one outer inset. An open rail already includes its own
// trailing margin, so its selected rows have equal space on the left and right.
pub(crate) fn content_frame(bounds: Rect, rail: f32, fraction: f32) -> Rect {
    let mut frame = bounds.shrink(sp::WINDOW_INSET);
    frame.min.x += (rail - sp::WINDOW_INSET) * fraction;
    frame
}

// Keep the full title strip for dragging. Only compensate if AppKit could
// not place its buttons at the design center (e.g. at high interface zoom).
fn title_row(_ui: &Ui, mut area: Rect) -> Rect {
    area.set_height(BAR);
    #[cfg(target_os = "macos")]
    if (area.top() - _ui.ctx().content_rect().top() - sp::WINDOW_INSET).abs() < 0.5
        && let Some(center) = crate::macos::controls(_ui.ctx()).center_y
    {
        area.set_height((2. * (center - sp::WINDOW_INSET)).clamp(sp::TITLE_HIT, BAR));
    }
    area
}

fn sidebar_toggle_rect(ui: &Ui) -> Rect {
    let bounds = ui.ctx().content_rect();
    let row = title_row(ui, bounds.shrink(sp::WINDOW_INSET));
    let native = window_controls(ui);
    let left = if native > 0. {
        bounds.left() + native + sp::TITLE_CLUSTER_GAP
    } else {
        row.left() + sp::TITLE_INSET
    };
    rect(
        left,
        row.center().y - sp::TITLE_HIT / 2.,
        sp::TITLE_HIT,
        sp::TITLE_HIT,
    )
}

fn sidebar_toggle(ui: &Ui, app: &mut App, button: Rect, open: bool, c: &Palette) {
    let hint = if open {
        tr(app, "收起侧栏", "Hide sidebar")
    } else {
        tr(app, "展开侧栏", "Show sidebar")
    };
    if tool(ui, button, "sidebar", hint, 18., c).clicked() {
        if app.workspace_ui.drawer {
            app.workspace_ui.close_tree();
        } else {
            app.workspace_ui.toggle_rail(&mut app.state.collapsed);
        }
        if open {
            app.focus = app.state.auto_focus_target();
        }
        ui.ctx().request_repaint();
    }
}

fn pane_contains_pointer(ui: &Ui, area: Rect) -> bool {
    ui.rect_contains_pointer(area) && !ui.rect_contains_pointer(sidebar_toggle_rect(ui))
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
    let min = minimum(a, axis);
    let max = (length - minimum(b, axis)).max(min);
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
    Division {
        first,
        second,
        min,
        max,
        cut,
        span,
    }
}

fn split(
    ui: &mut Ui,
    app: &mut App,
    node: &Layout,
    area: Rect,
    leading: f32,
    multi: bool,
    c: &Palette,
) -> Rect {
    match node {
        Layout::Pane(id) => {
            let motion::PaneFrame {
                area,
                visible,
                opacity,
            } = app.workspace_ui.grid.pane(ui, *id, area);
            app.workspace_ui.pane_rects.push((*id, visible));
            let mut child = within(ui, area, ("pane", id));
            child.shrink_clip_rect(visible);
            child.multiply_opacity(opacity);
            if app.state.children.contains_key(id) {
                child_pane(&mut child, app, *id, area, leading, c);
            } else if app.state.selectors.contains_key(id) {
                selector::show(&mut child, app, *id, area, leading, multi, c);
            } else {
                pane(&mut child, app, *id, area, leading, multi, c);
            }
            visible
        }
        Layout::Split {
            id,
            axis,
            ratio,
            a,
            b,
        } => {
            let x = *axis == Axis::X;
            let Division {
                first,
                second,
                min,
                max,
                cut,
                span,
            } = divide(area, *axis, *ratio, a, b);
            let first = split(ui, app, a, first, leading, multi, c);
            let second = split(ui, app, b, second, 0., multi, c);
            let visible = first.union(second);
            let handle = if x {
                rect(first.right(), visible.top(), GAP, visible.height())
            } else {
                rect(visible.left(), first.bottom(), visible.width(), GAP)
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
                        app.state.equalize_split(*id);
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
                        app.set_ratio(*id, ((cut + step).clamp(min, max) + GAP) / span);
                    }
                }
            }
            // Fade the divider independently of its hit area and pointer tracking.
            let adjusting = app.workspace_ui.resize == Some(*id) || drag.dragged();
            let highlighted = adjusting || drag.hovered();
            let (reveal, emphasis) = if crate::visual::motion::enabled(ui) {
                (
                    crate::visual::fade(ui.ctx(), drag.id, highlighted),
                    crate::visual::fade(ui.ctx(), drag.id.with("adjusting"), adjusting),
                )
            } else {
                (f32::from(highlighted), f32::from(adjusting))
            };
            if reveal > 0. {
                let line = handle.shrink2(if x { vec2(3., 8.) } else { vec2(8., 3.) });
                let opacity = reveal * (0.6 + 0.3 * emphasis);
                ui.painter()
                    .rect_filled(line, 1, c.accent.gamma_multiply(opacity));
            }
            if drag.double_clicked() {
                app.state.equalize_split(*id);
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
            visible
        }
    }
}

fn title_action(row: Rect, right: f32) -> Rect {
    rect(
        right - sp::TITLE_HIT,
        row.center().y - sp::TITLE_HIT / 2.,
        sp::TITLE_HIT,
        sp::TITLE_HIT,
    )
}

// The underlying split stays intact while App::layout shows only the zoomed pane.
fn zoom_action(app: &App, id: u64) -> Option<(&'static str, &'static str)> {
    if !app.state.is_split(id) {
        return None;
    }
    Some(if app.state.zoom == Some(id) {
        ("shrink", tr(app, "还原窗格", "Restore pane"))
    } else {
        ("expand", tr(app, "放大窗格", "Zoom pane"))
    })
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

// Round the exposed surface, not the hidden edge behind a drawer or scroll viewport.
fn pane_surface(ui: &Ui, area: Rect, c: &Palette, border: Stroke) {
    let visible = area.intersect(ui.clip_rect());
    if visible.is_positive() {
        ui.painter().rect(
            visible,
            sp::PANE_RADIUS,
            c.canvas,
            border,
            StrokeKind::Inside,
        );
    }
}

fn child_pane(ui: &mut Ui, app: &mut App, id: u64, area: Rect, leading: f32, c: &Palette) {
    let child = &app.state.children[&id];
    let parent = child.parent;
    let Some(source) = app.state.panes.get(&parent) else {
        return;
    };
    pane_surface(ui, area, c, Stroke::NONE);
    let row = title_row(ui, area);
    let left = area.left() + sp::TITLE_INSET + leading;
    let back = title_action(row, left + sp::TITLE_HIT);
    let close = title_action(row, area.right() - sp::TITLE_INSET);
    let hint = format!(
        "{} · {}",
        tr(app, "返回父对话", "Back to parent"),
        app.workspace_ui.title(source)
    );
    if tool(ui, back, "arrow-left", &hint, sp::MESSAGE_ICON, c).clicked() {
        app.activate(parent);
        ui.ctx().request_discard("return to parent");
        return;
    }
    if tool(
        ui,
        close,
        "x",
        tr(app, "关闭会话窗口", "Close session window"),
        sp::MESSAGE_ICON,
        c,
    )
    .clicked()
    {
        app.close(id);
        ui.ctx().request_discard("child closed");
        return;
    }
    let glyph = back.right_center() + vec2(sp::TITLE_ACTION_GAP + sp::TITLE_ICON / 2., 0.);
    icon(ui.painter(), glyph, "bot", sp::TITLE_ICON, c.muted);
    let (status, color) = child.state.presentation(&app.state.settings, c);
    let status = ui.painter().text(
        close.left_center() - vec2(sp::CONTROL_GAP, 0.),
        Align2::RIGHT_CENTER,
        status,
        FontId::proportional(12.),
        color,
    );
    let label = Rect::from_min_max(
        pos2(glyph.x + sp::TITLE_ICON / 2. + sp::CONTROL_GAP, row.top()),
        pos2(status.left() - sp::ITEM_GAP, row.bottom()),
    );
    if label.is_positive() {
        let (_, clipped) = draw_label(ui.painter(), label, &child.name, 14., c.ink);
        if clipped {
            ui.interact(label, Id::new(("child-title", id)), Sense::hover())
                .on_hover_text(&child.name);
        }
        drag_title(ui, label);
    }
    let mut body = area;
    body.min.y += BAR;
    let mut content = within(ui, body, ("subagent-window", id));
    content.shrink_clip_rect(body);
    crate::conversation::show_child(&mut content, app, id);
}

fn pane(ui: &mut Ui, app: &mut App, id: u64, area: Rect, leading: f32, multi: bool, c: &Palette) {
    let Some(p) = app.state.panes.get(&id) else {
        return;
    };
    let (kind, host, cli) = (p.kind, p.host, p.cli);
    let online = app.online(host);
    let active = app.state.active == Some(id);
    let x = area.left() + sp::TITLE_INSET + leading;
    let row = title_row(ui, area);
    let mut body = area;
    body.min.y += BAR;
    let (emphasis, stroke) = if multi {
        let emphasis = ui.ctx().animate_bool_with_time_and_easing(
            Id::new(("pane-emphasis", id)),
            active,
            ui.style().animation_time,
            |t| t * t * (3. - 2. * t),
        );
        let foreground = ui.input(|i| i.focused) && !app.workspace_ui.sidebar_open();
        let strength = emphasis * if foreground { 1. } else { 0.4 };
        let border = c.line.lerp_to_gamma(c.accent, 0.40 * strength);
        (emphasis, Stroke::new(1. + 0.5 * strength, border))
    } else {
        (1., Stroke::NONE)
    };
    pane_surface(ui, area, c, stroke);
    let mut right = area.right() - sp::TITLE_INSET;
    let stride = sp::TITLE_HIT + sp::TITLE_ACTION_GAP;
    // Keep close accessible even in the smallest split. The sidebar and
    // right-click menu still provide any controls that do not fit here.
    let slots = ((right - x - sp::TITLE_HIT - sp::CONTROL_GAP) / stride).floor() as usize;
    let show_close = slots > 0;
    let required = usize::from(show_close) + usize::from(app.workspace_ui.stacked);
    let can_switch = kind != Kind::Terminal && online && slots > required;
    let required = required + usize::from(can_switch);
    let zoom = zoom_action(app, id).filter(|_| !app.workspace_ui.stacked && slots > required);
    let show_split = online && slots >= required + usize::from(zoom.is_some()) + 2;
    let mut next_button = || {
        let button = title_action(row, right);
        right -= stride;
        button
    };
    let close = show_close
        && tool(
            ui,
            next_button(),
            "x",
            tr(app, "关闭会话窗口", "Close session window"),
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
    let zoom =
        zoom.is_some_and(|(glyph, hint)| tool(ui, next_button(), glyph, hint, 16., c).clicked());
    if show_split {
        for (axis, glyph, text) in [
            (Axis::Y, "rows", tr(app, "向下分屏", "Split down")),
            (Axis::X, "columns-2", tr(app, "向右分屏", "Split right")),
        ] {
            if tool(ui, next_button(), glyph, text, 18., c).clicked() {
                app.split(id, axis);
                ui.ctx().request_repaint();
            }
        }
    }
    if can_switch {
        view_button(ui, app, id, next_button(), cli, c);
    }
    let slot = Rect::from_min_max(
        pos2(x, row.top()),
        pos2(right - sp::CONTROL_GAP, row.bottom()),
    );
    title::show(ui, app, id, slot, emphasis, c);
    if close {
        app.close(id);
        if !app.state.in_sidebar(id) || app.state.closed.contains(&id) {
            ui.ctx().request_discard("pane closed");
            return;
        }
    }
    if zoom {
        app.toggle_zoom(id);
        ui.ctx().request_repaint();
    }
    // Handle the press before the PTY sees it. Alt + right click is reserved
    // for native terminal mouse reporting, including its matching release.
    let native = cli || kind == Kind::Terminal;
    if ui.is_enabled()
        && !app.workspace_ui.drawer
        && !app.workspace_ui.session_pointer
        && !app.workspace_ui.modal_open()
        && !egui::Popup::is_any_open(ui.ctx())
        && pane_contains_pointer(ui, area)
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
    // Window controls must not activate a pane or mark a session as read.
    if ui.is_enabled()
        && !app.workspace_ui.drawer
        && pane_contains_pointer(ui, area)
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
    let view = if app.state.panes[&id].cli || kind == Kind::Terminal {
        motion::View::Terminal
    } else {
        motion::View::Chat
    };
    view.enter(ui, app.workspace_ui.tab_opacity);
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
        if app.service_offline() {
            content.painter().text(
                body.center(),
                Align2::CENTER_CENTER,
                tr(
                    app,
                    "等待本机终端服务恢复",
                    "Waiting for the local terminal service",
                ),
                FontId::proportional(14.),
                c.muted,
            );
            return;
        }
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
        let reconnect =
            crate::dialog::Button::primary(tr(app, "重新连接", "Reconnect")).icon("rotate-ccw");
        let area = Rect::from_center_size(
            body.center() + vec2(0., 44.),
            vec2(reconnect.width(&content), sp::ROW),
        );
        if reconnect.at(&content, area, "reconnect").clicked() {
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
                launch_id: None,
                created_ms,
                codex_thread: None,
                cwd: "/work".into(),
                title: "shell".into(),
                kind: Kind::Terminal,
                status: Status::Idle,
                waiting: None,
                cli: true,
                read: false,
                renamed: false,
                draft: String::new(),
                mirror: Default::default(),
                references: Vec::new(),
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
