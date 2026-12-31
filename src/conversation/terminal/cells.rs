//! Block elements are fractions of the terminal cell, independent of font
//! metrics and line spacing. Snap shared boundaries once to device pixels.
use super::{Color, Color32, Palette, Rect, pos2};
use crate::app::Kind;

pub(super) fn fill(mesh: &mut egui::Mesh, r: Rect, color: Color32, scale: f32) {
    let snap = |p: f32| (p * scale).round() / scale;
    let aligned = Rect::from_min_max(
        pos2(snap(r.left()), snap(r.top())),
        pos2(snap(r.right()), snap(r.bottom())),
    );
    if aligned.is_positive() {
        mesh.add_colored_rect(aligned, color);
    }
}

pub(super) fn block(mesh: &mut egui::Mesh, r: Rect, text: &str, fg: Color32, scale: f32) -> bool {
    let mut chars = text.chars();
    let Some(ch @ '\u{2580}'..='\u{259f}') = chars.next() else {
        return false;
    };
    if chars.next().is_some() {
        return false;
    }
    let mut part = |l: f32, t: f32, right: f32, bottom: f32| {
        let point =
            |x: f32, y: f32| pos2(r.left() + x * r.width() / 8., r.top() + y * r.height() / 8.);
        fill(
            mesh,
            Rect::from_min_max(point(l, t), point(right, bottom)),
            fg,
            scale,
        );
    };
    match ch {
        '▀' => part(0., 0., 8., 4.),
        '▁'..='█' => part(0., (0x2588 - ch as u32) as f32, 8., 8.),
        '▉'..='▏' => part(0., 0., (0x2590 - ch as u32) as f32, 8.),
        '▐' => part(4., 0., 8., 8.),
        '▔' => part(0., 0., 8., 1.),
        '▕' => part(7., 0., 8., 8.),
        '▖'..='▟' => {
            // Bits in row-major order: top left, top right, bottom left, bottom right.
            let mask = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14][ch as usize - 0x2596];
            for i in 0..4 {
                if mask & (1 << i) != 0 {
                    let x = (i % 2) as f32 * 4.;
                    let y = (i / 2) as f32 * 4.;
                    part(x, y, x + 4., y + 4.);
                }
            }
        }
        _ => return false,
    }
    true
}

pub(super) fn colors(cell: &vt100::Cell, kind: Kind, p: &Palette) -> (Color32, Color32) {
    let mut fg = super::color(cell.fgcolor(), p.ink, p);
    let mut bg = super::color(cell.bgcolor(), p.canvas, p);
    let block = cell
        .contents()
        .starts_with(|ch| matches!(ch, '\u{2580}'..='\u{259f}'));
    // Match only the neutral surfaces used by the native chat TUIs.
    // Explicit artwork, inverse selection and shell palettes stay intact.
    let surface = match (kind, cell.bgcolor()) {
        (Kind::Codex, Color::Rgb(74, 77, 84)) | (Kind::Claude, Color::Rgb(50, 50, 50)) => {
            Some(p.message)
        }
        (Kind::Codex, Color::Rgb(65, 69, 76)) => {
            Some(p.surface.blend(p.muted.gamma_multiply(0.10)))
        }
        _ => None,
    };
    if !block
        && !cell.inverse()
        && let Some(fill) = surface
    {
        bg = fill;
        fg = match cell.fgcolor() {
            Color::Default | Color::Rgb(255, 255, 255) | Color::Idx(15) => p.ink,
            Color::Rgb(168, 168, 168) => p.muted,
            _ => fg,
        };
        if (fg.intensity() - bg.intensity()).abs() < 0.30 {
            fg = super::super::mix(fg, p.ink, 0.65);
        }
    } else if !block && cell.bgcolor() == Color::Default && cell.fgcolor() != Color::Default {
        if matches!(kind, Kind::Codex | Kind::Claude | Kind::Pi)
            && p.canvas.intensity() > 0.5
            && (fg.intensity() - p.canvas.intensity()).abs() < 0.48
        {
            fg = super::super::mix(fg, p.ink, 0.48);
        } else if (fg.intensity() - bg.intensity()).abs() < 0.23 {
            fg = super::super::mix(fg, p.ink, 0.65);
        }
    } else if cell.fgcolor() == Color::Default
        && cell.bgcolor() != Color::Default
        && (fg.intensity() - bg.intensity()).abs() < 0.23
    {
        fg = p.canvas;
    }
    if cell.inverse() {
        std::mem::swap(&mut fg, &mut bg);
    }
    if cell.dim() {
        fg = super::super::mix(fg, bg, 0.36);
    }
    (fg, bg)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glyphs_cover_fractional_cells_without_gaps() {
        let mut mesh = egui::Mesh::default();
        for i in 0..2 {
            let r = Rect::from_min_size(pos2(i as f32 * 8.38, 0.), egui::vec2(8.38, 21.));
            assert!(block(&mut mesh, r, "█", Color32::WHITE, 2.));
        }
        assert_eq!(mesh.vertices[1].pos.x, mesh.vertices[4].pos.x);
        assert_eq!(mesh.calc_bounds().height(), 21.);
        for ch in ["▛", "▜", "▐", "▝", "▀"] {
            let mut mesh = egui::Mesh::default();
            assert!(block(
                &mut mesh,
                Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(8., 21.)),
                ch,
                Color32::WHITE,
                2.
            ));
            assert!(!mesh.is_empty());
        }
    }

    #[test]
    fn neutral_surfaces_follow_theme_without_recoloring_the_shell() {
        let mut parser = vt100::Parser::default();
        parser.process(
            b"\x1b[38;2;255;255;255;48;2;74;77;84mX\x1b[48;2;65;69;76mY\x1b[48;2;50;50;50mZ",
        );
        let ctx = egui::Context::default();
        for dark in [false, true] {
            ctx.set_visuals(if dark {
                egui::Visuals::dark()
            } else {
                egui::Visuals::light()
            });
            let p = crate::visual::palette(&ctx);
            for (col, agent) in [(0, Kind::Codex), (1, Kind::Codex), (2, Kind::Claude)] {
                let cell = parser.screen().cell(0, col).unwrap();
                let (fg, bg) = colors(cell, agent, &p);
                assert_eq!(fg, p.ink);
                assert_eq!(bg.intensity() > 0.5, !dark);
                assert_ne!(colors(cell, Kind::Terminal, &p).1, bg);
            }
        }
    }
}
