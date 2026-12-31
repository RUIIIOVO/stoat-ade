use super::{Appearance, Cursor, Language, Settings, controls::*, ligature};
use crate::spacing as sp;
use crate::{
    app::{App, Kind},
    visual::{icon, palette},
};
use egui::{Align2, CornerRadius, FontId, Rect, Shape, StrokeKind, Ui, pos2, vec2};
use stoat_link::preferences::Preferences;

pub(super) fn general(ui: &mut Ui, s: &mut Settings) {
    group(ui, s.t("界面", "Interface"), |ui| {
        let rect = row(ui, s.t("语言", "Language"), true);
        let options = [
            (Language::System, s.t("跟随系统", "System")),
            (Language::Chinese, "简体中文"),
            (Language::English, "English"),
        ];
        choose(
            ui,
            right_box(rect, sp::SETTINGS_FIELD),
            "language",
            &mut s.language,
            &options,
        );
        let label = s.t(
            "启动时恢复上次打开的会话",
            "Reopen the last session on launch",
        );
        let rect = row(ui, label, false);
        toggle(ui, rect, "restore", label, &mut s.restore);
    });
    group(ui, s.t("对话", "Conversations"), |ui| {
        let rect = row(ui, s.t("发送消息", "Send message"), true);
        let modified = if cfg!(target_os = "macos") {
            "⌘Enter"
        } else {
            "Ctrl+Enter"
        };
        choose(
            ui,
            right_box(rect, sp::SETTINGS_FIELD),
            "enter",
            &mut s.send_with_command,
            &[(false, "Enter"), (true, modified)],
        );
        let label = s.t(
            "选中会话时自动聚焦输入框",
            "Focus input when selecting a conversation",
        );
        let rect = row(ui, label, true);
        toggle(ui, rect, "auto-focus-input", label, &mut s.auto_focus_input);
    });
}

fn theme_sample(ui: &Ui, r: Rect, theme: Appearance) {
    let day = crate::visual::theme(false);
    let night = crate::visual::theme(true);
    let (light, dark) = (day.panel, night.canvas);
    let ink = match theme {
        Appearance::Light => day.ink,
        Appearance::Dark => night.ink,
        Appearance::System => day.muted,
    };
    let painter = ui.painter();
    painter.rect_filled(
        r,
        12,
        if theme == Appearance::Dark {
            dark
        } else {
            light
        },
    );
    if theme == Appearance::System {
        let mid = r.center().x;
        let right = Rect::from_min_max(pos2(mid + 16., r.top()), r.max);
        painter.rect_filled(
            right,
            CornerRadius {
                nw: 0,
                sw: 0,
                ne: 12,
                se: 12,
            },
            dark,
        );
        painter.add(Shape::convex_polygon(
            vec![
                right.min,
                pos2(mid + 17., r.top()),
                pos2(mid + 17., r.bottom()),
                pos2(mid - 16., r.bottom()),
            ],
            dark,
            egui::Stroke::NONE,
        ));
    }
    for (x, y, w, h, a) in [
        (0.06, 0.12, 0.24, 0.76, 0.13),
        (0.37, 0.24, 0.46, 0.08, 0.72),
        (0.37, 0.42, 0.32, 0.08, 0.25),
    ] {
        let item = Rect::from_min_size(r.min + r.size() * vec2(x, y), r.size() * vec2(w, h));
        painter.rect_filled(item, 4, ink.gamma_multiply(a));
    }
}

pub(super) fn appearance(ui: &mut Ui, s: &mut Settings) {
    let p = palette(ui.ctx());
    let title = row_rect(ui, 20.);
    heading(ui, title, s.t("主题", "Theme"), 13.);
    ui.add_space(sp::CONTROL_GAP);
    let rect = row_rect(ui, 116.);
    let width = (rect.width() - 2. * sp::BLOCK_GAP) / 3.;
    for (index, (key, label)) in [
        (Appearance::System, s.t("跟随系统", "System")),
        (Appearance::Light, s.t("浅色", "Light")),
        (Appearance::Dark, s.t("深色", "Dark")),
    ]
    .into_iter()
    .enumerate()
    {
        let tile = Rect::from_min_size(
            rect.min + vec2(index as f32 * (width + sp::BLOCK_GAP), 0.),
            vec2(width, 116.),
        );
        let sample = Rect::from_min_size(tile.min, vec2(width, 88.));
        let resp = hit(ui, tile, ("theme", index), label);
        if resp.clicked() {
            s.theme = key;
        }
        let selected = s.theme == key;
        theme_sample(ui, sample, key);
        let hover = crate::visual::hover(&resp);
        if selected || hover > 0. {
            ui.painter().rect_stroke(
                sample.expand(3.),
                15,
                (
                    2.,
                    if selected {
                        p.accent
                    } else {
                        p.outline.gamma_multiply(hover)
                    },
                ),
                StrokeKind::Middle,
            );
        }
        let marker = if selected {
            sp::DETAIL_GAP + sp::MENU_TRAILING
        } else {
            0.
        };
        let title = text(
            ui,
            tile.center_bottom() - vec2(marker * 0.5, 10.),
            Align2::CENTER_CENTER,
            label,
            14.,
            if selected { p.accent } else { p.ink },
        );
        if selected {
            icon(
                ui.painter(),
                title.right_center() + vec2(sp::DETAIL_GAP + sp::MENU_TRAILING / 2., 0.),
                "check",
                sp::MENU_TRAILING,
                p.accent,
            );
        }
    }
    ui.add_space(sp::SETTINGS_GAP);
    group(ui, s.t("文字", "Text"), |ui| {
        let rect = row(ui, s.t("对话字号", "Conversation size"), true);
        let zh = s.zh();
        stepper(
            ui,
            rect,
            "chat-size",
            &mut s.chat_size,
            Preferences::CHAT_SIZES,
            Settings::DEFAULT_CHAT_SIZE,
            zh,
        );
    });
}

pub(super) fn agents(ui: &mut Ui, app: &mut App) {
    let s = &mut app.state.settings;
    group(ui, s.t("新对话", "New conversations"), |ui| {
        let rect = row(ui, s.t("默认视图", "Default view"), true);
        let options = [
            (false, s.t("图形对话", "Chat")),
            (true, s.t("终端", "Terminal")),
        ];
        choose(
            ui,
            right_box(rect, sp::AGENT_FIELD),
            "view",
            &mut s.start_terminal,
            &options,
        );
    });
    ui.add_space(sp::SECTION_GAP - sp::SETTINGS_GAP);
    let title = s.t("各主机的默认智能体", "Default agent by host");
    group(ui, title, |ui| {
        for index in 0..app.state.settings.hosts.len() {
            let s = &app.state.settings;
            let host = &s.hosts[index];
            let id = host.id;
            let online = app.online(id);
            let kinds = app.agents(id);
            let rect = row_rect(ui, if id == 0 { 56. } else { 64. });
            if index != 0 {
                rule(ui, rect, 0.);
            }
            let label = Rect::from_min_max(
                rect.min,
                rect.max - vec2(sp::AGENT_FIELD + sp::ITEM_GAP, 0.),
            );
            let detail = if online {
                app.discovery_hint(id).unwrap_or(&host.address)
            } else {
                &host.address
            };
            title_detail(ui, label, host.label(s), detail);
            if let Some(error) = app.discovery_error(id) {
                ui.interact(
                    label,
                    ui.id().with(("probe-error", id)),
                    egui::Sense::hover(),
                )
                .on_hover_text(error);
            }
            if !online || kinds.is_empty() {
                let retry = s.t("重新检测", "Retry");
                let term = s.t("终端", "Terminal");
                if !online && id != 0 {
                    if button(
                        ui,
                        right_box(rect, sp::SETTINGS_FIELD),
                        ("reconnect", id),
                        s.t("重新连接", "Reconnect"),
                        false,
                    )
                    .clicked()
                    {
                        app.reconnect(id);
                    }
                } else if button(ui, right_box(rect, 68.), ("terminal", id), term, false).clicked()
                {
                    app.close_settings();
                    let project = app.state.projects().find(|s| s.host == id).map(|s| s.id);
                    if let Some(project) = project {
                        app.new_chat(Some(project), Some(Kind::Terminal), None);
                    } else {
                        app.workspace_ui.create_for_chat(id, Some(Kind::Terminal));
                    }
                } else if !app.discovering(id)
                    && button(
                        ui,
                        right_box(rect, 76.).translate(vec2(-76., 0.)),
                        ("retry", id),
                        retry,
                        false,
                    )
                    .clicked()
                {
                    app.reconnect(id);
                }
            } else if let Some(choice) = agent_selector(
                ui,
                right_box(rect, sp::AGENT_FIELD),
                ("default-agent", id),
                app.default_kind(id),
                kinds,
                None,
            ) {
                app.state.settings.hosts[index].agent = Some(choice);
            }
        }
    });
}

pub(super) fn terminal(ui: &mut Ui, s: &mut Settings) {
    let p = palette(ui.ctx());
    group(ui, s.t("字体", "Font"), |ui| {
        let rect = row(ui, s.t("终端字体", "Typeface"), true);
        ui.painter().text(
            rect.right_center(),
            Align2::RIGHT_CENTER,
            "JetBrains Mono",
            FontId::monospace(14.),
            p.ink,
        );
        let rect = row(ui, s.t("字号", "Size"), false);
        let zh = s.zh();
        stepper(
            ui,
            rect,
            "terminal-size",
            &mut s.terminal_size,
            Preferences::TERMINAL_SIZES,
            Settings::DEFAULT_TERMINAL_SIZE,
            zh,
        );
        let rect = row(ui, s.t("行高", "Line height"), false);
        choose(
            ui,
            right_box(rect, sp::SETTINGS_FIELD),
            "line-height",
            &mut s.line_height,
            &[(1.25, "1.25"), (1.5, "1.5"), (1.75, "1.75")],
        );
        let label = s.t("连字", "Ligatures");
        let rect = row(ui, label, false);
        toggle(ui, rect, "ligatures", label, &mut s.ligatures);
    });
    group(ui, s.t("光标", "Cursor"), |ui| {
        let rect = row(ui, s.t("形状", "Shape"), true);
        let choices = [
            (Cursor::Block, s.t("方块", "Block")),
            (Cursor::Bar, s.t("竖线", "Bar")),
            (Cursor::Underline, s.t("下划线", "Underline")),
        ];
        choose(
            ui,
            right_box(rect, sp::SETTINGS_FIELD),
            "cursor",
            &mut s.cursor,
            &choices,
        );
        let line = s.terminal_size * s.line_height;
        let sample = row_rect(ui, 2. * line + 2. * sp::SETTINGS_INSET);
        field(ui, sample, 0.);
        let font = FontId::monospace(s.terminal_size);
        let cell = ui
            .painter()
            .layout_no_wrap("0".into(), font.clone(), p.ink)
            .size()
            .x;
        let start = sample.min + vec2(sp::SETTINGS_INSET, sp::SETTINGS_INSET + line / 2.);
        ui.painter().text(
            start,
            Align2::LEFT_CENTER,
            "❯ git status --short",
            font.clone(),
            p.ink,
        );
        let mut source = "0O  1lI  =>  !=  <= ";
        let mut pos = start + vec2(0., line);
        while !source.is_empty() {
            let (ch, n) = if s.ligatures { ligature(source) } else { None }
                .unwrap_or((source.as_bytes()[0] as char, 1));
            let half = vec2(cell * n as f32 * 0.5, 0.);
            ui.painter()
                .text(pos + half, Align2::CENTER_CENTER, ch, font.clone(), p.ink);
            source = &source[n..];
            pos += half * 2.;
        }
        let h = s.terminal_size;
        let caret = match s.cursor {
            Cursor::Block => Rect::from_min_size(pos - vec2(0., h / 2.), vec2(cell, h)),
            Cursor::Bar => Rect::from_min_size(pos - vec2(0., h / 2.), vec2(2., h)),
            Cursor::Underline => Rect::from_min_size(pos + vec2(0., h / 2. - 2.), vec2(cell, 2.)),
        };
        ui.painter().rect_filled(caret, 0, p.ink);
        ui.add_space(sp::BLOCK_GAP);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_geometry_and_controls_match_desktop_reference() {
        let ctx = egui::Context::default();
        let mut s = Settings::default();
        let mut render = |events| {
            let input = egui::RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(640., 600.))),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        general(ui, &mut s);
                        assert_eq!(ui.min_rect().width(), 640.);
                    });
            });
        };
        let click = |x, y| {
            let pos = pos2(x, y);
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), button(true), button(false)]
        };
        render(vec![]);
        // Row centers follow 20 pt title, 8 pt gap and 56 pt rows.
        render(click(604., 112.));
        render(click(604., 276.));
        render(click(552., 56.));
        render(vec![]);
        assert!(egui::Popup::is_any_open(&ctx));
        render(click(516., 136.));
        assert!(!s.restore);
        assert!(!s.auto_focus_input);
        assert_eq!(s.language, Language::Chinese);
    }

    #[test]
    fn imported_sizes_remain_editable_through_the_full_v1_range() {
        let mut s = Settings {
            chat_size: 23.,
            terminal_size: 11.,
            ..Default::default()
        };
        for (render, x, y) in [
            (appearance as fn(&mut Ui, &mut Settings), 608., 224.),
            (terminal, 496., 112.),
        ] {
            let ctx = egui::Context::default();
            let pos = pos2(x - sp::HIT - sp::CONTROL_GAP, y);
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            for events in [
                vec![],
                vec![egui::Event::PointerMoved(pos), button(true), button(false)],
            ] {
                let _ = ctx.run(
                    egui::RawInput {
                        events,
                        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(640., 600.))),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ctx, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.;
                                render(ui, &mut s);
                            });
                    },
                );
            }
        }
        assert_eq!((s.chat_size, s.terminal_size), (24., 10.));
    }
}
