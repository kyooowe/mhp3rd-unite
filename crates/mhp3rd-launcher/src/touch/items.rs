//! Android item dragging, direct selection and tap-to-use.
use eframe::egui::{pos2, vec2, Pos2, Rect, TouchId, TouchPhase};
use psp_hle::{ge::item_preview::point, memory::PspMemory, weapon};

// These tags travel through the touch mailbox, never into the PSP button mask.
pub const NEXT: u32 = 1 << 16;
pub const PREVIOUS: u32 = 1 << 17;
pub const USE: u32 = 1 << 18;
pub const MASK: u32 = NEXT | PREVIOUS | USE;

#[derive(Default)]
pub struct Gestures {
    pub visible: bool,
    pub drag: f32,
    pitch: f32,
    moved: bool,
    area: Option<Rect>,
    center: Option<Rect>,
    finger: Option<(TouchId, Pos2, bool)>,
}

impl Gestures {
    pub fn layout(&mut self, screen: Rect, percent: u8) {
        let at = |x, y| {
            let (x, y) = point(x, y, percent, true);
            screen.min + screen.size() * vec2(x / 480., y / 272.)
        };
        self.pitch = (at(433., 228.).x - at(392., 228.).x).max(1.);
        let middle = at(392., 228.);
        let size = (at(416., 252.) - at(368., 204.)).max(vec2(40., 40.));
        let center = Rect::from_center_size(middle, size);
        self.center = Some(center);
        self.area = Some(
            Rect::from_min_max(at(302., 202.), at(482., 272.))
                .union(center)
                .expand(3.)
                .intersect(screen),
        );
        if !self.visible {
            self.drag = 0.;
            self.finger = None;
        }
    }

    // None routes the finger to the regular controls. Some(0) consumes it
    // without sending a command. Commit the final direction on release.
    pub fn event(&mut self, id: TouchId, phase: TouchPhase, pos: Pos2) -> Option<u32> {
        let center = self.center?;
        if phase == TouchPhase::Start {
            if !self.visible || !self.area?.contains(pos) || self.finger.is_some() {
                return None;
            }
            self.drag = 0.;
            self.moved = false;
            self.finger = Some((id, pos, true));
            return Some(0);
        }
        let (owner, start, armed) = self.finger?;
        if owner != id {
            return None;
        }
        if matches!(phase, TouchPhase::End | TouchPhase::Cancel) {
            self.drag = 0.;
            self.finger = None;
        }
        if !self.visible || !armed || phase == TouchPhase::Cancel {
            return Some(0);
        }
        let d = pos - start;
        let threshold = (center.width() * 0.4).clamp(14., 32.);
        let horizontal = d.x.abs() > d.y.abs() * 1.3;
        if phase == TouchPhase::Move {
            self.moved |= d.length() >= threshold * 0.65;
            self.drag = if horizontal {
                (d.x / self.pitch).clamp(-1., 1.)
            } else {
                0.
            };
            if !horizontal && d.y.abs() >= threshold {
                self.finger = Some((owner, start, false));
            }
            return Some(0);
        }
        Some(if horizontal && d.x.abs() >= threshold {
            if d.x < 0. {
                NEXT
            } else {
                PREVIOUS
            }
        } else if !self.moved
            && center.contains(start)
            && center.contains(pos)
            && d.length() < threshold * 0.65
        {
            USE
        } else {
            0
        })
    }
}

#[derive(Default)]
pub struct Input {
    pub offset: f32,
    tick: u8,
    sheathing: bool,
}

impl Input {
    pub fn advance(&mut self, mem: &mut PspMemory, request: u32, buttons: u32, drag: f32) -> u32 {
        if buttons & 0xf309 != 0 {
            *self = Self::default();
            return 0;
        }
        if matches!(request, NEXT | PREVIOUS) {
            let direction = if request == NEXT { 1. } else { -1. };
            if psp_hle::ge::item_preview::select_neighbor(mem, request == PREVIOUS) {
                // Rebase on the newly selected icon, preserving finger travel.
                self.offset = (self.offset + direction).clamp(-0.85, 0.85);
            } else {
                self.offset = 0.;
            }
            self.tick = 0;
            self.sheathing = false;
            return 0;
        }
        self.offset = if drag != 0. {
            drag
        } else if self.offset.abs() < 0.025 {
            0.
        } else {
            self.offset * 0.65
        };
        if request != USE && self.tick == 0 {
            return 0;
        }
        let Some(actor) = weapon::hunter(mem) else {
            *self = Self::default();
            return 0;
        };
        self.step(
            request,
            mem.read_u32(actor + 0x27c) & 8 != 0,
            mem.read_u8(actor + 0x220) == 0,
        )
    }

    fn step(&mut self, request: u32, drawn: bool, idle: bool) -> u32 {
        if request == USE && self.tick == 0 {
            self.sheathing = drawn;
        } else if self.tick == 0 {
            return 0;
        }
        let tick = self.tick;
        self.tick += 1;
        if tick < 4 {
            return 0x8000;
        }
        if self.sheathing && tick < 150 {
            if !drawn && idle && tick >= 8 {
                self.sheathing = false;
                self.tick = 1;
                return 0x8000;
            }
        } else {
            self.tick = 0;
            self.sheathing = false;
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TouchPhase::*;

    #[test]
    fn swipe_only_once_and_tap_only_in_center() {
        let mut g = Gestures::default();
        g.visible = true;
        let id = TouchId(1);
        for scale in [50, 75, 100] {
            let screen = Rect::from_min_size(pos2(120., 10.), vec2(960., 544.));
            g.layout(screen, scale);
            let c = g.center.unwrap().center();
            assert_eq!(c.x, screen.center().x);
            for (dx, command) in [(-65., NEXT), (65., PREVIOUS)] {
                assert_eq!(g.event(id, Start, c), Some(0));
                assert_eq!(g.event(TouchId(2), Move, c), None);
                assert_eq!(g.event(id, Move, c + vec2(dx, 0.)), Some(0));
                assert_eq!(g.drag.signum(), dx.signum());
                assert_eq!(g.event(id, End, c + vec2(dx, 0.)), Some(command));
                assert_eq!(g.drag, 0.);
            }
            assert_eq!(g.event(id, Start, c), Some(0));
            assert_eq!(g.event(id, End, c), Some(USE));
            assert_eq!(g.event(id, Start, c), Some(0));
            assert_eq!(g.event(id, Cancel, c), Some(0));
            assert_eq!(g.event(id, Start, c), Some(0));
            assert_eq!(g.event(id, Move, c - vec2(0., 60.)), Some(0));
            assert_eq!(g.event(id, End, c), Some(0));
            let side = c + vec2(1.48 * scale as f32, 0.);
            assert_eq!(g.event(id, Start, side), Some(0));
            assert_eq!(g.event(id, End, side), Some(0));
            assert_eq!(g.event(id, Start, screen.center()), None);
        }
        g.visible = false;
        assert_eq!(g.event(id, Start, g.center.unwrap().center()), None);
    }

    #[test]
    fn reversing_direction_or_cancelling_does_not_open_selector() {
        let mut g = Gestures::default();
        g.visible = true;
        g.layout(Rect::from_min_size(Pos2::ZERO, vec2(960., 544.)), 75);
        let c = g.center.unwrap().center();
        let id = TouchId(2);
        g.event(id, Start, c);
        assert_eq!(g.event(id, Move, c - vec2(32., 0.)), Some(0));
        assert!(g.drag < 0.);
        assert_eq!(g.event(id, Move, c + vec2(32., 0.)), Some(0));
        assert!(g.drag > 0.);
        assert_eq!(g.event(id, End, c), Some(0));
        assert_eq!(g.drag, 0.);
    }

    #[test]
    fn drawn_tap_waits_for_sheathe_then_releases_square() {
        let mut input = Input::default();
        for i in 0..90 {
            let mask = input.step(if i == 0 { USE } else { 0 }, i < 4, i >= 52);
            assert_eq!(
                mask,
                if i < 4 || (52..56).contains(&i) {
                    0x8000
                } else {
                    0
                }
            );
        }
    }
}
