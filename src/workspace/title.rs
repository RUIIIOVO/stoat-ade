//! A pane title is an inline editor. The unused title strip remains draggable.
use super::*;

pub(super) struct Edit {
    id: u64,
    value: String,
    original: String,
    first: bool,
    commit: Option<bool>,
}

fn editor(ui: &mut Ui, edit: &mut Edit, area: Rect, c: &Palette) {
    let key = Id::new(("edit-title", edit.id));
    let composing = guard_ime(ui.ctx(), key, edit.first);
    let cancel = !composing && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
    let enter = !composing && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
    let mut field = within(ui, area, "title-field");
    field.painter().rect(
        area,
        sp::RADIUS,
        c.surface,
        (1., c.accent),
        StrokeKind::Inside,
    );
    let mut output = egui::TextEdit::singleline(&mut edit.value)
        .id(key)
        .font(FontId::proportional(14.))
        .frame(false)
        .margin(egui::Margin::symmetric(sp::TITLE_LABEL_INSET as i8, 0))
        .vertical_align(Align::Center)
        .desired_width(area.width())
        .min_size(area.size())
        .show(&mut field);
    if edit.first {
        output.response.request_focus();
        output
            .state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(edit.value.chars().count()),
            )));
        output.state.store(ui.ctx(), key);
        edit.first = false;
    } else if cancel || enter || (!composing && output.response.lost_focus()) {
        edit.commit = Some(!cancel);
        output.response.surrender_focus();
    }
}

// Defer the handoff until after the terminal, composer and chat picker have
// processed the frame. Return and Escape belong only to the editor.
pub(super) fn finish(ui: &Ui, app: &mut App) {
    let Some(edit) = app.workspace_ui.title_edit.as_ref() else {
        return;
    };
    let visible = app
        .workspace_ui
        .pane_rects
        .iter()
        .any(|(id, _)| *id == edit.id);
    if visible && edit.commit.is_none() && !app.settings_open {
        return;
    }
    let edit = app.workspace_ui.title_edit.take().unwrap();
    let value = edit.value.trim();
    if edit.commit != Some(false) && !value.is_empty() && value != edit.original {
        app.rename(edit.id, value.to_owned());
    }
    if app.state.active == Some(edit.id) && !app.blocked() {
        app.focus = app.state.auto_focus_target();
    }
    ui.ctx().request_repaint();
}

pub(super) fn show(ui: &mut Ui, app: &mut App, id: u64, slot: Rect, emphasis: f32, c: &Palette) {
    if !slot.is_positive() {
        return;
    }
    let mid = slot.center().y;
    let pad = sp::TITLE_LABEL_INSET;
    let height = sp::TITLE_HIT.min(slot.height());
    let pane = app.state.panes.get(&id);
    let active = app.state.active == Some(id);
    let lead = sp::TITLE_ICON + sp::ITEM_GAP;
    let show_icon = slot.width() >= lead + 2. * pad + sp::GROUP_GAP;
    let color = c.muted.lerp_to_gamma(c.ink, emphasis);
    let icon_color = c.muted.lerp_to_gamma(c.accent, emphasis);
    if let Some(edit) = app
        .workspace_ui
        .title_edit
        .as_mut()
        .filter(|edit| edit.id == id)
    {
        let left = slot.left() + if show_icon { lead } else { 0. };
        let field = rect(
            left,
            mid - height / 2.,
            (slot.right() - left).min(sp::CHOICE_WIDTH),
            height,
        );
        if show_icon {
            let center = slot.left_center() + vec2(pad + sp::TITLE_ICON / 2., 0.);
            if let Some(p) = pane {
                agent(ui.painter(), center, p.kind.icon(), sp::TITLE_ICON, active);
            } else {
                icon(
                    ui.painter(),
                    center,
                    "square-pen",
                    sp::TREE_ICON,
                    icon_color,
                );
            }
        }
        editor(ui, edit, field, c);
        drag_title(
            ui,
            rect(field.right(), slot.top(), slot.right() - field.right(), BAR),
        );
        return;
    }

    let movable = !app.workspace_ui.stacked
        && app.state.zoom.is_none()
        && app.state.is_split(id)
        && !app.launching.contains(&id);
    let grip = movable && slot.width() >= sp::TITLE_HIT + sp::HIT + sp::DETAIL_GAP;
    let title_width = slot.width() - if grip { sp::HIT + sp::DETAIL_GAP } else { 0. };
    let name = pane.map_or_else(
        || app.state.selector_title(id).to_owned(),
        |p| app.workspace_ui.title(p),
    );
    let host = pane
        .filter(|p| p.host != 0)
        .map_or_else(String::new, |p| host_label(app, p.host).to_owned());
    let measure = |text: &str, size| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), FontId::proportional(size), color)
            .size()
            .x
    };
    let stacked = !host.is_empty() && ui.max_rect().width() <= 440.;
    let icon_only = title_width < lead + 2. * pad + sp::GROUP_GAP;
    let pencil = sp::TITLE_TRAILING + sp::CONTROL_GAP;
    let name_width = measure(&name, 14.);
    let show_pencil = title_width
        >= 2. * pad
            + lead
            + pencil
            + if grip {
                name_width.max(sp::GROUP_GAP)
            } else {
                sp::GROUP_GAP
            };
    let reserve = if show_pencil { pencil } else { 0. };
    let available = (title_width - 2. * pad - lead - reserve).max(0.);
    let host_width = if !stacked && !host.is_empty() && available >= 2. * sp::GROUP_GAP {
        (measure(&host, 14.) + sp::ITEM_GAP).min(available * 0.4)
    } else {
        0.
    };
    let text_width =
        sp::ceil_to_grid(name_width.max(if stacked { measure(&host, 12.) } else { 0. }))
            .min(available - host_width);
    let width = if icon_only {
        sp::TITLE_HIT.min(title_width)
    } else {
        2. * pad + lead + text_width + host_width + reserve
    };
    let height = if stacked && !icon_only {
        sp::TITLE_STACK_HEIGHT.min(slot.height())
    } else {
        height
    };
    let button = rect(slot.left(), mid - height / 2., width, height);
    let response = if movable {
        dock::drag_source(
            ui,
            &mut app.workspace_ui,
            button,
            "rename-title",
            dock::Session::Pane(id),
        )
    } else {
        hit(ui, button, "rename-title")
    };
    let hint = tr(app, "重命名标题", "Click to rename");
    describe(ui, &response, &format!("{name} · {hint}"));
    let hot = crate::visual::hover(&response);
    let painter = ui
        .painter()
        .with_clip_rect(button.intersect(ui.clip_rect()));
    painter.rect_filled(button, sp::RADIUS, c.hover.gamma_multiply(hot));
    let center = if icon_only {
        button.center()
    } else {
        button.left_center() + vec2(pad + sp::TITLE_ICON / 2., 0.)
    };
    let mut clipped = icon_only;
    if let Some(p) = pane {
        agent(&painter, center, p.kind.icon(), sp::TITLE_ICON, active);
        if !icon_only {
            let start = button.left() + pad + lead;
            let label_area = rect(
                start,
                mid - if stacked { 18. } else { 10. },
                text_width,
                20.,
            );
            clipped |= draw_label(&painter, label_area, &name, 14., color).1;
            if stacked {
                clipped |= draw_label(
                    &painter,
                    rect(start, mid + 2., text_width, 16.),
                    &host,
                    12.,
                    c.muted,
                )
                .1;
            } else if host_width > 0. {
                let info = rect(
                    start + text_width + sp::ITEM_GAP,
                    mid - 10.,
                    host_width - sp::ITEM_GAP,
                    20.,
                );
                clipped |= draw_label(&painter, info, &host, 14., c.muted).1;
            } else {
                clipped |= !host.is_empty();
            }
        }
    } else if icon_only {
        icon(&painter, center, "square-pen", sp::TREE_ICON, icon_color);
    } else {
        let area = rect(button.left() + pad, button.top(), lead + text_width, height);
        clipped = navigation_label(&painter, area, "square-pen", &name, color, icon_color);
    }
    if show_pencil && hot > 0. {
        icon(
            &painter,
            button.right_center() - vec2(pad + sp::TITLE_TRAILING / 2., 0.),
            "pencil",
            sp::TITLE_TRAILING,
            c.muted.gamma_multiply(hot),
        );
    }
    let mut space = slot;
    space.min.x = button.right();
    if response.clicked() {
        let original = pane.map_or(name, |p| p.title.clone());
        app.workspace_ui.close_tree();
        app.workspace_ui.title_edit = Some(Edit {
            id,
            value: original.clone(),
            original,
            first: true,
            commit: None,
        });
        app.focus = None;
        ui.ctx().request_repaint();
    } else if !app.workspace_ui.session_pointer {
        if clipped && !host.is_empty() {
            response.on_hover_text(format!("{name} · {host}"));
        } else if clipped {
            response.on_hover_text(name);
        } else {
            response.on_hover_text(hint);
        }
    }
    if grip {
        dock::grip(ui, app, id, space, c);
    } else {
        drag_title(ui, space);
    }
}
