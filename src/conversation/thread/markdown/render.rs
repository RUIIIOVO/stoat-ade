//! Render untrusted transcript fragments locally, off the UI thread.
use egui::{Color32, ColorImage, Context, Id, TextureHandle, TextureOptions, Ui, Vec2};
use resvg::{tiny_skia, usvg};
use std::sync::{Arc, LazyLock, OnceLock, Weak, mpsc};

#[derive(Clone, Copy, Hash)]
pub(super) enum Kind {
    Math { inline: bool, ink: Color32 },
    Mermaid { dark: bool },
}

#[derive(Clone)]
pub(super) struct Picture {
    pub texture: TextureHandle,
    pub size: Vec2,
}

type Slot = OnceLock<Option<Picture>>;
type Cache = egui::cache::FramePublisher<Id, Arc<Slot>>;

struct Job {
    source: String,
    kind: Kind,
    size: f32,
    ctx: Context,
    slot: Weak<Slot>,
}

static WORKER: LazyLock<mpsc::SyncSender<Job>> = LazyLock::new(|| {
    let (tx, rx) = mpsc::sync_channel::<Job>(64);
    std::thread::Builder::new()
        .name("stoat-markdown".into())
        .stack_size(8 << 20)
        .spawn(move || {
            for job in rx {
                let Some(slot) = job.slot.upgrade() else {
                    continue;
                };
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.render()))
                        .ok()
                        .flatten();
                let _ = slot.set(result);
                job.ctx.request_repaint();
            }
        })
        .expect("start Markdown renderer");
    tx
});

pub(super) fn picture(ui: &Ui, source: &str, kind: Kind, size: f32) -> Option<Picture> {
    let source = source.trim();
    let limit = match kind {
        Kind::Math { .. } => 8192,
        Kind::Mermaid { .. } => 32768,
    };
    if source.is_empty() || source.len() > limit {
        return None;
    }
    let key = Id::new(("markdown-picture", source, kind, size.to_bits()));
    let slot = ui.memory_mut(|mem| {
        let cache = mem.caches.cache::<Cache>();
        let slot = if let Some(slot) = cache.get(&key) {
            slot.clone()
        } else {
            let slot = Arc::new(Slot::new());
            WORKER
                .try_send(Job {
                    source: source.into(),
                    kind,
                    size,
                    ctx: ui.ctx().clone(),
                    slot: Arc::downgrade(&slot),
                })
                .ok()?;
            slot
        };
        cache.set(key, slot.clone());
        Some(slot)
    })?;
    slot.get()?.clone()
}

impl Job {
    fn render(&self) -> Option<Picture> {
        let (pixels, scale) = match self.kind {
            Kind::Math { inline, ink } => (math(&self.source, self.size, inline, ink)?, 2.0),
            Kind::Mermaid { dark } => diagram(&self.source, dark)?,
        };
        let size = Vec2::new(pixels.width() as f32, pixels.height() as f32) / scale;
        let image = ColorImage::from_rgba_premultiplied(
            [pixels.width() as usize, pixels.height() as usize],
            pixels.data(),
        );
        Some(Picture {
            texture: self
                .ctx
                .load_texture("markdown", image, TextureOptions::LINEAR),
            size,
        })
    }
}

fn math(source: &str, size: f32, inline: bool, ink: Color32) -> Option<tiny_skia::Pixmap> {
    use ratex_types::{color::Color, math_style::MathStyle};
    let ast = ratex_parser::parser::parse(source).ok()?;
    let [r, g, b, a] = ink.to_srgba_unmultiplied().map(|v| f32::from(v) / 255.);
    let style = if inline {
        MathStyle::Text
    } else {
        MathStyle::Display
    };
    let options = ratex_layout::LayoutOptions::default()
        .with_style(style)
        .with_color(Color::new(r, g, b, a));
    let layout = ratex_layout::layout(&ast, &options);
    ratex_layout::validate_layout(&layout).ok()?;
    let list = ratex_layout::to_display_list(&layout);
    if list.width * f64::from(size) > 2044. || (list.height + list.depth) * f64::from(size) > 1020.
    {
        return None;
    }
    let png = ratex_render::render_to_png(
        &list,
        &ratex_render::RenderOptions {
            font_size: size,
            padding: 2.,
            device_pixel_ratio: 2.,
            background_color: Color::new(0., 0., 0., 0.),
            ..Default::default()
        },
    )
    .ok()?;
    tiny_skia::Pixmap::decode_png(&png).ok()
}

fn diagram(source: &str, dark: bool) -> Option<(tiny_skia::Pixmap, f32)> {
    use mermaid_rs_renderer::{
        LayoutConfig, Theme, compute_layout, parse_mermaid_strict, render_svg,
    };
    static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        db.set_sans_serif_family(if cfg!(target_os = "macos") {
            "Helvetica"
        } else if cfg!(windows) {
            "Arial"
        } else {
            "DejaVu Sans"
        });
        Arc::new(db)
    });
    if source.lines().count() > 512 {
        return None;
    }
    let graph = parse_mermaid_strict(source).ok()?.graph;
    if graph.nodes.len() > 256 || graph.edges.len() > 512 {
        return None;
    }
    let mut theme = if dark { Theme::dark() } else { Theme::modern() };
    theme.background = "none".into();
    theme.font_family = "Arial, PingFang SC, Microsoft YaHei, Noto Sans CJK SC, sans-serif".into();
    let config = LayoutConfig::default();
    let layout = compute_layout(&graph, &theme, &config);
    let svg = render_svg(&layout, &theme, &config);
    let options = usvg::Options {
        fontdb: FONTS.clone(),
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            resolve_data: Box::new(|_, _, _| None),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(&svg, &options).ok()?;
    let (w, h) = (tree.size().width(), tree.size().height());
    let scale = 2_f32
        .min(4096. / w.max(h))
        .min((4_000_000. / (w * h)).sqrt());
    if scale < 0.25 || !scale.is_finite() {
        return None;
    }
    let mut pixels = tiny_skia::Pixmap::new((w * scale).ceil() as u32, (h * scale).ceil() as u32)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixels.as_mut(),
    );
    Some((pixels, scale))
}

#[test]
fn formula_and_flowchart_produce_pixels_in_each_theme() {
    for dark in [false, true] {
        let ink = if dark { Color32::WHITE } else { Color32::BLACK };
        for (source, inline) in [("E=mc^2", true), (r"\frac{1}{2}", false)] {
            let image = math(source, 16., inline, ink).unwrap();
            assert!(image.pixels().iter().any(|pixel| pixel.alpha() > 0));
        }
        let (image, scale) = diagram("flowchart LR\n A[开始] --> B[结束]", dark).unwrap();
        assert!(scale > 0. && image.width() > image.height());
    }
}
