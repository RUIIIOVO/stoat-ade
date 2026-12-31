//! A transcript selection belongs to one pane. Store character offsets, not
//! screen positions, so either endpoint can scroll out of the viewport.
use egui::{
    CursorIcon, Event, Galley, Id, Key, Label, Pos2, Rect, Response, Sense, Shape, Ui,
    layers::ShapeIdx,
    text::{CCursor, CCursorRange},
    text_selection::{TextCursorState, visuals::paint_text_selection},
};
use std::sync::Arc;

#[derive(Clone, Copy)]
struct Endpoint {
    id: Id,
    cursor: CCursor,
}

#[derive(Default)]
pub(crate) struct Selection {
    range: Option<(Endpoint, Endpoint)>,
    pub(super) dragging: bool,
}

struct Block {
    key: Id,
    response: Response,
    pos: Pos2,
    galley: Arc<Galley>,
    shape: Option<ShapeIdx>,
    #[cfg(target_os = "macos")]
    shaped: Option<crate::visual::shaped::Text>,
    clip: Rect,
    formulas: Vec<(usize, String)>,
}

impl Block {
    fn rect(&self) -> Rect {
        Rect::from_min_size(self.pos, self.galley.size())
    }

    fn at(&self, pos: Pos2) -> Endpoint {
        #[cfg(target_os = "macos")]
        if let Some(shaped) = &self.shaped {
            return Endpoint {
                id: self.key,
                cursor: shaped.cursor(pos),
            };
        }
        Endpoint {
            id: self.key,
            cursor: self.galley.cursor_from_pos(pos - self.pos),
        }
    }
}

#[derive(Default)]
pub(super) struct Blocks {
    pub(super) root: Option<std::path::PathBuf>,
    pub(super) preview: Option<super::preview::Preview>,
    runs: Vec<Block>,
    entry: Option<Id>,
    first: usize,
}

impl Blocks {
    #[cfg(test)]
    pub(super) fn text_bounds(&self) -> Rect {
        self.runs[0].rect()
    }

    // The visible history window can shift as the agent produces output.
    // Identify a text block within its entry, independent of preceding entries.
    pub(super) fn begin_entry(&mut self, key: Id) {
        self.entry = Some(key);
        self.first = self.runs.len();
    }

    pub(super) fn label(&mut self, ui: &mut Ui, label: Label) {
        let (pos, galley, response) = label.selectable(true).layout_in_ui(ui);
        self.record(ui, response, pos, galley);
    }

    pub(super) fn place(&mut self, ui: &mut Ui, hit: Rect, pos: Pos2, galley: Arc<Galley>) -> Id {
        let id = ui.next_auto_id();
        let response = ui.interact(hit, id, Sense::click_and_drag() - Sense::FOCUSABLE);
        self.record(ui, response, pos, galley);
        ui.advance_cursor_after_rect(hit);
        id
    }

    fn record(&mut self, ui: &Ui, response: Response, pos: Pos2, galley: Arc<Galley>) {
        let response = response.on_hover_cursor(CursorIcon::Text);
        #[cfg(target_os = "macos")]
        let shaped = crate::visual::shaped::Text::new(ui, pos, &galley);
        let shape = ui.is_rect_visible(response.rect).then(|| {
            #[cfg(target_os = "macos")]
            if let Some(shaped) = &shaped {
                return ui
                    .painter()
                    .add(shaped.shape(None, ui.visuals().selection.bg_fill));
            }
            ui.painter().add(Shape::galley(
                pos,
                galley.clone(),
                ui.visuals().text_color(),
            ))
        });
        let key = self
            .entry
            .map_or(response.id, |id| id.with(self.runs.len() - self.first));
        self.runs.push(Block {
            key,
            response,
            pos,
            galley,
            shape,
            #[cfg(target_os = "macos")]
            shaped,
            clip: ui.clip_rect(),
            formulas: Vec::new(),
        });
    }

    pub(super) fn formula(&mut self, index: usize, source: String) {
        if let Some(run) = self.runs.last_mut() {
            run.formulas.push((index, source));
        }
    }

    fn nearest(&self, pos: Pos2) -> Option<&Block> {
        // Prefer the line under the pointer, then the nearest cell in that row.
        self.runs.iter().min_by_key(|b| {
            let rect = b.rect();
            let d = (rect.clamp(pos) - pos).abs();
            (d.y.to_bits(), d.x.to_bits())
        })
    }

    fn pointer(&self, ui: &Ui, selection: &mut Selection, viewport: Rect, draft: Id) {
        let (pressed, down, released, shift, moving, pos) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.modifiers.shift,
                i.pointer.is_decidedly_dragging(),
                i.pointer.interact_pos(),
            )
        });
        let Some(pos) = pos else {
            selection.dragging = false;
            return;
        };
        if pressed {
            let previous = selection.range.take();
            selection.dragging = false;
            if let Some(block) = self.runs.iter().find(|b| b.response.contains_pointer()) {
                ui.memory_mut(|m| m.surrender_focus(draft));
                let end = block.at(pos);
                let start = previous.filter(|_| shift).map_or(end, |(start, _)| start);
                selection.range = Some((start, end));
                selection.dragging = true;
            }
        }
        if selection.dragging
            && (down || released)
            && (moving || released)
            && let Some((_, head)) = &mut selection.range
        {
            let point = viewport.clamp(pos);
            if let Some(block) = self.nearest(point) {
                *head = block.at(point);
            }
            if down {
                ui.ctx().set_cursor_icon(CursorIcon::Text);
                crate::conversation::scroll_selection(ui, viewport);
            }
        }
        if released
            && let Some(block) = self
                .runs
                .iter()
                .find(|b| b.response.double_clicked() || b.response.triple_clicked())
        {
            let mut state = TextCursorState::default();
            state.pointer_interaction(
                ui,
                &block.response,
                block.at(pos).cursor,
                &block.galley,
                false,
            );
            if let Some(range) = state.char_range() {
                let id = block.key;
                selection.range = Some((
                    Endpoint {
                        id,
                        cursor: range.secondary,
                    },
                    Endpoint {
                        id,
                        cursor: range.primary,
                    },
                ));
            }
        }
        selection.dragging &= down;
    }

    pub(super) fn finish(
        mut self,
        ui: &Ui,
        selection: &mut Selection,
        viewport: Rect,
        draft: Id,
        enabled: bool,
    ) -> Option<String> {
        if enabled {
            self.pointer(ui, selection, viewport, draft);
        } else {
            selection.dragging = false;
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) || ui.memory(|m| m.has_focus(draft)) {
            *selection = Selection::default();
        }
        let (anchor, head) = selection.range.as_mut()?;
        let index = |id| self.runs.iter().position(|b| b.key == id);
        let (Some(a), Some(h)) = (index(anchor.id), index(head.id)) else {
            *selection = Selection::default();
            return None;
        };
        if enabled && a == h {
            let block = &self.runs[a];
            let mut range = CCursorRange::two(anchor.cursor, head.cursor);
            let os = ui.ctx().os();
            let changed = ui.input(|i| {
                let mut changed = false;
                for event in &i.events {
                    changed |= range.on_event(os, event, &block.galley, block.response.id);
                }
                changed
            });
            if changed {
                anchor.cursor = range.secondary;
                head.cursor = range.primary;
                ui.scroll_to_rect(
                    block
                        .galley
                        .pos_from_cursor(head.cursor)
                        .translate(block.pos.to_vec2()),
                    None,
                );
            }
        }
        let (first, last, start, end) = if (a, anchor.cursor.index) <= (h, head.cursor.index) {
            (a, h, anchor.cursor, head.cursor)
        } else {
            (h, a, head.cursor, anchor.cursor)
        };
        let copy = enabled
            && ui.input(|i| {
                i.events
                    .iter()
                    .any(|e| matches!(e, Event::Copy | Event::Cut))
            });
        let menu = ui.input(|i| {
            i.pointer.secondary_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| viewport.contains(p))
        });
        let mut text = String::new();
        let mut previous: Option<Rect> = None;
        for (n, block) in self.runs.iter_mut().enumerate().take(last + 1).skip(first) {
            let galley = &block.galley;
            let from = if n == first {
                galley.clamp_cursor(&start)
            } else {
                galley.begin()
            };
            let to = if n == last {
                galley.clamp_cursor(&end)
            } else {
                galley.end()
            };
            let range = CCursorRange::two(from, to);
            if range.is_empty() {
                continue;
            }
            if copy || menu {
                let rect = block.rect();
                if let Some(prev) = previous {
                    text.push_str(if rect.top() < prev.bottom() - 1. {
                        "\t"
                    } else if rect.top() - prev.bottom() >= crate::spacing::ITEM_GAP {
                        "\n\n"
                    } else {
                        "\n"
                    });
                }
                let selected = range.slice_str(galley.text());
                if block.formulas.is_empty() {
                    text.push_str(selected);
                } else {
                    let mut formulas = block
                        .formulas
                        .iter()
                        .filter(|(i, _)| *i >= from.index)
                        .peekable();
                    for (offset, ch) in selected.chars().enumerate() {
                        if formulas
                            .peek()
                            .is_some_and(|(i, _)| *i == from.index + offset)
                        {
                            text.push_str(&formulas.next().unwrap().1);
                        } else {
                            text.push(ch);
                        }
                    }
                }
                previous = Some(rect);
            }
            if let Some(shape) = block.shape {
                #[cfg(target_os = "macos")]
                if let Some(shaped) = &block.shaped {
                    ui.painter().with_clip_rect(block.clip).set(
                        shape,
                        shaped.shape(Some(range), ui.visuals().selection.bg_fill),
                    );
                    continue;
                }
                // egui recolors only part of a wrapped row. Keep its highlight
                // geometry, but preserve the original glyph colors (links, diffs).
                let original = block.galley.clone();
                paint_text_selection(&mut block.galley, ui.visuals(), &range, None);
                for (row, source) in Arc::make_mut(&mut block.galley)
                    .rows
                    .iter_mut()
                    .zip(&original.rows)
                {
                    if Arc::ptr_eq(&row.row, &source.row) {
                        continue;
                    }
                    let vertices = &mut Arc::make_mut(&mut row.row).visuals.mesh.vertices;
                    let glyphs = source.visuals.glyph_vertex_range.clone();
                    vertices[glyphs.clone()].copy_from_slice(&source.visuals.mesh.vertices[glyphs]);
                }
                ui.painter().with_clip_rect(block.clip).set(
                    shape,
                    Shape::galley(block.pos, block.galley.clone(), ui.visuals().text_color()),
                );
            }
        }
        if text.is_empty() {
            return None;
        }
        if copy {
            ui.ctx().copy_text(text);
            None
        } else {
            Some(text)
        }
    }
}
