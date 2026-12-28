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
}

impl Line {
    fn new(row: Row, gap: f32) -> Self {
        Self {
            row,
            gap,
            height: ROW,
            opacity: 1.,
            navigable: true,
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

fn rows(ctx: &Context, app: &App) -> Vec<Line> {
    let nav = &app.workspace_ui;
    let hosts = &app.state.settings.hosts;
    let expand = |row: Row, open: bool| {
        ctx.animate_bool_with_time_and_easing(Id::new(("sidebar-fold", row)), open, 0.19, |t| {
            t * t * (3. - 2. * t)
        })
    };
    let mut out = Vec::new();
    for (n, host) in hosts.iter().enumerate() {
        let host_open = hosts.len() == 1 || !nav.folded_hosts.contains(&host.id);
        if hosts.len() > 1 {
            out.push(Line::new(
                Row::Host(host.id),
                if n == 0 { 0. } else { sp::GROUP_GAP },
            ));
        }
        let host_progress = expand(Row::Host(host.id), host_open);
        if !host_open && host_progress == 0. {
            continue;
        }
        let host_start = out.len();
        for (index, space) in app
            .state
            .spaces
            .iter()
            .filter(|s| s.host == host.id)
            .enumerate()
        {
            let folder = Row::Folder(space.id);
            out.push(Line::new(
                folder,
                if index == 0 { 0. } else { sp::CONTROL_GAP },
            ));
            let open = !nav.folded_spaces.contains(&space.id);
            let progress = expand(folder, open);
            if !open && progress == 0. {
                continue;
            }
            let start = out.len();
            let ids: Vec<_> = space.tabs.iter().flat_map(Layout::leaves).collect();
            let count = ids.len();
            if count > 6 {
                let more = Row::More(space.id, count - 5);
                let all = nav.expanded.contains(&space.id);
                let extra = expand(more, all);
                let pinned = app
                    .state
                    .active
                    .filter(|id| ids[5..].contains(id))
                    .unwrap_or(ids[4]);
                for (i, id) in ids.into_iter().enumerate() {
                    let mut line = Line::new(Row::Session(id), 0.);
                    if i >= 4 && id != pinned {
                        if !all && extra == 0. {
                            continue;
                        }
                        line.height *= extra;
                        line.opacity = extra;
                        line.navigable = all;
                    }
                    out.push(line);
                }
                out.push(Line::new(more, 0.));
            } else {
                out.extend(ids.into_iter().map(|id| Line::new(Row::Session(id), 0.)));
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
        Row::Session(id) => {
            app.workspace_ui.close_tree();
            app.activate(id);
            app.focus = Some(id);
        }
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

fn key_hint(p: &Painter, slot: Rect, key: &str, amount: f32, c: &Palette) {
    if amount <= 0. || key.is_empty() {
        return;
    }
    let color = c.muted.gamma_multiply(amount);
    let text = p.layout_no_wrap(key.to_owned(), FontId::proportional(12.), color);
    let width = (text.size().x / sp::DETAIL_GAP).ceil() * sp::DETAIL_GAP + sp::CONTROL_GAP;
    if width <= slot.width() {
        let cap = rect(slot.right() - width, slot.center().y - 10., width, 20.);
        p.rect_stroke(
            cap,
            4,
            (1., c.line.gamma_multiply(amount)),
            StrokeKind::Inside,
        );
        p.galley(cap.center() - text.size() / 2., text, color);
    }
}

fn shortcut(
    ui: &Ui,
    app: &App,
    area: Rect,
    glyph: &str,
    action: &str,
    name: &str,
    c: &Palette,
) -> bool {
    let response = hit(ui, area, action);
    describe(ui, &response, name);
    let hot = crate::visual::hover(&response);
    let p = ui.painter();
    if hot > 0. {
        p.rect_filled(area, 8, c.hover.gamma_multiply(hot));
    }
    icon(
        p,
        area.left_center() + vec2(sp::ROW_INSET + sp::TREE_ICON / 2., 0.),
        glyph,
        20.,
        c.muted,
    );
    let mut slot = area.shrink2(vec2(sp::ROW_INSET, 0.));
    slot.min.x += sp::TREE_ICON + sp::ITEM_GAP;
    let width = label(
        p,
        slot,
        name,
        14.,
        if action == "settings" { c.muted } else { c.ink },
    );
    slot.min.x += width + sp::CONTROL_GAP;
    key_hint(p, slot, &app.state.settings.key(action), hot, c);
    response.clicked()
}

fn workspace_header(ui: &Ui, app: &mut App, area: Rect, c: &Palette) -> bool {
    let p = ui.painter();
    p.hline(
        (area.left() + sp::RAIL_INSET)..=(area.right() - sp::RAIL_INSET),
        area.top() - sp::CONTROL_GAP,
        (1., c.line),
    );
    let heading = label(
        p,
        area.shrink2(vec2(sp::RAIL_INSET, 0.)),
        tr(app, "工作空间", "Workspaces"),
        13.,
        c.muted,
    );
    let action = rect(
        area.right() - 72.,
        area.center().y - sp::HIT / 2.,
        72.,
        sp::HIT,
    );
    let response = hit(ui, action, "new-workspace");
    let title = tr(app, "新建工作空间", "New workspace");
    describe(ui, &response, title);
    let focus = app.workspace_ui.tree == Some(Row::NewWorkspace);
    let hover = crate::visual::hover(&response);
    let color = if focus {
        c.accent
    } else {
        c.muted.lerp_to_gamma(c.ink, hover)
    };
    p.rect_filled(
        action,
        8,
        if focus {
            c.selected
        } else {
            c.hover.gamma_multiply(hover)
        },
    );
    if focus || response.has_focus() {
        p.rect_stroke(action, 8, (1., c.accent), StrokeKind::Inside);
    }
    icon(
        p,
        action.left_center() + vec2(16., 0.),
        "folder-plus",
        16.,
        color,
    );
    label(
        p,
        rect(action.left() + 32., action.top(), 40., action.height()),
        tr(app, "新建", "New"),
        13.,
        color,
    );
    let mut slot = area;
    slot.min.x += sp::RAIL_INSET + heading + sp::CONTROL_GAP;
    slot.max.x = action.left() - sp::CONTROL_GAP;
    let amount = crate::visual::fade(
        ui.ctx(),
        response.id.with("key"),
        focus || response.hovered() || response.has_focus(),
    );
    key_hint(p, slot, &app.state.settings.key("space"), amount, c);
    response.clicked()
}

pub(super) fn show(ui: &mut Ui, app: &mut App, area: Rect, c: &Palette) {
    let mut ui = within(ui, area, "sidebar");
    let x = area.left() + sp::RAIL_INSET;
    let y = area.top();
    let w = area.width() - 2. * sp::RAIL_INSET;
    let native = native_row_height(ui.ctx());
    let height = if native > 0. { ROW } else { BAR };
    let brand_top = y + native;
    let mid = brand_top + height / 2.;
    let shortcuts_top = brand_top + height + sp::CONTROL_GAP;
    let toggle = rect(
        x + w - (ROW + sp::HIT) / 2.,
        mid - sp::HIT / 2.,
        sp::HIT,
        sp::HIT,
    );
    if native > 0. {
        let start = ui.ctx().content_rect().left() + window_controls(&ui);
        drag_title(&ui, rect(start, y, area.right() - start, native));
    }
    let header = within(
        &mut ui,
        rect(area.left(), brand_top, area.width(), height),
        "brand",
    );
    drag_title(
        &header,
        rect(area.left(), brand_top, toggle.left() - area.left(), height),
    );
    // Align the mark and name to the same icon and text columns as New chat.
    let icon_x = x + sp::ROW_INSET + sp::TREE_ICON / 2.;
    let name_left = x + sp::ROW_INSET + sp::TREE_ICON + sp::ITEM_GAP;
    icon(
        header.painter(),
        pos2(icon_x, mid),
        "stoat",
        sp::ACTION_FACE,
        Color32::WHITE,
    );
    label(
        header.painter(),
        rect(
            name_left,
            brand_top,
            toggle.left() - sp::ITEM_GAP - name_left,
            height,
        ),
        "Stoat",
        16.,
        c.ink,
    );
    if tool(
        &header,
        toggle,
        "sidebar",
        tr(app, "收起侧栏", "Hide sidebar"),
        18.,
        c,
    )
    .clicked()
    {
        if !app.workspace_ui.drawer {
            app.state.collapsed = true;
        }
        app.workspace_ui.close_tree();
        app.focus = app.state.active;
        ui.ctx().request_repaint();
    }
    for (top, glyph, key, name) in [
        (
            shortcuts_top,
            "square-pen",
            "new",
            tr(app, "新对话", "New chat"),
        ),
        (
            shortcuts_top + ROW,
            "search",
            "search",
            tr(app, "搜索", "Search"),
        ),
        (
            area.bottom() - sp::RAIL_INSET - ROW,
            "settings",
            "settings",
            tr(app, "设置", "Settings"),
        ),
    ] {
        if shortcut(&ui, app, rect(x, top, w, ROW), glyph, key, name, c) {
            app.workspace_ui.close_tree();
            app.action(key);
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
    let lines = rows(ui.ctx(), app);
    let items: Vec<_> = std::iter::once(Row::NewWorkspace)
        .chain(lines.iter().filter(|l| l.navigable).map(|l| l.row))
        .collect();
    let key = keys(&ui, app, &items);
    let header = rect(x, shortcuts_top + 2. * ROW + sp::BLOCK_GAP, w, ROW);
    if app.workspace_ui.tree == Some(Row::NewWorkspace) {
        app.workspace_ui.scroll_to_tree = false;
    }
    if workspace_header(&ui, app, header, c) {
        choose(app, Row::NewWorkspace);
        return;
    }
    let list = Rect::from_min_max(
        header.left_bottom(),
        pos2(x + w, area.bottom() - ROW - sp::RAIL_INSET - sp::BLOCK_GAP),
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
                    );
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
                        row,
                        area,
                        c,
                        if focused { key } else { None },
                    );
                }
            }
            ui.add_space(sp::GROUP_GAP);
        });
}

fn entry(ui: &mut Ui, app: &mut App, row: Row, area: Rect, c: &Palette, key: Option<Key>) {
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
            let glyph = if app.workspace_ui.folded_spaces.contains(&id) {
                "folder"
            } else {
                "folder-open"
            };
            (
                s.name.clone(),
                glyph,
                app.online(s.host).then_some(Target::New(id)),
                Some(Target::Folder(id)),
                14.,
            )
        }
        Row::Session(id) => {
            let Some(s) = app.state.panes.get(&id) else {
                return;
            };
            let name = app.workspace_ui.title(s);
            (
                name,
                s.kind.icon(),
                Some(Target::Pane(id)),
                Some(Target::Pane(id)),
                14.,
            )
        }
        Row::More(id, count) => {
            let expanded = app.workspace_ui.expanded.contains(&id);
            let title = if expanded {
                tr(app, "收起列表", "Show less").to_owned()
            } else if app.state.settings.zh() {
                format!("另有 {count} 个会话")
            } else {
                format!("Show {count} more")
            };
            (
                title,
                if expanded {
                    "chevron-up"
                } else {
                    "chevron-down"
                },
                None,
                None,
                13.,
            )
        }
        _ => return,
    };
    let indent = matches!(row, Row::Session(_) | Row::More(..));
    let leading = sp::ROW_INSET + if indent { sp::TREE_INDENT } else { 0. };
    let center = area.left_center() + vec2(leading + sp::TREE_ICON / 2., 0.);
    let x = area.left()
        + leading
        + sp::TREE_ICON
        + if indent {
            sp::CONTROL_GAP
        } else {
            sp::ITEM_GAP
        };
    let reconnect = matches!(row,Row::Host(id) if !app.online(id));
    let button_width = if reconnect && !app.state.settings.zh() {
        88.
    } else if reconnect {
        44.
    } else {
        sp::HIT
    };
    let button = rect(
        area.right() - button_width - (ROW - sp::HIT) / 2.,
        area.center().y - sp::HIT / 2.,
        button_width,
        sp::HIT,
    );
    let text_right = if action.is_some() {
        button.left() - 4.
    } else {
        area.right() - 8.
    };
    let label_area = rect(x, area.top(), text_right - x, ROW);
    if matches!(row, Row::Session(_)) {
        agent(p, center, glyph, 20., selected);
    } else {
        icon(
            p,
            center,
            glyph,
            if matches!(row, Row::Host(_) | Row::More(..)) {
                16.
            } else {
                18.
            },
            c.muted,
        );
    }
    let (_, clipped) = draw_label(
        p,
        label_area,
        &name,
        size,
        if matches!(row, Row::Session(_)) {
            let active = crate::visual::fade(ui.ctx(), ui.id().with("selected-text"), selected);
            c.muted.lerp_to_gamma(c.ink, active)
        } else if size == 13. || indent {
            c.muted
        } else {
            c.ink
        },
    );
    let title = rect(area.left(), area.top(), text_right - area.left() + 4., ROW);
    let response = if let Row::Session(id) = row
        && app.online(app.state.panes[&id].host)
    {
        let response = ui
            .interact(
                title,
                ui.make_persistent_id(("nav", row)),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(CursorIcon::Grab);
        if response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down()) {
            app.workspace_ui.session_pointer = true;
        }
        if response.drag_started_by(egui::PointerButton::Primary) {
            response.dnd_set_drag_payload(dock::Session(id));
        }
        response
    } else {
        hit(ui, title, ("nav", row))
    };
    describe(ui, &response, &name);
    if response.clicked() {
        ui.ctx().request_repaint();
        choose(app, row);
        return;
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
    if clipped {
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
        let mut tip = tr(app, "新建标签页", "New tab");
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
                tip = tr(app, "新建工作空间", "New workspace");
                crate::visual::row_action(p, button.center(), "folder-plus", hover, visible, c);
            }
            Row::Folder(_) => crate::visual::row_action(
                p,
                button.center(),
                "plus",
                hover,
                0.72 + 0.28 * visible,
                c,
            ),
            Row::Session(id) => {
                let s = &app.state.panes[&id];
                tip = tr(app, "会话操作", "Session actions");
                crate::visual::row_action(p, button.center(), "more-horizontal", hover, visible, c);
                if visible < 1. && app.online(s.host) {
                    let mut status = within(ui, button, "session-status");
                    status.multiply_opacity(1. - visible);
                    mark(&status, button.center(), s.status, s.read, c);
                }
            }
            _ => {}
        }
        if response.clicked() || matches!(key, Some(Key::Plus | Key::Equals)) {
            open(app, button, target);
        }
        let hint = if let Row::Session(id) = row
            && let Some(status) = status_label(app, id)
        {
            format!("{status} · {tip}")
        } else {
            format!("{tip} · {name}")
        };
        describe(ui, &response, &hint);
    }
}
