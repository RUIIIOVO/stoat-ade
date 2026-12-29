use crate::spacing as sp;
use crate::{
    app::Kind,
    visual::{agent, icon, palette},
};
use egui::{
    Align2, Color32, Context, FontId, Frame, Id, Modal, Popup, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, WidgetInfo, WidgetType, vec2,
};
use std::hash::Hash;

// Center the macOS 14 pt glyphs on their ink instead of their line box.
const OPTICAL_Y: f32 = if cfg!(target_os = "macos") { -1. } else { 0. };

pub(super) fn input_margin() -> egui::Margin {
    egui::Margin {
        left: 0,
        right: 0,
        top: 0,
        bottom: (-2. * OPTICAL_Y) as i8,
    }
}

pub(super) fn text(
    ui: &Ui,
    position: Pos2,
    align: Align2,
    value: &str,
    size: f32,
    color: Color32,
) -> Rect {
    let position = if size == 14. && align.y() == egui::Align::Center {
        position + vec2(0., OPTICAL_Y)
    } else {
        position
    };
    ui.painter()
        .text(position, align, value, FontId::proportional(size), color)
}

pub(super) fn row_rect(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_space(vec2(ui.available_width(), height)).1
}

pub(super) fn right_box(row: Rect, width: f32) -> Rect {
    Rect::from_center_size(
        row.right_center() - vec2(width * 0.5, 0.),
        vec2(width, sp::HIT),
    )
}

pub(super) fn left_box(row: Rect, width: f32) -> Rect {
    Rect::from_center_size(
        row.left_center() + vec2(width * 0.5, 0.),
        vec2(width, sp::HIT),
    )
}

pub(super) fn hit(ui: &Ui, rect: Rect, id: impl Hash, label: &str) -> Response {
    let resp = clickable(ui, rect, id);
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    resp
}

fn clickable(ui: &Ui, rect: Rect, id: impl Hash) -> Response {
    let resp = ui.interact(rect, ui.make_persistent_id(id), Sense::click());
    // Each control owns its focus fill. A second, expanded stroke would
    // cross the row boundary and get clipped by the scrolling container.
    if resp.gained_focus() && !ui.clip_rect().contains_rect(rect) {
        resp.scroll_to_me(None);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(super) fn icon_button(
    ui: &Ui,
    rect: Rect,
    id: impl Hash,
    glyph: &str,
    label: &str,
    enabled: bool,
) -> Response {
    let p = palette(ui.ctx());
    let resp = if enabled {
        hit(ui, rect, id, label)
    } else {
        ui.interact(rect, ui.make_persistent_id(id), Sense::hover())
    };
    let hover = if enabled {
        crate::visual::hover(&resp)
    } else {
        0.
    };
    if glyph != "more-horizontal" && hover > 0. {
        ui.painter().circle_filled(
            rect.center(),
            sp::ACTION_FACE / 2.,
            p.ink.gamma_multiply(0.09 * hover),
        );
    }
    crate::visual::row_action(
        ui.painter(),
        rect.center(),
        glyph,
        hover,
        if enabled { 1. } else { 0.3 },
        &p,
    );
    resp.on_hover_text(label)
}

pub(super) fn group(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    let line = row_rect(ui, 20.);
    heading(ui, line, title, 13.);
    ui.add_space(sp::CONTROL_GAP);
    card(ui, body);
}

/// Keep title metrics identical to the regular face. egui does not synthesize
/// weight, so offset the second pass by a single backing pixel.
pub(super) fn heading(ui: &Ui, rect: Rect, title: &str, size: f32) {
    let p = palette(ui.ctx());
    let color = if size > 13. { p.ink } else { p.muted };
    let density = ui.ctx().pixels_per_point();
    let label = ui
        .painter()
        .layout_no_wrap(title.to_string(), FontId::proportional(size), color);
    let pos = rect.left_center() - vec2(0., label.size().y / 2.);
    ui.painter().galley(pos, label.clone(), color);
    ui.painter().galley_with_override_text_color(
        pos + vec2(1. / density, 0.),
        label,
        color.gamma_multiply((0.28 * density).min(0.64)),
    );
}

pub(super) fn card(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    let p = palette(ui.ctx());
    let margin = egui::Margin::symmetric(sp::SETTINGS_INSET as i8, 0);
    Frame::new()
        .fill(p.soft)
        .corner_radius(sp::RADIUS_PANEL)
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            body(ui);
        });
    ui.add_space(sp::SETTINGS_GAP);
}

// Place the rule on the row boundary, inset past an optional leading icon.
pub(super) fn rule(ui: &Ui, rect: Rect, indent: f32) {
    ui.painter().hline(
        rect.left() + indent..=rect.right(),
        rect.top(),
        (1., palette(ui.ctx()).line),
    );
}

pub(super) fn row(ui: &mut Ui, label: &str, first: bool) -> Rect {
    let rect = row_rect(ui, sp::SETTINGS_ROW);
    if !first {
        rule(ui, rect, 0.);
    }
    text(
        ui,
        rect.left_center(),
        Align2::LEFT_CENTER,
        label,
        14.,
        palette(ui.ctx()).ink,
    );
    rect
}

pub(super) fn title_detail(ui: &Ui, rect: Rect, title: &str, sub: &str) {
    let p = palette(ui.ctx());
    let line = |value: &str, size: f32, offset: f32, color: Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            value.to_owned(),
            FontId::proportional(size),
            color,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
        let galley = ui.painter().layout_job(job);
        if galley.elided {
            let id = ui.auto_id_with(("detail", title, sub, value));
            ui.interact(rect, id, Sense::hover()).on_hover_text(value);
        }
        ui.painter().galley(
            rect.left_center() + vec2(0., offset - galley.size().y * 0.5),
            galley,
            color,
        );
    };
    line(
        title,
        14.,
        if sub.is_empty() {
            OPTICAL_Y
        } else {
            -sp::ITEM_GAP + OPTICAL_Y
        },
        p.ink,
    );
    if !sub.is_empty() {
        line(sub, 12., sp::ITEM_GAP, p.muted);
    }
}

pub(super) fn field(ui: &Ui, rect: Rect, hover: f32) {
    let p = palette(ui.ctx());
    ui.painter().rect(
        rect,
        8,
        p.surface,
        Stroke::new(1.0_f32, p.line),
        StrokeKind::Inside,
    );
    if hover > 0. {
        ui.painter()
            .rect_filled(rect, 8, p.hover.gamma_multiply(hover));
    }
}

/// The hint, typed text and search icon share the vertical center of the field.
pub(super) fn search_field(ui: &mut Ui, rect: Rect, value: &mut String, hint: &str) -> Response {
    let p = palette(ui.ctx());
    ui.painter().rect_filled(rect, 8, p.panel);
    icon(
        ui.painter(),
        rect.left_center() + vec2(sp::FIELD_INSET + sp::TREE_ICON / 2., 0.),
        "search",
        sp::TREE_ICON,
        p.muted,
    );
    let input = Rect::from_min_max(
        rect.min + vec2(sp::FIELD_INSET + sp::TREE_ICON + sp::CONTROL_GAP, 0.),
        rect.max - vec2(sp::FIELD_INSET, 0.),
    );
    let resp = ui.place(
        input,
        egui::TextEdit::singleline(value)
            .font(FontId::proportional(14.))
            .margin(input_margin())
            .vertical_align(egui::Align::Center)
            .text_color(p.ink)
            .hint_text(hint)
            .frame(false)
            .desired_width(input.width())
            .min_size(input.size()),
    );
    let stroke = if resp.has_focus() { p.accent } else { p.line };
    ui.painter()
        .rect_stroke(rect, 8, (1., stroke), StrokeKind::Inside);
    resp
}

pub(crate) fn edit_field(
    ui: &mut Ui,
    rect: Rect,
    editor: egui::TextEdit<'_>,
    in_card: bool,
) -> Response {
    let p = palette(ui.ctx());
    if in_card {
        field(ui, rect, 0.);
    } else {
        ui.painter().rect_filled(rect, 8, p.panel);
    }
    let inner = rect.shrink2(vec2(sp::FIELD_INSET, 0.));
    let resp = ui.place(
        inner,
        editor
            .frame(false)
            .margin(input_margin())
            .font(FontId::proportional(14.))
            .vertical_align(egui::Align::Center)
            .text_color(p.ink)
            .desired_width(inner.width())
            .min_size(inner.size()),
    );
    if resp.has_focus() {
        ui.painter()
            .rect_stroke(rect, 8, (1., p.accent), StrokeKind::Inside);
    }
    resp
}

pub(super) fn button(ui: &Ui, rect: Rect, id: impl Hash, label: &str, primary: bool) -> Response {
    let p = palette(ui.ctx());
    let resp = hit(ui, rect, id, label);
    let color = if primary {
        ui.painter().rect_filled(
            rect,
            8,
            p.accent
                .lerp_to_gamma(p.ink, 0.12 * crate::visual::hover(&resp)),
        );
        p.canvas
    } else {
        field(ui, rect, crate::visual::hover(&resp));
        p.ink
    };
    text(ui, rect.center(), Align2::CENTER_CENTER, label, 14., color);
    resp
}

pub(super) fn popup(ui: &Ui, resp: &Response, width: f32, body: impl FnOnce(&mut Ui)) {
    let p = palette(ui.ctx());
    let frame = crate::visual::popup_frame(ui.style(), sp::MENU_INSET)
        .corner_radius(sp::MENU_RADIUS)
        .fill(p.panel);
    let inner = width - frame.total_margin().sum().x;
    let align = if width > resp.rect.width() {
        egui::RectAlign::BOTTOM_END
    } else {
        egui::RectAlign::BOTTOM_START
    };
    Popup::from_toggle_button_response(resp)
        .align(align)
        .width(width)
        .gap(sp::MENU_GAP)
        .frame(frame)
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            ui.set_width(inner);
            body(ui);
        });
}

// All three columns are measured from the outside edge, including in a
// nested option whose highlight already sits one menu inset from that edge.
fn selector_content(
    ui: &Ui,
    area: Rect,
    kind: Option<Kind>,
    title: &str,
    enabled: bool,
    option: bool,
    marker: Option<&str>,
) {
    let p = palette(ui.ctx());
    let inset = if option {
        sp::OPTION_INSET
    } else {
        sp::FIELD_INSET
    };
    let mut x = area.left() + inset;
    if let Some(kind) = kind {
        agent(
            ui.painter(),
            egui::pos2(x + sp::TREE_ICON / 2., area.center().y),
            kind.icon(),
            sp::TREE_ICON,
            enabled,
        );
        x += sp::TREE_ICON + sp::CONTROL_GAP;
    }
    let end = area.right() - inset - sp::MENU_TRAILING;
    let color = if enabled { p.ink } else { p.subtle };
    let mut job = egui::text::LayoutJob::simple_singleline(
        title.to_owned(),
        FontId::proportional(14.),
        color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width((end - sp::CONTROL_GAP - x).max(1.));
    let label = ui.painter().layout_job(job);
    if label.elided {
        ui.interact(
            area,
            ui.auto_id_with(("full-choice", title)),
            Sense::hover(),
        )
        .on_hover_text(title);
    }
    ui.painter().galley(
        egui::pos2(x, area.center().y - label.size().y / 2. + OPTICAL_Y),
        label,
        color,
    );
    if let Some(glyph) = marker {
        icon(
            ui.painter(),
            egui::pos2(end + sp::MENU_TRAILING / 2., area.center().y),
            glyph,
            sp::MENU_TRAILING,
            if option { p.ink } else { p.muted },
        );
    }
}

struct OptionRow<'a> {
    title: &'a str,
    kind: Option<Kind>,
    selected: bool,
    enabled: bool,
}

// The check is the saved value. One surface follows navigation, including
// when the keyboard cursor is on a different row from the saved value.
fn selector<'a>(
    ui: &mut Ui,
    area: Rect,
    id: impl Hash,
    title: &str,
    kind: Option<Kind>,
    options: impl Iterator<Item = OptionRow<'a>>,
) -> Option<usize> {
    let p = palette(ui.ctx());
    let resp = hit(ui, area, id, title);
    let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&resp));
    field(
        ui,
        area,
        if open {
            0.
        } else {
            crate::visual::hover(&resp)
        },
    );
    selector_content(ui, area, kind, title, true, false, None);
    crate::visual::chevron(
        ui.painter(),
        resp.id,
        area.right_center() - vec2(sp::FIELD_INSET + sp::MENU_TRAILING / 2., 0.),
        crate::visual::Chevron::Menu,
        open,
        p.muted,
    );

    let screen = ui.ctx().content_rect().shrink(sp::OVERLAY_GAP);
    let room = (screen.bottom() - area.bottom()).max(area.top() - screen.top())
        - 2. * sp::MENU_INSET
        - sp::MENU_GAP;
    let row_height = area.height().clamp(sp::HIT, sp::MENU_ROW);
    let max_height = row_height * (room / row_height).floor().clamp(1., 8.);
    let mut chosen = None;
    popup(ui, &resp, area.width(), |ui| {
        ui.spacing_mut().scroll = egui::style::ScrollStyle::floating();
        egui::ScrollArea::vertical()
            .id_salt(resp.id.with("choices"))
            .max_height(max_height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let highlight = ui.painter().add(egui::Shape::Noop);
                let mut rows = Vec::new();
                let mut current = None;
                let mut hovered = None;
                let mut focused = None;
                for (index, option) in options.enumerate() {
                    let row = row_rect(ui, row_height);
                    if option.enabled {
                        let choice = hit(ui, row, (resp.id, index), option.title);
                        if option.selected {
                            current = Some(rows.len());
                        }
                        if choice.hovered() {
                            hovered = Some(rows.len());
                        }
                        if choice.has_focus() {
                            focused = Some(rows.len());
                        }
                        rows.push((choice.id, row));
                        if choice.clicked() {
                            chosen = Some(index);
                            ui.close();
                        }
                    }
                    selector_content(
                        ui,
                        row,
                        option.kind,
                        option.title,
                        option.enabled,
                        true,
                        option.selected.then_some("check"),
                    );
                }
                if rows.is_empty() || chosen.is_some() {
                    return;
                }
                // Start on the checked row. Keep arrows inside the popup and
                // skip unavailable agents, even when the list opens upwards.
                let mut cursor = focused.or(current).unwrap_or(0);
                let count = rows.len();
                let mut moved = !open;
                if open {
                    ui.input_mut(|i| {
                        if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                            cursor = (cursor + 1) % count;
                            moved = true;
                        } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                            cursor = (cursor + count - 1) % count;
                            moved = true;
                        } else if i.pointer.delta() != egui::Vec2::ZERO
                            && let Some(row) = hovered
                        {
                            cursor = row;
                            moved = true;
                        }
                    });
                }
                let (id, row) = rows[cursor];
                if moved {
                    ui.memory_mut(|m| {
                        m.move_focus(egui::FocusDirection::None);
                        m.request_focus(id);
                    });
                    if !ui.clip_rect().contains_rect(row) {
                        ui.scroll_to_rect(row, None);
                    }
                }
                crate::visual::selection_background(
                    ui,
                    highlight,
                    id,
                    row,
                    p.surface,
                    crate::visual::SelectionMotion::Slide,
                );
            });
    });
    if chosen.is_some() {
        resp.request_focus();
    }
    chosen
}

/// The same selector is used in the workspace form and host preferences.
pub(crate) fn agent_selector(
    ui: &mut Ui,
    area: Rect,
    id: impl Hash,
    selected: Kind,
    agents: &[Kind],
    terminal: Option<&str>,
) -> Option<Kind> {
    let title = |kind: Kind| {
        if kind == Kind::Terminal {
            terminal.unwrap_or("Terminal")
        } else {
            kind.name()
        }
    };
    let kinds = [Kind::Codex, Kind::Claude, Kind::Pi, Kind::Terminal];
    let kinds = if terminal.is_some() {
        &kinds[..]
    } else {
        &kinds[..3]
    };
    let choices = kinds.iter().copied().map(|kind| OptionRow {
        title: title(kind),
        kind: Some(kind),
        selected: kind == selected,
        enabled: kind == Kind::Terminal || agents.contains(&kind),
    });
    selector(ui, area, id, title(selected), Some(selected), choices).map(|i| kinds[i])
}

pub(crate) fn choose<T: Copy + PartialEq>(
    ui: &mut Ui,
    rect: Rect,
    id: impl Hash,
    selected: &mut T,
    choices: &[(T, &str)],
) {
    let title = choices
        .iter()
        .find(|(key, _)| *key == *selected)
        .map_or("—", |(_, label)| *label);
    let rows = choices.iter().map(|&(key, title)| OptionRow {
        title,
        kind: None,
        selected: key == *selected,
        enabled: true,
    });
    if let Some(i) = selector(ui, rect, id, title, None, rows) {
        *selected = choices[i].0;
    }
}

pub(super) fn toggle(ui: &mut Ui, row: Rect, id: &str, label: &str, value: &mut bool) {
    if switch(ui, row, id, label, *value).clicked() {
        *value = !*value;
        ui.ctx().request_repaint();
    }
}

// Synchronous preferences and asynchronous access requests share the same
// switch. The owner decides when the checked state actually changes.
pub(super) fn switch(ui: &mut Ui, row: Rect, id: &str, label: &str, checked: bool) -> Response {
    let p = palette(ui.ctx());
    let hitbox = right_box(row, 40.);
    let resp = clickable(ui, row.shrink2(vec2(0., sp::DETAIL_GAP)), id);
    resp.widget_info(|| {
        WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), checked, label)
    });
    let switch = hitbox.shrink2(vec2(0., sp::DETAIL_GAP));
    let amount = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("on"), checked, 0.14);
    let color = p
        .muted
        .gamma_multiply(0.4)
        .lerp_to_gamma(p.accent, amount)
        .lerp_to_gamma(p.ink, 0.12 * crate::visual::hover(&resp));
    ui.painter().rect_filled(switch, 12, color);
    ui.painter()
        .circle_filled(switch.center() + vec2(16. * amount - 8., 0.), 8., p.canvas);
    resp
}

pub(super) fn stepper(
    ui: &mut Ui,
    row: Rect,
    id: &str,
    value: &mut f32,
    sizes: std::ops::RangeInclusive<u8>,
    zh: bool,
) {
    let min = f32::from(*sizes.start());
    let max = f32::from(*sizes.end());
    let p = palette(ui.ctx());
    let rect = right_box(row, sp::SETTINGS_FIELD);
    field(ui, rect, 0.);
    if icon_button(
        ui,
        left_box(rect, sp::HIT),
        (id, "-"),
        "minus",
        if zh { "减小" } else { "Decrease" },
        *value > min,
    )
    .clicked()
    {
        *value = (*value - 1.).max(min);
    }
    if icon_button(
        ui,
        right_box(rect, sp::HIT),
        (id, "+"),
        "plus",
        if zh { "增大" } else { "Increase" },
        *value < max,
    )
    .clicked()
    {
        *value = (*value + 1.).min(max);
    }
    text(
        ui,
        rect.center(),
        Align2::CENTER_CENTER,
        &format!("{value:.0}"),
        14.,
        p.ink,
    );
}

pub(super) fn modal(
    ctx: &Context,
    id: &str,
    title: &str,
    close: &str,
    content: impl FnOnce(&mut Ui) -> bool,
) -> bool {
    let p = palette(ctx);
    let frame = crate::visual::popup_frame(&ctx.style(), sp::DIALOG_INSET)
        .corner_radius(sp::RADIUS_DIALOG)
        .fill(p.surface)
        .stroke((1., p.line));
    let resp = Modal::new(Id::new(id))
        .frame(frame)
        .backdrop_color(if ctx.style().visuals.dark_mode {
            p.panel.gamma_multiply(0.75)
        } else {
            p.ink.gamma_multiply(0.2)
        })
        .show(ctx, |ui| {
            ui.set_width(sp::DIALOG_WIDTH);
            ui.spacing_mut().item_spacing.y = 0.;
            let title_row = row_rect(ui, sp::DIALOG_HEADER);
            heading(ui, title_row, title, 16.);
            let cancel = icon_button(
                ui,
                right_box(title_row, sp::HIT)
                    .translate(vec2((sp::HIT - sp::DIALOG_HEADER) / 2., 0.)),
                "dismiss",
                "x",
                close,
                true,
            )
            .clicked();
            ui.add_space(sp::FIELD_GAP);
            content(ui) || cancel
        });
    resp.inner || resp.should_close()
}

pub(super) fn actions(ui: &mut Ui, cancel: &str, ok: &str) -> Option<bool> {
    ui.add_space(sp::DIALOG_ACTION_GAP);
    let rect = row_rect(ui, sp::FORM_HEIGHT);
    let p = palette(ui.ctx());
    let width = |value: &str| {
        let measured = ui
            .painter()
            .layout_no_wrap(value.to_owned(), FontId::proportional(14.), p.ink)
            .size()
            .x
            + 2. * sp::BLOCK_GAP;
        sp::ceil_to_grid(measured)
    };
    let ok_box = Rect::from_min_max(egui::pos2(rect.right() - width(ok), rect.top()), rect.max);
    let cancel_box = Rect::from_min_size(
        egui::pos2(ok_box.left() - sp::CONTROL_GAP - width(cancel), rect.top()),
        vec2(width(cancel), rect.height()),
    );
    let secondary = hit(ui, cancel_box, "cancel", cancel);
    ui.painter().rect_filled(cancel_box, 8, p.panel);
    ui.painter()
        .rect_filled(cancel_box, 8, crate::visual::tint(&secondary, p.hover));
    text(
        ui,
        cancel_box.center(),
        Align2::CENTER_CENTER,
        cancel,
        14.,
        p.ink,
    );
    if secondary.clicked() {
        Some(false)
    } else if button(ui, ok_box, "confirm", ok, true).clicked() {
        Some(true)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{CentralPanel, Event, PointerButton, RawInput, pos2};

    #[test]
    fn agent_popup_selects_by_pointer() {
        for (width, height, terminal) in [
            (168., 32., None),
            (sp::AGENT_FIELD, sp::HIT, None),
            (376., sp::FORM_HEIGHT, Some("Terminal")),
        ] {
            let ctx = Context::default();
            crate::visual::apply(&ctx);
            ctx.style_mut(|s| {
                s.animation_time = 0.;
                s.visuals.popup_shadow = Default::default();
            });
            let mut selected = Kind::Codex;
            let area = Rect::from_min_size(pos2(40., 40.), vec2(width, height));
            let mut frame = |events| {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(560., 420.))),
                    events,
                    ..Default::default()
                };
                ctx.run(input, |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        if let Some(choice) = agent_selector(
                            ui,
                            area,
                            "agent",
                            selected,
                            &[Kind::Codex, Kind::Claude, Kind::Pi],
                            terminal,
                        ) {
                            selected = choice;
                        }
                    });
                })
            };
            frame(vec![]);
            for pos in [
                area.right_center() - vec2(20., 0.),
                pos2(
                    108.,
                    area.bottom() + sp::MENU_GAP + sp::MENU_INSET + sp::MENU_ROW * 1.5,
                ),
            ] {
                for pressed in [true, false] {
                    frame(vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ]);
                }
                let output = frame(vec![]);
                if pos.y > area.bottom() {
                    continue;
                }
                let mut columns = vec![];
                let mut menu = None;
                let mut icons = vec![];
                for shape in &output.shapes {
                    match &shape.shape {
                        egui::Shape::Rect(r)
                            if r.rect.top() > area.bottom()
                                && r.rect.height() > 2. * sp::MENU_ROW =>
                        {
                            menu = Some(r.rect)
                        }
                        egui::Shape::Text(t) if t.galley.text() == "Codex" => columns.push(t.pos.x),
                        egui::Shape::Mesh(m) => icons.push(m.calc_bounds().center().x),
                        _ => {}
                    }
                }
                let menu = menu.unwrap();
                assert_eq!(menu.x_range(), area.x_range());
                assert_eq!(menu.top() - area.bottom(), sp::MENU_GAP);
                assert_eq!(columns.len(), 2);
                assert_eq!(columns[0], columns[1]);
                assert_eq!(icons[..2], icons[2..4]);
            }
            assert_eq!(selected, Kind::Claude);
            assert!(!Popup::is_any_open(&ctx));
        }
    }
}
