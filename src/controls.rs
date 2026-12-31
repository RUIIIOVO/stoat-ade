//! Desktop controls shared by preferences, workspace and conversations.
mod menu;
mod number;
use crate::spacing as sp;
use crate::visual::{icon, palette};
use egui::{
    Align2, Color32, FontId, Frame, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, WidgetType, vec2,
};
pub(crate) use menu::{ChoiceList, MENU_PADDING_Y, agent_selector, choose, menu_frame, popup};
pub(crate) use number::{cancel_number_edit, integer, integer_field, stepper};
use std::hash::Hash;

use crate::visual::{OPTICAL_Y, edit_line, field_outline};

pub(crate) fn text(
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

pub(crate) fn row_rect(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_space(vec2(ui.available_width(), height)).1
}

pub(crate) fn right_box(row: Rect, width: f32) -> Rect {
    Rect::from_center_size(
        row.right_center() - vec2(width * 0.5, 0.),
        vec2(width, sp::HIT),
    )
}

pub(crate) fn left_box(row: Rect, width: f32) -> Rect {
    Rect::from_center_size(
        row.left_center() + vec2(width * 0.5, 0.),
        vec2(width, sp::HIT),
    )
}

pub(crate) fn hit(ui: &Ui, rect: Rect, id: impl Hash, label: &str) -> Response {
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

pub(crate) fn icon_button(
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
    if !matches!(glyph, "more-horizontal" | "minus" | "plus") && hover > 0. {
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

/// Align the field and its trailing reset action across preference pages.
pub(crate) fn resettable_field(row: Rect, width: f32) -> Rect {
    right_box(row, width).translate(vec2(-sp::HIT - sp::CONTROL_GAP, 0.))
}

pub(crate) fn reset_button(ui: &Ui, row: Rect, id: &str, hint: &str, enabled: bool) -> Response {
    icon_button(
        ui,
        right_box(row, sp::HIT),
        ("reset", id),
        "rotate-ccw",
        hint,
        enabled,
    )
}

pub(crate) fn group(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    let line = row_rect(ui, 20.);
    heading(ui, line, title, 13.);
    ui.add_space(sp::CONTROL_GAP);
    card(ui, body);
}

/// Keep title metrics identical to the regular face. egui does not synthesize
/// weight, so offset the second pass by a single backing pixel.
pub(crate) fn heading(ui: &Ui, rect: Rect, title: &str, size: f32) {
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

pub(crate) fn card(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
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
pub(crate) fn rule(ui: &Ui, rect: Rect, indent: f32) {
    ui.painter().hline(
        rect.left() + indent..=rect.right(),
        rect.top(),
        (1., palette(ui.ctx()).line),
    );
}

pub(crate) fn row(ui: &mut Ui, label: &str, first: bool) -> Rect {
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

pub(crate) fn title_detail(ui: &Ui, rect: Rect, title: &str, sub: &str) {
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

pub(crate) fn field(ui: &Ui, rect: Rect, hover: f32) {
    let p = palette(ui.ctx());
    ui.painter().rect(
        rect,
        sp::RADIUS,
        p.surface,
        Stroke::new(1.0_f32, p.line),
        StrokeKind::Inside,
    );
    if hover > 0. {
        ui.painter()
            .rect_filled(rect, sp::RADIUS, p.hover.gamma_multiply(hover));
    }
}

/// The hint, typed text and search icon share the vertical center of the field.
pub(crate) fn search_field(ui: &mut Ui, rect: Rect, value: &mut String, hint: &str) -> Response {
    let p = palette(ui.ctx());
    ui.painter().rect_filled(rect, sp::RADIUS, p.panel);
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
    let resp = edit_line(ui, input, egui::TextEdit::singleline(value).hint_text(hint));
    field_outline(ui, rect, &resp, p.line);
    resp
}

pub(crate) fn edit_field(ui: &mut Ui, rect: Rect, editor: egui::TextEdit<'_>) -> Response {
    let p = palette(ui.ctx());
    ui.painter().rect_filled(rect, sp::RADIUS, p.surface);
    let resp = edit_line(ui, rect.shrink2(vec2(sp::FIELD_INSET, 0.)), editor);
    field_outline(ui, rect, &resp, p.line);
    resp
}

pub(crate) fn button(ui: &Ui, rect: Rect, id: impl Hash, label: &str, primary: bool) -> Response {
    let p = palette(ui.ctx());
    let resp = hit(ui, rect, id, label);
    let color = if primary {
        ui.painter()
            .rect_filled(rect, sp::RADIUS, p.primary_fill(&resp));
        p.on_primary
    } else {
        field(ui, rect, crate::visual::hover(&resp));
        p.ink
    };
    text(ui, rect.center(), Align2::CENTER_CENTER, label, 14., color);
    resp
}

pub(crate) fn toggle(ui: &mut Ui, row: Rect, id: &str, label: &str, value: &mut bool) {
    if switch(ui, row, id, label, *value).clicked() {
        *value = !*value;
        ui.ctx().request_repaint();
    }
}

// Synchronous preferences and asynchronous access requests share the same
// switch. The owner decides when the checked state actually changes.
pub(crate) fn switch(ui: &mut Ui, row: Rect, id: &str, label: &str, checked: bool) -> Response {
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
        .lerp_to_gamma(p.primary_fill(&resp), amount);
    ui.painter().rect_filled(switch, 12, color);
    ui.painter().circle_filled(
        switch.center() + vec2(16. * amount - 8., 0.),
        8.,
        p.canvas.lerp_to_gamma(p.on_primary, amount),
    );
    resp
}
