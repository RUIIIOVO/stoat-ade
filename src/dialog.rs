//! Shared desktop dialogs. The caller owns the draft and any side effects.
mod transition;

use crate::{
    spacing as sp,
    visual::{self, icon, palette},
};
use egui::{
    Color32, Context, FontFamily, FontId, Frame, Id, Modal, ModalResponse, Rect, Response,
    RichText, ScrollArea, Sense, StrokeKind, TextEdit, Ui, WidgetInfo, WidgetType, pos2, vec2,
};
use std::hash::Hash;

#[derive(Clone, Copy)]
pub enum Size {
    Compact,
    Standard,
    Wide,
}

impl Size {
    pub fn content_width(self, ctx: &Context) -> f32 {
        let width = match self {
            Self::Compact => sp::DIALOG_COMPACT,
            Self::Standard => sp::DIALOG_WIDTH,
            Self::Wide => sp::DIALOG_WIDE,
        };
        (width.min(ctx.content_rect().width() - 2. * sp::BLOCK_GAP) - 2. * sp::DIALOG_INSET).max(0.)
    }
}

pub(crate) fn frame(ctx: &Context, inset: f32) -> Frame {
    let p = palette(ctx);
    visual::popup_frame(&ctx.style(), inset)
        .corner_radius(sp::RADIUS_DIALOG)
        .fill(p.surface)
        .stroke((1., p.line))
        .shadow(egui::epaint::Shadow {
            offset: [0, 10],
            blur: 32,
            spread: 0,
            color: Color32::from_black_alpha(if ctx.style().visuals.dark_mode {
                64
            } else {
                24
            }),
        })
}

/// The search palette has its own header, content size and keyboard handling.
pub fn overlay(ctx: &Context, id: Id, inset: f32) -> Modal {
    let backdrop = if ctx.style().visuals.dark_mode {
        Color32::from_black_alpha(68)
    } else {
        palette(ctx).ink.gamma_multiply(0.18)
    };
    Modal::new(id)
        .area(transition::area(ctx, id))
        .frame(frame(ctx, inset))
        .backdrop_color(backdrop)
}

fn layout(ui: &mut Ui, size: Size) {
    ui.set_width(size.content_width(ui.ctx()));
    ui.spacing_mut().item_spacing = vec2(sp::CONTROL_GAP, 0.);
}

pub(crate) fn title_font(ui: &Ui) -> FontId {
    let family = FontFamily::Name("Strong".into());
    if ui.fonts(|f| f.families().contains(&family)) {
        FontId::new(16., family)
    } else {
        FontId::proportional(16.)
    }
}

pub(crate) fn title(ui: &mut Ui, text: &str) {
    let font = title_font(ui);
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(font)
                .line_height(Some(sp::DIALOG_HEADER))
                .color(palette(ui.ctx()).ink),
        )
        .wrap(),
    );
}

fn scroll<T>(ui: &mut Ui, reserved: f32, body: impl FnOnce(&mut Ui) -> T) -> T {
    // The area remembers its last height. Let a new form or a validation
    // message grow up to the window limit before introducing a scrollbar.
    let height =
        (ui.ctx().content_rect().height() - 2. * (sp::BLOCK_GAP + sp::DIALOG_INSET) - reserved)
            .max(sp::DIALOG_HEADER);
    ui.set_max_height(height);
    ScrollArea::vertical()
        .scroll_source(egui::scroll_area::ScrollSource {
            drag: false,
            ..Default::default()
        })
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, body)
        .inner
}

pub fn show<T>(
    ctx: &Context,
    key: impl Hash,
    size: Size,
    heading: &str,
    body: impl FnOnce(&mut Ui) -> T,
) -> ModalResponse<T> {
    overlay(ctx, Id::new(key), sp::DIALOG_INSET).show(ctx, |ui| {
        layout(ui, size);
        scroll(ui, 0., |ui| {
            title(ui, heading);
            ui.add_space(sp::BLOCK_GAP);
            body(ui)
        })
    })
}

/// Forms may stay open after validation failure or a secondary action.
pub fn form(
    ctx: &Context,
    key: impl Hash,
    size: Size,
    heading: &str,
    body: impl FnOnce(&mut Ui) -> bool,
) -> bool {
    let result = show(ctx, key, size, heading, body);
    result.inner || result.should_close()
}

pub fn progress(ctx: &Context, key: impl Hash, label: &str) {
    overlay(ctx, Id::new(key), sp::DIALOG_INSET).show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(label);
        });
    });
}

pub fn paragraph(ui: &mut Ui, value: &str, color: Color32) {
    ui.add(
        egui::Label::new(
            RichText::new(value)
                .size(14.)
                .line_height(Some(22.))
                .color(color),
        )
        .wrap(),
    );
}

pub fn detail(ui: &mut Ui, value: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(value)
                .size(13.)
                .line_height(Some(20.))
                .color(palette(ui.ctx()).muted),
        )
        .wrap(),
    );
}

pub fn label(ui: &mut Ui, value: &str) {
    detail(ui, value);
    ui.add_space(sp::CONTROL_GAP);
}

pub fn preview(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    let p = palette(ui.ctx());
    ui.add_space(sp::ITEM_GAP);
    Frame::new()
        .fill(p.soft)
        .stroke((1., p.line))
        .corner_radius(sp::RADIUS)
        .inner_margin((sp::ITEM_GAP - 1.) as i8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ScrollArea::vertical()
                .id_salt("preview")
                .max_height(140.)
                .auto_shrink([false, true])
                .show(ui, body);
        });
}

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Primary,
    Danger,
    Secondary,
    Link,
    Discard,
}

#[derive(Clone, Copy)]
pub struct Button<'a> {
    label: &'a str,
    style: Style,
    glyph: Option<&'static str>,
    enabled: bool,
}

impl<'a> Button<'a> {
    pub fn primary(label: &'a str) -> Self {
        Self {
            label,
            style: Style::Primary,
            glyph: None,
            enabled: true,
        }
    }
    pub fn danger(label: &'a str) -> Self {
        Self {
            style: Style::Danger,
            ..Self::primary(label)
        }
    }
    pub fn secondary(label: &'a str) -> Self {
        Self {
            style: Style::Secondary,
            ..Self::primary(label)
        }
    }
    pub fn link(label: &'a str) -> Self {
        Self {
            style: Style::Link,
            ..Self::primary(label)
        }
    }
    pub fn discard(label: &'a str) -> Self {
        Self {
            style: Style::Discard,
            ..Self::primary(label)
        }
    }
    pub fn icon(mut self, name: &'static str) -> Self {
        self.glyph = Some(name);
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    fn size(self) -> f32 {
        if self.style == Style::Link { 13. } else { 14. }
    }

    fn prefix(self) -> f32 {
        if self.glyph.is_none() {
            return 0.;
        }
        sp::DIALOG_ICON
            + if self.style == Style::Link {
                sp::DETAIL_GAP
            } else {
                sp::CONTROL_GAP
            }
    }

    pub fn width(self, ui: &Ui) -> f32 {
        let label = ui.painter().layout_no_wrap(
            self.label.to_owned(),
            FontId::proportional(self.size()),
            Color32::WHITE,
        );
        let padding = match self.style {
            Style::Primary | Style::Danger if self.glyph.is_some() => sp::BLOCK_GAP + sp::ITEM_GAP,
            Style::Primary | Style::Danger => 2. * sp::BLOCK_GAP,
            Style::Secondary => 2. * sp::ITEM_GAP,
            Style::Link | Style::Discard => 2. * sp::CONTROL_GAP,
        };
        sp::ceil_to_grid(label.size().x + self.prefix() + padding)
    }

    pub fn clicked_right(self, ui: &Ui, row: Rect, key: impl Hash) -> bool {
        let width = self.width(ui);
        let rect =
            Rect::from_min_size(row.right_top() - vec2(width, 0.), vec2(width, row.height()));
        self.clicked_at(ui, rect, key)
    }

    /// A dialog action must already have been interactive on the previous
    /// pass. Never reuse focus or a pending activation from another action
    /// at the same position, e.g. Copy changing to Allow during phone pairing.
    pub fn clicked_at(self, ui: &Ui, rect: Rect, key: impl Hash) -> bool {
        let key = ("dialog-action", key, self.label);
        let id = ui.make_persistent_id(&key);
        let ready = ui
            .ctx()
            .read_response(id)
            .is_some_and(|prev| prev.enabled() && prev.sense.senses_click());
        if !ready && self.enabled {
            ui.memory_mut(|m| m.surrender_focus(id));
            visual::reset_interaction(ui.ctx(), id);
        }
        self.at(ui, rect, key).clicked() && ready && self.enabled
    }

    pub fn at(self, ui: &Ui, rect: Rect, key: impl Hash) -> Response {
        let enabled = self.enabled && ui.is_enabled();
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let response = ui.interact(rect, ui.make_persistent_id(key), sense);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, self.label));
        let p = palette(ui.ctx());
        let hover = || {
            if enabled {
                visual::hover(&response)
            } else {
                0.
            }
        };
        let (fill, ink) = match self.style {
            Style::Primary => (p.primary_fill(&response), p.on_primary),
            Style::Danger => (p.danger.lerp_to_gamma(p.danger_hover, hover()), p.on_danger),
            Style::Secondary => (p.hover.gamma_multiply(hover()), p.ink),
            Style::Link => {
                let ink = ui.visuals().hyperlink_color.lerp_to_gamma(p.ink, hover());
                (Color32::TRANSPARENT, ink)
            }
            Style::Discard => (p.negative.gamma_multiply(hover() * 0.1), p.negative),
        };
        let (fill, ink) = if self.enabled {
            (fill, ink)
        } else {
            (p.hover, p.subtle)
        };
        let painter = ui.painter();
        painter.rect_filled(rect, sp::RADIUS, fill);
        let focus = visual::focus_amount(&response);
        if response.gained_focus() && !ui.clip_rect().contains_rect(rect) {
            response.scroll_to_me(None);
        }
        if focus > 0. && self.style != Style::Link {
            painter.rect_stroke(
                rect.expand(2.),
                sp::RADIUS + 2.,
                (1., p.focus.gamma_multiply(focus)),
                StrokeKind::Outside,
            );
        }
        let galley = painter.layout_no_wrap(
            self.label.to_owned(),
            FontId::proportional(self.size()),
            ink,
        );
        let start = rect.center().x - (galley.size().x + self.prefix()) * 0.5;
        if let Some(glyph) = self.glyph {
            icon(
                painter,
                pos2(start + sp::DIALOG_ICON * 0.5, rect.center().y),
                glyph,
                sp::DIALOG_ICON,
                ink,
            );
        }
        let y = rect.center().y - galley.size().y * 0.5
            + if self.size() == 14. {
                visual::OPTICAL_Y
            } else {
                0.
            };
        let x = start + self.prefix();
        // An inline action shares the field outline. Underline its label for
        // keyboard focus without adding another rounded box inside the field.
        if self.style == Style::Link && focus > 0. {
            painter.hline(
                x..=x + galley.size().x,
                y + galley.size().y + 1.,
                (1., ink.gamma_multiply(focus)),
            );
        }
        painter.galley(pos2(x, y), galley, ink);
        if enabled {
            response.on_hover_cursor(egui::CursorIcon::PointingHand)
        } else {
            response
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Choice {
    Extra,
    Cancel,
    Accept,
}

pub fn footer(
    ui: &mut Ui,
    extra: Option<Button<'_>>,
    cancel: &str,
    accept: Button<'_>,
) -> Option<Choice> {
    ui.add_space(sp::DIALOG_ACTION_GAP);
    let cancel = Button::secondary(cancel);
    let cancel_width = cancel.width(ui);
    let accept_width = accept.width(ui);
    let right = cancel_width + sp::CONTROL_GAP + accept_width;
    let mut row = ui
        .allocate_space(vec2(ui.available_width(), sp::DIALOG_ACTION))
        .1;
    if let Some(button) = extra {
        let area = Rect::from_min_size(row.min, vec2(button.width(ui), row.height()));
        if button.clicked_at(ui, area, "extra") {
            return Some(Choice::Extra);
        }
        if area.width() + sp::CONTROL_GAP + right > row.width() {
            ui.add_space(sp::CONTROL_GAP);
            row = ui.allocate_space(row.size()).1;
        }
    }
    let ok = Rect::from_min_size(
        row.right_top() - vec2(accept_width, 0.),
        vec2(accept_width, row.height()),
    );
    let back = Rect::from_min_size(
        row.right_top() - vec2(right, 0.),
        vec2(cancel_width, row.height()),
    );
    let cancelled = cancel.clicked_at(ui, back, "cancel");
    let accepted = accept.clicked_at(ui, ok, "accept");
    if cancelled {
        Some(Choice::Cancel)
    } else if accepted {
        Some(Choice::Accept)
    } else {
        None
    }
}

pub fn dismiss(ui: &mut Ui, label: &str) -> bool {
    let button = Button::secondary(label);
    ui.add_space(sp::DIALOG_ACTION_GAP);
    let row = ui
        .allocate_space(vec2(ui.available_width(), sp::DIALOG_ACTION))
        .1;
    button.clicked_right(ui, row, "cancel")
}

pub fn actions(ui: &mut Ui, cancel: &str, accept: Button<'_>) -> Option<bool> {
    footer(ui, None, cancel, accept).map(|choice| choice == Choice::Accept)
}

/// Keep the action row visible even for long session names or error details.
pub fn confirm(
    ctx: &Context,
    key: impl Hash,
    size: Size,
    heading: &str,
    cancel: &str,
    accept: Button<'_>,
    body: impl FnOnce(&mut Ui),
) -> Option<bool> {
    let modal = overlay(ctx, Id::new(key), sp::DIALOG_INSET).show(ctx, |ui| {
        layout(ui, size);
        scroll(ui, sp::DIALOG_ACTION_GAP + sp::DIALOG_ACTION, |ui| {
            title(ui, heading);
            ui.add_space(sp::CONTROL_GAP);
            body(ui);
        });
        actions(ui, cancel, accept)
    });
    if modal.should_close() {
        Some(false)
    } else {
        modal.inner
    }
}

pub fn input(ui: &mut Ui, editor: TextEdit<'_>, browse: Option<&str>) -> (Response, bool) {
    let p = palette(ui.ctx());
    let row = ui
        .allocate_space(vec2(ui.available_width(), sp::DIALOG_FIELD))
        .1;
    let base = if ui.visuals().dark_mode {
        p.canvas
    } else {
        p.soft
    };
    ui.painter().rect_filled(row, sp::RADIUS, base);
    let mut inner = row.shrink2(vec2(sp::FIELD_INSET, 0.));
    let browse = browse.map(|label| {
        let button = Button::link(label).icon("folder-open");
        let width = button.width(ui) + sp::CONTROL_GAP;
        let area =
            Rect::from_min_size(row.right_top() - vec2(width, 0.), vec2(width, row.height()));
        inner.max.x = area.left() - sp::CONTROL_GAP;
        ui.painter().vline(
            area.left(),
            row.shrink(sp::CONTROL_GAP).y_range(),
            (1., p.outline),
        );
        (button, area.shrink(2.))
    });
    let response = visual::edit_line(ui, inner, editor);
    let picked = browse.is_some_and(|(button, area)| button.clicked_at(ui, area, "browse-dir"));
    visual::field_outline(ui, row, &response, p.outline);
    (response, picked)
}
