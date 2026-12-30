//! Short, non-blocking transitions. Keep animation state out of the saved workspace.
use egui::{Id, Ui, Vec2, emath::GuiRounding};
use std::hash::Hash;

pub(crate) fn enabled(ui: &Ui) -> bool {
    #[cfg(target_os = "macos")]
    if objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() {
        return false;
    }
    ui.style().animation_time > 0.
}

pub(crate) fn progress(ui: &Ui, start: f64, duration: f32) -> f32 {
    let elapsed = ui.input(|i| i.time - start) as f32;
    let t = (elapsed / duration).clamp(0., 1.);
    if t < 1. {
        ui.ctx().request_repaint();
    }
    1. - (1. - t).powi(3)
}

#[derive(Clone, Copy)]
struct Page {
    value: Id,
    frame: u64,
    start: Option<f64>,
}

// Move the incoming content and its hit targets together. Never replay an
// entrance on first paint or after an ancestor hid this view.
pub(crate) fn page(ui: &mut Ui, key: impl Hash, value: impl Hash, offset: Vec2) -> Vec2 {
    let key = ui.make_persistent_id(key);
    let value = Id::new(value);
    let frame = ui.ctx().cumulative_frame_nr();
    let previous = ui.data(|d| d.get_temp::<Page>(key));
    let mut start = previous.filter(|p| p.frame + 1 >= frame).and_then(|p| {
        if p.value == value {
            p.start
        } else {
            enabled(ui).then(|| ui.input(|i| i.time))
        }
    });
    let t = start.map_or(1., |time| progress(ui, time, 0.165));
    if t >= 1. {
        start = None;
    }
    let page = Page {
        value,
        frame,
        start,
    };
    ui.data_mut(|d| d.insert_temp(key, page));
    if start.is_none() {
        return Vec2::ZERO;
    }
    ui.multiply_opacity(0.32 + 0.68 * t);
    (offset * (1. - t)).round_to_pixels(ui.ctx().pixels_per_point())
}
