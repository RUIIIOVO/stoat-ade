mod context;
mod permission;
pub(super) mod slash;
use super::mix;
use crate::spacing as sp;
use crate::{
    app::{App, Kind, Status},
    visual::{Palette, icon, palette},
};
use egui::{
    Align2, Color32, Event, FontId, Id, ImeEvent, Key, KeyboardShortcut, Modifiers, Popup, Rect,
    ScrollArea, Sense, TextEdit, Ui, UiBuilder, pos2, vec2,
};

const CONTROL_RADIUS: u8 = sp::COMPOSER_CONTROL_RADIUS as u8;
// A button owns its inner padding. The row adds only the gap between buttons.
fn tool_width(ui: &Ui, title: &str) -> f32 {
    let label = ui.painter().layout_no_wrap(
        title.into(),
        FontId::proportional(sp::COMPOSER_TOOL_FONT),
        Color32::WHITE,
    );
    sp::ceil_to_grid(label.size().x) + sp::COMPOSER_TOOL_PADDING + sp::COMPOSER_TOOL_LEADING
}

fn tool_icon_center(rect: Rect, compact: bool) -> egui::Pos2 {
    if compact {
        rect.center()
    } else {
        rect.left_center() + vec2(sp::COMPOSER_TOOL_INSET + sp::COMPOSER_ICON / 2., 0.)
    }
}

// egui puts explicit line-height padding below the glyphs and stretches the
// caret to that height. Keep the natural font box for editing and center it
// inside each line, including the empty row after a trailing newline.
fn draft_layout(
    ui: &Ui,
    text: &str,
    size: f32,
    width: f32,
    color: Color32,
) -> std::sync::Arc<egui::Galley> {
    use egui::emath::GuiRounding;
    let mut layout = ui
        .painter()
        .layout(text.to_owned(), FontId::proportional(size), color, width);
    let galley = std::sync::Arc::make_mut(&mut layout);
    let scale = galley.pixels_per_point;
    let line = sp::ceil_to_grid(size * 1.5)
        .max(sp::COMPOSER_LINE)
        .round_to_pixels(scale);
    let mut top = 0.;
    galley.mesh_bounds = Rect::NOTHING;
    for row in &mut galley.rows {
        let height = line.max(row.height());
        row.pos.y = top + ((height - row.height()) / 2.).round_to_pixels(scale);
        galley.mesh_bounds |= row.visuals.mesh_bounds.translate(row.pos.to_vec2());
        top += height;
    }
    galley.rect.max.y = top;
    layout
}

fn submit_key(ui: &Ui, composing: &mut bool, command: bool) -> bool {
    // An IME may commit a candidate and deliver Return in the same frame.
    ui.input_mut(|i| {
        let mut submit = false;
        let mut ime = *composing;
        i.events.retain(|event| {
            match event {
                Event::Ime(ImeEvent::Preedit(value)) => {
                    *composing = !value.is_empty();
                    ime |= *composing;
                }
                Event::Ime(ImeEvent::Commit(_) | ImeEvent::Disabled) => {
                    *composing = false;
                    ime = true;
                }
                Event::Key {
                    key: Key::Enter,
                    pressed: true,
                    modifiers,
                    repeat,
                    ..
                } if !modifiers.shift && !modifiers.alt && modifiers.command == command => {
                    submit = !ime && !repeat;
                    return false;
                }
                _ => {}
            }
            true
        });
        submit
    })
}

fn editor(
    ui: &mut Ui,
    app: &mut App,
    id: u64,
    rect: Rect,
    composing: &mut bool,
    request: bool,
    c: Palette,
) -> (Option<usize>, bool) {
    let key = Id::new(("draft", id));
    let can_focus = !app.blocked() && ui.is_enabled();
    if app.state.active != Some(id) {
        // With auto-focus off a keyboard switch must still retire the old editor.
        ui.memory_mut(|m| m.surrender_focus(key));
    } else if can_focus && request {
        ui.memory_mut(|m| m.request_focus(key));
    }
    let prefs = &app.state.settings;
    let command = prefs.send_with_command;
    let size = sp::COMPOSER_FONT;
    let submit =
        if can_focus && !request && app.state.active == Some(id) && ui.memory(|m| m.has_focus(key))
        {
            submit_key(ui, composing, command)
        } else {
            *composing = false;
            false
        };

    let pane = app.state.panes.get_mut(&id).unwrap();
    if ui.input(|i| {
        i.pointer.secondary_pressed() && i.pointer.interact_pos().is_some_and(|p| rect.contains(p))
    }) && ui.memory(|m| m.had_focus_last_frame(key))
        && let Some(range) = TextEdit::load_state(ui.ctx(), key).and_then(|s| s.cursor.char_range())
        && !range.is_empty()
        && range.as_sorted_char_range().end <= pane.draft.chars().count()
    {
        app.workspace_ui
            .offer_copy(id, range.slice_str(&pane.draft).to_owned());
    }
    let hint = if pane.recipient.is_some() {
        prefs
            .t("请先移除旧收件人", "Remove the previous recipient first")
            .to_owned()
    } else {
        format!("{}{}", prefs.t("发消息给 ", "Message "), pane.kind.name())
    };
    let mut field = ui.new_child(UiBuilder::new().id_salt(("field", id)).max_rect(rect));
    // Leave the full caret visible at either end of a line.
    let edge = ui.visuals().text_cursor.stroke.width / 2.;
    field.set_clip_rect(rect.expand2(vec2(edge, 0.)).intersect(ui.clip_rect()));
    let mut layout = |ui: &Ui, buf: &dyn egui::TextBuffer, width: f32| {
        draft_layout(ui, buf.as_str(), size, width, c.ink)
    };
    let input = ScrollArea::vertical()
        .id_salt(("input", id))
        .min_scrolled_height(0.)
        .scroll_source(egui::scroll_area::ScrollSource::MOUSE_WHEEL)
        .animated(false)
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut field, |ui| {
            let edit = TextEdit::multiline(&mut pane.draft)
                .id(key)
                .margin(0)
                .frame(false)
                .interactive(can_focus)
                .font(FontId::proportional(size))
                .return_key(KeyboardShortcut::new(
                    if command {
                        Modifiers::NONE
                    } else {
                        Modifiers::SHIFT
                    },
                    Key::Enter,
                ))
                .hint_text(draft_layout(ui, &hint, size, rect.width(), c.muted))
                .min_size(vec2(rect.width(), sp::COMPOSER_LINE))
                .desired_width(rect.width())
                .desired_rows(1)
                .layouter(&mut layout);
            show_draft(ui, rect, edit)
        })
        .inner;
    // egui drops focus on clicks outside the field, including the sidebar
    // click that selected this conversation. Apply the request after that click.
    if can_focus && request && app.state.active == Some(id) && !input.response.has_focus() {
        input.response.request_focus();
        ui.ctx().request_repaint();
    }
    if input.response.changed() {
        pane.mirror.pending = false;
        ui.ctx().request_repaint();
    }
    let at = input.cursor_range.and_then(|range| {
        let index = range.primary.index.checked_sub(1)?;
        if !input.response.changed()
            || !range.is_empty()
            || !ui.input(|i| {
                i.events.iter().any(
                    |e| matches!(e, Event::Text(s) | Event::Ime(ImeEvent::Commit(s)) if s == "@"),
                )
            })
        {
            return None;
        }
        let mut chars = pane.draft.chars();
        let previous = if index == 0 {
            None
        } else {
            chars.nth(index - 1)
        };
        (chars.next() == Some('@')
            && previous
                .is_none_or(|ch| !ch.is_ascii_alphanumeric() && !matches!(ch, '.' | '_' | '-')))
        .then_some(index)
    });
    (at, submit)
}

fn show_draft(ui: &mut Ui, rect: Rect, edit: TextEdit<'_>) -> egui::text_edit::TextEditOutput {
    #[cfg(target_os = "macos")]
    let first = ui.painter().add(egui::Shape::Noop);
    let mut input = edit.show(ui);
    if input.response.dragged_by(egui::PointerButton::Primary) {
        // TextEdit maps an out-of-bounds pointer into offscreen rows.
        // Keep the moving end on the visible row until scrolling reveals more.
        if let Some(pos) = input.response.interact_pointer_pos()
            && !rect.y_range().contains(pos.y)
            && let Some(mut range) = input.cursor_range
        {
            let point = pos2(pos.x, pos.y.clamp(rect.top(), rect.bottom()));
            range.primary = input.galley.cursor_from_pos(point - input.galley_pos);
            input.state.cursor.set_char_range(Some(range));
            input.state.clone().store(ui.ctx(), input.response.id);
        }
        ui.scroll_to_rect(rect, None);
        super::scroll_selection(ui, rect);
    }
    #[cfg(target_os = "macos")]
    crate::visual::shaped::editor(ui, first, &mut input, rect);
    input
}

fn action(ui: &Ui, rect: Rect, id: Id, hint: &str, enabled: bool) -> egui::Response {
    let response = ui.interact(
        rect,
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let response = if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    };
    if hint.is_empty() {
        response
    } else {
        response.on_hover_text(hint)
    }
}

fn round_button_face(painter: &egui::Painter, button: &egui::Response, bg: Color32, c: Palette) {
    let center = button.rect.center();
    let radius = sp::SEND_FACE / 2.;
    painter.circle_filled(center, radius, bg);
    if button.has_focus() {
        painter.circle_stroke(center, radius + 2., (1.5, c.accent));
    }
}

fn add_menu(ui: &mut Ui, app: &mut App, id: u64, rect: Rect, c: Palette) {
    let prefs = &app.state.settings;
    let button = action(
        ui,
        rect,
        Id::new(("add", id)),
        prefs.t("添加引用", "Add reference"),
        true,
    );
    button.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            prefs.t("添加引用", "Add reference"),
        )
    });
    let pane = &app.state.panes[&id];
    let local = pane.host == 0;
    let mut pick = None;
    Popup::menu(&button)
        .frame(crate::controls::menu_frame(ui.style(), c.surface))
        .align(egui::RectAlign::TOP_START)
        .gap(sp::MENU_GAP)
        .width(sp::COMPOSER_ADD_WIDTH)
        .show(|ui| {
            ui.set_width(sp::COMPOSER_ADD_WIDTH - 2. * sp::MENU_INSET);
            ui.spacing_mut().item_spacing.y = 0.;
            for (peer, name, title) in [
                (
                    false,
                    "paperclip",
                    prefs.t("引用本机文件", "Reference local files"),
                ),
                (true, "at-sign", prefs.t("引用其他对话", "Reference a chat")),
            ] {
                let enabled = if peer {
                    pane.recipient.is_none()
                } else {
                    local
                };
                let (row, response) = ui.allocate_exact_size(
                    vec2(ui.available_width(), sp::MENU_ROW),
                    if enabled {
                        Sense::click()
                    } else {
                        Sense::hover()
                    },
                );
                let fg = if enabled { c.ink } else { c.subtle };
                if enabled {
                    ui.painter().rect_filled(
                        crate::visual::list_highlight(row),
                        CONTROL_RADIUS,
                        crate::visual::tint(&response, c.hover),
                    );
                }
                icon(
                    ui.painter(),
                    row.left_center() + vec2(sp::OPTION_INSET + sp::COMPOSER_ICON * 0.5, 0.),
                    name,
                    sp::COMPOSER_ICON,
                    c.muted,
                );
                ui.painter().text(
                    row.left_center()
                        + vec2(sp::OPTION_INSET + sp::COMPOSER_ICON + sp::OPTION_GAP, 0.),
                    Align2::LEFT_CENTER,
                    title,
                    FontId::proportional(sp::COMPOSER_MENU_FONT),
                    fg,
                );
                if peer {
                    icon(
                        ui.painter(),
                        row.right_center()
                            - vec2(sp::OPTION_INSET + sp::COMPOSER_SMALL_ICON / 2., 0.),
                        "chevron-right",
                        sp::COMPOSER_SMALL_ICON,
                        c.muted,
                    );
                }
                if !enabled && peer {
                    response.on_hover_text(
                        prefs.t("请先移除旧收件人", "Remove the previous recipient first"),
                    );
                } else if !enabled {
                    response.on_hover_text(prefs.t(
                        "远端主机无法读取本机文件",
                        "Remote hosts cannot read local files",
                    ));
                } else if response.clicked() {
                    pick = Some(peer);
                    ui.close();
                }
            }
        });
    let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&button));
    let hot = crate::visual::hover(&button);
    let bg = if open {
        c.selected
    } else {
        c.hover.gamma_multiply(hot)
    };
    round_button_face(ui.painter(), &button, bg, c);
    icon(
        ui.painter(),
        rect.center(),
        "plus",
        sp::COMPOSER_ICON,
        if open {
            c.accent
        } else {
            c.muted.lerp_to_gamma(c.ink, hot)
        },
    );
    match pick {
        Some(true) => app.workspace_ui.select_reference(id, rect.left_top(), None),
        Some(false) => {
            // Local files are inserted as editable paths, without uploading them.
            if let Some(files) = rfd::FileDialog::new().pick_files() {
                let draft = &mut app.state.panes.get_mut(&id).unwrap().draft;
                for path in files {
                    if !draft.is_empty() && !draft.ends_with(char::is_whitespace) {
                        draft.push(' ');
                    }
                    let path = path.to_string_lossy();
                    if path.contains(char::is_whitespace) {
                        draft.push_str(&format!("@{path:?}"));
                    } else {
                        draft.push('@');
                        draft.push_str(&path);
                    }
                }
            }
            app.focus = Some(id);
        }
        None => {}
    }
}

fn references(ui: &mut Ui, app: &mut App, id: u64, rect: Rect, c: Palette) {
    let pane = &app.state.panes[&id];
    let prefs = &app.state.settings;
    let mut remove = None;
    let leading = sp::CONTROL_GAP + sp::COMPOSER_SMALL_ICON + sp::COMPOSER_PART_GAP;
    let padding = leading + sp::REFERENCE_HEIGHT;
    let mut child = ui.new_child(UiBuilder::new().id_salt(("references", id)).max_rect(rect));
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    ScrollArea::horizontal()
        .auto_shrink([false, false])
        .stick_to_right(true)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut child, |ui| {
            ui.spacing_mut().item_spacing.x = sp::CONTROL_GAP;
            ui.horizontal(|ui| {
                for key in pane.recipient.iter().chain(&pane.references) {
                    let source = app.state.panes.get(key);
                    let legacy = pane.recipient == Some(*key);
                    let mut name = source.map_or_else(
                        || prefs.t("对话已关闭", "Closed chat").into(),
                        |p| app.workspace_ui.title(p),
                    );
                    if legacy {
                        name = format!(
                            "{} · {name}",
                            prefs.t("请移除旧收件人", "Remove previous recipient")
                        );
                    }
                    let color = if source.is_none() || legacy {
                        c.negative
                    } else {
                        c.accent
                    };
                    let text = ui.painter().layout_no_wrap(
                        name.clone(),
                        FontId::proportional(sp::COMPOSER_TOOL_FONT),
                        color,
                    );
                    let width = (sp::ceil_to_grid(text.size().x) + padding)
                        .min(rect.width().min(sp::REFERENCE_MAX_WIDTH));
                    let (_, chip) = ui.allocate_space(vec2(width, sp::REFERENCE_HEIGHT));
                    let (text, _) = fit_label(
                        ui.painter(),
                        text,
                        width - padding,
                        sp::COMPOSER_TOOL_FONT,
                        color,
                    );
                    ui.painter().rect_filled(chip, CONTROL_RADIUS, c.selected);
                    icon(
                        ui.painter(),
                        chip.left_center()
                            + vec2(sp::CONTROL_GAP + sp::COMPOSER_SMALL_ICON / 2., 0.),
                        "at-sign",
                        sp::COMPOSER_SMALL_ICON,
                        color,
                    );
                    ui.painter().galley(
                        chip.left_center() + vec2(leading, -text.size().y / 2.),
                        text,
                        color,
                    );
                    let x = Rect::from_center_size(
                        chip.right_center() - vec2(sp::REFERENCE_HEIGHT / 2., 0.),
                        egui::Vec2::splat(sp::REFERENCE_HEIGHT),
                    );
                    icon(
                        ui.painter(),
                        x.center(),
                        "x",
                        sp::COMPOSER_SMALL_ICON,
                        color,
                    );
                    let hint = if legacy {
                        prefs.t("移除旧收件人", "Remove previous recipient")
                    } else {
                        prefs.t("移除引用", "Remove reference")
                    };
                    if action(ui, x, Id::new(("remove-reference", id, key)), hint, true).clicked() {
                        remove = Some(*key);
                    }
                    ui.interact(
                        Rect::from_min_max(chip.min, x.left_bottom()),
                        Id::new(("reference", id, key)),
                        Sense::hover(),
                    )
                    .on_hover_text(format!(
                        "{name}\n{}",
                        prefs.t(
                            "发送时引用最近 12 条消息，最多 6000 字",
                            "Up to 12 recent messages, 6,000 characters total"
                        )
                    ));
                }
            });
        });
    if let Some(key) = remove {
        let p = app.state.panes.get_mut(&id).unwrap();
        if p.recipient == Some(key) {
            p.recipient = None;
        }
        p.references.retain(|v| *v != key);
        app.focus = Some(id);
    }
}

fn effort_name(value: &str, zh: bool) -> &str {
    if !zh {
        return match value {
            "off" | "none" => "Off",
            "minimal" => "Minimal",
            "low" => "Low",
            "medium" => "Medium",
            "high" => "High",
            "xhigh" => "Extra high",
            "max" => "Max",
            "ultra" => "Ultra",
            "persistent" => "Persistent",
            "auto" => "Auto",
            _ => value,
        };
    }
    match value {
        "minimal" => "最低",
        "low" => "低",
        "medium" => "中等",
        "auto" => "自动",
        "high" => "高",
        "xhigh" => "超高",
        "max" => "最高",
        "ultra" => "极致",
        "persistent" => "持续",
        "off" | "none" => "关闭",
        _ => value,
    }
}

fn selectors(
    ui: &Ui,
    app: &mut App,
    id: u64,
    bounds: Rect,
    c: Palette,
    waiting: bool,
    session: &super::Session,
) {
    let prefs = &app.state.settings;
    let pane = &app.state.panes[&id];
    if bounds.width() < sp::HIT {
        return;
    }
    let mut bounds = bounds;
    let available = !app.configuring.contains(&id)
        && !waiting
        && pane.status != Status::Running
        && app.online(pane.host);
    let kind = pane.kind;
    let choices = &session.choices;
    let mut reserved = 0.;
    if let Some(model) = choices.current() {
        reserved = tool_width(ui, &model.label).min(4. * sp::HIT);
        if !model.efforts.is_empty() {
            reserved +=
                sp::COMPOSER_TOOL_GAP + tool_width(ui, effort_name(&choices.effort, prefs.zh()));
        }
    } else if !choices.model.is_empty() {
        reserved = tool_width(ui, &choices.model).min(4. * sp::HIT);
    }
    permission::control(
        ui,
        app,
        id,
        &mut bounds,
        c,
        available,
        session.permission,
        reserved,
    );
    let prefs = &app.state.settings;
    if bounds.width() < sp::HIT || choices.models.is_empty() && choices.model.is_empty() {
        return;
    }
    if let Some((model, effort)) =
        choice_controls(ui, id, bounds, c, prefs, available, choices, kind)
    {
        app.configure(id, model, effort)
    }
}

// Keep the family and version of a model, or the host and last directory of a path.
// Use shaped glyphs so resizing a pane doesn't require measuring every prefix.
fn fit_label(
    painter: &egui::Painter,
    text: std::sync::Arc<egui::Galley>,
    width: f32,
    size: f32,
    color: Color32,
) -> (std::sync::Arc<egui::Galley>, bool) {
    if text.size().x <= width {
        return (text, false);
    }
    let font = FontId::proportional(size);
    let budget = width
        - painter
            .layout_no_wrap("…".into(), font.clone(), color)
            .size()
            .x;
    let row = &text.rows[0];
    let glyphs = &row.glyphs;
    let end = glyphs.partition_point(|g| g.pos.x < row.size.x - budget / 2.);
    let remaining = budget - (row.size.x - row.x_offset(end));
    let start = glyphs.partition_point(|g| g.pos.x + g.advance_width <= remaining);
    let short = glyphs[..start]
        .iter()
        .map(|g| g.chr)
        .chain(['…'])
        .chain(glyphs[end..].iter().map(|g| g.chr))
        .collect();
    let mut job = egui::text::LayoutJob::simple_singleline(short, font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.));
    (painter.layout_job(job), true)
}

fn effort_meter(p: &egui::Painter, center: egui::Pos2, value: &str, color: Color32) {
    let glyph = match value {
        "none" | "off" => "effort-off",
        "minimal" => "effort-minimal",
        "low" => "effort-low",
        "medium" => "effort-medium",
        "high" => "effort-high",
        "xhigh" => "effort-xhigh",
        "max" => "effort-max",
        "ultra" => "effort-ultra",
        "persistent" => "infinity",
        _ => "effort-auto",
    };
    icon(p, center, glyph, sp::COMPOSER_ICON, color);
}

// Read the popup state after show(): Escape, outside clicks, selection and
// switching to another picker all use the same path as clicking the trigger.
fn picker_face(
    ui: &Ui,
    button: &egui::Response,
    enabled: bool,
    inset: f32,
    c: Palette,
) -> (bool, Color32) {
    let open = enabled && Popup::is_id_open(ui.ctx(), Popup::default_response_id(button));
    let hot = crate::visual::fade(
        ui.ctx(),
        button.id,
        enabled && (button.hovered() || button.has_focus()),
    );
    let rect = button.rect;
    let color = if !enabled {
        c.subtle
    } else if open {
        c.accent
    } else {
        c.ink
    };
    let arrow = if open || !enabled {
        color
    } else {
        c.muted.lerp_to_gamma(c.ink, hot)
    };
    ui.painter().rect_filled(
        rect,
        CONTROL_RADIUS,
        if open {
            c.selected
        } else {
            c.hover.gamma_multiply(hot)
        },
    );
    if inset == 0. {
        return (open, color);
    }
    let center = rect.right_center() - vec2(inset + sp::COMPOSER_SMALL_ICON / 2., 0.);
    crate::visual::chevron(
        ui.painter(),
        button.id,
        center,
        crate::visual::Chevron::Menu,
        open,
        arrow,
    );
    (open, color)
}

fn choice_controls(
    ui: &Ui,
    id: u64,
    bounds: Rect,
    c: Palette,
    prefs: &crate::settings::Settings,
    available: bool,
    choices: &stoat_link::Choices,
    kind: Kind,
) -> Option<(String, String)> {
    let model = choices.current();
    let label = model.map(|m| m.label.as_str()).unwrap_or(&choices.model);
    let zh = prefs.zh();
    let level = effort_name(&choices.effort, zh);
    let names = [
        prefs.t("模型", "Model"),
        prefs.t("思考强度", "Reasoning effort"),
    ];
    let label = if label.is_empty() { names[0] } else { label };
    let levels = model.map_or(&[][..], |m| m.efforts.as_slice());
    let has_effort = !levels.is_empty();
    let strength = if level.is_empty() { names[1] } else { level };
    let inset = sp::COMPOSER_TOOL_INSET;
    let gap = sp::COMPOSER_TOOL_GAP;
    let room = bounds.width() - gap;
    let has_effort = has_effort && room >= 2. * sp::HIT;
    let full_effort = tool_width(ui, strength);
    let model_width = tool_width(ui, label);
    // Leave room for a readable model label before expanding the effort button.
    let min_label = sp::COMPOSER_TOOL_PADDING + sp::HIT;
    let effort_width = if !has_effort {
        0.
    } else if room < full_effort + min_label + sp::COMPOSER_TOOL_LEADING {
        sp::HIT
    } else {
        full_effort
    };
    let space = if has_effort {
        room - effort_width
    } else {
        bounds.width()
    };
    let model_icon = space >= model_width || space < min_label;
    let first_width = if space < min_label {
        sp::HIT
    } else if model_icon {
        model_width
    } else {
        space.min(model_width - sp::COMPOSER_TOOL_LEADING)
    };
    let mut x = bounds.left();
    let mut controls = Vec::with_capacity(2);
    for (i, title) in [label, strength].into_iter().enumerate() {
        if i == 1 && !has_effort {
            break;
        }
        let options = if i == 0 {
            choices
                .models
                .iter()
                .map(|m| (m.id.as_str(), m.label.as_str()))
                .collect::<Vec<_>>()
        } else {
            levels
                .iter()
                .map(|s| (s.as_str(), effort_name(s, zh)))
                .collect()
        };
        let width = if i == 0 {
            first_width
        } else {
            effort_width.min(bounds.right() - x)
        };
        let rect = Rect::from_min_size(pos2(x, bounds.top()), vec2(width, sp::HIT));
        x += width + gap;
        let enabled = !options.is_empty() && available;
        let hint = if options.is_empty() {
            prefs.t("当前会话不支持此选项", "Unavailable in this session")
        } else {
            ""
        };
        let button_id = Id::new(("picker", id, i));
        let button = action(ui, rect, button_id, hint, enabled);
        button.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::ComboBox,
                enabled,
                format!("{} {title}", names[i]),
            )
        });
        // Resolve both triggers before painting either popup. A click on the
        // other control transfers ownership in the same frame in both directions.
        let popup = Popup::default_response_id(&button);
        if !enabled {
            Popup::close_id(ui.ctx(), popup);
        } else if button.clicked() {
            Popup::toggle_id(ui.ctx(), popup);
        }
        controls.push((button, title, options, enabled));
    }
    let mut pick = None;
    for (i, (button, title, options, enabled)) in controls.into_iter().enumerate() {
        let rect = button.rect;
        let current = if i == 0 {
            &choices.model
        } else {
            &choices.effort
        };
        let selected = options.iter().position(|(key, _)| key == current);
        let choose = if enabled && Popup::is_id_open(ui.ctx(), Popup::default_response_id(&button))
        {
            choice_menu(ui, &button, i, names[i], &options, selected, c)
        } else {
            None
        };
        let compact = rect.width() <= sp::HIT;
        let (_, color) = picker_face(ui, &button, enabled, if compact { 0. } else { inset }, c);
        let center = tool_icon_center(rect, compact);
        let leading = if i == 1 {
            effort_meter(ui.painter(), center, &choices.effort, color);
            sp::COMPOSER_TOOL_LEADING
        } else if model_icon || compact {
            let agent = kind;
            icon(
                ui.painter(),
                center,
                agent.icon(),
                sp::COMPOSER_ICON,
                if agent == Kind::Claude {
                    c.claude
                } else {
                    color
                },
            );
            sp::COMPOSER_TOOL_LEADING
        } else {
            0.
        };
        let mut clipped = compact;
        if !compact {
            let text = ui.painter().layout_no_wrap(
                title.to_owned(),
                FontId::proportional(sp::COMPOSER_TOOL_FONT),
                color,
            );
            let (g, shortened) = fit_label(
                ui.painter(),
                text,
                rect.width() - sp::COMPOSER_TOOL_PADDING - leading,
                sp::COMPOSER_TOOL_FONT,
                color,
            );
            clipped = shortened;
            ui.painter().galley(
                rect.left_center() + vec2(inset + leading, -g.size().y / 2.),
                g,
                color,
            );
        }
        if !Popup::is_id_open(ui.ctx(), Popup::default_response_id(&button))
            && !options.is_empty()
            && (clipped || i == 1)
        {
            button
                .clone()
                .on_hover_text(format!("{} · {title}", names[i]));
        }
        if let Some(index) = choose
            && Some(index) != selected
        {
            if i == 0 {
                let next = &choices.models[index];
                let effort = if next.efforts.contains(&choices.effort) {
                    &choices.effort
                } else {
                    &next.default_effort
                };
                pick = Some((next.id.clone(), effort.clone()));
            } else {
                pick = Some((choices.model.clone(), options[index].0.to_owned()));
            }
        }
    }
    pick
}

fn choice_menu(
    ui: &Ui,
    button: &egui::Response,
    i: usize,
    caption_text: &str,
    options: &[(&str, &str)],
    selected: Option<usize>,
    c: Palette,
) -> Option<usize> {
    let opening = button.clicked();
    let mut choose = None;
    let menu_width = if i == 0 {
        sp::COMPOSER_MODEL_WIDTH
    } else {
        sp::COMPOSER_EFFORT_WIDTH
    };
    Popup::menu(button)
        .open_memory(None)
        .frame(crate::controls::menu_frame(ui.style(), c.surface))
        .align(egui::RectAlign::TOP_START)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .gap(sp::MENU_GAP)
        .width(menu_width)
        .show(|ui| {
            ui.set_width(menu_width - 2. * sp::MENU_INSET);
            let n = options.len();
            ui.spacing_mut().item_spacing.y = 0.;
            let caption = ui.allocate_space(vec2(ui.available_width(), sp::HIT)).1;
            ui.painter().text(
                caption.left_center() + vec2(sp::OPTION_INSET, 0.),
                Align2::LEFT_CENTER,
                caption_text,
                FontId::proportional(sp::COMPOSER_DETAIL_FONT),
                c.muted,
            );
            ui.add_space(sp::DETAIL_GAP);
            let rows = (((button.rect.top()
                - sp::HIT
                - 2. * crate::controls::MENU_PADDING_Y
                - 2. * sp::CONTROL_GAP)
                / sp::MENU_ROW)
                .floor() as usize)
                .clamp(3, 9);
            ScrollArea::vertical()
                .id_salt(button.id.with("choices"))
                .max_height(rows as f32 * sp::MENU_ROW)
                .scroll_bar_visibility(if n > rows {
                    egui::scroll_area::ScrollBarVisibility::AlwaysVisible
                } else {
                    egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
                })
                .show(ui, |ui| {
                    let mut list = crate::controls::ChoiceList::new(ui);
                    for (index, (key, text)) in options.iter().enumerate() {
                        let (area, row) = ui.allocate_exact_size(
                            vec2(ui.available_width(), sp::MENU_ROW),
                            Sense::click(),
                        );
                        let row = row.on_hover_cursor(egui::CursorIcon::PointingHand);
                        let chosen = Some(index) == selected;
                        row.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::SelectableLabel,
                                true,
                                chosen,
                                *text,
                            )
                        });
                        let color = if chosen { c.accent } else { c.ink };
                        let mut inset = sp::OPTION_INSET;
                        if i == 1 {
                            effort_meter(
                                ui.painter(),
                                area.left_center() + vec2(inset + sp::COMPOSER_ICON / 2., 0.),
                                key,
                                if chosen { c.accent } else { c.muted },
                            );
                            inset += sp::COMPOSER_ICON + sp::OPTION_GAP;
                        }
                        let mut title = egui::text::LayoutJob::simple_singleline(
                            text.to_string(),
                            FontId::proportional(sp::COMPOSER_MENU_FONT),
                            color,
                        );
                        title.wrap = egui::text::TextWrapping::truncate_at_width(
                            (area.width()
                                - inset
                                - sp::OPTION_INSET
                                - sp::MENU_TRAILING
                                - sp::OPTION_GAP)
                                .max(1.),
                        );
                        let label = ui.painter().layout_job(title);
                        if label.elided {
                            row.clone().on_hover_text(*text);
                        }
                        ui.painter().galley(
                            area.left_center() + vec2(inset, -label.size().y * 0.5),
                            label,
                            color,
                        );
                        if chosen {
                            icon(
                                ui.painter(),
                                area.right_center()
                                    - vec2(sp::OPTION_INSET + sp::MENU_TRAILING / 2., 0.),
                                "check",
                                sp::MENU_TRAILING,
                                c.accent,
                            );
                        }
                        list.add(index, row, chosen);
                    }
                    choose = list.finish(ui, opening, c.hover);
                });
            if choose.is_some() {
                ui.close();
                button.request_focus();
            }
        });

    choose
}

pub(super) fn show(
    ui: &mut Ui,
    app: &mut App,
    id: u64,
    body: Rect,
    session: &mut super::Session,
    request: bool,
) -> f32 {
    let c = palette(ui.ctx());
    let pane = &app.state.panes[&id];
    let has_references = pane.recipient.is_some() || !pane.references.is_empty();
    let sending = app.state.pending_messages.values().any(|m| m.source == id);
    let waiting =
        pane.status == Status::Waiting || session.terminal.interactive_prompt() || sending;
    let size = sp::COMPOSER_FONT;
    let gutter = super::gutter(ui.max_rect().width());
    let field_top = sp::COMPOSER_TEXT_INSET
        + if has_references {
            sp::REFERENCE_HEIGHT + sp::COMPOSER_INSET
        } else {
            0.
        };
    let field_width = (body.width() - 2. * sp::COMPOSER_TEXT_INSET).max(1.);
    let chrome = field_top + sp::COMPOSER_ROW_GAP + sp::HIT + sp::COMPOSER_INSET;
    let max = (body.height() - gutter - chrome - sp::SECTION_GAP)
        .clamp(sp::COMPOSER_LINE, sp::COMPOSER_LIMIT);
    let field_height = draft_layout(ui, &pane.draft, size, field_width, c.ink)
        .size()
        .y
        .clamp(sp::COMPOSER_LINE, max);
    let height = chrome + field_height;
    let card = Rect::from_min_max(
        pos2(body.left(), body.bottom() - gutter - height),
        pos2(body.right(), body.bottom() - gutter),
    );
    let painter = ui.painter().clone();
    let radius = sp::COMPOSER_RADIUS as u8;
    let bg = if ui.visuals().dark_mode {
        c.surface
    } else {
        mix(c.panel, c.canvas, 0.08)
    };
    painter.rect_filled(card, radius, bg);
    if has_references {
        let row = Rect::from_min_size(
            card.min + egui::Vec2::splat(sp::COMPOSER_TEXT_INSET),
            vec2(field_width, sp::REFERENCE_HEIGHT),
        );
        references(ui, app, id, row, c);
    }
    let field = Rect::from_min_size(
        card.min + vec2(sp::COMPOSER_TEXT_INSET, field_top),
        vec2(field_width, field_height),
    );
    // Let clicks in the padding focus the draft. The editor handles selection itself.
    let writing = Rect::from_min_max(
        pos2(
            card.left(),
            (field.top() - sp::COMPOSER_INSET).max(card.top()),
        ),
        pos2(card.right(), field.bottom() + sp::COMPOSER_ROW_GAP),
    );
    let padding = ui
        .interact(writing, Id::new(("draft-padding", id)), Sense::CLICK)
        .on_hover_cursor(egui::CursorIcon::Text);
    let pane = &app.state.panes[&id];
    let command = if !waiting
        && !session.composing
        && !app.configuring.contains(&id)
        && pane.status != Status::Running
        && app.online(pane.host)
        && app.state.active == Some(id)
        && !app.blocked()
        && !egui::Popup::is_any_open(ui.ctx())
    {
        session
            .commands
            .show(ui, &app.state.settings, id, card, pane.kind, &pane.draft)
    } else {
        None
    };
    if let Some((ref name, run)) = command {
        app.state.panes.get_mut(&id).unwrap().draft.clone_from(name);
        if !run {
            let key = Id::new(("draft", id));
            let mut state = TextEdit::load_state(ui.ctx(), key).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(name.chars().count()),
                )));
            state.store(ui.ctx(), key);
            ui.memory_mut(|m| m.request_focus(key));
        }
    }
    let (at, submit) = editor(
        ui,
        app,
        id,
        field,
        &mut session.composing,
        request || padding.clicked(),
        c,
    );
    let tools = card.shrink(sp::COMPOSER_INSET);
    let left = Rect::from_min_size(
        tools.left_bottom() - vec2(0., sp::HIT),
        egui::Vec2::splat(sp::HIT),
    );
    let right = Rect::from_min_size(
        tools.max - egui::Vec2::splat(sp::HIT),
        egui::Vec2::splat(sp::HIT),
    );
    if at.is_some() && app.state.panes[&id].recipient.is_none() {
        app.workspace_ui.select_reference(id, left.left_top(), at);
    }
    add_menu(ui, app, id, left, c);
    let gap = sp::COMPOSER_TOOL_GAP;
    let pane = &app.state.panes[&id];
    let mut end = right.left_bottom() - vec2(gap, 0.);
    if matches!(pane.kind, Kind::Codex | Kind::Claude | Kind::Pi)
        && pane.host == 0
        && (session.usage.is_some()
            || !session.entries.is_empty()
            || pane.status == Status::Running)
        && end.x - left.right() >= 2. * sp::HIT + gap
    {
        let area =
            Rect::from_min_size(end - egui::Vec2::splat(sp::HIT), egui::Vec2::splat(sp::HIT));
        let mut usage = session.usage;
        if pane.kind == Kind::Claude
            && session.choices.model.ends_with("[1m]")
            && let Some(info) = &mut usage
            && info.limit.is_none()
        {
            info.limit = Some(1_000_000);
        }
        context::show(ui, id, area, usage, app.state.settings.zh(), c);
        end.x = area.left() - gap;
    }
    selectors(
        ui,
        app,
        id,
        Rect::from_min_max(left.right_top() + vec2(gap, 0.), end),
        c,
        waiting,
        session,
    );

    let source = &app.state.panes[&id];
    let applying = app.configuring.contains(&id);
    let stop = !applying && source.status == Status::Running;
    let is_command = slash::is_command(source.kind, &source.draft);
    let login = source.kind == Kind::Claude && session.terminal.login_required;
    let send = !applying
        && (!login || is_command)
        && !waiting
        && !stop
        && source.recipient.is_none()
        && !source.draft.trim().is_empty()
        && source.kind != Kind::Terminal
        && app.online(source.host);
    let hint = if applying {
        app.state.settings.t(
            "正在切换设置，可继续输入",
            "Applying settings. You can keep typing.",
        )
    } else if sending && !stop {
        app.state.settings.t("正在发送…", "Sending…")
    } else if stop {
        app.state.settings.t("停止", "Stop")
    } else if is_command {
        app.state
            .settings
            .t("在终端打开命令", "Open command in terminal")
    } else {
        app.state.settings.t("发送", "Send")
    };
    let button = action(ui, right, Id::new(("send", id)), hint, send || stop);
    button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, send || stop, hint));
    let fg = if stop {
        c.canvas
    } else if send {
        c.on_primary
    } else {
        c.muted
    };
    let bg = if stop {
        c.ink.lerp_to_gamma(c.muted, crate::visual::hover(&button))
    } else if send {
        c.primary_fill(&button)
    } else {
        mix(c.surface, c.muted, 0.14)
    };
    round_button_face(&painter, &button, bg, c);
    if applying || (sending && !stop) {
        egui::Spinner::new()
            .size(sp::COMPOSER_ICON)
            .color(c.accent)
            .paint_at(
                ui,
                Rect::from_center_size(right.center(), egui::Vec2::splat(sp::COMPOSER_ICON + 4.)),
            );
    } else if stop {
        icon(
            &painter,
            right.center(),
            "stop",
            sp::COMPOSER_SMALL_ICON,
            fg,
        );
        if button.clicked() {
            app.interrupt(id);
        }
    } else {
        icon(
            &painter,
            right.center(),
            if is_command { "terminal" } else { "arrow-up" },
            sp::COMPOSER_ICON,
            fg,
        );
        if send
            && (submit || button.clicked() || command.is_some_and(|(_, run)| run))
            && !app.blocked()
        {
            let text = std::mem::take(&mut app.state.panes.get_mut(&id).unwrap().draft);
            app.send(id, text);
            if app.state.active == Some(id) {
                app.focus = Some(id);
            }
        }
    }
    card.top()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{CentralPanel, Context, PointerButton, RawInput};
    use stoat_link::{Choices, Model};
    #[test]
    fn pickers_change_independently_with_keyboard_and_mouse() {
        let ctx = Context::default();
        let choices = Choices {
            model: "One".into(),
            effort: "low".into(),
            models: vec![
                Model {
                    id: "One".into(),
                    label: "One".into(),
                    efforts: vec!["low".into(), "high".into()],
                    default_effort: "low".into(),
                },
                Model {
                    id: "Two".into(),
                    label: "Two".into(),
                    efforts: vec!["medium".into()],
                    default_effort: "medium".into(),
                },
            ],
        };
        let prefs = crate::settings::Settings::default();
        let frame = |events| {
            let mut result = None;
            let _ = ctx.run(
                RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(560., 420.))),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        if let Some(pick) = choice_controls(
                            ui,
                            11,
                            Rect::from_min_size(pos2(30., 350.), vec2(440., 32.)),
                            palette(ctx),
                            &prefs,
                            true,
                            &choices,
                            Kind::Codex,
                        ) {
                            result = Some(pick);
                        }
                    });
                },
            );
            result
        };
        frame(vec![]);
        for (x, expected) in [(44., ("Two", "medium")), (140., ("One", "high"))] {
            let pos = pos2(x, 366.);
            for pressed in [true, false] {
                frame(vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        pressed,
                        button: PointerButton::Primary,
                        modifiers: Modifiers::NONE,
                    },
                ]);
            }
            frame(vec![]);
            assert!(Popup::is_any_open(&ctx));
            let key = |key, pressed| Event::Key {
                key,
                pressed,
                modifiers: Modifiers::NONE,
                physical_key: None,
                repeat: false,
            };
            frame(vec![key(Key::ArrowDown, true)]);
            frame(vec![key(Key::ArrowDown, false)]);
            let picked = frame(vec![key(Key::Enter, true)]);
            assert_eq!(picked, Some((expected.0.into(), expected.1.into())));
            frame(vec![key(Key::Enter, false)]);
            assert!(!Popup::is_any_open(&ctx));
        }
    }
}

#[test]
fn multilingual_draft_paste_and_copy() {
    use egui::{Context, OutputCommand, RawInput};
    let ctx = Context::default();
    crate::visual::install(&ctx);
    for (lang, sample) in crate::visual::languages::SAMPLES.iter().copied().chain([
        (
            "mixed",
            "한국어 355명, 中文 325人。Python API.\nالعربية 123 English\n\nहिन्दी ภาษาไทย",
        ),
        ("jamo", "한글 한글 ㄱㄴㄷ ㅏㅑㅓ"),
    ]) {
        let id = Id::new(("draft-test", lang));
        let mut draft = String::new();
        let mut draw = |events| {
            ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.memory_mut(|m| m.request_focus(id));
                        let rect = Rect::from_min_size(ui.next_widget_position(), vec2(244., 220.));
                        let mut layout = |ui: &Ui, buf: &dyn egui::TextBuffer, width| {
                            draft_layout(ui, buf.as_str(), 16., width, Color32::WHITE)
                        };
                        let edit = TextEdit::multiline(&mut draft)
                            .id(id)
                            .desired_width(rect.width())
                            .frame(false)
                            .margin(0)
                            .layouter(&mut layout);
                        let out = show_draft(ui, rect, edit);
                        assert_eq!(out.galley.text(), draft);
                    });
                },
            )
        };
        draw(vec![]);
        draw(vec![Event::Paste(sample.to_owned())]);
        draw(vec![Event::Key {
            key: Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }]);
        let out = draw(vec![Event::Copy]);
        assert_eq!(
            out.platform_output.commands,
            [OutputCommand::CopyText(sample.into())],
            "{lang}"
        );
        assert_eq!(draft, sample, "{lang}");
    }
}
