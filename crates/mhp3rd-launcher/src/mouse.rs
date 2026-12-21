use crate::config::LauncherConfig;
use eframe::egui::{self, CursorGrab, Vec2, ViewportCommand};
use std::sync::Mutex;

#[derive(Default)]
pub(super) struct MouseInput {
    pub(super) navigation: crate::navigation::Navigation,
    resume: bool,
    escape_pending: u8,
    allowed: bool,
    captured: bool,
    delta: Vec2,
    held: bool,
    tap_frames: u8,
}

impl MouseInput {
    #[cfg(any(test, target_os = "android"))]
    pub(super) fn swipe(&mut self, delta: Vec2, active: bool) {
        self.captured = active;
        if active && self.allowed { self.delta += delta; } else { self.delta = Vec2::ZERO; }
    }

    pub(super) fn captured(&self) -> bool {
        self.captured
    }

    fn poll(&mut self, enabled: bool, pressed: bool, down: bool, motion: Vec2) {
        if !enabled {
            *self = Self {
                allowed: self.allowed,
                ..Default::default()
            };
        } else if self.allowed {
            if !self.captured {
                // The click that grabs the pointer cannot draw the weapon.
                self.captured = pressed;
                return;
            }
            self.delta += motion;
            if pressed {
                self.tap_frames = 3;
            }
            self.held = down && (self.held || pressed);
        }
    }

    pub(super) fn frame(&mut self, allowed: bool) -> (Option<[f32; 2]>, u32) {
        self.escape_pending = self.escape_pending.saturating_sub(1);
        self.allowed = allowed;
        if !allowed || !self.captured {
            self.delta = Vec2::ZERO;
            self.held = false;
            self.tap_frames = 0;
            return (None, 0);
        }
        let attack = self.held || self.tap_frames > 0;
        self.tap_frames = self.tap_frames.saturating_sub(1);
        let delta = std::mem::take(&mut self.delta);
        (Some([delta.x, delta.y]), if attack { 0x1000 } else { 0 })
    }
}

pub(crate) fn guest_point(rect: egui::Rect, pos: egui::Pos2) -> Option<[i32; 2]> {
    if !rect.is_positive() || !rect.contains(pos) {
        return None;
    }
    let uv = (pos - rect.min) / rect.size();
    Some([(uv.x * 480.) as i32, (uv.y * 272.) as i32])
}

pub(super) fn viewport(
    ctx: &egui::Context,
    config: &LauncherConfig,
    mouse: &Mutex<MouseInput>,
    blocked: bool,
    rect: egui::Rect,
) {
    let (enabled, escape, pressed, down, mut motion, point, moved, click, double, back) = ctx
        .input(|i| {
            let p = &i.pointer;
            (
                config.mouse_camera && !blocked && i.focused,
                i.key_pressed(egui::Key::Escape),
                p.primary_pressed(),
                p.primary_down(),
                p.motion().unwrap_or_default(),
                p.interact_pos().and_then(|pos| guest_point(rect, pos)),
                p.delta() != Vec2::ZERO,
                p.primary_clicked(),
                p.button_double_clicked(egui::PointerButton::Primary),
                p.secondary_clicked(),
            )
        });
    motion *= config.mouse_sensitivity.clamp(0.01, 0.5);
    if config.controls.invert_camera_y {
        motion.y = -motion.y;
    }
    let (changed, captured) = {
        let mut state = mouse.lock().unwrap();
        let before = state.captured;
        if !enabled {
            state.poll(false, false, false, Vec2::ZERO);
        } else if state.navigation.menu.is_some() || !state.allowed {
            state.resume |= before || state.escape_pending > 0;
            state.escape_pending = 0;
            state.captured = false;
            if escape {
                state.navigation.cancel();
            } else if !before {
                state
                    .navigation
                    .pointer(point, moved, click, double, back && point.is_some());
            }
        } else if escape {
            state.poll(false, false, false, Vec2::ZERO);
            if before {
                state.escape_pending = 15;
            }
        } else if state.resume && state.allowed {
            state.resume = false;
            state.captured = true;
        } else {
            state.poll(true, pressed && point.is_some(), down, motion);
        }
        (before != state.captured, state.captured)
    };
    if changed {
        ctx.send_viewport_cmd(ViewportCommand::CursorGrab(if captured {
            CursorGrab::Confined
        } else {
            CursorGrab::None
        }));
        ctx.send_viewport_cmd(ViewportCommand::CursorVisible(!captured));
    }
    ctx.set_cursor_icon(if captured {
        egui::CursorIcon::None
    } else {
        egui::CursorIcon::Default
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_tracks_scaled_game_rect_and_excludes_letterboxing() {
        let rect = egui::Rect::from_min_size(egui::pos2(100., 30.), Vec2::new(960., 544.));
        assert_eq!(guest_point(rect, egui::pos2(612., 120.)), Some([256, 45]));
        assert_eq!(guest_point(rect, egui::pos2(80., 120.)), None);
    }

    #[test]
    fn capture_click_is_ignored_and_motion_consumed_once() {
        let mut m = MouseInput::default();
        m.frame(true);
        m.poll(true, true, true, Vec2::splat(42.));
        m.poll(true, false, true, Vec2::splat(2.));
        m.poll(true, false, false, Vec2::splat(1.));
        assert_eq!(m.frame(true), (Some([3., 3.]), 0));
        assert_eq!(m.frame(true), (Some([0., 0.]), 0));
        m.poll(true, true, false, Vec2::ZERO);
        for _ in 0..3 {
            assert_eq!(m.frame(true).1, 0x1000);
        }
        assert_eq!(m.frame(true).1, 0);
    }

    #[test]
    fn menus_and_focus_loss_cancel_held_attack() {
        let mut m = MouseInput::default();
        m.poll(true, true, true, Vec2::ZERO);
        assert_eq!(m.frame(true), (None, 0));
        m.poll(true, true, false, Vec2::ZERO);
        m.poll(true, true, true, Vec2::ZERO);
        for _ in 0..5 {
            assert_eq!(m.frame(true).1, 0x1000);
        }
        assert_eq!(m.frame(false), (None, 0));
        assert_eq!(m.frame(true).1, 0);
        m.poll(true, true, true, Vec2::ZERO);
        m.poll(false, false, true, Vec2::ZERO);
        assert_eq!(m.frame(true), (None, 0));
    }

    #[test]
    fn interaction_releases_the_pointer_and_returns_to_camera() {
        let ctx = egui::Context::default();
        let mouse = Mutex::new(MouseInput::default());
        let config = LauncherConfig::default();
        let draw = || {
            ctx.run(egui::RawInput::default(), |ctx| {
                viewport(
                    ctx,
                    &config,
                    &mouse,
                    false,
                    egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(480., 272.)),
                );
            })
        };
        {
            let mut state = mouse.lock().unwrap();
            state.captured = true;
            state.navigation.menu = Some(psp_hle::mouse_menu::Menu::Interaction);
            state.frame(false);
        }
        let out = draw();
        assert_eq!(out.platform_output.cursor_icon, egui::CursorIcon::Default);
        let cmds = &out.viewport_output[&egui::ViewportId::ROOT].commands;
        assert!(cmds
            .iter()
            .any(|cmd| matches!(cmd, ViewportCommand::CursorVisible(true))));
        assert!(cmds
            .iter()
            .any(|cmd| matches!(cmd, ViewportCommand::CursorGrab(CursorGrab::None))));
        {
            let mut state = mouse.lock().unwrap();
            state.navigation.menu = None;
            state.frame(true);
        }
        assert_eq!(draw().platform_output.cursor_icon, egui::CursorIcon::None);
    }
}
