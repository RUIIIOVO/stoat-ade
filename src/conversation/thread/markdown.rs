//! Render text and links in the same galley so mixed scripts, selections
//! and wrapped links share the same line breaks.
use super::{Blocks, Palette, Settings, icon};
use crate::spacing as sp;
use egui::{
    Align, FontFamily, FontId, Frame, Label, Rect, ScrollArea, Sense, Stroke, TextFormat, Ui,
    UiBuilder, text::LayoutJob, vec2,
};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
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

    fn draw(mut self, ui: &mut Ui, prefs: &Settings, align: Align, blocks: &mut Blocks) {
        self.job.wrap.max_width = ui.available_width().max(1.);
        let galley = ui.painter().layout_job(self.job);
        let offset = (ui.available_width() - galley.size().x).max(0.) * align.to_factor();
        let rect = Rect::from_min_size(ui.next_widget_position() + vec2(offset, 0.), galley.size());
        let label = blocks.place(ui, rect, rect.min, galley.clone());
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
                            let hint = prefs.t("复制路径", "Copy path");
                            if response.on_hover_text(format!("{hint}\n{path}")).clicked() {
                                ui.ctx().copy_text(path.to_owned());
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
            let (header, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), sp::ACTION_FACE), Sense::hover());
            let copy = Rect::from_center_size(
                header.right_center() - vec2(sp::ACTION_FACE / 2., 0.),
                egui::Vec2::splat(sp::ACTION_FACE),
            );
            let r = ui
                .interact(copy, ui.next_auto_id().with("copy-code"), Sense::click())
                .on_hover_text(prefs.t("复制代码", "Copy code"));
            ui.painter()
                .rect_filled(copy, 6, crate::visual::tint(&r, c.hover));
            if r.clicked() {
                ui.ctx().copy_text(text.to_owned());
            }
            icon(ui.painter(), copy.center(), "copy", 16., c.muted);
            let language = language
                .split_whitespace()
                .next()
                .unwrap_or_else(|| prefs.t("代码", "Code"));
            let mut title =
                LayoutJob::simple_singleline(language.into(), FontId::monospace(12.), c.muted);
            title.wrap = egui::text::TextWrapping::truncate_at_width(
                (header.width() - copy.width() - sp::CONTROL_GAP).max(1.),
            );
            let galley = ui.painter().layout_job(title);
            ui.painter().galley(
                header.left_center() - vec2(0., galley.size().y * 0.5),
                galley,
                c.muted,
            );
            ui.add_space(sp::CONTROL_GAP);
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
    let mut parser = Parser::new_ext(
        text,
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS,
    );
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
            Event::Text(s) if links.is_empty() => paragraph.plain(&s, format, c),
            Event::Text(s) | Event::Html(s) | Event::InlineHtml(s) => {
                paragraph.append(&s, format, link, c)
            }
            Event::Code(s) => {
                format.font_id = FontId::monospace(font_size - 1.);
                format.background = c.panel;
                paragraph.append(&s, format, link, c);
            }
            Event::SoftBreak | Event::HardBreak => paragraph.append("\n", format, link, c),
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
