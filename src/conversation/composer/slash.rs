//! Shortcuts to native menus. The terminal still owns command completion,
//! extensions, arguments and confirmations.
use super::*;

const COMMANDS: &[(&str, &str, &str)] = &[
    ("/resume", "打开历史对话", "Resume a conversation"),
    ("/model", "切换模型", "Choose model"),
    ("/status", "查看会话状态", "Session status"),
    ("/permissions", "查看权限", "Permissions"),
    ("/mcp", "管理 MCP 服务", "MCP servers"),
    ("/diff", "查看文件更改", "Show changes"),
    ("/agent", "切换智能体", "Switch agent"),
    ("/usage", "查看用量", "Usage"),
    ("/review", "审查代码", "Review code"),
    ("/effort", "调整思考强度", "Adjust effort"),
    ("/compact", "压缩上下文", "Compact context"),
    ("/clear", "清空对话", "Clear conversation"),
    ("/new", "开始新对话", "Start new chat"),
    ("/plan", "计划模式", "Plan mode"),
    ("/tree", "查看会话分支", "Session tree"),
    ("/settings", "设置", "Settings"),
    ("/session", "会话统计", "Session statistics"),
    ("/fork", "从消息创建分支", "Fork a message"),
    ("/login", "登录 Claude Code", "Sign in to Claude Code"),
    ("/help", "查看帮助", "Help"),
    ("/context", "查看上下文用量", "Context usage"),
    ("/agents", "管理子智能体", "Manage subagents"),
    ("/config", "打开设置", "Settings"),
];

fn supported(kind: Kind, name: &str) -> bool {
    if kind == Kind::Pi {
        return matches!(
            name,
            "/resume"
                | "/model"
                | "/tree"
                | "/settings"
                | "/session"
                | "/fork"
                | "/new"
                | "/compact"
                | "/login"
        );
    }
    match name {
        "/tree" | "/settings" | "/session" | "/fork" => false,
        "/diff" | "/agent" | "/review" | "/new" => kind == Kind::Codex,
        "/login" | "/help" | "/effort" | "/context" | "/agents" | "/config" => kind == Kind::Claude,
        _ => matches!(kind, Kind::Claude | Kind::Codex),
    }
}

pub(crate) fn is_command(kind: Kind, text: &str) -> bool {
    if !matches!(kind, Kind::Codex | Kind::Claude | Kind::Pi) {
        return false;
    }
    let Some(rest) = text.trim_start().strip_prefix('/') else {
        return false;
    };
    let token = rest.split_whitespace().next().unwrap_or_default();
    !token.contains('/') && !token.starts_with('.')
}

#[derive(Default)]
pub(in crate::conversation) struct Menu {
    query: String,
    selected: Option<usize>,
    closed: bool,
}

impl Menu {
    pub(super) fn show(
        &mut self,
        ui: &Ui,
        prefs: &crate::settings::Settings,
        id: u64,
        card: Rect,
        kind: Kind,
        text: &str,
    ) -> Option<(String, bool)> {
        let c = palette(ui.ctx());
        if text != self.query {
            self.selected = None;
            self.closed = false;
            self.query = if text.starts_with('/') && text.len() < 96 {
                text.into()
            } else {
                String::new()
            };
        }
        if ui.input(|i| {
            i.events.iter().any(|e| {
                matches!(
                    e,
                    Event::Ime(_) | Event::Text(_) | Event::Paste(_) | Event::Cut
                )
            })
        }) || self.closed
            || self.query.is_empty()
            || text.chars().any(char::is_whitespace)
            || !is_command(kind, text)
        {
            return None;
        }
        let editor = Id::new(("draft", id));
        if !ui.memory(|m| m.has_focus(editor) || m.had_focus_last_frame(editor)) {
            return None;
        }
        let width = card.width().min(sp::COMPOSER_COMMAND_WIDTH);
        let row_height = sp::HIT;
        let rows = ((card.top() - ui.clip_rect().top() - sp::MENU_GAP - 2. * sp::MENU_INSET)
            / row_height)
            .floor()
            .clamp(1., 8.) as usize;
        let mut matches = COMMANDS
            .iter()
            .copied()
            .filter(|(name, ..)| supported(kind, name) && name.starts_with(text))
            .take(rows - 1)
            .collect::<Vec<_>>();
        if !matches.iter().any(|(name, ..)| *name == text) {
            matches.push((
                text,
                if text == "/" {
                    "在终端查看全部命令"
                } else {
                    "在终端继续输入"
                },
                if text == "/" {
                    "All terminal commands"
                } else {
                    "Continue in terminal"
                },
            ));
        }
        let len = matches.len();
        let height = len as f32 * row_height + 2. * sp::MENU_INSET;
        let pos = card.left_top() - vec2(0., height + sp::MENU_GAP);
        let mut pick = None;
        let mut complete = false;
        ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                self.closed = true;
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                self.selected = Some(self.selected.map_or(0, |n| (n + 1) % len));
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                self.selected = Some(self.selected.map_or(len - 1, |n| (n + len - 1) % len));
            }
            if i.consume_key(Modifiers::NONE, Key::Tab) {
                complete = true;
            }
        });
        if submit_key(ui, &mut false, prefs.send_with_command) {
            let index = self
                .selected
                .unwrap_or(if text == "/" { len - 1 } else { 0 })
                .min(len - 1);
            pick = Some(matches[index].0.to_owned());
        }
        if self.closed {
            return None;
        }
        if complete {
            return Some((
                matches[self.selected.unwrap_or_default().min(len - 1)]
                    .0
                    .to_string(),
                false,
            ));
        }
        egui::Area::new(Id::new(("slash-menu", id)))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .movable(false)
            .show(ui.ctx(), |ui| {
                crate::controls::menu_frame(ui.style(), c.surface).show(ui, |ui| {
                    ui.set_width((width - 2. * sp::MENU_INSET).max(1.));
                    ui.spacing_mut().item_spacing.y = 0.;
                    for (index, (name, zh, en)) in matches.into_iter().enumerate() {
                        let (r, response) = ui.allocate_exact_size(
                            vec2(ui.available_width(), row_height),
                            Sense::click(),
                        );
                        let hint = prefs.t(zh, en);
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                true,
                                format!("{name} {hint}"),
                            )
                        });
                        if self.selected == Some(index) || response.hovered() {
                            ui.painter().rect_filled(r, sp::RADIUS, c.hover);
                        }
                        let painter = ui
                            .painter()
                            .with_clip_rect(r.shrink2(vec2(sp::OPTION_INSET, 0.)));
                        let line = painter.text(
                            r.left_center() + vec2(sp::OPTION_INSET, 0.),
                            Align2::LEFT_CENTER,
                            name,
                            FontId::monospace(sp::COMPOSER_MENU_FONT),
                            c.ink,
                        );
                        if r.width() >= sp::COMPOSER_COMMAND_DETAIL_MIN {
                            painter
                                .with_clip_rect(Rect::from_min_max(
                                    pos2(line.right() + sp::CONTROL_GAP, r.top()),
                                    r.max,
                                ))
                                .text(
                                    r.right_center() - vec2(sp::OPTION_INSET, 0.),
                                    Align2::RIGHT_CENTER,
                                    hint,
                                    FontId::proportional(sp::COMPOSER_MENU_FONT),
                                    c.muted,
                                );
                        }
                        if response
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            pick = Some(name.to_owned());
                        }
                    }
                });
            });
        pick.map(|name| (name, true))
    }
}

#[test]
fn slash_commands_and_paths_are_distinct() {
    for k in [Kind::Claude, Kind::Codex, Kind::Pi] {
        assert!(is_command(k, "/"));
        assert!(is_command(k, "/custom:tool 参数"));
        assert!(is_command(k, " /resume"));
        assert!(!is_command(k, "/Users/me/file.rs"));
        assert!(!is_command(k, "show /status"));
    }
    assert!(!is_command(Kind::Terminal, "/status"));
}

#[test]
fn keyboard_completion_does_not_submit_partial_input_or_ime() {
    use egui::{CentralPanel, Context, RawInput};
    let ctx = Context::default();
    let prefs = crate::settings::Settings::default();
    let mut menu = Menu::default();
    let mut frame = |draft: &str, mut events: Vec<Event>| {
        for mut event in events.clone() {
            if let Event::Key { pressed, .. } = &mut event {
                *pressed = false;
                events.push(event);
            }
        }
        let mut action = None;
        let _ = ctx.run(
            RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(680., 550.))),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    let key = Id::new(("draft", 1_u64));
                    ui.memory_mut(|m| m.request_focus(key));
                    let card = Rect::from_min_size(pos2(40., 415.), vec2(605., 105.));
                    if let Some(a) = menu.show(ui, &prefs, 1, card, Kind::Codex, draft) {
                        action = Some(a);
                    }
                });
            },
        );
        action
    };
    let key = |key, modifiers| Event::Key {
        key,
        modifiers,
        physical_key: None,
        pressed: true,
        repeat: false,
    };
    let enter = || key(Key::Enter, Modifiers::NONE);
    assert_eq!(frame("/", vec![]), None);
    assert_eq!(frame("/", vec![key(Key::ArrowDown, Modifiers::NONE)]), None);
    assert_eq!(frame("/", vec![enter()]), Some(("/resume".into(), true)));
    assert_eq!(
        frame("/mo", vec![key(Key::Tab, Modifiers::NONE)]),
        Some(("/model".into(), false))
    );
    assert_eq!(
        frame("/model", vec![key(Key::Enter, Modifiers::SHIFT)]),
        None
    );
    assert_eq!(
        frame(
            "/model",
            vec![Event::Ime(ImeEvent::Commit("你".into())), enter()]
        ),
        None
    );
    assert_eq!(
        frame("/model", vec![key(Key::Escape, Modifiers::NONE)]),
        None
    );
    assert_eq!(frame("/model", vec![enter()]), None);
    assert_eq!(
        frame("/custom", vec![enter()]),
        Some(("/custom".into(), true))
    );
}
