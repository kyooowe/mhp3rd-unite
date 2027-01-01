//! Read-only snapshots of the local NPJB-40001 hunter. Storage classes are
//! distinct from the animation indices used by live actors.
use crate::{memory::PspMemory, mouse_camera};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weapon {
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
}

impl Weapon {
    pub const ALL: [Self; 13] = [
        Self::GreatSword,
        Self::LongSword,
        Self::SwordShield,
        Self::DualBlades,
        Self::Hammer,
        Self::HuntingHorn,
        Self::Lance,
        Self::Gunlance,
        Self::SwitchAxe,
        Self::ChargeBlade,
        Self::Bow,
        Self::LightBowgun,
        Self::HeavyBowgun,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::GreatSword => "Great Sword",
            Self::LongSword => "Long Sword",
            Self::SwordShield => "Sword & Shield",
            Self::DualBlades => "Dual Blades",
            Self::Hammer => "Hammer",
            Self::HuntingHorn => "Hunting Horn",
            Self::ChargeBlade => "Charge Blade",
            Self::Lance => "Lance",
            Self::Gunlance => "Gunlance",
            Self::SwitchAxe => "Switch Axe",
            Self::Bow => "Bow",
            Self::LightBowgun => "Light Bowgun",
            Self::HeavyBowgun => "Heavy Bowgun",
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::GreatSword => 0,
            Self::LongSword => 1,
            Self::SwordShield => 2,
            Self::DualBlades => 3,
            Self::Hammer => 4,
            Self::HuntingHorn => 5,
            Self::Lance => 6,
            Self::Gunlance => 7,
            Self::SwitchAxe => 8,
            Self::Bow => 9,
            Self::LightBowgun => 10,
            Self::HeavyBowgun => 11,
            Self::ChargeBlade => 12,
        }
    }

    fn from_kind(kind: u8) -> Option<Self> {
        Some(match kind {
            5 => Self::GreatSword,
            6 => Self::SwordShield,
            7 => Self::Hammer,
            8 => Self::Lance,
            9 => Self::HeavyBowgun,
            10 => Self::ChargeBlade,
            11 => Self::LightBowgun,
            12 => Self::LongSword,
            13 => Self::SwitchAxe,
            14 => Self::Gunlance,
            15 => Self::Bow,
            16 => Self::DualBlades,
            17 => Self::HuntingHorn,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Combat {
    pub weapon: Weapon,
    pub drawn: bool,
    pub buttons: u32,
    pub moving: bool,
    pub followups: Option<Followups>,
    pub state: WeaponState,
    pub gauge: Option<u8>,
}

/// Only populated for the matching drawn weapon of the local actor.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeaponState {
    #[default]
    Unknown,
    Blades {
        demon: bool,
        archdemon: bool,
    },
    Axe {
        sword: bool,
        gauge: u16,
    },
    Magazine {
        loaded: u8,
        capacity: u8,
        can_reload: bool,
    },
    Charging {
        level: u8,
    },
    ChargeBlade {
        axe: bool,
        phials: u8,
        energy: u8,
        shield_secs: u16,
        guard_point: bool,
    },
}

fn weapon_state(m: &PspMemory, a: u32, weapon: Weapon) -> WeaponState {
    use WeaponState::*;
    match weapon {
        Weapon::DualBlades => {
            let flags = m.read_u32(a + 0x27c);
            Blades {
                demon: flags & 0x10 != 0,
                archdemon: flags & 0x200 != 0,
            }
        }
        Weapon::SwitchAxe => {
            let gauge = m.read_u16(a + 0x153c);
            let mode = m.read_u8(a + 0x14b3);
            if gauge > 100 || mode > 1 {
                return Unknown;
            }
            Axe {
                sword: mode == 1,
                gauge,
            }
        }
        Weapon::GreatSword | Weapon::Hammer | Weapon::Bow => {
            let action = m.read_u8(a + 0x220);
            let level = m.read_u8(a + 0x5de);
            let holding = m.read_u8(a + 0x14b2) == 1;
            match weapon {
                Weapon::Bow if holding && action == 8 && level <= 3 => {
                    Charging { level: level + 1 }
                }
                Weapon::GreatSword
                    if action == 9
                        && m.read_u32(a + 0x14a8) == 0
                        && m.read_u16(a + 0xc12) != 0
                        && level <= 3 =>
                {
                    Charging { level }
                }
                // The hammer writes 0x5de on release. Its live effect advances
                // from 3 to 5 while held, including with charge speed skills.
                Weapon::Hammer if holding && action == 9 => match m.read_u8(a + 0x5e0) {
                    stage @ 3..=5 => Charging { level: stage - 2 },
                    _ => Unknown,
                },
                _ => Unknown,
            }
        }
        Weapon::HeavyBowgun | Weapon::LightBowgun | Weapon::Gunlance => {
            let loaded = m.read_u8(a + 0xc20);
            let capacity = m.read_u8(a + 0xc21);
            if loaded > capacity || capacity == 255 {
                return Unknown;
            }
            // Gunlance supplies its own shells. A bowgun may have no
            // selected stack (0xff) or have exhausted the current one.
            let supply = weapon == Weapon::Gunlance
                || (m.read_u16(a + 0xc2a) != 0xff && m.read_u16(a + 0xbea) > u16::from(loaded));
            Magazine {
                loaded,
                capacity,
                can_reload: supply && loaded < capacity,
            }
        }
        _ => Unknown,
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Followups {
    // Command indices are local to each weapon's input dispatcher.
    pub listed: u64,
    pub open: u64,
}

impl Followups {
    pub fn available(self, commands: &[u8]) -> bool {
        commands
            .iter()
            .any(|&id| id < 64 && self.open & (1u64 << id) != 0)
    }
}

fn valid(p: u32, size: u32) -> bool {
    p & 3 == 0 && (0x0880_0000..=0x0c00_0000 - size).contains(&p)
}

// Identify the owner via the game's actor table, including in multiplayer.
pub fn hunter(m: &PspMemory) -> Option<u32> {
    let table = m.read_u32(0x09fb_e794);
    if !valid(table, 32)
        || m.read_u32(0x088b_6b68) != 0x8c42_0008
        || m.read_u32(0x088e_49c8) != 0x3042_0008
    {
        return None;
    }
    let mut local = None;
    for slot in 0..6 {
        let actor = m.read_u32(table + 8 + slot * 4);
        if !valid(actor, 0x153e) || m.read_u16(actor + 0x60) != 0 {
            continue;
        }
        let vt = m.read_u32(actor);
        if !valid(vt, 0xac) || m.read_u32(vt + 0xa8) != 0x088a_58dc {
            continue;
        }
        if local.is_some_and(|a| a != actor) {
            return None;
        }
        local = Some(actor);
    }
    local
}

pub fn sample(m: &PspMemory, buttons: u32, moving: bool) -> Option<Combat> {
    if m.read_slice(0x0a05_e620, 14) != Some(b"game_task.ovl\0") || !mouse_camera::gameplay(m) {
        return None;
    }
    let record = m.read_u32(0x09f4_fce4);
    if record & 0xff == 0 || record >> 16 == 0 {
        return None;
    }
    let kind = (record >> 8) as u8;
    let weapon = Weapon::from_kind(kind)?;
    let actor = hunter(m)?;
    let drawn = m.read_u32(actor + 0x27c) & 8 != 0;
    let mut state = WeaponState::Unknown;
    let mut gauge = None;
    let expected_class = crate::charge_blade::weapon_class_for_kind(kind);
    let followups = if drawn && m.read_u8(actor + 0x62) == expected_class {
        state = weapon_state(m, actor, weapon);
        // Spirit and Demon share a signed meter clamped by the game to 0..100.
        gauge = match (weapon, state) {
            (Weapon::LongSword | Weapon::DualBlades, _) => {
                let value = m.read_u16(actor + 0x1448);
                (value <= 100).then_some(value as u8)
            }
            (_, WeaponState::Axe { gauge, .. }) => Some(gauge as u8),
            _ => None,
        };
        windows(m, actor, weapon, state)
    } else {
        None
    };
    Some(Combat {
        weapon,
        drawn,
        buttons,
        moving,
        followups,
        state,
        gauge,
    })
}

// Weapon dispatch rows describe a window relative to the animation, with
// optional overrides for the active motion. Unknown conditions stay unfiltered.
fn windows(m: &PspMemory, a: u32, weapon: Weapon, mode: WeaponState) -> Option<Followups> {
    let state = m.read_u8(a + 0x220);
    // Ranged weapons also use state 8 for firing and recovery.
    let ranged = matches!(
        weapon,
        Weapon::Bow | Weapon::LightBowgun | Weapon::HeavyBowgun
    );
    if !(state == 9 || (ranged && state == 8))
        || m.read_u8(a + 0x1475) as i8 > 0
        || m.read_u32(0x0a10_a3cc) != 0x8c82_14a8
        || m.read_u32(0x0a10_790c) != 0x8c62_0304
    {
        return None;
    }
    let base = m.read_u32(a + 0x14a8);
    // Bowgun recoil and empty-fire motions have no command table. The
    // ordinary fire/reload controls return when the actor exits recovery.
    if base == 0 && matches!(weapon, Weapon::LightBowgun | Weapon::HeavyBowgun) {
        return Some(Followups::default());
    }
    if base & 1 != 0 || !(0x0880_0000..=0x0c00_0000 - 48 * 22).contains(&base) {
        return None;
    }
    let [frame, speed, length] =
        [0xf84, 0xf8c, 0xf94].map(|offset| f32::from_bits(m.read_u32(a + offset)));
    if !length.is_finite()
        || length <= 0.
        || !(0.0..=length).contains(&frame)
        || !speed.is_finite()
        || speed < 0.
    {
        return None;
    }
    let paused = m.read_u16(a + 0xfd0) & 2 != 0
        || m.read_u32(a + 0xfc8) as i32 > 0
        || (m.read_u32(a + 0xfa8) == 1 && m.read_u32(a + 0xfc0) & 1 == 0);
    let tick = if paused {
        frame
    } else {
        (frame + speed).min(length)
    };
    let mut result = Followups::default();
    for i in 0..48 {
        let row = base + i * 22;
        match m.read_u16(row) {
            255 => return Some(result),
            4 if m.read_u16(row + 6) & 0x3fff == 25 => {}
            _ => continue,
        }
        let id = m.read_u16(row + 8);
        if id >= 64 {
            continue;
        }
        let action = 1u64 << id;
        // Match the extra predicates in the weapon dispatch table. A
        // window alone does not imply the required mode or ammunition.
        let allowed = match (mode, m.read_u16(row + 14)) {
            (_, 0) => true,
            (WeaponState::Blades { demon, .. }, 62) => demon,
            (WeaponState::Blades { archdemon, .. }, 63) => archdemon,
            (WeaponState::Axe { gauge, .. }, 45) => gauge > 0,
            (WeaponState::Magazine { loaded, .. }, 58) => loaded > 0 && m.read_u8(a + 0x5b8) != 0,
            (WeaponState::Magazine { loaded, .. }, 59) => loaded > 0 && m.read_u8(a + 0x5b8) == 0,
            (WeaponState::Magazine { loaded, .. }, 14 | 26) => loaded > 0,
            (WeaponState::Magazine { loaded, .. }, 15) => loaded == 0,
            (WeaponState::Magazine { .. }, 67) => weapon == Weapon::HeavyBowgun && id == 16,
            _ => false,
        };
        if !allowed || m.read_u16(row + 10) != 0 || m.read_u16(row + 12) != 0 {
            continue;
        }
        let field = |index, override_at| {
            let value = m.read_u16(a + override_at);
            if value != 0 {
                value as f32
            } else {
                m.read_u16(row + index) as i16 as f32
            }
        };
        let (start, end, buffer) = (field(16, 0x14ac), field(18, 0x14b0), field(20, 0x14ae));
        if start >= 999. || end >= 999. || !(0.0..999.).contains(&buffer) {
            return None;
        }
        let first = if start < 0. { length + start } else { start };
        let last = if end <= 0. { length + end } else { end };
        result.listed |= action;
        if tick >= first - buffer && tick <= last {
            result.open |= action;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    fn quest() -> (PspMemory, u32) {
        let mut m = PspMemory::default();
        let a = 0x0964_98d0;
        m.write_bytes(0x0a05_e620, b"game_task.ovl\0");
        m.write_u32(0x09ff_53b0, 0x09ff_53b4);
        m.write_u32(0x09fb_e794, 0x09fb_e798);
        m.write_u32(0x09fb_e7a0, a);
        m.write_u32(a, 0x0a1a_5cc8);
        m.write_u32(0x0a1a_5cc8 + 0xa8, 0x088a_58dc);
        m.write_u32(0x088b_6b68, 0x8c42_0008);
        m.write_u32(0x088e_49c8, 0x3042_0008);
        (m, a)
    }

    #[test]
    fn detects_all_classes_only_for_an_active_hunter() {
        let (mut m, a) = quest();
        for kind in 0..=18 {
            m.write_u32(0x09f4_fce4, 0x10001 | kind << 8);
            assert_eq!(sample(&m, 0, false).is_some(), matches!(kind, 5..=17));
        }
        m.write_u32(0x09f4_fce4, 0x10601);
        assert!(!sample(&m, 0, false).unwrap().drawn);
        m.write_u32(a + 0x27c, 8);
        assert!(sample(&m, 0, false).unwrap().drawn);
        for addr in [0x09ff_53b8, 0x09ff_53cc, a + 0x60] {
            m.write_u8(addr, 1);
            assert!(sample(&m, 0, false).is_none());
            m.write_u8(addr, 0);
        }
        m.write_bytes(0x0a1b_b020, b"result.ovl\0");
        assert!(sample(&m, 0, false).is_none());
    }

    #[test]
    fn shared_gauge_requires_a_drawn_matching_actor_and_valid_range() {
        let (mut m, a) = quest();
        for kind in [12u8, 16] {
            m.write_u32(0x09f4_fce4, 0x10001 | (kind as u32) << 8);
            m.write_u8(a + 0x62, kind - 5);
            m.write_u32(a + 0x27c, 8);
            for value in [0u16, 57, 100, 101, 65535] {
                m.write_u16(a + 0x1448, value);
                assert_eq!(
                    sample(&m, 0, false).unwrap().gauge,
                    (value <= 100).then_some(value as u8)
                );
            }
            m.write_u16(a + 0x1448, 44);
            m.write_u32(a + 0x27c, 0);
            assert_eq!(sample(&m, 0, false).unwrap().gauge, None);
            m.write_u32(a + 0x27c, 8);
            m.write_u8(a + 0x62, 0);
            assert_eq!(sample(&m, 0, false).unwrap().gauge, None);
        }
    }

    #[test]
    fn mode_changes_gate_conditional_combo_rows() {
        let (mut m, a) = quest();
        let row = 0x09a0_0000;
        m.write_u32(a + 0x14a8, row);
        m.write_u8(a + 0x220, 9);
        m.write_u32(0x0a10_a3cc, 0x8c82_14a8);
        m.write_u32(0x0a10_790c, 0x8c62_0304);
        m.write_u32(a + 0xf94, 80f32.to_bits());
        m.write_u32(a + 0xf84, 44f32.to_bits());
        for (o, v) in [
            (0, 4),
            (6, 0x8019),
            (8, 7),
            (14, 62),
            (16, 62),
            (18, 80),
            (20, 18),
            (22, 255),
        ] {
            m.write_u16(row + o, v);
        }
        m.write_u32(0x09f4_fce4, 0x11001);
        m.write_u8(a + 0x62, 11);
        let open = |m: &PspMemory| {
            sample(m, 0, false)
                .unwrap()
                .followups
                .unwrap()
                .available(&[7])
        };
        m.write_u32(a + 0x27c, 9);
        assert!(!open(&m));
        m.write_u32(a + 0x27c, 25);
        assert!(open(&m));
        m.write_u16(row + 14, 63);
        assert!(!open(&m));
        m.write_u32(a + 0x27c, 0x209);
        assert!(open(&m));
        m.write_u32(0x09f4_fce4, 0x10d01);
        m.write_u8(a + 0x62, 8);
        m.write_u16(row + 14, 45);
        m.write_u8(a + 0x14b3, 1);
        assert!(!open(&m));
        m.write_u16(a + 0x153c, 51);
        assert!(open(&m));
        m.write_u16(a + 0x153c, 101);
        assert!(!open(&m));
    }

    #[test]
    fn charge_uses_live_stage_instead_of_held_button_duration() {
        use WeaponState::*;
        let (mut m, a) = quest();
        m.write_u8(a + 0x14b2, 1);
        m.write_u8(a + 0x220, 8);
        m.write_u8(a + 0x5de, 2);
        assert_eq!(weapon_state(&m, a, Weapon::Bow), Charging { level: 3 });
        m.write_u8(a + 0x220, 9);
        m.write_u8(a + 0x5de, 0);
        for stage in 3..=5 {
            m.write_u8(a + 0x5e0, stage);
            assert_eq!(
                weapon_state(&m, a, Weapon::Hammer),
                Charging { level: stage - 2 }
            );
        }
        m.write_u16(a + 0xc12, 75);
        m.write_u8(a + 0x5de, 3);
        assert_eq!(
            weapon_state(&m, a, Weapon::GreatSword),
            Charging { level: 3 }
        );
        m.write_u32(a + 0x14a8, 0x0a253fcc);
        assert_eq!(weapon_state(&m, a, Weapon::GreatSword), Unknown);
    }

    #[test]
    fn magazines_distinguish_loaded_empty_and_unavailable_ammo() {
        use WeaponState::*;
        let (mut m, a) = quest();
        m.write_u8(a + 0xc21, 5);
        m.write_u16(a + 0xc2a, 255);
        assert_eq!(
            weapon_state(&m, a, Weapon::Gunlance),
            Magazine {
                loaded: 0,
                capacity: 5,
                can_reload: true
            }
        );
        for weapon in [Weapon::LightBowgun, Weapon::HeavyBowgun] {
            m.write_u16(a + 0xc2a, 255);
            m.write_u8(a + 0xc20, 0);
            assert_eq!(
                weapon_state(&m, a, weapon),
                Magazine {
                    loaded: 0,
                    capacity: 5,
                    can_reload: false
                }
            );
            m.write_u16(a + 0xc2a, 1);
            m.write_u16(a + 0xbea, 20);
            for loaded in 0..=5 {
                m.write_u8(a + 0xc20, loaded);
                assert_eq!(
                    weapon_state(&m, a, weapon),
                    Magazine {
                        loaded,
                        capacity: 5,
                        can_reload: loaded < 5
                    }
                );
            }
            m.write_u8(a + 0xc20, 6);
            assert_eq!(weapon_state(&m, a, weapon), Unknown);
        }
    }

    #[test]
    fn windows_respect_buffer_and_end_for_every_live_class() {
        let (mut m, a) = quest();
        let table = 0x09a0_0000;
        m.write_u32(0x09f4_fce4, 0x10c01);
        m.write_u32(a + 0x27c, 8);
        m.write_u8(a + 0x62, 7);
        m.write_u8(a + 0x220, 9);
        m.write_u32(a + 0x14a8, table);
        m.write_u32(0x0a10_a3cc, 0x8c82_14a8);
        m.write_u32(0x0a10_790c, 0x8c62_0304);
        m.write_u32(a + 0xf8c, 2f32.to_bits());
        m.write_u32(a + 0xf94, 60f32.to_bits());
        for (offset, val) in [
            (0, 4),
            (6, 25),
            (8, 2),
            (16, 12),
            (18, 32),
            (20, 4),
            (22, 255),
        ] {
            m.write_u16(table + offset, val);
        }
        for kind in (5..=17).filter(|&kind| kind != 10) {
            m.write_u32(0x09f4_fce4, 0x10001 | (kind as u32) << 8);
            m.write_u8(a + 0x62, kind - 5);
            m.write_u8(a + 0x220, if matches!(kind, 9 | 11 | 15) { 8 } else { 9 });
            for (frame, open) in [(4f32, false), (6., true), (30., true), (32., false)] {
                m.write_u32(a + 0xf84, frame.to_bits());
                let f = sample(&m, 0, false).unwrap().followups.unwrap();
                assert_eq!(f.listed, 1 << 2);
                assert_eq!(f.available(&[2]), open, "kind {kind}, frame {frame}");
            }
            m.write_u8(a + 0x62, 255);
            assert!(sample(&m, 0, false).unwrap().followups.is_none());
        }
    }

    #[test]
    fn pause_overrides_and_conditional_rows() {
        let (mut m, a) = quest();
        let table = 0x09a0_0000;
        m.write_u32(0x09f4_fce4, 0x10601);
        m.write_u32(a + 0x27c, 8);
        m.write_u8(a + 0x62, 1);
        m.write_u8(a + 0x220, 9);
        m.write_u32(a + 0x14a8, table);
        m.write_u32(0x0a10_a3cc, 0x8c82_14a8);
        m.write_u32(0x0a10_790c, 0x8c62_0304);
        m.write_u32(a + 0xf84, 12f32.to_bits());
        m.write_u32(a + 0xf8c, 2f32.to_bits());
        m.write_u32(a + 0xf94, 60f32.to_bits());
        for (offset, val) in [
            (0, 4),
            (6, 25),
            (8, 14),
            (16, 24),
            (18, 40),
            (20, 10),
            (22, 4),
            (28, 25),
            (30, 25),
            (36, 67),
            (42, 10),
            (44, 255),
        ] {
            m.write_u16(table + offset, val);
        }
        let read = |m: &PspMemory| sample(m, 0, false).unwrap().followups.unwrap();
        assert_eq!(read(&m).open, 1 << 14);
        m.write_u16(a + 0xfd0, 2);
        assert_eq!(read(&m).open, 0);
        m.write_u16(a + 0x14ac, 22);
        assert_eq!(read(&m).open, 1 << 14);
        m.write_u16(table + 36, 0);
        assert!(read(&m).available(&[25]));
        // Only the heavy gun has the conditional crouching-fire input.
        m.write_u16(table + 36, 67);
        m.write_u16(table + 30, 16);
        m.write_u32(0x09f4_fce4, 0x10901);
        m.write_u8(a + 0x62, 4);
        assert!(read(&m).available(&[16]));
        m.write_u32(0x09f4_fce4, 0x10b01);
        m.write_u8(a + 0x62, 6);
        assert!(!read(&m).available(&[16]));
        m.write_u16(table + 44, 0);
        assert!(sample(&m, 0, false).unwrap().followups.is_none());
    }
}
