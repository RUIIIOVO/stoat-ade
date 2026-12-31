use super::*;
use crate::{app::Kind, visual::agent};
use egui::{Key, Modifiers, Popup};

// list_highlight leaves half the row gap above and below the painted row.
pub(crate) const MENU_PADDING_Y: f32 = sp::MENU_INSET - sp::LIST_ROW_GAP / 2.;

pub(crate) fn menu_frame(style: &egui::Style, fill: Color32) -> Frame {
    let mut frame =
        crate::visual::popup_frame(style, sp::MENU_INSET).corner_radius(sp::MENU_RADIUS);
    // The frame stroke occupies its own strip outside the fill. Flatten its
    // alpha so controls behind the popup cannot bleed through that strip.
    frame.fill = fill;
    frame.stroke.color = fill.blend(frame.stroke.color);
    let vertical = (MENU_PADDING_Y - frame.stroke.width).max(0.) as i8;
    frame.inner_margin.top = vertical;
    frame.inner_margin.bottom = vertical;
    frame
}

// Work in enabled-row indices. Do not transfer keyboard focus while inactive.
fn menu_cursor(ui: &Ui, cursor: usize, count: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    ui.input_mut(|i| {
        if !i.focused {
            return None;
        }
        if i.consume_key(Modifiers::SHIFT, Key::Tab) {
            return Some((cursor + count - 1) % count);
        }
        [
            (Key::Tab, (cursor + 1) % count),
            (Key::ArrowDown, (cursor + 1) % count),
            (Key::ArrowUp, (cursor + count - 1) % count),
            (Key::Home, 0),
            (Key::End, count - 1),
        ]
        .into_iter()
        .find_map(|(key, index)| i.consume_key(Modifiers::NONE, key).then_some(index))
    })
}

/// One navigation cursor for pointer and keyboard. A checkmark can stay
/// on the saved value while the user previews another enabled row.
pub(crate) struct ChoiceList {
    layer: egui::layers::ShapeIdx,
    rows: Vec<(usize, Response)>,
    selected: Option<usize>,
}

impl ChoiceList {
    pub(crate) fn new(ui: &Ui) -> Self {
        Self {
            layer: ui.painter().add(egui::Shape::Noop),
            rows: vec![],
            selected: None,
        }
    }

    pub(crate) fn add(&mut self, index: usize, row: Response, selected: bool) {
        if selected {
            self.selected = Some(self.rows.len());
        }
        self.rows.push((index, row));
    }

    pub(crate) fn finish(self, ui: &Ui, opening: bool, color: Color32) -> Option<usize> {
        if self.rows.is_empty() {
            return None;
        }
        if let Some((index, _)) = self.rows.iter().find(|(_, r)| r.clicked()) {
            return Some(*index);
        }
        // Window focus and Cmd-Tab can both change egui focus. Only a new
        // opening, local navigation or real pointer motion changes our cursor.
        let key = ui.make_persistent_id("choice-cursor");
        let last = ui.data(|d| d.get_temp::<egui::Id>(key));
        let cursor = self
            .rows
            .iter()
            .position(|(_, r)| Some(r.id) == last)
            .or(self.selected)
            .unwrap_or(0);
        let next = if opening {
            Some(self.selected.unwrap_or(0))
        } else {
            menu_cursor(ui, cursor, self.rows.len()).or_else(|| {
                if ui.input(|i| i.focused && i.pointer.delta() != egui::Vec2::ZERO) {
                    self.rows.iter().position(|(_, r)| r.hovered())
                } else {
                    None
                }
            })
        };
        let (index, row) = &self.rows[next.unwrap_or(cursor)];
        ui.data_mut(|d| d.insert_temp(key, row.id));
        if ui.input(|i| i.focused) && !ui.input(|i| i.pointer.any_pressed()) {
            ui.memory_mut(|m| {
                m.move_focus(egui::FocusDirection::None);
                if !m.has_focus(row.id) {
                    m.request_focus(row.id);
                }
            });
            if next.is_some() && !ui.clip_rect().contains_rect(row.rect) {
                row.scroll_to_me(None);
            }
        }
        ui.painter().set(
            self.layer,
            egui::Shape::rect_filled(
                crate::visual::list_highlight(row.rect),
                sp::CHOICE_RADIUS,
                color,
            ),
        );
        (!opening && ui.input_mut(|i| i.focused && i.consume_key(Modifiers::NONE, Key::Enter)))
            .then_some(*index)
    }
}

pub(crate) fn popup(ui: &Ui, resp: &Response, width: f32, body: impl FnOnce(&mut Ui)) {
    let p = palette(ui.ctx());
    let frame = menu_frame(ui.style(), p.panel);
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
        sp::SELECTOR_INSET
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
        x += sp::TREE_ICON + sp::OPTION_GAP;
    }
    let end = area.right() - inset - sp::MENU_TRAILING;
    let color = if enabled { p.ink } else { p.subtle };
    let mut job = egui::text::LayoutJob::simple_singleline(
        title.to_owned(),
        FontId::proportional(14.),
        color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width((end - sp::OPTION_GAP - x).max(1.));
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
        area.right_center() - vec2(sp::SELECTOR_INSET + sp::MENU_TRAILING / 2., 0.),
        crate::visual::Chevron::Menu,
        open,
        p.muted,
    );

    let screen = ui.ctx().content_rect().shrink(sp::OVERLAY_GAP);
    let room = (screen.bottom() - area.bottom()).max(area.top() - screen.top())
        - 2. * MENU_PADDING_Y
        - sp::MENU_GAP;
    let row_height = sp::MENU_ROW;
    let max_height = row_height * (room / row_height).floor().clamp(1., 8.);
    let mut chosen = None;
    popup(ui, &resp, area.width(), |ui| {
        egui::ScrollArea::vertical()
            .id_salt(resp.id.with("choices"))
            .max_height(max_height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let mut list = ChoiceList::new(ui);
                for (index, option) in options.enumerate() {
                    let row = row_rect(ui, row_height);
                    if option.enabled {
                        list.add(
                            index,
                            hit(ui, row, (resp.id, index), option.title),
                            option.selected,
                        );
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
                chosen = list.finish(ui, !open, p.surface);
                if chosen.is_some() {
                    ui.close();
                }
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

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{CentralPanel, Context, Event, PointerButton, RawInput, pos2};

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
