//! The attached Herdr terminal owns interrogation replies, process lifetime,
//! paste mode and input. This screen holds only local presentation state.
use crate::app::App;
use crate::dialog::{self, Button, Size};
use crate::settings::{self, Cursor, Settings};
use crate::visual::{Palette, palette};
use egui::{
    Align2, Color32, Event, EventFilter, FontId, Id, ImeEvent, Key, Modifiers, Pos2, Rect, Sense,
    Ui, Vec2, pos2, vec2,
};
use std::num::NonZeroU16;
use vt100::{Color, MouseProtocolEncoding, MouseProtocolMode, Parser};

type Cell = (u16, u16);

pub(super) struct Terminal {
    parser: Parser,
    selection: Option<(Cell, Cell)>,
    wheel: f32,
    preedit: String,
    prompt_dirty: bool,
    interactive_prompt: bool,
    resume_locked: bool,
    pub(super) pending_paste: Option<Vec<u8>>,
}

impl Default for Terminal {
    fn default() -> Self {
        Self::new(80, 24)
    }
}

fn dimensions(cols: u16, rows: u16) -> (NonZeroU16, NonZeroU16) {
    let nz = |n| NonZeroU16::new(n).unwrap_or(NonZeroU16::MIN);
    (nz(rows.min(500)), nz(cols.min(1000)))
}

impl Terminal {
    pub(super) fn new(cols: u16, rows: u16) -> Self {
        let (height, width) = dimensions(cols, rows);
        Self {
            parser: Parser::new(height, width, 2048),
            selection: None,
            wheel: 0.,
            preedit: String::new(),
            prompt_dirty: true,
            interactive_prompt: false,
            resume_locked: false,
            pending_paste: None,
        }
    }

    pub(super) fn ingest(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
        self.prompt_dirty = true;
    }

    // Core does not always receive an OSC status before sign-in. Recognize
    // known interactive menus only to suppress sending, never to accept a choice.
    pub(super) fn interactive_prompt(&mut self) -> bool {
        if self.prompt_dirty {
            let content = self.live_screen();
            self.resume_locked = stoat_herdr::codex_resume_locked(&content);
            self.interactive_prompt = super::interactive_prompt(&content);
            self.prompt_dirty = false;
        }
        self.interactive_prompt
    }

    pub(super) fn resume_locked(&mut self) -> bool {
        self.interactive_prompt();
        self.resume_locked
    }

    pub(super) fn live_screen(&mut self) -> String {
        let screen = self.parser.screen_mut();
        let saved = screen.scrollback();
        screen.set_scrollback(0);
        let text = screen.contents();
        screen.set_scrollback(saved);
        text
    }

    pub(super) fn resize(&mut self, app: &mut App, id: u64, cols: u16, rows: u16) {
        let size = dimensions(cols, rows);
        if self.parser.screen().size() != size {
            self.parser.set_size(size.0, size.1);
            self.selection = None;
            self.prompt_dirty = true;
            app.resize(id, size.1.get(), size.0.get());
        }
    }

    fn scroll(&mut self, delta: i32) {
        let screen = self.parser.screen_mut();
        screen.set_scrollback(screen.scrollback().saturating_add_signed(delta as isize));
        self.selection = None;
    }

    fn copy(&self, ctx: &egui::Context) -> bool {
        if let Some((anchor, head)) = self.selection {
            let (r0, c0) = anchor.min(head);
            let (r1, c1) = anchor.max(head);
            ctx.copy_text(self.parser.screen().contents_between(r0, c0, r1, c1 + 1));
            true
        } else {
            false
        }
    }

    fn keys(&mut self, ui: &Ui, output: &mut Vec<u8>) {
        let mut committing = !self.preedit.is_empty();
        let events = ui.input(|i| {
            i.filtered_events(&EventFilter {
                tab: true,
                vertical_arrows: true,
                horizontal_arrows: true,
                escape: true,
            })
        });
        for event in events {
            match event {
                Event::Copy | Event::Cut => {
                    if !self.copy(ui.ctx()) && !cfg!(target_os = "macos") {
                        output.push(if event == Event::Copy { 3 } else { 24 });
                    }
                }
                Event::Paste(text) => {
                    let bracketed = self.parser.screen().bracketed_paste();
                    if !bracketed && text.chars().any(char::is_control) {
                        self.pending_paste = Some(
                            text.replace("\r\n", "\n")
                                .replace('\n', "\r")
                                .bytes()
                                .filter(|byte| {
                                    *byte == b'\r' || *byte == b'\t' || *byte >= 32 && *byte != 127
                                })
                                .collect(),
                        );
                        break;
                    }
                    if bracketed {
                        output.extend_from_slice(b"\x1b[200~");
                    }
                    // Don't let pasted content close the bracket early.
                    for byte in text.replace("\r\n", "\n").replace('\n', "\r").bytes() {
                        if byte != 0x1b && byte != 0 {
                            output.push(byte);
                        }
                    }
                    if bracketed {
                        output.extend_from_slice(b"\x1b[201~");
                    }
                }
                Event::Text(text) => output.extend_from_slice(text.as_bytes()),
                Event::Ime(ImeEvent::Preedit(value)) => self.preedit = value,
                Event::Ime(ImeEvent::Commit(value)) => {
                    self.preedit.clear();
                    committing = true;
                    output.extend_from_slice(value.as_bytes());
                }
                Event::Ime(ImeEvent::Disabled) => self.preedit.clear(),
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if self.preedit.is_empty() && !(committing && key == Key::Enter) => {
                    let rows = i32::from(self.parser.screen().size().0.get());
                    if modifiers.shift && key == Key::PageUp {
                        self.scroll(rows);
                    } else if modifiers.shift && key == Key::PageDown {
                        self.scroll(-rows);
                    } else {
                        key_bytes(
                            key,
                            modifiers,
                            self.parser.screen().application_cursor(),
                            output,
                        );
                    }
                }
                _ => {}
            }
        }
        if !output.is_empty() {
            self.selection = None;
            self.parser.screen_mut().set_scrollback(0);
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, app: &mut App, id: u64, request: bool) {
        let rect = ui.available_rect_before_wrap();
        let body = rect.shrink(super::gutter(rect.width()));
        if body.width() < 8. || body.height() < 8. {
            return;
        }
        let key = Id::new(("terminal", id));
        let response = ui
            .interact(rect, key, Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::Text);
        let prefs = &app.state.settings;
        let font = FontId::monospace(prefs.terminal_size);
        let cell_size = vec2(
            ui.fonts_mut(|f| f.glyph_width(&font, 'M')).max(1.),
            (prefs.terminal_size * prefs.line_height).max(1.),
        );
        let cols = (body.width() / cell_size.x).floor().clamp(1., 1000.) as u16;
        let rows = (body.height() / cell_size.y).floor().clamp(1., 500.) as u16;
        // Reflow the CLI once at the final width, not once per animation frame.
        if !app.workspace_ui.layout_moving() {
            self.resize(app, id, cols, rows);
        }
        let (rows, cols) = self.parser.screen().size();
        let (rows, cols) = (rows.get(), cols.get());
        let allowed = !app.blocked() && ui.is_enabled();
        if allowed && (request || response.clicked() || response.drag_started()) {
            response.request_focus();
        }
        let focused = allowed && response.has_focus() && app.state.active == Some(id);
        let mut bytes = Vec::new();
        if focused {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    key,
                    EventFilter {
                        tab: true,
                        vertical_arrows: true,
                        horizontal_arrows: true,
                        escape: true,
                    },
                )
            });
            // Never forward a shortcut or click that just moved focus here.
            if self.pending_paste.is_none() && (!request || !response.gained_focus()) {
                self.keys(ui, &mut bytes);
            }
        } else {
            self.preedit.clear();
        }
        let where_cell = |point: Pos2| {
            let p = point - body.min;
            (
                ((p.y / cell_size.y) as u16).min(rows - 1),
                ((p.x / cell_size.x) as u16).min(cols - 1),
            )
        };
        if allowed
            && !app.workspace_ui.session_pointer
            && (response.hovered() || response.dragged() || response.drag_stopped())
        {
            let mode = self.parser.screen().mouse_protocol_mode();
            let encoding = self.parser.screen().mouse_protocol_encoding();
            let report = mode != MouseProtocolMode::None && !ui.input(|i| i.modifiers.shift);
            let pointer = ui.input(|i| i.pointer.interact_pos()).map(where_cell);
            if let Some(cell) = pointer {
                self.wheel += ui.input(|i| i.raw_scroll_delta.y) / cell_size.y;
                let delta = self.wheel.trunc() as i32;
                self.wheel -= delta as f32;
                if report {
                    for _ in 0..delta.unsigned_abs().min(64) {
                        mouse_bytes(
                            encoding,
                            cell,
                            if delta > 0 { 64 } else { 65 },
                            false,
                            &mut bytes,
                        );
                    }
                    ui.input(|i| {
                        for event in &i.events {
                            match event {
                                Event::PointerButton {
                                    button,
                                    pressed,
                                    pos,
                                    ..
                                } if *pressed || mode != MouseProtocolMode::Press => {
                                    let code = match button {
                                        egui::PointerButton::Primary => 0,
                                        egui::PointerButton::Middle => 1,
                                        egui::PointerButton::Secondary => 2,
                                        _ => continue,
                                    };
                                    mouse_bytes(
                                        encoding,
                                        where_cell(*pos),
                                        code,
                                        !pressed,
                                        &mut bytes,
                                    );
                                }
                                Event::PointerMoved(pos)
                                    if mode == MouseProtocolMode::AnyMotion
                                        || (mode == MouseProtocolMode::ButtonMotion
                                            && i.pointer.primary_down()) =>
                                {
                                    mouse_bytes(
                                        encoding,
                                        where_cell(*pos),
                                        if i.pointer.primary_down() { 32 } else { 35 },
                                        false,
                                        &mut bytes,
                                    );
                                }
                                _ => {}
                            }
                        }
                    });
                } else {
                    if delta != 0 {
                        self.scroll(delta);
                    }
                    if response.clicked() {
                        self.selection = None;
                    }
                    if response.double_clicked() {
                        self.selection = Some(((cell.0, 0), (cell.0, cols - 1)));
                    }
                    if response.dragged() {
                        let anchor = ui
                            .input(|i| i.pointer.press_origin())
                            .map(where_cell)
                            .unwrap_or(cell);
                        self.selection = Some((anchor, cell));
                    }
                }
            }
        }
        if let Some(paste) = &self.pending_paste {
            let s = &app.state.settings;
            let preview = String::from_utf8_lossy(paste)
                .replace("\r\n", "\n")
                .replace('\r', "\n");
            let count = preview.lines().count();
            let title = if count > 1 {
                if s.zh() {
                    format!("将 {count} 行内容粘贴到终端？")
                } else {
                    format!("Paste {count} lines into the terminal?")
                }
            } else {
                s.t("粘贴到终端？", "Paste into terminal?").to_owned()
            };
            let decision = dialog::confirm(
                ui.ctx(),
                ("paste-confirm", id),
                Size::Wide,
                &title,
                s.t("取消", "Cancel"),
                Button::primary(s.t("粘贴", "Paste"))
                    .icon("clipboard")
                    .guarded(),
                |ui| {
                    dialog::paragraph(
                        ui,
                        s.t(
                            "终端可能会立即执行多行命令。",
                            "The terminal may execute these lines immediately.",
                        ),
                        palette(ui.ctx()).ink,
                    );
                    dialog::preview(ui, |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(&preview).monospace()).wrap());
                    });
                },
            );
            if decision == Some(true) {
                bytes.extend_from_slice(paste);
            }
            if decision.is_some() {
                self.pending_paste = None;
                app.focus = Some(id);
            }
        }
        if !bytes.is_empty() {
            app.write(id, bytes);
        }
        self.paint(ui, &app.state.settings, body, cell_size, font, focused);
    }

    fn paint(
        &self,
        ui: &Ui,
        settings: &Settings,
        body: Rect,
        cell_size: Vec2,
        font: FontId,
        focused: bool,
    ) {
        let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(body));
        let colors = palette(ui.ctx());
        let screen = self.parser.screen();
        let (rows, cols) = screen.size();
        let cell_rect = |row, col| {
            Rect::from_min_size(
                body.min + vec2(col as f32 * cell_size.x, row as f32 * cell_size.y),
                cell_size,
            )
        };
        for row in 0..rows.get() {
            let mut col = 0;
            while col < cols.get() {
                let Some(cell) = screen.cell(row, col) else {
                    break;
                };
                let mut width = if cell.is_wide() { 2 } else { 1 };
                let mut combined = [0u8; 4];
                let mut content = cell.contents();
                let selection = self
                    .selection
                    .is_some_and(|(a, b)| (a.min(b)..=a.max(b)).contains(&(row, col)));
                if settings.ligatures
                    && !selection
                    && content.len() == 1
                    && content.as_bytes()[0].is_ascii_punctuation()
                {
                    let mut run = [0u8; 4];
                    for (n, b) in run.iter_mut().enumerate() {
                        let Some(next) = screen.cell(row, col + n as u16) else {
                            break;
                        };
                        if next.contents().len() != 1
                            || next.fgcolor() != cell.fgcolor()
                            || next.bgcolor() != cell.bgcolor()
                        {
                            break;
                        }
                        *b = next.contents().as_bytes()[0];
                    }
                    if let Some((symbol, count)) =
                        settings::ligature(std::str::from_utf8(&run).unwrap_or(""))
                    {
                        content = symbol.encode_utf8(&mut combined);
                        width = count as u16;
                    }
                }
                let mut rect = cell_rect(row, col);
                rect.max.x = rect.min.x + cell_size.x * f32::from(width);
                let mut fg = color(cell.fgcolor(), colors.ink, &colors);
                let mut bg = color(cell.bgcolor(), colors.canvas, &colors);
                // Applications often assume a dark terminal and use bright
                // foregrounds without specifying a background (or vice versa).
                // Preserve explicit pairs, adapt only the implicit channel.
                if cell.bgcolor() == Color::Default
                    && cell.fgcolor() != Color::Default
                    && (fg.intensity() - bg.intensity()).abs() < 0.23
                {
                    fg = super::mix(fg, colors.ink, 0.65);
                } else if cell.fgcolor() == Color::Default
                    && cell.bgcolor() != Color::Default
                    && (fg.intensity() - bg.intensity()).abs() < 0.23
                {
                    fg = colors.canvas;
                }
                if cell.inverse() {
                    std::mem::swap(&mut fg, &mut bg);
                }
                if cell.dim() {
                    fg = super::mix(fg, bg, 0.36);
                }
                if selection {
                    bg = colors.selected;
                    fg = colors.ink;
                }
                if bg != colors.canvas {
                    p.rect_filled(rect, 0., bg);
                }
                if cell.underline() {
                    p.hline(rect.x_range(), rect.bottom() - 1., (1., fg));
                }
                if !content.is_empty() && content != " " {
                    p.text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        content,
                        font.clone(),
                        fg,
                    );
                    if cell.bold() {
                        p.text(
                            rect.center() + vec2(0.5, 0.),
                            Align2::CENTER_CENTER,
                            content,
                            font.clone(),
                            fg,
                        );
                    }
                }
                col += width.max(1);
            }
        }
        let (row, col) = screen.cursor_position();
        let caret = cell_rect(row, col.min(cols.get() - 1));
        if focused {
            ui.ctx().output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    rect: body,
                    cursor_rect: caret,
                })
            });
        }
        if screen.scrollback() == 0 && !screen.hide_cursor() {
            let mut cursor = caret;
            match settings.cursor {
                Cursor::Underline => cursor.min.y = cursor.bottom() - 2.,
                Cursor::Bar => cursor.max.x = cursor.left() + 2.,
                Cursor::Block => cursor = cursor.shrink2(vec2(0., 1.)),
            }
            p.rect_filled(
                cursor,
                0.,
                colors.ink.gamma_multiply(if focused { 0.62 } else { 0.28 }),
            );
        }
        if !self.preedit.is_empty() {
            let galley = p.layout_no_wrap(self.preedit.clone(), font, colors.ink);
            let start = pos2(caret.min.x.min(body.right() - galley.size().x), caret.min.y);
            let rect = Rect::from_min_size(start, galley.size());
            p.rect_filled(rect, 0., colors.surface);
            p.hline(rect.x_range(), rect.bottom(), (1., colors.accent));
            p.galley(start, galley, colors.ink);
        }
    }
}

fn key_bytes(key: Key, m: Modifiers, application: bool, out: &mut Vec<u8>) {
    if m.mac_cmd {
        return;
    }
    if m.ctrl && !m.alt {
        if (Key::A..=Key::Z).contains(&key) {
            out.push(key as u8 - Key::A as u8 + 1);
            return;
        }
        match key {
            Key::Space | Key::Num2 => return out.push(0),
            Key::OpenBracket => return out.push(27),
            Key::Backslash => return out.push(28),
            Key::CloseBracket => return out.push(29),
            Key::Num6 => return out.push(30),
            Key::Minus => return out.push(31),
            _ => {}
        }
    }
    let modifier = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.ctrl);
    let suffix = match key {
        Key::ArrowUp => "A",
        Key::ArrowDown => "B",
        Key::ArrowRight => "C",
        Key::ArrowLeft => "D",
        Key::Home => "H",
        Key::End => "F",
        Key::F1 => "P",
        Key::F2 => "Q",
        Key::F3 => "R",
        Key::F4 => "S",
        Key::Insert => "2~",
        Key::Delete => "3~",
        Key::PageUp => "5~",
        Key::PageDown => "6~",
        Key::F5 => "15~",
        Key::F6 => "17~",
        Key::F7 => "18~",
        Key::F8 => "19~",
        Key::F9 => "20~",
        Key::F10 => "21~",
        Key::F11 => "23~",
        Key::F12 => "24~",
        Key::Enter => return out.push(b'\r'),
        Key::Tab if m.shift => return out.extend_from_slice(b"\x1b[Z"),
        Key::Tab => return out.push(b'\t'),
        Key::Backspace => return out.push(127),
        Key::Escape => return out.push(27),
        _ => return,
    };
    if modifier != 1 {
        let sequence = if let Some(number) = suffix.strip_suffix('~') {
            format!("\x1b[{number};{modifier}~")
        } else {
            format!("\x1b[1;{modifier}{suffix}")
        };
        out.extend_from_slice(sequence.as_bytes());
    } else {
        let ss3 = !suffix.ends_with('~') && (application || (Key::F1..=Key::F4).contains(&key));
        out.extend_from_slice(if ss3 { b"\x1bO" } else { b"\x1b[" });
        out.extend_from_slice(suffix.as_bytes());
    }
}

fn mouse_bytes(
    encoding: MouseProtocolEncoding,
    (row, col): Cell,
    button: u8,
    release: bool,
    out: &mut Vec<u8>,
) {
    match encoding {
        MouseProtocolEncoding::Sgr => {
            let suffix = if release { 'm' } else { 'M' };
            out.extend_from_slice(
                format!("\x1b[<{button};{};{}{suffix}", col + 1, row + 1).as_bytes(),
            );
        }
        _ if row < 223 && col < 223 => {
            out.extend_from_slice(&[
                27,
                b'[',
                b'M',
                if release { 35 } else { 32 + button },
                33 + col as u8,
                33 + row as u8,
            ]);
        }
        _ => {}
    }
}

fn color(value: Color, fallback: Color32, p: &Palette) -> Color32 {
    match value {
        Color::Default => fallback,
        Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        Color::Idx(n @ 0..=15) => [
            Color32::BLACK,
            p.negative,
            p.positive,
            p.claude,
            p.accent,
            Color32::from_rgb(168, 96, 191),
            Color32::from_rgb(26, 155, 175),
            p.muted,
            p.subtle,
            p.error,
            p.positive,
            p.waiting,
            p.done,
            Color32::from_rgb(192, 125, 208),
            Color32::from_rgb(76, 182, 192),
            Color32::WHITE,
        ][n as usize],
        Color::Idx(n @ 16..=231) => {
            let k = n - 16;
            let channel = |v| if v == 0u8 { 0 } else { 55 + v * 40 };
            Color32::from_rgb(channel(k / 36), channel(k / 6 % 6), channel(k % 6))
        }
        Color::Idx(n) => Color32::from_gray(8 + 10 * (n - 232)),
    }
}
