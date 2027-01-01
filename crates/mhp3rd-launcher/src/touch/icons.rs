use super::{Attack, Weapon};
use egui::{vec2, Align2, Color32, FontId, Painter, Pos2, Shape, Stroke, Vec2};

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
const OPTION: [&str; 15] = [
    "......554......",
    ".54...543...43.",
    ".554.55443.432.",
    "..54443333322..",
    "...543322232...",
    "..5432...3432..",
    "55432.....43221",
    "54332.....43211",
    "43322.....32211",
    "..4323...4321..",
    "...333444322...",
    "..33222222221..",
    ".322.33221.221.",
    ".21...321...21.",
    "......321......",
];
const CHANGE: [&str; 15] = [
    "...............",
    "...55.....44...",
    "..55554.44443..",
    ".5555444433332.",
    "555544333333322",
    "554544433332322",
    ".43.5443332.22.",
    "....5443332....",
    "....5443332....",
    "....5443332....",
    "....5443332....",
    "....5443332....",
    "....4333322....",
    "....3222221....",
    "...............",
];
const BATH: [&str; 15] = [
    ".......5.......",
    "...5..54...5...",
    "..54..4...54...",
    "..4....4..4....",
    "...4..43...4...",
    "..43..3...43...",
    "..3.......3....",
    "...555...444...",
    ".55.........44.",
    "54...........43",
    "544.........432",
    ".4455544433332.",
    "..33444443322..",
    "....3222221....",
    "...............",
];

const STAND_UP: [&str; 15] = [
    "....554........",
    "...55443.......",
    "...54433....5..",
    "....332....554.",
    "..........55443",
    "..555444..33222",
    ".55444332...4..",
    ".43544332...4..",
    ".43544332...3..",
    ".32544321...2..",
    "....434........",
    "...54.43.......",
    "...43.43.......",
    "..543.443......",
    "..332.332......",
];
const GESTURE: [&str; 15] = [
    "..........5....",
    "......5...4..5.",
    ".......4....4..",
    "....54.........",
    "...5543....54..",
    "...5432....43..",
    "....32....43...",
    "..555544443....",
    ".544443332.....",
    ".435443........",
    ".325443........",
    ".2.5433........",
    "...43.43.......",
    "..54...43......",
    "..32...32......",
];
const BEACON: [&str; 15] = [
    "...............",
    "...54.....43...",
    "..54.......43..",
    ".54..54.43..43.",
    ".5..54...43..3.",
    "54..5.555.3..32",
    "54.54.543.32.32",
    "43..4.432.2..21",
    ".4..32.3.21..2.",
    ".32..2.3.1..21.",
    "..32..54...21..",
    "...2..543..1...",
    "......432......",
    ".....54321.....",
    "....4322211....",
];
const CONFIRM: [&str; 15] = [
    "...............",
    "...............",
    "............54.",
    "...........554.",
    "..........5543.",
    ".........55432.",
    ".54.....55432..",
    ".554...55432...",
    "..554.55432....",
    "...5555432.....",
    "....55432......",
    ".....432.......",
    "......2........",
    "...............",
    "...............",
];
const CANCEL: [&str; 15] = [
    "...............",
    "...............",
    "..54.......43..",
    "..554.....432..",
    "...554...432...",
    "....554.432....",
    ".....55432.....",
    "......432......",
    ".....54332.....",
    "....543.322....",
    "...543...321...",
    "..432.....221..",
    "..32.......11..",
    "...............",
    "...............",
];
const ENTER: [&str; 15] = [
    ".....555543....",
    "....55443321...",
    ".........4321..",
    "...........321.",
    "....54.....221.",
    "...554.....221.",
    "..55555543.221.",
    ".544444443.221.",
    "..43333321.221.",
    "...332.....221.",
    "....32.....221.",
    "...........221.",
    ".........33211.",
    "....222211111..",
    ".....222111....",
];
const DESTINATION: [&str; 15] = [
    ".....5554......",
    "...5544443.....",
    "..554333321....",
    "..543.554.21...",
    ".543.54432.21..",
    ".543.43321.21..",
    ".543..321..21..",
    "..543..2..21...",
    "..432.....21...",
    "...321...21....",
    "....21..21.....",
    ".....2121......",
    "......21.......",
    "..4333333321...",
    ".322222222211..",
];
const SAVE_DATA: [&str; 15] = [
    ".55555555543...",
    "5543333344321..",
    "543.554.43.221.",
    "543.554.43..21.",
    "543.443.43..21.",
    "54333333332221.",
    "54322222222221.",
    "542..55554..21.",
    "542.5544432.21.",
    "542.5433321.21.",
    "542.5444431.21.",
    "542.5433321.21.",
    "432.4333321.21.",
    ".322222222221..",
    "..1111111111...",
];
const EXIT: [&str; 15] = [
    "....555543.....",
    "..554433221....",
    ".55421.........",
    ".543...........",
    "543......54....",
    "542......554...",
    "542..55555543..",
    "432..544444443.",
    "431..43333321..",
    "321......332...",
    "321......32....",
    ".321...........",
    ".33211.........",
    "..222211111....",
    "....222111.....",
];
const ARROW_UP: [&str; 5] = ["...5...", "..554..", ".55432.", "5543211", "..432.."];
const ARROW_DOWN: [&str; 5] = ["..543..", "5543211", ".44321.", "..321..", "...2..."];
const ARROW_LEFT: [&str; 7] = ["...5.", "..54.", ".5434", "55432", ".4322", "..32.", "...1."];
const ARROW_RIGHT: [&str; 7] = [".5...", ".54..", "5543.", "44321", "3321.", ".22..", ".1..."];
const STICK_BASE: [&str; 25] = [
    "........111111111........",
    "......1133444443311......",
    "....11344000000044311....",
    "...1340000000000000431...",
    "..134000000020000000431..",
    "..140000000232000000041..",
    ".13400000000000000000431.",
    ".13000000000000000000031.",
    "1340000000000000000000431",
    "1300000000000000000000031",
    "1400000000000000000000041",
    "1400200000000000000020041",
    "1402300000002000000032041",
    "1400200000000000000020041",
    "1400000000000000000000041",
    "1300000000000000000000031",
    "1340000000000000000000431",
    ".13000000000000000000031.",
    ".13400000000000000000431.",
    "..140000000232000000041..",
    "..134000000020000000431..",
    "...1340000000000000431...",
    "....11344000000044311....",
    "......1122333332211......",
    "........111111111........",
];
const STICK_KNOB: [&str; 13] = [
    "....11111....",
    "..114555411..",
    ".14555554431.",
    ".15543334431.",
    "1454355433221",
    "1553554432221",
    "1553544332221",
    "1543443322221",
    "1443333222221",
    ".13432222221.",
    ".13322222211.",
    "..112222211..",
    "....11111....",
];

fn weapon_rows(weapon: Weapon) -> &'static [&'static str; 15] {
    use Weapon::*;
    match weapon {
        GreatSword => &[
            "...........555.",
            "..........5544.",
            ".........55443.",
            "........55443..",
            ".......55443...",
            "......55443....",
            "..5..55443.....",
            "..5455443......",
            "...54443.......",
            "...43344.......",
            "..43..321......",
            ".43............",
            "32.............",
            "...............",
            "...............",
        ],
        LongSword => &[
            ".............55",
            "............54.",
            "...........543.",
            "..........543..",
            ".........543...",
            "........543....",
            ".......543.....",
            "......543......",
            "...5.543.......",
            "...4543........",
            "...343.........",
            "..43.4.........",
            ".43............",
            "32.............",
            "...............",
        ],
        SwordShield => &[
            ".............5.",
            ".5555.......54.",
            "544432.....543.",
            "545432....543..",
            "544332...543...",
            "533322.5.43....",
            ".43321.453.....",
            ".3322...43.....",
            "..32...3.4.....",
            "..2...32.......",
            "...............",
            "...............",
            "...............",
            "...............",
            "...............",
        ],
        DualBlades => &[
            ".5...........5.",
            ".54.........54.",
            "..54.......54..",
            "..543.....543..",
            "...543...543...",
            "....543.543....",
            ".....54543.....",
            "....5.543.3....",
            "...4543.432....",
            "..432.....321..",
            ".32.........21.",
            "...............",
            "...............",
            "...............",
            "...............",
        ],
        Hammer => &[
            ".....5554......",
            "....554443.....",
            "...55444432....",
            "...544444321...",
            "....34444321...",
            ".....333321....",
            "......54.2.....",
            ".....543.......",
            "....543........",
            "...543.........",
            "..543..........",
            ".432...........",
            "321............",
            "...............",
            "...............",
        ],
        HuntingHorn => &[
            ".......554.....",
            "......55443....",
            ".....5544321...",
            ".....54432.1...",
            "......5432.....",
            ".......543.....",
            "......543......",
            ".....543.......",
            "....543...43...",
            "...543...432...",
            "..543...4321...",
            "..43222321.....",
            "...332221......",
            "...............",
            "...............",
        ],
        ChargeBlade => &psp_hle::charge_blade::ORIGINAL_CB_GLYPH,
        Lance => &[
            "............555",
            "..........55543",
            "........5554432",
            ".......5544332.",
            "......5543321..",
            ".....544321....",
            "..5.54321......",
            "..54321........",
            "...432.........",
            "..43.32........",
            ".43............",
            "32.............",
            "...............",
            "...............",
            "...............",
        ],
        Gunlance => &[
            "..........54.55",
            ".........554543",
            "........554443.",
            ".......554432..",
            "......554332...",
            "....5554321....",
            "...543321......",
            "..54321........",
            ".5432.32.......",
            "4321..21.......",
            "...............",
            "...............",
            "...............",
            "...............",
            "...............",
        ],
        SwitchAxe => &[
            ".....55554.....",
            "....5544432....",
            "...55433321....",
            "..5543..554....",
            "..543..5443....",
            "...3..5432.....",
            "......543......",
            ".....543.......",
            "....543........",
            "...543.........",
            "..432..........",
            ".321...........",
            "...............",
            "...............",
            "...............",
        ],
        Bow => &[
            "..55.........55",
            ".54.2.......54.",
            "54...2.....54..",
            "53....2...54...",
            "43.....2.54....",
            ".43.....54.....",
            "..43...54.2....",
            "...43.54...2...",
            "....454.....2..",
            "....543......32",
            "...54.43....32.",
            "..54...433321..",
            "...............",
            "...............",
            "...............",
        ],
        LightBowgun => &[
            ".............5.",
            "......554...54.",
            ".....54.3..54..",
            "....54...554...",
            "...54...5432...",
            "..555555432....",
            "....544321.....",
            "...543.32......",
            "..543..21......",
            ".432...........",
            "321............",
            "...............",
            "...............",
            "...............",
            "...............",
        ],
        HeavyBowgun => &[
            "............55.",
            ".....5554..554.",
            "....54432.554..",
            "...54..555543..",
            "..55555544321..",
            "..4444443321...",
            "...43322321....",
            "..5432..32.....",
            ".5432...21.....",
            "4321...........",
            "...............",
            "...............",
            "...............",
            "...............",
            "...............",
        ],
    }
}

pub(crate) fn weapon_logo(p: &Painter, center: Pos2, step: f32, weapon: Weapon, sweep: bool) {
    pixel_art(p, center, step, weapon_rows(weapon), sweep);
}

// Batch horizontal pixel runs into one mesh per symbol. Nearest, square
// edges stay consistent with the equipped texture at every touch scale.
fn pixel_art(p: &Painter, center: Pos2, step: f32, rows: &[&str], sweep: bool) {
    pixel_art_grid(p, center, step, rows, sweep, None);
}

fn pixel_art_grid(
    p: &Painter,
    center: Pos2,
    step: f32,
    rows: &[&str],
    sweep: bool,
    bg: Option<Color32>,
) {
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
            let color = match value {
                b'.' => continue,
                b'0' => match bg {
                    Some(c) => c,
                    None => continue,
                },
                b'1'..=b'5' => palette[(value - b'1') as usize],
                _ => continue,
            };
            let min = origin + vec2(start as f32, y as f32) * step;
            let max = origin + vec2(x as f32, (y + 1) as f32) * step;
            mesh.add_colored_rect(egui::Rect::from_two_pos(min, max), color);
        }
    }
    p.add(Shape::mesh(mesh));
}

pub(super) fn stick(p: &Painter, center: Pos2, r: f32, movement: Vec2, held: bool) {
    let fill = Color32::from_rgba_unmultiplied(18, 12, 10, if held { 172 } else { 132 });
    pixel_art_grid(p, center, r * 0.08, &STICK_BASE, false, Some(fill));
    let knob = center + movement * (r * 0.54);
    pixel_art(p, knob, r * 0.068, &STICK_KNOB, held);
}

pub(super) fn option(p: &Painter, center: Pos2, r: f32) {
    pixel_art(p, center, r * 0.088, &OPTION, false);
}

pub(super) fn change(p: &Painter, center: Pos2, r: f32) {
    pixel_art(p, center, r * 0.09, &CHANGE, false);
}

pub(super) fn bath(p: &Painter, center: Pos2, r: f32) {
    pixel_art(p, center, r * 0.09, &BATH, false);
}

pub(super) fn sprint(p: &Painter, center: Pos2, r: f32) {
    pixel_art(p, center, r * 0.085, &SPRINT, false);
}

pub(super) fn stand_up(p: &Painter, center: Pos2, r: f32) {
    pixel_art(p, center, r * 0.09, &STAND_UP, false);
}

pub(super) fn gesture(p: &Painter, center: Pos2, r: f32) {
    pixel_art(p, center, r * 0.09, &GESTURE, false);
}

pub(super) fn beacon(p: &Painter, center: Pos2, r: f32) {
    pixel_art(p, center, r * 0.088, &BEACON, false);
}

pub(super) fn confirm(p: &Painter, center: Pos2, r: f32) {
    pixel_art(p, center, r * 0.088, &CONFIRM, false);
}

pub(super) fn cancel(p: &Painter, center: Pos2, r: f32) {
    pixel_art(p, center, r * 0.088, &CANCEL, false);
}

pub(super) fn enter(p: &Painter, center: Pos2, r: f32) {
    pixel_art(p, center, r * 0.088, &ENTER, false);
}

pub(super) fn interact(p: &Painter, center: Pos2, r: f32) {
    pixel_art(p, center, r * 0.088, &INTERACT, false);
}

pub(super) fn destination(p: &Painter, center: Pos2, r: f32) {
    pixel_art(p, center, r * 0.09, &DESTINATION, false);
}

pub(super) fn save_data(p: &Painter, center: Pos2, r: f32) {
    pixel_art(p, center, r * 0.09, &SAVE_DATA, false);
}

pub(super) fn exit(p: &Painter, center: Pos2, r: f32, confirm: bool) {
    pixel_art(p, center, r * 0.088, &EXIT, confirm);
}

pub(super) fn dpad(p: &Painter, center: Pos2, r: f32, buttons: u32) {
    let step = r * 0.088;
    let offset = r * 0.54;
    for (mask, dx, dy, rows) in [
        (0x10_u32, 0., -offset, &ARROW_UP[..]),
        (0x20, offset, 0., &ARROW_RIGHT[..]),
        (0x40, 0., offset, &ARROW_DOWN[..]),
        (0x80, -offset, 0., &ARROW_LEFT[..]),
    ] {
        pixel_art(p, center + vec2(dx, dy), step, rows, buttons & mask != 0);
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
    let unit = r / if featured { 21. } else { 18. };
    let at = |x: f32, y: f32| center + vec2(x, y) * unit;
    use Weapon::*;
    // Keep utility glyphs independent of which hand holds the weapon.
    let weapon_action = match slot {
        3 | 5 | 9 => true,
        4 => profile.drawn && !profile.gun(),
        8 => {
            profile.drawn
                && matches!(
                    profile.weapon,
                    SwitchAxe | LongSword | Hammer | DualBlades | HuntingHorn | ChargeBlade
                )
        }
        13 => matches!(profile.weapon, SwordShield | Lance | ChargeBlade),
        _ => false,
    };
    if weapon_action {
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
        if let Some(texture) = icon {
            p.image(
                texture,
                egui::Rect::from_center_size(at(x, y), vec2(0.8, 1.) * (r * size)),
                egui::Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::WHITE,
            );
        } else {
            weapon_logo(p, at(x, y), r * 0.064 * size, profile.weapon, false);
        }
        // Apply identical pixel accents to the live texture and fallback artwork.
        let effect = |x, y, scale: f32, rows: &[&str]| {
            pixel_art(p, at(x, y), unit * scale, rows, true);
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
    } else {
        match slot {
            4 if !profile.drawn => pixel_art(p, center, r * 0.09, &INTERACT, false),
            6 => pixel_art(p, center, r * 0.092, &EVADE, false),
            7 => pixel_art(p, center, r * 0.085, &SHEATHE, false),
            8 if !profile.drawn => pixel_art(p, center, r * 0.076, &SPRINT, false),
            8 if matches!(profile.weapon, SwordShield | Lance | Gunlance | GreatSword) => {
                pixel_art(p, center, r * 0.082, &GUARD, false);
            }
            8 if matches!(profile.weapon, Bow | LightBowgun | HeavyBowgun) => {
                pixel_art(p, center, r * 0.082, &AIM, false);
            }
            _ if label == "Reload" => pixel_art(p, center, r * 0.09, &RELOAD, false),
            _ => weapon_logo(p, center, r * 0.082, profile.weapon, false),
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
            (ChargeBlade, 8),
            (ChargeBlade, 9),
            (ChargeBlade, 13),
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

    #[test]
    fn menu_icons_use_shaded_pixel_runs() {
        let ctx = egui::Context::default();
        for w in Weapon::ALL {
            let output = ctx.run(Default::default(), |ctx| {
                weapon_logo(&ctx.debug_painter(), egui::pos2(40., 40.), 2., w, false);
            });
            assert!(!output.shapes.is_empty(), "{w:?} logo empty");
        }
        for draw in [option, beacon, confirm, cancel, stand_up, gesture, change, bath, sprint, enter, interact, save_data, destination] {
            let output = ctx.run(Default::default(), |ctx| {
                draw(&ctx.debug_painter(), egui::pos2(40., 40.), 26.);
            });
            for shade in [
                Color32::from_rgb(248, 88, 88),
                Color32::from_rgb(205, 73, 73),
                Color32::from_rgb(141, 50, 50),
            ] {
                assert!(output.shapes.iter().any(|s| {
                    let Shape::Mesh(m) = &s.shape else {
                        return false;
                    };
                    m.vertices.len() % 4 == 0
                        && m.vertices.chunks_exact(4).any(|q| {
                            q.iter().all(|v| v.color == shade)
                                && q[0].pos.y == q[1].pos.y
                                && q[0].pos.x == q[2].pos.x
                        })
                }));
            }
        }
        let exit_idle = ctx.run(Default::default(), |ctx| {
            exit(&ctx.debug_painter(), egui::pos2(40., 40.), 26., false);
        });
        assert!(exit_idle.shapes.iter().any(|s| {
            let Shape::Mesh(m) = &s.shape else {
                return false;
            };
            m.vertices
                .iter()
                .any(|v| v.color == Color32::from_rgb(248, 88, 88))
        }));
        let exit_confirm = ctx.run(Default::default(), |ctx| {
            exit(&ctx.debug_painter(), egui::pos2(40., 40.), 26., true);
        });
        assert!(exit_confirm.shapes.iter().any(|s| {
            let Shape::Mesh(m) = &s.shape else {
                return false;
            };
            m.vertices
                .iter()
                .any(|v| v.color == Color32::from_rgb(255, 218, 122))
        }));
        let dpad_out = ctx.run(Default::default(), |ctx| {
            dpad(&ctx.debug_painter(), egui::pos2(40., 40.), 26., 0x10);
        });
        assert!(dpad_out.shapes.iter().any(|s| {
            let Shape::Mesh(m) = &s.shape else {
                return false;
            };
            m.vertices
                .iter()
                .any(|v| v.color == Color32::from_rgb(255, 218, 122))
        }));
        let stick_idle = ctx.run(Default::default(), |ctx| {
            stick(&ctx.debug_painter(), egui::pos2(60., 60.), 40., Vec2::ZERO, false);
        });
        assert!(stick_idle.shapes.iter().all(|s| matches!(s.shape, Shape::Mesh(_))));
        assert!(stick_idle.shapes.iter().any(|s| {
            let Shape::Mesh(m) = &s.shape else {
                return false;
            };
            m.vertices
                .iter()
                .any(|v| v.color == Color32::from_rgb(248, 88, 88))
        }));
        let stick_held = ctx.run(Default::default(), |ctx| {
            stick(
                &ctx.debug_painter(),
                egui::pos2(60., 60.),
                40.,
                Vec2::new(1., 0.),
                true,
            );
        });
        assert!(stick_held.shapes.iter().any(|s| {
            let Shape::Mesh(m) = &s.shape else {
                return false;
            };
            m.vertices
                .iter()
                .any(|v| v.color == Color32::from_rgb(255, 218, 122))
        }));
    }
}
