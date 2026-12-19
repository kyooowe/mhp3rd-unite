//! Landscape touch controls. Positions are measured in screen heights from
//! the nearest edge, so wider phones leave more room to swipe in the middle.
use crate::{weapon_hud, RuntimeShared};
use eframe::egui::{self, pos2, Color32, Pos2, Rect, Stroke, TouchId, TouchPhase, Vec2};
use std::sync::atomic::Ordering::Relaxed;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Role {
    Stick,
    Dpad,
    Key(u32),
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
fn layout(area: Rect) -> [Control; 14] {
    let h = area.height().min(area.width() / 1.65);
    let at = |x: f32, y: f32, r: f32, role, label| Control {
        role,
        label,
        r: r * h,
        center: pos2(
            if x < 0. {
                area.right() + x * h
            } else {
                area.left() + x * h
            },
            area.top() + area.height() * y,
        ),
    };
    [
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
    ]
}
#[derive(Clone, Copy)]
struct Finger {
    id: TouchId,
    role: Role,
    pos: Pos2,
}
#[derive(Default)]
pub struct Overlay {
    fingers: Vec<Finger>,
    drag: Vec2,
    taps: u32,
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
                    .find(|c| c.center.distance(pos) <= c.r * 1.15)
                    .map_or(Camera, |c| c.role);
                if role == Exit {
                    if self.exit_until.is_some_and(|t| t > now) {
                        return true;
                    }
                    self.exit_until = Some(now + 2.);
                    return false;
                }
                if let Key(mask) = role {
                    self.taps |= mask;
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
            let Some(c) = controls.iter().find(|c| c.role == f.role) else {
                continue;
            };
            let delta = (f.pos - c.center) / c.r;
            match f.role {
                Key(mask) if delta.length() <= 1.45 => buttons |= mask,
                Stick => {
                    movement = delta.normalized() * ((delta.length() - 0.1) / 0.75).clamp(0., 1.)
                }
                Dpad => buttons |= directions(delta),
                _ => {}
            }
        }
        (buttons, movement)
    }

    pub fn frame(&mut self, ctx: &egui::Context, shared: &RuntimeShared, blocked: bool) -> bool {
        let area = ctx.screen_rect();
        let controls = layout(area);
        let mut exit = false;
        let active = ctx.input(|i| {
            if blocked || !i.focused {
                *self = Self::default();
                return false;
            }
            if self.exit_until.is_some_and(|t| t <= i.time) {
                self.exit_until = None;
            }
            for event in &i.events {
                if let egui::Event::Touch { id, phase, pos, .. } = event {
                    exit |= self.event(&controls, *id, *phase, *pos, i.time);
                }
            }
            true
        });
        let (buttons, movement) = self.state(&controls);
        shared.ctrl_buttons.store(buttons, Relaxed);
        shared
            .ctrl_lx
            .store((128. + 127. * movement.x).round() as u8, Relaxed);
        shared
            .ctrl_ly
            .store((128. + 127. * movement.y).round() as u8, Relaxed);
        if active {
            shared
                .pending_tap_buttons
                .fetch_or(std::mem::take(&mut self.taps), Relaxed);
        } else {
            shared.pending_tap_buttons.store(0, Relaxed);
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
        let white = Color32::from_white_alpha(210);
        let line = Stroke::new((area.height() * 0.003).max(1.), white);
        for c in controls {
            let held = self.fingers.iter().any(|f| f.role == c.role);
            let fill = if held {
                Color32::from_rgba_unmultiplied(190, 145, 65, 146)
            } else {
                Color32::from_black_alpha(80)
            };
            p.circle(c.center, c.r, fill, line);
            match c.role {
                Stick => {
                    p.circle_filled(
                        c.center + movement * c.r * 0.70,
                        c.r * 0.43,
                        Color32::from_white_alpha(155),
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
        exit
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn screen() -> Rect {
        Rect::from_min_size(Pos2::ZERO, egui::vec2(960., 540.))
    }
    #[test]
    fn stick_guard_attack_and_camera_have_independent_fingers() {
        let mut overlay = Overlay::default();
        let controls = layout(screen());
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
            let controls = layout(r);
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
        let pos = layout(screen())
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
                o.frame(ctx, &shared, false);
            },
        );
        assert_eq!(shared.pending_tap_buttons.load(Relaxed), 0x3000);
        assert_eq!(shared.ctrl_buttons.load(Relaxed), 0);
        let _ = ctx.run(Default::default(), |ctx| {
            o.frame(ctx, &shared, true);
        });
        assert_eq!(shared.pending_tap_buttons.load(Relaxed), 0);
        assert_eq!(shared.ctrl_lx.load(Relaxed), 128);
        assert_eq!(shared.ctrl_ly.load(Relaxed), 128);
    }
}
