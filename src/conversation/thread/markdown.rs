//! Render text and links in the same galley so mixed scripts, selections
//! and wrapped links share the same line breaks.
mod render;
use super::{Blocks, Palette, Settings, copy_action};
use crate::spacing as sp;
use egui::{
    Align, FontFamily, FontId, Frame, Label, Rect, ScrollArea, Sense, Stroke, TextFormat, Ui,
    UiBuilder, text::LayoutJob, vec2,
};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use render::{Kind, Picture, picture};
use std::{mem, ops::Range};
use url::Url;

#[derive(Clone, Debug, PartialEq)]
enum Link {
    Web(String),
    Path(String),
}

impl Link {
    fn parse(value: &str) -> Option<Self> {
        if value.is_empty() || value.chars().any(char::is_control) {
            return None;
        }
        // File references may belong to another host. Never launch a program
        // or navigate to an untrusted file supplied in a model response.
        if std::path::Path::new(value).is_absolute() || value.starts_with("file:///") {
            return Some(Self::Path(value.into()));
        }
        match Url::parse(value) {
            Ok(url)
                if matches!(url.scheme(), "http" | "https")
                    && url.has_host()
                    && url.username().is_empty()
                    && url.password().is_none() =>
            {
                Some(Self::Web(url.into()))
            }
            Err(url::ParseError::RelativeUrlWithoutBase) if !value.starts_with('#') => {
                Some(Self::Path(value.into()))
            }
            _ => None,
        }
    }
}

#[derive(Default)]
struct Paragraph {
    job: LayoutJob,
    chars: usize,
    formulas: Vec<(usize, usize, Picture, String)>,
    links: Vec<(Range<usize>, Link)>,
}

impl Paragraph {
    fn append(&mut self, text: &str, mut format: TextFormat, link: Option<&Link>, c: Palette) {
        if text.is_empty() {
            return;
        }
        let start = self.chars;
        self.chars += text.chars().count();
        if let Some(target) = link {
            format.color = c.accent;
            self.links.push((start..self.chars, target.clone()));
        }
        self.job.append(text, 0., format);
    }

    fn plain(&mut self, text: &str, format: TextFormat, c: Palette) {
        let mut start = 0;
        for item in linkify::LinkFinder::new().links(text) {
            if let Some(Link::Web(url)) = Link::parse(item.as_str()) {
                self.append(&text[start..item.start()], format.clone(), None, c);
                self.append(item.as_str(), format.clone(), Some(&Link::Web(url)), c);
                start = item.end();
            }
        }
        self.append(&text[start..], format, None, c);
    }

    fn math(&mut self, ui: &Ui, source: &str, inline: bool, mut format: TextFormat, c: Palette) {
        let delimiter = if inline { "$" } else { "$$" };
        let raw = format!("{delimiter}{source}{delimiter}");
        let kind = Kind::Math {
            inline,
            ink: format.color,
        };
        if let Some(image) = picture(ui, source, kind, format.font_id.size) {
            // One space reserves an indivisible run. Size it at draw time, when
            // we know the actual column width (including inside tables).
            self.formulas
                .push((self.chars, self.job.sections.len(), image, raw));
            format.color = egui::Color32::TRANSPARENT;
            self.append(" ", format, None, c);
        } else {
            self.append(&raw, format, None, c);
        }
    }

    fn draw(mut self, ui: &mut Ui, prefs: &Settings, align: Align, blocks: &mut Blocks) {
        self.job.wrap.max_width = ui.available_width().max(1.);
        for (_, section, image, _) in &mut self.formulas {
            let fmt = &mut self.job.sections[*section].format;
            image.size *= (self.job.wrap.max_width / image.size.x).min(1.);
            let width = ui.fonts_mut(|f| f.glyph_width(&fmt.font_id, ' '));
            fmt.font_id.size *= image.size.x / width.max(1.);
            fmt.line_height = Some(fmt.line_height.unwrap_or_default().max(image.size.y + 2.));
        }
        let galley = ui.painter().layout_job(self.job);
        let offset = (ui.available_width() - galley.size().x).max(0.) * align.to_factor();
        let rect = Rect::from_min_size(ui.next_widget_position() + vec2(offset, 0.), galley.size());
        let label = blocks.place(ui, rect, rect.min, galley.clone());
        for (index, _, image, source) in self.formulas {
            let cursor = egui::text::CCursor {
                index,
                prefer_next_row: true,
            };
            let caret = galley.pos_from_cursor(cursor);
            let origin = rect.min + vec2(caret.left(), caret.center().y - image.size.y / 2.);
            let area = Rect::from_min_size(origin, image.size);
            if ui.is_rect_visible(area) {
                ui.painter().image(
                    image.texture.id(),
                    area,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    egui::Color32::WHITE,
                );
                ui.interact(area, label.with(("math", index)), Sense::hover())
                    .on_hover_text(&source);
            }
            blocks.formula(index, source);
        }
        if self.links.is_empty() || !ui.is_rect_visible(rect) {
            return;
        }
        let mut start = 0;
        let mut links = self.links.iter().peekable();
        for row in &galley.rows {
            let end = start + row.char_count_excluding_newline();
            while let Some((range, target)) = links.peek() {
                if range.start >= end {
                    break;
                }
                if range.end > start {
                    let x = row.x_offset(range.start.saturating_sub(start));
                    let width = row.x_offset(range.end.min(end) - start) - x;
                    let area = Rect::from_min_size(
                        rect.min + row.pos.to_vec2() + vec2(x, 0.),
                        vec2(width, row.height()),
                    );
                    let response = ui
                        .interact(area, label.with((start, range.start)), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    let description = match target {
                        Link::Web(url) => url.to_owned(),
                        Link::Path(path) => format!(
                            "{} {path}",
                            if blocks.root.is_some() {
                                prefs.t("预览文件", "Preview file")
                            } else {
                                prefs.t("复制路径", "Copy path")
                            }
                        ),
                    };
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Link, true, &description)
                    });
                    let amount = crate::visual::hover(&response);
                    if amount > 0. {
                        ui.painter().hline(
                            area.x_range(),
                            area.bottom() - 3.,
                            Stroke::new(
                                1.0_f32,
                                ui.visuals().hyperlink_color.gamma_multiply(amount),
                            ),
                        );
                    }
                    match target {
                        Link::Web(url) => {
                            if response.hovered()
                                && !galley
                                    .text()
                                    .chars()
                                    .skip(range.start)
                                    .take(range.len())
                                    .eq(url.chars())
                            {
                                response.clone().on_hover_text(url);
                            }
                            if response.clicked() {
                                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                            }
                        }
                        Link::Path(path) => {
                            if response.on_hover_text(description).clicked() {
                                if let Some(root) = blocks.root.clone() {
                                    blocks.preview = Some(super::preview::Preview {
                                        root,
                                        source: path.as_str().into(),
                                        native: false,
                                    });
                                } else {
                                    ui.ctx().copy_text(path.to_owned());
                                }
                            }
                        }
                    }
                }
                if range.end > end {
                    break;
                }
                links.next();
            }
            start += row.char_count_including_newline();
        }
    }
}

fn code(
    ui: &mut Ui,
    language: &str,
    text: &str,
    size: f32,
    prefs: &Settings,
    c: Palette,
    blocks: &mut Blocks,
) {
    Frame::new()
        .fill(c.panel)
        .corner_radius(sp::RADIUS_PANEL)
        .inner_margin(sp::CODE_INSET as i8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let header = crate::controls::row_rect(ui, sp::HIT);
            let copy = crate::controls::right_box(header, sp::HIT);
            let key = ui.next_auto_id().with(("source", language));
            if copy_action(
                ui,
                copy,
                key.with("copy"),
                prefs.t("复制代码", "Copy code"),
                true,
            ) {
                ui.ctx().copy_text(text.to_owned());
            }
            let language = language
                .split_whitespace()
                .next()
                .unwrap_or_else(|| prefs.t("代码", "Code"));
            let kind = match language.to_ascii_lowercase().as_str() {
                "mermaid" | "mmd" => Some(Kind::Mermaid {
                    dark: ui.visuals().dark_mode,
                }),
                "math" | "latex" | "tex" | "katex" => Some(Kind::Math {
                    inline: false,
                    ink: c.ink,
                }),
                _ => None,
            };
            let preview = kind.and_then(|kind| picture(ui, text, kind, size));
            let toggle = copy.translate(-vec2(sp::HIT + sp::TITLE_ACTION_GAP, 0.));
            let title_end = if preview.is_some() {
                toggle.left()
            } else {
                copy.left()
            };
            let mut title =
                LayoutJob::simple_singleline(language.into(), FontId::monospace(12.), c.muted);
            title.wrap = egui::text::TextWrapping::truncate_at_width(
                (title_end - header.left() - sp::CONTROL_GAP).max(1.),
            );
            let galley = ui.painter().layout_job(title);
            ui.painter().galley(
                header.left_center() - vec2(0., galley.size().y * 0.5),
                galley,
                c.muted,
            );
            ui.add_space(sp::CONTROL_GAP);
            if let Some(image) = preview {
                let mut raw = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
                let (glyph, action) = if raw {
                    ("eye", prefs.t("显示预览", "Show preview"))
                } else {
                    ("code", prefs.t("查看源码", "View source"))
                };
                if crate::controls::icon_button(ui, toggle, key, glyph, action, true).clicked() {
                    raw = !raw;
                    ui.data_mut(|d| d.insert_temp(key, raw));
                }
                if !raw {
                    let zoom = key.with("zoom");
                    let full = ui.data(|d| d.get_temp::<bool>(zoom)).unwrap_or(false);
                    let wide = image.size.x > ui.available_width();
                    let fit = (ui.available_width() / image.size.x).min(1.);
                    let dimensions = image.size * if full { 1. } else { fit };
                    ScrollArea::horizontal()
                        .id_salt(zoom)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            let (rect, response) = ui.allocate_exact_size(
                                vec2(ui.available_width().max(dimensions.x), dimensions.y),
                                if wide { Sense::click() } else { Sense::hover() },
                            );
                            let area = Rect::from_center_size(rect.center(), dimensions);
                            egui::Image::new(&image.texture).paint_at(ui, area);
                            if wide
                                && response
                                    .on_hover_cursor(if full {
                                        egui::CursorIcon::ZoomOut
                                    } else {
                                        egui::CursorIcon::ZoomIn
                                    })
                                    .clicked()
                            {
                                ui.data_mut(|d| d.insert_temp(zoom, !full));
                            }
                        });
                    return;
                }
            }
            let mut job = LayoutJob::simple(
                text.strip_suffix('\n').unwrap_or(text).into(),
                FontId::monospace(size - 1.),
                c.ink,
                ui.available_width(),
            );
            job.sections[0].format.line_height = Some(size * 1.4);
            blocks.label(ui, Label::new(job).wrap());
        });
    ui.add_space(sp::ITEM_GAP);
}

fn table(
    ui: &mut Ui,
    rows: Vec<Vec<Paragraph>>,
    columns: &[Alignment],
    prefs: &Settings,
    c: Palette,
    blocks: &mut Blocks,
) {
    let width = (ui.available_width() / columns.len().max(1) as f32).max(112.);
    ScrollArea::horizontal()
        .id_salt(ui.next_auto_id())
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (i, row) in rows.into_iter().enumerate() {
                let pos = ui.next_widget_position();
                let mut height: f32 = 20.;
                for (j, cell) in row.into_iter().enumerate() {
                    let region = Rect::from_min_size(
                        pos + vec2(width * j as f32 + sp::CONTROL_GAP, sp::CONTROL_GAP),
                        vec2(width - 2. * sp::CONTROL_GAP, 0.),
                    );
                    let mut child = ui.new_child(UiBuilder::new().max_rect(region));
                    let align = match columns.get(j) {
                        Some(Alignment::Center) => Align::Center,
                        Some(Alignment::Right) => Align::Max,
                        _ => Align::Min,
                    };
                    cell.draw(&mut child, prefs, align, blocks);
                    height = height.max(child.min_rect().height());
                }
                let rect = Rect::from_min_size(
                    pos,
                    vec2(width * columns.len() as f32, height + 2. * sp::CONTROL_GAP),
                );
                ui.painter().hline(
                    rect.x_range(),
                    rect.bottom(),
                    Stroke::new(1.0_f32, if i == 0 { c.outline } else { c.line }),
                );
                ui.advance_cursor_after_rect(rect);
            }
        });
    ui.add_space(sp::ITEM_GAP);
}

pub(super) fn show(
    ui: &mut Ui,
    text: &str,
    size: f32,
    prefs: &Settings,
    c: Palette,
    blocks: &mut Blocks,
) {
    let mut paragraph = Paragraph::default();
    let mut heading = 0;
    let mut lists = Vec::<Option<u64>>::new();
    let mut quote = 0;
    let mut strong = 0;
    let mut italic = 0;
    let mut strike = 0;
    let mut links = Vec::new();
    let mut columns = Vec::new();
    let mut rows = Vec::<Vec<Paragraph>>::new();
    let mut header = false;
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH;
    let text = delimiters(text, options);
    let mut parser = Parser::new_ext(&text, options);
    while let Some(event) = parser.next() {
        let scale = match heading {
            1 => 1.42,
            2 => 1.24,
            3 => 1.12,
            _ => 1.,
        };
        let font_size = if columns.is_empty() {
            size * scale
        } else {
            size - 1.
        };
        let font = if strong > 0 || heading > 0 || header {
            FontId::new(font_size, FontFamily::Name("Strong".into()))
        } else {
            FontId::proportional(font_size)
        };
        let color = if quote > 0 { c.muted } else { c.ink };
        let mut format = TextFormat {
            font_id: font,
            color,
            italics: italic > 0,
            strikethrough: if strike > 0 {
                Stroke::new(1.0_f32, color)
            } else {
                Stroke::NONE
            },
            valign: Align::Center,
            line_height: Some((font_size * 1.55).round()),
            ..Default::default()
        };
        let link = links.last().and_then(Option::as_ref);
        match event {
            Event::Start(Tag::Heading { level, .. }) => heading = level as usize,
            Event::Start(Tag::Strong) => strong += 1,
            Event::End(TagEnd::Strong) => strong -= 1,
            Event::Start(Tag::Emphasis) => italic += 1,
            Event::End(TagEnd::Emphasis) => italic -= 1,
            Event::Start(Tag::Strikethrough) => strike += 1,
            Event::End(TagEnd::Strikethrough) => strike -= 1,
            Event::Start(Tag::BlockQuote(_)) => quote += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote -= 1,
            Event::Start(Tag::Image { dest_url, .. }) if columns.is_empty() => {
                let mut alt = String::new();
                for part in parser.by_ref() {
                    match part {
                        Event::Text(t) | Event::Code(t) => alt.push_str(&t),
                        Event::End(TagEnd::Image) => break,
                        _ => {}
                    }
                }
                let target = Link::parse(&dest_url);
                if blocks.root.is_some()
                    && (matches!(target, Some(Link::Path(_)))
                        || dest_url.starts_with("data:image/"))
                {
                    if !paragraph.job.text.is_empty() {
                        mem::take(&mut paragraph).draw(ui, prefs, Align::Min, blocks);
                        ui.add_space(sp::DETAIL_GAP);
                    }
                    super::preview::thumbnail(
                        ui,
                        blocks,
                        dest_url.as_ref().into(),
                        false,
                        &alt,
                        prefs,
                    );
                    ui.add_space(sp::DETAIL_GAP);
                } else {
                    if alt.is_empty() {
                        alt = prefs.t("查看图片", "View image").to_string();
                    }
                    paragraph.append(&alt, format, target.as_ref(), c);
                }
            }
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                links.push(Link::parse(&dest_url))
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                links.pop();
            }
            Event::Start(Tag::List(start)) => {
                if !paragraph.job.text.is_empty() {
                    mem::take(&mut paragraph).draw(ui, prefs, Align::Min, blocks);
                    ui.add_space(sp::DETAIL_GAP);
                }
                lists.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
                if lists.is_empty() {
                    ui.add_space(sp::CONTROL_GAP);
                }
            }
            Event::Start(Tag::Item) => {
                let marker = if let Some(Some(index)) = lists.last_mut() {
                    let marker = format!("{index}.  ");
                    *index += 1;
                    marker
                } else {
                    "•  ".to_owned()
                };
                paragraph.job.append(
                    &marker,
                    (lists.len().min(6) as f32 - 1.) * sp::LIST_INDENT,
                    format,
                );
                paragraph.chars += marker.chars().count();
            }
            Event::TaskListMarker(done) => {
                paragraph.append(if done { "☑ " } else { "☐ " }, format, None, c)
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Indented => "".into(),
                    CodeBlockKind::Fenced(s) => s,
                };
                let mut body = String::new();
                for part in parser.by_ref() {
                    match part {
                        Event::Text(s) => body.push_str(&s),
                        Event::End(TagEnd::CodeBlock) => break,
                        _ => {}
                    }
                }
                code(ui, &lang, &body, size, prefs, c, blocks);
            }
            Event::Start(Tag::Table(align)) => columns = align,
            Event::Start(Tag::TableHead | Tag::TableRow) => {
                header = rows.is_empty();
                rows.push(Vec::new());
            }
            Event::End(TagEnd::TableCell) => {
                if let Some(row) = rows.last_mut() {
                    row.push(mem::take(&mut paragraph));
                }
            }
            Event::End(TagEnd::Table) => {
                table(ui, mem::take(&mut rows), &columns, prefs, c, blocks);
                columns.clear();
                header = false;
            }
            Event::InlineMath(s) => paragraph.math(ui, &s, true, format, c),
            Event::DisplayMath(s) => {
                if columns.is_empty() && !paragraph.job.text.is_empty() {
                    mem::take(&mut paragraph).draw(ui, prefs, Align::Min, blocks);
                }
                paragraph.math(ui, &s, false, format, c);
                if columns.is_empty() {
                    mem::take(&mut paragraph).draw(ui, prefs, Align::Center, blocks);
                    ui.add_space(sp::ITEM_GAP);
                }
            }
            Event::InlineHtml(ref s)
                if matches!(s.to_ascii_lowercase().as_str(), "<br>" | "<br/>" | "<br />") =>
            {
                paragraph.append("\n", format, link, c)
            }
            Event::Text(s) if links.is_empty() => paragraph.plain(&s, format, c),
            Event::Text(s) | Event::Html(s) | Event::InlineHtml(s) => {
                paragraph.append(&s, format, link, c)
            }
            Event::Code(s) => {
                format.font_id = FontId::monospace(font_size - 1.);
                format.background = c.panel;
                paragraph.append(&s, format, link, c);
            }
            Event::SoftBreak | Event::HardBreak if !paragraph.job.text.is_empty() => {
                paragraph.append("\n", format, link, c)
            }
            Event::Rule => {
                ui.separator();
                ui.add_space(sp::CONTROL_GAP);
            }
            Event::End(
                TagEnd::Heading(_) | TagEnd::Paragraph | TagEnd::Item | TagEnd::HtmlBlock,
            ) => {
                if !paragraph.job.text.is_empty() {
                    mem::take(&mut paragraph).draw(ui, prefs, Align::Min, blocks);
                    ui.add_space(if lists.is_empty() {
                        sp::ITEM_GAP
                    } else {
                        sp::DETAIL_GAP
                    });
                }
                heading = 0;
            }
            _ => {}
        }
    }
}

// Convert paired TeX delimiters before CommonMark consumes the backslashes.
// Use parser offsets to keep examples, links and existing math byte-for-byte.
fn delimiters(text: &str, options: Options) -> std::borrow::Cow<'_, str> {
    if !text.contains(r"\(") && !text.contains(r"\[") {
        return text.into();
    }
    let mut protected = Parser::new_ext(text, options)
        .into_offset_iter()
        .filter_map(|(event, range)| {
            matches!(
                event,
                Event::Code(_)
                    | Event::Start(Tag::CodeBlock(_) | Tag::Image { .. } | Tag::Link { .. })
                    | Event::InlineMath(_)
                    | Event::DisplayMath(_)
                    | Event::Html(_)
                    | Event::InlineHtml(_)
            )
            .then_some(range)
        })
        .peekable();
    let mut out = String::new();
    let mut start = 0;
    let mut open = None;
    let mut skip = 0;
    for (at, _) in text.match_indices('\\') {
        if at < skip {
            continue;
        }
        while protected.peek().is_some_and(|r| r.end <= at) {
            if open.is_some_and(|(i, _)| protected.peek().unwrap().start > i) {
                open = None;
            }
            protected.next();
        }
        if protected.peek().is_some_and(|r| r.contains(&at)) {
            open = None;
            continue;
        }
        match text.as_bytes().get(at + 1) {
            Some(b'\\') => skip = at + 2,
            Some(b'(') => open = Some((at, b')')),
            Some(b'[') => open = Some((at, b']')),
            Some(&ch) if open.is_some_and(|(_, end)| end == ch) => {
                let (i, _) = open.take().unwrap();
                let body = text[i + 2..at].trim();
                if body.is_empty() || body.contains("\n\n") {
                    continue;
                }
                let delimiter = if ch == b')' { "$" } else { "$$" };
                out.push_str(&text[start..i]);
                out.push_str(delimiter);
                out.push_str(body);
                out.push_str(delimiter);
                start = at + 2;
            }
            _ => {}
        }
    }
    if start == 0 {
        return text.into();
    }
    out.push_str(&text[start..]);
    out.into()
}
