//! Geometry for the transparent native title bar. Never use screen coordinates
//! or infer the position of system controls from a capture of the window.
use crate::spacing as sp;
use egui::{Context, Id};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSView, NSWindowButton};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[derive(Clone, Copy)]
pub(crate) struct Controls {
    pub right: f32,
    pub row_height: f32,
}

fn with_view(handle: &impl HasWindowHandle, f: impl FnOnce(&NSView)) {
    if MainThreadMarker::new().is_none() {
        return;
    }
    let Ok(handle) = handle.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(native) = handle.as_raw() else {
        return;
    };
    // SAFETY: AppKit handles point to a live NSView. Only borrow it on the
    // main thread, while the original window handle is held.
    let view = unsafe { native.ns_view.cast::<NSView>().as_ref() };
    f(view);
}

fn grid(value: f32) -> f32 {
    (value / sp::DETAIL_GAP).ceil() * sp::DETAIL_GAP
}

fn fallback(scale: f32) -> Controls {
    // If AppKit has temporarily hidden the buttons (e.g. during sharing),
    // reserve the leading cluster without moving the rest of the header.
    Controls {
        right: grid(80. / scale),
        row_height: grid(sp::SECTION_GAP / scale),
    }
}

pub(crate) fn update(ctx: &Context, frame: &eframe::Frame) {
    let scale = ctx.zoom_factor();
    let mut layout = fallback(scale);
    if ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)) {
        layout.right = 0.;
        layout.row_height = 0.;
    } else {
        with_view(frame, |view| {
            let Some(window) = view.window() else { return };
            let bounds = view.bounds();
            // Keep the entire native row above the sidebar header, even when
            // sharing hides the traffic lights. Only a collapsed rail needs x.
            let top_of = |origin: f64, height: f64| {
                if view.isFlipped() {
                    origin - bounds.origin.y
                } else {
                    bounds.origin.y + bounds.size.height - origin - height
                }
            };
            let content = view.convertRect_fromView(window.contentLayoutRect(), None);
            let safe = top_of(content.origin.y, content.size.height);
            let mut right = 0_f64;
            let mut bottom = 0_f64;
            for kind in [
                NSWindowButton::CloseButton,
                NSWindowButton::MiniaturizeButton,
                NSWindowButton::ZoomButton,
            ] {
                let Some(button) = window.standardWindowButton(kind) else {
                    continue;
                };
                // Hidden buttons still describe the row replaced by the sharing indicator.
                let rect = view.convertRect_fromView(button.bounds(), Some(&button));
                let y = top_of(rect.origin.y, rect.size.height);
                if rect.size.width <= 0.
                    || rect.size.height <= 0.
                    || y < 0.
                    || y > f64::from(sp::BAR)
                {
                    continue;
                }
                right = right.max(rect.origin.x + rect.size.width - bounds.origin.x);
                bottom = bottom.max(y + rect.size.height);
            }
            if right > 0. && right < bounds.size.width * 0.5 {
                layout.right = grid(right as f32 / scale);
            }
            if safe > 0. && safe < bounds.size.height * 0.5 {
                layout.row_height = grid(safe as f32 / scale);
            }
            layout.row_height = layout
                .row_height
                .max(grid(bottom as f32 / scale + sp::CONTROL_GAP));
        });
    }
    ctx.data_mut(|d| d.insert_temp(Id::new("native-controls"), layout));
}

pub(crate) fn controls(ctx: &Context) -> Controls {
    ctx.data(|d| d.get_temp(Id::new("native-controls")))
        .unwrap_or_else(|| fallback(ctx.zoom_factor()))
}
