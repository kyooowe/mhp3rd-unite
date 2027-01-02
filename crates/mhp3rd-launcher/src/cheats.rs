//! Personal solo-play modifier for NPJB40001. Leave the ISO and hunter save alone.
use crate::{dev_play::matches_at, GUEST_TASK_NAME_ADDR};
use psp_hle::memory::PspMemory;

const CHARACTER: u32 = 0x08ab_3640;
const MONSTERS: u32 = 0x0a1b_0ae0;

pub fn one_hit(m: &mut PspMemory) {
    let character = m.read_u32(CHARACTER);
    if !(0x0880_0000..=0x0bf9_fb84).contains(&character)
        || character % 4 != 0
        || !matches_at(m, character + 0x85c, b"q\0w\0e\0\0\0")
        || !matches_at(m, GUEST_TASK_NAME_ADDR, b"game_task.ovl\0")
        || !matches_at(m, 0x08a3_a634, b"v005")
        || matches_at(m, 0x0a1b_b020, b"result.ovl\0")
    {
        return;
    }
    let Some(hunter) = psp_hle::weapon::hunter(m) else {
        return;
    };
    weaken_monsters(m, hunter);
}

fn weaken_monsters(m: &mut PspMemory, hunter: u32) {
    for i in 0..20 {
        let actor = m.read_u32(MONSTERS + 4 * i);
        if !(0x0880_0000..=0x0bff_fd74).contains(&actor)
            || actor % 4 != 0
            || actor == hunter
            || m.read_u32(actor + 4) & 4 != 0
            // Exclude the faint cart and non-monster objects.
            || !matches!(m.read_u8(actor + 0x62), 1..=64 | 66..=68 | 73..=74)
        {
            continue;
        }
        let hp = m.read_u16(actor + 0x246) as i16;
        let max = m.read_u16(actor + 0x288) as i16;
        if hp > 1 && hp <= max {
            // Let the game's next damaging hit run its usual kill and reward logic.
            m.write_u16(actor + 0x246, 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_hunter_and_live_quest_only() {
        let mut m = PspMemory::new();
        let character = 0x09f4_f450;
        let hunter = 0x0920_0000;
        let monster = 0x0a50_0000;
        m.write_u32(CHARACTER, character);
        m.write_bytes(GUEST_TASK_NAME_ADDR, b"game_task.ovl\0");
        m.write_bytes(0x08a3_a634, b"v005");
        m.write_u32(0x09fb_e794, 0x0900_0000);
        m.write_u32(0x0900_0008, hunter);
        m.write_u32(hunter, 0x0a1a_5cc8);
        m.write_u32(0x0a1a_5cc8 + 0xa8, 0x088a_58dc);
        m.write_u32(0x088b_6b68, 0x8c42_0008);
        m.write_u32(0x088e_49c8, 0x3042_0008);
        for i in 0..5 {
            let actor = monster + i * 0x10000;
            m.write_u32(MONSTERS + 4 * i, actor);
            m.write_u8(actor + 0x62, [41, 10, 40, 69, 7][i as usize]);
            m.write_u16(actor + 0x246, 4500);
            m.write_u16(actor + 0x288, 4500);
        }
        m.write_u16(monster + 0x20246, 0);
        m.write_u32(monster + 0x40004, 4);
        m.write_u16(hunter + 0x246, 150);
        m.write_bytes(character + 0x85c, b"q\0w\0e\0r\0");
        one_hit(&mut m);
        assert_eq!(m.read_u16(monster + 0x246), 4500);
        m.write_bytes(character + 0x85c, b"q\0w\0e\0\0\0");
        m.write_bytes(0x0a1b_b020, b"result.ovl\0");
        one_hit(&mut m);
        assert_eq!(m.read_u16(monster + 0x246), 4500);
        m.write_u32(0x0a1b_b020, 0);
        one_hit(&mut m);
        one_hit(&mut m);
        for (i, hp) in [1, 1, 0, 4500, 4500].into_iter().enumerate() {
            assert_eq!(m.read_u16(monster + 0x246 + i as u32 * 0x10000), hp);
        }
        assert_eq!(m.read_u16(monster + 0x288), 4500);
        assert_eq!(m.read_u16(hunter + 0x246), 150);
    }
}
