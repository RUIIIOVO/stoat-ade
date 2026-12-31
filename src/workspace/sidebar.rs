use super::*;
use popup::{Target, open};

#[derive(Clone, Copy, Hash, Eq, PartialEq)]
pub(super) enum Row {
    Current,
    Host(u64),
    Folder(u64),
    Session(u64),
    More(u64, usize),
    NewWorkspace,
}

fn toggle(set: &mut HashSet<u64>, id: u64) {
    if !set.remove(&id) {
        set.insert(id);
    }
}

struct Line {
    row: Row,
    gap: f32,
    height: f32,
    opacity: f32,
    navigable: bool,
    folder_progress: f32,
}

impl Line {
    fn new(row: Row, gap: f32) -> Self {
        Self {
            row,
            gap,
            height: ROW,
            opacity: 1.,
            navigable: true,
            folder_progress: 0.,
        }
    }
}

// Reveal a subtree as one clipped block. Text keeps its natural line height,
// while the next folder moves with the edge of the block.
fn reveal(lines: &mut [Line], fraction: f32, open: bool) {
    if fraction == 1. && open {
        return;
    }
    let mut remaining = lines.iter().map(|l| l.gap + l.height).sum::<f32>() * fraction;
    for line in lines {
        line.gap = line.gap.min(remaining);
        remaining -= line.gap;
        line.height = line.height.min(remaining);
        remaining -= line.height;
        line.opacity *= fraction;
        line.navigable &= open;
    }
}

fn rows(ui: &Ui, app: &App) -> Vec<Line> {
    let animate = crate::visual::motion::enabled(ui);
    let nav = &app.workspace_ui;
    let hosts = &app.state.settings.hosts;
    let show_hosts = app.show_host_names();
    let expand = |row: Row, open: bool| {
        if !animate {
            return if open { 1. } else { 0. };
        }
        ui.ctx().animate_bool_with_time_and_easing(
            Id::new(("sidebar-fold", row)),
            open,
            0.19,
            |t| t * t * (3. - 2. * t),
        )
    };
    let mut out = Vec::new();
    for (n, host) in hosts.iter().enumerate() {
        let host_open = !show_hosts || !nav.folded_hosts.contains(&host.id);
        if show_hosts {
            out.push(Line::new(
                Row::Host(host.id),
                if n == 0 { 0. } else { sp::RAIL_HOST_GAP },
            ));
        }
        let host_progress = expand(Row::Host(host.id), host_open);
        if !host_open && host_progress == 0. {
            continue;
        }
        let host_start = out.len();
        for (index, space) in app
            .state
            .projects()
            .filter(|s| s.host == host.id)
            .enumerate()
        {
            let folder = Row::Folder(space.id);
            let mut line = Line::new(
                folder,
                if index > 0 {
                    sp::RAIL_PROJECT_GAP
                } else if show_hosts {
                    sp::RAIL_ROW_GAP
                } else {
                    0.
                },
            );
            let open = !nav.folded_spaces.contains(&space.id);
            let progress = expand(folder, open);
            line.folder_progress = progress;
            out.push(line);
            if !open && progress == 0. {
                continue;
            }
            let start = out.len();
            let ids: Vec<_> = space
                .tabs
                .iter()
                .flat_map(Layout::leaves)
                .filter(|&id| app.state.in_sidebar(id) && !app.state.children.contains_key(&id))
                .collect();
            let count = ids.len();
            if count > 6 {
                let more = Row::More(space.id, count - 5);
                let all = nav.expanded.contains(&space.id);
                let extra = expand(more, all);
                let pinned = app
                    .state
                    .active
                    .map(|id| app.state.children.get(&id).map_or(id, |c| c.parent))
                    .filter(|id| ids[5..].contains(id))
                    .unwrap_or(ids[4]);
                for (i, id) in ids.into_iter().enumerate() {
                    let mut line = Line::new(Row::Session(id), sp::RAIL_ROW_GAP);
                    if i >= 4 && id != pinned {
                        if !all && extra == 0. {
                            continue;
                        }
                        line.gap *= extra;
                        line.height *= extra;
                        line.opacity = extra;
                        line.navigable = all;
                    }
                    out.push(line);
                }
                out.push(Line::new(more, sp::RAIL_ROW_GAP));
            } else {
                out.extend(
                    ids.into_iter()
                        .map(|id| Line::new(Row::Session(id), sp::RAIL_ROW_GAP)),
                );
            }
            // Children move with the parent and don't consume the folder's
            // visible-session budget. Keep siblings in creation order.
            if !app.state.children.is_empty() {
                let parents = out.split_off(start);
                for line in parents {
                    let row = line.row;
                    let opacity = line.opacity;
                    let navigable = line.navigable;
                    out.push(line);
                    if let Row::Session(parent) = row {
                        for (&id, _) in app
                            .state
                            .children
                            .iter()
                            .filter(|(_, child)| child.parent == parent)
                        {
                            let mut child = Line::new(Row::Session(id), sp::RAIL_ROW_GAP);
                            child.opacity = opacity;
                            child.height *= opacity;
                            child.gap *= opacity;
                            child.navigable = navigable;
                            out.push(child);
                        }
                    }
                }
            }
            reveal(&mut out[start..], progress, open);
        }
        reveal(&mut out[host_start..], host_progress, host_open);
    }
    out
}

fn choose(app: &mut App, row: Row) {
    match row {
        Row::Host(id) => toggle(&mut app.workspace_ui.folded_hosts, id),
        Row::Folder(id) => toggle(&mut app.workspace_ui.folded_spaces, id),
        Row::More(id, _) => toggle(&mut app.workspace_ui.expanded, id),
        Row::Session(id) => app.activate(id),
        Row::NewWorkspace => app.action("space"),
        Row::Current => {}
    }
}

fn keys(ui: &Ui, app: &mut App, items: &[Row]) -> Option<Key> {
    let row = app.workspace_ui.tree?;
    if app.workspace_ui.menu.is_some()
        || app.workspace_ui.dialog.is_some()
        || app.workspace_ui.picker.is_some()
        || items.is_empty()
    {
        return None;
    }
    let index = items.iter().position(|r| *r == row).unwrap_or(0);
    let row = items[index];
    app.workspace_ui.tree = Some(row);
    let key = ui.input_mut(|i| {
        [
            Key::ArrowDown,
            Key::ArrowUp,
            Key::ArrowRight,
            Key::ArrowLeft,
            Key::Home,
            Key::End,
            Key::Enter,
            Key::Escape,
            Key::F2,
            Key::Plus,
            Key::Equals,
        ]
        .into_iter()
        .find(|k| i.consume_key(egui::Modifiers::NONE, *k))
    })?;
    let folded = match row {
        Row::Host(id) => app.workspace_ui.folded_hosts.contains(&id),
        Row::Folder(id) => app.workspace_ui.folded_spaces.contains(&id),
        _ => false,
    };
    let next = match key {
        Key::Escape => {
            app.workspace_ui.close_tree();
            app.focus = app.state.active;
            return None;
        }
        Key::Enter => {
            ui.ctx().request_repaint();
            choose(app, row);
            return None;
        }
        Key::ArrowUp => index.saturating_sub(1),
        Key::ArrowDown => (index + 1).min(items.len() - 1),
        Key::Home => 0,
        Key::End => items.len() - 1,
        Key::ArrowRight if folded => {
            ui.ctx().request_repaint();
            choose(app, row);
            return None;
        }
        Key::ArrowRight if matches!(row, Row::Session(_)) => {
            choose(app, row);
            return None;
        }
        Key::ArrowRight => (index + 1).min(items.len() - 1),
        Key::ArrowLeft if matches!(row, Row::Host(_) | Row::Folder(_)) && !folded => {
            ui.ctx().request_repaint();
            choose(app, row);
            return None;
        }
        Key::ArrowLeft => items[..index]
            .iter()
            .rposition(|r| match row {
                Row::Folder(_) => matches!(r, Row::Host(_)),
                Row::Session(id) if app.state.children.contains_key(&id) => {
                    *r == Row::Session(app.state.children[&id].parent)
                }
                Row::Session(_) | Row::More(..) => matches!(r, Row::Folder(_)),
                _ => false,
            })
            .unwrap_or(index),
        _ => return Some(key),
    };
    app.workspace_ui.tree = Some(items[next]);
    app.workspace_ui.scroll_to_tree = true;
    None
}

// The rail owns the margin outside the highlight. Rows own the padding
// inside it. Both action columns are centered on the same size icon box.
pub(crate) struct Columns {
    pub rows: Rect,
    pub icon: f32,
}

impl Columns {
    pub fn new(area: Rect) -> Self {
        let rows = area.shrink2(vec2(sp::RAIL_INSET, 0.));
        Self {
            rows,
            icon: rows.left() + sp::ROW_INSET + sp::TREE_ICON / 2.,
        }
    }

    pub fn row(&self, top: f32, height: f32) -> Rect {
        rect(self.rows.left(), top, self.rows.width(), height)
    }

    fn action(&self, row: Rect, width: f32) -> Rect {
        let center = self.rows.right() - (self.icon - self.rows.left());
        rect(
            center + sp::HIT / 2. - width,
            row.center().y - sp::HIT / 2.,
            width,
            sp::HIT,
        )
    }

    pub fn text(&self) -> f32 {
        self.icon + sp::TREE_ICON / 2. + sp::ITEM_GAP
    }
}

fn shortcut(ui: &Ui, area: Rect, (glyph, action, name): (&str, &str, &str), c: &Palette) -> bool {
    let response = hit(ui, area, action);
    describe(ui, &response, name);
    let hot = crate::visual::hover(&response);
    let p = ui.painter();
    if hot > 0. {
        p.rect_filled(area, sp::RADIUS, c.hover.gamma_multiply(hot));
    }
    let slot = area.shrink2(vec2(sp::ROW_INSET, 0.));
    let color = if action == "settings" { c.muted } else { c.ink };
    navigation_label(p, slot, glyph, name, color, c.muted);
    response.clicked()
}

fn workspace_header(ui: &Ui, app: &App, area: Rect, columns: &Columns, c: &Palette) -> bool {
    let p = ui.painter();
    let slot = area.shrink2(vec2(sp::ROW_INSET, 0.));
    p.hline(
        slot.x_range(),
        area.top() - sp::RAIL_DIVIDER_GAP,
        (1., c.line),
    );
    label(p, slot, tr(app, "项目", "Projects"), 13., c.muted);
    let action = columns.action(area, sp::HIT);
    let response = add_project_button(ui, app, action, c);
    let focus = app.workspace_ui.tree == Some(Row::NewWorkspace);
    if focus || response.has_focus() {
        p.circle_stroke(action.center(), sp::ACTION_FACE / 2., (1., c.accent));
    }
    response.clicked()
}

pub(super) fn show(ui: &mut Ui, app: &mut App, area: Rect, c: &Palette) {
    let mut ui = within(ui, area, "sidebar");
    let columns = Columns::new(area);
    let y = area.top();
    let w = columns.rows.width();
    let native = native_row_height(ui.ctx());
    let height = if native > 0. {
        sp::RAIL_SHORTCUT_ROW
    } else {
        BAR
    };
    let brand_top = y + native.max(sp::WINDOW_INSET);
    let mid = brand_top + height / 2.;
    let shortcuts_top = brand_top + height + sp::RAIL_SHORTCUT_GAP;
    let footer_top = area.bottom() - sp::RAIL_INSET - sp::RAIL_FOOTER_ROW;
    let toggle = sidebar_toggle_rect(&ui);
    // Without a native title bar the brand shares the toggle's row.
    let (start, offset) = if native > 0. {
        let start = toggle.right();
        drag_title(&ui, rect(start, y, area.right() - start, native));
        (area.left(), 0.)
    } else {
        (toggle.right(), toggle.width() + sp::TITLE_CLUSTER_GAP)
    };
    let header = within(
        &mut ui,
        rect(start, brand_top, (area.right() - start).max(0.), height),
        "brand",
    );
    drag_title(&header, header.max_rect());
    let name_left = columns.text() + offset;
    icon(
        header.painter(),
        pos2(columns.icon + offset, mid),
        "stoat",
        sp::RAIL_BRAND_SIZE,
        Color32::WHITE,
    );
    label(
        header.painter(),
        rect(
            name_left,
            brand_top,
            columns.rows.right() - sp::ITEM_GAP - name_left,
            height,
        ),
        "Stoat",
        16.,
        c.ink,
    );
    for (row, glyph, action, name) in [
        (
            columns.row(shortcuts_top, sp::RAIL_SHORTCUT_ROW),
            "square-pen",
            "new",
            tr(app, "新对话", "New chat"),
        ),
        (
            columns.row(
                shortcuts_top + sp::RAIL_SHORTCUT_ROW + sp::RAIL_ROW_GAP,
                sp::RAIL_SHORTCUT_ROW,
            ),
            "search",
            "search",
            tr(app, "搜索", "Search"),
        ),
        (
            columns.row(footer_top, sp::RAIL_FOOTER_ROW),
            "settings",
            "settings",
            tr(app, "设置", "Settings"),
        ),
    ] {
        if shortcut(&ui, row, (glyph, action, name), c) {
            app.workspace_ui.close_tree();
            app.action(action);
            return;
        }
    }
    let current = app.state.active;
    let first_focus = app.workspace_ui.tree == Some(Row::Current);
    if app.workspace_ui.previous != current || first_focus {
        app.workspace_ui.previous = current;
        if let Some(id) = current
            && let Some((index, _)) = app.state.locate(id)
        {
            let space = &app.state.spaces[index];
            app.workspace_ui.folded_hosts.remove(&space.host);
            app.workspace_ui.folded_spaces.remove(&space.id);
            if first_focus {
                app.workspace_ui.tree = Some(Row::Session(id));
            }
            app.workspace_ui.scroll_to_tree = true;
        }
    }
    let lines = rows(&ui, app);
    let items: Vec<_> = std::iter::once(Row::NewWorkspace)
        .chain(lines.iter().filter(|l| l.navigable).map(|l| l.row))
        .collect();
    let key = keys(&ui, app, &items);
    let header = columns.row(
        shortcuts_top + 2. * sp::RAIL_SHORTCUT_ROW + sp::RAIL_ROW_GAP + 2. * sp::RAIL_DIVIDER_GAP,
        ROW,
    );
    if app.workspace_ui.tree == Some(Row::NewWorkspace) {
        app.workspace_ui.scroll_to_tree = false;
    }
    if workspace_header(&ui, app, header, &columns, c) {
        choose(app, Row::NewWorkspace);
        return;
    }
    let list = Rect::from_min_max(
        header.left_bottom(),
        pos2(header.right(), footer_top - sp::BLOCK_GAP),
    );
    let mut tree = within(&mut ui, list, "directories");
    tree.spacing_mut().item_spacing.y = 0.;
    ScrollArea::vertical()
        .id_salt("tree-scroll")
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut tree, |ui| {
            let highlight = ui.painter().add(egui::Shape::Noop);
            for line in lines {
                let row = line.row;
                ui.add_space(line.gap);
                if line.height <= 0. {
                    continue;
                }
                let (clip, _) = ui.allocate_exact_size(vec2(w, line.height), Sense::hover());
                let area = Rect::from_min_size(clip.min, vec2(w, ROW));
                let focused = app.workspace_ui.tree == Some(row);
                let selected = matches!(row, Row::Session(id) if Some(id)==current);
                if selected {
                    crate::visual::selection_background(
                        ui,
                        highlight,
                        Id::new(row),
                        clip,
                        c.surface.gamma_multiply(line.opacity),
                        crate::visual::SelectionMotion::Slide,
                    );
                }
                if let Row::Folder(id) = row
                    && app.workspace_ui.pending_project == Some(id)
                {
                    ui.scroll_to_rect(area, None);
                    app.workspace_ui.pending_project = None;
                }
                if app.workspace_ui.scroll_to_tree
                    && (focused || selected && !app.workspace_ui.tree_focused())
                {
                    ui.scroll_to_rect(area, None);
                    if line.opacity >= 1. {
                        app.workspace_ui.scroll_to_tree = false;
                    }
                }
                if ui.is_rect_visible(clip) || focused {
                    let mut item = within(ui, area, ("tree-item", row));
                    item.set_clip_rect(ui.clip_rect().intersect(clip));
                    item.multiply_opacity(line.opacity);
                    if !line.navigable {
                        item.disable();
                    }
                    entry(
                        &mut item,
                        app,
                        &line,
                        area,
                        &columns,
                        c,
                        if focused { key } else { None },
                    );
                }
            }
            if dock::sidebar_source(ui.ctx()).is_some()
                && let Some(pos) = ui.input(|i| i.pointer.latest_pos())
                && list.contains(pos)
            {
                let edge = 26.;
                let step = (edge - (pos.y - list.top())).max(0.)
                    - (edge - (list.bottom() - pos.y)).max(0.);
                if step != 0. {
                    ui.scroll_with_delta(vec2(0., step * 0.5));
                    ui.ctx().request_repaint();
                }
            }
            ui.add_space(sp::GROUP_GAP);
        });
}

fn entry(
    ui: &mut Ui,
    app: &mut App,
    line: &Line,
    area: Rect,
    columns: &Columns,
    c: &Palette,
    key: Option<Key>,
) {
    let row = line.row;
    drop_entry(ui, app, row, area, c);
    let focus = app.workspace_ui.tree == Some(row);
    let selected = matches!(row,Row::Session(id) if Some(id)==app.state.active);
    let hot = ui.rect_contains_pointer(area);
    let amount = crate::visual::fade(ui.ctx(), ui.make_persistent_id(("tree-hover", row)), hot);
    let p = ui.painter();
    if focus {
        p.rect_filled(area, 8, c.selected);
        p.rect_stroke(
            area,
            8,
            Stroke::new(1.0_f32, c.accent.gamma_multiply(0.48)),
            StrokeKind::Inside,
        );
    } else if !selected {
        p.rect_filled(area, 8, c.hover.gamma_multiply(amount));
    }
    let (name, glyph, action, context, size) = match row {
        Row::Host(id) => {
            if app.host(id).is_none() {
                return;
            }
            let glyph = if id == 0 {
                "laptop"
            } else if app.online(id) {
                "monitor"
            } else {
                "cloud-off"
            };
            (
                host_label(app, id).to_owned(),
                glyph,
                Some(Target::Host(id)),
                None,
                13.,
            )
        }
        Row::Folder(id) => {
            let Some(s) = app.state.spaces.iter().find(|s| s.id == id) else {
                return;
            };
            (
                s.name.clone(),
                "sidebar-folder",
                Some(Target::New(id)),
                Some(Target::Folder(id)),
                14.,
            )
        }
        Row::Session(id) if app.state.children.contains_key(&id) => {
            (app.state.children[&id].name.clone(), "bot", None, None, 13.)
        }
        Row::Session(id) if app.state.selectors.contains_key(&id) => (
            app.state.selector_title(id).to_owned(),
            "square-pen",
            Some(Target::Session(id)),
            Some(Target::Session(id)),
            14.,
        ),
        Row::Session(id) => {
            let Some(s) = app.state.panes.get(&id) else {
                return;
            };
            let name = app.workspace_ui.title(s);
            (
                name,
                s.kind.icon(),
                Some(Target::Session(id)),
                Some(Target::Session(id)),
                14.,
            )
        }
        Row::More(id, count) => {
            let expanded = app.workspace_ui.expanded.contains(&id);
            let title = if expanded {
                tr(app, "收起会话", "Show less").to_owned()
            } else if app.state.settings.zh() {
                format!("展开剩余 {count} 个会话")
            } else {
                format!("Show {count} more")
            };
            (title, "", None, None, 14.)
        }
        _ => return,
    };
    let indent = matches!(row, Row::Session(_) | Row::More(..));
    let child = if let Row::Session(id) = row {
        app.state.children.get(&id)
    } else {
        None
    };
    let icon_x = columns.icon
        + if child.is_some() {
            2. * sp::TREE_INDENT
        } else if indent {
            sp::TREE_INDENT
        } else {
            0.
        };
    let center = pos2(icon_x, area.center().y);
    let x = if indent {
        icon_x + sp::TREE_ICON / 2. + sp::CONTROL_GAP
    } else {
        columns.text()
    };
    let reconnect = matches!(row,Row::Host(id) if !app.online(id));
    let button_width = if reconnect && !app.state.settings.zh() {
        88.
    } else if reconnect {
        44.
    } else {
        sp::HIT
    };
    let button = columns.action(area, button_width);
    let text_right = if action.is_some() || child.is_some() {
        button.left() - sp::DETAIL_GAP
    } else {
        area.right() - sp::ROW_INSET
    };
    let label_area = rect(x, area.top(), text_right - x, ROW);
    let active = if matches!(row, Row::Session(_)) {
        crate::visual::fade(ui.ctx(), ui.id().with("selected-text"), selected)
    } else {
        0.
    };
    if let Row::More(space, _) = row {
        crate::visual::chevron(
            p,
            Id::new(("more-sessions", space)),
            center,
            crate::visual::Chevron::Menu,
            app.workspace_ui.expanded.contains(&space),
            c.muted,
        );
    } else if matches!(row, Row::Folder(_)) {
        // A short dissolve in the middle of the fold keeps both endpoints crisp.
        let open = ((line.folder_progress - 0.2) / 0.6).clamp(0., 1.);
        for (name, opacity) in [(glyph, 1. - open), ("sidebar-folder-open", open)] {
            if opacity > 0. {
                icon(p, center, name, 18., c.muted.gamma_multiply(opacity));
            }
        }
    } else if let Row::Session(id) = row
        && let Some(pane) = app.state.panes.get(&id)
    {
        agent(p, center, glyph, 20., selected);
        if pane.shell && pane.kind != Kind::Terminal {
            let at = center + vec2(7., 6.);
            p.circle_filled(at, 7., c.panel);
            icon(p, at, "terminal", 12., c.muted);
        }
    } else {
        icon(
            p,
            center,
            glyph,
            if matches!(row, Row::Host(_)) {
                16.
            } else {
                18.
            },
            c.muted.lerp_to_gamma(c.accent, active),
        );
    }
    let (_, clipped) = draw_label(
        p,
        label_area,
        &name,
        size,
        if matches!(row, Row::Session(_)) {
            c.muted.lerp_to_gamma(c.ink, active)
        } else if size == 13. || indent {
            c.muted
        } else {
            c.ink
        },
    );
    let title = rect(
        area.left(),
        area.top(),
        text_right - area.left() + sp::DETAIL_GAP,
        ROW,
    );
    let response = if let Row::Session(id) = row
        && child.is_none()
        && !app.launching.contains(&id)
    {
        dock::drag_source(
            ui,
            &mut app.workspace_ui,
            title,
            ("nav", row),
            dock::Session::Sidebar(id),
        )
    } else {
        hit(ui, title, ("nav", row))
    };
    if let Some(child) = child {
        let (label, color) = child.state.presentation(&app.state.settings, c);
        let hint = format!("{} · {name} · {label}", tr(app, "子智能体", "Subagent"));
        describe(ui, &response, &hint);
        p.circle_filled(button.center(), sp::GRID_UNIT, color);
        if response.clicked() {
            choose(app, row);
            ui.ctx().request_repaint();
        } else {
            response.on_hover_text(hint);
        }
        return;
    }
    describe(ui, &response, &name);
    if response.clicked() {
        ui.ctx().request_repaint();
        choose(app, row);
        // Keep painting the trailing action on the folder toggle frame.
        if !matches!(row, Row::Folder(_)) {
            return;
        }
    }
    if let Some(target) = context
        && (response.secondary_clicked() || (hot && ui.input(|i| i.pointer.secondary_clicked())))
    {
        let point = ui
            .input(|i| i.pointer.interact_pos())
            .unwrap_or(area.center());
        open(app, popup::Anchor::Pointer(point), target);
        return;
    }
    if clipped && !app.workspace_ui.session_pointer && app.workspace_ui.menu.is_none() {
        response.on_hover_text(&name);
    }
    if key == Some(Key::F2)
        && let Some(target) = context
    {
        popup::rename(app, target);
        return;
    }
    if matches!(key, Some(Key::Plus | Key::Equals))
        && let Row::Session(id) = row
        && let Some((i, _)) = app.state.locate(id)
    {
        open(app, button, Target::New(app.state.spaces[i].id));
        return;
    }
    if let Some(target) = action {
        let response = hit(ui, button, ("act", row));
        let menu_open = app
            .workspace_ui
            .menu
            .as_ref()
            .is_some_and(|m| m.target == target);
        let visible = crate::visual::fade(
            ui.ctx(),
            response.id.with("visible"),
            hot || focus || response.has_focus() || menu_open,
        );
        let hover = crate::visual::fade(
            ui.ctx(),
            response.id,
            response.hovered() || response.has_focus() || menu_open,
        );
        let mut tip = tr(app, "新对话", "New chat");
        match row {
            Row::Host(_) if reconnect => {
                tip = tr(app, "重连", "Reconnect");
                let face =
                    Rect::from_center_size(button.center(), vec2(button.width(), sp::ACTION_FACE));
                p.rect_filled(face, sp::ACTION_FACE / 2., c.hover.gamma_multiply(hover));
                p.text(
                    button.center(),
                    Align2::CENTER_CENTER,
                    tip,
                    FontId::proportional(12.),
                    c.accent.gamma_multiply(visible),
                );
            }
            Row::Host(_) => {
                tip = tr(app, "添加项目", "Add project");
                crate::visual::row_action(p, button.center(), "plus", hover, visible, c);
            }
            Row::Folder(_) => {
                crate::visual::row_action(p, button.center(), "square-pen", hover, visible, c)
            }
            Row::Session(id) => {
                tip = tr(app, "更多选项", "More options");
                let pane = app.state.panes.get(&id).filter(|s| app.online(s.host));
                let more = if pane.is_some_and(keep_status_visible) {
                    0.
                } else {
                    visible
                };
                crate::visual::row_action(p, button.center(), "more-horizontal", hover, more, c);
                if more < 1.
                    && let Some(s) = pane
                {
                    let mut status = within(ui, button, "session-status");
                    status.multiply_opacity(1. - more);
                    mark(&status, button.center(), s.status, s.read, c);
                }
            }
            _ => {}
        }
        if response.clicked() || matches!(key, Some(Key::Plus | Key::Equals)) {
            open(app, button, target);
            return;
        }
        // Keep the accessible button name independent from the visible tip.
        let description = format!("{tip} · {name}");
        describe(ui, &response, &description);
        if menu_open || app.workspace_ui.session_pointer || !response.hovered() {
            return;
        }
        if let Row::Session(id) = row {
            if let Some(status) = status_tip(app, id) {
                response.on_hover_text(if clipped {
                    format!("{name}\n{status}")
                } else {
                    status
                });
            } else if clipped {
                response.on_hover_text(name);
            }
        } else {
            response.on_hover_text(description);
        }
    }
}

fn drop_entry(ui: &Ui, app: &mut App, row: Row, area: Rect, c: &Palette) {
    let Some(source) = dock::sidebar_source(ui.ctx()) else {
        return;
    };
    if !ui.is_enabled()
        || !ui.rect_contains_pointer(area)
        || app.workspace_ui.modal_open()
        || ui.input(|i| !i.focused || i.key_pressed(Key::Escape) || i.pointer.secondary_pressed())
    {
        return;
    }
    let (project, anchor) = match row {
        Row::Folder(id) => (id, None),
        Row::Session(id) if id != source => {
            let Some(project) = app.state.project_of(id) else {
                return;
            };
            let after = ui.input(|i| {
                i.pointer
                    .latest_pos()
                    .is_some_and(|p| p.y > area.center().y)
            });
            (project, Some((id, after)))
        }
        _ => return,
    };
    if !app.state.selectors.contains_key(&source) && app.state.project_of(source) != Some(project) {
        ui.ctx().set_cursor_icon(CursorIcon::NotAllowed);
        return;
    }
    if let Some((_, after)) = anchor {
        ui.painter().hline(
            area.x_range(),
            if after {
                area.bottom() - 1.
            } else {
                area.top() + 1.
            },
            (2., c.accent),
        );
    } else {
        ui.painter()
            .rect_stroke(area, 8, (1.5, c.accent), StrokeKind::Inside);
    }
    if ui.input(|i| i.pointer.primary_released()) {
        app.move_entry(source, project, anchor);
        egui::DragAndDrop::clear_payload(ui.ctx());
        ui.ctx().request_repaint();
    }
}
