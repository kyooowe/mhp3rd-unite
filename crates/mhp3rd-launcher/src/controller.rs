use crate::{config::LauncherConfig, weapon_hud};
use eframe::egui;
use gilrs::{
    Axis,
    Button::{self, *},
    Gilrs,
};
use serde::{Deserialize, Serialize};

const ACTIONS: [(&str, u32, Button); 12] = [
    ("Cross", 0x4000, South),
    ("Circle", 0x2000, East),
    ("Square", 0x8000, West),
    ("Triangle", 0x1000, North),
    ("L", 0x100, LeftTrigger),
    ("R", 0x200, RightTrigger),
    ("Start", 8, Start),
    ("Select", 1, Select),
    ("D-pad up", 16, DPadUp),
    ("D-pad right", 32, DPadRight),
    ("D-pad down", 64, DPadDown),
    ("D-pad left", 128, DPadLeft),
];

// Xbox, PlayStation and Nintendo labels in physical button order.
const CHOICES: [(Button, [&str; 3]); 16] = [
    (South, ["A", "Cross", "B"]),
    (East, ["B", "Circle", "A"]),
    (West, ["X", "Square", "Y"]),
    (North, ["Y", "Triangle", "X"]),
    (LeftTrigger, ["LB", "L1", "L"]),
    (RightTrigger, ["RB", "R1", "R"]),
    (LeftTrigger2, ["LT", "L2", "ZL"]),
    (RightTrigger2, ["RT", "R2", "ZR"]),
    (LeftThumb, ["LS", "L3", "LS"]),
    (RightThumb, ["RS", "R3", "RS"]),
    (Start, ["Menu", "Options", "+"]),
    (Select, ["View", "Share", "-"]),
    (DPadUp, ["Up"; 3]),
    (DPadRight, ["Right"; 3]),
    (DPadDown, ["Down"; 3]),
    (DPadLeft, ["Left"; 3]),
];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    speed: f32,
    movement_deadzone: f32,
    camera_deadzone: f32,
    buttons: [Button; 12],
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            speed: 180.,
            movement_deadzone: 0.15,
            camera_deadzone: 0.15,
            buttons: ACTIONS.map(|a| a.2),
        }
    }
}

fn names(b: Button) -> [&'static str; 3] {
    CHOICES
        .iter()
        .find(|c| c.0 == b)
        .map(|c| c.1)
        .unwrap_or(["?"; 3])
}
impl Settings {
    fn bind(&mut self, i: usize, b: Button) {
        if let Some(j) = self.buttons.iter().position(|&old| old == b) {
            self.buttons.swap(i, j);
        } else {
            self.buttons[i] = b;
        }
    }

    fn mask(&self, pressed: impl Fn(Button) -> bool) -> u32 {
        ACTIONS
            .iter()
            .zip(self.buttons)
            .filter(|(_, b)| pressed(*b))
            .fold(0, |mask, (a, _)| mask | a.1)
    }

    pub fn target_cycle_available(&self) -> bool {
        !self.buttons.contains(&RightThumb)
    }

    pub fn prompt(&self, action: u32, family: u8) -> (&'static str, u32) {
        let physical = if action == weapon_hud::CYCLE_TARGET {
            RightThumb
        } else if let Some(i) = ACTIONS.iter().position(|a| a.1 == action) {
            self.buttons[i]
        } else {
            return ("?", 0);
        };
        let labels = names(physical);
        let label = match family {
            weapon_hud::PLAYSTATION => labels[1],
            weapon_hud::NINTENDO => labels[2],
            _ => labels[0],
        };
        let symbol = ACTIONS.iter().find(|a| a.2 == physical).map_or(0, |a| a.1);
        (label, symbol)
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        egui::Grid::new("stick_controls")
            .num_columns(2)
            .spacing([24., 10.])
            .show(ui, |ui| {
                for (label, value, range) in [
                    ("Camera speed (degrees/sec)", &mut self.speed, 30.0..=360.0),
                    (
                        "Left stick dead zone",
                        &mut self.movement_deadzone,
                        0.0..=0.5,
                    ),
                    (
                        "Right stick dead zone",
                        &mut self.camera_deadzone,
                        0.0..=0.5,
                    ),
                ] {
                    ui.label(label);
                    let decimals = if *range.end() > 1. { 0 } else { 2 };
                    changed |= ui
                        .add(egui::Slider::new(value, range).fixed_decimals(decimals))
                        .changed();
                    ui.end_row();
                }
            });
        ui.add_space(8.);
        ui.label("Buttons are shown in Xbox / PlayStation / Nintendo order. Choosing an assigned button swaps the two bindings.");
        egui::Grid::new("pad_bindings")
            .num_columns(2)
            .spacing([24., 6.])
            .show(ui, |ui| {
                for (i, (action, _, _)) in ACTIONS.iter().enumerate() {
                    ui.label(*action);
                    let label = |b| {
                        if b == DPadUp || b == DPadDown || b == DPadLeft || b == DPadRight {
                            format!("D-pad {}", names(b)[0])
                        } else {
                            names(b).join(" / ")
                        }
                    };
                    egui::ComboBox::from_id_salt(("pad", i))
                        .width(195.)
                        .selected_text(label(self.buttons[i]))
                        .show_ui(ui, |ui| {
                            for (b, _) in CHOICES {
                                if ui
                                    .selectable_label(self.buttons[i] == b, label(b))
                                    .clicked()
                                {
                                    self.bind(i, b);
                                    changed = true;
                                }
                            }
                        });
                    ui.end_row();
                }
            });
        if ui.button("Reset controller settings").clicked() {
            *self = Self::default();
            changed = true;
        }
        changed
    }
}

// Remap the whole remaining radius to 0..1, preserving diagonal direction.
fn stick(x: f32, y: f32, dead: f32) -> [f32; 2] {
    let radius = x.hypot(y);
    let dead = dead.clamp(0., 0.5);
    if !radius.is_finite() || radius <= dead || !dead.is_finite() {
        return [0.; 2];
    }
    let scale = (radius.min(1.) - dead) / ((1. - dead) * radius);
    [x * scale, y * scale]
}

pub fn init() -> Option<Gilrs> {
    // Apply the launcher dead zones once, retaining gilrs' D-pad conversion.
    gilrs::GilrsBuilder::new()
        .with_default_filters(false)
        .set_update_state(false)
        .build()
        .ok()
}

#[derive(Default)]
pub struct State {
    pub buttons: u32,
    pub taps: u32,
    pub cycle_target: bool,
    pub movement: [f32; 2],
    pub velocity: Option<[f32; 2]>,
    pub family: Option<u8>,
}

pub fn poll(g: &mut Gilrs, config: &LauncherConfig, focused: bool) -> Option<State> {
    let settings = &config.controller;
    let mut used = false;
    let mut taps = 0;
    let mut cycle_target = false;
    while let Some(raw) = g.next_event() {
        let Some(event) = gilrs::ev::filter::axis_dpad_to_button(Some(raw), g) else {
            continue;
        };
        g.update(&event);
        if !focused || g.gamepads().next().map(|(id, _)| id) != Some(event.id) {
            continue;
        }
        match event.event {
            gilrs::EventType::ButtonPressed(b, _) => {
                taps |= settings.mask(|v| v == b);
                cycle_target |= b == RightThumb && settings.target_cycle_available();
                used = true;
            }
            gilrs::EventType::AxisChanged(axis, v, _) => {
                let dead = match axis {
                    Axis::LeftStickX | Axis::LeftStickY => settings.movement_deadzone,
                    _ => settings.camera_deadzone,
                };
                used |= v.abs() > dead.max(0.1);
            }
            _ => {}
        }
    }
    if !focused {
        return None;
    }
    let (_, pad) = g.gamepads().next()?;
    let movement = stick(
        pad.value(Axis::LeftStickX),
        -pad.value(Axis::LeftStickY),
        settings.movement_deadzone,
    );
    let velocity = look_speed(
        config,
        pad.value(Axis::RightStickX),
        pad.value(Axis::RightStickY),
    );
    Some(State {
        buttons: settings.mask(|b| pad.is_pressed(b)),
        taps,
        cycle_target,
        movement,
        velocity,
        family: used.then(|| match pad.vendor_id() {
            Some(0x054c) => weapon_hud::PLAYSTATION,
            Some(0x057e) => weapon_hud::NINTENDO,
            _ => weapon_hud::XBOX,
        }),
    })
}

fn look_speed(config: &LauncherConfig, horizontal: f32, vertical: f32) -> Option<[f32; 2]> {
    if !config.right_stick_camera {
        return None;
    }
    let settings = &config.controller;
    let [x, y] = stick(horizontal, -vertical, settings.camera_deadzone);
    let speed = settings.speed.clamp(30., 360.);
    let pitch = if config.controls.invert_camera_y {
        -0.65
    } else {
        0.65
    };
    Some([x * speed, y * speed * pitch])
}

pub fn camera(
    mouse: Option<[f32; 2]>,
    velocity: Option<[f32; 2]>,
    playing: bool,
    seconds: f32,
) -> Option<[f32; 2]> {
    if !playing {
        return None;
    }
    let Some([x, y]) = velocity else { return mouse };
    let [dx, dy] = mouse.unwrap_or_default();
    let dt = seconds.min(0.05);
    Some([dx + x * dt, dy + y * dt])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn radial_response_is_continuous_and_diagonals_are_limited() {
        assert_eq!(stick(0.09, 0.09, 0.15), [0.; 2]);
        assert_eq!(stick(0., 0., 0.), [0.; 2]);
        assert!(stick(0.151, 0., 0.15)[0] < 0.002);
        assert!((stick(0.6, 0., 0.2)[0] - 0.5).abs() < 0.0001);
        let [x, y] = stick(1., -1., 0.15);
        assert_eq!(x, -y);
        assert!((x.hypot(y) - 1.).abs() < 0.0001);
    }

    #[test]
    fn stick_turn_is_proportional_and_independent_of_poll_rate() {
        let mut config = LauncherConfig::default();
        config.controller.speed = 200.;
        config.controller.camera_deadzone = 0.2;
        for fps in [30, 60, 120] {
            let mut yaw = 0.;
            for _ in 0..fps {
                let velocity = look_speed(&config, 0.6, 0.);
                yaw += camera(None, velocity, true, 1. / fps as f32).unwrap()[0];
            }
            assert!((yaw - 100.).abs() < 0.001);
        }
        assert_eq!(look_speed(&config, 0., 1.), Some([0., -130.]));
        config.controls.invert_camera_y = true;
        assert_eq!(look_speed(&config, 0., 1.), Some([0., 130.]));
        config.right_stick_camera = false;
        assert_eq!(look_speed(&config, 1., 1.), None);
    }

    #[test]
    fn menus_block_stick_and_mouse_and_stalls_do_not_cause_large_jumps() {
        let mouse = Some([2., -1.]);
        let pad = Some([100., 0.]);
        assert_eq!(camera(mouse, pad, false, 0.01), None);
        assert_eq!(camera(mouse, None, true, 0.01), mouse);
        assert_eq!(camera(mouse, pad, true, 0.01), Some([3., -1.]));
        assert_eq!(camera(None, pad, true, 3.), Some([5., 0.]));
        assert_eq!(camera(None, None, true, 0.01), None);
    }

    #[test]
    fn remap_swaps_conflicts_and_updates_prompts_after_reload() {
        let mut cfg: LauncherConfig = toml::from_str("right_stick_camera = true").unwrap();
        for (i, (_, mask, b)) in ACTIONS.iter().enumerate() {
            assert_eq!(cfg.controller.mask(|v| v == *b), *mask);
            assert_eq!(cfg.controller.buttons[i], *b);
        }
        cfg.controller.bind(3, South);
        cfg.controller.bind(5, RightTrigger2);
        cfg.controller.speed = 235.;
        let saved = toml::to_string_pretty(&cfg).unwrap();
        let restored: LauncherConfig = toml::from_str(&saved).unwrap();
        let pad = restored.controller;
        assert_eq!(pad.speed, 235.);
        assert_eq!(pad.mask(|v| v == North), 0x4000);
        assert_eq!(pad.mask(|v| v == South || v == RightTrigger2), 0x1200);
        assert_eq!(pad.prompt(0x1000, weapon_hud::XBOX), ("A", 0x4000));
        assert_eq!(
            pad.prompt(0x1000, weapon_hud::PLAYSTATION),
            ("Cross", 0x4000)
        );
        assert_eq!(pad.prompt(0x200, weapon_hud::NINTENDO), ("ZR", 0));
    }
}
