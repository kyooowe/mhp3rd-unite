use psp_hle::weapon::Weapon;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Timing {
    Extend,
    GuardFirst,
}

pub fn timing(weapon: Weapon, mask: u32) -> Option<Timing> {
    use Weapon::*;
    match (weapon, mask) {
        (SwordShield, 0x1200 | 0x2200) | (GreatSword, 0x1200) | (Lance, 0x2200) => {
            Some(Timing::Extend)
        }
        (Lance, 0x3200) | (Gunlance, 0x2200 | 0x3200) => Some(Timing::GuardFirst),
        _ => None,
    }
}

/// The game checks the attack input again after entering guard. Count emulation
/// steps, not display frames, so a 120 Hz screen doesn't shorten the command.
#[derive(Default)]
pub struct GuardTap(AtomicU32);

impl GuardTap {
    const FRAMES: u32 = 9;
    // Lance and Gunlance finish raising the shield around step 27.
    // These commands require a new face-button press after that transition.
    const RAISE: u32 = 32;
    pub fn press(&self, mask: u32, timing: Timing) {
        debug_assert!(matches!(mask, 0x1200 | 0x2200 | 0x3200));
        // Publish the entire chord and countdown together to the game thread.
        let steps = Self::FRAMES
            + if timing == Timing::GuardFirst {
                Self::RAISE
            } else {
                0
            };
        self.0.store(mask | steps, Relaxed);
    }

    pub fn clear(&self) {
        self.0.store(0, Relaxed);
    }

    pub fn next(&self) -> u32 {
        let current = self
            .0
            .fetch_update(Relaxed, Relaxed, |value| match value & 0xff {
                0 => None,
                1 => Some(0),
                _ => Some(value - 1),
            })
            .unwrap_or(0);
        if current & 0xff > Self::FRAMES {
            0x200
        } else {
            current & 0xff00
        }
    }
}
