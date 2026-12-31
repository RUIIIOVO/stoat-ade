//! Native equivalents of the shared design tokens and the Kubai symbol sheet.

mod colors;
pub(crate) mod motion;
#[cfg(target_os = "macos")]
pub(crate) mod shaped;

use crate::spacing as sp;
use egui::{
    Color32, ColorImage, Context, FontData, FontDefinitions, FontFamily, FontId, Id, Painter, Pos2,
    Rect, Stroke, TextStyle, TextureHandle, TextureOptions, Vec2,
};
use resvg::{tiny_skia, usvg};
use std::sync::{Arc, OnceLock};

include!(concat!(env!("OUT_DIR"), "/icons.rs"));

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub canvas: Color32,
    pub surface: Color32,
    pub panel: Color32,
    pub soft: Color32,
    pub ink: Color32,
    pub muted: Color32,
    pub subtle: Color32,
    pub primary: Color32,
    pub on_primary: Color32,
    pub primary_hover: Color32,
    pub primary_pressed: Color32,
    pub accent: Color32,
    pub focus: Color32,
    pub danger: Color32,
    pub danger_hover: Color32,
    pub on_danger: Color32,
    pub selected: Color32,
    pub message: Color32,
    pub positive: Color32,
    pub negative: Color32,
    pub done: Color32,
    pub error: Color32,
    pub waiting: Color32,
    pub claude: Color32,
    pub line: Color32,
    pub outline: Color32,
    pub hover: Color32,
}

impl Palette {
    pub fn primary_fill(&self, response: &egui::Response) -> Color32 {
        if response.is_pointer_button_down_on() {
            self.primary_pressed
        } else {
            self.primary
                .lerp_to_gamma(self.primary_hover, hover(response))
        }
    }
}

pub fn palette(ctx: &Context) -> Palette {
    theme(ctx.style().visuals.dark_mode)
}

pub fn theme(dark: bool) -> Palette {
    let color = |pair: [u32; 2]| {
        let [_, r, g, b] = pair[usize::from(dark)].to_be_bytes();
        Color32::from_rgb(r, g, b)
    };
    let muted = color(colors::MUTED);
    Palette {
        canvas: color(colors::CANVAS),
        surface: color(colors::SURFACE),
        panel: color(colors::PANEL),
        soft: color(colors::SOFT),
        ink: color(colors::INK),
        muted,
        subtle: color(colors::SUBTLE),
        primary: color(colors::PRIMARY),
        on_primary: color(colors::ON_PRIMARY),
        primary_hover: color(colors::PRIMARY_HOVER),
        primary_pressed: color(colors::PRIMARY_PRESSED),
        accent: color(colors::ACCENT),
        focus: color(colors::FOCUS),
        selected: color(colors::SELECTED),
        message: color(colors::MESSAGE),
        danger: color(colors::DANGER),
        danger_hover: color(colors::DANGER_HOVER),
        on_danger: color(colors::ON_DANGER),
        positive: color(colors::POSITIVE),
        negative: color(colors::NEGATIVE),
        done: color(colors::STATUS_DONE),
        error: color(colors::STATUS_ERROR),
        waiting: color(colors::STATUS_WAITING),
        claude: color(colors::CLAUDE),
        line: muted.gamma_multiply(colors::LINE_ALPHA),
        outline: muted.gamma_multiply(colors::OUTLINE_ALPHA),
        hover: muted.gamma_multiply(colors::HOVER_ALPHA),
    }
}

/// The hit areas meet, but adjacent backgrounds retain a visible gap.
pub fn list_highlight(row: Rect) -> Rect {
    row.shrink2(egui::vec2(0., sp::LIST_ROW_GAP / 2.))
}

#[derive(Clone, Copy)]
pub enum SelectionMotion {
    Slide,
    Follow,
}

/// Positions are relative to scroll content. Each list owns one background.
#[derive(Clone, Copy)]
struct SelectionSlide {
    selected: Id,
    from: f32,
    to: f32,
    velocity: f32,
    started: f64,
    frame: u64,
}
impl SelectionSlide {
    // A critically damped step settles to within 1% in about 150 ms.
    const RATE: f32 = 44.;

    fn sample(&self, now: f64, motion: SelectionMotion) -> (f32, f32) {
        let dt = (now - self.started).max(0.) as f32;
        let offset = self.from - self.to;
        match motion {
            SelectionMotion::Slide => {
                let t = (dt / motion::SIDEBAR_SLIDE_SECONDS).min(1.);
                (self.to + offset * (1. - t).powi(3), 0.)
            }
            SelectionMotion::Follow => {
                let decay = (-Self::RATE * dt).exp();
                let step = (self.velocity + Self::RATE * offset) * dt;
                (
                    self.to + (offset + step) * decay,
                    (self.velocity - Self::RATE * step) * decay,
                )
            }
        }
    }
}

pub fn selection_background(
    ui: &egui::Ui,
    layer: egui::layers::ShapeIdx,
    selected: Id,
    rect: Rect,
    color: Color32,
    motion: SelectionMotion,
) {
    let key = ui.make_persistent_id("selection-slide");
    let now = ui.input(|i| i.time);
    let frame = ui.ctx().cumulative_frame_nr();
    let top = rect.top() - ui.max_rect().top();
    let mut slide = ui
        .data(|d| d.get_temp::<SelectionSlide>(key))
        .unwrap_or(SelectionSlide {
            selected,
            from: top,
            to: top,
            velocity: 0.,
            started: now,
            frame,
        });
    if slide.frame + 1 < frame || !motion::enabled(ui) {
        slide.from = top;
        slide.velocity = 0.;
        slide.selected = selected;
    } else if slide.selected != selected {
        let (y, velocity) = slide.sample(now, motion);
        let travel = ui.clip_rect().height().max(0.);
        slide.from = y.clamp(top - travel, top + travel);
        // Carry forward only velocity toward the new target, capped to avoid overshoot.
        let limit = (top - slide.from) * SelectionSlide::RATE;
        slide.velocity = velocity.clamp(limit.min(0.), limit.max(0.));
        slide.started = now;
        slide.selected = selected;
    } else {
        // Follow the selected row when an ancestor or a sibling folds.
        slide.from += top - slide.to;
    }
    slide.to = top;
    slide.frame = frame;
    let offset = slide.sample(now, motion).0 - top;
    ui.data_mut(|d| d.insert_temp(key, slide));
    if offset.abs() > 0.05 {
        ui.ctx().request_repaint();
    }
    ui.painter().set(
        layer,
        egui::Shape::rect_filled(
            rect.translate(egui::vec2(0., offset)),
            sp::CHOICE_RADIUS,
            color,
        ),
    );
}

/// Animate only paint, never the hit box or the action itself.
pub fn fade(ctx: &Context, id: Id, active: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id.with("hover-fade"), active, 0.145, |t| {
        t * t * (3. - 2. * t)
    })
}
pub fn hover(r: &egui::Response) -> f32 {
    fade(&r.ctx, r.id, r.enabled() && (r.hovered() || r.has_focus()))
}

/// A returning control can have the same ID as the last time it was visible.
/// Discard the old hover and focus transitions without affecting its neighbors.
pub(crate) fn reset_interaction(ctx: &Context, id: Id) {
    ctx.animate_bool_with_time(id.with("hover-fade"), false, 0.);
    ctx.animate_bool_with_time(id.with("focus"), false, 0.);
}

// Focus changes immediately. Only its paint transitions, using a separate
// animation per widget so a quick reversal continues from the current shade.
pub fn focus_amount(response: &egui::Response) -> f32 {
    let ctx = &response.ctx;
    let focused = response.has_focus();
    if ctx.style().animation_time == 0. {
        return if focused { 1. } else { 0. };
    }
    const FOCUS_SECONDS: f32 = 0.16;
    ctx.animate_bool_with_time_and_easing(response.id.with("focus"), focused, FOCUS_SECONDS, |t| {
        t * t * (3. - 2. * t)
    })
}

pub fn field_outline(ui: &egui::Ui, rect: Rect, response: &egui::Response, rest: Color32) {
    let amount = focus_amount(response);
    let active = palette(ui.ctx()).focus;
    let painter = ui.painter();
    if amount > 0. {
        painter.rect_stroke(
            rect,
            sp::RADIUS,
            (2., active.gamma_multiply(0.12 * amount)),
            egui::StrokeKind::Outside,
        );
    }
    painter.rect_stroke(
        rect,
        sp::RADIUS,
        (1., rest.lerp_to_gamma(active, amount)),
        egui::StrokeKind::Inside,
    );
}

pub enum Chevron {
    Menu,
    Disclosure,
}

/// Rotate the same stroke around the optical center, including on reversal.
pub fn chevron(p: &Painter, id: Id, center: Pos2, kind: Chevron, open: bool, color: Color32) {
    let progress = p.ctx().animate_bool_with_time_and_easing(
        id.with("chevron"),
        open,
        p.ctx().style().animation_time,
        |t| t * t * (3. - 2. * t),
    );
    let angle = match kind {
        Chevron::Menu => progress * std::f32::consts::PI,
        Chevron::Disclosure => (progress - 1.) * std::f32::consts::FRAC_PI_2,
    };
    let rot = egui::emath::Rot2::from_angle(angle);
    let points =
        [Vec2::new(-4., -2.), Vec2::new(0., 2.), Vec2::new(4., -2.)].map(|v| center + rot * v);
    p.add(egui::Shape::line(points.to_vec(), (1.5, color)));
}
pub fn tint(r: &egui::Response, color: Color32) -> Color32 {
    color.gamma_multiply(hover(r))
}

// Center the macOS 14 pt glyphs on their ink instead of their line box.
pub const OPTICAL_Y: f32 = if cfg!(target_os = "macos") { -1. } else { 0. };

fn input_margin() -> egui::Margin {
    egui::Margin {
        left: 0,
        right: 0,
        top: 0,
        bottom: (-2. * OPTICAL_Y) as i8,
    }
}

pub fn edit_line(ui: &mut egui::Ui, inner: Rect, editor: egui::TextEdit<'_>) -> egui::Response {
    ui.place(
        inner,
        editor
            .frame(false)
            .margin(input_margin())
            .font(FontId::proportional(14.))
            .vertical_align(egui::Align::Center)
            .text_color(palette(ui.ctx()).ink)
            .desired_width(inner.width())
            .min_size(inner.size()),
    )
}

/// egui adds the stroke to its margin. Count it inside the specified inset
/// so the outer edges and the columns remain on the same grid.
pub fn popup_frame(style: &egui::Style, inset: f32) -> egui::Frame {
    let frame = egui::Frame::popup(style);
    let pad = (inset - frame.stroke.width).max(0.) as i8;
    frame.inner_margin(pad)
}

/// Brighten the glyph without painting a second background over the row.
pub fn row_action(
    p: &Painter,
    center: Pos2,
    glyph: &str,
    hover: f32,
    visibility: f32,
    c: &Palette,
) {
    if visibility <= 0. {
        return;
    }
    let color = c
        .muted
        .lerp_to_gamma(c.ink, hover)
        .gamma_multiply(visibility);
    if glyph == "more-horizontal" {
        for x in [-4.5, 0., 4.5] {
            p.circle_filled(center + egui::vec2(x, 0.), 1.2, color);
        }
    } else {
        icon(p, center, glyph, 16., color);
    }
}

pub fn apply(ctx: &Context) {
    let p = palette(ctx);
    if ctx.style().visuals.panel_fill == p.panel {
        return;
    }
    ctx.style_mut(|s| {
        s.animation_time = 0.12;
        // Keep the expanded handle outside the content even while dragging.
        s.spacing.scroll = egui::style::ScrollStyle {
            bar_width: sp::SCROLL_HANDLE,
            floating_width: sp::GRID_UNIT,
            floating_allocated_width: sp::SCROLL_HANDLE + sp::SCROLL_GAP,
            bar_inner_margin: sp::SCROLL_GAP,
            active_background_opacity: 0.,
            interact_background_opacity: 0.,
            active_handle_opacity: 0.34,
            interact_handle_opacity: 0.62,
            ..egui::style::ScrollStyle::floating()
        };
        s.spacing.item_spacing = egui::vec2(sp::CONTROL_GAP, sp::DETAIL_GAP);
        s.spacing.button_padding = egui::vec2(sp::ROW_INSET, sp::DETAIL_GAP);
        s.spacing.interact_size = egui::Vec2::splat(sp::HIT);
        s.spacing.menu_margin = egui::Margin::same((sp::MENU_INSET - 1.) as i8);
        s.text_styles.extend([
            (TextStyle::Small, FontId::proportional(12.)),
            (TextStyle::Body, FontId::proportional(14.)),
            (TextStyle::Button, FontId::proportional(14.)),
            (TextStyle::Monospace, FontId::monospace(14.)),
            (TextStyle::Heading, FontId::proportional(18.)),
        ]);

        let v = &mut s.visuals;
        v.panel_fill = p.panel;
        v.window_fill = p.surface;
        v.window_corner_radius = sp::RADIUS_DIALOG.into();
        v.menu_corner_radius = sp::MENU_RADIUS.into();
        v.window_stroke = Stroke::new(1.0_f32, p.line);
        v.window_shadow = egui::epaint::Shadow {
            offset: [0, 4],
            blur: 16,
            spread: 0,
            color: Color32::from_black_alpha(if v.dark_mode { 34 } else { 14 }),
        };
        v.popup_shadow = v.window_shadow;
        v.weak_text_color = Some(p.muted);
        v.faint_bg_color = p.soft;
        v.extreme_bg_color = p.canvas;
        v.text_edit_bg_color = Some(p.surface);
        v.code_bg_color = p.soft;
        v.hyperlink_color = p.accent;
        v.text_cursor.stroke = Stroke::new(1.5_f32, p.accent);
        v.selection.bg_fill = p.selected;
        v.selection.stroke = Stroke::new(1.0_f32, p.focus);
        v.warn_fg_color = p.waiting;
        v.error_fg_color = p.negative;

        let widgets = &mut v.widgets;
        for (w, fill, border) in [
            (&mut widgets.noninteractive, p.surface, p.line),
            (&mut widgets.inactive, p.soft, p.outline),
            (&mut widgets.hovered, p.surface.blend(p.hover), p.outline),
            (&mut widgets.active, p.selected, p.accent),
            (&mut widgets.open, p.selected, p.accent),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0_f32, border);
            w.fg_stroke = Stroke::new(1.0_f32, p.ink);
            w.corner_radius = sp::RADIUS.into();
            w.expansion = 0.;
        }
    });
}

// Keep a single copy of each system font across egui contexts and DPI changes.
// FontData::from_owned would copy the entire CJK collection when rebuilding the atlas.
struct Face {
    bytes: Arc<Vec<u8>>,
    index: u32,
}

struct SystemFonts {
    primary: [Option<Face>; 5],
    korean_bold: Option<Face>,
    fallback: Vec<(&'static str, Face)>,
}

#[cfg(not(target_os = "macos"))]
fn system_face(
    source: &font_kit::source::SystemSource,
    families: &[&str],
    bold: bool,
) -> Option<Face> {
    use font_kit::{family_name::FamilyName, handle::Handle, properties::Properties};
    let names: Vec<_> = families
        .iter()
        .map(|s| FamilyName::Title((*s).into()))
        .collect();
    let mut properties = Properties::new();
    if bold {
        properties.weight(font_kit::properties::Weight::BOLD);
    }
    let font = source.select_best_match(&names, &properties).ok()?;
    let (bytes, index) = match font {
        Handle::Path { path, font_index } => (Arc::new(std::fs::read(path).ok()?), font_index),
        Handle::Memory { bytes, font_index } => (bytes, font_index),
    };
    Some(Face { bytes, index })
}

#[cfg(not(target_os = "macos"))]
fn system_fonts() -> SystemFonts {
    let source = font_kit::source::SystemSource::new();
    let latin = &["Segoe UI", "Inter", "Noto Sans", "DejaVu Sans"];

    let cjk = &[
        "PingFang SC",
        "Microsoft YaHei",
        "Microsoft JhengHei",
        "Noto Sans CJK SC",
        "Noto Sans SC",
        "Heiti SC",
        "SimHei",
        "WenQuanYi Micro Hei",
    ];
    let symbols = system_face(
        &source,
        &["Segoe UI Symbol", "Noto Sans Symbols 2", "DejaVu Sans"],
        false,
    );
    let korean = &[
        "Malgun Gothic",
        "Noto Sans CJK KR",
        "Noto Sans KR",
        "NanumGothic",
    ];
    let groups: &[&[&str]] = &[
        korean,
        &["Yu Gothic", "Meiryo", "Noto Sans CJK JP", "Noto Sans JP"],
        &["Nirmala UI"],
        &["Leelawadee UI"],
        &["Ebrima"],
        &["Myanmar Text"],
        &["Microsoft Himalaya"],
        &["Arial", "DejaVu Sans"],
        &["Noto Sans Arabic"],
        &["Noto Sans Hebrew"],
        &["Noto Sans Armenian"],
        &["Noto Sans Georgian"],
        &["Noto Sans Ethiopic"],
        &["Noto Sans Devanagari"],
        &["Noto Sans Bengali"],
        &["Noto Sans Gurmukhi"],
        &["Noto Sans Gujarati"],
        &["Noto Sans Oriya"],
        &["Noto Sans Tamil"],
        &["Noto Sans Telugu"],
        &["Noto Sans Kannada"],
        &["Noto Sans Malayalam"],
        &["Noto Sans Sinhala"],
        &["Noto Sans Thai"],
        &["Noto Sans Khmer"],
        &["Noto Sans Lao"],
        &["Noto Sans Myanmar"],
        &["Noto Serif Tibetan"],
    ];
    SystemFonts {
        primary: [
            system_face(&source, latin, false),
            system_face(&source, cjk, false),
            symbols,
            system_face(&source, latin, true),
            system_face(&source, cjk, true),
        ],
        korean_bold: system_face(&source, korean, true),
        fallback: groups
            .iter()
            .filter_map(|names| system_face(&source, names, false).map(|face| (names[0], face)))
            .collect(),
    }
}

#[cfg(target_os = "macos")]
fn system_fonts() -> SystemFonts {
    // Core Text resolves the OS-specific asset directory. The position of the
    // Simplified Chinese face inside the collection varies between OS versions.
    let mut collections = std::collections::HashMap::new();
    let mut find = |name: &str| -> Option<Face> {
        let font = core_text::font::new_from_name(name, 14.0).ok()?;
        let path = font.url()?.to_path()?;
        // The regular and semibold PingFang faces share one large collection.
        let bytes = collections
            .entry(path.clone())
            .or_insert_with(|| std::fs::read(path).ok().map(Arc::new))
            .clone()?;
        let count = ttf_parser::fonts_in_collection(&bytes).unwrap_or(1);
        let index = (0..count).find(|&i| {
            ttf_parser::Face::parse(&bytes, i).is_ok_and(|face| {
                face.names().into_iter().any(|n| {
                    // Some Apple collections (including Korean) only store
                    // the ASCII PostScript name in a Macintosh name record.
                    n.name_id == ttf_parser::name_id::POST_SCRIPT_NAME
                        && (n.name == name.as_bytes() || n.to_string().as_deref() == Some(name))
                })
            })
        })?;
        Some(Face { bytes, index })
    };
    let latin = std::fs::read("/System/Library/Fonts/SFNS.ttf")
        .ok()
        .map(|bytes| Face {
            bytes: Arc::new(bytes),
            index: 0,
        });
    let fallback = [
        "ZapfDingbatsITC",
        "AppleSDGothicNeo-Regular",
        "HiraginoSans-W3",
        "HelveticaNeue",
        "GeezaPro",
        "ArialHebrew",
        "NotoSansArmenian-Regular",
        "KefaIII-Regular",
        "KohinoorDevanagari-Regular",
        "KohinoorBangla-Regular",
        "MuktaMahee-Regular",
        "KohinoorGujarati-Regular",
        "NotoSansOriya",
        "TamilSangamMN",
        "KohinoorTelugu-Regular",
        "NotoSansKannada-Regular",
        "MalayalamSangamMN",
        "SinhalaSangamMN",
        "Thonburi",
        "NotoSansMyanmar-Regular",
        "KhmerSangamMN",
        "LaoSangamMN",
        "Kailasa",
    ]
    .into_iter()
    .filter_map(|name| find(name).map(|face| (name, face)))
    .collect();
    SystemFonts {
        primary: [
            latin,
            find("PingFangSC-Regular").or_else(|| find("STHeitiSC-Light")),
            find("AppleSymbols"),
            find("HelveticaNeue-Bold"),
            find("PingFangSC-Semibold"),
        ],
        korean_bold: find("AppleSDGothicNeo-SemiBold"),
        fallback,
    }
}

pub fn install(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let mut insert = |name: &str, data: FontData, families: &[FontFamily]| {
        fonts
            .font_data
            .insert(name.into(), std::sync::Arc::new(data));
        for family in families {
            fonts
                .families
                .entry(family.clone())
                .or_default()
                .insert(0, name.into());
        }
    };
    static FACES: OnceLock<SystemFonts> = OnceLock::new();
    let faces = FACES.get_or_init(system_fonts);
    let [latin, cjk, symbols, bold, bold_cjk] = &faces.primary;
    let font = |face: &'static Face| FontData {
        index: face.index,
        ..FontData::from_static(&face.bytes)
    };
    for (name, face) in [("Symbols", symbols), ("CJK", cjk)] {
        if let Some(face) = face {
            insert(
                name,
                font(face),
                &[FontFamily::Proportional, FontFamily::Monospace],
            );
        }
    }
    if let Some(face) = latin {
        insert("UI", font(face), &[FontFamily::Proportional]);
    }
    insert(
        "JetBrains Mono",
        FontData::from_static(include_bytes!("../design/assets/JetBrainsMono-Regular.ttf")),
        &[FontFamily::Monospace],
    );
    let strong = FontFamily::Name("Strong".into());
    for (name, face) in [
        ("Korean Bold", &faces.korean_bold),
        ("CJK Bold", bold_cjk),
        ("UI Bold", bold),
    ] {
        if let Some(face) = face {
            insert(name, font(face), std::slice::from_ref(&strong));
        }
    }
    // Terminal prompts such as ❯ also appear in conversation snippets.
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .push("JetBrains Mono".into());
    // egui does not consult the OS fallback cascade. Append, so the new
    // faces cannot replace existing Latin, Chinese, symbol or code glyphs.
    for &(name, ref face) in &faces.fallback {
        fonts.font_data.insert(name.into(), Arc::new(font(face)));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push(name.into());
        }
    }
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    fonts.families.entry(strong).or_default().extend(fallback);
    ctx.set_fonts(fonts);
    apply(ctx);
}

pub fn app_icon() -> egui::IconData {
    // eframe replaces the bundle icon in the Dock at runtime. Keep the
    // transparent margins from the macOS app icon in that representation.
    #[cfg(target_os = "macos")]
    let png = include_bytes!("../assets/logo/macos/AppIcon.appiconset/icon_256x256@2x.png");
    #[cfg(not(target_os = "macos"))]
    let png = include_bytes!("../assets/logo/linux/hicolor/256x256/apps/stoat.png");
    eframe::icon_data::from_png_bytes(png).expect("embedded Stoat icon")
}

fn rasterize(name: &str, pixels: u32) -> Option<ColorImage> {
    if name == "stoat" {
        let logo =
            eframe::icon_data::from_png_bytes(include_bytes!("../design/assets/stoat.png")).ok()?;
        return Some(ColorImage::from_rgba_unmultiplied(
            [logo.width as usize, logo.height as usize],
            &logo.rgba,
        ));
    }
    let tree = usvg::Tree::from_str(svg(name)?, &usvg::Options::default()).ok()?;
    let scale = pixels as f32 / tree.size().width();
    let mut bitmap = tiny_skia::Pixmap::new(pixels, pixels)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut bitmap.as_mut(),
    );
    Some(ColorImage::from_rgba_premultiplied(
        [pixels as usize; 2],
        bitmap.data(),
    ))
}

/// Size is the design's SVG box in logical points. Rasterize once per backing scale.
/// A monochrome alpha mask can be reused for every hover, selection and theme.
pub fn icon(painter: &Painter, center: Pos2, name: &str, size: f32, color: Color32) {
    let ctx = painter.ctx();
    let scale = ctx.pixels_per_point();
    let pixels = (size * scale).round().clamp(1., 512.) as u32;
    let mut rect = Rect::from_center_size(center, Vec2::splat(pixels as f32 / scale));
    rect = rect.translate((rect.min.to_vec2() * scale).round() / scale - rect.min.to_vec2());
    if !painter.clip_rect().intersects(rect) {
        return;
    }
    let key = Id::new(("stoat.icon", name, pixels));
    let texture = ctx
        .data(|data| data.get_temp::<TextureHandle>(key))
        .unwrap_or_else(|| {
            let image = rasterize(name, pixels).unwrap_or_else(|| {
                debug_assert!(false, "invalid symbol {name}");
                rasterize("circle-alert", pixels).expect("embedded alert icon")
            });
            let texture = ctx.load_texture(name, image, TextureOptions::LINEAR);
            ctx.data_mut(|data| data.insert_temp(key, texture.clone()));
            texture
        });
    let tint = if name == "stoat" {
        Color32::WHITE
    } else {
        color
    };
    painter.image(
        texture.id(),
        rect,
        Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
        tint,
    );
}

pub fn agent(painter: &Painter, center: Pos2, name: &str, size: f32, active: bool) {
    let p = palette(painter.ctx());
    let (name, tint) = match (name, active) {
        (_, false) => (name, p.muted),
        ("pi", true) => ("pi-active", Color32::WHITE),
        ("claude", true) => (name, p.claude),
        (_, true) => (name, p.accent),
    };
    icon(painter, center, name, size, tint);
}

pub fn agent_option(
    painter: &Painter,
    id: Id,
    center: Pos2,
    name: &str,
    size: f32,
    selected: bool,
) {
    let weight = fade(painter.ctx(), id.with("agent-selected"), selected);
    let p = palette(painter.ctx());
    if name == "pi" {
        icon(
            painter,
            center,
            name,
            size,
            p.muted.gamma_multiply(1. - weight),
        );
        icon(
            painter,
            center,
            "pi-active",
            size,
            Color32::WHITE.gamma_multiply(weight),
        );
    } else {
        let accent = if name == "claude" { p.claude } else { p.accent };
        icon(
            painter,
            center,
            name,
            size,
            p.muted.lerp_to_gamma(accent, weight),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_symbols_have_visible_ink_at_both_scales() {
        let sprite = include_str!("../design/assets/icons.svg");
        let symbols = sprite
            .split("<symbol id=\"i-")
            .skip(1)
            .map(|s| s.split_once('"').unwrap().0)
            .filter(|&name| name != "pair")
            .chain(["pi-active", "stoat"]);
        for name in symbols {
            for size in [16, 32] {
                let image = rasterize(name, size).unwrap_or_else(|| panic!("{name}"));
                assert!(image.pixels.iter().any(|p| p.a() > 127), "{name}");
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod languages;
