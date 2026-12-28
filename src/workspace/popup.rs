use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Target {
    Host(u64),
    Folder(u64),
    New(u64),
    Split(u64),
    Pane(u64),
}

pub(super) struct Menu {
    pub(super) target: Target,
    anchor: Rect,
    index: usize,
    axis: Axis,
    keyboard: bool,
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
        kind: Option<Kind>,
        first: bool,
    },
}

impl Dialog {
    pub(super) fn new(host: u64) -> Self {
        Self::for_kind(host, None)
    }
    pub(super) fn for_kind(host: u64, kind: Option<Kind>) -> Self {
        Self::Open {
            host,
            path: String::new(),
            kind,
            first: true,
        }
    }
}

fn inherited_path(app: &App, host: u64) -> String {
    app.state
        .active
        .and_then(|id| app.state.panes.get(&id))
        .filter(|p| p.host == host)
        .map(|p| p.cwd.clone())
        .unwrap_or_else(|| "~".to_owned())
}

pub(super) fn open(app: &mut App, anchor: Rect, target: Target) {
    if let Target::Pane(id) = target {
        mark_read(app, id);
    }
    if let Target::Host(id) = target {
        if app.online(id) {
            app.workspace_ui.open_space(id);
        } else {
            app.reconnect(id);
        }
        return;
    }
    let preferred = match target {
        Target::New(id) => app
            .state
            .spaces
            .iter()
            .find(|s| s.id == id)
            .map(|s| app.default_kind(s.host)),
        Target::Split(id) => app.state.panes.get(&id).map(|p| p.kind),
        _ => None,
    };
    app.workspace_ui.menu = Some(Menu {
        target,
        anchor,
        index: KINDS
            .iter()
            .position(|kind| Some(*kind) == preferred)
            .unwrap_or_default(),
        axis: Axis::X,
        keyboard: false,
    });
}

pub(super) fn rename(app: &mut App, target: Target) {
    let value = match target {
        Target::Pane(id) => app.state.panes.get(&id).map(|p| (id, p.title.clone())),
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

fn remember_choice(app: &mut App, host: u64, kind: Kind) {
    if kind != Kind::Terminal
        && let Some(h) = app.state.settings.hosts.iter_mut().find(|h| h.id == host)
        && h.agent.is_none()
    {
        h.agent = Some(kind);
    }
}

pub(super) fn create(app: &mut App, space: u64, kind: Kind) {
    if let Some(s) = app.state.spaces.iter().find(|s| s.id == space) {
        remember_choice(app, s.host, kind);
        app.workspace_ui.close_tree();
        app.new_tab(space, kind);
    }
}

pub(super) fn number(ctx: &Context) -> Option<usize> {
    ctx.input_mut(|i| {
        [Key::Num1, Key::Num2, Key::Num3, Key::Num4]
            .iter()
            .position(|&key| i.consume_key(egui::Modifiers::NONE, key))
    })
}

enum Action {
    Close(u64),
    Rename,
    View(u64),
    New(u64),
    Tab(u64, Kind),
    Divide(u64, Kind),
}

impl Menu {
    fn entries(&self, app: &App) -> Vec<(&'static str, &'static str, Action)> {
        match self.target {
            Target::Host(_) => vec![],
            Target::Pane(id) => {
                let Some(p) = app.state.panes.get(&id) else {
                    return vec![];
                };
                let mut out = Vec::new();
                if p.kind != Kind::Terminal {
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
                out.push(("pencil", tr(app, "重命名", "Rename"), Action::Rename));
                out.push(("x", tr(app, "关闭窗格", "Close pane"), Action::Close(id)));
                out
            }
            Target::Folder(id) => vec![
                ("plus", tr(app, "新建标签页", "New tab"), Action::New(id)),
                ("pencil", tr(app, "重命名", "Rename"), Action::Rename),
            ],
            Target::New(id) | Target::Split(id) => KINDS
                .into_iter()
                .map(|kind| {
                    (
                        kind.icon(),
                        kind_label(app, kind),
                        if matches!(self.target, Target::New(_)) {
                            Action::Tab(id, kind)
                        } else {
                            Action::Divide(id, kind)
                        },
                    )
                })
                .collect(),
        }
    }

    fn show(&mut self, ctx: &Context, app: &mut App, c: &Palette) -> bool {
        let items = self.entries(app);
        if items.is_empty() {
            return true;
        }
        let n = items.len();
        let split = matches!(self.target, Target::Split(_));
        let new = matches!(self.target, Target::New(_));
        let mut selected = None;
        if new {
            selected = number(ctx);
        }
        if let Target::New(id) = self.target
            && app.state.settings.action(ctx) == Some("new")
        {
            if let Some(s) = app.state.spaces.iter().find(|s| s.id == id) {
                if app.discovering(s.host) {
                    app.notice(tr(app, "正在检测智能体…", "Detecting agents…"));
                    return false;
                }
                create(app, id, app.default_kind(s.host));
            }
            return true;
        }
        ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
                self.index = (self.index + 1) % n;
                self.keyboard = true;
            }
            if i.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
                self.index = (self.index + n - 1) % n;
                self.keyboard = true;
            }
            if split {
                if i.consume_key(egui::Modifiers::NONE, Key::ArrowLeft) {
                    self.axis = Axis::X;
                    self.keyboard = true;
                }
                if i.consume_key(egui::Modifiers::NONE, Key::ArrowRight) {
                    self.axis = Axis::Y;
                    self.keyboard = true;
                }
            }
            if i.consume_key(egui::Modifiers::NONE, Key::Enter) {
                selected = Some(self.index);
            }
        });
        let screen = ctx.content_rect();
        let w = if split { 256. } else { 236. };
        let h = 2. * sp::MENU_INSET
            + n as f32 * sp::MENU_ROW
            + if new || split { sp::CONTROL_GAP } else { 0. };
        let x = if matches!(self.target, Target::New(_) | Target::Folder(_))
            || self.anchor.right() > screen.center().x
        {
            self.anchor.right() - w
        } else {
            self.anchor.left()
        };
        let y = if self.anchor.bottom() + sp::MENU_GAP + h < screen.bottom() {
            self.anchor.bottom() + sp::MENU_GAP
        } else {
            self.anchor.top() - h - sp::MENU_GAP
        };
        let origin = pos2(
            x.clamp(
                screen.left() + 12.,
                (screen.right() - w - 12.).max(screen.left() + 12.),
            ),
            y.max(screen.top() + 8.),
        );
        let mut preview = None;
        let area = egui::Area::new(Id::new("workspace-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(origin)
            .movable(false)
            .default_size(vec2(w, h));
        let modal = egui::Modal::new(Id::new("workspace-menu"))
            .area(area)
            .backdrop_color(Color32::TRANSPARENT)
            .frame(
                crate::visual::popup_frame(&ctx.style(), sp::MENU_INSET)
                    .corner_radius(16)
                    .fill(c.surface),
            )
            .show(ctx, |ui| {
                let start = ui.cursor().min;
                ui.set_min_size(vec2(w - 2. * sp::MENU_INSET, h - 2. * sp::MENU_INSET));
                let mut y = start.y;
                for (index, (glyph, title, item)) in items.iter().enumerate() {
                    if (new || split) && index == 3 {
                        ui.painter().rect_filled(
                            rect(start.x + 8., y + 4., w - 32., 1.),
                            0,
                            c.line,
                        );
                        y += 8.;
                    }
                    let row = rect(start.x, y, w - 2. * sp::MENU_INSET, sp::MENU_ROW);
                    let response = hit(ui, row, ("item", index));
                    if response.hovered() && ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                        self.index = index;
                        self.keyboard = false;
                    }
                    let highlighted = (response.hovered() && !self.keyboard)
                        || (self.keyboard && index == self.index);
                    let p = ui.painter();
                    p.rect_filled(
                        row,
                        8,
                        c.panel
                            .gamma_multiply(crate::visual::fade(ctx, response.id, highlighted)),
                    );
                    let center = row.left_center() + vec2(sp::ROW_INSET + sp::TREE_ICON / 2., 0.);
                    if new || split {
                        agent(p, center, glyph, 20., true);
                    } else {
                        icon(p, center, glyph, 18., c.muted);
                    }
                    label(
                        p,
                        rect(
                            row.left() + sp::ROW_INSET + sp::TREE_ICON + sp::ITEM_GAP,
                            y,
                            row.width() - if split { 124. } else { 60. },
                            36.,
                        ),
                        title,
                        14.,
                        if matches!(item, Action::Close(_)) {
                            c.negative
                        } else {
                            c.ink
                        },
                    );
                    if new && highlighted {
                        p.text(
                            row.right_center() - vec2(12., 0.),
                            Align2::RIGHT_CENTER,
                            index + 1,
                            FontId::proportional(12.),
                            c.muted,
                        );
                    }
                    if split {
                        for (axis, glyph, offset, hint) in [
                            (
                                Axis::X,
                                "columns-2",
                                72.,
                                tr(app, "向右分屏", "Split right"),
                            ),
                            (Axis::Y, "rows", 36., tr(app, "向下分屏", "Split down")),
                        ] {
                            let area = rect(row.right() - offset, y + 2., 32., 32.);
                            let r = hit(ui, area, (glyph, index)).on_hover_text(hint);
                            if r.hovered() {
                                self.axis = axis;
                                self.index = index;
                                self.keyboard = false;
                            }
                            let focus = r.hovered()
                                || (self.keyboard && self.index == index && self.axis == axis);
                            p.rect_filled(
                                area,
                                8,
                                c.selected
                                    .gamma_multiply(crate::visual::fade(ctx, r.id, focus)),
                            );
                            if focus {
                                preview = Some(axis);
                            }
                            icon(
                                p,
                                area.center(),
                                glyph,
                                18.,
                                if focus { c.accent } else { c.muted },
                            );
                            if r.clicked() {
                                self.axis = axis;
                                selected = Some(index);
                            }
                        }
                    }
                    if response.clicked() {
                        selected = Some(index);
                    }
                    y += sp::MENU_ROW;
                }
            });
        if let Some(axis) = preview
            && let Target::Split(id) = self.target
            && let Some((_, bounds)) = app.workspace_ui.pane_rects.iter().find(|(v, _)| *v == id)
        {
            let mut area = *bounds;
            match axis {
                Axis::X => area.min.x = area.center().x + 4.,
                Axis::Y => area.min.y = area.center().y + 4.,
            }
            let p = ctx.layer_painter(egui::LayerId::background());
            let area = area.shrink(4.);
            p.rect_filled(area, 12, c.accent.gamma_multiply(0.1));
            p.rect_stroke(area, 12, Stroke::new(1.0_f32, c.accent), StrokeKind::Inside);
        }
        if modal.should_close() {
            if !app.workspace_ui.sidebar_open() {
                app.focus = app.state.active;
            }
            return true;
        }
        let Some((_, _, action)) = selected.and_then(|i| items.get(i)) else {
            return false;
        };
        match *action {
            Action::Close(id) => app.close(id),
            Action::Rename => rename(app, self.target),
            Action::View(id) => app.toggle_view(id),
            Action::Tab(id, kind) => create(app, id, kind),
            Action::New(id) => open(app, self.anchor, Target::New(id)),
            Action::Divide(id, kind) => app.split(id, self.axis, kind),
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
        let width = if inline { ui.available_width() } else { 368. };
        ui.set_width(width);
        ui.spacing_mut().item_spacing = vec2(sp::CONTROL_GAP, 0.);
        let mut submit = false;
        let ready = match self {
            Dialog::Rename { value, first, .. } => {
                submit = editor(ui, value, first, tr(app, "名称", "Name"), width);
                !value.trim().is_empty()
            }
            Dialog::Open {
                host,
                path,
                kind,
                first,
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
                        *kind = None;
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
                ui.add_space(sp::FIELD_GAP);
                let agents = app.agents(*host);
                let detecting = app.discovering(*host);
                let selected = kind.unwrap_or_else(|| {
                    if detecting || !app.online(*host) {
                        app.host(*host).and_then(|h| h.agent).unwrap_or(Kind::Codex)
                    } else {
                        app.default_kind(*host)
                    }
                });
                ui.label(tr(app, "打开方式", "Open with"));
                ui.add_space(sp::CONTROL_GAP);
                let (area, _) =
                    ui.allocate_exact_size(vec2(width, sp::FORM_HEIGHT), Sense::hover());
                if let Some(chosen) = crate::settings::agent_selector(
                    ui,
                    area,
                    ("space-kind", *host),
                    selected,
                    &agents,
                    Some(kind_label(app, Kind::Terminal)),
                ) {
                    *kind = Some(chosen);
                }
                if detecting {
                    ui.label(tr(app, "正在检测智能体…", "Detecting agents…"));
                } else if !app.online(*host) || agents.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label(if app.online(*host) {
                            tr(app, "未检测到智能体", "No agents detected")
                        } else {
                            tr(app, "主机已断开", "Host disconnected")
                        });
                        if ui.link(tr(app, "重试", "Retry")).clicked() {
                            app.reconnect(*host);
                        }
                    });
                }
                app.online(*host)
                    && (!detecting || *kind == Some(Kind::Terminal))
                    && (selected == Kind::Terminal || agents.contains(&selected))
            }
        };
        ui.add_space(sp::GROUP_GAP);
        let title = if matches!(self, Dialog::Rename { .. }) {
            tr(app, "保存", "Save")
        } else if inline {
            tr(app, "打开工作空间", "Open workspace")
        } else {
            tr(app, "打开", "Open")
        };
        let size = if inline {
            vec2(width, sp::FORM_HEIGHT)
        } else {
            vec2(80., sp::FORM_HEIGHT)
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
                    .corner_radius(16)
                    .fill(c.surface),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                let title = if matches!(self, Dialog::Rename { .. }) {
                    tr(app, "重命名", "Rename")
                } else {
                    tr(app, "新建工作空间", "New workspace")
                };
                let (header, _) = ui.allocate_exact_size(vec2(368., 24.), Sense::hover());
                label(ui.painter(), header, title, 16., c.ink);
                let close =
                    Rect::from_center_size(header.right_center() - vec2(12., 0.), vec2(32., 32.));
                if tool(ui, close, "x", tr(app, "关闭", "Close"), 16., c).clicked() {
                    ui.close();
                }
                ui.add_space(sp::FIELD_GAP);
                self.form(ui, app, c, false)
            });
        if modal.should_close() {
            app.focus = app.state.active;
            return true;
        }
        let submit = modal.inner;
        if !submit {
            return false;
        }
        self.apply(app);
        true
    }

    fn apply(&self, app: &mut App) {
        match self {
            Dialog::Rename { id, value, .. } => app.rename(*id, value.trim().to_owned()),
            Dialog::Open {
                host, path, kind, ..
            } => {
                let kind = kind.unwrap_or_else(|| app.default_kind(*host));
                remember_choice(app, *host, kind);
                app.open(*host, path.trim().to_owned(), kind);
            }
        }
        app.workspace_ui.close_tree();
        app.focus = app.state.active;
    }
}

/// With no sessions open, show the same form directly in the workspace.
/// Sidebar actions and shortcuts focus it instead of opening a second copy.
pub(super) fn welcome(ui: &mut Ui, app: &mut App, stage: Rect, c: &Palette) {
    let mut form = app
        .workspace_ui
        .welcome
        .take()
        .filter(|dialog| matches!(dialog, Dialog::Open { host, .. } if app.host(*host).is_some()))
        .unwrap_or_else(|| Dialog::new(0));
    if matches!(app.workspace_ui.dialog, Some(Dialog::Open { .. }))
        && let Some(Dialog::Open { host, kind, .. }) = app.workspace_ui.dialog.take()
    {
        match &mut form {
            Dialog::Open {
                host: current,
                kind: selected,
                first,
                ..
            } if host == *current => {
                if kind.is_some() {
                    *selected = kind;
                }
                *first = true;
            }
            _ => form = Dialog::for_kind(host, kind),
        }
    }
    let multi = app.state.settings.hosts.len() > 1;
    let width = 376_f32.min(stage.width() - 48.);
    let height = if multi { 420. } else { 332. };
    let mut area = Rect::from_center_size(stage.center(), vec2(width, height));
    area.min.y = area.top().max(stage.top() + BAR);
    area.max.y = stage.bottom() - 8.;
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
                tr(app, "新建工作空间", "New workspace"),
                FontId::proportional(20.),
                c.ink,
            );
            ui.add_space(sp::FIELD_GAP);
            if form.form(ui, app, c, true) {
                form.apply(app);
            }
        });
    app.workspace_ui.welcome = Some(form);
}

pub(super) fn show(ctx: &Context, app: &mut App, c: &Palette) {
    if let Some(mut menu) = app.workspace_ui.menu.take() {
        if !menu.show(ctx, app, c) {
            app.workspace_ui.menu = Some(menu);
        }
    } else if let Some(mut dialog) = app.workspace_ui.dialog.take()
        && !dialog.show(ctx, app, c)
    {
        app.workspace_ui.dialog = Some(dialog);
    }
}
