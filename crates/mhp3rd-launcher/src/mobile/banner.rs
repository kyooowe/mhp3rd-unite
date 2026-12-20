use super::{egui, pos2, vec2, Painter, Rect, Shape, C, INK};
use egui::Mesh;

fn texture(ctx: &egui::Context) -> egui::TextureHandle {
    let key = egui::Id::new("launcher-banner");
    if let Some(tex) = ctx.data_mut(|data| data.get_temp::<egui::TextureHandle>(key)) {
        return tex;
    }
    let image = image::load_from_memory_with_format(
        include_bytes!("../../../../assets/banner.webp"),
        image::ImageFormat::WebP,
    )
    .expect("bundled launcher banner")
    .into_rgb8();
    let size = [image.width() as usize, image.height() as usize];
    let tex = ctx.load_texture(
        "launcher-banner",
        egui::ColorImage::from_rgb(size, &image),
        egui::TextureOptions::LINEAR,
    );
    ctx.data_mut(|data| data.insert_temp(key, tex.clone()));
    tex
}

pub(super) fn paint(p: &Painter, hero: Rect) {
    let tex = texture(p.ctx());
    let p = p.with_clip_rect(hero);
    p.rect_filled(hero, 0., INK);
    // Keep the original scaling across aspect ratios, at 60% in each dimension.
    let width =
        (hero.height() * tex.aspect_ratio()).clamp(hero.width() * 0.60, hero.width() * 0.72) * 0.60;
    let art = Rect::from_center_size(
        hero.center() + vec2(hero.width() * 0.25, 0.),
        vec2(width, width / tex.aspect_ratio()),
    );
    p.image(
        tex.id(),
        art,
        Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
        C::WHITE,
    );
    let end = art.left() + width * 0.1;
    gradient(
        &p,
        Rect::from_min_max(art.left_top(), pos2(end, art.bottom())),
        [INK, C::TRANSPARENT, C::TRANSPARENT, INK],
    );
    if art.height() < hero.height() {
        let fade = art.height() * 0.09;
        gradient(
            &p,
            Rect::from_min_size(art.min, vec2(width, fade)),
            [INK, INK, C::TRANSPARENT, C::TRANSPARENT],
        );
        gradient(
            &p,
            Rect::from_min_max(art.left_bottom() - vec2(0., fade), art.max),
            [C::TRANSPARENT, C::TRANSPARENT, INK, INK],
        );
    }
}

fn gradient(p: &Painter, r: Rect, colors: [C; 4]) {
    let mut mesh = Mesh::default();
    for (v, color) in [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
    ]
    .into_iter()
    .zip(colors)
    {
        mesh.colored_vertex(v, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(Shape::mesh(mesh));
}
