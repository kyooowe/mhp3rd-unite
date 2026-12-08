use std::sync::OnceLock;

use ab_glyph::{point, Font, FontArc, OutlinedGlyph, PxScale, ScaleFont};

pub struct KeyboardPrompts {
    pub circle: String,
    pub cross: String,
    pub triangle: String,
    pub square: String,
    pub left_trigger: String,
    pub right_trigger: String,
    pub start: String,
    pub select: String,
    // Up, left, down, right.
    pub movement: [String; 4],
    pub dpad: [String; 4],
}

impl KeyboardPrompts {
    pub(super) fn is_atlas(bytes: &[u8]) -> bool {
        // The first circle and cross cells of Portable 3rd HD's swizzled CLUT4
        // interface atlas. Match texture data because its guest address moves.
        const SIGNATURE: [u8; 32] = [
            0xd7, 0x6a, 0xe6, 0xff, 0xef, 0x66, 0x99, 0x01, 0xd7, 0x6a, 0x6c, 0x66, 0x66, 0x6c,
            0x99, 0x01, 0xcb, 0x66, 0xef, 0x66, 0xe6, 0x6f, 0x96, 0x05, 0xcb, 0xc6, 0xcf, 0x66,
            0xc6, 0xcf, 0x96, 0x05,
        ];
        bytes.get(0x30..0x50) == Some(&SIGNATURE)
    }

    pub(super) fn font() -> Option<&'static FontArc> {
        static FONT: OnceLock<Option<FontArc>> = OnceLock::new();
        FONT.get_or_init(|| {
            let fonts = std::path::PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts");
            ["seguisb.ttf", "segoeui.ttf", "arial.ttf"]
                .into_iter()
                .find_map(|name| FontArc::try_from_vec(std::fs::read(fonts.join(name)).ok()?).ok())
        })
        .as_ref()
    }

    pub(super) fn paint_atlas(&self, pixels: &mut [u32], scale: usize) {
        let Some(font) = Self::font() else {
            return;
        };
        let mut paint = |rect, lines: &[&str]| paint_keycap(pixels, scale, font, rect, lines);
        for (i, key) in [&self.circle, &self.cross, &self.triangle, &self.square]
            .into_iter()
            .enumerate()
        {
            paint([i * 16, 0, 16, 16], &[key]);
            paint([129 + i * 15, 1, 14, 14], &[key]);
        }
        for (rect, key) in [
            ([130, 33, 18, 10], &self.left_trigger),
            ([154, 33, 18, 10], &self.right_trigger),
            ([18, 168, 14, 14], &self.left_trigger),
            ([18, 184, 14, 14], &self.right_trigger),
            ([128, 44, 27, 12], &self.start),
            ([155, 44, 24, 12], &self.select),
        ] {
            paint(rect, &[key]);
        }
        for (rect, keys) in [
            ([129, 16, 14, 14], &self.movement),
            ([144, 16, 15, 15], &self.dpad),
        ] {
            let [up, left, down, right] = keys;
            let sep = if [left, down, right]
                .into_iter()
                .all(|label| label.chars().count() == 1)
            {
                ""
            } else {
                " "
            };
            let lower = format!("{left}{sep}{down}{sep}{right}");
            paint(rect, &[up, &lower]);
        }
    }
}

pub(super) fn align_prompt_sprite(x: f32, y: [f32; 2], uv: [f32; 4], native: bool) -> [f32; 2] {
    // Character Creation draws these icons above the ink of their adjacent labels.
    if x == 404.0
        && matches!(
            (y, uv),
            ([48.0, 62.0], [129.0, 16.0, 143.0, 30.0]) | ([67.0, 81.0], [159.0, 1.0, 173.0, 15.0])
        )
    {
        return [y[0] + 3.0, y[1] + 3.0];
    }
    if y[0] == 257.0
        && matches!(
            uv,
            [129.0, 1.0, 143.0, 15.0] | [144.0, 1.0, 158.0, 15.0] | [144.0, 16.0, 159.0, 31.0]
        )
    {
        if native {
            // Keep each glyph row at 1x so thin strokes survive the move.
            return [y[0] + 2.0, y[1] + 2.0];
        }
        // Fit the whole keycap above the framebuffer edge while lowering its center.
        return [y[0] + 5.0, (y[1] + 1.0).min(272.0)];
    }
    y
}

fn paint_keycap(
    pixels: &mut [u32],
    scale: usize,
    font: &FontArc,
    rect: [usize; 4],
    lines: &[&str],
) {
    let [x, y, width, height] = rect.map(|n| n * scale);
    let stride = 256 * scale;
    let unit = scale as f32;
    let half_size = [width as f32 * 0.5 - 0.65 * unit, height as f32 * 0.5 - unit];
    let radius = height.min(width) as f32 * 0.18;
    for row in 0..height {
        for col in 0..width {
            let dx = col as f32 + 0.5 - width as f32 * 0.5;
            let dy = row as f32 + 0.5 - height as f32 * 0.5 + 0.35 * unit;
            let edge = rounded_rect_distance(dx, dy, half_size, radius);
            let shadow_edge = rounded_rect_distance(dx, dy - 0.85 * unit, half_size, radius);
            let body_alpha = (0.5 - edge).clamp(0.0, 1.0);
            let shadow_alpha = (0.65 - shadow_edge / unit).clamp(0.0, 1.0) * 0.75;
            let alpha = body_alpha + shadow_alpha * (1.0 - body_alpha);
            let vertical = row as f32 / (height - 1) as f32;
            let rim = mix_rgb(0x0049_5c6d, 0x0025_3240, vertical);
            let face = mix_rgb(0x0023_2a30, 0x000c_1014, vertical);
            let bevel = mix_rgb(rim, face, (-edge - 0.9 * unit + 0.5).clamp(0.0, 1.0));
            let body = mix_rgb(
                0x0012_171d,
                bevel,
                (-edge - 0.25 * unit + 0.5).clamp(0.0, 1.0),
            );
            let pixel = if alpha > 0.0 {
                mix_rgb(0x0005_0709, body, body_alpha / alpha)
                    | ((alpha * 255.0).round() as u32) << 24
            } else {
                0
            };
            pixels[(y + row) * stride + x + col] = pixel;
        }
    }

    let padding = 1.5 * unit;
    let line_height = (height as f32 - 2.0 * padding) / lines.len() as f32;
    for (line, label) in lines.iter().enumerate() {
        let mut pen = 0.0;
        let mut min = point(f32::INFINITY, f32::INFINITY);
        let mut max = point(f32::NEG_INFINITY, f32::NEG_INFINITY);
        let mut glyphs = Vec::new();
        for id in label.chars().map(|ch| font.glyph_id(ch)) {
            if let Some(outline) = font.outline(id) {
                let bounds = outline.bounds;
                min.x = min.x.min(pen + bounds.min.x);
                max.x = max.x.max(pen + bounds.max.x);
                min.y = min.y.min(bounds.max.y);
                max.y = max.y.max(bounds.min.y);
                glyphs.push((id, pen, outline));
            }
            pen += font.h_advance_unscaled(id);
        }
        if glyphs.is_empty() {
            continue;
        }
        // Center the visible ink and keep each glyph's proportions at small sizes.
        let ink_height = if lines.len() == 1 { 0.68 } else { 0.72 };
        let factor = ((width as f32 - 3.4 * unit) / (max.x - min.x))
            .min(line_height * ink_height / (max.y - min.y));
        let font_scale = PxScale::from(font.height_unscaled() * factor);
        let scale_factor = font.as_scaled(font_scale).scale_factor();
        let left = (width as f32 - (max.x + min.x) * factor) * 0.5;
        let baseline = padding - 0.35 * unit
            + (line as f32 + 0.5) * line_height
            + (min.y + max.y) * factor * 0.5;
        for (id, pen, outline) in glyphs {
            let glyph =
                id.with_scale_and_position(font_scale, point(left + pen * factor, baseline));
            let outline = OutlinedGlyph::new(glyph, outline, scale_factor);
            let bounds = outline.px_bounds();
            outline.draw(|col, row, coverage| {
                let col = col as i32 + bounds.min.x as i32;
                let row = row as i32 + bounds.min.y as i32;
                if (0..width as i32).contains(&col) && (0..height as i32).contains(&row) {
                    let pixel = &mut pixels[(y + row as usize) * stride + x + col as usize];
                    if *pixel >> 24 == 255 {
                        *pixel = 0xff00_0000 | mix_rgb(*pixel, 0x00df_f5ff, coverage);
                    }
                }
            });
        }
    }
}

fn rounded_rect_distance(x: f32, y: f32, half_size: [f32; 2], radius: f32) -> f32 {
    let dx = x.abs() - half_size[0] + radius;
    let dy = y.abs() - half_size[1] + radius;
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius
}

fn mix_rgb(from: u32, to: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let start = ((from >> shift) & 255) as f32;
        let end = ((to >> shift) & 255) as f32;
        ((start + (end - start) * amount).round() as u32) << shift
    };
    channel(0) | channel(8) | channel(16)
}
