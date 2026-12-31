//! A new chat takes a slot in the layout before it owns a terminal.
use super::*;

#[cfg(windows)]
mod windows;

use crate::settings::{Chord, Program};

type Choice = (Program, Option<Chord>);

// Hover belongs to this pane, including when a different split has keyboard focus.
#[derive(Clone, Copy, Default)]
struct ChoicePointer {
    preview: Option<Choice>,
    keyboard_at: Option<Pos2>,
}

impl ChoicePointer {
    fn moved(&mut self, ui: &Ui) -> Option<Pos2> {
        let pos = ui.input(|i| {
            if i.pointer.any_down()
                || !i
                    .events
                    .iter()
                    .any(|e| matches!(e, egui::Event::PointerMoved(_)))
            {
                return None;
            }
            i.pointer.hover_pos()
        })?;
        // Measure from the last keystroke, not from the previous frame:
        // intentional slow movement must also return control to the mouse.
        if self
            .keyboard_at
            .is_some_and(|at| at.distance(pos) < sp::DETAIL_GAP)
        {
            return None;
        }
        self.keyboard_at = None;
        Some(pos)
    }
}

pub(super) fn empty(ui: &mut Ui, app: &mut App, stage: Rect, c: &Palette) {
    let Some(project) = app.state.current_project() else {
        popup::welcome(ui, app, stage, c);
        return;
    };
    let Some(space) = app.state.projects().find(|s| s.id == project) else {
        return;
    };
    // This is a centered empty-state prompt. It would peek out from
    // under the dialog when a sidebar shifts the workspace to the right.
    if app.workspace_ui.dialog.is_some()
        || app.workspace_ui.removal.is_some()
        || app.workspace_ui.picker.is_some()
    {
        return;
    }
    let center = stage.center() + vec2(0., BAR / 2.);
    let width = (stage.width() - 2. * sp::GUTTER).min(sp::CHOICE_WIDTH);
    let p = ui.painter();
    icon(
        p,
        center - vec2(0., sp::PROJECT_ROW),
        "folder-open",
        sp::HIT,
        c.muted,
    );
    for (dy, text, size, color) in [
        (-20., space.name.as_str(), 20., c.ink),
        (8., space.path.as_str(), 13., c.muted),
    ] {
        let box_ = Rect::from_center_size(center + vec2(0., dy), vec2(width, sp::GROUP_GAP));
        let w = p
            .layout_no_wrap(text.to_owned(), FontId::proportional(size), color)
            .size()
            .x;
        let mut area = box_;
        area.min.x += ((width - w) / 2.).max(0.);
        if draw_label(p, area, text, size, color).1 {
            ui.interact(box_, ui.id().with(("project", dy as i32)), Sense::hover())
                .on_hover_text(text);
        }
    }
    let button = Rect::from_center_size(
        center + vec2(0., sp::PROJECT_ROW),
        vec2(160., sp::FORM_HEIGHT),
    );
    if crate::dialog::Button::primary(tr(app, "新对话", "New chat"))
        .icon("square-pen")
        .at(ui, button, "project-chat")
        .clicked()
    {
        app.new_chat(Some(project), None, None);
    }
}

// The project and program rows share their leading icon, text and key columns.
fn columns(row: Rect, painter: &Painter, shortcut: Option<&str>) -> (Pos2, Rect, Rect) {
    let key_width = shortcut.map_or(sp::CHOICE_KEY_WIDTH, |s| {
        let text =
            painter.layout_no_wrap(s.into(), FontId::proportional(12.), egui::Color32::WHITE);
        (text.size().x + sp::ITEM_GAP)
            .max(sp::CHOICE_KEY_WIDTH)
            .min((row.width() * 0.48).max(sp::CHOICE_KEY_WIDTH))
    });
    let inner = row.shrink2(vec2(sp::CHOICE_INSET, 0.));
    let icon = inner.left_center() + vec2(sp::TREE_ICON / 2., 0.);
    let key = Rect::from_center_size(
        inner.right_center() - vec2(key_width / 2., 0.),
        vec2(key_width, sp::CHOICE_KEY_HEIGHT),
    );
    let label = Rect::from_min_max(
        inner.min + vec2(sp::TREE_ICON + sp::ITEM_GAP, 0.),
        pos2(key.left() - sp::ITEM_GAP, inner.bottom()),
    );
    (icon, label, key)
}

fn keycap(ui: &Ui, r: Rect, text: &str, c: &Palette) {
    let p = ui.painter();
    p.rect(r, sp::DETAIL_GAP, c.soft, (1., c.line), StrokeKind::Inside);
    let mut job =
        egui::text::LayoutJob::simple_singleline(text.into(), FontId::proportional(12.), c.muted);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width() - 2. * sp::DETAIL_GAP);
    let label = p.layout_job(job);
    if label.elided {
        ui.interact(r, ui.auto_id_with(("keycap", text)), Sense::hover())
            .on_hover_text(text);
    }
    p.galley(r.center() - label.size() / 2., label, c.muted);
}

fn header(
    ui: &mut Ui,
    app: &mut App,
    id: u64,
    area: Rect,
    leading: f32,
    multi: bool,
    c: &Palette,
) -> bool {
    let active = app.state.active == Some(id);
    let stroke = if multi {
        Stroke::new(
            1.0_f32,
            if active {
                c.accent.gamma_multiply(0.6)
            } else {
                c.line
            },
        )
    } else {
        Stroke::NONE
    };
    pane_surface(ui, area, c, stroke);
    if !active
        && !app.workspace_ui.session_pointer
        && !app.blocked()
        && pane_contains_pointer(ui, area)
        && ui.input(|i| i.pointer.primary_pressed())
    {
        app.activate(id);
    }
    let row = title_row(ui, area);
    let left = area.left() + sp::TITLE_INSET + leading;
    let close = title_action(row, area.right() - sp::TITLE_INSET);
    let mut right = close.left() - sp::TITLE_ACTION_GAP;
    if app.workspace_ui.stacked {
        let switch = title_action(row, right);
        right = switch.left() - sp::TITLE_ACTION_GAP;
        if tool(
            ui,
            switch,
            "list-tree",
            tr(app, "切换窗格", "Switch pane"),
            18.,
            c,
        )
        .clicked()
        {
            app.workspace_ui.picker = Some(picker::Picker::panes(id));
        }
    }
    let stride = sp::TITLE_HIT + sp::TITLE_ACTION_GAP;
    if !app.workspace_ui.stacked
        && right - left >= 2. * stride
        && let Some((glyph, hint)) = zoom_action(app, id)
    {
        let zoom = title_action(row, right);
        right -= stride;
        if tool(ui, zoom, glyph, hint, 16., c).clicked() {
            app.toggle_zoom(id);
            ui.ctx().request_repaint();
        }
    }
    let compact = right - left < 3. * stride + sp::GROUP_GAP;
    if !compact {
        for (axis, glyph, title) in [
            (Axis::Y, "rows", tr(app, "向下分屏", "Split down")),
            (Axis::X, "columns-2", tr(app, "向右分屏", "Split right")),
        ] {
            let button = title_action(row, right);
            right -= stride;
            if tool(ui, button, glyph, title, 18., c).clicked() {
                app.split(id, axis);
                ui.ctx().request_repaint();
            }
        }
    }
    let slot = Rect::from_min_max(
        pos2(left, row.top()),
        pos2(right - sp::CONTROL_GAP, row.bottom()),
    );
    let emphasis = crate::visual::fade(ui.ctx(), ui.id().with("selector-title"), active);
    title::show(ui, app, id, slot, emphasis, c);
    if ui.rect_contains_pointer(area)
        && !app.workspace_ui.session_pointer
        && ui.input(|i| i.pointer.secondary_clicked())
        && !app.blocked()
    {
        if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
            popup::open(app, popup::Anchor::Pointer(pos), popup::Target::Pane(id));
        }
    }
    tool(
        ui,
        close,
        "x",
        tr(app, "关闭会话窗口", "Close session window"),
        16.,
        c,
    )
    .clicked()
}

fn folder_row(
    ui: &mut Ui,
    pid: u64,
    name: &str,
    path: &str,
    folder_h: f32,
    browse: Option<(bool, bool)>,
    project_key: Option<&str>,
    c: &Palette,
) -> Response {
    let w = ui.available_width();
    let (selected, current) = browse.unwrap_or_default();
    let row = ui.allocate_space(vec2(w, folder_h)).1;
    let response = hit(ui, row, ("folder", pid));
    describe(ui, &response, &format!("{name} · {path}"));
    let hover = if crate::visual::motion::enabled(ui) {
        crate::visual::hover(&response)
    } else {
        f32::from(response.hovered() || response.has_focus())
    };
    let p = ui.painter();
    p.rect(
        row,
        sp::PROJECT_RADIUS,
        if selected {
            c.selected
        } else {
            c.canvas.lerp_to_gamma(c.hover, hover)
        },
        (1., if selected { c.accent } else { c.line }),
        StrokeKind::Inside,
    );
    let (lead, text, key) = columns(row, p, project_key);
    icon(
        p,
        lead,
        "folder-open",
        sp::TREE_ICON,
        c.muted.lerp_to_gamma(c.accent, hover),
    );
    let y = text.center().y;
    let x = text.left();
    let h = sp::TREE_ICON;
    label(p, rect(x, y - h, text.width(), h), name, 14., c.ink);
    label(
        p,
        rect(x, y + sp::DETAIL_GAP, text.width(), sp::BLOCK_GAP),
        path,
        12.,
        c.muted,
    );
    if browse.is_none() {
        if let Some(shortcut) = project_key {
            keycap(ui, key, shortcut, c);
        }
    } else if current {
        icon(p, key.center(), "check", 16., c.accent);
    }
    response.on_hover_text(path)
}

pub(super) fn show(
    ui: &mut Ui,
    app: &mut App,
    id: u64,
    area: Rect,
    leading: f32,
    multi: bool,
    c: &Palette,
) {
    let Some((s, _)) = app.state.locate(id) else {
        return;
    };
    let project = app.state.spaces[s].id;
    let host = app.state.spaces[s].host;
    let busy = app.launching.contains(&id);
    if header(ui, app, id, area, leading, multi, c) {
        app.close(id);
        ui.ctx().request_discard("close selector");
        return;
    }
    let active = app.state.active == Some(id);
    let projects: Vec<_> = app.state.projects().collect();
    let Some(index) = projects.iter().position(|s| s.id == project) else {
        return;
    };
    let pointer_id = ui.make_persistent_id(("choice-pointer", id, host));
    let mut pointer = ui
        .data(|d| d.get_temp::<ChoicePointer>(pointer_id))
        .unwrap_or_default();
    let local_windows = cfg!(windows) && host == 0;
    // The terminal is always present, even on an empty host or during discovery.
    let detected = if app.online(host) {
        app.agents(host)
    } else {
        &[]
    };
    let choices = app.state.settings.chat_choices(detected, host == 0);
    let hidden = !detected.is_empty()
        && choices
            .iter()
            .all(|(program, _)| program.kind() == Kind::Terminal);
    pointer.preview = pointer.preview.filter(|v| choices.contains(v));
    let find = |kind| {
        choices
            .iter()
            .copied()
            .find(|v| v.0 == Program::Standard(kind))
    };
    let mut choice = pointer
        .preview
        .or_else(|| find(app.state.selectors[&id]))
        .or_else(|| find(app.default_kind(host)))
        .unwrap_or(choices[0]);
    let project_key = app.state.settings.project_key();
    let mut admin = false;
    let mut keyboard_choice = None;
    let mut cursor = app.workspace_ui.folder_cursors.get(&id).map(|project| {
        projects
            .iter()
            .position(|s| s.id == *project)
            .unwrap_or(index)
    });
    let mut pick = None;
    let mut start = None;
    let mut add = false;
    let mut retry = false;
    let mut reveal_row = false;
    let keys = active && !app.blocked() && !busy && !egui::Popup::is_any_open(ui.ctx());
    if keys {
        let toggle_projects = project_key.is_some_and(|shortcut| {
            ui.input_mut(|i| {
                let Some(index) = i.events.iter().position(|e| {
                    matches!(e, egui::Event::Key {
                        key, modifiers, pressed: true, repeat: false, ..
                    } if Chord::from_event(*key, *modifiers) == shortcut)
                }) else {
                    return false;
                };
                i.events.remove(index);
                true
            })
        });
        let key = ui.input_mut(|i| {
            [
                Key::Equals,
                Key::Plus,
                Key::Escape,
                Key::ArrowDown,
                Key::ArrowUp,
                Key::Enter,
            ]
            .into_iter()
            .find(|k| i.consume_key(egui::Modifiers::NONE, *k))
        });
        match key {
            Some(Key::Equals | Key::Plus) if cursor.is_some() => add = true,
            _ if toggle_projects => {
                cursor = if cursor.is_some() { None } else { Some(index) };
                reveal_row = true;
            }
            Some(Key::Escape) => {
                if cursor.take().is_none() {
                    app.close(id);
                    ui.ctx().request_discard("close selector");
                    return;
                }
            }
            Some(Key::ArrowDown | Key::ArrowUp) => {
                let step = |i: usize, n: usize| {
                    if key == Some(Key::ArrowDown) {
                        (i + 1) % n
                    } else {
                        (i + n - 1) % n
                    }
                };
                if let Some(i) = cursor {
                    cursor = Some(step(i, projects.len()));
                } else {
                    let i = choices.iter().position(|v| *v == choice).unwrap();
                    choice = choices[step(i, choices.len())];
                    keyboard_choice = Some(choice);
                    pointer.preview = Some(choice);
                }
                reveal_row = true;
            }
            Some(Key::Enter) => {
                if let Some(i) = cursor {
                    pick = Some(projects[i].id);
                } else {
                    start = Some(choice);
                }
            }
            _ if cursor.is_none() => {
                start = ui.input_mut(|i| {
                    let (index, choice, elevated) =
                        i.events.iter().enumerate().find_map(|(index, ev)| {
                            let egui::Event::Key {
                                key,
                                pressed: true,
                                repeat: false,
                                modifiers,
                                ..
                            } = ev
                            else {
                                return None;
                            };
                            let elevated = local_windows && *modifiers == egui::Modifiers::SHIFT;
                            choices
                                .iter()
                                .copied()
                                .find(|(program, shortcut)| {
                                    if elevated {
                                        program.admin_key() == Some(*key)
                                    } else {
                                        *shortcut == Some(Chord::from_event(*key, *modifiers))
                                    }
                                })
                                .map(|choice| (index, choice, elevated))
                        })?;
                    i.events.remove(index);
                    admin = elevated;
                    Some(choice)
                });
            }
            _ => {}
        }
    }
    if reveal_row {
        pointer.keyboard_at = ui.input(|i| i.pointer.hover_pos());
    }
    let width = (area.width() - 2. * sp::CHOICE_INSET).min(sp::CHOICE_WIDTH);
    let height = area.height() - BAR;
    let row_gap = |(program, _): Choice| {
        if program == Program::Standard(Kind::Terminal) {
            sp::ITEM_GAP
        } else {
            sp::DETAIL_GAP
        }
    };
    let gaps: f32 = choices.iter().skip(1).copied().map(row_gap).sum();
    let choice_height = |folder, gap, row| folder + gap + row * choices.len() as f32 + gaps;
    let compact = height
        < choice_height(sp::PROJECT_ROW, sp::GROUP_GAP, sp::CHOICE_ROW)
            + 2. * sp::CHOICE_STATUS_HEIGHT;
    let row_h = if compact { sp::HIT } else { sp::CHOICE_ROW };
    let folder_h = if compact {
        sp::PROJECT_COMPACT_ROW
    } else {
        sp::PROJECT_ROW
    };
    let group_gap = if compact { sp::ITEM_GAP } else { sp::GROUP_GAP };
    // A local service outage affects all splits and has one window-level notice.
    let hint = if app.service_offline() {
        None
    } else if hidden {
        Some(tr(
            app,
            "此主机的智能体均已隐藏",
            "All agents on this host are hidden",
        ))
    } else {
        app.discovery_hint(host)
    };
    // Both views start at the same folder card. The heading sits above it,
    // and neither the project count nor a status message moves the card.
    let choices_h = choice_height(folder_h, group_gap, row_h);
    let browse = cursor.is_some();
    let view = if browse {
        motion::View::Projects
    } else {
        motion::View::Selector
    };
    view.enter(ui, app.workspace_ui.tab_opacity);
    let left = area.center().x - width / 2.;
    let content_top = area.top() + BAR;
    let top = content_top + ((height - choices_h) / 2.).max(sp::HIT + sp::DETAIL_GAP);
    if browse {
        let bar_top = (top - sp::HIT - sp::BLOCK_GAP).max(content_top);
        let (lead, text, trailing) =
            columns(rect(left, bar_top, width, sp::HIT), ui.painter(), None);
        let plus = Rect::from_center_size(trailing.center(), egui::Vec2::splat(sp::HIT));
        add |= tool(ui, plus, "plus", tr(app, "添加项目", "Add project"), 18., c).clicked();

        // Keep the icon and label on the card columns, with one hover and click target.
        let title = tr(app, "返回", "Back");
        let label_width = ui
            .painter()
            .layout_no_wrap(title.to_owned(), FontId::proportional(14.), c.ink)
            .size()
            .x;
        let mut slot = text;
        slot.min.x = lead.x - sp::TREE_ICON / 2.;
        slot.max.x = (text.left() + label_width.ceil()).min(text.right());
        let back = hit(ui, slot.expand2(vec2(sp::CONTROL_GAP, 0.)), "projects-back");
        describe(ui, &back, title);
        let hover = crate::visual::hover(&back);
        let color = c.muted.lerp_to_gamma(c.ink, hover);
        ui.painter()
            .rect_filled(back.rect, sp::RADIUS, c.hover.gamma_multiply(hover));
        navigation_label(ui.painter(), slot, "chevron-left", title, color, color);
        if back.clicked() {
            cursor = None;
            ui.ctx().request_repaint();
        }
    }
    let project_label = project_key.map(Chord::label);
    let content_h = if browse {
        let count = projects.len() as f32;
        count * folder_h + (count - 1.) * sp::PROJECT_ROW_GAP
    } else {
        choices_h + sp::CHOICE_STATUS_HEIGHT
    };
    let margin = if compact {
        sp::DETAIL_GAP
    } else {
        sp::BLOCK_GAP
    };
    let bottom = (top + content_h).min(area.bottom() - margin);
    let bounds = rect(left, top, width, (bottom - top).max(0.));
    let mut body = within(ui, bounds, ("choices", id));
    body.spacing_mut().item_spacing.y = 0.;
    if busy {
        body.disable();
    }
    ScrollArea::vertical()
        .id_salt(("choices", id, browse))
        .animated(false)
        .auto_shrink([false, false])
        .show(&mut body, |ui| {
            let w = ui.available_width();
            for (i, space) in projects.iter().enumerate() {
                if !browse && space.id != project {
                    continue;
                }
                if browse && i > 0 {
                    ui.add_space(sp::PROJECT_ROW_GAP);
                }
                let selected = cursor == Some(i);
                let path = app.project_path_label(space.host, &space.path);
                let response = folder_row(
                    ui,
                    space.id,
                    &space.name,
                    &path,
                    folder_h,
                    cursor.map(|_| (selected, i == index)),
                    if browse {
                        None
                    } else {
                        project_label.as_deref()
                    },
                    c,
                );
                let row = response.rect;
                if selected && reveal_row {
                    ui.scroll_to_rect(row, None);
                }
                if response.clicked() {
                    if browse {
                        pick = Some(space.id);
                    } else {
                        cursor = Some(index);
                        ui.ctx().request_repaint();
                    }
                }
            }
            if browse {
                return;
            }
            let highlight = ui.painter().add(egui::Shape::Noop);
            let options: Vec<_> = choices
                .iter()
                .copied()
                .enumerate()
                .map(|(i, item)| {
                    ui.add_space(if i == 0 { group_gap } else { row_gap(item) });
                    let row = ui.allocate_space(vec2(w, row_h)).1;
                    let response = hit(ui, row, ("agent", item));
                    describe(ui, &response, item.0.name(&app.state.settings));
                    (item, row, response)
                })
                .collect();
            // Resolve one target from the fixed rows. Neither the moving
            // highlight nor egui's hit slop in the gaps should select a row.
            if !reveal_row
                && !busy
                && !app.blocked()
                && !app.workspace_ui.session_pointer
                && start.is_none()
                && let Some(pos) = pointer.moved(ui)
                && let Some((k, _, _)) = options
                    .iter()
                    .find(|(_, row, response)| response.hovered() && row.contains(pos))
            {
                pointer.preview = Some(*k);
                choice = *k;
            }
            for (item @ (program, shortcut), row, response) in options {
                let k = program.kind();
                let name = item.0.name(&app.state.settings);
                let p = ui.painter();
                let selected = item == choice;
                if selected {
                    crate::visual::selection_background(
                        ui,
                        highlight,
                        Id::new((id, item)),
                        row,
                        if active { c.selected } else { c.soft },
                        crate::visual::SelectionMotion::Follow,
                    );
                }
                let shortcut_label = shortcut.map(Chord::label);
                let (lead, mut text, key) = columns(row, p, shortcut_label.as_deref());
                if local_windows && let Some(shortcut) = program.admin_key() {
                    let title = tr(app, "管理员", "Admin");
                    let label = if text.width() > 215. {
                        format!("{title} ↗  Shift+{}", shortcut.name())
                    } else {
                        format!("{title} ↗")
                    };
                    let font = FontId::proportional(12.);
                    let width = p
                        .layout_no_wrap(label.clone(), font.clone(), c.muted)
                        .size()
                        .x
                        + 12.;
                    let button = Rect::from_center_size(
                        text.right_center() - vec2(width / 2., 0.),
                        vec2(width, row.height().min(28.)),
                    );
                    text.max.x = button.left() - sp::DETAIL_GAP;
                    let hint = format!(
                        "{} (Shift+{})",
                        tr(
                            app,
                            "以管理员身份在新窗口打开",
                            "Open as administrator in a new window"
                        ),
                        shortcut.name()
                    );
                    let action = hit(ui, button, ("admin", shortcut));
                    describe(ui, &action, &hint);
                    if action.hovered() {
                        p.rect_filled(button, sp::RADIUS, c.hover);
                    }
                    p.text(
                        button.center(),
                        Align2::CENTER_CENTER,
                        label,
                        font,
                        if action.hovered() { c.accent } else { c.muted },
                    );
                    if action.on_hover_text(hint).clicked() {
                        admin = true;
                        start = Some(item);
                    }
                }
                crate::visual::agent_option(
                    p,
                    response.id,
                    lead,
                    k.icon(),
                    sp::TREE_ICON,
                    selected,
                );
                if draw_label(p, text, name, 14., c.ink).1 {
                    response.clone().on_hover_text(name);
                }
                if let Some(shortcut) = &shortcut_label {
                    keycap(ui, key, shortcut, c);
                }
                if selected && reveal_row {
                    ui.scroll_to_rect(row, None);
                }
                if response.clicked() {
                    admin = false;
                    start = Some(item);
                }
            }
            let status = if busy {
                Some(tr(app, "正在启动…", "Starting…"))
            } else {
                hint
            };
            if let Some(msg) = status {
                let mut row = ui.allocate_space(vec2(w, sp::CHOICE_STATUS_HEIGHT)).1;
                if !busy && !app.discovering(host) {
                    let action_width = if hidden { 76. } else { sp::CHOICE_ROW };
                    let control = rect(
                        row.right() - action_width,
                        row.top(),
                        action_width,
                        row.height(),
                    );
                    let r = hit(ui, control, "retry");
                    let title = if hidden {
                        tr(app, "管理", "Manage")
                    } else {
                        tr(app, "重试", "Retry")
                    };
                    describe(ui, &r, title);
                    ui.painter().text(
                        control.center(),
                        Align2::CENTER_CENTER,
                        title,
                        FontId::proportional(13.),
                        c.accent,
                    );
                    retry = r.clicked();
                    row.max.x = control.left() - sp::CONTROL_GAP;
                }
                if draw_label(ui.painter(), row, msg, 13., c.muted).1 {
                    ui.interact(row, ui.id().with("hint"), Sense::hover())
                        .on_hover_text(msg);
                }
            }
        });
    if start.is_some() {
        pointer = ChoicePointer::default();
    }
    ui.data_mut(|d| d.insert_temp(pointer_id, pointer));
    if active {
        if let Some(i) = cursor.filter(|_| pick.is_none()) {
            app.workspace_ui.folder_cursors.insert(id, projects[i].id);
        } else {
            app.workspace_ui.folder_cursors.remove(&id);
        }
    }
    if retry {
        if hidden {
            app.workspace_ui.close_tree();
            app.settings_open = true;
            app.settings_ui.open_agents();
            ui.ctx().request_repaint();
            return;
        }
        app.reconnect(host);
    }
    if app.state.active == Some(id) {
        if add {
            app.open_space(host);
        } else if let Some(next) = pick {
            if next != project {
                app.move_entry(id, next, None);
            }
        } else {
            if let Some((choice, _)) = start.or(keyboard_choice) {
                app.state.selectors.insert(id, choice.kind());
            }
            if let Some((program, _)) = start {
                let k = program.kind();
                if local_windows && let Some(shortcut) = program.admin_key() {
                    #[cfg(windows)]
                    windows::launch(app, id, shortcut, admin);
                    #[cfg(not(windows))]
                    let _ = (shortcut, admin);
                } else {
                    app.start_session(id, k, None);
                }
            }
        }
    }
}
