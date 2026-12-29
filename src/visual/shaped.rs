//! Core Text shapes complex scripts and reorders bidirectional runs. Keep
//! egui's logical text untouched for Markdown, editing and clipboard operations.
use core_foundation::{
    attributed_string::CFMutableAttributedString,
    base::{CFRange, TCFType},
    string::CFString,
};
use core_graphics::{
    base::kCGImageAlphaPremultipliedLast, color::CGColor, color_space::CGColorSpace,
    context::CGContext,
};
use core_text::{font, line::CTLine, string_attributes::*};
use egui::{
    Color32, ColorImage, FontFamily, Galley, Id, Pos2, Rect, Shape, TextureHandle, TextureOptions,
    Ui, Vec2, pos2,
    text::{CCursor, CCursorRange, LayoutSection},
    vec2,
};
use std::{ops::Range, sync::Arc};

pub fn needed(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(ch as u32,
        0x0300..=0x036f | 0x0590..=0x109f | 0x1100..=0x11ff |
        0x1780..=0x18af | 0x1a00..=0x1cff | 0x200c..=0x200f |
        0x202a..=0x202e | 0x2066..=0x2069 | 0xfb1d..=0xfdff | 0xfe70..=0xfeff)
    })
}

struct Line {
    texture: TextureHandle,
    size: Vec2,
    // Offsets are in display order, indexed by logical Unicode scalar position.
    stops: Vec<f32>,
}

type Cache = egui::cache::FramePublisher<Id, Arc<Line>>;

fn typeset(text: &str, spans: &[LayoutSection], start: usize, ink: Color32) -> CTLine {
    let mut buffer = CFMutableAttributedString::new();
    buffer.replace_str(&CFString::new(text), CFRange::init(0, 0));
    let mut location = 0;
    for span in spans {
        let a = span.byte_range.start.saturating_sub(start);
        let b = span.byte_range.end.saturating_sub(start).min(text.len());
        if a >= b {
            continue;
        }
        let length = text[a..b].encode_utf16().count() as isize;
        let range = CFRange::init(location, length);
        location += length;
        let style = &span.format;
        let face = match &style.font_id.family {
            FontFamily::Name(name) if name.as_ref() == "Strong" => {
                font::kCTFontEmphasizedSystemFontType
            }
            FontFamily::Monospace => font::kCTFontUserFixedPitchFontType,
            _ => font::kCTFontSystemFontType,
        };
        let font = font::new_ui_font_for_language(face, style.font_id.size.into(), None);
        let color = if style.color == Color32::PLACEHOLDER {
            ink
        } else {
            style.color
        };
        let [r, g, b, a] = color.to_srgba_unmultiplied().map(|v| f64::from(v) / 255.);
        // SAFETY: Core Text exports these immutable attribute keys for process lifetime.
        unsafe {
            buffer.set_attribute(range, kCTFontAttributeName, &font);
            buffer.set_attribute(
                range,
                kCTForegroundColorAttributeName,
                &CGColor::rgb(r, g, b, a),
            );
        }
    }
    CTLine::new_with_attributed_string(buffer.as_concrete_TypeRef())
}

fn raster(line: &CTLine, scale: f32) -> Option<ColorImage> {
    let metrics = line.get_typographic_bounds();
    let scale = f64::from(scale);
    let width = ((metrics.width + 4.) * scale).ceil() as usize;
    let height = ((metrics.ascent + metrics.descent + 4.) * scale).ceil() as usize;
    if !(1..=8192).contains(&width) || !(1..=512).contains(&height) {
        return None;
    }
    let mut bitmap = CGContext::create_bitmap_context(
        None,
        width,
        height,
        8,
        width * 4,
        &CGColorSpace::create_device_rgb(),
        kCGImageAlphaPremultipliedLast,
    );
    bitmap.data().fill(0);
    bitmap.scale(scale, scale);
    bitmap.set_text_position(2., metrics.descent + 2.);
    line.draw(&bitmap);
    Some(ColorImage::from_rgba_premultiplied(
        [width, height],
        bitmap.data(),
    ))
}

fn cached_line(ui: &Ui, text: &str, spans: &[LayoutSection], start: usize) -> Option<Arc<Line>> {
    let scale = ui.ctx().pixels_per_point();
    let ink = ui.visuals().text_color();
    let key = Id::new(("native-line", text, spans, start, ink, scale.to_bits()));
    let hit = ui.memory_mut(|m| m.caches.cache::<Cache>().get(&key).cloned());
    let value = if let Some(hit) = hit {
        hit
    } else {
        let line = typeset(text, spans, start, ink);
        let image = raster(&line, scale)?;
        let size = vec2(image.width() as f32, image.height() as f32) / scale;
        if image.width().max(image.height()) > ui.input(|i| i.max_texture_side) {
            return None;
        }
        let texture = ui
            .ctx()
            .load_texture("native-line", image, TextureOptions::LINEAR);
        // The OS uses UTF-16 indices. egui counts Rust chars, including non-BMP characters.
        let mut stops = Vec::with_capacity(text.len() + 1);
        let mut utf16 = 0;
        stops.push(line.get_string_offset_for_string_index(0) as f32);
        for ch in text.chars() {
            utf16 += ch.len_utf16() as isize;
            stops.push(line.get_string_offset_for_string_index(utf16) as f32);
        }
        Arc::new(Line {
            texture,
            size,
            stops,
        })
    };
    ui.memory_mut(|m| m.caches.cache::<Cache>().set(key, value.clone()));
    Some(value)
}

struct Row {
    chars: Range<usize>,
    bounds: Rect,
    line: Arc<Line>,
    scale: f32,
}

impl Row {
    fn x(&self, index: usize) -> f32 {
        let column = index.clamp(self.chars.start, self.chars.end) - self.chars.start;
        self.bounds.left() + self.line.stops[column] * self.scale
    }
}

pub struct Text(Vec<Row>);

impl Text {
    pub fn new(ui: &Ui, pos: Pos2, galley: &Galley) -> Option<Self> {
        if !ui.is_rect_visible(Rect::from_min_size(pos, galley.size())) || !needed(galley.text()) {
            return None;
        }
        let mut rows = Vec::new();
        let mut chars = 0;
        let mut bytes = 0;
        for row in &galley.rows {
            let start = chars;
            let end = chars + row.glyphs.len();
            let byte_start = bytes;
            let byte_end = bytes + row.glyphs.iter().map(|g| g.chr.len_utf8()).sum::<usize>();
            chars = end + usize::from(row.ends_with_newline);
            bytes = byte_end + usize::from(row.ends_with_newline);
            let rect = row.rect().translate(pos.to_vec2());
            if row.glyphs.is_empty() || !ui.is_rect_visible(rect) {
                continue;
            }
            let text = galley.text().get(byte_start..byte_end)?;
            let spans = &galley.job.sections;
            let first = spans.partition_point(|s| s.byte_range.end <= byte_start);
            let last = spans.partition_point(|s| s.byte_range.start < byte_end);
            let line = cached_line(ui, text, &spans[first..last], byte_start)?;
            let left = row.glyphs[0].pos.x;
            let width = (line.size.x - 4.).max(1.);
            let scale = ((rect.width() - left) / width).clamp(0.01, 1.);
            let bounds = Rect::from_min_size(
                rect.min + vec2(left, 0.),
                vec2(width * scale, rect.height()),
            );
            rows.push(Row {
                chars: start..end,
                bounds,
                line,
                scale,
            });
        }
        (!rows.is_empty()).then_some(Self(rows))
    }

    pub fn cursor(&self, pos: Pos2) -> CCursor {
        let row = self
            .0
            .iter()
            .min_by_key(|row| (row.bounds.center().y - pos.y).abs().to_bits())
            .unwrap();
        if pos.y < row.bounds.top() - 4. {
            return CCursor::new(row.chars.start);
        }
        if pos.y > row.bounds.bottom() + 4. {
            return CCursor::new(row.chars.end);
        }
        let index = (row.chars.start..=row.chars.end)
            .min_by_key(|&i| (row.x(i) - pos.x).abs().to_bits())
            .unwrap();
        CCursor {
            index,
            prefer_next_row: index == row.chars.start,
        }
    }

    // egui resolves soft-wrap affinity and vertical metrics. Only the x
    // coordinate changes when Core Text shapes a run or reorders the line.
    fn caret(&self, galley: &Galley, origin: Pos2, cursor: CCursor) -> Rect {
        let mut caret = egui::text_selection::text_cursor_state::cursor_rect(galley, &cursor, 0.)
            .translate(origin.to_vec2());
        if let Some(row) = self
            .0
            .iter()
            .find(|row| row.bounds.y_range().contains(caret.center().y))
        {
            caret = caret.translate(vec2(row.x(cursor.index) - caret.center().x, 0.));
        }
        caret
    }

    pub fn shape(&self, range: Option<CCursorRange>, highlight: Color32) -> Shape {
        let mut shapes = Vec::new();
        for row in &self.0 {
            if let Some(range) = range {
                let selected = range.as_sorted_char_range();
                if selected.start < row.chars.end && selected.end > row.chars.start {
                    let rect = Rect::from_two_pos(
                        pos2(row.x(selected.start), row.bounds.top()),
                        pos2(row.x(selected.end), row.bounds.bottom()),
                    );
                    shapes.push(Shape::rect_filled(rect, 0, highlight));
                }
            }
            let size = row.line.size * vec2(row.scale, 1.);
            let center = row.bounds.center();
            shapes.push(Shape::image(
                row.line.texture.id(),
                Rect::from_center_size(center, size),
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            ));
        }
        Shape::Vec(shapes)
    }
}

// TextEdit retains ownership of IME, undo, keyboard and clipboard handling.
// Only replace its paint commands when the draft needs native shaping.
pub fn editor(
    ui: &Ui,
    first: egui::layers::ShapeIdx,
    input: &mut egui::text_edit::TextEditOutput,
    viewport: Rect,
) {
    let Some(text) = Text::new(ui, input.galley_pos, &input.galley) else {
        return;
    };
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|layers| {
        if let Some(list) = layers.get_mut(layer) {
            for n in first.0..list.next_idx().0 {
                list.reset_shape(egui::layers::ShapeIdx(n));
            }
        }
    });
    let r = &input.response;
    if let Some(mut range) = input.cursor_range
        && let Some(pos) = r.interact_pointer_pos()
        && (r.dragged_by(egui::PointerButton::Primary)
            || ui.input(|i| i.pointer.primary_pressed())
            || r.clicked())
    {
        let cursor = text.cursor(viewport.clamp(pos));
        if r.double_clicked() || r.triple_clicked() {
            let mut state = egui::text_selection::TextCursorState::default();
            state.pointer_interaction(ui, r, cursor, &input.galley, false);
            range = state.char_range().unwrap_or(range);
        } else {
            range.primary = cursor;
            if !r.dragged() && !ui.input(|i| i.modifiers.shift) {
                range.secondary = cursor;
            }
        }
        input.state.cursor.set_char_range(Some(range));
        input.state.clone().store(ui.ctx(), r.id);
        input.cursor_range = Some(range);
    }
    let painter =
        ui.painter_at(viewport.expand2(vec2(ui.visuals().text_cursor.stroke.width / 2., 0.)));
    painter.add(text.shape(input.cursor_range, ui.visuals().selection.bg_fill));
    if let Some(range) = input.cursor_range
        && r.has_focus()
    {
        let caret = text.caret(&input.galley, input.galley_pos, range.primary);
        let now = ui.input(|i| i.time);
        let key = r.id.with("native-caret");
        let reset = r.changed() || r.gained_focus();
        let last = ui.data_mut(|data| {
            let last = data.get_temp_mut_or_insert_with(key, || (range.primary, now));
            if reset || last.0 != range.primary {
                *last = (range.primary, now);
            }
            last.1
        });
        egui::text_selection::visuals::paint_text_cursor(ui, &painter, caret, now - last);
        ui.output_mut(|output| {
            if let Some(ime) = &mut output.ime {
                ime.cursor_rect = caret;
            }
        });
    }
}

#[test]
fn multilingual_native_lines() {
    let mut count = 0;
    for &(lang, sample) in super::languages::SAMPLES {
        if !needed(sample) {
            continue;
        }
        count += 1;
        let job = egui::text::LayoutJob::simple_singleline(
            sample.into(),
            egui::FontId::proportional(18.),
            Color32::BLACK,
        );
        let line = typeset(sample, &job.sections, 0, Color32::BLACK);
        let runs = line.glyph_runs();
        assert!(!runs.is_empty(), "{lang}");
        for run in runs.iter() {
            assert!(
                run.glyphs().iter().all(|&g| g != 0),
                "{lang}: missing glyph"
            );
        }
        let first = line.get_string_offset_for_string_index(0);
        let last = line.get_string_offset_for_string_index(sample.encode_utf16().count() as isize);
        assert_eq!(
            first > last,
            matches!(lang, "ar" | "fa" | "ur" | "ps" | "he"),
            "{lang}"
        );
        for scale in [1., 2.] {
            let image = raster(&line, scale).unwrap();
            assert!(image.pixels.iter().any(|p| p.a() > 128), "{lang}");
        }
    }
    println!("Core Text: {count} complex-script samples at 1x and 2x");
}
