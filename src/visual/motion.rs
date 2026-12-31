//! Short, non-blocking transitions. Keep animation state out of the saved workspace.
use egui::{Id, Ui, Vec2, emath::GuiRounding};
use std::hash::Hash;

pub(crate) const SIDEBAR_SLIDE_SECONDS: f32 = 0.19;

pub(crate) fn enabled(ui: &Ui) -> bool {
    ui.style().animation_time > 0. && !reduce_motion()
}

pub(crate) fn reduce_motion() -> bool {
    #[cfg(target_os = "macos")]
    if objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() {
        return true;
    }
    false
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

// A hidden page should not replay its entrance when its parent returns.
fn page_time(ui: &Ui, key: impl Hash, value: impl Hash, seconds: f32) -> f32 {
    let key = ui.make_persistent_id(key);
    let value = Id::new(value);
    let frame = ui.ctx().cumulative_frame_nr();
    let now = ui.input(|i| i.time);
    let previous = ui.data(|d| d.get_temp::<Page>(key));
    let mut start = previous.filter(|p| p.frame + 1 >= frame).and_then(|p| {
        // Finish the current transition rather than flashing on rapid switches.
        p.start.or_else(|| (p.value != value).then_some(now))
    });
    let t = match start {
        Some(time) if enabled(ui) => ((now - time) as f32 / seconds).clamp(0., 1.),
        _ => 1.,
    };
    if t < 1. {
        ui.ctx().request_repaint();
    } else {
        start = None;
    }
    ui.data_mut(|d| {
        d.insert_temp(
            key,
            Page {
                value,
                frame,
                start,
            },
        )
    });
    t
}

/// Workspace and settings content fade at their final coordinates.
pub(crate) fn content_opacity(ui: &Ui, key: impl Hash, value: impl Hash) -> f32 {
    let t = page_time(ui, key, value, SIDEBAR_SLIDE_SECONDS);
    0.35 + 0.65 * egui::emath::easing::quadratic_in_out(t)
}

// The top-level transition between settings and workspace moves the whole page.
pub(crate) fn page(ui: &mut Ui, key: impl Hash, value: impl Hash, offset: Vec2) -> Vec2 {
    let t = page_time(ui, key, value, 0.165);
    let remaining = (1. - t).powi(3);
    ui.multiply_opacity(1. - 0.68 * remaining);
    (offset * remaining).round_to_pixels(ui.ctx().pixels_per_point())
}
