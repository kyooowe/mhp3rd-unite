//! Solo G3 challenge on a disposable copy of the default hunter.
use crate::dev_play::matches_at;
use psp_hle::memory::PspMemory;

pub const TITLE: &str = "G3 - Eye of the Tempest";
const ACTORS: u32 = 0x0a1b_0ae0;
const STAGE: u32 = 0x0a05_5ea0;
const HP: u32 = 0x246;
// NPJB40001 loads quest attack from the second stat index into this float.
// The adjacent +0x1e4 is defense and must stay unchanged.
const ATTACK: u32 = 0x1e0;
// The game rebuilds this stat after spawn and on monster state changes.
pub fn boost_attack(m: &mut PspMemory, monster: u32, applied: &mut u32) {
    if m.read_u32(monster + ATTACK) == *applied {
        return;
    }
    let rate = f32::from_bits(m.read_u32(monster + ATTACK));
    if rate.is_finite() && rate > 0. {
        *applied = (rate * 1.2).to_bits();
        m.write_u32(monster + ATTACK, *applied);
    }
}

const MAX_HP: u32 = 0x288;
const INVALID: &str = "Could not verify Amatsu at Sacred Pinnacle. No changes were saved.";
const FAILED: &str = "Quest failed. Your hunter fainted.";
const CLEAR: &str = "Quest clear! Amatsu fell without a faint.";
const ENDED: &str = "Hunt ended without a clear.";

pub struct Hunt {
    monster: u32,
    hunter: u32,
    attack: u32,
}

fn arena(m: &PspMemory) -> bool {
    matches_at(m, crate::GUEST_TASK_NAME_ADDR, b"game_task.ovl\0")
        && matches_at(m, STAGE, b"P_m13a00")
}

impl Hunt {
    pub fn start(m: &mut PspMemory) -> Result<Self, &'static str> {
        let hunter = psp_hle::weapon::hunter(m).ok_or(INVALID)?;
        Self::scale(m, hunter)
    }

    fn scale(m: &mut PspMemory, hunter: u32) -> Result<Self, &'static str> {
        let monster = m.read_u32(ACTORS);
        if !arena(m)
            || !(0x0880_0000..=0x0bff_fd74).contains(&monster)
            || monster % 4 != 0
            || monster == hunter
            || m.read_u8(monster + 0x62) != 41
        {
            return Err(INVALID);
        }
        let base = m.read_u16(monster + MAX_HP);
        // Amatsu is hidden (flags 0x7) during the introduction. Validate
        // the untouched quest health instead of requiring a visible target.
        if base != 9_400 || m.read_u16(monster + HP) != base {
            return Err(INVALID);
        }
        // Only during departure. Never refill a damaged monster in the frame loop.
        let health = base + base / 2;
        m.write_u16(monster + MAX_HP, health);
        m.write_u16(monster + HP, health);
        let mut attack = 0;
        boost_attack(m, monster, &mut attack);
        Ok(Self {
            monster,
            hunter,
            attack,
        })
    }

    pub fn outcome(&mut self, m: &mut PspMemory) -> Option<&'static str> {
        if !arena(m) || matches_at(m, 0x0a1b_b020, b"result.ovl\0") {
            return Some(ENDED);
        }
        if m.read_u16(self.hunter + HP) as i16 <= 0 {
            return Some(FAILED);
        }
        if m.read_u32(ACTORS) != self.monster || m.read_u8(self.monster + 0x62) != 41 {
            return Some(ENDED);
        }
        boost_attack(m, self.monster, &mut self.attack);
        (m.read_u16(self.monster + HP) as i16 <= 0).then_some(CLEAR)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOSS: u32 = 0x0a5e_9120;
    const PLAYER: u32 = 0x0964_98d0;

    fn fixture() -> PspMemory {
        let mut m = PspMemory::new();
        m.write_bytes(crate::GUEST_TASK_NAME_ADDR, b"game_task.ovl\0");
        m.write_bytes(STAGE, b"P_m13a00");
        m.write_u32(ACTORS, BOSS);
        m.write_u32(BOSS + 4, 7);
        m.write_u8(BOSS + 0x62, 41);
        m.write_u32(BOSS + ATTACK, 3.2f32.to_bits());
        m.write_u16(BOSS + MAX_HP, 9_400);
        m.write_u16(BOSS + HP, 9_400);
        m.write_u16(PLAYER + HP, 100);
        m
    }

    #[test]
    fn scaling_is_once_only_and_faint_takes_priority() {
        let mut m = fixture();
        let mut hunt = Hunt::scale(&mut m, PLAYER).unwrap();
        assert_eq!(m.read_u16(BOSS + HP), 14_100);
        assert_eq!(m.read_u16(BOSS + MAX_HP), 14_100);
        assert_eq!(m.read_u16(PLAYER + HP), 100);
        assert!(Hunt::scale(&mut m, PLAYER).is_err());
        assert_eq!(m.read_u32(BOSS + ATTACK), (3.2f32 * 1.2).to_bits());
        m.write_u16(BOSS + HP, 1);
        assert_eq!(hunt.outcome(&mut m), None);
        m.write_u16(BOSS + HP, 0);
        assert_eq!(hunt.outcome(&mut m), Some(CLEAR));
        m.write_u16(PLAYER + HP, 0);
        assert_eq!(hunt.outcome(&mut m), Some(FAILED));
    }

    #[test]
    fn wrong_monster_partial_health_and_abandon_never_award_a_clear() {
        let mut m = fixture();
        m.write_u8(BOSS + 0x62, 40);
        assert!(Hunt::scale(&mut m, PLAYER).is_err());
        m.write_u8(BOSS + 0x62, 41);
        m.write_u16(BOSS + HP, 9_399);
        assert!(Hunt::scale(&mut m, PLAYER).is_err());
        assert_eq!(m.read_u16(BOSS + MAX_HP), 9_400);
        m.write_u16(BOSS + HP, 9_400);
        let mut hunt = Hunt::scale(&mut m, PLAYER).unwrap();
        m.write_bytes(crate::GUEST_TASK_NAME_ADDR, b"lobby_task.ovl\0");
        m.write_u16(BOSS + HP, 0);
        assert_eq!(hunt.outcome(&mut m), Some(ENDED));
    }

    #[test]
    #[ignore = "requires MHP3RD_ISO, extracted NPJB40001 and a saved hunter"]
    fn g_rank_live_departure() {
        use crate::dev_play::{self, DevSave, Launch};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let save = DevSave::copy_from(&root.join("savedata")).unwrap();
        let mut cpu = crate::CpuState::new();
        let mut m = PspMemory::new();
        let bytes =
            std::fs::read(root.join("extracted/NPJB40001/PSP_GAME/SYSDIR/EBOOT_DEC.BIN")).unwrap();
        cpu.load_elf(&crate::PspElf::parse(&bytes).unwrap(), &mut m);
        cpu.configure_disc("NPJB40001");
        cpu.iso = Some(
            psp_iso::iso9660::IsoReader::open(std::env::var_os("MHP3RD_ISO").unwrap()).unwrap(),
        );
        cpu.savedata_directory = Some(save.0.clone());
        cpu.logging_enabled = false;
        dev_play::prepare_with_progress(
            &mut cpu,
            &mut m,
            &Default::default(),
            Launch::GRank,
            |_, _| {},
        )
        .unwrap();
        let actor = m.read_u32(ACTORS);
        let base = m.read_u16(actor + MAX_HP);
        eprintln!("Amatsu HP {} / {base}", m.read_u16(actor + HP));
        eprintln!(
            "actor={actor:#x} flags={:#x} stage={} hunter={:?}",
            m.read_u32(actor + 4),
            arena(&m),
            psp_hle::weapon::hunter(&m)
        );
        assert_eq!(m.read_u32(actor + ATTACK), 3.2f32.to_bits());
        let mut hunt = Hunt::start(&mut m).unwrap();
        for frame in 0..900 {
            cpu.ge.skip_render = true;
            psp_hle::interp::run_frame(&mut cpu, &mut m, 1_500_000);
            assert_eq!(hunt.outcome(&mut m), None);
            assert_eq!(m.read_u16(actor + MAX_HP), base + base / 2);
            assert_eq!(
                m.read_u32(actor + ATTACK),
                (3.2f32 * 1.2).to_bits(),
                "frame {frame}"
            );
        }
        eprintln!(
            "After 900 frames: {} / {}",
            m.read_u16(actor + HP),
            m.read_u16(actor + MAX_HP)
        );
        assert!(m.read_u16(actor + HP) > base);
        assert!(crate::quest_hud::Tracker::default().sample(&m).is_some());
        m.write_u16(hunt.hunter + HP, 0);
        assert_eq!(hunt.outcome(&mut m), Some(FAILED));
    }
}
