//! Landscape touch controls. Positions are measured in screen heights from
//! the nearest edge, so wider phones leave more room to swipe in the middle.
pub mod chain;
pub mod editor;
pub mod guard;
pub mod items;
pub mod scene;
mod icons;
use crate::{weapon_hud, RuntimeShared};
use psp_hle::weapon::Weapon;

const PRIMARY: u32 = 0x1000;
const SECONDARY: u32 = 0x2000;
const R: u32 = 0x200;
const BASE: usize = 14;
const SLOTS: usize = 10;
const TOTAL: usize = BASE + SLOTS;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attack {
    pub weapon: Weapon,
    pub drawn: bool,
}
impl Attack {
    fn gun(self) -> bool {
        self.drawn && matches!(self.weapon, Weapon::LightBowgun | Weapon::HeavyBowgun)
    }
    const PREVIEW: Self = Self {
        weapon: Weapon::SwordShield,
        drawn: true,
    };

    // Stable slots preserve custom positions across weapons and stance changes.
    fn binding(self, slot: usize) -> Option<(u32, &'static str)> {
        use Weapon::*;
        let (secondary, combined, special) = match self.weapon {
            GreatSword => ("Wide Slash", "Rising Slash", "Guard"),
            SwordShield => ("Side Slash", "Jump Slash", "Guard"),
            Hammer => ("Side Smash", "", "Charge"),
            Lance => ("High Thrust", "Sweep", "Guard"),
            HeavyBowgun => ("Reload", "Crouch", "Aim"),
            LightBowgun => ("Reload", "Melee", "Aim"),
            LongSword => ("Thrust", "Fade Slash", "Spirit"),
            SwitchAxe => ("Side Slash", "Special", "Morph"),
            Gunlance => ("Shell", "Rising Slash", "Guard"),
            Bow => ("Melee", "Coating", "Aim"),
            DualBlades => ("Spin Slash", "Lunge", "Demon"),
            HuntingHorn => ("Right Swing", "Smash", "Perform"),
        };
        Some(match slot {
            3 if self.gun() => (SECONDARY, "Fire"),
            3 => (PRIMARY, "Basic Attack"),
            4 if self.gun() => (PRIMARY, secondary),
            4 => (SECONDARY, if self.drawn { secondary } else { "Interact" }),
            5 if !self.drawn => (0x3200, "Draw Attack"),
            5 if self.weapon == LightBowgun => (1, combined),
            5 if !combined.is_empty() => (PRIMARY | SECONDARY, combined),
            6 => (0x4000, "Evade"),
            7 if self.drawn => (0x8000, "Sheathe"),
            8 => (R, if self.drawn { special } else { "Sprint" }),
            9 | 13 if !self.drawn => return None,
            9 => match self.weapon {
                SwordShield => (R | PRIMARY, "Rising Slash"),
                GreatSword => (R | PRIMARY, "Kick"),
                Lance => (0x3200, "Dash Attack"),
                Gunlance => (0x3200, "Wyvern's Fire"),
                _ => return None,
            },
            13 => match self.weapon {
                SwordShield => (R | SECONDARY, "Guard Slash"),
                Lance => (R | SECONDARY, "Counter"),
                Gunlance => (R | SECONDARY, "Reload"),
                _ => return None,
            },
            _ => return None,
        })
    }
}

use eframe::egui::{self, pos2, Color32, Pos2, Rect, Stroke, TouchId, TouchPhase, Vec2};
use std::sync::atomic::Ordering::Relaxed;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Role {
    Stick,
    Dpad,
    Key(u32),
    Action(usize, u32),
    Combo(usize, u32),
    Camera,
    Exit,
}
use Role::*;

#[derive(Clone, Copy)]
struct Control {
    role: Role,
    center: Pos2,
    r: f32,
    label: &'static str,
}
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Placement {
    center: Option<[f32; 2]>,
    size: u8,
}
impl Default for Placement {
    fn default() -> Self {
        Self {
            center: None,
            size: 100,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub size: u8,
    pub opacity: u8,
    positions: [Placement; TOTAL],
    combos: [u32; SLOTS],
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            size: 100,
            opacity: 82,
            positions: [Placement::default(); TOTAL],
            combos: [0; SLOTS],
        }
    }
}

impl Settings {
    pub const SIZE: std::ops::RangeInclusive<u8> = 60..=125;
    pub const OPACITY: std::ops::RangeInclusive<u8> = 10..=100;
    fn scale(self) -> f32 {
        self.size.clamp(*Self::SIZE.start(), *Self::SIZE.end()) as f32 / 100.
    }
    fn alpha(self) -> f32 {
        self.opacity
            .clamp(*Self::OPACITY.start(), *Self::OPACITY.end()) as f32
            / 100.
    }
}

#[cfg(test)]
fn layout(area: Rect, settings: Settings) -> [Control; TOTAL] {
    layout_for(area, settings, None)
}
fn layout_for(area: Rect, settings: Settings, profile: Option<Attack>) -> [Control; TOTAL] {
    let h = area.height().min(area.width() / 1.65);
    let at = |x: f32, y: f32, r: f32, role, label| Control {
        role,
        label,
        r: r * h * settings.scale(),
        center: pos2(
            if x < 0. {
                area.right() + x * h
            } else {
                area.left() + x * h
            },
            area.top() + area.height() * y,
        ),
    };
    let mut standard = [
        at(0.26, 0.74, 0.15, Stick, ""),
        at(0.49, 0.40, 0.14, Dpad, ""),
        at(0.115, 0.51, 0.063, Key(0x100), "L"),
        at(-0.32, 0.60, 0.091, Key(0x1000), "Tri"),
        at(-0.32, 0.39, 0.064, Key(0x2000), "O"),
        at(-0.51, 0.47, 0.068, Key(0x3000), "Tri+O"),
        at(-0.51, 0.69, 0.07, Key(0x4000), "X"),
        at(-0.685, 0.76, 0.06, Key(0x8000), "Sq"),
        at(-0.118, 0.45, 0.061, Key(0x200), "R"),
        at(-0.118, 0.645, 0.061, Key(0x1200), "R+Tri"),
        at(0.53, 0.895, 0.057, Key(1), "Select"),
        at(0.69, 0.895, 0.057, Key(8), "Start"),
        at(0.09, 0.25, 0.05, Exit, "Exit"),
        at(-0.315, 0.785, 0.055, Key(0x2200), "R+O"),
    ];
    if let Some(profile) = profile {
        // Stack Start above Select so the bottom-center wheel stays reachable.
        standard[11] = at(0.53, 0.725, 0.057, Key(8), "Start");
        // The featured action sits above the primary attack, with compact side actions.
        for (slot, x, y, r) in [
            (3, -0.32, 0.632, 0.104),
            (4, -0.535, 0.776, 0.059),
            (5, -0.535, 0.483, 0.061),
            (6, -0.109, 0.776, 0.06),
            (7, -0.109, 0.483, 0.055),
            (8, -0.32, 0.365, 0.072),
            (9, -0.719, 0.592, 0.056),
            (13, -0.32, 0.87, 0.048),
        ] {
            let (mask, label) = profile.binding(slot).unwrap_or((0, ""));
            standard[slot] = at(
                x,
                y,
                if mask == 0 { 0. } else { r },
                Action(slot, mask),
                label,
            );
        }
    }
    std::array::from_fn(|i| {
        let mut control = if i < BASE {
            standard[i]
        } else {
            let slot = i - BASE;
            let mask = settings.combos[slot] & 0xf3f9;
            let mut key = at(
                0.,
                0.16,
                0.05,
                Combo(slot, mask),
                ["C1", "C2", "C3", "C4", "C5", "C6", "C7", "C8", "C9", "C10"][slot],
            );
            key.center.x = area.center().x + (slot as f32 - 4.5) * h * 0.135;
            if mask == 0 {
                key.r = 0.;
            }
            key
        };
        let placement = settings.positions[i];
        control.r *= placement.size.clamp(60, 160) as f32 / 100.;
        if let Some([x, y]) = placement.center {
            control.center = area.min + area.size() * egui::vec2(x, y);
        }
        control.center = area.shrink(control.r).clamp(control.center);
        control
    })
}
#[derive(Clone, Copy)]
struct Finger {
    id: TouchId,
    role: Role,
    pos: Pos2,
}
#[derive(Default)]
pub struct Overlay {
    pub items: items::Gestures,
    icon: Option<(Weapon, egui::TextureHandle)>,
    fingers: Vec<Finger>,
    attack: Option<Attack>,
    drag: Vec2,
    taps: u32,
    chain_mask: u32,
    guard_command: Option<(u32, guard::Timing)>,
    exit_until: Option<f64>,
}
fn directions(v: Vec2) -> u32 {
    if v.length() < 0.18 {
        return 0;
    }
    let mut mask = 0;
    if v.x.abs() > v.y.abs() * 0.55 {
        mask |= if v.x > 0. { 32 } else { 128 };
    }
    if v.y.abs() > v.x.abs() * 0.55 {
        mask |= if v.y > 0. { 64 } else { 16 };
    }
    mask
}

impl Overlay {
    pub fn sync_icon(&mut self, ctx: &egui::Context, icon: &psp_hle::ge::WeaponIcon) {
        if self
            .icon
            .as_ref()
            .is_some_and(|(weapon, _)| *weapon == icon.weapon)
        {
            return;
        }
        let image = egui::ColorImage::from_rgba_unmultiplied([12, 15], &icon.rgba);
        let texture = ctx.load_texture("hunter-weapon", image, egui::TextureOptions::NEAREST);
        self.icon = Some((icon.weapon, texture));
    }

    fn event(
        &mut self,
        controls: &[Control],
        id: TouchId,
        phase: TouchPhase,
        pos: Pos2,
        now: f64,
    ) -> bool {
        match phase {
            TouchPhase::Start => {
                self.fingers.retain(|f| f.id != id);
                let role = controls
                    .iter()
                    .filter(|c| c.r > 0. && c.center.distance(pos) <= c.r * 1.15)
                    // Enlarged tap margins can overlap. Prefer the visible button.
                    .min_by(|a, b| {
                        (a.center.distance(pos) / a.r).total_cmp(&(b.center.distance(pos) / b.r))
                    })
                    .map_or(Camera, |c| c.role);
                if role == Exit {
                    if self.exit_until.is_some_and(|t| t > now) {
                        return true;
                    }
                    self.exit_until = Some(now + 2.);
                    return false;
                }
                if let Key(mask) | Combo(_, mask) | Action(_, mask) = role {
                    let timing = match (role, self.attack) {
                        (
                            Action(_, _),
                            Some(Attack {
                                weapon,
                                drawn: true,
                            }),
                        ) => guard::timing(weapon, mask),
                        _ => None,
                    };
                    if let Some(timing) = timing {
                        self.guard_command = Some((mask, timing));
                    } else {
                        self.taps |= mask;
                        self.chain_mask = if matches!(role, Action(3..=5, _))
                            && self.attack.is_some_and(|a| a.drawn)
                            && matches!(mask, PRIMARY | SECONDARY | 0x3000)
                        {
                            mask
                        } else {
                            0
                        };
                    }
                }
                self.fingers.push(Finger { id, role, pos });
            }
            TouchPhase::Move => {
                if let Some(f) = self.fingers.iter_mut().find(|f| f.id == id) {
                    if f.role == Camera {
                        self.drag += pos - f.pos;
                    }
                    f.pos = pos;
                }
            }
            TouchPhase::End | TouchPhase::Cancel => self.fingers.retain(|f| f.id != id),
        }
        false
    }

    fn state(&self, controls: &[Control]) -> (u32, Vec2) {
        let mut buttons = 0;
        let mut movement = Vec2::ZERO;
        for f in &self.fingers {
            if let Action(_, mask) = f.role {
                // Capture the original command through a weapon draw until release.
                // Guard-first actions are one-shot sequences. Sending the physical
                // hold too would press the attack before guard is ready.
                if !self.attack.is_some_and(|a| {
                    a.drawn && guard::timing(a.weapon, mask) == Some(guard::Timing::GuardFirst)
                }) {
                    buttons |= mask;
                }
                continue;
            }
            let Some(c) = controls.iter().find(|c| c.role == f.role) else {
                continue;
            };
            let delta = (f.pos - c.center) / c.r;
            match f.role {
                Key(mask) | Combo(_, mask) if delta.length() <= 1.45 => buttons |= mask,
                Stick => {
                    movement = delta.normalized() * ((delta.length() - 0.1) / 0.75).clamp(0., 1.)
                }
                Dpad => buttons |= directions(delta),
                _ => {}
            }
        }
        (buttons, movement)
    }

    pub fn frame(
        &mut self,
        ctx: &egui::Context,
        shared: &RuntimeShared,
        blocked: bool,
        settings: Settings,
        attack: Option<Attack>,
        dev: bool,
    ) -> bool {
        let area = ctx.screen_rect();
        let mut controls = layout_for(area, settings, attack);
        if attack.is_none() {
            for c in &mut controls[BASE..] {
                c.r = 0.;
            }
        }
        if dev && self.attack != attack {
            eprintln!("Dev Play attack pad: {attack:?}");
        }
        if self.attack.is_some() != attack.is_some() {
            self.fingers
                .retain(|f| !matches!(f.role, Action(_, _) | Combo(_, _) | Key(_)));
        }
        // Release Square as soon as Sheathe disappears, even if the finger stays down.
        if self.attack.is_some_and(|a| a.drawn) && attack.is_some_and(|a| !a.drawn) {
            self.fingers.retain(|f| !matches!(f.role, Action(7, _)));
        }
        self.attack = attack;
        let mut exit = false;
        let active = ctx.input(|i| {
            if blocked || !i.focused {
                *self = Self {
                    icon: self.icon.take(),
                    ..Default::default()
                };
                return false;
            }
            if self.exit_until.is_some_and(|t| t <= i.time) {
                self.exit_until = None;
            }
            for event in &i.events {
                if let egui::Event::Touch { id, phase, pos, .. } = event {
                    // At maximum wheel size the outer frames can reach Select
                    // or a custom button. Only claim touches that start off a button.
                    let on_button = *phase == TouchPhase::Start && controls.iter().any(|c| {
                        c.r > 0. && c.center.distance(*pos) <= c.r
                    });
                    if on_button {
                        exit |= self.event(&controls, *id, *phase, *pos, i.time);
                    } else if let Some(command) = self.items.event(*id, *phase, *pos) {
                        self.taps |= command;
                    } else {
                        exit |= self.event(&controls, *id, *phase, *pos, i.time);
                    }
                }
            }
            true
        });
        shared.item_drag.store(self.items.drag.to_bits(), std::sync::atomic::Ordering::Release);
        let command = self.guard_command.take();
        let pressed = self.taps | command.map_or(0, |(mask, _)| mask);
        if dev && pressed != 0 {
            if let Some(attack) = self.attack {
                eprintln!("Dev Play touch {:?} input {:#06x}", attack.weapon, pressed);
            }
        }
        let (buttons, movement) = self.state(&controls);
        shared.ctrl_buttons.store(buttons, Relaxed);
        shared
            .ctrl_lx
            .store((128. + 127. * movement.x).round() as u8, Relaxed);
        shared
            .ctrl_ly
            .store((128. + 127. * movement.y).round() as u8, Relaxed);
        let taps = std::mem::take(&mut self.taps);
        if !active || !attack.is_some_and(|a| a.drawn) {
            shared.guard_tap.clear();
        } else if let Some((mask, timing)) = command {
            shared.guard_tap.press(mask, timing);
        } else if taps != 0 {
            shared.guard_tap.clear();
        }
        let mask = std::mem::take(&mut self.chain_mask);
        if active {
            let tag = if taps & items::MASK != 0 || command.is_some()
                || (attack.is_some_and(|a| a.drawn) && taps != 0 && mask != taps)
            {
                chain::CANCEL
            } else if mask != 0 {
                chain::ATTACK
            } else {
                0
            };
            shared.pending_tap_buttons.fetch_or(taps | tag, Relaxed);
        } else {
            shared
                .pending_tap_buttons
                .store(if attack.is_some() { chain::CANCEL } else { 0 }, Relaxed);
        }
        let drag = std::mem::take(&mut self.drag) * (110. / area.height().max(1.));
        shared.mouse.lock().unwrap().swipe(drag, active);
        if !active {
            return false;
        }
        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("touch"),
        ));
        self.paint(p, area, &controls, settings, buttons, movement);
        exit
    }

    pub fn preview(p: egui::Painter, area: Rect, settings: Settings) {
        let controls = layout_for(area, settings, Some(Attack::PREVIEW));
        Self {
            attack: Some(Attack::PREVIEW),
            ..Self::default()
        }
        .paint(p, area, &controls, settings, 0, Vec2::ZERO);
    }

    fn paint(
        &self,
        mut p: egui::Painter,
        area: Rect,
        controls: &[Control],
        settings: Settings,
        buttons: u32,
        movement: Vec2,
    ) {
        p.multiply_opacity(settings.alpha());
        let white = Color32::WHITE;
        let line = Stroke::new((area.height() * 0.003 * settings.scale()).max(1.), white);
        for c in controls {
            if c.r == 0. {
                continue;
            }
            let held = self.fingers.iter().any(|f| f.role == c.role);
            if let (Action(slot, _), Some(profile)) = (c.role, self.attack) {
                icons::button(
                    &p,
                    c.center,
                    c.r,
                    slot,
                    c.label,
                    profile,
                    self.icon
                        .as_ref()
                        .filter(|(w, _)| *w == profile.weapon)
                        .map(|(_, t)| t.id()),
                    held,
                    area.height(),
                );
                continue;
            }
            let fill = if held {
                Color32::from_rgba_unmultiplied(190, 145, 65, 178)
            } else {
                Color32::from_black_alpha(98)
            };
            p.circle(c.center, c.r, fill, line);
            match c.role {
                Stick => {
                    p.circle_filled(
                        c.center + movement * c.r * 0.70,
                        c.r * 0.43,
                        Color32::from_white_alpha(189),
                    );
                }
                Dpad => {
                    for d in [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y] {
                        let col = if directions(d) & buttons != 0 {
                            Color32::GOLD
                        } else {
                            white
                        };
                        p.arrow(
                            c.center + d * c.r * 0.24,
                            d * c.r * 0.55,
                            Stroke::new(line.width * 1.6, col),
                        );
                    }
                }
                Key(mask) if mask & 0xf000 != 0 => {
                    let both = mask.count_ones() > 1;
                    let r = if both { c.r * 0.29 } else { c.r * 0.50 };
                    let spaced = Vec2::X * c.r * 0.43;
                    if both {
                        if mask & 0x200 != 0 {
                            p.text(
                                c.center - spaced,
                                egui::Align2::CENTER_CENTER,
                                "R",
                                egui::FontId::proportional(c.r * 0.85),
                                white,
                            );
                        } else {
                            weapon_hud::face_symbol(&p, c.center - spaced, r, line, 0x1000);
                        }
                    }
                    let at = if both { c.center + spaced } else { c.center };
                    weapon_hud::face_symbol(
                        &p,
                        at,
                        r,
                        line,
                        if mask == 0x3000 {
                            0x2000
                        } else {
                            mask & 0xf000
                        },
                    );
                }
                _ => {
                    let label = if c.role == Exit && self.exit_until.is_some() {
                        "Sure?"
                    } else {
                        c.label
                    };
                    let font = if label.len() <= 3 {
                        c.r * 0.83
                    } else {
                        c.r * 0.51
                    };
                    p.text(
                        c.center,
                        egui::Align2::CENTER_CENTER,
                        label,
                        egui::FontId::proportional(font),
                        white,
                    );
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn screen() -> Rect {
        Rect::from_min_size(Pos2::ZERO, egui::vec2(960., 540.))
    }
    #[test]
    fn live_weapon_texture_is_reused_only_for_matching_attack_buttons() {
        use Weapon::*;
        let ctx = egui::Context::default();
        let mut overlay = Overlay::default();
        for (weapon, drawn, expected) in [
            (SwordShield, true, &[3, 4, 5, 9, 13][..]),
            (SwordShield, false, &[3, 5]),
            (HeavyBowgun, true, &[3, 5]),
            (LightBowgun, true, &[3, 5]),
            (Bow, true, &[3, 4, 5]),
            (GreatSword, true, &[3, 4, 5, 9]),
            (LongSword, true, &[3, 4, 5, 8]),
            (Lance, true, &[3, 4, 5, 9, 13]),
            (Hammer, true, &[3, 4, 8]),
            (Gunlance, true, &[3, 4, 5, 9]),
            (SwitchAxe, true, &[3, 4, 5, 8]),
            (HuntingHorn, true, &[3, 4, 5, 8]),
            (DualBlades, true, &[3, 4, 5, 8]),
        ] {
            let icon = psp_hle::ge::WeaponIcon {
                weapon,
                rgba: [255; 720],
            };
            overlay.sync_icon(&ctx, &icon);
            let id = overlay.icon.as_ref().unwrap().1.id();
            overlay.sync_icon(&ctx, &icon);
            assert_eq!(overlay.icon.as_ref().unwrap().1.id(), id);
            for current in [weapon, if weapon == Hammer { Lance } else { Hammer }] {
                overlay.attack = Some(Attack {
                    weapon: current,
                    drawn,
                });
                let settings = Settings::default();
                let controls = layout_for(screen(), settings, overlay.attack);
                let output = ctx.run(Default::default(), |ctx| {
                    overlay.paint(
                        ctx.debug_painter(),
                        screen(),
                        &controls,
                        settings,
                        0,
                        Vec2::ZERO,
                    );
                });
                let slots: Vec<_> = output
                    .shapes
                    .iter()
                    .filter_map(|s| {
                        let egui::Shape::Mesh(m) = &s.shape else {
                            return None;
                        };
                        if m.texture_id != id {
                            return None;
                        }
                        let center = m.calc_bounds().center();
                        controls
                            .iter()
                            .position(|c| c.center.distance(center) < c.r * 0.3)
                    })
                    .collect();
                assert_eq!(
                    slots,
                    if current == weapon { expected } else { &[] },
                    "{weapon:?}"
                );
            }
        }
    }

    #[test]
    fn enlarged_item_wheel_does_not_steal_select() {
        let ctx = egui::Context::default();
        let shared = RuntimeShared::new(false, 1, 0);
        let mut overlay = Overlay::default();
        let area = Rect::from_min_size(Pos2::ZERO, egui::vec2(891., 540.));
        let settings = Settings::default();
        let attack = Some(Attack::PREVIEW);
        let pos = layout_for(area, settings, attack)[10].center;
        overlay.items.visible = true;
        overlay.items.layout(area, 100);
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(area),
            events: vec![egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: TouchId(1),
                phase: TouchPhase::Start,
                pos,
                force: None,
            }],
            ..Default::default()
        }, |ctx| { overlay.frame(ctx, &shared, false, settings, attack, false); });
        assert_eq!(shared.ctrl_buttons.load(Relaxed), 1);
    }

    #[test]
    fn held_sheathe_releases_square_when_the_weapon_is_put_away() {
        let ctx = egui::Context::default();
        let shared = RuntimeShared::new(false, 1, 0);
        let mut overlay = Overlay::default();
        let settings = Settings::default();
        let drawn = Some(Attack::PREVIEW);
        let pos = layout_for(screen(), settings, drawn)[7].center;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen()),
                events: vec![egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: TouchId(1),
                    phase: TouchPhase::Start,
                    pos,
                    force: None,
                }],
                ..Default::default()
            },
            |ctx| {
                overlay.frame(ctx, &shared, false, settings, drawn, false);
            },
        );
        assert_eq!(shared.ctrl_buttons.load(Relaxed), 0x8000);
        let sheathed = Some(Attack {
            drawn: false,
            ..Attack::PREVIEW
        });
        let _ = ctx.run(Default::default(), |ctx| {
            overlay.frame(ctx, &shared, false, settings, sheathed, false);
        });
        assert_eq!(shared.ctrl_buttons.load(Relaxed), 0);
    }

    #[test]
    fn quick_guard_attacks_survive_the_guard_transition() {
        use Weapon::*;
        for (weapon, slot, mask, lead) in [
            (SwordShield, 9, 0x1200, 0),
            (SwordShield, 13, 0x2200, 0),
            (GreatSword, 9, 0x1200, 0),
            (Lance, 13, 0x2200, 0),
            (Lance, 9, 0x3200, 32),
            (Gunlance, 9, 0x3200, 32),
            (Gunlance, 13, 0x2200, 32),
        ] {
            let ctx = egui::Context::default();
            let mut overlay = Overlay::default();
            let shared = RuntimeShared::new(false, 1, 0);
            let settings = Settings::default();
            let attack = Some(Attack {
                weapon,
                drawn: true,
            });
            let pos = layout_for(screen(), settings, attack)[slot].center;
            let events = [TouchPhase::Start, TouchPhase::End].map(|phase| egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: TouchId(1),
                pos,
                phase,
                force: None,
            });
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen()),
                    events: events.into(),
                    ..Default::default()
                },
                |ctx| {
                    overlay.frame(ctx, &shared, false, settings, attack, false);
                },
            );
            assert_eq!(shared.ctrl_buttons.load(Relaxed), 0);
            let mut taps = crate::KeyboardTaps::default();
            assert_eq!(taps.buttons_for_frame(&shared, false), 0);
            assert_eq!(taps.chain_press, chain::CANCEL);
            for _ in 0..lead {
                assert_eq!(shared.guard_tap.next(), 0x200);
            }
            for _ in 0..9 {
                assert_eq!(shared.guard_tap.next(), mask);
            }
            assert_eq!(shared.guard_tap.next(), 0);
            shared
                .guard_tap
                .press(mask, guard::timing(weapon, mask).unwrap());
            let _ = ctx.run(Default::default(), |ctx| {
                overlay.frame(ctx, &shared, true, settings, attack, false);
            });
            assert_eq!(shared.guard_tap.next(), 0);
        }
    }

    #[test]
    fn holding_dash_does_not_skip_guard_or_delay_custom_combos() {
        let mut overlay = Overlay::default();
        overlay.attack = Some(Attack {
            weapon: Weapon::Lance,
            drawn: true,
        });
        let mut settings = Settings::default();
        settings.combos[0] = 0x3200;
        let controls = layout_for(screen(), settings, overlay.attack);
        let pos = controls[9].center;
        overlay.event(&controls, TouchId(1), TouchPhase::Start, pos, 0.);
        assert_eq!(
            overlay.guard_command.take(),
            Some((0x3200, guard::Timing::GuardFirst))
        );
        assert_eq!(overlay.state(&controls).0, 0);
        overlay.event(&controls, TouchId(1), TouchPhase::End, pos, 0.);
        let combo = controls
            .iter()
            .find(|c| matches!(c.role, Role::Combo(_, 0x3200)))
            .unwrap();
        overlay.event(&controls, TouchId(2), TouchPhase::Start, combo.center, 1.);
        assert_eq!(overlay.guard_command, None);
        assert_eq!(overlay.state(&controls).0, 0x3200);
    }

    #[test]
    fn dedicated_actions_press_immediately_and_drag_never_changes_the_command() {
        use Weapon::*;
        for weapon in [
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
        ] {
            for drawn in [false, true] {
                let profile = Attack { weapon, drawn };
                let controls = layout_for(screen(), Settings::default(), Some(profile));
                let primary = if drawn && matches!(weapon, HeavyBowgun | LightBowgun) {
                    SECONDARY
                } else {
                    PRIMARY
                };
                assert_eq!(controls[3].role, Action(3, primary));
                if drawn {
                    assert_eq!(controls[7].label, "Sheathe");
                } else {
                    assert_eq!(profile.binding(7), None);
                    assert_eq!(controls[7].r, 0.);
                    assert_eq!(controls[4].label, "Interact");
                    assert_eq!(controls[8].label, "Sprint");
                    let mut overlay = Overlay::default();
                    overlay.event(
                        &controls,
                        TouchId(2),
                        TouchPhase::Start,
                        controls[7].center,
                        0.,
                    );
                    assert_eq!(overlay.state(&controls).0 & 0x8000, 0);
                }
                let ctx = egui::Context::default();
                let _ = ctx.run(Default::default(), |ctx| {
                    Overlay {
                        attack: Some(profile),
                        ..Default::default()
                    }
                    .paint(
                        ctx.debug_painter(),
                        screen(),
                        &controls,
                        Settings::default(),
                        0,
                        Vec2::ZERO,
                    );
                });
                for c in controls {
                    let Action(_, mask) = c.role else { continue };
                    if c.r == 0. {
                        continue;
                    }
                    assert!(!c.label.is_empty());
                    let mut o = Overlay::default();
                    o.event(&controls, TouchId(1), TouchPhase::Start, c.center, 0.);
                    assert_eq!(o.taps, mask);
                    assert_eq!(o.state(&controls).0, mask);
                    o.event(
                        &controls,
                        TouchId(1),
                        TouchPhase::Move,
                        c.center + Vec2::Y * 200.,
                        0.05,
                    );
                    assert_eq!(o.state(&controls).0, mask);
                    assert_eq!(o.drag, Vec2::ZERO);
                    o.event(&controls, TouchId(1), TouchPhase::End, c.center, 0.3);
                    assert_eq!(o.state(&controls).0, 0);
                }
            }
        }
    }
    #[test]
    fn dedicated_layout_fits_phone_and_tablet_with_all_combo_slots() {
        let profile = Attack::PREVIEW;
        for ratio in [1.33, 1.65, 1.78, 2.22] {
            let area = Rect::from_min_size(Pos2::ZERO, egui::vec2(540. * ratio, 540.));
            let controls = layout_for(
                area,
                Settings {
                    size: 125,
                    combos: [0x3200; SLOTS],
                    ..Settings::default()
                },
                Some(profile),
            );
            assert_eq!(controls[7].role, Action(7, 0x8000));
            assert_eq!(controls[8].role, Action(8, R));
            for (i, c) in controls.iter().enumerate() {
                assert!(area.shrink(c.r).contains(c.center));
                for (j, other) in controls.iter().enumerate().skip(i + 1) {
                    assert!(
                        c.center.distance(other.center) > c.r + other.r,
                        "{i} overlaps {j} at {ratio}"
                    );
                }
            }
        }
    }

    #[test]
    fn ten_combo_slots_are_independent_even_with_duplicate_masks() {
        let mut settings = Settings {
            combos: [0x3200; SLOTS],
            ..Default::default()
        };
        settings.positions[BASE].center = Some([0.47, 0.6]);
        settings.positions[BASE].size = 120;
        let settings: Settings =
            toml::from_str(&toml::to_string_pretty(&settings).unwrap()).unwrap();
        let controls = layout(screen(), settings);
        let mut o = Overlay::default();
        for i in 0..SLOTS {
            let c = controls[BASE + i];
            o.event(
                &controls,
                TouchId(i as u64),
                TouchPhase::Start,
                c.center,
                0.,
            );
            assert_eq!(o.fingers.last().unwrap().role, Combo(i, 0x3200));
        }
        for i in 0..SLOTS {
            assert_eq!(o.state(&controls).0, 0x3200);
            o.event(
                &controls,
                TouchId(i as u64),
                TouchPhase::End,
                controls[BASE + i].center,
                0.2,
            );
        }
        assert_eq!(o.state(&controls).0, 0);
        assert_eq!(o.taps, 0x3200);
    }

    #[test]
    fn preview_changes_opacity_without_resizing_the_stick() {
        let draw = |opacity| {
            let ctx = egui::Context::default();
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                Overlay::preview(
                    ctx.debug_painter(),
                    screen(),
                    Settings {
                        opacity,
                        ..Settings::default()
                    },
                );
            });
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Circle(c) => Some((c.radius, c.stroke.color.a())),
                    _ => None,
                })
                .unwrap()
        };
        let (r, full) = draw(100);
        let (small, dim) = draw(20);
        assert_eq!(r, small);
        assert!(dim > 0 && dim < full);
    }

    #[test]
    fn controls_scale_with_hit_regions_and_never_overlap() {
        for ratio in [1.33, 1.65, 1.77, 2.22] {
            let area = Rect::from_min_size(Pos2::ZERO, egui::vec2(540. * ratio, 540.));
            for size in [60, 100, 125] {
                let settings = Settings {
                    size,
                    combos: [0x3200; SLOTS],
                    ..Default::default()
                };
                let controls = layout(area, settings);
                for (i, c) in controls.iter().enumerate() {
                    assert!(area.shrink(c.r).contains(c.center));
                    for other in &controls[i + 1..] {
                        assert!(c.center.distance(other.center) > c.r + other.r);
                    }
                    if c.role != Exit {
                        let mut overlay = Overlay::default();
                        overlay.event(
                            &controls,
                            TouchId(1),
                            TouchPhase::Start,
                            c.center + Vec2::Y * c.r * 0.99,
                            0.,
                        );
                        assert_eq!(overlay.fingers[0].role, c.role);
                    }
                }
            }
        }
        let small = layout(
            screen(),
            Settings {
                size: 60,
                ..Default::default()
            },
        );
        let big = layout(
            screen(),
            Settings {
                size: 125,
                ..Default::default()
            },
        );
        let point = big[3].center + Vec2::X * big[3].r * 0.8;
        for (controls, expected) in [(small, Camera), (big, Key(0x1000))] {
            let mut overlay = Overlay::default();
            overlay.event(&controls, TouchId(1), TouchPhase::Start, point, 0.);
            assert_eq!(overlay.fingers[0].role, expected);
        }
    }

    #[test]
    fn touch_preferences_round_trip_and_old_configs_keep_defaults() {
        let mut config: crate::config::LauncherConfig =
            toml::from_str("resolution_scale=2").unwrap();
        assert_eq!(config.touch, Settings::default());
        config.touch = Settings {
            size: 116,
            opacity: 35,
            ..Default::default()
        };
        let restored: crate::config::LauncherConfig =
            toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
        assert_eq!(restored.touch, config.touch);
        assert_eq!(restored.touch.alpha(), 0.35);
    }

    #[test]
    fn stick_guard_attack_and_camera_have_independent_fingers() {
        let mut overlay = Overlay::default();
        let controls = layout(screen(), Settings::default());
        let point = |role| controls.iter().find(|c| c.role == role).unwrap().center;
        for (id, position) in [
            (1, point(Stick)),
            (2, point(Key(0x200))),
            (3, point(Key(0x1000))),
            (4, screen().center()),
        ] {
            overlay.event(&controls, TouchId(id), TouchPhase::Start, position, 0.);
        }
        overlay.event(
            &controls,
            TouchId(1),
            TouchPhase::Move,
            point(Stick) + Vec2::X * 110.,
            0.,
        );
        overlay.event(
            &controls,
            TouchId(4),
            TouchPhase::Move,
            screen().center() + Vec2::Y * 20.,
            0.,
        );
        assert_eq!(overlay.state(&controls), (0x1200, Vec2::X));
        assert_eq!(overlay.drag, Vec2::Y * 20.);
        overlay.event(
            &controls,
            TouchId(3),
            TouchPhase::End,
            point(Key(0x1000)),
            0.,
        );
        assert_eq!(overlay.state(&controls), (0x200, Vec2::X));
        overlay.event(&controls, TouchId(1), TouchPhase::Cancel, point(Stick), 0.);
        assert_eq!(overlay.state(&controls), (0x200, Vec2::ZERO));
    }
    #[test]
    fn touch_actions_cover_every_psp_button_and_fit_landscape() {
        for ratio in [1.33, 1.77, 2.22] {
            let r = Rect::from_min_size(Pos2::ZERO, egui::vec2(540. * ratio, 540.));
            let controls = layout(r, Settings::default());
            let mut keys = 0;
            for c in controls {
                assert!(r.shrink(c.r).contains(c.center));
                let mut o = Overlay::default();
                o.event(&controls, TouchId(2), TouchPhase::Start, c.center, 0.);
                if let Key(mask) = c.role {
                    keys |= mask;
                    assert_eq!(o.state(&controls).0, mask);
                }
            }
            assert_eq!(keys, 0xf309);
        }
        assert_eq!(directions(egui::vec2(-1., 1.)), 0xc0);
        assert_eq!(directions(-Vec2::Y), 0x10);
        assert_eq!(directions(Vec2::X), 0x20);
    }
    #[test]
    fn fast_tap_survives_a_frame_and_dialog_releases_all_controls() {
        let ctx = egui::Context::default();
        let mut o = Overlay::default();
        let shared = RuntimeShared::new(false, 2, 0);
        let pos = layout(screen(), Settings::default())
            .into_iter()
            .find(|c| c.role == Key(0x3000))
            .unwrap()
            .center;
        let events = [TouchPhase::Start, TouchPhase::End].map(|phase| egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: TouchId(1),
            phase,
            pos,
            force: None,
        });
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen()),
                events: events.into(),
                ..Default::default()
            },
            |ctx| {
                o.frame(ctx, &shared, false, Settings::default(), None, false);
            },
        );
        assert_eq!(shared.pending_tap_buttons.load(Relaxed), 0x3000);
        assert_eq!(shared.ctrl_buttons.load(Relaxed), 0);
        let _ = ctx.run(Default::default(), |ctx| {
            o.frame(ctx, &shared, true, Settings::default(), None, false);
        });
        assert_eq!(shared.pending_tap_buttons.load(Relaxed), 0);
        assert_eq!(shared.ctrl_lx.load(Relaxed), 128);
        assert_eq!(shared.ctrl_ly.load(Relaxed), 128);
    }
}
