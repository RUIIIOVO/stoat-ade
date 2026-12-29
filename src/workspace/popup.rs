use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Target {
    Host(u64),
    Folder(u64),
    New(u64),
    Session(u64),
    Pane(u64),
}

#[derive(Clone, Copy)]
pub(super) enum Anchor {
    Control(Rect),
    Pointer(Pos2),
}

impl From<Rect> for Anchor {
    fn from(rect: Rect) -> Self {
        Self::Control(rect)
    }
}

impl Anchor {
    fn origin(self, screen: Rect, size: egui::Vec2, right_align: bool) -> Pos2 {
        let bounds = screen.shrink(sp::OVERLAY_GAP);
        let gap = sp::MENU_GAP;
        let (x, y) = match self {
            Self::Pointer(point) => {
                // Keep the pointer outside the menu, flipping each axis independently.
                let x = if point.x + gap + size.x <= bounds.right() {
                    point.x + gap
                } else {
                    point.x - gap - size.x
                };
                let y = if point.y + gap + size.y <= bounds.bottom() {
                    point.y + gap
                } else {
                    point.y - gap - size.y
                };
                (x, y)
            }
            Self::Control(rect) => {
                let x = if right_align || rect.right() > screen.center().x {
                    rect.right() - size.x
                } else {
                    rect.left()
                };
                let below = rect.bottom() + gap;
                let y = if below + size.y <= bounds.bottom() {
                    below
                } else {
                    rect.top() - gap - size.y
                };
                (x, y)
            }
        };
        pos2(x, y)
            .max(bounds.min)
            .min((bounds.max - size).max(bounds.min))
    }
}

pub(super) struct Menu {
    pub(super) target: Target,
    anchor: Anchor,
    selection: Option<String>,
    index: usize,
    keyboard: bool,
}

pub(super) enum AfterAdd {
    Project,
    Chat(Option<Kind>),
    Select(u64),
}

pub(super) enum Dialog {
    Rename {
        id: u64,
        value: String,
        first: bool,
    },
    Open {
        host: u64,
        path: String,
        after: AfterAdd,
        first: bool,
    },
}

impl Dialog {
    pub(super) fn new(host: u64) -> Self {
        Self::adding(host, AfterAdd::Project)
    }
    pub(super) fn adding(host: u64, after: AfterAdd) -> Self {
        Self::Open {
            host,
            path: String::new(),
            after,
            first: true,
        }
    }
}

fn inherited_path(app: &App, host: u64) -> String {
    app.state
        .current_project()
        .and_then(|id| app.state.projects().find(|s| s.id == id && s.host == host))
        .map(|s| s.path.clone())
        .unwrap_or_else(|| "~".to_owned())
}

pub(super) fn open(app: &mut App, anchor: impl Into<Anchor>, target: Target) {
    if let Target::New(project) = target {
        app.new_chat(Some(project), None, None);
        return;
    }
    if let Target::Pane(id) | Target::Session(id) = target {
        mark_read(app, id);
    }
    if let Target::Host(id) = target {
        if app.online(id) {
            app.open_space(id);
        } else {
            app.reconnect(id);
        }
        return;
    }
    app.workspace_ui.menu = Some(Menu {
        target,
        anchor: anchor.into(),
        selection: None,
        index: 0,
        keyboard: false,
    });
}

pub(super) fn rename(app: &mut App, target: Target) {
    let value = match target {
        Target::Pane(id) | Target::Session(id) => app
            .state
            .panes
            .get(&id)
            .map(|p| (id, p.title.clone()))
            .or_else(|| {
                app.state
                    .selectors
                    .contains_key(&id)
                    .then(|| (id, app.state.selector_title(id).to_owned()))
            }),
        Target::Folder(id) => app
            .state
            .spaces
            .iter()
            .find(|s| s.id == id)
            .map(|s| (id, s.name.clone())),
        _ => None,
    };
    if let Some((id, value)) = value {
        app.workspace_ui.dialog = Some(Dialog::Rename {
            id,
            value,
            first: true,
        });
    }
}

pub(super) fn button(
    ui: &mut Ui,
    area: Rect,
    id: &str,
    title: &str,
    primary: bool,
    c: &Palette,
) -> bool {
    let r = hit(ui, area, id);
    describe(ui, &r, title);
    let p = ui.painter();
    p.rect_filled(area, 8, if primary { c.accent } else { c.panel });
    p.rect_filled(area, 8, crate::visual::tint(&r, c.hover));
    if r.has_focus() {
        p.rect_stroke(
            area.expand(2.),
            9,
            Stroke::new(1.0_f32, c.accent),
            StrokeKind::Outside,
        );
    }
    p.text(
        area.center(),
        Align2::CENTER_CENTER,
        title,
        FontId::proportional(14.),
        if primary { c.canvas } else { c.ink },
    );
    r.clicked()
}

#[derive(Clone, Copy)]
enum Action {
    CopySelection,
    Open(u64),
    Close(u64),
    Rename,
    View(u64),
    New(u64),
    Remove(u64),
    QuickSplit(u64, Axis),
    Reconnect(u64),
    Zoom(u64),
    Undock(u64),
}

impl Action {
    fn shortcut(self) -> Option<&'static str> {
        match self {
            Self::View(_) => Some("view"),
            Self::QuickSplit(_, Axis::X) => Some("right"),
            Self::QuickSplit(_, Axis::Y) => Some("down"),
            Self::Zoom(_) => Some("zoom"),
            Self::Close(_) => Some("close"),
            _ => None,
        }
    }

    fn group(self) -> u8 {
        match self {
            Self::QuickSplit(..) | Self::Zoom(_) | Self::Undock(_) => 1,
            Self::Open(_) | Self::Close(_) | Self::Remove(_) => 2,
            _ => 0,
        }
    }
}

impl WorkspaceUi {
    // The pane menu opens on press, before the transcript handles that frame.
    pub(crate) fn offer_copy(&mut self, id: u64, text: String) {
        if let Some(menu) = &mut self.menu
            && menu.target == Target::Pane(id)
            && matches!(menu.anchor, Anchor::Pointer(_))
        {
            menu.selection = Some(text);
        }
    }
}

type MenuItem = (&'static str, &'static str, Action);

impl Menu {
    fn split_actions(app: &App, id: u64, items: &mut Vec<MenuItem>) {
        if let Some((glyph, hint)) = zoom_action(app, id) {
            items.push((glyph, hint, Action::Zoom(id)));
            items.push((
                "external-link",
                tr(app, "移回独立标签页", "Move to separate tab"),
                Action::Undock(id),
            ));
        }
    }

    fn session_actions(&self, app: &App, id: u64) -> Vec<MenuItem> {
        let window = if app.state.closed.contains(&id) {
            (
                "external-link",
                tr(app, "打开会话窗口", "Open session window"),
                Action::Open(id),
            )
        } else {
            (
                "x",
                tr(app, "关闭会话窗口", "Close session window"),
                Action::Close(id),
            )
        };
        let mut actions = vec![window];
        if !app.launching.contains(&id) && (app.state.closed.contains(&id) || !app.empty_chat(id)) {
            actions.push((
                "trash",
                tr(app, "从侧边栏移除", "Remove from sidebar"),
                Action::Remove(id),
            ));
        }
        actions
    }

    fn entries(&self, app: &App) -> Vec<MenuItem> {
        match self.target {
            Target::Host(_) | Target::New(_) => vec![],
            Target::Session(id) | Target::Pane(id) if app.state.selectors.contains_key(&id) => {
                let mut actions = vec![
                    ("pencil", tr(app, "重命名", "Rename"), Action::Rename),
                    (
                        "columns-2",
                        tr(app, "向右分屏", "Split right"),
                        Action::QuickSplit(id, Axis::X),
                    ),
                    (
                        "rows",
                        tr(app, "向下分屏", "Split down"),
                        Action::QuickSplit(id, Axis::Y),
                    ),
                ];
                Self::split_actions(app, id, &mut actions);
                actions.push(("x", tr(app, "关闭窗口", "Close window"), Action::Close(id)));
                actions
            }
            Target::Session(id) | Target::Pane(id) => {
                let Some(p) = app.state.panes.get(&id) else {
                    return vec![];
                };
                let mut out = Vec::new();
                if self.selection.is_some() {
                    out.push((
                        "copy",
                        tr(app, "复制所选文字", "Copy selection"),
                        Action::CopySelection,
                    ));
                }
                out.push(("pencil", tr(app, "重命名", "Rename"), Action::Rename));
                if app.online(p.host) && p.kind != Kind::Terminal {
                    out.push(if p.cli {
                        (
                            "message-square",
                            tr(app, "切换为对话", "Show chat"),
                            Action::View(id),
                        )
                    } else {
                        (
                            "terminal",
                            tr(app, "切换为终端", "Show terminal"),
                            Action::View(id),
                        )
                    });
                }
                if app.online(p.host) {
                    out.push((
                        "columns-2",
                        tr(app, "向右分屏", "Split right"),
                        Action::QuickSplit(id, Axis::X),
                    ));
                    out.push((
                        "rows",
                        tr(app, "向下分屏", "Split down"),
                        Action::QuickSplit(id, Axis::Y),
                    ));
                }
                Self::split_actions(app, id, &mut out);
                if !app.online(p.host) {
                    out.push((
                        "rotate-ccw",
                        tr(app, "重新连接", "Reconnect"),
                        Action::Reconnect(p.host),
                    ));
                }
                if matches!(self.target, Target::Session(_)) {
                    out.extend(self.session_actions(app, id));
                }
                out
            }
            Target::Folder(id) => vec![
                ("square-pen", tr(app, "新对话", "New chat"), Action::New(id)),
                ("pencil", tr(app, "重命名", "Rename"), Action::Rename),
                (
                    "trash",
                    tr(app, "移除项目", "Remove project"),
                    Action::Remove(id),
                ),
            ],
        }
    }

    fn show(&mut self, ui: &Ui, app: &mut App, bounds: Rect, rail: f32, c: &Palette) -> bool {
        let ctx = ui.ctx();
        let mut items = self.entries(app);
        if let Target::Pane(id) = self.target {
            // Right-click only offers context-specific actions and controls
            // that may have been elided in a narrow split.
            let narrow = app
                .workspace_ui
                .pane_rects
                .iter()
                .any(|(pane, area)| *pane == id && area.width() <= 440.);
            items.retain(|(_, _, action)| match action {
                Action::CopySelection | Action::Undock(_) | Action::Reconnect(_) => true,
                Action::QuickSplit(..) | Action::Zoom(_) | Action::View(_) => narrow,
                _ => false,
            });
        }
        if items.is_empty() {
            return true;
        }
        let n = items.len();
        self.index = self.index.min(n - 1);
        let pane = matches!(self.target, Target::Pane(_) | Target::Session(_));
        let mut selected = if pane {
            app.state.settings.action(ctx).and_then(|key| {
                items
                    .iter()
                    .position(|(_, _, action)| action.shortcut() == Some(key))
            })
        } else {
            None
        };
        ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
                self.index = (self.index + 1) % n;
                self.keyboard = true;
            }
            if i.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
                self.index = (self.index + n - 1) % n;
                self.keyboard = true;
            }
            if i.consume_key(egui::Modifiers::NONE, Key::Enter) {
                selected = Some(self.index);
            }
        });
        let screen = ctx.content_rect();
        let row_height = sp::MENU_ROW;
        let measure = |name: &str, size| {
            ui.painter()
                .layout_no_wrap(name.to_owned(), FontId::proportional(size), c.ink)
                .size()
                .x
        };
        let preferred = if n <= 2 {
            sp::SESSION_MENU_MIN
        } else {
            sp::SESSION_MENU_WIDTH
        };
        let base = 2. * (sp::MENU_INSET + sp::ROW_INSET) + sp::SESSION_MENU_ICON + sp::ITEM_GAP;
        let needed = items
            .iter()
            .map(|(_, title, action)| {
                let key = action
                    .shortcut()
                    .map(|binding| app.state.settings.key(binding))
                    .unwrap_or_default();
                base + measure(title, 14.)
                    + if key.is_empty() {
                        0.
                    } else {
                        sp::GROUP_GAP + measure(&key, 12.)
                    }
            })
            .fold(preferred, f32::max);
        let w = sp::ceil_to_grid(needed).min(screen.width() - 2. * sp::OVERLAY_GAP);
        let divider = |i: usize| i > 0 && items[i - 1].2.group() != items[i].2.group();
        let gaps = (0..n).filter(|i| divider(*i)).count();
        let h =
            2. * sp::MENU_INSET + n as f32 * row_height + gaps as f32 * sp::SESSION_MENU_DIVIDER;
        let origin =
            self.anchor
                .origin(screen, vec2(w, h), matches!(self.target, Target::Folder(_)));
        let mut preview = None;
        let area = egui::Area::new(Id::new("workspace-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(origin)
            .constrain(false)
            .movable(false)
            .default_size(vec2(w, h));
        let modal = egui::Modal::new(Id::new("workspace-menu"))
            .area(area)
            .backdrop_color(Color32::TRANSPARENT)
            .frame(
                crate::visual::popup_frame(&ctx.style(), sp::MENU_INSET)
                    .corner_radius(sp::SESSION_MENU_RADIUS)
                    .fill(c.surface),
            )
            .show(ctx, |ui| {
                let start = ui.cursor().min;
                ui.set_min_size(vec2(w - 2. * sp::MENU_INSET, h - 2. * sp::MENU_INSET));
                let mut y = start.y;
                for (index, (glyph, title, item)) in items.iter().enumerate() {
                    if divider(index) {
                        ui.painter().rect_filled(
                            rect(
                                start.x + sp::CONTROL_GAP,
                                y + sp::SESSION_MENU_DIVIDER / 2.,
                                w - 2. * (sp::MENU_INSET + sp::CONTROL_GAP),
                                1.,
                            ),
                            0,
                            c.line,
                        );
                        y += sp::SESSION_MENU_DIVIDER;
                    }
                    let row = rect(start.x, y, w - 2. * sp::MENU_INSET, row_height);
                    let response = hit(ui, row, ("item", index, glyph));
                    describe(ui, &response, title);
                    if response.hovered() && ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                        self.index = index;
                        self.keyboard = false;
                    }
                    let highlighted = (response.hovered() && !self.keyboard)
                        || (self.keyboard && index == self.index);
                    if highlighted && let Action::QuickSplit(id, axis) = *item {
                        preview = Some((id, axis));
                    }
                    let p = ui.painter();
                    let destructive = matches!(item, Action::Remove(_));
                    let tint = if destructive {
                        c.negative.gamma_multiply(0.12)
                    } else {
                        c.hover
                    };
                    p.rect_filled(
                        row,
                        8,
                        tint.gamma_multiply(crate::visual::fade(ctx, response.id, highlighted)),
                    );
                    let center =
                        row.left_center() + vec2(sp::ROW_INSET + sp::SESSION_MENU_ICON / 2., 0.);
                    icon(
                        p,
                        center,
                        glyph,
                        sp::SESSION_MENU_ICON,
                        if destructive { c.negative } else { c.muted },
                    );
                    let mut end = row.right() - sp::ROW_INSET;
                    if let Some(binding) = item.shortcut() {
                        let key = app.state.settings.key(binding);
                        if !key.is_empty() {
                            let hint = p.text(
                                pos2(end, row.center().y),
                                Align2::RIGHT_CENTER,
                                key,
                                FontId::proportional(12.),
                                c.muted,
                            );
                            end = hint.left() - sp::GROUP_GAP;
                        }
                    }
                    let left = row.left() + sp::ROW_INSET + sp::SESSION_MENU_ICON + sp::ITEM_GAP;
                    label(
                        p,
                        rect(left, y, end - left, row_height),
                        title,
                        14.,
                        if destructive { c.negative } else { c.ink },
                    );
                    if response.clicked() {
                        selected = Some(index);
                    }
                    y += row_height;
                }
            });
        if let Some((id, axis)) = preview
            && app
                .workspace_ui
                .pane_rects
                .iter()
                .any(|(pane, _)| *pane == id)
            && let Some((plan, pane)) = app.state.split_preview(id, axis)
            && let Some(area) = dock::slot(app, &plan, pane, bounds, rail)
        {
            let p = ctx.layer_painter(egui::LayerId::background());
            p.rect_filled(area, sp::RADIUS_PANEL, c.accent.gamma_multiply(0.1));
            p.rect_stroke(
                area,
                sp::RADIUS_PANEL,
                Stroke::new(1.0_f32, c.accent),
                StrokeKind::Inside,
            );
        }
        if modal.backdrop_response.secondary_clicked() {
            if let Some(point) = modal.backdrop_response.interact_pointer_pos()
                && !app.workspace_ui.drawer
                && let Some(&(id, _)) = app
                    .workspace_ui
                    .pane_rects
                    .iter()
                    .find(|(_, bounds)| bounds.contains(point))
            {
                app.workspace_ui.close_tree();
                app.activate(id);
                open(app, Anchor::Pointer(point), Target::Pane(id));
            }
            ctx.request_repaint();
            return true;
        }
        if modal.should_close() {
            if !app.workspace_ui.sidebar_open() {
                app.focus = app.state.auto_focus_target();
            }
            return true;
        }
        let Some((_, _, action)) = selected.and_then(|i| items.get(i)) else {
            return false;
        };
        match *action {
            Action::CopySelection => {
                if let Some(text) = self.selection.take() {
                    ctx.copy_text(text);
                }
            }
            Action::Open(id) => app.activate(id),
            Action::Close(id) => app.close(id),
            Action::Reconnect(host) => app.reconnect(host),
            Action::Rename => rename(app, self.target),
            Action::View(id) => {
                app.workspace_ui.close_tree();
                app.toggle_view(id);
            }
            Action::Undock(id) => {
                if app.state.undock_pane(id) {
                    app.workspace_ui.close_tree();
                    app.activate(id);
                    ctx.request_repaint();
                }
            }
            Action::Zoom(id) => {
                app.workspace_ui.close_tree();
                app.toggle_zoom(id);
            }
            Action::QuickSplit(id, axis) => app.split(id, axis),
            Action::New(id) => app.new_chat(Some(id), None, None),
            Action::Remove(id) => {
                app.workspace_ui.close_tree();
                app.workspace_ui.removal = Some(removal::Pending::new(id));
                ctx.request_repaint();
            }
        }
        true
    }
}

fn editor(ui: &mut Ui, text: &mut String, first: &mut bool, hint: &str, width: f32) -> bool {
    let area = ui.allocate_space(vec2(width, sp::FORM_HEIGHT)).1;
    let result = crate::settings::edit_field(
        ui,
        area,
        egui::TextEdit::singleline(text).hint_text(hint),
        false,
    );
    if *first {
        result.request_focus();
        *first = false;
    }
    result.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}

impl Dialog {
    fn form(&mut self, ui: &mut Ui, app: &mut App, c: &Palette, inline: bool) -> bool {
        let first = match self {
            Dialog::Open { first, .. } | Dialog::Rename { first, .. } => *first,
        };
        if ui.is_enabled() {
            guard_ime(ui.ctx(), Id::new("workspace-dialog-ime"), first);
        }
        let width = if inline {
            ui.available_width()
        } else {
            sp::DIALOG_WIDTH
        };
        ui.set_width(width);
        ui.spacing_mut().item_spacing = vec2(sp::CONTROL_GAP, 0.);
        let mut submit = false;
        let ready = match self {
            Dialog::Rename { value, first, .. } => {
                submit = editor(ui, value, first, tr(app, "名称", "Name"), width);
                !value.trim().is_empty()
            }
            Dialog::Open {
                host, path, first, ..
            } => {
                if *first && path.is_empty() {
                    *path = inherited_path(app, *host);
                }
                if app.state.settings.hosts.len() > 1 {
                    ui.label(tr(app, "主机", "Host"));
                    ui.add_space(sp::CONTROL_GAP);
                    let area = ui.allocate_space(vec2(width, sp::FORM_HEIGHT)).1;
                    let settings = &app.state.settings;
                    let hosts: Vec<_> = settings
                        .hosts
                        .iter()
                        .map(|h| (h.id, h.label(settings)))
                        .collect();
                    let old = *host;
                    crate::settings::choose(ui, area, "space-host", host, &hosts);
                    if old != *host {
                        *path = inherited_path(app, *host);
                    }
                    ui.add_space(sp::FIELD_GAP);
                }
                ui.label(tr(app, "工作目录", "Directory"));
                ui.add_space(sp::CONTROL_GAP);
                ui.horizontal(|ui| {
                    let local = *host == 0;
                    submit = editor(
                        ui,
                        path,
                        first,
                        "~",
                        width - if local { 72. + sp::CONTROL_GAP } else { 0. },
                    );
                    if local {
                        let browse = ui.allocate_space(vec2(72., sp::FORM_HEIGHT)).1;
                        if button(
                            ui,
                            browse,
                            "browse-dir",
                            tr(app, "选择", "Browse"),
                            false,
                            c,
                        ) && let Some(dir) = rfd::FileDialog::new().pick_folder()
                        {
                            *path = dir.to_string_lossy().into_owned();
                        }
                    }
                });
                !path.trim().is_empty()
            }
        };
        ui.add_space(sp::DIALOG_ACTION_GAP);
        let title = if matches!(self, Dialog::Rename { .. }) {
            tr(app, "保存", "Save")
        } else {
            tr(app, "添加项目", "Add project")
        };
        let size = if inline {
            vec2(width, sp::FORM_HEIGHT)
        } else {
            vec2(104., sp::FORM_HEIGHT)
        };
        let primary = |ui: &mut Ui| {
            let area = ui.allocate_space(size).1;
            button(ui, area, "submit-workspace", title, true, c)
        };
        if inline {
            submit |= ui.add_enabled_ui(ready, primary).inner;
        } else {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    submit |= ui.add_enabled_ui(ready, primary).inner;
                    let area = ui.allocate_space(size).1;
                    if button(
                        ui,
                        area,
                        "cancel-workspace",
                        tr(app, "取消", "Cancel"),
                        false,
                        c,
                    ) {
                        ui.close();
                    }
                });
            });
        }
        submit && ready
    }

    fn show(&mut self, ctx: &Context, app: &mut App, c: &Palette) -> bool {
        let modal = egui::Modal::new(Id::new("workspace-dialog"))
            .backdrop_color(Color32::from_black_alpha(48))
            .frame(
                crate::visual::popup_frame(&ctx.style(), sp::DIALOG_INSET)
                    .corner_radius(sp::RADIUS_DIALOG)
                    .fill(c.surface),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                let title = if matches!(self, Dialog::Rename { .. }) {
                    tr(app, "重命名", "Rename")
                } else {
                    tr(app, "添加项目", "Add project")
                };
                let (header, _) = ui
                    .allocate_exact_size(vec2(sp::DIALOG_WIDTH, sp::DIALOG_HEADER), Sense::hover());
                label(ui.painter(), header, title, 16., c.ink);
                let close = Rect::from_center_size(
                    header.right_center() - vec2(sp::DIALOG_HEADER / 2., 0.),
                    egui::Vec2::splat(sp::HIT),
                );
                if tool(ui, close, "x", tr(app, "关闭", "Close"), 16., c).clicked() {
                    ui.close();
                }
                ui.add_space(sp::FIELD_GAP);
                self.form(ui, app, c, false)
            });
        if modal.should_close() {
            app.focus = app.state.auto_focus_target();
            return true;
        }
        let submit = modal.inner;
        if !submit {
            return false;
        }
        self.apply(app)
    }

    fn apply(&self, app: &mut App) -> bool {
        match self {
            Dialog::Rename { id, value, .. } => app.rename(*id, value.trim().to_owned()),
            Dialog::Open {
                host, path, after, ..
            } => {
                let selector = match *after {
                    AfterAdd::Select(id) => Some(id),
                    _ => None,
                };
                if !app.add_project(*host, path.trim().to_owned(), selector) {
                    return false;
                }
                app.workspace_ui.folder_cursor = None;
                if let AfterAdd::Chat(kind) = *after {
                    app.new_chat(None, kind, None);
                }
            }
        }
        app.workspace_ui.close_tree();
        app.focus = app.state.auto_focus_target();
        true
    }
}

/// With no projects, show the same form directly in the workspace.
/// Sidebar actions and shortcuts focus it instead of opening a second copy.
pub(super) fn welcome(ui: &mut Ui, app: &mut App, stage: Rect, c: &Palette) {
    let mut form = app
        .workspace_ui
        .welcome
        .take()
        .filter(|dialog| matches!(dialog, Dialog::Open { host, .. } if app.host(*host).is_some()))
        .unwrap_or_else(|| Dialog::new(0));
    if matches!(app.workspace_ui.dialog, Some(Dialog::Open { .. })) {
        form = app.workspace_ui.dialog.take().unwrap();
    }
    let multi = app.state.settings.hosts.len() > 1;
    let width = sp::DIALOG_WIDTH.min(stage.width() - 2. * sp::GUTTER);
    let height = if multi { 332. } else { 244. };
    let mut area = Rect::from_center_size(stage.center(), vec2(width, height));
    area.min.y = area.top().max(stage.top() + BAR);
    area.max.y = stage.bottom() - sp::GUTTER;
    let mut body = within(ui, area, "workspace-start");
    body.spacing_mut().item_spacing.y = 0.;
    if app.workspace_ui.blocked() {
        body.disable();
    }
    ScrollArea::vertical()
        .scroll_source(egui::scroll_area::ScrollSource {
            drag: false,
            ..Default::default()
        })
        .auto_shrink([false, false])
        .show(&mut body, |ui| {
            let (header, _) = ui.allocate_exact_size(vec2(width, 76.), Sense::hover());
            icon(
                ui.painter(),
                header.center_top() + vec2(0., 20.),
                "stoat",
                40.,
                Color32::WHITE,
            );
            ui.painter().text(
                header.center_bottom(),
                Align2::CENTER_BOTTOM,
                tr(app, "添加项目", "Add project"),
                FontId::proportional(20.),
                c.ink,
            );
            ui.add_space(sp::FIELD_GAP);
            if form.form(ui, app, c, true) {
                form.apply(app);
            }
        });
    app.workspace_ui.welcome = app.state.current_project().is_none().then_some(form);
}

pub(super) fn show(ui: &Ui, app: &mut App, bounds: Rect, rail: f32, c: &Palette) {
    if let Some(mut menu) = app.workspace_ui.menu.take() {
        if !menu.show(ui, app, bounds, rail, c) {
            app.workspace_ui.menu = Some(menu);
        }
    } else if let Some(mut dialog) = app.workspace_ui.dialog.take()
        && !dialog.show(ui.ctx(), app, c)
    {
        app.workspace_ui.dialog = Some(dialog);
    }
}
