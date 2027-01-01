//! Landscape touch controls. Positions are measured in screen heights from
//! the nearest edge, so wider phones leave more room to swipe in the middle.
pub mod chain;
pub mod editor;
pub mod guard;
pub mod items;
pub mod scene;
pub(crate) mod icons;
use crate::RuntimeShared;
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
            ChargeBlade => ("Charged Slash", "Shield Thrust", "Morph"),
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
                ChargeBlade => (R | PRIMARY, "Morph Axe"),
                _ => return None,
            },
            13 => match self.weapon {
                SwordShield => (R | SECONDARY, "Guard Slash"),
                Lance => (R | SECONDARY, "Counter"),
                Gunlance => (R | SECONDARY, "Reload"),
                ChargeBlade => (R | SECONDARY, "Charge Phials"),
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
    Gesture,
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
pub(crate) struct Placement {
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

const WEAPON_COUNT: usize = Weapon::ALL.len();

fn de_weapon_positions<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<[[Placement; 8]; WEAPON_COUNT], D::Error> {
    let rows: Vec<[Placement; 8]> = serde::Deserialize::deserialize(de)?;
    let mut out = [[Placement::default(); 8]; WEAPON_COUNT];
    for (dst, src) in out.iter_mut().zip(rows.into_iter()) {
        *dst = src;
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub size: u8,
    pub opacity: u8,
    positions: [Placement; TOTAL],
    combos: [u32; SLOTS],
    #[serde(deserialize_with = "de_weapon_positions")]
    weapon_positions: [[Placement; 8]; WEAPON_COUNT],
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            size: 100,
            opacity: 82,
            positions: [Placement::default(); TOTAL],
            combos: [0; SLOTS],
            weapon_positions: [[Placement::default(); 8]; WEAPON_COUNT],
        }
    }
}

const ACTION_SLOTS: [usize; 8] = [3, 4, 5, 6, 7, 8, 9, 13];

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
    fn action_index(slot: usize) -> Option<usize> {
        ACTION_SLOTS.iter().position(|&s| s == slot)
    }
    pub(crate) fn placement(&self, weapon: Option<Weapon>, slot: usize) -> Placement {
        if let (Some(w), Some(idx)) = (weapon, Self::action_index(slot)) {
            let custom = self.weapon_positions[w.index()][idx];
            if custom != Placement::default() {
                return custom;
            }
        }
        self.positions[slot]
    }
    fn placement_mut(&mut self, weapon: Option<Weapon>, slot: usize) -> &mut Placement {
        if let (Some(w), Some(idx)) = (weapon, Self::action_index(slot)) {
            let entry = &mut self.weapon_positions[w.index()][idx];
            if *entry == Placement::default() && self.positions[slot] != Placement::default() {
                *entry = self.positions[slot];
            }
            return entry;
        }
        &mut self.positions[slot]
    }
    fn reset_slot(&mut self, weapon: Option<Weapon>, slot: usize) {
        if let (Some(w), Some(idx)) = (weapon, Self::action_index(slot)) {
            self.weapon_positions[w.index()][idx] = Placement::default();
        } else {
            self.positions[slot] = Placement::default();
        }
    }
    fn reset_weapon(&mut self, weapon: Weapon) {
        self.weapon_positions[weapon.index()] = [Placement::default(); 8];
    }
    fn reset_all_layouts(&mut self) {
        self.positions = [Placement::default(); TOTAL];
        self.weapon_positions = [[Placement::default(); 8]; WEAPON_COUNT];
    }
}

#[cfg(test)]
fn layout(area: Rect, settings: Settings) -> [Control; TOTAL] {
    layout_for(area, settings, None)
}
fn layout_for(area: Rect, settings: Settings, profile: Option<Attack>) -> [Control; TOTAL] {
    layout_for_state(area, settings, profile, MenuState::Closed)
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VillagePrompt {
    pub in_hall: bool,
    pub has_destination: bool,
    pub at_door: bool,
    pub change: bool,
    pub soak: bool,
    pub square: bool,
    pub circle: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuState {
    #[default]
    Closed,
    Village(VillagePrompt),
    Navigation,
    Options,
    Beacon,
    HotSpring,
    SaveData,
}

fn layout_for_state(
    area: Rect,
    settings: Settings,
    profile: Option<Attack>,
    menu: MenuState,
) -> [Control; TOTAL] {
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
        at(0., 0., 0., Dpad, ""),
        at(0., 0., 0., Key(0x100), ""),
        at(0., 0., 0., Key(0x1000), ""),
        at(0., 0., 0., Key(0x2000), ""),
        at(0., 0., 0., Key(0x3000), ""),
        at(0., 0., 0., Key(0x4000), ""),
        at(0., 0., 0., Key(0x8000), ""),
        at(0., 0., 0., Key(0x200), ""),
        at(0., 0., 0., Key(0x1200), ""),
        at(0., 0., 0., Key(1), ""),
        at(0.53, 0.895, 0.057, Key(8), "Option"),
        at(0.09, 0.25, 0.05, Exit, "Exit"),
        at(0., 0., 0., Key(0x2200), ""),
    ];
    if let Some(profile) = profile {
        // Keep Option clear of the bottom-center item wheel in quests.
        standard[11] = at(0.53, 0.725, 0.057, Key(8), "Option");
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
    } else if let MenuState::Village(vp) = menu {
        standard[8] = at(-0.32, 0.365, 0.072, Key(0x200), "Sprint");
        if vp.has_destination && vp.at_door {
            standard[5] = at(-0.15, 0.18, 0.062, Key(0x1000), "Select Destination");
        }
        let has_square = vp.change || vp.soak || vp.square;
        if vp.circle {
            standard[3] = at(-0.19, 0.76, 0.085, Key(0x2000), "Interact");
        }
        if has_square {
            let x = if vp.circle { -0.44 } else { -0.19 };
            let label = if vp.change {
                "Get Changed"
            } else if vp.soak {
                "Inside Hotspring"
            } else if vp.in_hall && vp.at_door {
                "Exit"
            } else if vp.has_destination && !vp.at_door {
                "Interact"
            } else {
                "Enter"
            };
            standard[4] = at(x, 0.76, 0.085, Key(0x8000), label);
        }
    } else if menu == MenuState::HotSpring {
        standard[11].r = 0.;
        standard[4] = at(-0.19, 0.76, 0.085, Key(0x8000), "Stand Up");
        standard[6] = at(-0.44, 0.76, 0.085, Gesture, "Gestures");
    } else if menu == MenuState::SaveData {
        standard[11].r = 0.;
        standard[4] = at(-0.19, 0.76, 0.085, Key(0x8000), "Save Data");
    } else if menu != MenuState::Closed {
        // Hide the analog stick in menus / Quest Complete reward screens.
        standard[0].r = 0.;
        standard[1] = at(0.26, 0.72, 0.115, Dpad, "");
        // Place the three shortcuts below the quest menu's description line.
        let row = if menu == MenuState::Beacon { 0.88 } else { 0.76 };
        let button = |x, mask, label| at(x, row, 0.075, Key(mask), label);
        standard[4] = button(-0.20, 0x2000, "Confirm");
        standard[6] = button(
            -0.42,
            0x4000,
            if menu == MenuState::Navigation {
                "Close"
            } else {
                "Cancel"
            },
        );
        // Hide settings (Option) in item box, NPC dialogues, market, smithy, and menus.
        standard[11].r = 0.;
        if menu == MenuState::Beacon {
            standard[3] = button(-0.64, 0x1000, "Beacon");
        }
    }
    std::array::from_fn(|i| {
        let mut control = if i < BASE {
            standard[i]
        } else {
            at(0., 0., 0., Combo(i - BASE, 0), "")
        };
        if profile.is_some() || !matches!(i, 1 | 3 | 4 | 6) {
            let placement = settings.placement(profile.map(|p| p.weapon), i);
            control.r *= placement.size.clamp(60, 160) as f32 / 100.;
            if let Some([x, y]) = placement.center {
                control.center = area.min + area.size() * egui::vec2(x, y);
            }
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
    menu: MenuState,
    quest_interact: bool,
    gesture_index: usize,
    spring_seated: bool,
    viewport: Option<Rect>,
    tap: Option<(TouchId, Pos2)>,
    drag: Vec2,
    taps: u32,
    chain_mask: u32,
    guard_command: Option<(u32, guard::Timing)>,
    exit_until: Option<f64>,
}
impl Overlay {
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn set_viewport(&mut self, rect: Rect) {
        self.viewport = Some(rect);
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn set_quest_interact(&mut self, active: bool) {
        // Keep ownership through the gathering animation. The emulation
        // worker gates the next press on a fresh guest interaction prompt.
        self.quest_interact = active;
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn set_menu(&mut self, menu: MenuState) {
        if self.menu != menu {
            if menu != MenuState::Closed {
                self.spring_seated = menu == MenuState::HotSpring;
            }
            if let (MenuState::Village(old), MenuState::Village(new)) = (self.menu, menu) {
                // Keep Sprint held when walking past contextual village prompts.
                let keep_circle = old.circle && new.circle;
                let keep_square =
                    (old.change && new.change) || (old.soak && new.soak) || (old.square && new.square);
                let keep_destination =
                    old.has_destination && old.at_door && new.has_destination && new.at_door;
                self.fingers.retain(|f| match f.role {
                    Key(0x2000) => keep_circle,
                    Key(0x8000) => keep_square,
                    Key(0x1000) => keep_destination,
                    _ => true,
                });
            } else {
                self.fingers.retain(|f| !matches!(f.role, Key(_) | Dpad | Gesture));
            }
            self.menu = menu;
        }
    }

    fn controls(&self, area: Rect, settings: Settings, attack: Option<Attack>) -> [Control; TOTAL] {
        let mut controls = layout_for_state(area, settings, attack, self.menu);
        // Hide quest Interact (sheathed slot 4) when no active interaction prompt is shown.
        if attack.is_some_and(|a| !a.drawn) && !self.quest_interact {
            controls[4].r = 0.;
        }
        // The game drops the seated prompt until the gesture finishes.
        if self.spring_seated && self.menu == MenuState::Closed && attack.is_none() {
            controls[11].r = 0.;
        }
        controls
    }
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
                // The guest hides the strip during each animation, so reset
                // the cycle only on Stand Up, not when the prompt disappears.
                if self.menu == MenuState::HotSpring && role == Key(0x8000) {
                    self.gesture_index = 0;
                    self.spring_seated = false;
                }
                if role == Gesture {
                    // One native gesture per press, even when the finger stays down.
                    const KEYS: [u32; 7] = [0x1000, 0x4000, 0x2000, 0x10, 0x20, 0x40, 0x80];
                    self.taps |= KEYS[self.gesture_index];
                    self.gesture_index = (self.gesture_index + 1) % KEYS.len();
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
        let controls = self.controls(area, settings, attack);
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
        if self.attack.is_some_and(|a| !a.drawn) && attack.is_some_and(|a| a.drawn) {
            self.fingers.retain(|f| !matches!(f.role, Action(4, _)));
        }
        self.attack = attack;
        let mut exit = false;
        let mut screen_tap = None;
        let mut back_pressed = false;
        let active = ctx.input(|i| {
            if blocked || !i.focused {
                *self = Self {
                    icon: self.icon.take(),
                    menu: self.menu,
                    quest_interact: self.quest_interact,
                    spring_seated: self.spring_seated,
                    gesture_index: self.gesture_index,
                    viewport: self.viewport,
                    ..Default::default()
                };
                return false;
            }
            back_pressed = i.key_pressed(egui::Key::Escape);
            if self.exit_until.is_some_and(|t| t <= i.time) {
                self.exit_until = None;
            }
            for event in &i.events {
                if let egui::Event::Touch { id, phase, pos, .. } = event {
                    if *phase == TouchPhase::Start && shared.return_prompt.visible()
                        && crate::quest_actions::skip_rect(area).contains(*pos)
                    {
                        shared.return_prompt.request();
                        continue;
                    }
                    if *phase == TouchPhase::Start && self.menu == MenuState::Closed
                        && shared.targets.lock().unwrap().tap(self.viewport.unwrap_or(area), *pos)
                    {
                        continue;
                    }
                    // At maximum wheel size the outer frames can reach Option.
                    // Only claim touches that start off a button.
                    let on_button = *phase == TouchPhase::Start && controls.iter().any(|c| {
                        c.r > 0. && c.center.distance(*pos) <= c.r
                    });
                    let prev_drag = self.items.drag;
                    if on_button {
                        exit |= self.event(&controls, *id, *phase, *pos, i.time);
                    } else if let Some(command) = self.items.event(*id, *phase, *pos) {
                        if command & (items::NEXT | items::PREVIOUS) != 0
                            && self.items.drag == 0.
                            && prev_drag != 0.
                        {
                            shared
                                .item_release_drag
                                .store(prev_drag.to_bits(), std::sync::atomic::Ordering::Release);
                        }
                        self.taps |= command;
                    } else {
                        let prev_len = self.fingers.len();
                        exit |= self.event(&controls, *id, *phase, *pos, i.time);
                        if self.attack.is_none() {
                            match phase {
                                TouchPhase::Start
                                    if self.fingers.len() > prev_len
                                        && self.fingers.last().is_some_and(|f| f.role == Camera) =>
                                {
                                    self.tap = Some((*id, *pos));
                                }
                                TouchPhase::Move => {
                                    if self.tap.is_some_and(|(tid, start)| {
                                        tid == *id && start.distance(*pos) > 14.
                                    }) {
                                        self.tap = None;
                                    }
                                }
                                TouchPhase::End => {
                                    if let Some((_, start)) = self.tap.take_if(|(tid, _)| *tid == *id) {
                                        if start.distance(*pos) <= 14. {
                                            screen_tap = Some(*pos);
                                        }
                                    }
                                }
                                TouchPhase::Cancel => {
                                    self.tap.take_if(|(tid, _)| *tid == *id);
                                }
                                _ => {}
                            }
                        } else {
                            self.tap = None;
                        }
                    }
                }
            }
            true
        });
        if active {
            let viewport = self.viewport.unwrap_or(area);
            let mut mouse = shared.mouse.lock().unwrap();
            let drag = std::mem::take(&mut self.drag) * (110. / area.height().max(1.));
            mouse.swipe(drag, true);
            if back_pressed {
                if mouse.navigation.menu.is_some() {
                    mouse.navigation.cancel();
                    mouse.navigation.pointer(None, false, false, false, true);
                } else {
                    self.taps |= 0x4000;
                }
            } else if let Some(pos) = screen_tap {
                let point = crate::mouse::guest_point(viewport, pos);
                if mouse.navigation.menu.is_some() {
                    mouse.navigation.tap(point);
                } else if point.is_some() {
                    self.taps |= 0x2000;
                }
            }
        } else {
            self.drag = Vec2::ZERO;
            shared.mouse.lock().unwrap().swipe(Vec2::ZERO, false);
        }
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

    #[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
    pub fn preview(p: egui::Painter, area: Rect, settings: Settings) {
        Self::preview_weapon(p, area, settings, Attack::PREVIEW.weapon);
    }

    pub fn preview_weapon(p: egui::Painter, area: Rect, settings: Settings, weapon: Weapon) {
        let attack = Attack {
            weapon,
            drawn: true,
        };
        let controls = layout_for(area, settings, Some(attack));
        Self {
            attack: Some(attack),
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
            if matches!(c.role, Stick) {
                icons::stick(&p, c.center, c.r, movement, held);
                continue;
            }
            let confirm = c.role == Exit && self.exit_until.is_some();
            let fill = if held || confirm {
                Color32::from_rgba_unmultiplied(190, 145, 65, 178)
            } else {
                Color32::from_black_alpha(98)
            };
            p.circle(c.center, c.r, fill, line);
            match c.role {
                Dpad => icons::dpad(&p, c.center, c.r, buttons),
                Gesture => icons::gesture(&p, c.center, c.r),
                Key(0x8000) => match self.menu {
                    MenuState::Village(vp) if vp.change => icons::change(&p, c.center, c.r),
                    MenuState::Village(vp) if vp.soak => icons::bath(&p, c.center, c.r),
                    MenuState::Village(vp) if vp.in_hall && vp.at_door => {
                        icons::exit(&p, c.center, c.r, false)
                    }
                    MenuState::Village(vp) if vp.has_destination && !vp.at_door => {
                        icons::interact(&p, c.center, c.r)
                    }
                    MenuState::Village(_) => icons::enter(&p, c.center, c.r),
                    MenuState::SaveData => icons::save_data(&p, c.center, c.r),
                    _ => icons::stand_up(&p, c.center, c.r),
                },
                Key(0x200) => icons::sprint(&p, c.center, c.r),
                Key(8) => icons::option(&p, c.center, c.r),
                Key(0x1000) => match self.menu {
                    MenuState::Village(_) | MenuState::SaveData => icons::destination(&p, c.center, c.r),
                    _ => icons::beacon(&p, c.center, c.r),
                },
                Key(0x2000) => match self.menu {
                    MenuState::Village(_) => icons::interact(&p, c.center, c.r),
                    _ => icons::confirm(&p, c.center, c.r),
                },
                Key(0x4000) => icons::cancel(&p, c.center, c.r),
                Exit => icons::exit(&p, c.center, c.r, confirm),
                _ => {
                    let font = if c.label.len() <= 3 {
                        c.r * 0.83
                    } else {
                        c.r * 0.51
                    };
                    p.text(
                        c.center,
                        egui::Align2::CENTER_CENTER,
                        c.label,
                        egui::FontId::proportional(font),
                        white,
                    );
                }
            }
            if matches!(c.role, Gesture | Key(0x8000) | Key(0x200))
                || (matches!(c.role, Key(0x2000) | Key(0x1000))
                    && matches!(self.menu, MenuState::Village(_) | MenuState::SaveData))
            {
                p.text(c.center + egui::vec2(0., c.r * 1.12), egui::Align2::CENTER_TOP,
                    c.label, egui::FontId::proportional(c.r * 0.36), white);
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
    fn spring_buttons_send_square_and_cycle_native_gestures() {
        let mut overlay = Overlay::default();
        overlay.set_menu(MenuState::HotSpring);
        let controls = layout_for_state(screen(), Settings { size: 125, ..Default::default() }, None, overlay.menu);
        let (stand, gesture) = (controls[4], controls[6]);
        assert_eq!(controls[11].r, 0.);
        assert!(stand.center.distance(gesture.center) > stand.r + gesture.r);
        assert_eq!(stand.center.y, gesture.center.y);
        assert_eq!(stand.role, Key(0x8000));
        assert_eq!(gesture.role, Gesture);
        for mask in [0x1000, 0x4000, 0x2000, 0x10, 0x20, 0x40, 0x80, 0x1000, 0x8000] {
            let pos = if mask == 0x8000 { stand.center } else { gesture.center };
            overlay.event(&controls, TouchId(1), TouchPhase::Start, pos, 0.);
            assert_eq!(std::mem::take(&mut overlay.taps), mask);
            overlay.event(&controls, TouchId(1), TouchPhase::End, pos, 0.);
            assert_eq!(overlay.state(&controls).0, 0);
            overlay.set_menu(MenuState::HotSpring); // Repeated guest frame before the animation.
            overlay.set_menu(MenuState::Closed);
            let option = overlay.controls(screen(), Settings::default(), None)[11];
            assert_eq!(option.r > 0., mask == 0x8000);
            overlay.set_menu(MenuState::HotSpring);
        }
        assert_eq!(overlay.gesture_index, 0);
        assert_eq!(layout(screen(), Settings::default())[4].r, 0.);

        // Bed prompt hides Gestures and Select Destination, and replaces Stand Up with Save Data.
        let save = layout_for_state(screen(), Settings { size: 125, ..Default::default() }, None, MenuState::SaveData);
        assert_eq!(save[4].role, Key(0x8000));
        assert_eq!(save[4].label, "Save Data");
        assert!(save[4].r > 0.);
        assert_eq!(save[5].r, 0., "Select Destination must be hidden at the bed");
        assert_eq!(save[6].r, 0., "Gestures must be hidden at the bed");
        assert_eq!(save[11].r, 0.);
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
            (ChargeBlade, true, &[3, 4, 5, 8, 9, 13]),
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
    fn enlarged_item_wheel_does_not_steal_buttons() {
        let ctx = egui::Context::default();
        let shared = RuntimeShared::new(false, 1, 0);
        let mut overlay = Overlay::default();
        let area = Rect::from_min_size(Pos2::ZERO, egui::vec2(891., 540.));
        let mut settings = Settings::default();
        settings.positions[11].center = Some([0.38, 0.90]);
        let attack = Some(Attack::PREVIEW);
        let pos = layout_for(area, settings, attack)[11].center;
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
        assert_eq!(shared.ctrl_buttons.load(Relaxed), 8);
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
    fn holding_dash_does_not_skip_guard() {
        let mut overlay = Overlay::default();
        overlay.attack = Some(Attack {
            weapon: Weapon::Lance,
            drawn: true,
        });
        let settings = Settings::default();
        let controls = layout_for(screen(), settings, overlay.attack);
        let pos = controls[9].center;
        overlay.event(&controls, TouchId(1), TouchPhase::Start, pos, 0.);
        assert_eq!(
            overlay.guard_command.take(),
            Some((0x3200, guard::Timing::GuardFirst))
        );
        assert_eq!(overlay.state(&controls).0, 0);
        overlay.event(&controls, TouchId(1), TouchPhase::End, pos, 0.);
        assert!(controls[BASE..].iter().all(|c| c.r == 0.));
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
            ChargeBlade,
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
    fn dedicated_layout_fits_phone_and_tablet() {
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
            assert!(controls[BASE..].iter().all(|c| c.r == 0.));
            for (i, c) in controls.iter().enumerate() {
                if c.r == 0. {
                    continue;
                }
                assert!(area.shrink(c.r).contains(c.center));
                for (j, other) in controls.iter().enumerate().skip(i + 1) {
                    if other.r == 0. {
                        continue;
                    }
                    assert!(
                        c.center.distance(other.center) > c.r + other.r,
                        "{i} overlaps {j} at {ratio}"
                    );
                }
            }
        }
    }

    #[test]
    fn village_and_menu_layouts_show_expected_buttons_without_overlap() {
        for ratio in [1.33, 1.77, 2.22] {
            let area = Rect::from_min_size(Pos2::ZERO, egui::vec2(540. * ratio, 540.));
            let settings = Settings { size: 125, ..Default::default() };
            for (vp, circle_label, square_label) in [
                (VillagePrompt::default(), None, None),
                (VillagePrompt { circle: true, ..Default::default() }, Some("Interact"), None),
                (VillagePrompt { square: true, ..Default::default() }, None, Some("Enter")),
                (VillagePrompt { square: true, circle: true, ..Default::default() }, Some("Interact"), Some("Enter")),
                (VillagePrompt { has_destination: true, square: true, ..Default::default() }, None, Some("Interact")),
                (VillagePrompt { has_destination: true, square: true, at_door: true, ..Default::default() }, None, Some("Enter")),
                (VillagePrompt { in_hall: true, has_destination: true, ..Default::default() }, None, None),
                (VillagePrompt { in_hall: true, has_destination: true, circle: true, ..Default::default() }, Some("Interact"), None),
                (VillagePrompt { in_hall: true, has_destination: true, square: true, ..Default::default() }, None, Some("Interact")),
                (VillagePrompt { in_hall: true, has_destination: true, square: true, at_door: true, ..Default::default() }, None, Some("Exit")),
                (VillagePrompt { in_hall: true, has_destination: true, circle: true, change: true, ..Default::default() }, Some("Interact"), Some("Get Changed")),
                (VillagePrompt { in_hall: true, has_destination: true, soak: true, ..Default::default() }, None, Some("Inside Hotspring")),
            ] {
                let controls = layout_for_state(area, settings, None, MenuState::Village(vp));
                assert!(controls[0].r > 0., "Stick missing in village");
                assert_eq!(controls[8].role, Key(0x200));
                assert_eq!(controls[8].label, "Sprint");
                assert!(controls[8].r > 0., "Sprint missing in village");
                assert!(controls[11].r > 0., "Option missing in village");
                assert!(controls[12].r > 0., "Exit missing in village");
                if vp.has_destination && vp.at_door {
                    assert_eq!(controls[5].role, Key(0x1000));
                    assert_eq!(controls[5].label, "Select Destination");
                    assert!(controls[5].r > 0.);
                } else {
                    assert_eq!(controls[5].r, 0.);
                }
                if let Some(label) = circle_label {
                    assert_eq!(controls[3].role, Key(0x2000));
                    assert_eq!(controls[3].label, label);
                    assert!(controls[3].r > 0.);
                } else {
                    assert_eq!(controls[3].r, 0.);
                }
                if let Some(label) = square_label {
                    assert_eq!(controls[4].role, Key(0x8000));
                    assert_eq!(controls[4].label, label);
                    assert!(controls[4].r > 0.);
                } else {
                    assert_eq!(controls[4].r, 0.);
                }
                for (i, c) in controls.iter().enumerate() {
                    if c.r == 0. { continue; }
                    assert!(area.shrink(c.r).contains(c.center));
                    for (j, other) in controls.iter().enumerate().skip(i + 1) {
                        if other.r == 0. { continue; }
                        assert!(c.center.distance(other.center) > c.r + other.r, "{i} overlaps {j} in village");
                    }
                }
            }
            let nav = layout_for_state(area, settings, None, MenuState::Navigation);
            assert_eq!(nav[0].r, 0., "Analog stick must be hidden in menus / Quest Complete");
            assert_eq!(nav[1].role, Dpad);
            assert!(nav[1].r > 0.);
            assert_eq!(nav[4].role, Key(0x2000));
            assert_eq!(nav[4].label, "Confirm");
            assert!(nav[4].r > 0.);
            assert_eq!(nav[6].role, Key(0x4000));
            assert_eq!(nav[6].label, "Close");
            assert!(nav[6].r > 0.);
            assert_eq!(nav[8].r, 0., "Sprint must be hidden in NPC/item box/market/smithy");
            assert_eq!(nav[11].r, 0., "Option/settings must be hidden in NPC/item box/market/smithy");
        }
        // Sheathed quest controls hide Interact when no active interaction prompt exists.
        let mut q = Overlay::default();
        let sheathed = Some(Attack { weapon: Weapon::SwordShield, drawn: false });
        assert_eq!(q.controls(screen(), Settings::default(), sheathed)[4].r, 0.);
        q.set_quest_interact(true);
        assert!(q.controls(screen(), Settings::default(), sheathed)[4].r > 0.);
        let pad = q.controls(screen(), Settings::default(), sheathed);
        q.attack = sheathed;
        q.event(&pad, TouchId(42), TouchPhase::Start, pad[4].center, 0.);
        q.set_quest_interact(false);
        let hidden = q.controls(screen(), Settings::default(), sheathed);
        assert_eq!(hidden[4].r, 0.);
        assert_eq!(q.state(&hidden).0, SECONDARY);
        q.event(&hidden, TouchId(42), TouchPhase::End, pad[4].center, 0.);
        assert_eq!(q.state(&hidden).0, 0);
        let mut o = Overlay::default();
        o.set_menu(MenuState::Village(VillagePrompt::default()));
        let controls = o.controls(screen(), Settings::default(), None);
        o.event(&controls, TouchId(7), TouchPhase::Start, controls[8].center, 0.);
        o.set_menu(MenuState::Village(VillagePrompt { in_hall: true, soak: true, ..Default::default() }));
        let (buttons, _) = o.state(&o.controls(screen(), Settings::default(), None));
        assert_eq!(buttons, 0x200, "Sprint should stay held when entering hot spring prompt");
        o.set_menu(MenuState::Navigation);
        let (buttons, _) = o.state(&o.controls(screen(), Settings::default(), None));
        assert_eq!(buttons, 0, "Sprint must release when entering a menu/dialogue");
    }

    #[test]
    fn menus_hide_face_keys_and_screen_tap_navigates() {
        let ctx = egui::Context::default();
        let mut o = Overlay::default();
        let shared = RuntimeShared::new(false, 2, 0);
        let controls = layout(screen(), Settings::default());
        for slot in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 13] {
            assert_eq!(controls[slot].r, 0.);
        }
        assert!(controls[0].r > 0.);
        assert!(controls[11].r > 0.);
        assert!(controls[12].r > 0.);

        for ratio in [1.33, 1.77, 2.22] {
            let area = Rect::from_min_size(Pos2::ZERO, egui::vec2(540. * ratio, 540.));
            let menu_controls = layout_for_state(area, Settings { size: 125, ..Default::default() }, None, MenuState::Beacon);
            assert_eq!(menu_controls[11].r, 0.);
            assert_eq!(menu_controls[3].role, Key(0x1000));
            for slot in [3, 6] {
                assert_eq!(menu_controls[slot].center.y, menu_controls[4].center.y);
                assert_eq!(menu_controls[slot].r, menu_controls[4].r);
            }
            let options = layout_for_state(area, Settings::default(), None, MenuState::Options);
            assert_eq!(options[11].r, 0.);
            assert_eq!(options[3].r, 0.);
            assert_eq!(menu_controls[1].role, Dpad);
            assert!(menu_controls[1].r > 0.);
            assert_eq!(menu_controls[4].role, Key(0x2000));
            assert_eq!(menu_controls[4].label, "Confirm");
            assert!(menu_controls[4].r > 0.);
            assert_eq!(menu_controls[6].role, Key(0x4000));
            assert_eq!(menu_controls[6].label, "Cancel");
            assert!(menu_controls[6].r > 0.);
            for (i, c) in menu_controls.iter().enumerate() {
                if c.r == 0. {
                    continue;
                }
                assert!(area.shrink(c.r).contains(c.center));
                for (j, other) in menu_controls.iter().enumerate().skip(i + 1) {
                    if other.r == 0. {
                        continue;
                    }
                    assert!(c.center.distance(other.center) > c.r + other.r, "{i} overlaps {j}");
                }
            }
        }

        // The menu shortcuts send PSP keys without triggering a screen tap.
        o.set_menu(MenuState::Beacon);
        let menu_controls = layout_for_state(screen(), Settings::default(), None, MenuState::Beacon);
        for (dir, mask) in [
            (-Vec2::Y, 0x10_u32),
            (Vec2::X, 0x20),
            (Vec2::Y, 0x40),
            (-Vec2::X, 0x80),
        ] {
            let c = menu_controls[1];
            let pos = c.center + dir * c.r * 0.6;
            let events = [TouchPhase::Start, TouchPhase::End].map(|phase| egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: TouchId(9),
                phase,
                pos,
                force: None,
            });
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen()),
                    events: vec![events[0].clone()],
                    ..Default::default()
                },
                |ctx| {
                    o.frame(ctx, &shared, false, Settings::default(), None, false);
                },
            );
            assert_eq!(shared.ctrl_buttons.load(Relaxed), mask);
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen()),
                    events: vec![events[1].clone()],
                    ..Default::default()
                },
                |ctx| {
                    o.frame(ctx, &shared, false, Settings::default(), None, false);
                },
            );
        }
        for (slot, mask) in [(3, 0x1000), (4, 0x2000), (6, 0x4000)] {
            let pos = menu_controls[slot].center;
            let events = [TouchPhase::Start, TouchPhase::End].map(|phase| egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: TouchId(slot as u64),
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
            assert_eq!(shared.pending_tap_buttons.swap(0, Relaxed), mask);
        }
        o.set_menu(MenuState::Closed);

        let tap_pos = screen().center();
        let tap_events = [TouchPhase::Start, TouchPhase::End].map(|phase| egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: TouchId(1),
            phase,
            pos: tap_pos,
            force: None,
        });
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen()),
                events: tap_events.into(),
                ..Default::default()
            },
            |ctx| {
                o.frame(ctx, &shared, false, Settings::default(), None, false);
            },
        );
        // Non-navigation menus / dialogs tap confirms (Circle).
        assert_eq!(shared.pending_tap_buttons.swap(0, Relaxed), 0x2000);

        // Structured menus (Pause / Item Box / Supply Box) tap through navigation.
        let mut cues = psp_hle::mouse_menu::MenuCues::default();
        cues.rows = Some(psp_hle::mouse_menu::Rows {
            left: 100,
            top: 40,
            right: 260,
            step: 20,
            count: 5,
        });
        shared
            .mouse
            .lock()
            .unwrap()
            .navigation
            .advance(Some(psp_hle::mouse_menu::Menu::Start), cues, false, None);
        let outside = pos2(800., 270.);
        let out_events = [TouchPhase::Start, TouchPhase::End].map(|phase| egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: TouchId(2),
            phase,
            pos: outside,
            force: None,
        });
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen()),
                events: out_events.into(),
                ..Default::default()
            },
            |ctx| {
                o.frame(ctx, &shared, false, Settings::default(), None, false);
            },
        );
        // Tapping outside active menu rows sends Back (Cross).
        assert_eq!(
            shared
                .mouse
                .lock()
                .unwrap()
                .navigation
                .advance(Some(psp_hle::mouse_menu::Menu::Start), cues, false, None),
            0x4000
        );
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
                    egui::Shape::Mesh(m) => {
                        let bounds = m.calc_bounds();
                        let alpha = m
                            .vertices
                            .iter()
                            .map(|v| v.color.a())
                            .max()
                            .unwrap_or(0);
                        Some((bounds.width().round(), alpha))
                    }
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
                    if c.r == 0. {
                        continue;
                    }
                    assert!(area.shrink(c.r).contains(c.center));
                    for other in &controls[i + 1..] {
                        if other.r == 0. {
                            continue;
                        }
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
        let big = layout_for(
            screen(),
            Settings {
                size: 125,
                ..Default::default()
            },
            Some(Attack::PREVIEW),
        );
        let small = layout_for(
            screen(),
            Settings {
                size: 60,
                ..Default::default()
            },
            Some(Attack::PREVIEW),
        );
        let point = big[3].center + Vec2::X * big[3].r * 0.8;
        for (controls, expected) in [(small, Camera), (big, Action(3, PRIMARY))] {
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
    fn attack_button_placements_customize_independently_per_weapon() {
        let mut settings = Settings::default();
        settings.placement_mut(Some(Weapon::GreatSword), 3).center = Some([0.75, 0.45]);
        settings.placement_mut(Some(Weapon::GreatSword), 3).size = 135;
        let gs = layout_for(
            screen(),
            settings,
            Some(Attack {
                weapon: Weapon::GreatSword,
                drawn: true,
            }),
        );
        let bow = layout_for(
            screen(),
            settings,
            Some(Attack {
                weapon: Weapon::Bow,
                drawn: true,
            }),
        );
        assert!(gs[3].center.distance(egui::pos2(960. * 0.75, 540. * 0.45)) < 0.1);
        assert_ne!(gs[3].center, bow[3].center);
        assert!(gs[3].r > bow[3].r);

        let restored: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(restored, settings);

        settings.reset_weapon(Weapon::GreatSword);
        let gs_reset = layout_for(
            screen(),
            settings,
            Some(Attack {
                weapon: Weapon::GreatSword,
                drawn: true,
            }),
        );
        assert_eq!(gs_reset[3].center, bow[3].center);
    }

    #[test]
    fn stick_guard_attack_and_camera_have_independent_fingers() {
        let mut overlay = Overlay::default();
        let controls = layout_for(screen(), Settings::default(), Some(Attack::PREVIEW));
        let point = |role| controls.iter().find(|c| c.role == role).unwrap().center;
        for (id, position) in [
            (1, point(Stick)),
            (2, point(Action(8, R))),
            (3, point(Action(3, PRIMARY))),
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
            point(Action(3, PRIMARY)),
            0.,
        );
        assert_eq!(overlay.state(&controls), (0x200, Vec2::X));
        overlay.event(&controls, TouchId(1), TouchPhase::Cancel, point(Stick), 0.);
        assert_eq!(overlay.state(&controls), (0x200, Vec2::ZERO));
    }
    #[test]
    fn touch_actions_cover_menu_and_quest_controls_in_landscape() {
        for ratio in [1.33, 1.77, 2.22] {
            let r = Rect::from_min_size(Pos2::ZERO, egui::vec2(540. * ratio, 540.));
            let controls = layout(r, Settings::default());
            assert_eq!(controls[1].r, 0.);
            assert_eq!(controls[2].r, 0.);
            assert_eq!(controls[10].r, 0.);
            assert!(controls[11].r > 0.);
            assert_eq!(controls[11].label, "Option");
            let mut keys = 0;
            for c in controls {
                if c.r == 0. {
                    continue;
                }
                assert!(r.shrink(c.r).contains(c.center));
                let mut o = Overlay::default();
                o.event(&controls, TouchId(2), TouchPhase::Start, c.center, 0.);
                if let Key(mask) = c.role {
                    keys |= mask;
                    assert_eq!(o.state(&controls).0, mask);
                }
            }
            assert_eq!(keys, 8);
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
            .find(|c| c.role == Key(8))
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
        assert_eq!(shared.pending_tap_buttons.load(Relaxed), 8);
        assert_eq!(shared.ctrl_buttons.load(Relaxed), 0);
        let _ = ctx.run(Default::default(), |ctx| {
            o.frame(ctx, &shared, true, Settings::default(), None, false);
        });
        assert_eq!(shared.pending_tap_buttons.load(Relaxed), 0);
        assert_eq!(shared.ctrl_lx.load(Relaxed), 128);
        assert_eq!(shared.ctrl_ly.load(Relaxed), 128);
    }
}
