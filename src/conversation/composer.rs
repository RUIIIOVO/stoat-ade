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

fn job(text: &str, size: f32, width: f32, color: Color32) -> egui::text::LayoutJob {
    let mut job =
        egui::text::LayoutJob::simple(text.to_owned(), FontId::proportional(size), color, width);
    for section in &mut job.sections {
        section.format.line_height = Some((size * 1.5).max(24.));
    }
    job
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
    if can_focus && request {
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
    field.set_clip_rect(rect.intersect(ui.clip_rect()));
    let mut layout = |ui: &Ui, buf: &dyn egui::TextBuffer, width: f32| {
        ui.painter()
            .layout_job(job(buf.as_str(), size, width, c.ink))
    };
    let input = ScrollArea::vertical()
        .id_salt(("input", id))
        .min_scrolled_height(0.)
        .scroll_source(egui::scroll_area::ScrollSource::MOUSE_WHEEL)
        .animated(false)
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut field, |ui| {
            let mut input = TextEdit::multiline(&mut pane.draft)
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
                .min_size(vec2(rect.width(), 24.))
                .desired_width(rect.width())
                .desired_rows(1)
                .layouter(&mut layout)
                .show(ui);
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
                    input.state.clone().store(ui.ctx(), key);
                }
                ui.scroll_to_rect(rect, None);
                super::scroll_selection(ui, rect);
            }
            input
        })
        .inner;
    if pane.draft.is_empty() {
        field.painter().text(
            rect.left_top() + vec2(0., 12.),
            Align2::LEFT_CENTER,
            hint,
            FontId::proportional(size),
            c.muted,
        );
    }
    if input.response.changed() {
        pane.mirror.pending = false;
        ui.ctx().request_repaint();
    }
    (input.response.has_focus(), submit)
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

fn add_menu(ui: &mut Ui, app: &mut App, id: u64, rect: Rect, c: Palette) {
    let prefs = &app.state.settings;
    let button = action(
        ui,
        rect,
        Id::new(("add", id)),
        prefs.t("附件与智能体", "Attach or mention"),
        true,
    );
    ui.painter()
        .circle_filled(rect.center(), 16., crate::visual::tint(&button, c.hover));
    icon(ui.painter(), rect.center(), "plus", 20., c.muted);
    let pane = &app.state.panes[&id];
    let local = pane
        .recipient
        .and_then(|v| app.state.panes.get(&v))
        .unwrap_or(pane)
        .host
        == 0;
    let mut pick = None;
    Popup::menu(&button)
        .frame(crate::visual::popup_frame(ui.style(), sp::MENU_INSET))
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
                    ui.painter()
                        .rect_filled(row, 8, crate::visual::tint(&response, c.hover));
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
    let width = (p
        .layout_no_wrap(context.clone(), FontId::proportional(12.), c.muted)
        .size()
        .x
        .max(
            p.layout_no_wrap(title.to_owned(), FontId::proportional(13.), c.accent)
                .size()
                .x,
        )
        + 104.)
        .min(rect.width());
    let rect = Rect::from_min_size(rect.min, vec2(width, rect.height()));
    p.rect_filled(rect, 8, c.selected);
    let remove = Rect::from_center_size(rect.right_center() - vec2(16., 0.), vec2(32., 32.));
    let change = Rect::from_min_max(rect.min, pos2(remove.left(), rect.bottom()));
    icon(
        p,
        rect.left_center() + vec2(20., 0.),
        "at-sign",
        16.,
        c.accent,
    );
    icon(
        p,
        change.right_center() - vec2(12., 0.),
        "chevron-down",
        14.,
        c.accent,
    );
    icon(p, remove.center(), "x", 16., c.muted);
    let labels = p.with_clip_rect(ui.clip_rect().intersect(change.shrink2(vec2(24., 0.))));
    let title_rect = labels.text(
        change.left_center() + vec2(36., -10.),
        Align2::LEFT_CENTER,
        &title,
        FontId::proportional(13.),
        c.accent,
    );
    let context_rect = labels.text(
        change.left_center() + vec2(36., 10.),
        Align2::LEFT_CENTER,
        &context,
        FontId::proportional(12.),
        c.muted,
    );
    let detail = if title_rect.right().max(context_rect.right()) > labels.clip_rect().right() {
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
        return value;
    }
    match value {
        "minimal" => "最低",
        "low" => "低",
        "medium" => "中",
        "high" => "高",
        "xhigh" => "很高",
        "max" => "最高",
        "ultra" => "超高",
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
    if pane.recipient.is_some() || bounds.width() < 52. {
        return;
    }
    if app.configuring.contains(&id) {
        ui.painter().text(
            bounds.left_center(),
            Align2::LEFT_CENTER,
            prefs.t("正在应用设置…", "Applying settings…"),
            FontId::proportional(13.),
            c.muted,
        );
        return;
    }
    let available = !waiting && pane.status != Status::Running && app.online(pane.host);
    if let Some((model, effort)) = choice_controls(ui, id, bounds, c, prefs, available, choices) {
        app.configure(id, model, effort)
    }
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
    let full = if zh {
        format!("推理 · {level}")
    } else {
        format!("Reasoning · {level}")
    };
    let strength = if !level.is_empty() && bounds.width() > 360. {
        &full
    } else {
        level
    };
    let names = [prefs.t("模型", "Model"), prefs.t("推理强度", "Reasoning")];
    let measure = |s: &str| {
        let text = ui
            .painter()
            .layout_no_wrap(s.to_owned(), FontId::proportional(13.), c.muted)
            .size()
            .x;
        (text / sp::DETAIL_GAP).ceil() * sp::DETAIL_GAP + 2. * sp::CONTROL_GAP + sp::MENU_TRAILING
    };
    let first_width = measure(if label.is_empty() { names[0] } else { label })
        .min((bounds.width() * 0.62).max(24.));
    let mut x = bounds.left();
    let mut pick = None;
    for (i, value) in [label, strength].into_iter().enumerate() {
        let options = if i == 0 {
            choices
                .models
                .iter()
                .map(|m| (m.id.as_str(), m.label.as_str()))
                .collect::<Vec<_>>()
        } else {
            model
                .into_iter()
                .flat_map(|m| m.efforts.iter())
                .map(|s| (s.as_str(), effort_name(s, zh)))
                .collect()
        };
        let title = if value.is_empty() { names[i] } else { value };
        let width = if i == 0 {
            first_width
        } else {
            measure(title).min(bounds.right() - x)
        };
        let rect = Rect::from_min_size(pos2(x, bounds.top()), vec2(width, sp::HIT));
        x += width + sp::DETAIL_GAP;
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
        let hot = if enabled {
            crate::visual::hover(&button)
        } else {
            0.
        };
        ui.painter()
            .rect_filled(rect, 8, c.hover.gamma_multiply(hot));
        let color = if enabled {
            c.muted.lerp_to_gamma(c.ink, hot)
        } else {
            c.subtle
        };
        let mut job = egui::text::LayoutJob::simple_singleline(
            title.into(),
            FontId::proportional(13.),
            color,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(
            (width - 2. * sp::CONTROL_GAP - sp::MENU_TRAILING).max(1.),
        );
        let g = ui.painter().layout_job(job);
        if enabled && g.elided {
            button.clone().on_hover_text(title);
        }
        ui.painter().galley(
            rect.left_center() + vec2(sp::CONTROL_GAP, -g.size().y / 2.),
            g,
            color,
        );
        icon(
            ui.painter(),
            rect.right_center() - vec2(sp::ITEM_GAP, 0.),
            "chevron-down",
            sp::MENU_TRAILING,
            color,
        );
        if !enabled {
            continue;
        }
        let current = if i == 0 {
            &choices.model
        } else {
            &choices.effort
        };
        let selected = options.iter().position(|(key, _)| key == current);
        let cursor_id = button_id.with("cursor");
        let opening = button.clicked();
        let mut choose = None;
        let menu_width = if i == 0 { 232. } else { 156. };
        Popup::menu(&button)
            .frame(crate::visual::popup_frame(ui.style(), sp::MENU_INSET))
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
                    names[i],
                    FontId::proportional(12.),
                    c.muted,
                );
                ui.painter().hline(
                    caption.shrink2(vec2(sp::ROW_INSET, 0.)).x_range(),
                    caption.bottom(),
                    (1., c.line),
                );
                ui.add_space(sp::DETAIL_GAP);
                let rows = (((bounds.top() - sp::HIT - 2. * sp::MENU_INSET - 2. * sp::CONTROL_GAP)
                    / sp::MENU_ROW)
                    .floor() as usize)
                    .clamp(3, 9);
                ScrollArea::vertical()
                    .id_salt(("options", id, i))
                    .max_height(rows as f32 * sp::MENU_ROW)
                    .scroll_bar_visibility(if n > rows {
                        egui::scroll_area::ScrollBarVisibility::AlwaysVisible
                    } else {
                        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
                    })
                    .show(ui, |ui| {
                        for (index, (_, text)) in options.iter().enumerate() {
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
                                area,
                                7,
                                if chosen {
                                    c.selected
                                } else {
                                    crate::visual::tint(&row, c.hover)
                                },
                            );
                            let color = if chosen { c.accent } else { c.ink };
                            let mut title = egui::text::LayoutJob::simple_singleline(
                                text.to_string(),
                                FontId::proportional(14.),
                                color,
                            );
                            title.wrap = egui::text::TextWrapping::truncate_at_width(
                                (area.width()
                                    - 2. * sp::ROW_INSET
                                    - sp::MENU_TRAILING
                                    - sp::CONTROL_GAP)
                                    .max(1.),
                            );
                            let label = ui.painter().layout_job(title);
                            ui.painter().galley(
                                area.left_center() + vec2(sp::ROW_INSET, -label.size().y * 0.5),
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
    let peer_height = if target.is_some() {
        sp::BAR + sp::CONTROL_GAP
    } else {
        0.
    };
    let max = (body.height() - 128. - peer_height).clamp(24., 144.);
    let field_height = ui
        .painter()
        .layout_job(job(
            &pane.draft,
            size,
            body.width() - 2. * sp::BLOCK_GAP,
            c.ink,
        ))
        .size()
        .y
        .clamp(24., max);
    let height = sp::BLOCK_GAP + field_height + sp::ITEM_GAP + sp::HIT + sp::ITEM_GAP + peer_height;
    let card = Rect::from_min_max(
        pos2(body.left(), body.bottom() - sp::GUTTER - height),
        pos2(body.right(), body.bottom() - sp::GUTTER),
    );
    let painter = ui.painter().clone();
    let shadow = egui::epaint::Shadow {
        offset: [0, 3],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(if ui.visuals().dark_mode { 32 } else { 12 }),
    };
    painter.add(shadow.as_shape(card, 20));
    painter.rect_filled(card, 20, c.surface);
    if let Some(peer) = target {
        recipient(
            ui,
            app,
            id,
            peer,
            Rect::from_min_size(
                card.min + egui::Vec2::splat(sp::ITEM_GAP),
                vec2(card.width() - 2. * sp::ITEM_GAP, sp::BAR),
            ),
            c,
        );
    }
    let offset = if cfg!(target_os = "macos") && !app.state.panes[&id].draft.is_empty() {
        2.
    } else {
        0.
    };
    let field = Rect::from_min_size(
        card.min + vec2(sp::BLOCK_GAP, sp::BLOCK_GAP + peer_height + offset),
        vec2(card.width() - 2. * sp::BLOCK_GAP, field_height),
    );
    let (focused, submit) = editor(ui, app, id, field, &mut session.composing, request, c);
    // A split already has a focus outline. Never flash a second one as
    // focus moves from the old draft to the new pane.
    let stroke = if multi {
        c.outline
    } else {
        let amount = crate::visual::fade(ui.ctx(), Id::new(("draft-outline", id)), focused);
        c.outline.lerp_to_gamma(c.accent, 0.55 * amount)
    };
    painter.rect_stroke(card, 20, (1., stroke), StrokeKind::Inside);
    let left = Rect::from_min_size(
        card.left_bottom()
            + vec2(
                sp::BLOCK_GAP - (sp::HIT - 16.) / 2.,
                -sp::HIT - sp::ITEM_GAP,
            ),
        egui::Vec2::splat(sp::HIT),
    );
    let right = Rect::from_min_size(
        card.right_bottom() - egui::Vec2::splat(sp::HIT + sp::ITEM_GAP),
        egui::Vec2::splat(sp::HIT),
    );
    add_menu(ui, app, id, left, c);
    selectors(
        ui,
        app,
        id,
        Rect::from_min_max(
            left.right_top() + vec2(sp::DETAIL_GAP, 0.),
            right.left_bottom() - vec2(sp::DETAIL_GAP, 0.),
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
    let fg = if send || stop { c.canvas } else { c.muted };
    let amount = crate::visual::hover(&button);
    let bg = if stop {
        c.ink.lerp_to_gamma(c.muted, amount)
    } else if send {
        mix(c.accent, c.ink, 0.12 * amount)
    } else {
        mix(c.surface, c.muted, 0.14)
    };
    painter.circle_filled(right.center(), 16., bg);
    if button.has_focus() {
        painter.circle_stroke(right.center(), 19., (1.5, c.accent));
    }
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
