//! Geometry for the transparent native title bar. Never use screen coordinates
//! or infer the position of system controls from a capture of the window.
use crate::spacing as sp;
use egui::{Context, Id};
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSButton, NSTitlebarSeparatorStyle, NSToolbar, NSToolbarDisplayMode, NSView, NSWindowButton,
    NSWindowToolbarStyle,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[derive(Clone, Copy)]
pub(crate) struct Controls {
    pub right: f32,
    pub row_height: f32,
    pub center_y: Option<f32>,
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

pub(crate) fn configure_titlebar(handle: &impl HasWindowHandle) {
    with_view(handle, |view| {
        let Some(window) = view.window() else { return };
        // AppKit places the standard buttons. The transparent toolbar leaves
        // drawing and hit testing of the other controls to the content view.
        let toolbar = NSToolbar::new(view.into());
        toolbar.setDisplayMode(NSToolbarDisplayMode::IconOnly);
        window.setToolbarStyle(NSWindowToolbarStyle::Unified);
        window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
        window.setToolbar(Some(&toolbar));
    });
}

// The transparent native toolbar can take a drag before egui sees the
// movement threshold. Disable window movement on hover, through mouse-up.
pub(crate) fn sync_window_drag(frame: &eframe::Frame, suspended: &mut bool, reserved: bool) {
    if *suspended == reserved {
        return;
    }
    with_view(frame, |view| {
        let Some(window) = view.window() else { return };
        // Only undo our own suspension. AppKit can lock movement during full screen.
        if reserved && !window.isMovable() {
            return;
        }
        window.setMovable(!reserved);
        *suspended = reserved;
    });
}

// AppKit lays the buttons out again on resize. Move the native group as a unit
// from its current origin, preserving the system spacing and hit regions.
fn align_buttons(view: &NSView, buttons: [&NSButton; 3], scale: f32) {
    let close = buttons[0];
    let bounds = view.bounds();
    let mut target = view.convertRect_fromView(close.bounds(), Some(close));
    let x = f64::from((sp::RAIL_INSET + sp::ROW_INSET + sp::TREE_ICON / 2.) * scale);
    let y = f64::from((sp::WINDOW_INSET + sp::BAR / 2.) * scale);
    target.origin.x = bounds.origin.x + x - target.size.width / 2.;
    target.origin.y = bounds.origin.y
        + if view.isFlipped() {
            y
        } else {
            bounds.size.height - y
        }
        - target.size.height / 2.;
    // SAFETY: The window owns the attached button hierarchy while we lay it
    // out synchronously on the AppKit main thread.
    let Some(parent) = (unsafe { close.superview() }) else {
        return;
    };
    let destination = view.convertRect_toView(target, Some(&parent));
    let origin = close.frame().origin;
    let dx = destination.origin.x - origin.x;
    let dy = destination.origin.y - origin.y;
    if dx.abs() < 0.25 && dy.abs() < 0.25 {
        return;
    }
    let frames = buttons.map(|button| button.frame());
    let room = parent.bounds();
    // Leave a different native layout intact during full-screen transitions
    // or when zoom would push a button outside its parent.
    if frames.iter().any(|r| {
        r.origin.x + dx < room.origin.x
            || r.origin.y + dy < room.origin.y
            || r.origin.x + dx + r.size.width > room.origin.x + room.size.width
            || r.origin.y + dy + r.size.height > room.origin.y + room.size.height
    }) {
        return;
    }
    for (button, frame) in buttons.into_iter().zip(frames) {
        let mut point = frame.origin;
        point.x += dx;
        point.y += dy;
        button.setFrameOrigin(point);
    }
}

fn fallback(scale: f32) -> Controls {
    // If AppKit has temporarily hidden the buttons (e.g. during sharing),
    // reserve the leading cluster without moving the rest of the header.
    Controls {
        right: sp::ceil_to_grid(sp::WINDOW_CONTROLS_WIDTH / scale),
        row_height: sp::WINDOW_INSET + sp::BAR,
        center_y: None,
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
            let buttons = [
                NSWindowButton::CloseButton,
                NSWindowButton::MiniaturizeButton,
                NSWindowButton::ZoomButton,
            ]
            .map(|kind| window.standardWindowButton(kind));
            if let [Some(close), Some(mini), Some(zoom)] = &buttons {
                align_buttons(view, [close, mini, zoom], scale);
            }
            for button in buttons.into_iter().flatten() {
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
                let x = rect.origin.x - bounds.origin.x;
                right = right.max(x + rect.size.width);
                layout.center_y = Some((y + rect.size.height * 0.5) as f32 / scale);
                bottom = bottom.max(y + rect.size.height);
            }
            if right > 0. && right < bounds.size.width * 0.5 {
                layout.right = sp::ceil_to_grid(right as f32 / scale);
            }
            if safe > 0. && safe < bounds.size.height * 0.5 {
                layout.row_height = layout.row_height.max(sp::ceil_to_grid(safe as f32 / scale));
            }
            layout.row_height = layout
                .row_height
                .max(sp::ceil_to_grid(bottom as f32 / scale + sp::CONTROL_GAP));
        });
    }
    ctx.data_mut(|d| d.insert_temp(Id::new("native-controls"), layout));
}

pub(crate) fn controls(ctx: &Context) -> Controls {
    ctx.data(|d| d.get_temp(Id::new("native-controls")))
        .unwrap_or_else(|| fallback(ctx.zoom_factor()))
}
