use super::mix;
use crate::spacing as sp;
use crate::{
    app::{App, Kind, Status},
    visual::{Palette, icon, palette},
};
use egui::{
    Align2, Color32, Event, FontId, Id, ImeEvent, Key, KeyboardShortcut, Modifiers, Popup, Rect,
    ScrollArea, Sense, StrokeKind, TextEdit, Ui, UiBuilder, pos2, vec2,
};

const CONTROL_RADIUS: u8 = sp::COMPOSER_CONTROL_RADIUS as u8;
const METER: f32 = 16.;

fn menu_frame(ui: &Ui) -> egui::Frame {
    crate::visual::popup_frame(ui.style(), sp::MENU_INSET).corner_radius(sp::MENU_RADIUS)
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
    let line = (size * 1.5).max(sp::COMPOSER_LINE).round_to_pixels(scale);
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
) -> (bool, bool) {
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
    let size = prefs.chat_size;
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
        prefs.t("输入要转发的消息", "Write a message").to_owned()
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
    (input.response.has_focus(), submit)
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
        prefs.t("附件与智能体", "Attach or mention"),
        true,
    );
    let pane = &app.state.panes[&id];
    let local = pane
        .recipient
        .and_then(|v| app.state.panes.get(&v))
        .unwrap_or(pane)
        .host
        == 0;
    let mut pick = None;
    Popup::menu(&button)
        .frame(menu_frame(ui))
        .align(egui::RectAlign::TOP_START)
        .gap(sp::MENU_GAP)
        .width(216.)
        .show(|ui| {
            ui.set_width(216. - 2. * sp::MENU_INSET);
            ui.spacing_mut().item_spacing.y = 0.;
            for (peer, name, title) in [
                (
                    false,
                    "paperclip",
                    prefs.t("引用本机文件", "Reference local files"),
                ),
                (true, "at-sign", prefs.t("发送给智能体", "Send to agent")),
            ] {
                let enabled = peer || local;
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
                    row.left_center() + vec2(sp::ROW_INSET + sp::TREE_ICON * 0.5, 0.),
                    name,
                    18.,
                    c.muted,
                );
                ui.painter().text(
                    row.left_center() + vec2(sp::ROW_INSET + sp::TREE_ICON + sp::ITEM_GAP, 0.),
                    Align2::LEFT_CENTER,
                    title,
                    FontId::proportional(14.),
                    fg,
                );
                if !enabled {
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
        mix(c.surface, c.muted, 0.08 + hot * 0.06)
    };
    round_button_face(ui.painter(), &button, bg, c);
    icon(
        ui.painter(),
        rect.center(),
        "plus",
        20.,
        if open {
            c.accent
        } else {
            c.muted.lerp_to_gamma(c.ink, hot)
        },
    );
    match pick {
        Some(true) => app.workspace_ui.select_recipient(id),
        Some(false) => {
            // The native client receives only the visible, editable text.
            // File paths are explicit references. No hidden upload or prompt.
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

fn recipient(ui: &Ui, app: &mut App, id: u64, target: u64, rect: Rect, c: Palette) {
    let prefs = &app.state.settings;
    let contact = app.state.panes.get(&target);
    let title = contact.map_or_else(
        || prefs.t("会话已关闭", "Closed session").to_owned(),
        |p| app.workspace_ui.title(p),
    );
    let context = contact.map_or_else(String::new, |p| {
        let host = app.host(p.host).map_or("", |h| h.label(prefs));
        format!("{} · {} · {}", p.kind.name(), host, p.cwd)
    });
    let p = ui.painter();
    let name = p.layout_no_wrap(title.clone(), FontId::proportional(13.), c.accent);
    let info = p.layout_no_wrap(context.clone(), FontId::proportional(12.), c.muted);
    let leading = sp::ITEM_GAP + sp::MENU_TRAILING + sp::CONTROL_GAP;
    let trailing = sp::CONTROL_GAP + sp::MENU_TRAILING + sp::DETAIL_GAP;
    let width = (leading + name.size().x.max(info.size().x) + trailing + sp::HIT).min(rect.width());
    let rect = Rect::from_min_size(rect.min, vec2(width, rect.height()));
    p.rect_filled(rect, CONTROL_RADIUS, c.selected);
    let remove = Rect::from_center_size(
        rect.right_center() - vec2(sp::HIT / 2., 0.),
        egui::Vec2::splat(sp::HIT),
    );
    let change = Rect::from_min_max(rect.min, pos2(remove.left(), rect.bottom()));
    icon(
        p,
        rect.left_center() + vec2(sp::ITEM_GAP + sp::MENU_TRAILING / 2., 0.),
        "at-sign",
        sp::MENU_TRAILING,
        c.accent,
    );
    crate::visual::chevron(
        p,
        Id::new(("recipient-chevron", id)),
        change.right_center() - vec2(sp::DETAIL_GAP + sp::MENU_TRAILING / 2., 0.),
        crate::visual::Chevron::Menu,
        app.workspace_ui.choosing_recipient(id),
        c.accent,
    );
    icon(p, remove.center(), "x", 16., c.muted);
    let space = change.width() - leading - trailing;
    let center = change.left_center() + vec2(leading, 0.);
    let offset = (sp::BLOCK_GAP + sp::DETAIL_GAP) / 2.;
    let mut clipped = false;
    for (line, y, size, color) in [(name, -offset, 13., c.accent), (info, offset, 12., c.muted)] {
        let (label, shortened) = fit_label(p, line, space, size, color);
        clipped |= shortened;
        p.galley(center + vec2(0., y - label.size().y / 2.), label, color);
    }
    let detail = if clipped {
        format!("{title}\n{context}")
    } else {
        String::new()
    };
    if action(ui, change, Id::new(("change-peer", id)), &detail, true).clicked() {
        app.workspace_ui.select_recipient(id);
    }
    if action(
        ui,
        remove,
        Id::new(("remove-peer", id)),
        prefs.t("移除收件人", "Remove recipient"),
        true,
    )
    .clicked()
    {
        app.state.panes.get_mut(&id).unwrap().recipient = None;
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
    choices: &stoat_link::Choices,
) {
    let prefs = &app.state.settings;
    let pane = &app.state.panes[&id];
    if pane.recipient.is_some() || bounds.width() < 2. * sp::HIT + sp::DETAIL_GAP {
        return;
    }
    if app.configuring.contains(&id) {
        ui.painter()
            .with_clip_rect(ui.clip_rect().intersect(bounds))
            .text(
                bounds.left_center(),
                Align2::LEFT_CENTER,
                prefs.t("正在应用设置…", "Applying settings…"),
                FontId::proportional(13.),
                c.muted,
            );
        return;
    }
    if choices.models.is_empty() && choices.model.is_empty() {
        return;
    }
    let available = !waiting && pane.status != Status::Running && app.online(pane.host);
    if let Some((model, effort)) = choice_controls(ui, id, bounds, c, prefs, available, choices) {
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

fn effort_meter(
    p: &egui::Painter,
    center: egui::Pos2,
    value: &str,
    levels: &[String],
    color: Color32,
) {
    // The same UI serves agents with different sets of ordered levels.
    // Automatic and persistent modes are not points on that scale.
    const SCALE: [&str; 7] = ["minimal", "low", "medium", "high", "xhigh", "max", "ultra"];
    let off = matches!(value, "off" | "none");
    if !off && !SCALE.contains(&value) {
        icon(p, center, "sliders", METER, color);
        return;
    }
    let steps = SCALE
        .iter()
        .filter(|step| levels.iter().any(|e| e == **step));
    let count = steps.clone().count().max(1);
    let filled = steps.take_while(|step| **step != value).count() + 1;
    let pitch = (METER / count as f32).min(4.);
    for i in 0..count {
        let height = 4. + 9. * i as f32 / (count - 1).max(1) as f32;
        let x = (i as f32 - (count - 1) as f32 * 0.5) * pitch;
        let bar = Rect::from_center_size(
            center + vec2(x, 6. - height * 0.5),
            vec2(if count > 4 { 1.5 } else { 2. }, height),
        );
        p.rect_filled(
            bar,
            1,
            if !off && i < filled {
                color
            } else {
                color.gamma_multiply(0.24)
            },
        );
    }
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
    let center = rect.right_center() - vec2(inset + sp::MENU_TRAILING / 2., 0.);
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
) -> Option<(String, String)> {
    let model = choices.current();
    let label = model.map(|m| m.label.as_str()).unwrap_or(&choices.model);
    let zh = prefs.zh();
    let level = effort_name(&choices.effort, zh);
    let names = [prefs.t("模型", "Model"), prefs.t("推理强度", "Reasoning")];
    let label = if label.is_empty() { names[0] } else { label };
    let levels = model.map_or(&[][..], |m| m.efforts.as_slice());
    let has_effort = !levels.is_empty();
    let strength = if level.is_empty() { names[1] } else { level };
    let inset = if bounds.width() < 160. {
        sp::DETAIL_GAP
    } else {
        sp::CONTROL_GAP
    };
    let button_padding = 2. * inset + sp::DETAIL_GAP + sp::MENU_TRAILING;
    let width_for = |s: &str| {
        let text = ui
            .painter()
            .layout_no_wrap(s.to_owned(), FontId::proportional(13.), c.muted);
        sp::ceil_to_grid(text.size().x) + button_padding
    };
    let natural = width_for(label);
    let room = bounds.width() - sp::CONTROL_GAP;
    let meter_width =
        if has_effort && natural + width_for(strength) + METER + sp::CONTROL_GAP <= room {
            METER + sp::CONTROL_GAP
        } else {
            0.
        };
    let effort_width = width_for(strength) + meter_width;
    let first_width = if has_effort {
        natural.min(room - effort_width.min(room / 2.))
    } else {
        natural.min(bounds.width())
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
        if i == 1 {
            ui.painter().vline(
                x - sp::DETAIL_GAP,
                rect.shrink(sp::CONTROL_GAP).y_range(),
                (1., c.line),
            );
        }
        x += width + sp::CONTROL_GAP;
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
            choice_menu(ui, &button, i, names[i], &options, selected, levels, c)
        } else {
            None
        };
        let (open, color) = picker_face(ui, &button, enabled, inset, c);
        let meter = if i == 1 { meter_width } else { 0. };
        if meter > 0. {
            effort_meter(
                ui.painter(),
                rect.left_center() + vec2(inset + METER / 2., 0.),
                &choices.effort,
                levels,
                if open || !enabled { color } else { c.muted },
            );
        }
        let text = ui
            .painter()
            .layout_no_wrap(title.to_owned(), FontId::proportional(13.), color);
        let (g, clipped) = fit_label(
            ui.painter(),
            text,
            rect.width() - button_padding - meter,
            13.,
            color,
        );
        if !open && !options.is_empty() && (clipped || i == 1) {
            button
                .clone()
                .on_hover_text(format!("{} · {title}", names[i]));
        }
        ui.painter().galley(
            rect.left_center() + vec2(inset + meter, -g.size().y / 2.),
            g,
            color,
        );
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
    levels: &[String],
    c: Palette,
) -> Option<usize> {
    let cursor_id = button.id.with("cursor");
    let opening = button.clicked();
    let mut choose = None;
    let menu_width = if i == 0 { 232. } else { 168. };
    Popup::menu(button)
        .open_memory(None)
        .frame(menu_frame(ui))
        .align(egui::RectAlign::TOP_START)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .gap(sp::MENU_GAP)
        .width(menu_width)
        .show(|ui| {
            ui.set_width(menu_width - 2. * sp::MENU_INSET);
            let n = options.len();
            let mut cursor = ui
                .data(|d| d.get_temp::<usize>(cursor_id))
                .unwrap_or_default()
                .min(n - 1);
            let mut moved = opening;
            if opening {
                cursor = selected.unwrap_or(0);
            } else {
                ui.input_mut(|input| {
                    for (key, next) in [
                        (Key::ArrowDown, (cursor + 1) % n),
                        (Key::ArrowUp, (cursor + n - 1) % n),
                        (Key::Home, 0),
                        (Key::End, n - 1),
                    ] {
                        if input.consume_key(Modifiers::NONE, key) {
                            cursor = next;
                            moved = true;
                            break;
                        }
                    }
                    if input.consume_key(Modifiers::NONE, Key::Enter) {
                        choose = Some(cursor);
                    }
                });
            }
            ui.spacing_mut().item_spacing.y = 0.;
            let caption = ui.allocate_space(vec2(ui.available_width(), sp::HIT)).1;
            ui.painter().text(
                caption.left_center() + vec2(sp::ROW_INSET, 0.),
                Align2::LEFT_CENTER,
                caption_text,
                FontId::proportional(12.),
                c.muted,
            );
            ui.add_space(sp::DETAIL_GAP);
            let rows = (((button.rect.top() - sp::HIT - 2. * sp::MENU_INSET - 2. * sp::CONTROL_GAP)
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
                        ui.painter().rect_filled(
                            crate::visual::list_highlight(area),
                            CONTROL_RADIUS,
                            crate::visual::tint(&row, c.hover),
                        );
                        let color = if chosen { c.accent } else { c.ink };
                        let mut inset = sp::ROW_INSET;
                        if i == 1 {
                            effort_meter(
                                ui.painter(),
                                area.left_center() + vec2(inset + METER / 2., 0.),
                                key,
                                levels,
                                if chosen { c.accent } else { c.muted },
                            );
                            inset += METER + sp::CONTROL_GAP;
                        }
                        let mut title = egui::text::LayoutJob::simple_singleline(
                            text.to_string(),
                            FontId::proportional(14.),
                            color,
                        );
                        title.wrap = egui::text::TextWrapping::truncate_at_width(
                            (area.width()
                                - inset
                                - sp::ROW_INSET
                                - sp::MENU_TRAILING
                                - sp::CONTROL_GAP)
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
                                    - vec2(sp::ROW_INSET + sp::MENU_TRAILING / 2., 0.),
                                "check",
                                15.,
                                c.accent,
                            );
                        }
                        if moved && index == cursor {
                            // The menu already consumed the arrow key; avoid a second
                            // directional focus move at the end of this frame.
                            ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                            row.request_focus();
                            row.scroll_to_me(None);
                        } else if !moved && row.has_focus() {
                            cursor = index;
                        }
                        if row.clicked() {
                            choose = Some(index);
                        }
                    }
                });
            ui.data_mut(|d| d.insert_temp(cursor_id, cursor));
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
    multi: bool,
) -> f32 {
    let c = palette(ui.ctx());
    let pane = &app.state.panes[&id];
    let target = pane.recipient;
    let waiting = pane.status == Status::Waiting || session.terminal.interactive_prompt();
    let size = app.state.settings.chat_size;
    // The recipient and draft share one card. Only the first row pays the
    // top inset, and the bottom gutter matches the pane's horizontal gutters.
    let gutter = super::gutter(ui.max_rect().width());
    let field_top = if target.is_some() {
        sp::COMPOSER_INSET + sp::RECIPIENT_HEIGHT + sp::COMPOSER_ROW_GAP
    } else {
        sp::COMPOSER_TEXT_INSET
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
    let shadow = egui::epaint::Shadow {
        offset: [0, 3],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(if ui.visuals().dark_mode { 32 } else { 12 }),
    };
    let radius = sp::COMPOSER_RADIUS as u8;
    painter.add(shadow.as_shape(card, radius));
    painter.rect_filled(card, radius, c.surface);
    if let Some(peer) = target {
        recipient(
            ui,
            app,
            id,
            peer,
            Rect::from_min_size(
                card.min + egui::Vec2::splat(sp::COMPOSER_INSET),
                vec2(card.width() - 2. * sp::COMPOSER_INSET, sp::RECIPIENT_HEIGHT),
            ),
            c,
        );
    }
    let field = Rect::from_min_size(
        card.min + vec2(sp::COMPOSER_TEXT_INSET, field_top),
        vec2(field_width, field_height),
    );
    // Let clicks in the padding focus the draft. The editor handles selection itself.
    let writing = Rect::from_min_max(
        pos2(
            card.left(),
            (field.top() - sp::COMPOSER_ROW_GAP).max(card.top()),
        ),
        pos2(card.right(), field.bottom() + sp::COMPOSER_ROW_GAP),
    );
    let padding = ui
        .interact(writing, Id::new(("draft-padding", id)), Sense::CLICK)
        .on_hover_cursor(egui::CursorIcon::Text);
    let (focused, submit) = editor(
        ui,
        app,
        id,
        field,
        &mut session.composing,
        request || padding.clicked(),
        c,
    );
    // A split already has a focus outline. Never flash a second one as
    // focus moves from the old draft to the new pane.
    let stroke = if multi {
        c.outline
    } else {
        let amount = crate::visual::fade(ui.ctx(), Id::new(("draft-outline", id)), focused);
        c.outline.lerp_to_gamma(c.accent, 0.55 * amount)
    };
    painter.rect_stroke(card, radius, (1., stroke), StrokeKind::Inside);
    let tools = card.shrink(sp::COMPOSER_INSET);
    let left = Rect::from_min_size(
        tools.left_bottom() - vec2(0., sp::HIT),
        egui::Vec2::splat(sp::HIT),
    );
    let right = Rect::from_min_size(
        tools.max - egui::Vec2::splat(sp::HIT),
        egui::Vec2::splat(sp::HIT),
    );
    add_menu(ui, app, id, left, c);
    let gap = if card.width() <= sp::PANE_MIN_WIDTH {
        sp::DETAIL_GAP
    } else {
        sp::COMPOSER_TOOL_GAP
    };
    selectors(
        ui,
        app,
        id,
        Rect::from_min_max(
            left.right_top() + vec2(gap, 0.),
            right.left_bottom() - vec2(gap, 0.),
        ),
        c,
        waiting,
        &session.choices,
    );

    let source = &app.state.panes[&id];
    let target = source
        .recipient
        .map_or(Some(source), |peer| app.state.panes.get(&peer));
    let stop = source.status == Status::Running && source.recipient.is_none();
    let target_blocked = source.recipient.is_some_and(|id| {
        app.conversation_ui
            .sessions
            .get_mut(&id)
            .is_some_and(|other| other.terminal.interactive_prompt())
    });
    let send = !app.configuring.contains(&id)
        && !waiting
        && !target_blocked
        && !source.draft.trim().is_empty()
        && target.is_some_and(|t| {
            t.kind != Kind::Terminal
                && app.online(t.host)
                && !matches!(t.status, Status::Running | Status::Waiting)
        });
    let hint = if stop {
        app.state.settings.t("停止", "Stop")
    } else {
        app.state.settings.t("发送", "Send")
    };
    let button = action(ui, right, Id::new(("send", id)), hint, send || stop);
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
    if stop {
        icon(&painter, right.center(), "stop", 16., fg);
        if button.clicked() {
            app.interrupt(id);
        }
    } else {
        icon(&painter, right.center(), "arrow-up", 20., fg);
        if send && (submit || button.clicked()) && !app.blocked() {
            let text = std::mem::take(&mut app.state.panes.get_mut(&id).unwrap().draft);
            app.send(id, text);
            app.focus = Some(id);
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
                        ) {
                            result = Some(pick);
                        }
                    });
                },
            );
            result
        };
        frame(vec![]);
        for (x, expected) in [(44., ("Two", "medium")), (105., ("One", "high"))] {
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
