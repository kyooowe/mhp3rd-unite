use eframe::egui;
#[cfg(any(test, target_os = "android"))]
use psp_hle::ge::item_preview::EdgePreviews;
use psp_hle::ge::item_preview::{Preview, Previews};
use std::sync::Arc;

#[derive(Default)]
pub struct Wheel {
    pub offset: f32,
    frame: Option<egui::TextureHandle>,
    slots: [Option<(Arc<Preview>, egui::TextureHandle)>; 4],
    edges: [Option<(Arc<Preview>, egui::TextureHandle)>; 2],
}

impl Wheel {
    pub fn sync(&mut self, ctx: &egui::Context, previews: &Previews) {
        if self.frame.is_none() && previews.iter().any(Option::is_some) {
            self.frame = Some(ctx.load_texture(
                "item wheel border",
                border(),
                egui::TextureOptions::NEAREST,
            ));
        }
        for (slot, preview) in self.slots.iter_mut().zip(previews) {
            sync_slot(ctx, slot, preview.as_ref());
        }
    }

    #[cfg(any(test, target_os = "android"))]
    pub fn sync_edges(&mut self, ctx: &egui::Context, previews: &EdgePreviews) {
        for (slot, preview) in self.edges.iter_mut().zip(previews) {
            sync_slot(ctx, slot, preview.as_ref());
        }
    }

    pub fn paint(&self, painter: &egui::Painter, rect: egui::Rect, percent: u8) {
        let Some(frame) = &self.frame else { return };
        let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
        let has_outer = self.slots[2].is_some() || self.slots[3].is_some();
        // Paint all populated frames at full alpha so left/right borders stay
        // visible while the selected and adjacent items slide across slots.
        for (slot, x) in self.slots.iter().zip(CENTERS) {
            if slot.is_some() {
                painter.image(
                    frame.id(),
                    bounds(rect, percent, x),
                    uv,
                    egui::Color32::WHITE,
                );
            }
        }
        for (slot, x) in self.slots.iter().zip(CENTERS) {
            if let Some((_, texture)) = slot {
                let outer = bounds(rect, percent, x);
                let (dx, toward_center, fade) = travel(x, self.offset, has_outer);
                let center =
                    outer.center() + outer.size() * egui::vec2(dx, 2. * toward_center) / 32.;
                let icon = egui::Rect::from_center_size(
                    center,
                    outer.size() * ((20. + 8. * toward_center) / 32.),
                );
                painter.image(
                    texture.id(),
                    icon,
                    uv,
                    egui::Color32::from_white_alpha(((110. + 145. * toward_center) * fade) as u8),
                );
            }
        }
        // Slide the incoming outer item into whichever outer frame is being vacated.
        for (edge, x, active) in [
            (&self.edges[0], 318., self.offset > 0.),
            (&self.edges[1], 466., self.offset < 0.),
        ] {
            if !active {
                continue;
            }
            if let Some((_, texture)) = edge {
                let outer = bounds(rect, percent, x);
                let dir = (x - 392.).signum();
                let dx = 33. * (self.offset + dir);
                let center = outer.center() + outer.size() * egui::vec2(dx, 0.) / 32.;
                let icon = egui::Rect::from_center_size(center, outer.size() * (20. / 32.));
                let fade = self.offset.abs().clamp(0., 1.);
                painter.image(
                    texture.id(),
                    icon,
                    uv,
                    egui::Color32::from_white_alpha((110. * fade) as u8),
                );
            }
        }
    }
}

fn sync_slot(
    ctx: &egui::Context,
    slot: &mut Option<(Arc<Preview>, egui::TextureHandle)>,
    preview: Option<&Arc<Preview>>,
) {
    let Some(preview) = preview else {
        *slot = None;
        return;
    };
    if slot
        .as_ref()
        .is_some_and(|(old, _)| Arc::ptr_eq(old, preview))
    {
        return;
    }
    let image = egui::ColorImage::from_rgba_unmultiplied([24, 24], &preview.rgba);
    let texture = ctx.load_texture("item preview", image, egui::TextureOptions::NEAREST);
    *slot = Some((preview.clone(), texture));
}

const CENTERS: [f32; 4] = [351., 433., 318., 466.];

fn travel(x: f32, offset: f32, has_outer: bool) -> (f32, f32, f32) {
    let outward = offset * (x - 392.).signum();
    let inner = (x - 392.).abs() == 41.;
    let toward_center = if inner { (-outward).max(0.) } else { 0. };
    let fade = if inner && has_outer { 1. } else { 1. - outward.max(0.) };
    let pitch = if toward_center > 0. { 41. } else { 33. };
    (pitch * offset, toward_center, fade)
}

// Mirror a quarter of the pixel frame. The paired points echo the selected
// diamond, with a quieter bronze rim to keep the center visually dominant.
fn border() -> egui::ColorImage {
    const QUARTER: [&[u8; 16]; 16] = [
        b"            ### ",
        b"           #ggg#",
        b"          #ghhhg",
        b"         #gh###h",
        b"        #gh#bbb#",
        b"       #gh#brrrr",
        b"      #gh#brrrrr",
        b"     #gh#brrrrrr",
        b"    #gh#brrrrrrr",
        b"   #gh#brrrrrrrr",
        b"  #gh#brrrrrrrrr",
        b" #gh#brrrrrrrrrr",
        b"#gh#brrrrrrrrrrr",
        b"#gh#brrrrrrrrrrr",
        b"#gh#brrrrrrrrrrr",
        b" #gh#rrrrrrrrrrr",
    ];
    let mut data = [0; 32 * 32 * 4];
    for (i, pixel) in data.chunks_exact_mut(4).enumerate() {
        let (x, y) = (i % 32, i / 32);
        pixel.copy_from_slice(&match QUARTER[y.min(31 - y)][x.min(31 - x)] {
            b'#' => [14, 10, 8, 238],
            b'g' => [126, 95, 44, 235],
            b'h' => [223, 192, 110, 230],
            b'b' => [91, 46, 36, 220],
            b'r' => [32, 15, 14, 196],
            _ => [0; 4],
        });
    }
    egui::ColorImage::from_rgba_unmultiplied([32, 32], &data)
}

// Use the same bottom-right anchor as the PSP selector. The 32px side frames
// leave a 1px gap on either side of the 48px selected frame before scaling.
fn bounds(rect: egui::Rect, percent: u8, x: f32) -> egui::Rect {
    let scale = percent.clamp(50, 100) as f32 / 100.;
    let unit = rect.size() / egui::vec2(480., 272.);
    let (cx, cy) = psp_hle::ge::item_preview::point(x, 226., percent, cfg!(target_os = "android"));
    let center = rect.min + unit * egui::vec2(cx, cy);
    egui::Rect::from_center_size(center, unit * (32. * scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outer_items_move_into_the_inner_frames_on_swipe() {
        for (inner, outer, direction) in [(351., 318., 1.), (433., 466., -1.)] {
            assert_eq!(outer + travel(outer, direction, true).0, inner);
            assert_eq!(inner + travel(inner, direction, true).0, 392.);
            assert_eq!(inner + travel(inner, -direction, true).0, outer);
            assert_eq!(travel(outer, -direction, true).2, 0.);
            assert_eq!(travel(inner, direction, true).2, 1.);
            assert_eq!(travel(inner, -direction, true).2, 1.);
            assert_eq!(travel(inner, -direction, false).2, 0.);
        }
    }

    #[test]
    fn swiping_keeps_every_slot_border_visible_and_fills_vacated_outer_slot() {
        let ctx = egui::Context::default();
        let preview = || Some(Arc::new(Preview::default()));
        let previews = [preview(), preview(), preview(), preview()];
        let edges = [preview(), preview()];
        let mut wheel = Wheel::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480., 272.));
        for offset in [-0.9_f32, 0.9] {
            wheel.offset = offset;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    wheel.sync(ctx, &previews);
                    wheel.sync_edges(ctx, &edges);
                    let painter = ctx.layer_painter(egui::LayerId::background());
                    wheel.paint(&painter, screen, 100);
                },
            );
            let alphas: Vec<u8> = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Mesh(mesh) => Some(mesh.vertices[0].color.a()),
                    _ => None,
                })
                .collect();
            assert_eq!(alphas.len(), 9);
            assert_eq!(&alphas[..4], &[255, 255, 255, 255]);
            assert_eq!(alphas[8], (110. * 0.9) as u8);
        }
    }

    #[test]
    fn border_has_transparent_corners_and_mirrored_gold_edges() {
        let image = border();
        assert_eq!(image[(0, 0)].a(), 0);
        assert!(image[(13, 2)].r() > 180);
        assert!(image[(16, 16)].a() < image[(13, 2)].a());
        for y in 0..32 {
            for x in 0..32 {
                assert_eq!(image[(x, y)], image[(31 - x, y)]);
                assert_eq!(image[(x, y)], image[(y, x)]);
            }
        }
    }

    #[test]
    fn transparent_corners_clear_use_prompt_and_quantity() {
        let frame = border();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480., 272.));
        let [left, right, ..] = CENTERS.map(|x| bounds(screen, 100, x));
        // The use key starts at (364, 237). The count ends at x=422
        // and starts at y=235. Both sit below the diamond tips.
        for y in 0..32 {
            for x in 0..32 {
                if frame[(x, y)].a() != 0 {
                    let top = left.top() + y as f32;
                    assert!(top < 237. || left.left() + (x as f32) < 364.);
                    assert!(top < 235. || right.left() + x as f32 >= 422.);
                }
            }
        }
    }

    #[test]
    fn previews_clear_the_key_and_nameplate_at_every_scale() {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480., 272.));
        for percent in 50..=100 {
            let scale = percent as f32 / 100.;
            let left = bounds(screen, percent, CENTERS[0]);
            let right = bounds(screen, percent, CENTERS[1]);
            let key_right = 465. - (465. - 330.) * scale;
            let center_left = 465. - (465. - 368.) * scale;
            let center_right = 465. - (465. - 416.) * scale;
            assert!(key_right < left.left());
            assert!((center_left - left.right() - scale).abs() < 0.001);
            assert!((right.left() - center_right - scale).abs() < 0.001);
            assert!(right.right() <= screen.right());
            assert!(left.bottom() < 270. - 18. * scale);
            assert!((left.center().x + right.center().x - 2. * (465. - 73. * scale)).abs() < 0.001);
        }
    }
}
