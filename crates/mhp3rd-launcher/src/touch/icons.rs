use super::{Attack, Weapon};
use egui::{vec2, Align2, Color32, FontId, Painter, Pos2, Shape, Stroke};

const GOLD: Color32 = Color32::from_rgb(255, 202, 108);

// Match the five reds of the game's nameplate sprites. Gold is reserved for
// movement, so the weapon and its attack direction remain easy to separate.
const GUARD: [&str; 15] = [
    "......333......",
    "....3355533....",
    "..33555444533..",
    "355554333445553",
    "354332252233342",
    "353222454222342",
    "353224555422342",
    ".5423455542342.",
    ".5422345432342.",
    ".3542235323421.",
    "..35422323421..",
    "...354333421...",
    "....3544421....",
    ".....35421.....",
    "......321......",
];
const AIM: [&str; 15] = [
    ".......5.......",
    "......454......",
    "....5545444....",
    "...54..5..43...",
    "..54...4...43..",
    "..5.........4..",
    ".45....5....43.",
    "55554.555.44444",
    ".44....4....43.",
    "..4.........3..",
    "..43...4...33..",
    "...43..4..33...",
    "....4334333....",
    "......343......",
    ".......4.......",
];
const RELOAD: [&str; 15] = [
    ".....55554.....",
    "...555444443..4",
    "..554.....443.4",
    ".554.......4444",
    ".54....5..44444",
    "54....545......",
    "54...55443.....",
    "43...32222...43",
    "43...55443...43",
    "43...54332...43",
    ".4...55543..43.",
    ".43........443.",
    "..443.....443..",
    "....44444443...",
    "......3333.....",
];
const SWEEP: [&str; 6] = [
    "55..............4",
    "555............4.",
    ".5554........44..",
    "..45554....444...",
    "....45555554.....",
    "......3443.......",
];

const SPRINT: [&str; 15] = [
    "..........554..",
    ".........55443.",
    ".........54443.",
    "......554.333..",
    "....555554....5",
    "...54..5544..54",
    "......554.4443.",
    ".455.5543......",
    "....55444......",
    "....443.554....",
    "..554....54....",
    ".543.....43....",
    "54......54.....",
    "3.......5444...",
    ".........333...",
];
const INTERACT: [&str; 15] = [
    "......54.......",
    "...54.54.54....",
    "...54.54.54....",
    "...54.54.54.54.",
    "...54.54.54.54.",
    "...54.54.54.54.",
    "54.55455455443.",
    "55455555554443.",
    ".555544444443..",
    "..55444444433..",
    "...544444433...",
    "....4433333....",
    "....3222223....",
    "....5555544....",
    "....4433333....",
];
const SHEATHE: [&str; 15] = [
    ".............54",
    "............543",
    "........5..543.",
    "........55543..",
    ".........553...",
    "......554.455..",
    ".....55433..4..",
    "....555432.....",
    "...554432......",
    "..554432.......",
    ".554432........",
    ".54432.........",
    "54432..........",
    "4432...........",
    "32.............",
];
const EVADE: [&str; 15] = [
    "...............",
    ".....5554......",
    "....554444.554.",
    "...554433.55443",
    "...54333..54433",
    "...44.554..333.",
    "..54.55443..44.",
    "..43.544335544.",
    "...3..334444...",
    ".......33......",
    "55..........44.",
    ".554.......43..",
    "..5554...443...",
    "....455554.....",
    "......33.......",
];
const RISE: [&str; 13] = [
    ".55....", ".5554..", ".55554.", ".445555", ".3.54..", "....54.", "....54.", "....54.",
    "...554.", "...54..", "..54...", ".54....", "43.....",
];
const BRACE: [&str; 10] = [
    "...54", ".554.", "554..", "54...", "54...", "54...", ".54..", ".54..", "..54.", "...43",
];
const SPIN: [&str; 6] = [
    ".....4555544...",
    "...55543334444.",
    "..554........43",
    ".554...........",
    "554............",
    "43.............",
];
const MORPH: [&str; 6] = [
    ".....45554.5...",
    "...5554334455..",
    "..554.....4555.",
    ".554.....455554",
    "554............",
    "43.............",
];
const CHARGE: [&str; 7] = ["54..", "554.", ".554", "..54", ".543", "543.", "43.."];
const CROUCH: [&str; 5] = [
    "54.......45",
    "555.....554",
    "..554.554..",
    "...45554...",
    ".....3.....",
];

// Batch horizontal pixel runs into one mesh per symbol. Nearest, square
// edges stay consistent with the equipped texture at every touch scale.
fn pixel_art(p: &Painter, center: Pos2, step: f32, rows: &[&str], sweep: bool) {
    let palette = if sweep {
        [0x461919, 0x782a2b, 0x985421, 0xe89934, 0xffda7a]
    } else {
        [0x461919, 0x782a2b, 0x8d3232, 0xcd4949, 0xf85858]
    }
    .map(|rgb: u32| Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8));
    let size = vec2(rows[0].len() as f32, rows.len() as f32);
    let origin = center - size * (step * 0.5);
    let mut mesh = egui::Mesh::default();
    for (y, row) in rows.iter().enumerate() {
        debug_assert_eq!(row.len(), rows[0].len());
        let bytes = row.as_bytes();
        let mut x = 0;
        while x < bytes.len() {
            let value = bytes[x];
            let start = x;
            while x < bytes.len() && bytes[x] == value {
                x += 1;
            }
            if value == b'.' {
                continue;
            }
            let min = origin + vec2(start as f32, y as f32) * step;
            let max = origin + vec2(x as f32, (y + 1) as f32) * step;
            mesh.add_colored_rect(
                egui::Rect::from_two_pos(min, max),
                palette[(value - b'1') as usize],
            );
        }
    }
    p.add(Shape::mesh(mesh));
}

// All silhouettes use the same 40-unit grid so the editor and gameplay scale together.
#[derive(Clone, Copy)]
struct Glyph<'a> {
    p: &'a Painter,
    center: Pos2,
    unit: f32,
    color: Color32,
}
impl Glyph<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.center + vec2(x, y) * self.unit
    }
    fn line(&self, points: &[(f32, f32)], width: f32) {
        self.p.add(Shape::line(
            points.iter().map(|&(x, y)| self.at(x, y)).collect(),
            Stroke::new((self.unit * width).max(1.), self.color),
        ));
    }
    fn solid(&self, points: &[(f32, f32)]) {
        self.p.add(Shape::convex_polygon(
            points.iter().map(|&(x, y)| self.at(x, y)).collect(),
            self.color,
            Stroke::NONE,
        ));
    }
    fn blade(&self, side: f32) {
        self.solid(&[
            (-5. * side, 2.),
            (11. * side, -11.),
            (9. * side, -5.),
            (-2. * side, 5.),
        ]);
        self.line(&[(-9. * side, 9.), (-3. * side, 3.)], 2.);
        self.line(&[(-8. * side, 0.), (0., 8.)], 1.8);
    }
    fn inset(&self) -> Self {
        Self {
            color: Color32::from_rgb(53, 34, 25),
            ..*self
        }
    }

    fn shield(&self) {
        self.solid(&[
            (-11., -3.),
            (-5., -5.),
            (1., -3.),
            (0., 5.),
            (-5., 10.),
            (-10., 5.),
        ]);
        self.inset().solid(&[
            (-9., -1.5),
            (-5., -3.),
            (-1., -1.5),
            (-2., 4.),
            (-5., 7.),
            (-8., 4.),
        ]);
        pixel_art(
            self.p,
            self.at(-5., 2.),
            self.unit * 1.4,
            &["..5..", ".554.", "55443", ".443.", "..3.."],
            true,
        );
    }

    fn rising(&self) {
        // The upright sword and the crescent both travel from heel to tip.
        self.solid(&[(-4., 4.), (-3., -8.), (0., -14.), (2., -8.), (0., 4.)]);
        self.line(&[(-8., 4.), (-2., 6.), (5., 4.)], 2.3);
        self.line(&[(-2., 6.), (-3., 12.)], 3.);
        self.line(&[(-9., 1.), (-9., -6.)], 1.4);
    }

    fn leap(&self) {
        self.p
            .circle_filled(self.at(2., -8.), 2.6 * self.unit, self.color);
        self.solid(&[(-3., -5.), (4., -4.), (0., 2.), (-6., 1.)]);
        self.line(&[(-4., 0.), (-8., 6.), (-13., 7.)], 2.8);
        self.line(&[(-3., 1.), (4., 2.), (4., 8.)], 2.8);
        self.line(&[(1., -3.), (7., -1.), (10., -5.)], 2.3);
        self.solid(&[(8., -6.), (10., -5.), (13., -14.)]);
    }
    fn weapon(&self, w: Weapon) {
        use Weapon::*;
        match w {
            GreatSword => {
                self.solid(&[(-6., 1.), (6., -11.), (12., -12.), (10., -5.), (-1., 6.)]);
                self.line(&[(-9., -1.), (1., 9.)], 2.);
                self.line(&[(-10., 10.), (-4., 4.)], 3.);
            }
            LongSword => {
                self.line(
                    &[(-10., 10.), (-4., 4.), (3., -2.), (8., -7.), (11., -12.)],
                    2.4,
                );
                self.line(&[(-7., 0.), (0., 7.)], 2.);
            }
            SwordShield => {
                self.shield();
                self.line(&[(3., 2.), (11., -11.)], 3.);
                self.line(&[(1., -2.), (7., 2.)], 2.);
            }
            DualBlades => {
                self.blade(1.);
                self.blade(-1.);
            }
            Hammer => {
                self.line(&[(-10., 10.), (3., -3.)], 3.);
                self.solid(&[(-6., -7.), (0., -13.), (12., -1.), (6., 5.)]);
                self.line(&[(-9., -7.), (-1., -15.)], 2.);
            }
            Lance | Gunlance => {
                self.line(&[(-10., 10.), (0., 0.)], 2.5);
                self.line(&[(-7., -2.), (2., 7.)], 2.);
                if w == Lance {
                    self.solid(&[(-6., -1.), (12., -12.), (1., 6.)]);
                } else {
                    self.line(&[(-3., 1.), (7., -9.)], 5.);
                    self.line(&[(2., 3.), (11., -6.)], 2.);
                    self.line(&[(4., -12.), (10., -6.)], 2.);
                }
            }
            HuntingHorn => {
                self.solid(&[(-5., 3.), (1., -9.), (9., -1.), (-3., 5.)]);
                self.line(&[(-1., -12.), (12., 1.)], 2.5);
                self.line(&[(-4., 4.), (-10., 10.), (-6., 12.), (0., 9.)], 2.);
            }
            SwitchAxe => {
                self.line(&[(-11., 11.), (7., -7.)], 2.5);
                self.solid(&[(-7., -6.), (5., -10.), (11., -4.), (7., 7.), (2., 0.)]);
                self.line(&[(-9., -4.), (-1., -12.)], 2.);
            }
            Bow => {
                self.line(
                    &[(-12., -6.), (-5., -6.), (3., -3.), (6., 5.), (6., 12.)],
                    2.2,
                );
                self.line(&[(-12., -6.), (-8., 8.), (6., 12.)], 1.);
                self.line(&[(-10., 10.), (11., -11.)], 1.8);
                self.solid(&[(12., -12.), (4., -10.), (10., -4.)]);
            }
            HeavyBowgun | LightBowgun => {
                self.line(
                    &[(-11., 8.), (-3., 0.), (5., -8.)],
                    if w == HeavyBowgun { 6. } else { 3.5 },
                );
                self.line(&[(3., -5.), (10., -12.)], 2.5);
                self.line(&[(-2., -12.), (10., 0.)], 2.);
                self.line(&[(-4., 3.), (1., 8.)], 3.);
                if w == HeavyBowgun {
                    self.line(&[(2., 3.), (11., -6.)], 3.);
                }
            }
        }
    }

    // A tapered brush stroke, built from convex strips along a quadratic curve.
    fn trail(&self, a: (f32, f32), b: (f32, f32), c: (f32, f32), width: f32) {
        let (a, b, c) = (self.at(a.0, a.1), self.at(b.0, b.1), self.at(c.0, c.1));
        let mut mesh = egui::Mesh::default();
        for i in 0..=16 {
            let t = i as f32 / 16.;
            let left = a.lerp(b, t);
            let right = b.lerp(c, t);
            let edge = left.lerp(right, t);
            let normal = (right - left).normalized().rot90() * self.unit * width * (1. - t);
            mesh.colored_vertex(edge, self.color);
            mesh.colored_vertex(edge + normal, self.color);
            if i > 0 {
                let j = i * 2;
                mesh.add_triangle(j - 2, j - 1, j);
                mesh.add_triangle(j, j - 1, j + 1);
            }
        }
        self.p.add(Shape::mesh(mesh));
    }

    fn slash(&self, light: bool) {
        pixel_art(self.p, self.at(2., -9.), -self.unit * 1.2, &SWEEP, true);
        self.trail(
            (4., 5.),
            (-11., -4.),
            (-13., -14.),
            if light { 2.6 } else { 5. },
        );
        self.line(&[(1., 8.), (8., 0.)], 1.9);
        self.line(&[(6., 6.), (12., 11.)], 3.4);
        self.line(&[(10., 12.), (13., 9.)], 2.1);
    }
}

pub(super) fn button(
    p: &Painter,
    center: Pos2,
    r: f32,
    slot: usize,
    label: &str,
    profile: Attack,
    icon: Option<egui::TextureId>,
    held: bool,
    height: f32,
) {
    let featured = slot == 8;
    let warm = Color32::from_rgb(232, 215, 181);
    let color = if held {
        GOLD
    } else {
        Color32::from_rgb(250, 233, 201)
    };
    let rim = if held {
        GOLD
    } else {
        warm.gamma_multiply(0.48)
    };
    p.circle(
        center,
        r,
        Color32::from_rgba_unmultiplied(18, 12, 10, if held { 202 } else { 140 }),
        Stroke::new((r * 0.029).max(1.), rim),
    );
    // A fine, open inner ring keeps the symbol distinct over busy terrain.
    for start in [0.20, std::f32::consts::PI + 0.20] {
        let points = (0..=20)
            .map(|i| {
                let a = start + 2.42 * i as f32 / 20.;
                center + vec2(a.cos(), a.sin()) * r * 0.94
            })
            .collect();
        p.add(Shape::line(points, Stroke::new((r * 0.018).max(0.75), rim)));
    }
    if held {
        p.circle_stroke(
            center,
            r * 0.9,
            Stroke::new(r * 0.09, GOLD.gamma_multiply(0.55)),
        );
    }
    if featured {
        for (width, alpha) in [(0.37, 38), (0.21, 75), (0.12, 155)] {
            p.circle_stroke(
                center,
                r * 0.82,
                Stroke::new(
                    r * width,
                    Color32::from_rgba_unmultiplied(255, 80, 22, alpha),
                ),
            );
        }
        p.circle_stroke(
            center,
            r * 0.82,
            Stroke::new((r * 0.055).max(1.), Color32::from_rgb(255, 169, 97)),
        );
    }
    let g = Glyph {
        p,
        center,
        unit: r / if featured { 21. } else { 18. },
        color,
    };
    use Weapon::*;
    // Keep utility glyphs independent of which hand holds the weapon.
    let weapon_action = match slot {
        3 | 5 | 9 => true,
        4 => profile.drawn && !profile.gun(),
        8 => {
            profile.drawn
                && matches!(
                    profile.weapon,
                    SwitchAxe | LongSword | Hammer | DualBlades | HuntingHorn
                )
        }
        13 => matches!(profile.weapon, SwordShield | Lance),
        _ => false,
    };
    if let Some(texture) = icon.filter(|_| weapon_action) {
        // Keep the native 12:15 aspect ratio and leave space for each accent.
        let (x, y, size) = match slot {
            3 => (0., 0., 1.43),
            4 => (0., -2., 1.12),
            5 if profile.drawn && profile.weapon == HeavyBowgun => (0., -3., 1.06),
            5 => (0., 2., 1.12),
            9 => (-2., 0., 1.12),
            13 => (2., 0., 1.12),
            _ => (0., 0., 1.),
        };
        p.image(
            texture,
            egui::Rect::from_center_size(g.at(x, y), vec2(0.8, 1.) * (r * size)),
            egui::Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
            Color32::WHITE,
        );
    } else {
        match slot {
            3 => match profile.weapon {
                GreatSword | LongSword => g.slash(profile.weapon == LongSword),
                SwordShield => {
                    g.slash(false);
                    let small = Glyph {
                        p,
                        center: g.at(-4., 5.),
                        unit: g.unit * 0.7,
                        color,
                    };
                    small.shield();
                }
                w => g.weapon(w),
            },
            4 if !profile.drawn => pixel_art(p, center, r * 0.09, &INTERACT, false),
            4 if label == "Thrust" || label == "High Thrust" => {
                g.solid(&[(-6., 1.), (13., -9.), (9., -4.), (-5., 4.)]);
                g.line(&[(-8., -1.), (-4., 7.)], 2.);
                g.line(&[(-6., 3.), (-12., 6.)], 2.5);
            }
            4 if profile.weapon == SwordShield => {
                g.blade(-1.);
            }
            6 => pixel_art(p, center, r * 0.092, &EVADE, false),
            7 => pixel_art(p, center, r * 0.085, &SHEATHE, false),
            8 if !profile.drawn => pixel_art(p, center, r * 0.076, &SPRINT, false),
            8 if matches!(profile.weapon, SwordShield | Lance | Gunlance | GreatSword) => {
                pixel_art(p, center, r * 0.082, &GUARD, false);
            }
            8 if matches!(profile.weapon, Bow | LightBowgun | HeavyBowgun) => {
                pixel_art(p, center, r * 0.082, &AIM, false);
            }
            8 => {
                g.weapon(profile.weapon);
            }

            5 if !profile.drawn || profile.weapon == SwordShield => g.leap(),
            9 if profile.weapon == SwordShield => g.rising(),
            13 if profile.weapon == SwordShield => {
                g.shield();
                g.solid(&[(2., 3.), (3., -2.), (12., -11.), (11., -5.)]);
                g.line(&[(1., -1.), (7., 5.)], 1.9);
            }
            5 => {
                g.weapon(profile.weapon);
            }
            9 => {
                g.weapon(profile.weapon);
            }
            13 if profile.weapon != Gunlance => {
                g.shield();
                g.blade(1.);
            }
            _ if label == "Reload" => pixel_art(p, center, r * 0.09, &RELOAD, false),
            _ => {
                g.weapon(profile.weapon);
            }
        }
    }
    // Apply identical pixel accents to the live texture and fallback artwork.
    if weapon_action {
        let effect = |x, y, scale: f32, rows: &[&str]| {
            pixel_art(p, g.at(x, y), g.unit * scale, rows, true);
        };
        match slot {
            4 => effect(0., 9., 1.68, &SWEEP),
            5 if profile.drawn && profile.weapon == HeavyBowgun => effect(0., 9., 1.65, &CROUCH),
            5 => effect(0., -9., -1.68, &SWEEP),
            8 if profile.weapon == Hammer => {
                for d in [-1., 1.] {
                    effect(11. * d, 0., 1.65 * d, &CHARGE);
                }
            }
            8 => {
                let arc = if profile.weapon == SwitchAxe {
                    &MORPH
                } else {
                    &SPIN
                };
                for d in [-1., 1.] {
                    effect(0., -8.5 * d, 1.65 * d, arc);
                }
            }
            9 => effect(9., 0., 1.8, &RISE),
            13 => {
                effect(-10., -1., 1.6, &BRACE);
                effect(1., 10., 1.42, &SWEEP);
            }
            _ => {}
        }
    }
    let size = (height * 0.026).min(r * 0.49).max(7.);
    let font = FontId::proportional(size);
    let at = center + vec2(0., r + size * 0.12);
    p.text(
        at + vec2(0., 1.),
        Align2::CENTER_CENTER,
        label,
        font.clone(),
        Color32::BLACK,
    );
    p.text(
        at,
        Align2::CENTER_CENTER,
        label,
        font,
        if held {
            GOLD
        } else {
            Color32::from_rgb(255, 245, 220)
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marked_actions_use_shaded_pixel_runs_with_or_without_the_game_texture() {
        use Weapon::*;
        let ctx = egui::Context::default();
        for (weapon, slot) in [
            (GreatSword, 9),
            (LongSword, 8),
            (SwordShield, 9),
            (SwordShield, 13),
            (DualBlades, 8),
            (Hammer, 8),
            (HuntingHorn, 8),
            (Lance, 9),
            (Lance, 13),
            (Gunlance, 9),
            (SwitchAxe, 8),
            (HeavyBowgun, 5),
            (SwordShield, 6),
            (SwordShield, 7),
            (SwordShield, 4),
            (SwordShield, 8),
        ] {
            let profile = Attack {
                weapon,
                drawn: !(weapon == SwordShield && matches!(slot, 4 | 8)),
            };
            let (_, label) = profile.binding(slot).unwrap();
            for icon in [None, Some(egui::TextureId::User(42))] {
                let output = ctx.run(Default::default(), |ctx| {
                    button(
                        &ctx.debug_painter(),
                        egui::pos2(40., 40.),
                        26.,
                        slot,
                        label,
                        profile,
                        icon,
                        false,
                        540.,
                    );
                });
                let shades = if !profile.drawn || matches!(slot, 6 | 7) {
                    [
                        Color32::from_rgb(248, 88, 88),
                        Color32::from_rgb(205, 73, 73),
                    ]
                } else {
                    [
                        Color32::from_rgb(255, 218, 122),
                        Color32::from_rgb(232, 153, 52),
                    ]
                };
                for shade in shades {
                    assert!(
                        output.shapes.iter().any(|s| {
                            let Shape::Mesh(m) = &s.shape else {
                                return false;
                            };
                            m.vertices.len() % 4 == 0
                                && m.vertices.chunks_exact(4).any(|q| {
                                    q.iter().all(|v| v.color == shade)
                                        && q[0].pos.y == q[1].pos.y
                                        && q[0].pos.x == q[2].pos.x
                                })
                        }),
                        "{weapon:?} {label} {icon:?} lacks pixel shading"
                    );
                }
            }
        }
    }
}
