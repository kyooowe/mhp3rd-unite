use crate::config::LauncherConfig;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Painter, Rect, Stroke, StrokeKind};
use psp_hle::{
    ge::KeyboardPrompts,
    weapon::{Combat, Weapon::*, WeaponState},
};

const T: u32 = 0x1000;
const O: u32 = 0x2000;
const X: u32 = 0x4000;
const S: u32 = 0x8000;
const R: u32 = 0x200;
const L: u32 = 0x100;
// HUD-only bit outside the PSP button mask.
pub(crate) const CYCLE_TARGET: u32 = 1 << 16;
const SELECT: u32 = 1;
const START: u32 = crate::PSP_START_BUTTON;
type Hint = (&'static str, u32);

// PSP commands only. A weapon mode that cannot be distinguished from the
// current actor snapshot gets a combined label instead of a guessed mode.
fn moves(c: Combat) -> [Hint; 4] {
    if !c.drawn {
        let draw = match c.weapon {
            GreatSword => "Draw Great Sword",
            SwordShield => "Draw Sword & Shield",
            Hammer => "Draw Hammer",
            Lance => "Draw Lance",
            HeavyBowgun => "Draw Heavy Bowgun",
            LightBowgun => "Draw Light Bowgun",
            LongSword => "Draw Long Sword",
            SwitchAxe => "Draw Switch Axe",
            Gunlance => "Draw Gunlance",
            Bow => "Draw Bow",
            DualBlades => "Draw Dual Blades",
            HuntingHorn => "Draw Hunting Horn",
            ChargeBlade => "Draw Charge Blade",
        };
        return [(draw, T), ("Use Item", S), ("Sprint", R), ("Evade", X)];
    }
    if let WeaponState::Charging { level } = c.state {
        let release = match level {
            0 => "Release Slash",
            1 => "Release Lv. 1",
            2 => "Release Lv. 2",
            3 => "Release Lv. 3",
            _ => "Release Lv. 4",
        };
        match c.weapon {
            Bow => {
                return [
                    (release, T),
                    ("Arc Shot", if level >= 3 { T | O } else { 0 }),
                    ("Aim", R),
                    ("Cancel", X),
                ]
            }
            GreatSword if c.buttons & T != 0 => return [(release, T), ("", 0), ("", 0), ("", 0)],
            Hammer => return [(release, R), ("Cancel Charge", X), ("", 0), ("", 0)],
            _ => {}
        }
    }
    let r = c.buttons & R != 0;
    let empty = matches!(c.state, WeaponState::Magazine { loaded: 0, .. });
    let can_reload = !matches!(
        c.state,
        WeaponState::Magazine {
            can_reload: false,
            ..
        }
    );
    match c.weapon {
        GreatSword if r => [("Kick", R | T), ("Guard", R), ("Evade", X), ("Sheathe", S)],
        GreatSword => [
            ("Charged Slash (hold)", T),
            ("Wide Slash", O),
            ("Rising Slash", T | O),
            ("Guard", R),
        ],
        SwordShield if r => [
            ("Rising Slash", R | T),
            ("Guard Slash", R | O),
            ("Use Item", R | S),
            ("Guard", R),
        ],
        SwordShield => [
            ("Chop", T),
            ("Side Slash", O),
            ("Jumping Slash", T | O),
            ("Guard", R),
        ],
        Hammer if r => [
            ("Release Charge", R),
            ("Cancel Charge", X),
            ("", 0),
            ("", 0),
        ],
        Hammer => [
            ("Overhead Smash", T),
            ("Side Smash", O),
            ("Charge (hold)", R),
            ("Evade", X),
        ],
        Lance if r => [
            ("Guard Thrust", R | T),
            ("Counter Thrust", R | O),
            ("Dash Attack", R | T | O),
            ("Guard", R),
        ],
        Lance => [
            ("Mid Thrust", T),
            ("High Thrust", O),
            ("Wide Sweep", T | O),
            ("Guard", R),
        ],
        HeavyBowgun => [
            ("Fire", if empty { 0 } else { O }),
            ("Reload", if can_reload { T } else { 0 }),
            ("Aim (hold)", R),
            ("Crouching Fire", T | O),
        ],
        LightBowgun => [
            ("Fire", if empty { 0 } else { O }),
            ("Reload", if can_reload { T } else { 0 }),
            ("Aim (hold)", R),
            ("Melee Attack", SELECT),
        ],
        LongSword => [
            ("Step Slash", T),
            ("Thrust", O),
            ("Fade Slash", T | O),
            ("Spirit Blade", R),
        ],
        SwitchAxe => [
            ("Overhead Slash", T),
            ("Side Slash", O),
            (axe_special(c.state), T | O),
            (axe_morph(c.state), R),
        ],
        Gunlance if r => [
            ("Guard Thrust", R | T),
            ("Reload", if can_reload { R | O } else { 0 }),
            ("Wyvern's Fire", R | T | O),
            ("Guard", R),
        ],
        Gunlance => [
            (
                if c.moving {
                    "Lunging Thrust"
                } else {
                    "Forward Thrust"
                },
                T,
            ),
            if empty {
                ("Reload", R | O)
            } else {
                ("Shell", O)
            },
            ("Rising Slash", T | O),
            ("Guard", R),
        ],
        Bow if c.buttons & T != 0 => [
            ("Release to Fire", T),
            ("Arc Shot (charged)", T | O),
            ("Aim", R),
            ("Cancel", X),
        ],
        Bow => [
            ("Draw String (hold)", T),
            ("Melee Attack", O),
            ("Apply Coating", T | O),
            ("Aim", R),
        ],
        DualBlades => [
            ("Double Slash", T),
            ("Spin Slash", O),
            (
                match c.state {
                    WeaponState::Blades { demon: true, .. } => "Demon Dance",
                    WeaponState::Blades {
                        archdemon: true, ..
                    } => "Demon Flurry",
                    WeaponState::Blades { .. } => "Lunge",
                    _ => "Lunge / Demon Dance",
                },
                T | O,
            ),
            (demon_toggle(c.state), R),
        ],
        HuntingHorn => [
            (
                if c.moving {
                    "Forward Smash"
                } else {
                    "Left Swing"
                },
                T,
            ),
            ("Right Swing", O),
            (
                if c.moving {
                    "Smash"
                } else {
                    "Backwards Strike"
                },
                T | O,
            ),
            ("Perform", R),
        ],
        ChargeBlade => match c.state {
            WeaponState::ChargeBlade {
                axe: true,
                phials,
                shield_secs,
                ..
            } => [
                ("Rising / Overhead", T),
                ("Element Discharge", O),
                (if shield_secs > 0 && phials > 0 { "SAED" } else { "AED" }, T | O),
                ("Morph to Sword", R),
            ],
            _ if r => [
                ("Morph to Axe", R | T),
                ("Charge Phials", R | O),
                ("Guard", R),
                ("Evade", X),
            ],
            _ => [
                ("Weak Slash", T),
                ("Tap / Hold Double Slash", O),
                ("Shield Thrust / AED", T | O),
                ("Guard / Phials", R),
            ],
        },
    }
}

fn demon_toggle(state: WeaponState) -> &'static str {
    match state {
        WeaponState::Blades { demon: true, .. } => "Exit Demon Mode",
        _ => "Demon Mode",
    }
}

fn axe_special(state: WeaponState) -> &'static str {
    match state {
        WeaponState::Axe { sword: true, .. } => "Element Discharge",
        WeaponState::Axe { sword: false, .. } => "Rising Slash",
        _ => "Rise / Discharge",
    }
}

fn axe_morph(state: WeaponState) -> &'static str {
    match state {
        WeaponState::Axe { sword: true, .. } => "Morph to Axe",
        WeaponState::Axe { gauge: 0..=41, .. } => "Reload",
        WeaponState::Axe { .. } => "Morph to Sword",
        _ => "Morph / Reload",
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct GuideRow {
    hint: Hint,
    available: bool,
    combo: bool,
}

fn guide_rows(c: Combat) -> [GuideRow; 4] {
    let normal = |hint| GuideRow {
        hint,
        available: true,
        combo: false,
    };
    if !c.drawn {
        return moves(c).map(normal);
    }
    // Keep a complete set of slots even when ammo or charge gates an input.
    let neutral = Combat {
        buttons: 0,
        followups: None,
        state: match c.state {
            WeaponState::Magazine { .. } | WeaponState::Charging { .. } => WeaponState::Unknown,
            state => state,
        },
        ..c
    };
    let mut slots = moves(neutral);
    let charging = matches!(c.state, WeaponState::Charging { .. })
        && (matches!(c.weapon, Hammer | Bow) || (c.weapon == GreatSword && c.buttons & T != 0));
    if !charging {
        if let Some(rows) = timed_rows(c, slots) {
            return rows;
        }
    }
    let active = moves(c);
    match c.weapon {
        Bow if charging || c.buttons & T != 0 => {
            slots[1] = ("Cancel", X);
            slots[2] = ("Arc Shot", T | O);
        }
        GreatSword if !charging && c.buttons & R != 0 => {
            // Desktop reserves a separate, fixed Sheathe row. Keep the usual
            // third move dimmed here while guarding.
            let third = if cfg!(target_os = "android") { active[3] } else { slots[2] };
            slots = [active[0], active[2], third, active[1]];
        }
        SwordShield | Lance | Gunlance if c.buttons & R != 0 => {
            slots = moves(Combat {
                buttons: R,
                ..neutral
            });
        }
        Gunlance => slots[1] = active[1],
        _ => {}
    }
    slots.map(|hint| match active.iter().find(|h| h.1 == hint.1) {
        Some(&action) => normal(action),
        None => GuideRow {
            hint,
            available: false,
            combo: false,
        },
    })
}

// Share the guide's per-weapon command IDs with Android touch input.
#[cfg(any(test, target_os = "android"))]
pub(crate) fn chain_window(c: Combat, mask: u32) -> Option<bool> {
    if !c.drawn || c.followups.is_none() || matches!(c.weapon, Bow | HeavyBowgun | LightBowgun)
        || matches!(c.state, WeaponState::Charging { .. })
        || (c.weapon == GreatSword && mask == T)
        || (c.weapon == Gunlance && mask == O)
    {
        return None;
    }
    guide_rows(c).into_iter().find(|r| r.combo && r.hint.1 == mask).map(|r| r.available)
}

// Command IDs come from the hunter's per-weapon input flags. A motion can
// accept several IDs for one button (direction, stance or combo stage).
// Keep the normal guide for motions with no recognized attack windows.
fn timed_rows(c: Combat, slots: [Hint; 4]) -> Option<[GuideRow; 4]> {
    let f = c.followups?;
    let mut rows = slots.map(|hint| GuideRow {
        hint,
        available: false,
        combo: false,
    });
    let mut recognized = false;
    let mut offer = |name: &'static str, buttons, ids: &[u8]| {
        if !ids.iter().any(|id| f.listed & (1u64 << id) != 0) {
            return;
        }
        recognized = true;
        // Counter Thrust occupies the guard slot. All other follow-ups
        // keep their usual button, even before their input window opens.
        let key = if c.weapon == Lance && buttons == R | O {
            R
        } else {
            buttons
        };
        let Some(index) = slots.iter().position(|h| h.1 == key) else {
            return;
        };
        let row = &mut rows[index];
        let blocked = match c.state {
            WeaponState::Magazine { loaded: 0, .. } if buttons == O => true,
            WeaponState::Magazine {
                can_reload: false, ..
            } if buttons == T && matches!(c.weapon, LightBowgun | HeavyBowgun) => true,
            _ => false,
        };
        // Multiple actions can share a button. Prefer an open action.
        let available = !blocked && f.available(ids);
        if !row.combo || (!row.available && available) {
            *row = GuideRow {
                hint: (name, buttons),
                available,
                combo: true,
            };
        }
    };
    match c.weapon {
        GreatSword => {
            offer("Side Slap", T, &[12]);
            offer("Slash", T, &[3, 6]);
            offer("Wide Slash", O, &[9]);
            offer("Rising Slash", T | O, &[8]);
        }
        SwordShield => {
            offer("Slash", T, &[5, 6, 13, 14]);
            offer("Side Slash", O, &[2, 11, 12, 24]);
            offer("Roundslash", T | O, &[25]);
            offer("Follow-up Slash", T, &[17, 18]);
        }
        Hammer => {
            offer("Overhead Smash", T, &[2]);
            offer("Side Smash", O, &[3]);
        }
        Lance => {
            offer("Mid Thrust", T, &[1]);
            offer("High Thrust", O, &[6]);
            offer("Wide Sweep", T | O, &[13]);
            offer("Counter Thrust", R | O, &[10]);
        }
        LongSword => {
            offer("Slash", T, &[0, 3, 8]);
            offer("Thrust", O, &[2, 5, 14]);
            offer("Fade Slash", T | O, &[1, 4, 17, 18]);
            offer("Spirit Blade", R, &[6, 9]);
        }
        SwitchAxe => {
            offer("Slash", T, &[10, 14, 15, 16, 19, 20, 21, 23, 27, 28]);
            offer("Side Slash", O, &[11, 12, 17, 18, 22, 24]);
            offer(axe_special(c.state), T | O, &[3, 4, 6, 25]);
            offer(axe_morph(c.state), R, &[0, 5]);
        }
        HuntingHorn => {
            offer("Left Swing", T, &[1, 9, 10]);
            offer("Right Swing", O, &[3, 11]);
            offer("Smash / Back Strike", T | O, &[5, 13, 14]);
            offer("Perform", R, &[6, 8]);
        }
        ChargeBlade => {
            offer("Slash", T, &[0, 1, 2]);
            offer("Charged / ED", O, &[3, 4]);
            offer("AED / SAED", T | O, &[5, 6]);
            offer("Morph / Phials", R, &[7, 8]);
        }
        Gunlance => {
            offer("Thrust", T, &[1, 8]);
            offer("Overhead Smash", T, &[16]);
            offer("Shell", O, &[2, 12]);
            offer("Rising Slash", T | O, &[6]);
        }
        DualBlades => {
            offer("Slash", T, &[0, 4, 6, 9]);
            offer("Spin Slash", O, &[1, 10]);
            offer(
                if matches!(
                    c.state,
                    WeaponState::Blades {
                        demon: false,
                        archdemon: true
                    }
                ) {
                    "Demon Flurry"
                } else {
                    "Demon Dance"
                },
                T | O,
                &[7],
            );
            offer(demon_toggle(c.state), R, &[5]);
        }
        Bow if c.buttons & T != 0 => return None,
        Bow => {
            offer("Draw String (hold)", T, &[0]);
            offer("Melee Attack", O, &[1]);
        }
        LightBowgun | HeavyBowgun => {
            // During recovery the gun may have no attack input at all.
            if f.listed == 0 {
                return Some(rows);
            }
            offer("Fire", O, &[4, 16]);
            offer("Reload", T, &[5]);
            if c.weapon == HeavyBowgun {
                offer("Crouching Fire", T | O, &[9]);
            }
        }
    }
    recognized.then_some(rows)
}

pub const KEYBOARD: u8 = 0;
pub const XBOX: u8 = 1;
pub const PLAYSTATION: u8 = 2;
pub const NINTENDO: u8 = 3;

#[derive(Clone, Copy)]
pub struct Input<'a> {
    pub keys: &'a KeyboardPrompts,
    pub device: u8,
    pub mouse: bool,
}

impl Input<'_> {
    fn label(&self, button: u32, _config: &LauncherConfig) -> (&str, u32) {
        if self.device != KEYBOARD {
            #[cfg(not(target_os = "android"))]
            return _config.controller.prompt(button, self.device);
            #[cfg(target_os = "android")]
            return (
                match button {
                    R => "R",
                    SELECT => "Select",
                    _ => "",
                },
                button,
            );
        }
        let k = self.keys;
        let key = match button {
            T if self.mouse => "LMB",
            T => k.triangle.as_str(),
            O => k.circle.as_str(),
            X => k.cross.as_str(),
            S => k.square.as_str(),
            R => k.right_trigger.as_str(),
            L => k.left_trigger.as_str(),
            START => k.start.as_str(),
            _ => k.select.as_str(),
        };
        (key, button)
    }
}

#[derive(Debug, PartialEq)]
enum Readout {
    Gauge(&'static str, u8),
    Charge(u8),
    Phials { loaded: u8, energy: u8, seconds: u16, guarding: bool, axe: bool },
    Ammo(&'static str, u8, u8),
}

fn readout(config: &LauncherConfig, c: Combat) -> Option<Readout> {
    if !config.weapon_hud || !c.drawn {
        return None;
    }
    match c.state {
        WeaponState::Magazine {
            loaded, capacity, ..
        } if config.weapon_ammo => {
            let name = if c.weapon == Gunlance {
                "Shells"
            } else {
                "Ammo"
            };
            Some(Readout::Ammo(name, loaded, capacity))
        }
        WeaponState::Charging { level } if config.weapon_gauges => Some(Readout::Charge(level)),
        WeaponState::ChargeBlade { phials, energy, shield_secs, guard_point, axe }
            if config.weapon_gauges => Some(Readout::Phials {
                loaded:phials, energy, seconds:shield_secs, guarding:guard_point, axe,
            }),
        _ if config.weapon_gauges => {
            let name = match c.weapon {
                LongSword => "Spirit",
                DualBlades => "Demon",
                SwitchAxe => "Switch",
                _ => return None,
            };
            Some(Readout::Gauge(name, c.gauge?))
        }
        _ => None,
    }
}

fn paint_readout(p: &Painter, status: Readout, end: egui::Pos2, line: f32, opacity: f32) {
    let gold = Color32::from_rgb(255, 210, 112);
    let mint = Color32::from_rgb(110, 234, 201);
    let red = Color32::from_rgb(255, 140, 118);
    let (name, value, fill, color) = match status {
        Readout::Phials { loaded, energy, seconds, guarding, axe } => {
            let tint = |c: Color32| c.gamma_multiply(opacity);
            let panel = Rect::from_min_size(end - vec2(10.4*line,0.5*line),vec2(10.4*line,line));
            p.rect_filled(panel,3.,tint(Color32::from_black_alpha(198)));
            let font = FontId::proportional(line*0.58);
            let mode = if guarding { "Guard" } else if axe { "Axe" } else { "Sword" };
            p.text(panel.left_center()+vec2(line*0.25,0.),Align2::LEFT_CENTER,mode,font.clone(),tint(if guarding {mint} else {Color32::WHITE}));
            let heat = match energy { 0..=24 => mint, 25..=49 => gold, _ => red };
            for i in 0..5 {
                let center=end-vec2((6.9-i as f32*0.72)*line,line*0.08);
                let color=tint(if i<loaded {gold} else {Color32::from_gray(88)});
                p.rect_filled(Rect::from_center_size(center,vec2(line*0.48,line*0.46)),1.,color);
                p.rect_filled(Rect::from_center_size(center-vec2(0.,line*0.26),vec2(line*0.28,line*0.12)),1.,color);
            }
            let start=end+vec2(-7.14*line,line*0.24);
            for (ratio,col) in [(1.,Color32::from_gray(66)),(energy as f32/100.,heat)] {
                p.rect_filled(Rect::from_min_size(start,vec2(3.36*line*ratio,line*0.12)),1.,tint(col));
            }
            let label=if energy>=100 {"Load!".to_owned()} else if seconds>0 {format!("{}:{:02}",seconds/60,seconds%60)} else {format!("{loaded}/5")};
            p.text(end-vec2(line*0.25,0.),Align2::RIGHT_CENTER,label,font,tint(if seconds>0 || energy>=100 {red} else {gold}));
            return;
        }
        Readout::Ammo(_, _, 0) => ("Ammo", "None".to_string(), None, red),
        Readout::Ammo(label, loaded, capacity) => (
            label,
            format!("{loaded} / {capacity}"),
            None,
            if loaded == 0 { red } else { gold },
        ),
        Readout::Charge(level) => ("Charge", format!("Lv. {level}"), None, gold),
        Readout::Gauge(label, percent) => (
            label,
            format!("{percent}%"),
            Some(percent as f32 / 100.),
            if percent == 100 { gold } else { mint },
        ),
    };
    let tint = |c: Color32| c.gamma_multiply(opacity);
    let width = line * if fill.is_some() { 10.4 } else { 6.8 };
    let panel = Rect::from_min_size(end - vec2(width, line * 0.5), vec2(width, line));
    p.rect_filled(panel, 3., tint(Color32::from_black_alpha(184)));
    let font = FontId::proportional(line * 0.69);
    p.text(
        panel.left_center() + vec2(line * 0.35, 0.),
        Align2::LEFT_CENTER,
        name,
        font.clone(),
        tint(Color32::WHITE),
    );
    p.text(
        end - vec2(line * 0.35, 0.),
        Align2::RIGHT_CENTER,
        value,
        font,
        tint(color),
    );
    if let Some(ratio) = fill {
        let track =
            Rect::from_center_size(end - vec2(line * 5., 0.), vec2(line * 4.5, line * 0.24));
        p.rect_filled(track, 2., tint(Color32::from_gray(74)));
        if ratio > 0. {
            p.rect_filled(
                Rect::from_min_size(track.min, vec2(track.width() * ratio, track.height())),
                2.,
                tint(color),
            );
        }
    }
}

pub(crate) fn face_symbol(p: &Painter, at: egui::Pos2, r: f32, stroke: Stroke, button: u32) {
    match button {
        T => {
            p.add(egui::Shape::closed_line(
                vec![
                    at + vec2(0., -r),
                    at + vec2(r, r * 0.75),
                    at + vec2(-r, r * 0.75),
                ],
                stroke,
            ));
        }
        O => {
            p.circle_stroke(at, r, stroke);
        }
        S => {
            p.rect_stroke(
                Rect::from_center_size(at, vec2(r, r) * 1.8),
                0.,
                stroke,
                StrokeKind::Middle,
            );
        }
        _ => {
            for sign in [-1., 1.] {
                let d = vec2(sign * r, r) * 0.8;
                p.line_segment([at - d, at + d], stroke);
            }
        }
    }
}

// Paint onto the final viewport, after interpolation. Keep the guide clear
// of the native clock and the map on the right side of the quest HUD.
#[cfg(not(target_os = "android"))]
pub fn paint_desktop(
    p: &Painter, rect: Rect, config: &LauncherConfig, scene: crate::scene::Scene,
    combat: Option<Combat>, input: Input<'_>, target_inset: f32,
) {
    use crate::scene::Scene;
    let hints: &[Hint] = match scene {
        Scene::Loading => return,
        Scene::Movie | Scene::Entrance => &[("Skip", START)],
        Scene::ItemBox => &[("Select", O), ("Cancel", X)],
        Scene::Controls => {
            if let Some(c) = combat {
                paint(p, rect, config, c, input, target_inset);
                return;
            }
            &[]
        }
    };
    if config.weapon_hud && config.weapon_hints {
        let rows = hints.iter().map(|&hint| GuideRow { hint, available: true, combo: false });
        paint_rows(p, rect, config, None, input, rows, target_inset);
    }
}

#[cfg(not(target_os = "android"))]
fn paint(p: &Painter, rect: Rect, config: &LauncherConfig, c: Combat, input: Input<'_>, target_inset: f32) {
    if !config.weapon_hud {
        return;
    }
    let mut rows = guide_rows(c);
    let mut extra = None;
    if !c.drawn {
        rows[0].hint = ("Unsheathe", T);
    } else {
        // Keep Sheathe in the fifth slot even as guard and combo prompts change.
        extra = Some(GuideRow { hint: ("Sheathe", S), available: true, combo: false });
    }
    paint_rows(p, rect, config, Some(c), input, rows.into_iter().chain(extra), target_inset);
}

#[cfg(any(test, target_os = "android"))]
pub fn paint_mobile(p: &Painter, rect: Rect, config: &LauncherConfig, c: Combat, target_inset: f32) {
    let Some(status) = readout(config, c) else { return };
    let unit = rect.height().min(rect.width() * 0.5625);
    let line = unit * 0.0305 * config.weapon_hud_percent.clamp(60, 150) as f32 / 100.;
    let end = pos2(rect.right() - target_inset - unit * 0.03, rect.top() + unit * 0.014 + line * 0.5);
    paint_readout(&p.with_clip_rect(rect), status, end, line, config.weapon_hud_opacity.clamp(20, 100) as f32 / 100.);
}

#[cfg(not(target_os = "android"))]
pub fn preview_moves(weapon: psp_hle::weapon::Weapon, drawn: bool) -> Vec<(&'static str, u32)> {
    let base = Combat {
        weapon,
        drawn,
        buttons: 0,
        moving: false,
        followups: None,
        state: WeaponState::Unknown,
        gauge: None,
    };
    let mut list: Vec<Hint> = moves(base)
        .into_iter()
        .filter(|(name, mask)| !name.is_empty() && *mask != 0)
        .collect();
    if drawn {
        for (name, mask) in moves(Combat { buttons: R, ..base }) {
            if !name.is_empty()
                && mask & R != 0
                && mask != R
                && !list.iter().any(|(_, m)| *m == mask)
            {
                list.push((name, mask));
            }
        }
        if !list.iter().any(|(_, m)| *m == S) {
            list.push(("Sheathe", S));
        }
    }
    list
}

#[cfg(not(target_os = "android"))]
pub fn mask_label(mask: u32, input: Input<'_>, config: &LauncherConfig) -> String {
    [START, SELECT, R, S, X, T, O]
        .into_iter()
        .filter(|&button| mask & button != 0)
        .map(|button| input.label(button, config).0)
        .collect::<Vec<_>>()
        .join(" + ")
}

#[cfg(not(target_os = "android"))]
fn paint_rows(
    p: &Painter, rect: Rect, config: &LauncherConfig, combat: Option<Combat>,
    input: Input<'_>, rows: impl Iterator<Item=GuideRow>, target_inset: f32,
) {
    // The targeting HUD reserves space only while live targets are present.
    let target_inset = if input.device != KEYBOARD && config.target_camera_lock {
        target_inset
    } else {
        0.
    };
    let targeting = target_inset > 0. && config.weapon_hints;
    let cycle = targeting && config.controller.target_cycle_available();
    let hints = [
        cycle.then_some(("Cycle Target", CYCLE_TARGET)),
        targeting.then_some(("Center Camera", L)),
    ];
    let count = (rows.size_hint().0 + hints.iter().flatten().count()) as f32;
    let rows = rows.chain(hints.into_iter().flatten().map(|hint| GuideRow {
        hint, available: true, combo: false,
    }));
    let p = p.with_clip_rect(rect);
    let unit = rect.height().min(rect.width() * 0.5625);
    let spacing = if count > 4. { 0.026 } else { 0.0305 };
    let line = unit * spacing * config.weapon_hud_percent.clamp(60, 150) as f32 / 100.;
    let font = FontId::proportional(line * 0.78);
    let key_font = FontId::proportional(line * 0.66);
    let opacity = config.weapon_hud_opacity.clamp(20, 100) as f32 / 100.;
    // Reserve the map's scaled width for rows extending below its top edge.
    let map_inset =
        unit * (12. + 128. * config.map_hud_percent.clamp(50, 100) as f32 / 100.) / 272.;
    let top_inset = unit * 0.03;
    let right = rect.right() - if target_inset == 0. && line * count > unit * 0.131 {
        map_inset.max(top_inset)
    } else {
        top_inset
    };
    let mut y = rect.top() + target_inset + unit * 0.014 + line * 0.5;
    // Anchor the readout below the move slots so combo changes never
    // move it. Inset just this row where it would meet the minimap.
    if let Some(status) = combat.and_then(|c| readout(config, c)) {
        let cy = if config.weapon_hints {
            y + line * (count + 0.2)
        } else {
            y
        };
        let x = if target_inset == 0. && cy + line * 0.5 > rect.top() + unit * 0.15 {
            rect.right() - map_inset.max(top_inset)
        } else {
            right
        };
        paint_readout(&p, status, pos2(x, cy), line, opacity);
    }
    if !config.weapon_hints {
        return;
    }
    for (index, row) in rows.enumerate() {
        let (name, mask) = row.hint;
        let id = egui::Id::new(("weapon_hint", combat.map(|c| (c.weapon as u8, c.drawn)), index));
        let brightness = p.ctx().animate_bool_with_time(id, row.available, 0.09);
        let gold =
            p.ctx()
                .animate_bool_with_time(id.with("combo"), row.combo && row.available, 0.09);
        let tint = |c: Color32| c.gamma_multiply(opacity * (0.52 + 0.48 * brightness));
        let ink = tint(Color32::from_rgb(
            255,
            255 - (36. * gold) as u8,
            255 - (119. * gold) as u8,
        ));
        let shadow = tint(Color32::from_black_alpha(210));
        let mut x = right;
        let mut first = true;
        for button in [O, T, X, S, R, SELECT, START, L, CYCLE_TARGET] {
            if mask & button == 0 {
                continue;
            }
            if !first {
                x -= line * 0.43;
                p.text(
                    pos2(x, y + 1.),
                    Align2::CENTER_CENTER,
                    "+",
                    font.clone(),
                    shadow,
                );
                p.text(pos2(x, y), Align2::CENTER_CENTER, "+", font.clone(), ink);
                x -= line * 0.43;
            }
            first = false;
            let (label, physical) = input.label(button, config);
            let held = row.available && combat.is_some_and(|c| c.buttons & button != 0);
            let color = if held {
                Color32::from_rgb(255, 213, 121)
            } else {
                match (input.device, physical) {
                    (XBOX, T) => Color32::from_rgb(255, 215, 90),
                    (XBOX, O) | (PLAYSTATION, O) => Color32::from_rgb(255, 139, 119),
                    (XBOX, X) | (PLAYSTATION, T) => Color32::from_rgb(118, 235, 185),
                    (XBOX, S) | (PLAYSTATION, X) => Color32::from_rgb(132, 201, 255),
                    (PLAYSTATION, S) => Color32::from_rgb(255, 160, 214),
                    _ => Color32::from_rgb(237, 233, 215),
                }
            };
            let symbol = !cfg!(target_os="android") && input.device == PLAYSTATION && matches!(physical, T | O | S | X);
            let key = p.layout_no_wrap(
                if symbol {
                    String::new()
                } else {
                    label.to_owned()
                },
                key_font.clone(),
                tint(color),
            );
            let width = (key.size().x + line * 0.47).max(line * 0.9);
            let cap = Rect::from_center_size(pos2(x - width / 2., y), vec2(width, line * 0.87));
            let radius = if input.device != KEYBOARD && width <= line {
                line / 2.
            } else {
                line * 0.21
            };
            p.rect_filled(cap.translate(vec2(0., 1.)), radius, shadow);
            p.rect(
                cap,
                radius,
                tint(if held {
                    Color32::from_rgb(86, 55, 16)
                } else {
                    Color32::from_black_alpha(165)
                }),
                Stroke::new((line * 0.055).max(0.8), tint(color)),
                StrokeKind::Inside,
            );
            if symbol {
                let at = cap.center();
                let r = line * 0.23;
                let stroke = Stroke::new((line * 0.08).max(1.), tint(color));
                face_symbol(&p, at, r, stroke, physical);
            } else {
                p.galley(cap.center() - key.size() * 0.5, key, ink);
            }
            x -= width;
        }
        let pos = pos2(x - line * 0.35, y);
        let edge = (line * 0.06).max(0.75);
        let text = p.layout_no_wrap(name.to_owned(), font.clone(), Color32::PLACEHOLDER);
        let origin = pos - vec2(text.size().x, text.size().y * 0.5);
        for d in [
            vec2(-edge, 0.),
            vec2(edge, 0.),
            vec2(0., -edge),
            vec2(0., edge),
        ] {
            p.galley(origin + d, text.clone(), shadow);
        }
        p.galley(origin, text, ink);
        y += line;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{KeyBindings, ResolvedKeyBindings};
    use psp_hle::weapon::{Followups, Weapon};
    const ALL: [Weapon; 13] = [
        GreatSword,
        SwordShield,
        Hammer,
        Lance,
        HeavyBowgun,
        LightBowgun,
        LongSword,
        SwitchAxe,
        Gunlance,
        Bow,
        DualBlades,
        HuntingHorn,
        ChargeBlade,
    ];
    fn combat(weapon: Weapon) -> Combat {
        Combat {
            weapon,
            drawn: true,
            buttons: 0,
            moving: false,
            followups: None,
            state: WeaponState::Unknown,
            gauge: None,
        }
    }

    #[test]
    fn melee_chain_windows_match_drawn_basic_attack_replays() {
        // Command bitsets sampled before and at the first valid follow-up.
        // Other commands can open earlier, even on the same motion.
        for (weapon, button, listed, before, ready) in [
            (GreatSword, O, 4_864, 0, 4_864),
            (SwordShield, T, 33_603_590, 0, 33_603_590),
            (Hammer, T, 4, 0, 4),
            (Lance, T, 533_574, 0, 533_574),
            (LongSword, T, 395_832, 0, 395_832),
            (SwitchAxe, T, 3_072, 0, 3_072),
            (Gunlance, T, 66, 0, 66),
            (DualBlades, O, 550, 0, 6),
            (DualBlades, T, 550, 6, 518),
            (HuntingHorn, T, 620, 64, 620),
        ] {
            let mut c = combat(weapon);
            for (open, expected) in [(before, false), (ready, true)] {
                c.followups = Some(Followups { listed, open });
                assert_eq!(chain_window(c, button), Some(expected), "{weapon:?}");
            }
        }
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn desktop_prompts_follow_scene_weapon_and_input_device() {
        use crate::scene::Scene::*;
        let ctx = egui::Context::default();
        let mut keys = ResolvedKeyBindings::from_config(&KeyBindings::default()).keyboard_prompts();
        keys.start = "F10".into();
        keys.circle = "J".into();
        keys.cross = "K".into();
        keys.square = "L".into();
        let cfg = LauncherConfig::default();
        let rect = Rect::from_min_size(egui::Pos2::ZERO, vec2(960.,540.));
        let labels = |scene,c,device,mouse| {
            let out = ctx.run(egui::RawInput {screen_rect:Some(rect), ..Default::default()}, |ctx| {
                paint_desktop(&ctx.debug_painter(),rect,&cfg,scene,Some(c),Input{keys:&keys,device,mouse},0.);
            });
            if scene == Loading { assert!(out.shapes.is_empty()); }
            out.shapes.into_iter().filter_map(|s| match s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()), _=> None,
            }).collect::<std::collections::BTreeSet<_>>()
        };
        let expected = |strings: &[&str]| strings.iter().map(|s|s.to_string()).collect::<std::collections::BTreeSet<_>>();
        let c = combat(LongSword);
        assert!(labels(Loading,c,KEYBOARD,false).is_empty());
        for scene in [Movie,Entrance] {
            for (device,key) in [(KEYBOARD,"F10"),(XBOX,"Menu"),(PLAYSTATION,"Options"),(NINTENDO,"+")] {
                assert_eq!(labels(scene,c,device,false),expected(&["Skip",key]));
            }
        }
        assert_eq!(labels(ItemBox,c,KEYBOARD,true),expected(&["Select","Cancel","J","K"]));
        assert_eq!(labels(ItemBox,c,XBOX,false),expected(&["Select","Cancel","B","A"]));
        for w in ALL {
            let mut c=combat(w);
            for buttons in [0,R] {
                c.buttons=buttons;
                let drawn=labels(Controls,c,KEYBOARD,false);
                assert!(drawn.contains("Sheathe") && drawn.contains("L") && !drawn.contains("Unsheathe"));
            }
            c.drawn=false;
            let hidden=labels(Controls,c,KEYBOARD,true);
            assert!(hidden.contains("Unsheathe") && hidden.contains("LMB") && !hidden.contains("Sheathe"));
        }
    }

    #[test]
    fn desktop_target_hints_match_active_controls_and_disappear_without_targets() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(0., 0.), vec2(960., 540.));
        let mut config = LauncherConfig::default();
        let labels = |config: &LauncherConfig, device, inset| {
            let keys = ResolvedKeyBindings::from_config(&config.controls).keyboard_prompts();
            let input = Input { keys: &keys, device, mouse: true };
            let out = ctx.run(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ctx| {
                paint_desktop(&ctx.debug_painter(), rect, config, crate::scene::Scene::Controls,
                    Some(combat(LongSword)), input, inset);
            });
            if inset > 0. && device != KEYBOARD && config.target_camera_lock {
                for s in &out.shapes {
                    let b = s.shape.visual_bounding_rect();
                    assert!(b.top() > inset && b.right() <= rect.right());
                }
            }
            out.shapes.into_iter().filter_map(|s| match s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            }).collect::<std::collections::BTreeSet<_>>()
        };
        for (device, cycle, center) in [
            (PLAYSTATION, "R3", "L1"),
            (XBOX, "RS", "LB"), (NINTENDO, "RS", "L"),
        ] {
            let shown = labels(&config, device, 42.);
            for text in ["Cycle Target", "Center Camera", cycle, center, "Sheathe"] {
                assert!(shown.contains(text), "{device}: {text} missing from {shown:?}");
            }
            let hidden = labels(&config, device, 0.);
            assert!(!hidden.contains("Cycle Target") && !hidden.contains("Center Camera"));
        }
        let keyboard = labels(&config, KEYBOARD, 42.);
        assert!(!keyboard.contains("Cycle Target") && !keyboard.contains("Center Camera"));
        config.target_camera_lock = false;
        assert!(!labels(&config, PLAYSTATION, 42.).contains("Center Camera"));
    }

    #[test]
    fn mobile_only_paints_weapon_status_even_with_move_hints_enabled() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(0., 0.), vec2(960., 540.));
        let config = LauncherConfig::default();
        let render = |c| ctx.run(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ctx| {
            paint_mobile(&ctx.debug_painter(), rect, &config, c, 132.);
        });
        assert!(render(combat(GreatSword)).shapes.is_empty());
        let mut c = combat(LongSword);
        c.gauge = Some(75);
        let labels = render(c).shapes.into_iter().filter_map(|s| match s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        }).collect::<Vec<_>>();
        assert_eq!(labels, ["Spirit", "75%"]);
    }

    #[test]
    fn all_profiles_render_at_window_and_hd_sizes() {
        let ctx = egui::Context::default();
        let keys = ResolvedKeyBindings::from_config(&KeyBindings::default()).keyboard_prompts();
        for w in ALL {
            let c = combat(w);
            assert!(moves(c).iter().all(|(name, b)| !name.is_empty() && *b != 0));
            let sheathed = Combat { drawn: false, ..c };
            assert!(moves(sheathed)[0].0.starts_with("Draw "));
            for (width, device, state) in [
                (960., KEYBOARD, c),
                (1920., PLAYSTATION, Combat { buttons: R, ..c }),
                (480., XBOX, sheathed),
                (1280., NINTENDO, c),
            ] {
                let rect = Rect::from_min_size(pos2(0., 0.), vec2(width, width * 0.5625));
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(rect),
                        ..Default::default()
                    },
                    |ctx| {
                        let painter = ctx.layer_painter(egui::LayerId::background());
                        paint(
                            &painter,
                            rect,
                            &LauncherConfig::default(),
                            state,
                            Input {
                                keys: &keys,
                                device,
                                mouse: true,
                            },
                            0.,
                        );
                    },
                );
                assert!(!out.shapes.is_empty());
                for shape in out.shapes {
                    let b = shape.shape.visual_bounding_rect();
                    assert!(
                        b.left() >= rect.center().x
                            && b.right() <= rect.right()
                            && b.top() >= 0.
                            && b.bottom() < rect.height() * 0.15,
                        "{w:?} {b:?}"
                    );
                }
            }
        }
    }
    #[test]
    fn readouts_are_independent_of_move_hints_and_each_other() {
        let mut config = LauncherConfig::default();
        config.weapon_hints = false;
        let mut c = combat(LongSword);
        c.gauge = Some(75);
        assert_eq!(readout(&config, c), Some(Readout::Gauge("Spirit", 75)));
        c.drawn = false;
        assert_eq!(readout(&config, c), None);
        config.weapon_gauges = false;
        c.drawn = true;
        assert_eq!(readout(&config, c), None);
        c = combat(Gunlance);
        c.state = WeaponState::Magazine {
            loaded: 2,
            capacity: 5,
            can_reload: true,
        };
        assert_eq!(readout(&config, c), Some(Readout::Ammo("Shells", 2, 5)));
        config.weapon_ammo = false;
        assert_eq!(readout(&config, c), None);
        config.weapon_gauges = true;
        c = combat(Hammer);
        c.state = WeaponState::Charging { level: 2 };
        assert_eq!(readout(&config, c), Some(Readout::Charge(2)));
        config.weapon_hud = false;
        assert_eq!(readout(&config, c), None);
    }

    #[test]
    fn modes_and_ammo_update_the_actual_prompts() {
        use WeaponState::*;
        let hints = |weapon, state| {
            moves(Combat {
                state,
                ..combat(weapon)
            })
        };
        assert_eq!(
            hints(
                DualBlades,
                Blades {
                    demon: true,
                    archdemon: false
                }
            )[2],
            ("Demon Dance", T | O)
        );
        assert_eq!(
            hints(
                DualBlades,
                Blades {
                    demon: false,
                    archdemon: false
                }
            )[2],
            ("Lunge", T | O)
        );
        for (sword, gauge, label) in [
            (true, 32, "Morph to Axe"),
            (false, 41, "Reload"),
            (false, 42, "Morph to Sword"),
        ] {
            assert_eq!(hints(SwitchAxe, Axe { sword, gauge })[3], (label, R));
        }
        assert_eq!(hints(Bow, Charging { level: 2 })[1].1, 0);
        assert_eq!(hints(Bow, Charging { level: 3 })[1].1, T | O);
        let empty = Magazine {
            capacity: 5,
            loaded: 0,
            can_reload: true,
        };
        let full = Magazine {
            capacity: 5,
            loaded: 5,
            can_reload: false,
        };
        assert_eq!(hints(Gunlance, empty)[1], ("Reload", R | O));
        assert_eq!(hints(Gunlance, full)[1], ("Shell", O));
        for weapon in [LightBowgun, HeavyBowgun] {
            assert_eq!(hints(weapon, empty)[0].1, 0);
            assert_eq!(hints(weapon, full)[0].1, O);
            assert_eq!(hints(weapon, full)[1].1, 0);
            let mut c = combat(weapon);
            c.followups = Some(Followups {
                listed: 16,
                open: 16,
            });
            c.state = empty;
            assert!(guide_rows(c).iter().all(|row| !row.available));
        }
    }

    #[test]
    fn only_open_commands_use_the_active_weapon_profile() {
        for (weapon, id, input) in [
            (GreatSword, 8, T | O),
            (SwordShield, 14, T),
            (Hammer, 2, T),
            (Lance, 10, R | O),
            (HeavyBowgun, 16, O),
            (LightBowgun, 4, O),
            (LongSword, 9, R),
            (SwitchAxe, 11, O),
            (Gunlance, 16, T),
            (Bow, 0, T),
            (DualBlades, 5, R),
            (HuntingHorn, 6, R),
        ] {
            let mut c = combat(weapon);
            let mut previous = None;
            for open in [false, true, false] {
                c.followups = Some(Followups {
                    listed: 1 << id,
                    open: if open { 1 << id } else { 0 },
                });
                let rows = guide_rows(c);
                let layout = rows.map(|r| r.hint);
                assert!(layout.iter().all(|h| h.1 != 0 && !h.0.is_empty()));
                assert_eq!(*previous.get_or_insert(layout), layout, "{weapon:?}");
                assert_eq!(
                    rows.iter().filter(|r| r.available).count(),
                    usize::from(open)
                );
                assert!(
                    rows.iter()
                        .any(|r| r.combo && r.hint.1 == input && r.available == open),
                    "{weapon:?}"
                );
            }
            c.followups = Some(Followups {
                listed: 1 << 60,
                open: 1 << 60,
            });
            assert_eq!(guide_rows(c), guide_rows(combat(weapon)));
        }
    }

    #[test]
    fn recovery_and_charge_keep_four_slots() {
        for weapon in [LightBowgun, HeavyBowgun] {
            let mut c = combat(weapon);
            c.followups = Some(Followups { listed: 0, open: 0 });
            let rows = guide_rows(c);
            assert_eq!(rows.map(|r| r.hint), moves(combat(weapon)));
            assert!(rows.iter().all(|r| !r.available));
        }
        for weapon in [Hammer, GreatSword, Bow] {
            let mut c = combat(weapon);
            c.buttons = if weapon == Hammer { R } else { T };
            c.state = WeaponState::Charging { level: 1 };
            let rows = guide_rows(c);
            assert!(rows.iter().all(|r| r.hint.1 != 0));
            assert!(!rows[2].available || weapon == Hammer);
            c.state = WeaponState::Charging { level: 3 };
            assert_eq!(rows.map(|r| r.hint.1), guide_rows(c).map(|r| r.hint.1));
        }
    }

    #[test]
    fn remaps_and_followups_use_actual_input() {
        let mut bindings = KeyBindings::default();
        bindings
            .bindings
            .insert("Triangle (Attack)".into(), "K".into());
        let keys = ResolvedKeyBindings::from_config(&bindings).keyboard_prompts();
        let mut input = Input {
            keys: &keys,
            device: KEYBOARD,
            mouse: false,
        };
        assert_eq!(input.label(T, &Default::default()).0, "K");
        input.mouse = true;
        assert_eq!(input.label(T, &Default::default()).0, "LMB");
        input.device = XBOX;
        assert_eq!(input.label(T, &Default::default()).0, "Y");
        let mut c = combat(LongSword);
        c.followups = Some(Followups {
            listed: 1 << 2,
            open: 1 << 2,
        });
        assert_eq!(
            guide_rows(c).map(|r| r.available),
            [false, true, false, false]
        );
        assert_eq!(
            moves(Combat {
                buttons: R,
                ..combat(Gunlance)
            })[2]
                .1,
            T | O | R
        );
        assert_eq!(
            moves(Combat {
                buttons: T,
                ..combat(Bow)
            })[1]
                .1,
            T | O
        );
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn preview_moves_and_mask_labels_sync_with_weapon_and_bindings() {
        let mut bindings = KeyBindings::default();
        bindings
            .bindings
            .insert("Triangle (Attack)".into(), "J".into());
        bindings
            .bindings
            .insert("Circle (Gather / Cancel)".into(), "K".into());
        bindings
            .bindings
            .insert("R Trigger (Sprint / Guard)".into(), "Shift".into());
        let keys = ResolvedKeyBindings::from_config(&bindings).keyboard_prompts();
        let mut config = LauncherConfig::default();
        config.controls = bindings;

        for w in psp_hle::weapon::Weapon::ALL {
            let drawn = preview_moves(w, true);
            assert!(drawn.iter().any(|(name, _)| *name == "Sheathe"), "{w:?}");
            let sheathed = preview_moves(w, false);
            assert!(sheathed[0].0.starts_with("Draw "), "{w:?}");
        }

        let gs_drawn = preview_moves(GreatSword, true);
        let rising = gs_drawn
            .iter()
            .find(|(name, _)| *name == "Rising Slash")
            .unwrap()
            .1;
        let kb_input = Input {
            keys: &keys,
            device: KEYBOARD,
            mouse: false,
        };
        assert_eq!(mask_label(rising, kb_input, &config), "J + K");
        let mouse_input = Input {
            keys: &keys,
            device: KEYBOARD,
            mouse: true,
        };
        assert_eq!(mask_label(rising, mouse_input, &config), "LMB + K");
        let kick = gs_drawn
            .iter()
            .find(|(name, _)| *name == "Kick")
            .unwrap()
            .1;
        assert_eq!(mask_label(kick, mouse_input, &config), "Shift + LMB");
    }
}
