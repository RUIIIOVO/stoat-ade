//! VT rendering for native text views. Positions in the public view are UTF-16
//! offsets, not grid columns: wide cells and combining characters are distinct.
use crate::model::{Run, View};
use std::num::NonZeroU16;
use vt100::{Color, Screen};

pub struct Terminal {
    parser: vt100::Parser,
    pub size: (u16, u16),
}
impl Terminal {
    pub fn new(cols: u16, rows: u16) -> Self {
        Self {
            parser: vt100::Parser::new(
                rows.try_into().unwrap_or(NonZeroU16::MIN),
                cols.try_into().unwrap_or(NonZeroU16::MIN),
                512,
            ),
            size: (cols, rows),
        }
    }
    pub fn alternate(&self) -> bool {
        self.parser.screen().alternate_screen()
    }
    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.parser.set_size(
            rows.try_into().unwrap_or(NonZeroU16::MIN),
            cols.try_into().unwrap_or(NonZeroU16::MIN),
        );
        self.size = (cols, rows);
    }
    pub fn update(&mut self, bytes: &[u8]) -> Frame {
        self.parser.process(bytes);
        let screen = self.parser.screen_mut();
        let mut remaining = screen.scrollback_len().min(256);
        let mut frame = Frame::new();
        while remaining > 0 {
            screen.set_scrollback(remaining);
            let count = remaining.min(usize::from(self.size.1));
            frame.append(screen, count as u16, false);
            remaining -= count;
        }
        screen.set_scrollback(0);
        frame.append(screen, self.size.1, true);
        while frame.text.ends_with('\n') {
            frame.text.pop();
        }
        frame
    }
}

fn rgb(value: Color) -> i32 {
    match value {
        Color::Default => -1,
        Color::Rgb(r, g, b) => i32::from_be_bytes([0, r, g, b]),
        Color::Idx(i @ 0..=15) => [
            0x101318, 0xc44746, 0x168065, 0xb8721a, 0x246bd2, 0xa860bf, 0x1a9baf, 0xadbac7,
            0x797e88, 0xe54644, 0x35b889, 0xeeb516, 0x2879ed, 0xc07dd0, 0x4cb6c0, 0xffffff,
        ][i as usize],
        Color::Idx(i @ 16..=231) => {
            let n = i - 16;
            let channel = |x: u8| if x == 0 { 0 } else { 55 + x * 40 };
            i32::from_be_bytes([0, channel(n / 36), channel(n / 6 % 6), channel(n % 6)])
        }
        Color::Idx(i) => i32::from(8 + 10 * (i - 232)) * 0x10101,
    }
}

pub struct Frame {
    text: String,
    units: usize,
    runs: Vec<Run>,
    cursor: i32,
}
impl Frame {
    fn new() -> Self {
        Self {
            text: String::new(),
            units: 0,
            runs: vec![],
            cursor: -1,
        }
    }
    fn append(&mut self, screen: &Screen, rows: u16, active: bool) {
        let cols = screen.size().1.get();
        let (y, x) = screen.cursor_position();
        for row in 0..rows {
            let cursor = active && !screen.hide_cursor() && row == y;
            let end = (0..cols)
                .rev()
                .find(|&col| {
                    screen.cell(row, col).is_some_and(|cell| {
                        cell.has_contents()
                            || cell.inverse()
                            || cell.bgcolor() != Color::Default
                            || cell.underline()
                    })
                })
                .map_or(0, |c| c + 1)
                .max(if cursor { x.min(cols - 1) + 1 } else { 0 });
            for col in 0..end {
                let Some(cell) = screen.cell(row, col) else {
                    continue;
                };
                if cell.is_wide_continuation() {
                    continue;
                }
                if cursor && (x.min(cols - 1) == col || cell.is_wide() && x == col + 1) {
                    self.cursor = self.units as i32;
                }
                let start = self.units;
                let content = if cell.has_contents() {
                    cell.contents()
                } else {
                    " "
                };
                self.text.push_str(content);
                self.units += content.encode_utf16().count();
                let style = Run {
                    start,
                    end: self.units,
                    fg: rgb(cell.fgcolor()),
                    bg: rgb(cell.bgcolor()),
                    bold: cell.bold(),
                    italic: cell.italic(),
                    underline: cell.underline(),
                    inverse: cell.inverse(),
                };
                if style.fg < 0
                    && style.bg < 0
                    && !style.bold
                    && !style.italic
                    && !style.underline
                    && !style.inverse
                {
                    continue;
                }
                if let Some(last) = self.runs.last_mut()
                    && last.end == start
                    && last.same_style(&style)
                {
                    last.end = self.units;
                } else {
                    // Keep the live menu visible even after long colorized output.
                    if self.runs.len() == 4096 {
                        self.runs.drain(..1024);
                    }
                    self.runs.push(style);
                }
            }
            if !screen.row_wrapped(row) {
                self.text.push('\n');
                self.units += 1;
            }
        }
    }
    pub fn apply(self, view: &mut View) -> bool {
        if view.screen == self.text && view.runs == self.runs && view.cursor == self.cursor {
            return false;
        }
        view.screen = self.text;
        view.runs = self.runs;
        view.cursor = self.cursor;
        true
    }

    /// A second desktop or mobile terminal may resize the PTY mid-frame.
    /// Restore clipped text from Core. Carry style and cursor positions only
    /// across lines whose contents still match, starting at the live prompt.
    pub fn correct(view: &mut View, text: String) -> bool {
        let text = text.trim_end_matches(['\r', '\n']);
        if text.trim_end() == view.screen.trim_end() {
            return false;
        }
        let previous: Vec<_> = view.screen.split('\n').collect();
        let mut lines: Vec<_> = text.split('\n').map(str::to_owned).collect();
        let mut matches = vec![None; previous.len()];
        let mut upper = lines.len();
        for (index, line) in previous.iter().enumerate().rev() {
            if let Some(dst) = lines[..upper]
                .iter()
                .rposition(|s| s.trim_end() == line.trim_end())
            {
                if lines[dst].len() < line.len() {
                    lines[dst] = line.to_string();
                }
                matches[index] = Some(dst);
                upper = dst;
            }
        }
        let mut offset = 0;
        let starts: Vec<_> = lines
            .iter()
            .map(|s| {
                let at = offset;
                offset += s.encode_utf16().count() + 1;
                at
            })
            .collect();
        let mut frame = Frame::new();
        let mut runs = view.runs.iter().peekable();
        let mut old = 0;
        for (i, line) in previous.iter().enumerate() {
            let end = old + line.encode_utf16().count();
            while let Some(run) = runs.next_if(|r| r.start < end) {
                if let Some(dst) = matches[i]
                    && run.start >= old
                    && run.end <= end
                {
                    let mut mapped = run.clone();
                    mapped.start = starts[dst] + run.start - old;
                    mapped.end = starts[dst] + run.end - old;
                    frame.runs.push(mapped);
                }
            }
            if let Some(dst) = matches[i]
                && (old..end).contains(&(view.cursor as usize))
            {
                frame.cursor = (starts[dst] + view.cursor as usize - old) as i32;
            }
            old = end + 1;
        }
        frame.text = lines.join("\n");
        frame.apply(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utf16_selection_tracks_wide_text_and_cursor() {
        let mut t = Terminal::new(32, 7);
        let mut view = View::default();
        t.update("中🦦\x1b[1;7;38;2;23;66;128;48;5;204m允许\x1b[0m!".as_bytes())
            .apply(&mut view);
        assert_eq!(view.screen, "中🦦允许! ");
        assert_eq!(view.cursor, 6);
        let run = &view.runs[0];
        assert_eq!(
            (run.start, run.end, run.fg, run.bg),
            (3, 5, 0x174280, 0xff5f87)
        );
        assert!(run.bold && run.inverse);
        assert!(Frame::correct(&mut view, "旧输出\n中🦦允许!".into()));
        assert_eq!(view.cursor, 10);
        assert_eq!((view.runs[0].start, view.runs[0].end), (7, 9));
        t.update(b"\x1b[?25l").apply(&mut view);
        assert_eq!(view.cursor, -1);
    }
    #[test]
    fn corrected_content_drops_stale_marks() {
        let mut t = Terminal::new(48, 6);
        let mut view = View::default();
        t.update(b"\x1b[7mold\x1b[m").apply(&mut view);
        assert!(!view.runs.is_empty());
        assert!(Frame::correct(&mut view, "new".into()));
        assert!(view.runs.is_empty());
        assert_eq!(view.cursor, -1);
    }
}
