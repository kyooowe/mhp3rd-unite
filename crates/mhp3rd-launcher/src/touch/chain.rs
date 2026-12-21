use psp_hle::{
    memory::PspMemory,
    weapon::{self, Weapon},
};

// Publish the origin together with the 16-bit PSP buttons. A competing
// action wins over a buffered attack even if both arrive between game ticks.
pub const CANCEL: u32 = 1 << 31;
pub const ATTACK: u32 = 1 << 30;

pub fn decode(taps: u32) -> u32 {
    if taps & CANCEL != 0 {
        CANCEL
    } else if taps & ATTACK != 0 {
        taps & 0xffff
    } else {
        0
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Window {
    actor: u32,
    table: u32,
    weapon: Weapon,
    open: bool,
}

fn window(mem: &PspMemory, mask: u32) -> Option<Window> {
    let combat = weapon::sample(mem, 0, false)?;
    let open = crate::weapon_hud::chain_window(combat, mask)?;
    let actor = weapon::hunter(mem)?;
    Some(Window {
        actor,
        table: mem.read_u32(actor + 0x14a8),
        weapon: combat.weapon,
        open,
    })
}

// The original three-step tap always goes through. Only retry a released,
// early tap once, in the same motion, when the game's command window opens.
#[derive(Default)]
pub struct Chain {
    waiting: Option<(Window, u32, u8, u8)>,
    pulse: u32,
    remaining: u8,
}

impl Chain {
    pub fn advance(&mut self, mem: &PspMemory, press: u32, buttons: u32) -> u32 {
        self.step(press, buttons, |mask| window(mem, mask))
    }

    fn step(&mut self, press: u32, buttons: u32, read: impl FnOnce(u32) -> Option<Window>) -> u32 {
        if press != 0 || buttons & !0x3000 != 0 {
            *self = Self::default();
            if press != 0 && press != CANCEL && buttons == press {
                if let Some(w) = read(press).filter(|w| !w.open) {
                    self.waiting = Some((w, press, 10, 0));
                }
            }
            return 0;
        }
        if let Some((w, mask, left, released)) = self.waiting.take() {
            let Some(now) = read(mask) else { return 0 };
            if w.actor != now.actor
                || w.table != now.table
                || w.weapon != now.weapon
                || (buttons != 0 && buttons != mask)
            {
                return 0;
            }
            if now.open {
                if buttons == 0 && released >= 2 {
                    self.pulse = mask;
                    self.remaining = 3;
                }
            } else if left > 1 {
                self.waiting = Some((
                    w,
                    mask,
                    left - 1,
                    if buttons == 0 { released + 1 } else { 0 },
                ));
            }
        }
        if self.remaining > 0 {
            self.remaining -= 1;
            self.pulse
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SLASH: u32 = 0x1000;
    const CLOSED: Window = Window {
        actor: 1,
        table: 2,
        weapon: Weapon::SwordShield,
        open: false,
    };
    const OPEN: Window = Window {
        open: true,
        ..CLOSED
    };

    fn early() -> Chain {
        let mut c = Chain::default();
        assert_eq!(c.step(SLASH, SLASH, |_| Some(CLOSED)), 0);
        for buttons in [SLASH, SLASH, 0, 0] {
            assert_eq!(c.step(0, buttons, |_| Some(CLOSED)), 0);
        }
        c
    }

    #[test]
    fn released_tap_retries_once_at_first_open_step() {
        let mut c = early();
        for expected in [SLASH, SLASH, SLASH, 0, 0, 0] {
            assert_eq!(c.step(0, 0, |_| Some(OPEN)), expected);
        }
    }

    #[test]
    fn interrupted_or_expired_taps_never_fire() {
        for (press, buttons, window) in [
            (CANCEL, 0, Some(OPEN)),
            (0, 0x4000, Some(OPEN)),
            (0, 0x200, Some(OPEN)),
            (0, SLASH, Some(OPEN)),
            (0, 0, None),
            (0, 0, Some(Window { table: 3, ..OPEN })),
            (
                0,
                0,
                Some(Window {
                    weapon: Weapon::Lance,
                    ..OPEN
                }),
            ),
        ] {
            let mut c = early();
            assert_eq!(c.step(press, buttons, |_| window), 0);
            assert_eq!(c.step(0, 0, |_| Some(OPEN)), 0);
        }
        let mut c = early();
        for _ in 0..6 {
            assert_eq!(c.step(0, 0, |_| Some(CLOSED)), 0);
        }
        assert_eq!(c.step(0, 0, |_| Some(OPEN)), 0);
    }

    #[test]
    fn on_time_and_held_inputs_have_no_second_press() {
        for w in [OPEN, CLOSED] {
            let mut c = Chain::default();
            assert_eq!(c.step(SLASH, SLASH, |_| Some(w)), 0);
            for buttons in [SLASH, SLASH, SLASH, 0, 0, 0] {
                assert_eq!(c.step(0, buttons, |_| Some(OPEN)), 0);
            }
        }
    }

    #[test]
    fn only_dedicated_taps_are_tagged_and_tags_never_reach_the_game() {
        use crate::{KeyboardTaps, RuntimeShared};
        use std::sync::atomic::Ordering::Relaxed;
        let shared = RuntimeShared::new(false, 1, 0);
        for (tag, expected) in [(0, 0), (ATTACK, SLASH), (ATTACK | CANCEL, CANCEL)] {
            let mut taps = KeyboardTaps::default();
            shared.pending_tap_buttons.store(SLASH | tag, Relaxed);
            for step in 0..4 {
                assert_eq!(
                    taps.buttons_for_frame(&shared, false),
                    if step < 3 { SLASH } else { 0 }
                );
                assert_eq!(taps.chain_press, if step == 0 { expected } else { 0 });
            }
        }
    }
}
