//! Keep incomplete edits out of saved preferences. Never truncate a pasted
//! number into a different, valid value (for example a six-digit SSH port).
use super::*;
use egui::{
    Context, Id, Key, TextEdit,
    text::{CCursor, CCursorRange},
};
use std::ops::RangeInclusive;

pub(crate) fn integer<T: std::str::FromStr + PartialOrd>(
    text: &str,
    range: RangeInclusive<T>,
) -> Option<T> {
    let text = text.trim();
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|v| range.contains(v))
}

fn feedback(ui: &Ui, response: &Response, valid: bool, hint: &str) {
    if !valid {
        let color = palette(ui.ctx()).negative;
        let area = response.rect.shrink2(vec2(sp::DETAIL_GAP, sp::DETAIL_GAP));
        ui.painter()
            .hline(area.x_range(), area.bottom(), (1., color));
        if response.has_focus() || response.hovered() {
            egui::Tooltip::for_widget(response).show(|ui| {
                ui.label(hint);
            });
        }
    }
}

pub(crate) fn integer_field(
    ui: &mut Ui,
    value: &mut String,
    hint: &str,
    error: &str,
    range: RangeInclusive<u64>,
    optional: bool,
) -> Response {
    let (response, _) = crate::dialog::input(ui, TextEdit::singleline(value).hint_text(hint), None);
    let valid = (optional && value.trim().is_empty()) || integer(value, range).is_some();
    feedback(ui, &response, valid, error);
    response
}

fn active_edit() -> Id {
    Id::new("active-number-edit")
}

pub(crate) fn cancel_number_edit(ctx: &Context) -> bool {
    let Some(id) = ctx.data(|d| d.get_temp::<Id>(active_edit())) else {
        return false;
    };
    if !ctx.memory(|m| m.had_focus_last_frame(id)) {
        return false;
    }
    ctx.data_mut(|d| d.remove::<String>(id));
    ctx.memory_mut(|m| m.surrender_focus(id));
    true
}

pub(crate) fn stepper(
    ui: &mut Ui,
    row: Rect,
    id: &str,
    value: &mut f32,
    sizes: RangeInclusive<u8>,
    default: f32,
    zh: bool,
) {
    let (min, max) = (*sizes.start(), *sizes.end());
    let rect = right_box(row, sp::SETTINGS_FIELD);
    field(ui, rect, 0.);
    let key = ui.make_persistent_id((id, "number"));
    let editing = ui.memory(|m| m.had_focus_last_frame(key));
    let mut draft = editing
        .then(|| ui.data(|d| d.get_temp::<String>(key)))
        .flatten()
        .unwrap_or_else(|| value.to_string());
    let input = rect.shrink2(vec2(sp::HIT + sp::CONTROL_GAP, 0.));
    let response = edit_line(
        ui,
        input,
        TextEdit::singleline(&mut draft)
            .id(key)
            .horizontal_align(egui::Align::Center),
    );
    let number = integer(&draft, sizes.clone());
    let focused = ui.memory(|m| m.has_focus(key));
    let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let retry = enter && number.is_none();
    if retry {
        response.request_focus();
    }
    if response.gained_focus() || retry {
        let mut state = TextEdit::load_state(ui.ctx(), key).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(
            CCursor::new(0),
            CCursor::new(draft.chars().count()),
        )));
        state.store(ui.ctx(), key);
    }
    if focused || retry {
        ui.data_mut(|d| {
            d.insert_temp(active_edit(), key);
            d.insert_temp(key, draft.clone());
        });
    } else if response.lost_focus() {
        if let Some(n) = number {
            *value = f32::from(n);
        }
        ui.data_mut(|d| d.remove::<String>(key));
        ui.ctx().request_repaint();
    }
    let hint = if zh {
        format!("请输入 {min} 到 {max} 之间的整数")
    } else {
        format!("Enter a whole number from {min} to {max}")
    };
    let partial =
        !retry && number.is_none() && sizes.into_iter().any(|v| v.to_string().starts_with(&draft));
    feedback(ui, &response, number.is_some() || partial, &hint);
    if number.is_some() || partial {
        if focused {
            field_outline(ui, rect, &response, palette(ui.ctx()).line);
        }
        response.clone().on_hover_text(&hint);
    }

    let mut control = response;
    for (area, glyph, label, new_value) in [
        (
            left_box(rect, sp::HIT),
            "minus",
            if zh { "减小" } else { "Decrease" },
            (*value - 1.).max(f32::from(min)),
        ),
        (
            right_box(rect, sp::HIT),
            "plus",
            if zh { "增大" } else { "Increase" },
            (*value + 1.).min(f32::from(max)),
        ),
    ] {
        let action = icon_button(ui, area, (id, glyph), glyph, label, new_value != *value);
        let clicked = action.clicked();
        control |= action;
        if clicked {
            *value = new_value;
            ui.data_mut(|d| d.remove::<String>(key));
            ui.ctx().request_repaint();
        }
    }
    let hint = if zh {
        format!("恢复为 {default}")
    } else {
        format!("Restore to {default}")
    };
    egui::Popup::context_menu(&control)
        .frame(menu_frame(ui.style(), palette(ui.ctx()).panel))
        .show(|ui| {
            if ui
                .add_enabled(*value != default || editing, egui::Button::new(hint))
                .clicked()
            {
                *value = default;
                ui.data_mut(|d| d.remove::<String>(key));
                ui.memory_mut(|m| m.surrender_focus(key));
                ui.close();
                ui.ctx().request_repaint();
            }
        });
}
