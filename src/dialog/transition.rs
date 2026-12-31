//! Closed dialogs no longer have a body closure. Fade their last paint commands
//! without keeping widgets, focus, callbacks or a modal input layer alive.
use crate::{spacing as sp, visual::motion};
use egui::{Align2, Area, Context, Id, LayerId, Modal, Rect, Shape, layers::PaintList, vec2};

const ENTER: f32 = 0.165;
const EXIT: f32 = 0.125;

struct Painted {
    layer: LayerId,
    bounds: Rect,
    density: f32,
    shapes: PaintList,
}

#[derive(Default)]
struct Transition {
    current: Option<LayerId>,
    last: Option<Painted>,
    entered: f64,
    closing: Option<f64>,
}

fn enabled(ctx: &Context) -> bool {
    ctx.style().animation_time > 0. && !motion::reduce_motion()
}

pub(super) fn area(ctx: &Context, id: Id) -> Area {
    let area = Modal::default_area(id);
    if !enabled(ctx) {
        return area.fade_in(false);
    }
    let handle = ctx.plugin_or_default::<Transition>();
    let mut state = handle.lock();
    let now = ctx.input(|i| i.time);
    if state.closing.is_some() || state.last.as_ref().is_none_or(|p| p.layer != area.layer()) {
        state.entered = now;
    }
    state.current = Some(area.layer());
    state.closing = None;
    let t = ((now - state.entered) as f32 / ENTER).clamp(0., 1.);
    if t < 1. {
        ctx.request_repaint();
    }
    // The native area fades in over 120 ms, just ahead of the movement.
    area.anchor(
        Align2::CENTER_CENTER,
        vec2(0., sp::CONTROL_GAP * (1. - t).powi(3)),
    )
}

impl egui::Plugin for Transition {
    fn debug_name(&self) -> &'static str {
        "Stoat dialogs"
    }

    fn on_end_pass(&mut self, ctx: &Context) {
        let current = self.current.take();
        if ctx.will_discard() {
            return;
        }
        if let Some(layer) = current {
            self.last = ctx
                .graphics(|layers| layers.get(layer).cloned())
                .map(|shapes| Painted {
                    layer,
                    shapes,
                    bounds: ctx.content_rect(),
                    density: ctx.pixels_per_point(),
                });
            return;
        }
        let Some(last) = &self.last else { return };
        let now = ctx.input(|i| i.time);
        let start = *self.closing.get_or_insert(now);
        let t = ((now - start) as f32 / EXIT).clamp(0., 1.);
        if t >= 1.
            || !enabled(ctx)
            || ctx.content_rect() != last.bounds
            || ctx.pixels_per_point() != last.density
        {
            *self = Self::default();
            return;
        }

        let travel = t * t;
        let opacity = 1. - travel;
        let offset = vec2(
            0.,
            (sp::CONTROL_GAP * travel * last.density).round() / last.density,
        );
        let painter = ctx.layer_painter(last.layer);
        let textures = ctx.tex_manager();
        for entry in last.shapes.all_entries() {
            let mut shape = entry.shape.clone();
            if matches!(shape, Shape::Noop) {
                continue;
            }
            // A pairing QR texture may already have been released.
            if textures.read().meta(shape.texture_id()).is_none() {
                continue;
            }
            let backdrop = matches!(&shape, Shape::Rect(r) if r.rect == last.bounds);
            let mut paint = painter.with_clip_rect(if backdrop {
                entry.clip_rect
            } else {
                entry.clip_rect.translate(offset)
            });
            if let Shape::Text(text) = &mut shape {
                // Keep the shared glyph layout intact, including long licenses.
                text.pos += offset;
                text.opacity_factor *= opacity;
            } else {
                if !backdrop {
                    shape.translate(offset);
                }
                paint.set_opacity(opacity);
            }
            paint.add(shape);
        }
        ctx.request_repaint();
    }
}
