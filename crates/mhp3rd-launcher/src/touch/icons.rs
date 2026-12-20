use super::{Attack, Weapon};
use egui::{vec2, Align2, Color32, FontId, Painter, Pos2, Shape, Stroke};

const GOLD: Color32 = Color32::from_rgb(255, 202, 108);

// All silhouettes use the same 40-unit grid so the editor and gameplay scale together.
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
    fn shield(&self) {
        self.line(
            &[
                (-11., -2.),
                (-5., -4.),
                (1., -2.),
                (0., 5.),
                (-5., 10.),
                (-10., 5.),
                (-11., -2.),
            ],
            1.9,
        );
        self.line(&[(-5., -1.), (-5., 6.)], 1.5);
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
        self.trail((-6., -7.), (1., -16.), (13., -6.), 3.8);
        self.trail((-3., -4.), (3., -11.), (9., -6.), 2.2);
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

    fn hunter(&self, run: bool) {
        let x = if run { 4. } else { 0. };
        self.p
            .circle_filled(self.at(x, -9.), self.unit * 2.7, self.color);
        self.solid(&[(x - 3., -5.), (x + 3., -5.), (1., 3.), (-4., 3.)]);
        self.line(&[(-2., 4.), (-7., 9.), (-12., 8.)], 3.);
        self.line(&[(0., 4.), (6., 5.), (9., 11.)], 3.);
        self.line(&[(x - 2., -4.), (-6., -3.), (-10., -7.)], 2.3);
        self.line(&[(x + 2., -3.), (7., 0.), (11., -5.)], 2.3);
        if !run {
            self.trail((-12., -1.), (-4., -16.), (14., -9.), 2.5);
        }
    }
}

pub(super) fn button(
    p: &Painter,
    center: Pos2,
    r: f32,
    slot: usize,
    mask: u32,
    label: &str,
    profile: Attack,
    held: bool,
    height: f32,
) {
    let featured = slot == 8;
    let warm = Color32::from_rgb(232, 215, 181);
    let color = if held {
        GOLD
    } else {
        Color32::from_rgb(211, 196, 168)
    };
    let rim = if held {
        GOLD
    } else {
        warm.gamma_multiply(0.32)
    };
    p.circle(
        center,
        r,
        Color32::from_rgba_unmultiplied(19, 13, 8, if held { 182 } else { 93 }),
        Stroke::new((r * 0.029).max(1.), rim),
    );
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
        6 => g.hunter(true),
        7 if mask == 0x8000 && profile.drawn => g.blade(1.),
        7 => {
            g.line(&[(-5., -11.), (5., -11.)], 3.);
            g.line(&[(0., -8.), (0., -3.)], 6.);
            g.solid(&[
                (3., -4.),
                (8., 1.),
                (7., 8.),
                (4., 11.),
                (-4., 11.),
                (-7., 8.),
                (-8., 1.),
                (-3., -4.),
            ]);
            let dark = Color32::from_rgb(60, 45, 33);
            p.line_segment(
                [g.at(-4., 4.), g.at(4., 4.)],
                Stroke::new(g.unit * 2., dark),
            );
            p.line_segment([g.at(0., 0.), g.at(0., 8.)], Stroke::new(g.unit * 2., dark));
        }
        8 if !profile.drawn => g.hunter(true),
        8 if matches!(profile.weapon, SwordShield | Lance | Gunlance | GreatSword) => {
            let shield = Glyph {
                p,
                center: g.at(6., -3.),
                unit: g.unit * 1.3,
                color,
            };
            shield.shield();
            g.trail((-13., 1.), (-6., -15.), (12., -9.), 2.);
        }
        8 if matches!(profile.weapon, Bow | LightBowgun | HeavyBowgun) => {
            p.circle_stroke(center, r * 0.41, Stroke::new(g.unit * 2., color));
            g.line(&[(-12., 0.), (12., 0.)], 1.6);
            g.line(&[(0., -12.), (0., 12.)], 1.6);
        }
        8 => {
            g.weapon(profile.weapon);
            g.trail((-13., 0.), (-6., -18.), (14., -10.), 3.);
            g.trail((13., 0.), (6., 18.), (-14., 10.), 3.);
        }

        5 if !profile.drawn => g.hunter(false),
        5 => {
            g.weapon(profile.weapon);
            g.trail((-13., -4.), (-6., -16.), (13., -9.), 3.);
        }
        9 => {
            g.weapon(profile.weapon);
            g.trail((1., -12.), (16., -7.), (11., 9.), 3.);
        }
        13 if profile.weapon != Gunlance => {
            g.shield();
            g.blade(1.);
        }
        _ if label == "Reload" => {
            g.trail((-10., 1.), (-8., -17.), (9., -6.), 3.);
            g.solid(&[(-13., -2.), (-5., -2.), (-9., 5.)]);
            g.line(&[(0., 9.), (7., -3.)], 5.);
        }
        _ => {
            g.weapon(profile.weapon);
            g.trail((12., 1.), (2., 15.), (-14., 3.), 3.5);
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
