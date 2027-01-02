const CIRCLE: u32 = 0x2000;

#[derive(Default)]
pub struct Gather {
    down: bool,
    armed: bool,
    cancelled: bool,
    phase: u8,
}

impl Gather {
    // One press/release cycle per 12 guest VBlanks. Presentation FPS and
    // interpolation never change the repeat rate.
    pub fn filter(&mut self, buttons: u32, enabled: bool, prompt: bool) -> u32 {
        if buttons & CIRCLE == 0 {
            *self = Self::default();
            return buttons;
        }
        if !self.down {
            self.down = true;
            self.armed = enabled && prompt;
        }
        if self.cancelled {
            return buttons & !CIRCLE;
        }
        if !self.armed {
            return buttons;
        }
        if !enabled || buttons != CIRCLE {
            self.cancelled = true;
            return buttons & !CIRCLE;
        }
        let press = self.phase < 4 && prompt;
        self.phase = (self.phase + 1) % 12;
        if press {
            buttons
        } else {
            buttons & !CIRCLE
        }
    }
}

use psp_hle::memory::PspMemory;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

const AVAILABLE: u8 = 1;
const REQUESTED: u8 = 2;

#[derive(Default)]
pub struct ReturnPrompt(AtomicU8);

impl ReturnPrompt {
    pub fn visible(&self) -> bool {
        self.0.load(Relaxed) == AVAILABLE
    }

    pub fn request(&self) {
        let _ = self
            .0
            .compare_exchange(AVAILABLE, REQUESTED, Relaxed, Relaxed);
    }

    // The patched ISO draws the tab and owns Select and the countdown.
    // Only the touchscreen needs a host-to-guest request.
    pub fn forward_touch(&self, m: &mut PspMemory, eligible: bool) {
        let status = crate::guild::STATUS;
        if !eligible || m.read_u8(status + 8) != 1 {
            self.0.store(0, Relaxed);
        } else if self.0.swap(AVAILABLE, Relaxed) == REQUESTED {
            m.write_u8(status + 9, 1);
            self.0.store(0, Relaxed);
        }
    }

    pub fn update(&self, m: &mut PspMemory, eligible: bool) -> bool {
        let Some(timer) = eligible.then(|| return_timer(m)).flatten() else {
            self.0.store(0, Relaxed);
            return false;
        };
        if self.0.swap(AVAILABLE, Relaxed) == REQUESTED {
            // Leave the last tick, transition, rewards and save to the game.
            m.write_u16(timer, 1);
            self.0.store(0, Relaxed);
            return true;
        }
        false
    }
}

// NPJB40001 quest manager. Phase 1 plays the victory sequence. Only
// phase 2 owns the free-roaming return countdown, before result.ovl.
fn return_timer(m: &PspMemory) -> Option<u32> {
    let manager = m.read_u32(0x09fb_e874);
    if !(0x0880_0000..=0x0bff_ffa0).contains(&manager)
        || manager & 3 != 0
        || m.read_u32(0x08a3_a634) != u32::from_le_bytes(*b"v005")
        || m.read_u32(0x0a05_e620) != u32::from_le_bytes(*b"game")
        || m.read_u32(0x0a1b_b020) == u32::from_le_bytes(*b"resu")
        || m.read_u32(manager + 0x10) != manager + 0x14
        || m.read_u32(manager + 0x34) != 3
        || m.read_u32(manager + 0x58) != 2
        || !(2..=1800).contains(&m.read_u32(manager + 0x5c))
    {
        return None;
    }
    Some(manager + 0x5c)
}

pub fn skip_rect(area: eframe::egui::Rect) -> eframe::egui::Rect {
    use eframe::egui::{vec2, Rect};
    let height = (area.height() * 0.085).clamp(38., 56.);
    Rect::from_center_size(
        area.center_top() + vec2(0., height * 0.95),
        vec2(height * 3.6, height),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skip_requires_a_fresh_request_during_the_return_window() {
        let mut m = PspMemory::default();
        let prompt = ReturnPrompt::default();
        let base = 0x09fb_2ca0;
        m.write_u32(0x09fb_e874, base);
        m.write_bytes(0x08a3_a634, b"v005");
        m.write_bytes(0x0a05_e620, b"game_task.ovl");
        m.write_u32(base + 0x10, base + 0x14);
        m.write_u32(base + 0x34, 3);
        m.write_u32(base + 0x58, 1);
        m.write_u32(base + 0x5c, 120);
        prompt.update(&mut m, true);
        assert!(!prompt.visible());
        prompt.request();
        m.write_u32(base + 0x58, 2);
        assert!(!prompt.update(&mut m, true));
        assert!(prompt.visible());
        prompt.request();
        assert!(!prompt.update(&mut m, false));
        assert_eq!(m.read_u32(base + 0x5c), 120);
        prompt.update(&mut m, true);
        prompt.request();
        assert!(prompt.update(&mut m, true));
        assert_eq!(m.read_u32(base + 0x5c), 1);
        assert!(!prompt.visible());
        assert_eq!(m.read_u32(base + 0x34), 3);
    }
    #[test]
    fn gathering_waits_for_prompt_and_stops_on_release() {
        let mut g = Gather::default();
        for tick in 0..36 {
            let prompt = !(5..22).contains(&tick);
            let actual = g.filter(CIRCLE, true, prompt);
            assert_eq!(actual != 0, prompt && tick % 12 < 4);
        }
        assert_eq!(g.filter(0, true, true), 0);
        assert_eq!(g.filter(CIRCLE, true, true), CIRCLE);
        assert_eq!(g.filter(CIRCLE, false, false), 0);
    }
    #[test]
    fn ordinary_circle_and_weapon_combos_are_unchanged() {
        for mask in [CIRCLE, 0x3000, 0x2100] {
            let mut g = Gather::default();
            for _ in 0..30 {
                assert_eq!(g.filter(mask, false, false), mask);
            }
        }
    }
}
