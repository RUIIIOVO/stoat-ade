//! Shared keyboard and pointer navigation for search, new sessions and recipients.
use super::*;
use std::collections::HashMap;

pub(super) struct Picker {
    query: String,
    pub(super) source: Option<u64>,
    host: Option<u64>,
    cursor: usize,
    first: bool,
    context: Option<sidebar::Row>,
    menu: Option<(u64, popup::Anchor)>,
    tab: Option<u64>,
}

#[derive(Clone, Copy)]
enum Choice {
    Pane(u64),
    Selector(u64),
    Project(u64),
    Action(&'static str),
}

struct Item {
    group: String,
    name: String,
    choice: Choice,
}

fn matches_all(terms: &[&str], text: String) -> bool {
    let text = text.to_lowercase();
    terms.iter().all(|term| text.contains(term))
}

fn action_icon(app: &App, id: &str) -> &'static str {
    match id {
        "codex" => "codex",
        "claude" => "claude",
        "pi" => "pi",
        "terminal" => "terminal",
        "space" => "folder-plus",
        "new" => "square-pen",
        "settings" => "settings",
        "account" => "shield-check",
        "shortcuts" | "focusEditor" => "keyboard",
        "right" | "split" => "columns-2",
        "resize" => "sliders",
        "down" => "rows",
        "zoom" if app.state.zoom.is_some() => "shrink",
        "zoom" => "expand",
        "close" => "x",
        "toggle" | "focusTree" => "sidebar",
        "view" => "message-square",
        "hosts" => "server",
        "mobile" => "smartphone",
        "search" => "search",
        "next" | "nextAgent" | "paneRight" => "arrow-right",
        "prev" | "prevAgent" | "paneLeft" => "arrow-left",
        "paneUp" => "arrow-up",
        "paneDown" => "arrow-down",
        _ => "command",
    }
}

fn key_hints(ui: &Ui, app: &App, footer: Rect, c: &Palette, empty: bool) {
    let p = ui.painter();
    let mut x = footer.right() - sp::ROW_INSET;
    let y = footer.center().y;
    for (name, keys) in [
        (tr(app, "确认", "Confirm"), &["Enter"][..]),
        (tr(app, "选择", "Select"), &["arrow-down", "arrow-up"][..]),
        (tr(app, "分组", "Group"), &["arrow-right", "arrow-left"][..]),
    ] {
        if !empty && keys[0] == "arrow-right" {
            continue;
        }
        let r = p.text(
            pos2(x, y),
            Align2::RIGHT_CENTER,
            name,
            FontId::proportional(12.),
            c.muted,
        );
        x = r.left() - sp::CONTROL_GAP;
        for &key in keys {
            let h = sp::PICKER_KEY_HEIGHT;
            let w = if key == "Enter" { 2. * h } else { h };
            let area = rect(x - w, y - h / 2., w, h);
            p.rect(area, 4, c.soft, (1., c.line), StrokeKind::Inside);
            if key == "Enter" {
                p.text(
                    area.center(),
                    Align2::CENTER_CENTER,
                    key,
                    FontId::proportional(12.),
                    c.muted,
                );
            } else {
                icon(p, area.center(), key, 14., c.muted);
            }
            x -= w + sp::DETAIL_GAP;
        }
        x -= sp::BLOCK_GAP - sp::DETAIL_GAP;
    }
}

impl Picker {
    pub(super) fn new(source: Option<u64>, context: Option<sidebar::Row>) -> Self {
        Self {
            query: String::new(),
            source,
            host: None,
            cursor: 0,
            first: true,
            context,
            menu: None,
            tab: None,
        }
    }
    pub(super) fn panes(id: u64) -> Self {
        Self {
            tab: Some(id),
            ..Self::new(None, None)
        }
    }

    fn create(&self, app: &mut App, kind: Option<Kind>) {
        let project = match self.context {
            Some(sidebar::Row::Folder(space) | sidebar::Row::More(space, _)) => Some(space),
            Some(sidebar::Row::Session(id)) => app.state.project_of(id),
            _ => None,
        };
        app.new_chat(project, kind, None);
    }

    fn items(&self, app: &App) -> Vec<Item> {
        let query = self.query.to_lowercase();
        let terms: Vec<_> = query.split_whitespace().collect();
        let mut results = Vec::new();
        let active = app.state.active;
        let tab = self.tab.and_then(|id| app.state.layout(id));
        let mut spaces: Vec<_> = app.state.projects().collect();
        {
            let ranks: HashMap<_, _> = app
                .workspace_ui
                .recent
                .iter()
                .copied()
                .enumerate()
                .map(|(i, id)| (id, i))
                .collect();
            spaces.sort_by_cached_key(|s| {
                std::cmp::Reverse(
                    s.tabs
                        .iter()
                        .flat_map(Layout::leaves)
                        .filter_map(|id| ranks.get(&id))
                        .max()
                        .copied(),
                )
            });
            let mut folder_counts = HashMap::new();
            for s in &spaces {
                *folder_counts.entry((s.host, &s.name)).or_insert(0) += 1;
            }
            for space in spaces {
                if self.host.is_some_and(|h| h != space.host)
                    || self.source.is_some() && !app.online(space.host)
                {
                    continue;
                }
                let host = host_label(app, space.host);
                let folder = if folder_counts[&(space.host, &space.name)] > 1 {
                    &space.path
                } else {
                    &space.name
                };
                let group = if self.host.is_none() && app.state.settings.hosts.len() > 1 {
                    format!("{folder}  ·  {host}")
                } else {
                    folder.clone()
                };
                if self.source.is_none() {
                    if self.tab.is_none()
                        && (space.tabs.is_empty() || !terms.is_empty())
                        && matches_all(&terms, format!("{group} {}", space.path))
                    {
                        results.push(Item {
                            group: group.clone(),
                            name: tr(app, "新对话", "New chat").into(),
                            choice: Choice::Project(space.id),
                        });
                    }
                    for id in space.tabs.iter().flat_map(Layout::leaves).filter(|id| {
                        app.state.in_sidebar(*id)
                            && app.state.selectors.contains_key(id)
                            && tab.is_none_or(|t| t.contains(*id))
                    }) {
                        let name = app.state.selector_title(id);
                        if matches_all(&terms, format!("{group} {name}")) {
                            results.push(Item {
                                group: group.clone(),
                                name: name.into(),
                                choice: Choice::Selector(id),
                            });
                        }
                    }
                }
                let mut panes: Vec<_> = space
                    .tabs
                    .iter()
                    .flat_map(Layout::leaves)
                    .filter(|id| {
                        app.state.in_sidebar(*id) && tab.is_none_or(|tree| tree.contains(*id))
                    })
                    .filter_map(|id| app.state.panes.get(&id))
                    .collect();
                panes.sort_by_key(|p| Some(p.id) != active);
                for pane in panes {
                    if self
                        .source
                        .is_some_and(|id| id == pane.id || pane.kind == Kind::Terminal)
                    {
                        continue;
                    }
                    let name = app.workspace_ui.title(pane);
                    let address = app.host(space.host).map_or("", |h| h.address.as_str());
                    if terms.is_empty()
                        || matches_all(
                            &terms,
                            format!(
                                "{name} {host} {folder} {address} {} {} {}",
                                space.path,
                                pane.kind.name(),
                                kind_label(app, pane.kind)
                            ),
                        )
                    {
                        results.push(Item {
                            group: group.clone(),
                            name,
                            choice: Choice::Pane(pane.id),
                        });
                    }
                }
            }
        }
        if self.source.is_none()
            && self.tab.is_none()
            && self.host.is_none()
            && (!terms.is_empty() || results.is_empty())
        {
            let actions = app.state.settings.commands().into_iter().chain([
                ("hosts", tr(app, "远程主机", "Remote hosts")),
                ("mobile", tr(app, "手机连接", "Mobile access")),
                ("shortcuts", tr(app, "快捷键", "Keyboard shortcuts")),
                ("resize", tr(app, "调整分屏比例", "Resize split")),
            ]);
            for (id, name) in actions {
                if id == "resize"
                    && (app.workspace_ui.stacked
                        || !matches!(app.layout(), Some(Layout::Split { .. })))
                {
                    continue;
                }
                if matches!(id, "right" | "down" | "close" | "view") && app.state.active.is_none() {
                    continue;
                }
                let name = if id == "zoom" {
                    let Some((_, hint)) = app.state.active.and_then(|pane| zoom_action(app, pane))
                    else {
                        continue;
                    };
                    hint
                } else {
                    name
                };
                if matches!(id, "commands" | "search" | "terminalKey") {
                    continue;
                }
                if !terms.is_empty()
                    && !matches_all(
                        &terms,
                        format!("操作 action {id} {name} {}", app.state.settings.key(id)),
                    )
                {
                    continue;
                }
                results.push(Item {
                    group: tr(app, "操作", "Actions").to_owned(),
                    name: name.to_owned(),
                    choice: Choice::Action(id),
                });
            }
        }
        results
    }

    fn navigate(&mut self, ctx: &Context, rows: &[Item]) -> (bool, bool) {
        if rows.is_empty() {
            self.cursor = 0;
            return (false, false);
        }
        self.cursor = self.cursor.min(rows.len() - 1);
        let before = self.cursor;
        let key = ctx.input_mut(|i| {
            [
                Key::ArrowUp,
                Key::ArrowDown,
                Key::Enter,
                Key::ArrowLeft,
                Key::ArrowRight,
            ]
            .into_iter()
            .find(|&k| {
                ((k != Key::ArrowLeft && k != Key::ArrowRight) || self.query.is_empty())
                    && i.consume_key(egui::Modifiers::NONE, k)
            })
        });
        match key {
            Some(Key::ArrowUp) => self.cursor = self.cursor.saturating_sub(1),
            Some(Key::ArrowDown) => self.cursor = (self.cursor + 1).min(rows.len() - 1),
            Some(Key::ArrowRight) => {
                if let Some(index) = (self.cursor + 1..rows.len())
                    .find(|&i| rows[i].group != rows[self.cursor].group)
                {
                    self.cursor = index;
                }
            }
            Some(Key::ArrowLeft) => {
                if let Some(last) = (0..self.cursor)
                    .rev()
                    .find(|&i| rows[i].group != rows[self.cursor].group)
                {
                    self.cursor = rows
                        .iter()
                        .position(|item| item.group == rows[last].group)
                        .unwrap_or(0);
                }
            }
            Some(Key::Enter) => return (true, false),
            _ => {}
        }
        (false, self.cursor != before)
    }

    fn draw_item(
        &mut self,
        ui: &mut Ui,
        app: &App,
        index: usize,
        item: &Item,
        c: &Palette,
    ) -> bool {
        let (area, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), sp::MENU_ROW), Sense::click());
        describe(ui, &response, &item.name);
        if !ui.is_rect_visible(area) {
            return false;
        }
        if response.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
            self.cursor = index;
        }
        let p = ui.painter();
        p.rect_filled(
            area,
            sp::RADIUS,
            c.selected.gamma_multiply(crate::visual::fade(
                ui.ctx(),
                response.id,
                index == self.cursor,
            )),
        );
        let x = area.left() + sp::ROW_INSET + sp::PICKER_INDENT;
        let y = area.center().y;
        let center = pos2(x + sp::TREE_ICON / 2., y);
        let mut slot = area;
        slot.min.x = x + sp::TREE_ICON + sp::CONTROL_GAP;
        slot.max.x -= sp::ROW_INSET;
        match item.choice {
            Choice::Project(_) | Choice::Selector(_) => {
                icon(p, center, "square-pen", 18., c.muted);
                if draw_label(p, slot, &item.name, 14., c.ink).1 {
                    response.clone().on_hover_text(&item.name);
                }
            }
            Choice::Pane(id) => {
                let pane = &app.state.panes[&id];
                let selected = self.source.map_or(app.state.active, |source| {
                    app.state.panes.get(&source).and_then(|p| p.recipient)
                }) == Some(id);
                agent(p, center, pane.kind.icon(), sp::TREE_ICON, selected);
                let detail = status_label(app, id);
                let extra = if selected && detail.is_some() {
                    sp::ACTION_FACE
                } else {
                    0.
                };
                slot.max.x -= sp::DETAIL_GAP + sp::ACTION_FACE + extra;
                let (w, clipped) = draw_label(p, slot, &item.name, 14., c.ink);
                let marker = pos2(slot.left() + w + sp::DETAIL_GAP + sp::ACTION_FACE / 2., y);
                let button = Rect::from_center_size(marker, egui::Vec2::splat(sp::ACTION_FACE));
                let on_marker = detail.is_some() && ui.rect_contains_pointer(button);
                let over = self.source.is_none() && on_marker;
                if on_marker && let Some(status) = status_tip(app, id) {
                    response.clone().on_hover_text(status);
                } else if clipped {
                    response.clone().on_hover_text(&item.name);
                }
                if self.source.is_none()
                    && (response.secondary_clicked() || (over && response.clicked()))
                {
                    let anchor = if response.secondary_clicked() {
                        response.interact_pointer_pos().map(popup::Anchor::Pointer)
                    } else {
                        None
                    };
                    self.menu = Some((id, anchor.unwrap_or(button.into())));
                    return false;
                }
                let hover = crate::visual::fade(ui.ctx(), response.id.with("more"), over);
                let online = app.online(pane.host);
                let pinned = online && keep_status_visible(pane);
                if hover > 0. && !pinned {
                    crate::visual::row_action(p, marker, "more-horizontal", hover, hover, c);
                } else if !online {
                    icon(p, marker, "cloud-off", 16., c.muted);
                } else {
                    mark(ui, marker, pane.status, pane.read, c);
                }
                if selected {
                    icon(p, marker + vec2(extra, 0.), "check", 16., c.accent);
                }
            }
            Choice::Action(id) => {
                icon(p, center, action_icon(app, id), 18., c.muted);
                let key = app.state.settings.key(id);
                let hint = p.text(
                    slot.right_center(),
                    Align2::RIGHT_CENTER,
                    key,
                    FontId::proportional(12.),
                    c.muted,
                );
                slot.max.x = hint.left() - sp::ITEM_GAP;
                label(p, slot, &item.name, 14., c.ink);
            }
        }
        response.on_hover_cursor(CursorIcon::PointingHand).clicked()
    }

    fn run(&mut self, ctx: &Context, app: &mut App, c: &Palette) -> bool {
        let composing = guard_ime(ctx, Id::new("workspace-picker-ime"), self.first);
        if self.source.is_none()
            && self.tab.is_none()
            && !composing
            && app.state.settings.action(ctx) == Some("commands")
        {
            if let Some(item) = self.items(app).get(self.cursor) {
                self.context = match item.choice {
                    Choice::Pane(id) | Choice::Selector(id) => Some(sidebar::Row::Session(id)),
                    Choice::Project(id) => Some(sidebar::Row::Folder(id)),
                    _ => self.context,
                };
            }
            self.create(app, None);
            return true;
        }
        let mut cancel = false;
        let mut choice = None;
        // The mode may change as the user types. Keep the window and the input
        // anchored to their opening size, even when there are no matches.
        let available = ctx.content_rect().shrink(sp::GUTTER);
        let chrome = sp::BAR + sp::ROW + 2. * sp::MENU_INSET;
        let preferred = vec2(sp::PICKER_WIDTH, sp::PICKER_HEIGHT);
        let size = preferred.min(available.size());
        let w = size.x;
        let h = (size.y - chrome).max(sp::MENU_ROW);
        let modal = egui::Modal::new(Id::new("workspace-picker"))
            .frame(
                crate::visual::popup_frame(&ctx.style(), sp::MENU_INSET)
                    .corner_radius(sp::MENU_RADIUS)
                    .fill(c.surface),
            )
            .backdrop_color(Color32::from_black_alpha(48))
            .show(ctx, |ui| {
                ui.set_width(w - 2. * sp::MENU_INSET);
                ui.set_height(sp::BAR + h + sp::ROW);
                ui.spacing_mut().item_spacing.y = 0.;
                let source = self.source.is_some();
                let hint = if self.tab.is_some() {
                    tr(app, "切换窗格", "Switch pane")
                } else if source {
                    tr(app, "选择收件人", "Choose a recipient")
                } else {
                    tr(
                        app,
                        "搜索目录、会话或操作",
                        "Search folders, sessions or actions",
                    )
                };
                let (header, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), sp::BAR), Sense::hover());
                // Count the frame inset once at the outer edges of the dialog.
                let y = header.center().y - sp::MENU_INSET / 2.;
                icon(
                    ui.painter(),
                    pos2(header.left() + sp::ROW_INSET + sp::TREE_ICON / 2., y),
                    if source { "at-sign" } else { "search" },
                    sp::TREE_ICON,
                    c.muted,
                );
                let mut right = header.right() - sp::DETAIL_GAP - sp::HIT;
                if tool(
                    ui,
                    rect(right, y - sp::HIT / 2., sp::HIT, sp::HIT),
                    "x",
                    tr(app, "关闭", "Close"),
                    16.,
                    c,
                )
                .clicked()
                {
                    cancel = true;
                }
                let mut reset = self.first;
                if app.state.settings.hosts.len() > 1 && self.tab.is_none() {
                    right -= sp::PICKER_FILTER_WIDTH + sp::CONTROL_GAP;
                    let filter = rect(right, y - sp::HIT / 2., sp::PICKER_FILTER_WIDTH, sp::HIT);
                    let mut options = vec![(None, tr(app, "全部主机", "All hosts"))];
                    options.extend(
                        app.state
                            .settings
                            .hosts
                            .iter()
                            .filter(|h| !source || app.online(h.id))
                            .map(|h| (Some(h.id), h.label(&app.state.settings))),
                    );
                    let old = self.host;
                    crate::settings::choose(ui, filter, "host-filter", &mut self.host, &options);
                    reset |= old != self.host;
                }
                let x = header.left() + sp::ROW_INSET + sp::TREE_ICON + sp::CONTROL_GAP;
                let input = rect(
                    x,
                    y - sp::HIT / 2.,
                    (right - x - sp::CONTROL_GAP).max(1.),
                    sp::HIT,
                );
                let mut field = within(ui, input, "query");
                let edit = field.add_sized(
                    input.size(),
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text(hint)
                        .frame(false)
                        .font(FontId::proportional(16.))
                        .vertical_align(Align::Center),
                );
                if self.first {
                    edit.request_focus();
                    self.first = false;
                }
                if edit.changed() {
                    reset = true;
                }
                if reset {
                    self.cursor = 0;
                }
                let rows = self.items(app);
                let n = rows.len();
                let (submit, scroll) = if composing || egui::Popup::is_any_open(ctx) {
                    (false, false)
                } else {
                    self.navigate(ctx, &rows)
                };
                if (submit || edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
                    && let Some(item) = rows.get(self.cursor)
                {
                    choice = Some(item.choice);
                }
                ui.painter().rect_filled(
                    rect(header.left() - sp::MENU_INSET, header.bottom() - 1., w, 1.),
                    0,
                    c.line,
                );
                let mut area = ScrollArea::vertical()
                    .id_salt("matches")
                    .min_scrolled_height(h)
                    .max_height(h)
                    .auto_shrink([false, false]);
                if reset {
                    area = area.vertical_scroll_offset(0.);
                }
                area.show(ui, |ui| {
                    ui.add_space(sp::CONTROL_GAP);
                    for (i, item) in rows.iter().enumerate() {
                        if i == 0 || item.group != rows[i - 1].group {
                            if i > 0 {
                                ui.add_space(sp::PICKER_SECTION_GAP);
                            }
                            let (heading, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), sp::HIT),
                                Sense::hover(),
                            );
                            let p = ui.painter();
                            icon(
                                p,
                                heading.left_center()
                                    + vec2(sp::ROW_INSET + sp::TREE_ICON / 2., 0.),
                                if !matches!(item.choice, Choice::Action(_)) {
                                    "folder-open"
                                } else {
                                    "command"
                                },
                                16.,
                                c.muted,
                            );
                            let mut slot = heading.shrink2(vec2(sp::ROW_INSET, 0.));
                            slot.min.x += sp::TREE_ICON + sp::CONTROL_GAP;
                            label(p, slot, &item.group, 13., c.muted);
                        }
                        let y = ui.cursor().min.y;
                        if self.draw_item(ui, app, i, item, c) {
                            choice = Some(item.choice);
                        }
                        if scroll && self.cursor == i {
                            ui.scroll_to_rect(
                                rect(ui.cursor().min.x, y, ui.available_width(), sp::MENU_ROW),
                                None,
                            );
                        }
                    }
                    if rows.is_empty() {
                        let (area, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), h - 2. * sp::CONTROL_GAP),
                            Sense::hover(),
                        );
                        ui.painter().text(
                            area.center(),
                            Align2::CENTER_CENTER,
                            tr(app, "没有匹配项", "No matches"),
                            FontId::proportional(14.),
                            c.muted,
                        );
                    }
                    ui.add_space(sp::CONTROL_GAP);
                });
                let (mut footer, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), sp::ROW), Sense::hover());
                ui.painter().rect_filled(
                    rect(footer.left() - sp::MENU_INSET, footer.top(), w, 1.),
                    0,
                    c.line,
                );
                let count = if app.state.settings.zh() {
                    format!("{n} 项")
                } else {
                    format!("{n} results")
                };
                footer.max.y += sp::MENU_INSET;
                label(
                    ui.painter(),
                    footer.shrink2(vec2(sp::ROW_INSET, 0.)),
                    &count,
                    12.,
                    c.muted,
                );
                key_hints(
                    ui,
                    app,
                    footer,
                    c,
                    self.query.is_empty() && self.tab.is_none(),
                );
            });
        if cancel || modal.should_close() {
            app.focus = app.state.auto_focus_target();
            return true;
        }
        if let Some((id, anchor)) = self.menu {
            popup::open(app, anchor, popup::Target::Session(id));
            return true;
        }
        let Some(choice) = choice else {
            return false;
        };
        app.workspace_ui.close_tree();
        match choice {
            Choice::Pane(id) => {
                if let Some(source) = self.source {
                    if let Some(p) = app.state.panes.get_mut(&source) {
                        p.recipient = Some(id);
                    }
                    app.focus = Some(source);
                } else {
                    app.activate(id)
                }
            }
            Choice::Action("shortcuts") => {
                app.action("settings");
                app.settings_ui.open_shortcuts();
            }
            Choice::Project(id) => app.new_chat(Some(id), None, None),
            Choice::Selector(id) => app.activate(id),
            Choice::Action("new") => self.create(app, None),
            Choice::Action("resize") => {
                if let Some(id) = app.state.active
                    && let Some(layout) = app.layout()
                {
                    app.workspace_ui.resize = divider(&layout, id);
                    app.notice(tr(
                        app,
                        "方向键调整，回车平分，Esc 完成",
                        "Arrow keys to resize, Enter to equalize, Esc to finish",
                    ));
                }
            }
            Choice::Action(action) => {
                if let Some(kind) = Kind::parse(action) {
                    self.create(app, Some(kind));
                } else {
                    app.action(action)
                }
            }
        }
        true
    }
}

pub(super) fn show(ctx: &Context, app: &mut App, c: &Palette) {
    if let Some(mut picker) = app.workspace_ui.picker.take()
        && !picker.run(ctx, app, c)
    {
        app.workspace_ui.picker = Some(picker);
    }
}
