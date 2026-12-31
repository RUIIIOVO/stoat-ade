#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod app;
mod controls;
mod conversation;
mod dialog;
mod layout;
#[cfg(target_os = "macos")]
mod macos;
mod phone;
mod settings;
mod spacing;
mod transcripts;
mod visual;
mod workspace;

fn main() -> eframe::Result {
    let viewport = egui::ViewportBuilder::default()
        .with_title("Stoat")
        .with_inner_size([1440., 900.])
        .with_min_inner_size([560., 420.])
        .with_icon(visual::app_icon());
    #[cfg(target_os = "macos")]
    let viewport = viewport
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false);
    #[cfg(debug_assertions)]
    let viewport = if let Ok(position) = std::env::var("STOAT_WINDOW_POSITION")
        && let Some((x, y)) = position.split_once(',')
        && let (Ok(x), Ok(y)) = (x.trim().parse::<f32>(), y.trim().parse::<f32>())
        && x.is_finite()
        && y.is_finite()
    {
        viewport.with_position([x, y])
    } else {
        viewport
    };
    #[cfg(debug_assertions)]
    let viewport = if let Ok(size) = std::env::var("STOAT_WINDOW_SIZE")
        && let Some((w, h)) = size.split_once(',')
        && let (Ok(w), Ok(h)) = (w.parse::<u16>(), h.parse::<u16>())
    {
        viewport.with_inner_size([w as f32, h as f32])
    } else {
        viewport
    };
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "Stoat",
        options,
        Box::new(|cc| Ok(Box::new(app::Window::new(cc)))),
    )
}
