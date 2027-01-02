//! Offline Gathering Hall receptionist. The game owns departure, rewards and saving.
use crate::dev_play::matches_at;
use eframe::egui::{self, vec2, Align2, Color32, FontId, Rect};
use psp_hle::memory::PspMemory;

const QUEST: u32 = 0x08a3_a630;
const ACTORS: u32 = 0x0a1b_0ae0;
pub const STATUS: u32 = 0x0880_1000;
pub fn native(m: &PspMemory) -> bool {
    m.read_u32(STATUS) == u32::from_le_bytes(*b"URG1") && m.read_u32(0x0887_6784) == 0x0a20_0404
}

// Stock ISO fallback. These are relative offsets into NPJB40001's text bank.
fn rank_menu(m: &mut PspMemory, on: bool) {
    const ROWS: u32 = 0x0a0b_3fac;
    const TEXT: u32 = 0x096f_e9c4;
    const STARS: u32 = TEXT + 4 * 0x1bb;
    const LV: u32 = TEXT + 4 * 0x1c3;
    const LABELS: u32 = EXTENDED + 264;
    if m.read_u32(ROWS) != if on { 0x2415_0007 } else { 0x2415_0003 }
        || m.read_u32(STARS)
            != if on {
                0x5452
            } else {
                LABELS.wrapping_sub(TEXT)
            }
        || m.read_u32(LV) != if on { 0x54c6 } else { 0x25d0 }
    {
        return;
    }
    for (i, label) in ["G1 Single\0", "G2 Dual\0", "G3 Special\0"]
        .iter()
        .enumerate()
    {
        let addr = LABELS + 16 * i as u32;
        let offset = if on {
            m.write_bytes(addr, label.as_bytes());
            addr.wrapping_sub(TEXT)
        } else {
            [0x5452, 0x5456, 0x545d][i]
        };
        m.write_u32(STARS + 4 * i as u32, offset);
    }
    m.write_u32(LV, if on { 0x25d0 } else { 0x54c6 });
    m.write_u32(ROWS, if on { 0x2415_0003 } else { 0x2415_0007 });
}

#[derive(Clone, Copy)]
struct Job {
    id: u16,
    #[cfg(test)]
    name: &'static str,
    targets: [u8; 2],
}

const fn job(id: u16, _name: &'static str, first: u8, second: u8) -> Job {
    Job {
        id,
        #[cfg(test)]
        name: _name,
        targets: [first, second],
    }
}

// NPJB40001 Hall quest IDs, objectives checked against the loaded v005 headers.
const BOARD: [&[Job]; 3] = [
    &[
        job(10817, "Zinogre", 40, 0),
        job(10818, "Tigrex", 58, 0),
        job(10802, "Duramboros", 46, 0),
        job(10807, "Diablos", 6, 0),
        job(10808, "Black Diablos", 20, 0),
        job(10820, "Glacial Agnaktor", 57, 0),
        job(10816, "Deviljho", 7, 0),
    ],
    &[
        job(10722, "Barioth + Jade Barroth", 5, 54),
        job(10814, "Green Nargacuga + Purple Ludroth", 32, 56),
        job(10803, "Nargacuga + Duramboros", 59, 46),
        job(10815, "Rathalos + Rathian", 2, 1),
        job(10811, "Sand Barioth + Black Diablos", 53, 20),
        job(10821, "Baleful Gigginox + Glacial Agnaktor", 52, 57),
        job(10825, "Steel Uragaan + Black Tigrex", 55, 23),
    ],
    &[
        job(10805, "Silver Rathalos", 18, 0),
        job(10804, "Gold Rathian", 15, 0),
        job(10836, "Akantor", 60, 0),
        job(10837, "Ukanlos", 61, 0),
        job(10839, "Jhen Mohran", 25, 0),
        job(10840, "Amatsu", 41, 0),
        job(10838, "Alatreon", 24, 0),
        job(10819, "Deviljho", 7, 0),
    ],
];

struct Active {
    job: Job,
    // Targets have distinct species, even if the game reuses an actor slot.
    scaled: [bool; 2],
    attack: [u32; 2],
    entered: bool,
}

impl Active {
    fn update(&mut self, m: &mut PspMemory) {
        if !matches_at(m, crate::GUEST_TASK_NAME_ADDR, b"game_task.ovl\0") {
            return;
        }
        self.entered = true;
        let off = m.read_u32(QUEST);
        if !(0x40..0x1000).contains(&off)
            || !matches_at(m, QUEST + 4, b"v005")
            || m.read_u16(QUEST + off + 0x1c) != self.job.id
            || matches_at(m, 0x0a1b_b020, b"result.ovl\0")
            || psp_hle::weapon::hunter(m).is_none()
        {
            return;
        }
        for slot in 0..20 {
            let actor = m.read_u32(ACTORS + 4 * slot);
            if !(0x0880_0000..=0x0bff_fd74).contains(&actor) || actor % 4 != 0 {
                continue;
            }
            let species = m.read_u8(actor + 0x62);
            if species == 0 {
                continue;
            }
            let Some(index) = (0..2).find(|&i| self.job.targets[i] == species) else {
                continue;
            };
            if self.scaled[index] {
                crate::g_rank::boost_attack(m, actor, &mut self.attack[index]);
                continue;
            }
            let max = m.read_u16(actor + 0x288);
            if max == 0 || max > i16::MAX as u16 || m.read_u16(actor + 0x246) != max {
                continue;
            }
            let raised = (max + max / 2).min(i16::MAX as u16);
            m.write_u16(actor + 0x288, raised);
            m.write_u16(actor + 0x246, raised);
            crate::g_rank::boost_attack(m, actor, &mut self.attack[index]);
            self.scaled[index] = true;
        }
    }
}

// Offline Hall layout for NPJB40001. Keep the village and other stages' tables
// intact. Keep the table inside valid user RAM and outside volatile RAM.
const LAYOUT: u32 = 0x0a1a_d1a8;
const ORIGINAL: u32 = 0x0a1a_d22c;
const EXTENDED: u32 = psp_hle::memory::RAM_BASE + 0x800;
const POSITION: u32 = EXTENDED + 8 * 28;
const HANDLER: u32 = 0x0a26_a680;
const NEXT: u32 = 0x0a25_dd2c;
// The saved quest ID persists after cancellation. Only this Hall flag
// distinguishes a live booking from the last quest viewed or cancelled.
const BOOKED: u32 = 0x0a25_de79;
const PHASE: u32 = 0x0a26_7dd4;
const CURSOR: u32 = 0x0a26_73d8;
const FILES: u32 = 0x0a18_8aaa;
const LIST: u32 = 0x0a26_7dec;
const COUNTS: u32 = 0x0a26_8848;

fn install(m: &mut PspMemory) {
    if m.read_u32(LAYOUT) != 0x0103_0711
        || m.read_u32(LAYOUT + 8) != ORIGINAL
        || m.read_u32(ORIGINAL + 28) != 0x8801_0412
        || m.read_u32(ORIGINAL + 52) != 0x0a1a_d740
        || (m.read_u32(EXTENDED + 7 * 28 + 24) != POSITION
            && (0..264).any(|i| m.read_u8(EXTENDED + i) != 0))
    {
        return;
    }
    // Append a second instance of the low-rank receptionist. The game owns
    // her model, animation, targeting, camera, and welcome conversation.
    for i in 0..8 {
        let src = ORIGINAL + if i == 7 { 28 } else { i * 28 };
        for j in (0..28).step_by(4) {
            m.write_u32(EXTENDED + i * 28 + j, m.read_u32(src + j));
        }
    }
    for j in (0..40).step_by(4) {
        m.write_u32(POSITION + j, m.read_u32(0x0a1a_d740 + j));
    }
    m.write_u32(POSITION, (-826f32).to_bits());
    m.write_u32(POSITION + 8, (-328f32).to_bits());
    m.write_u32(EXTENDED + 7 * 28 + 24, POSITION);
    m.write_u32(LAYOUT + 8, EXTENDED);
    m.write_u8(LAYOUT + 1, 8);
}

fn selected(m: &PspMemory) -> bool {
    let npc = m.read_u32(HANDLER);
    (0x0880_0000..=0x0bff_fbec).contains(&npc)
        && npc % 4 == 0
        && m.read_u32(npc) == 0x0a1c_a828
        && m.read_u32(npc + 0x410) == POSITION
        && (m.read_u32(NEXT + 12) == npc || m.read_u32(NEXT + 8) == npc && m.read_u32(NEXT) == 2)
}

// The dual hunt 10722 is the only seven-star contract. The counter loads
// one bank per list. Give it a card in an unused eight-star slot in the
// transient preview buffer. The actual hunt still loads from quest 10722.
fn tundra_card(m: &mut PspMemory) {
    let bank = m.read_u32(0x0a26_7ddc);
    if !(0x0880_0000..=0x0bff_a000).contains(&bank)
        || bank % 4 != 0
        || m.read_u16(0x0a26_7de8) != 4066
        || m.read_u32(bank + 21 * 4) != 0x2e50
        || m.read_u32(bank + 22 * 4) != 0x3068
    {
        return;
    }
    let card = bank + 0x2e50;
    if m.read_u16(card + 28) != 10822 {
        return;
    }
    let header = [
        4,
        1000,
        12000,
        4000,
        90000,
        0,
        0x304c,
        7 << 16 | 10722,
        0x311,
        2 << 24,
        1,
        1 << 16 | 5,
        1,
        1 << 16 | 54,
        0,
        54 << 16 | 5,
        0,
        0,
    ];
    for (i, value) in header.into_iter().enumerate() {
        m.write_u32(card + i as u32 * 4, value)
    }
    let mut offset = 0x2e98;
    let strings = [
        "Icebound Rivals",
        "Hunt Barioth and\nJade Barroth",
        "Reward Zero\nTime Over",
        "Two hunters of the ice\nblock the mountain pass.\nHunt both so our couriers\ncan cross safely.",
        "Baggi\nBullfango",
        "Guild Couriers",
    ];
    for (i, s) in strings.iter().enumerate() {
        m.write_u32(bank + 0x3034 + 4 * i as u32, offset);
        m.write_bytes(bank + offset, s.as_bytes());
        m.write_u8(bank + offset + s.len() as u32, 0);
        offset += (s.len() as u32 + 4) & !3;
    }
}

#[derive(Default)]
pub struct Desk {
    native_rank: Option<usize>,
    near: bool,
    counter: bool,
    choosing: bool,
    rank: usize,
    active: Option<Active>,
}

impl Desk {
    pub fn rank(&self) -> Option<usize> {
        if self.native_rank.is_some() {
            return self.native_rank;
        }
        self.active
            .as_ref()
            .filter(|a| a.entered)
            .map(|_| self.rank + 1)
    }

    pub fn frame(&mut self, m: &mut PspMemory) {
        if native(m) {
            self.near = m.read_u8(STATUS + 5) == 1;
            self.native_rank =
                (m.read_u8(STATUS + 7) == 1).then(|| m.read_u8(STATUS + 6) as usize + 1);
            return;
        }
        if self.choosing && (m.read_u32(NEXT) != 2 || m.read_u8(PHASE) != 3) {
            rank_menu(m, false);
        }
        self.near = false;
        self.choosing = false;
        if let Some(active) = &mut self.active {
            active.update(m);
            if active.entered && matches_at(m, crate::GUEST_TASK_NAME_ADDR, b"lobby_task.ovl\0") {
                self.active = None;
            }
        }
        if !matches_at(m, crate::GUEST_TASK_NAME_ADDR, b"lobby_task.ovl\0") {
            self.counter = false;
            return;
        }
        let character = m.read_u32(0x08ab_3640);
        if !(0x0880_0000..=0x0bf9_fb84).contains(&character) || character % 4 != 0 {
            self.counter = false;
            return;
        }
        // NPJB40001 stores Hunter Rank zero-based at character + 0x5148 (5 = HR 6).
        let hr6 = m.read_u8(character + 0x5148) >= 5;
        if hr6 {
            install(m);
        }
        if !matches_at(m, 0x0a05_5ea0, b"P_v00a01") || m.read_u32(NEXT - 4) != NEXT {
            self.counter = false;
            return;
        }
        let state = m.read_u32(NEXT);
        let at_desk = selected(m);
        self.near = hr6 && state == 0 && at_desk;
        let booked = (m.read_u8(BOOKED) == 1).then(|| m.read_u16(character + 0x60472));
        if state == 0
            && self
                .active
                .as_ref()
                .is_some_and(|a| Some(a.job.id) != booked)
        {
            self.active = None
        }
        if state != 2 {
            if self.counter {
                for i in 0..3 {
                    if m.read_u16(FILES + i * 2) == 4066 {
                        m.write_u16(FILES + i * 2, 4059 + i as u16);
                    }
                }
                self.counter = false;
            }
            return;
        }
        let phase = m.read_u8(PHASE);
        if !self.counter
            && hr6
            && at_desk
            && phase == 3
            && booked.is_none()
            && m.read_u32(0x0a26_7d70) == 1
            && (0..3).all(|i| m.read_u16(FILES + i * 2) == 4059 + i as u16)
        {
            self.counter = true;
            for (i, jobs) in BOARD.iter().enumerate() {
                let r = i as u32;
                m.write_u16(FILES + r * 2, 4066);
                m.write_u8(COUNTS + r, jobs.len() as u8);
                for (j, job) in jobs.iter().enumerate() {
                    m.write_u16(LIST + r * 202 + j as u32 * 2, job.id)
                }
            }
            m.write_u32(CURSOR, 0);
        }
        if !self.counter {
            return;
        }
        self.choosing = phase == 3;
        if self.choosing {
            rank_menu(m, true);
            let cursor = m.read_u32(CURSOR);
            self.rank = match cursor {
                0..=2 => cursor as usize,
                3 => 0,
                _ => 2,
            };
            if cursor > 2 {
                m.write_u32(CURSOR, self.rank as u32)
            }
        }
        if self.rank == 1 && phase == 5 {
            tundra_card(m)
        }
        if self.active.is_none() && booked == Some(m.read_u16(0x0a26_7dc8)) {
            if let Some(&job) = BOARD[self.rank].iter().find(|j| Some(j.id) == booked) {
                self.active = Some(Active {
                    job,
                    scaled: [false; 2],
                    attack: [0; 2],
                    entered: false,
                });
            }
        }
    }

    pub fn draw(&self, ui: &mut egui::Ui, area: Rect) {
        if !self.near {
            return;
        }
        let scale = area.width() / 480.;
        let rect =
            Rect::from_center_size(area.min + vec2(240., 21.) * scale, vec2(110., 16.) * scale);
        ui.painter()
            .rect_filled(rect, 2. * scale, Color32::from_rgb(29, 40, 47));
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Suzu  /  G-Rank",
            FontId::proportional(11. * scale),
            Color32::from_rgb(255, 223, 139),
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    const CHAR: u32 = 0x09f4_f450;

    fn hall() -> PspMemory {
        let mut m = PspMemory::new();
        m.write_bytes(crate::GUEST_TASK_NAME_ADDR, b"lobby_task.ovl\0");
        m.write_bytes(0x0a05_5ea0, b"P_v00a01");
        m.write_u32(0x08ab_3640, CHAR);
        m.write_u32(0x0a25_dd28, NEXT);
        m.write_u32(0x08ab_ae14, 0x0910_0000);

        m.write_u8(CHAR + 0x5148, 5); // HR 6
        m.write_u16(CHAR + 0x60472, 1);
        m
    }

    #[test]
    fn suzu_requires_hr6_to_spawn_and_open_g_rank() {
        let mut m = hall();
        m.write_u8(CHAR + 0x5148, 4); // HR 5
        m.write_u32(LAYOUT, 0x0103_0711);
        m.write_u32(LAYOUT + 8, ORIGINAL);
        m.write_u32(ORIGINAL + 28, 0x8801_0412);
        m.write_u32(ORIGINAL + 52, 0x0a1a_d740);
        let actor = 0x0a4c_1790;
        m.write_u32(HANDLER, actor);
        m.write_u32(actor, 0x0a1c_a828);
        m.write_u32(actor + 0x410, POSITION);
        m.write_u32(NEXT, 2);
        m.write_u32(NEXT + 12, actor);
        m.write_u32(0x0a26_7d70, 1);
        m.write_u8(PHASE, 3);
        for i in 0..3 {
            m.write_u16(FILES + 2 * i, 4059 + i as u16);
        }
        let mut d = Desk::default();
        d.frame(&mut m);
        assert_eq!(m.read_u32(LAYOUT + 8), ORIGINAL);
        assert!(!d.near);
        assert!(!d.counter);
        assert!(!d.choosing);

        m.write_u8(CHAR + 0x5148, 5); // HR 6
        d.frame(&mut m);
        assert_eq!(m.read_u32(LAYOUT + 8), EXTENDED);
        assert!(d.counter);
        assert!(d.choosing);
    }

    #[test]
    fn all_contracts_have_the_requested_target_count_and_unique_ids() {
        let mut ids = std::collections::HashSet::new();
        for (rank, jobs) in BOARD.into_iter().enumerate() {
            for job in jobs {
                assert!(ids.insert(job.id));
                assert_ne!(job.targets[0], 0);
                assert_eq!(job.targets[1] != 0, rank == 1);
            }
        }
        let mut species = std::collections::HashSet::new();
        for job in BOARD[1] {
            for target in job.targets {
                assert!(
                    species.insert(target),
                    "Duplicate G2 target in {}",
                    job.name
                );
            }
        }
        for id in [7, 15, 18, 24, 25, 41, 60, 61] {
            assert!(BOARD[2].iter().any(|j| j.targets == [id, 0]));
        }
    }

    #[test]
    fn extra_actor_survives_reload_without_replacing_the_original() {
        let mut m = hall();
        m.write_u32(ORIGINAL + 28, 0x8801_0412);
        m.write_u32(ORIGINAL + 52, 0x0a1a_d740);
        for _ in 0..2 {
            m.write_u32(LAYOUT, 0x0103_0711);
            m.write_u32(LAYOUT + 8, ORIGINAL);
            install(&mut m);
            assert_eq!(m.read_u8(LAYOUT + 1), 8);
            assert_eq!(m.read_u32(LAYOUT + 8), EXTENDED);
            assert_eq!(m.read_u32(EXTENDED + 52), 0x0a1a_d740);
            assert_eq!(m.read_u32(EXTENDED + 7 * 28 + 24), POSITION);
            assert_eq!(m.read_u32(POSITION), (-826f32).to_bits());
        }
    }

    #[test]
    fn only_suzu_offers_g_rank_and_the_game_owns_payment_and_cancellation() {
        let mut m = hall();
        let mut d = Desk::default();
        let actor = 0x0a4c_1790;
        m.write_u32(HANDLER, actor);
        m.write_u32(actor, 0x0a1c_a828);
        m.write_u32(actor + 0x410, POSITION);
        m.write_u32(NEXT, 2);
        m.write_u32(0x0a26_7d70, 1);
        m.write_u8(PHASE, 3);
        for i in 0..3 {
            m.write_u16(FILES + 2 * i, 4059 + i as u16);
        }
        d.frame(&mut m);
        assert!(!d.counter);
        m.write_u32(NEXT + 12, actor);
        d.frame(&mut m);
        assert!(d.choosing);
        for (i, jobs) in BOARD.iter().enumerate() {
            assert_eq!(m.read_u8(COUNTS + i as u32), jobs.len() as u8);
            for (j, job) in jobs.iter().enumerate() {
                assert_eq!(m.read_u16(LIST + (202 * i + 2 * j) as u32), job.id);
            }
        }
        m.write_u32(CURSOR, 2);
        d.frame(&mut m);
        m.write_u8(PHASE, 7);
        m.write_u16(0x0a26_7dc8, 10819);
        d.frame(&mut m);
        assert!(d.active.is_none());
        m.write_u16(CHAR + 0x60472, 10819);
        d.frame(&mut m);
        assert!(d.active.is_none());
        m.write_u8(BOOKED, 1);
        d.frame(&mut m);
        m.write_u32(NEXT, 0);
        d.frame(&mut m);
        assert_eq!(m.read_u16(FILES + 4), 4061);
        assert_eq!(d.active.as_ref().unwrap().job.id, 10819);
        m.write_u8(BOOKED, 0);
        d.frame(&mut m);
        assert!(d.active.is_none());
        m.write_u32(NEXT, 2);
        m.write_u8(PHASE, 3);
        d.frame(&mut m);
        assert!(d.choosing);
    }

    #[test]
    fn tundra_preview_keeps_the_language_table_and_adjacent_cards_intact() {
        let mut m = hall();
        let bank = 0x0a42_0070;
        m.write_u32(0x0a26_7ddc, bank);
        m.write_u16(0x0a26_7de8, 4066);
        m.write_u32(bank + 21 * 4, 0x2e50);
        m.write_u32(bank + 22 * 4, 0x3068);
        m.write_u16(bank + 0x2e50 + 28, 10822);
        m.write_u32(bank + 0x304c, 0x3034);
        m.write_u32(bank + 0x3068, 42);
        tundra_card(&mut m);
        assert_eq!(m.read_u16(bank + 0x2e50 + 28), 10722);
        assert_eq!(m.read_u32(bank + 0x304c), 0x3034);
        assert!(matches_at(
            &m,
            bank + m.read_u32(bank + 0x3034),
            b"Icebound Rivals\0"
        ));
        assert_eq!(m.read_u32(bank + 0x3068), 42);
    }

    #[test]
    fn dual_targets_scale_once_and_intruders_keep_their_hp() {
        let mut m = hall();
        let mut a = Active {
            job: BOARD[1][1],
            scaled: [false; 2],
            attack: [0; 2],
            entered: false,
        };
        m.write_bytes(crate::GUEST_TASK_NAME_ADDR, b"game_task.ovl\0");
        m.write_u32(QUEST, 0x80);
        m.write_bytes(QUEST + 4, b"v005");
        m.write_u16(QUEST + 0x9c, a.job.id);
        m.write_u32(0x09fb_e794, 0x0900_0000);
        m.write_u32(0x0900_0008, 0x0920_0000);
        m.write_u32(0x0920_0000, 0x0a1a_5cc8);
        m.write_u32(0x0a1a_5cc8 + 0xa8, 0x088a_58dc);
        m.write_u32(0x088b_6b68, 0x8c42_0008);
        m.write_u32(0x088e_49c8, 0x3042_0008);
        for i in 0..3 {
            let actor = 0x0a50_0000 + i * 0x10000;
            m.write_u32(ACTORS + 4 * i, actor);
            m.write_u8(actor + 0x62, [32, 7, 56][i as usize]);
            m.write_u32(actor + 0x1e0, 3.2f32.to_bits());
            m.write_u32(actor + 0x1e4, 0.75f32.to_bits());
            m.write_u16(actor + 0x288, 4500);
            m.write_u16(actor + 0x246, 4500);
            a.update(&mut m);
            a.update(&mut m);
            assert_eq!(m.read_u16(actor + 0x246), if i == 1 { 4500 } else { 6750 });
            let expected = if i == 1 { 3.2f32 } else { 3.2f32 * 1.2 };
            assert_eq!(m.read_u32(actor + 0x1e0), expected.to_bits());
            assert_eq!(m.read_u32(actor + 0x1e4), 0.75f32.to_bits());
        }
        assert_eq!(m.read_u16(0x0a50_0288), 6750);

        // A later spawn can reuse the same memory address.
        a.job = BOARD[1][6];
        a.scaled = [false; 2];
        a.attack = [0; 2];
        m.write_u32(ACTORS + 4, 0);
        m.write_u16(QUEST + 0x9c, a.job.id);
        for species in a.job.targets {
            let actor = m.read_u32(ACTORS);
            m.write_u8(actor + 0x62, species);
            m.write_u16(actor + 0x288, 5000);
            m.write_u16(actor + 0x246, 5000);
            a.update(&mut m);
            a.update(&mut m);
            assert_eq!(m.read_u16(actor + 0x246), 7500);
        }
    }
    #[test]
    #[ignore = "requires local NPJB40001 system files and Hall RAM capture"]
    fn patched_iso_counter() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
        let bytes = crate::iso_patch::executable(
            std::fs::read(root.join("../extracted/NPJB40001/PSP_GAME/SYSDIR/EBOOT_DEC.BIN"))
                .unwrap(),
        )
        .unwrap();
        let elf = crate::PspElf::parse(&bytes).unwrap();
        let mut cpu = crate::CpuState::new();
        let mut m = PspMemory::new();
        m.write_bytes(
            psp_hle::memory::RAM_BASE,
            &std::fs::read(root.join("bed-trace-live/guest.bin")).unwrap(),
        );
        cpu.load_elf(&elf, &mut m);
        assert!(native(&m));
        assert_eq!(cpu.nid_map[&0x089659c8], 0x289d82fe);
        let mut tick = |m: &mut PspMemory| {
            cpu.gpr[4] = 0x04000000;
            cpu.gpr[5] = 512;
            cpu.gpr[6] = 3;
            cpu.pc = 0x08876784;
            cpu.gpr[29] = 0x0bff0000;
            for _ in 0..150000 {
                if cpu.pc == 0x089659c8 {
                    return;
                }
                psp_hle::interp::step(&mut cpu, m);
            }
            panic!("display did not return, pc={:08x}", cpu.pc);
        };
        m.write_u32(0x08ab3640, CHAR);
        m.write_u8(CHAR + 0x5148, 5);
        m.write_bytes(0x0a055ea0, b"P_v00a01");
        m.write_u32(NEXT - 4, NEXT);
        m.write_u32(NEXT, 0);
        m.write_u8(BOOKED, 0);
        tick(&mut m);
        assert_eq!(m.read_u8(LAYOUT + 1), 8);
        let pos = m.read_u32(m.read_u32(LAYOUT + 8) + 7 * 28 + 24);
        assert_eq!(m.read_u32(pos), (-826f32).to_bits());
        let npc = 0x0a4c1790;
        m.write_u32(HANDLER, npc);
        m.write_u32(npc, 0x0a1ca828);
        m.write_u32(npc + 0x410, pos);
        m.write_u32(NEXT + 12, npc);
        m.write_u32(NEXT, 2);
        m.write_u32(0x0a267d70, 1);
        m.write_u8(PHASE, 3);
        tick(&mut m);
        assert_eq!(m.read_u32(0x0a0b3fac), 0x24150003);
        // Execute the game's mode-1 row loop, skipping the GE submissions.
        let mut draw = crate::CpuState::new();
        draw.load_elf(&elf, &mut PspMemory::new());
        draw.pc = 0x0a0b3f4c;
        draw.gpr[4] = 1;
        draw.gpr[19] = 0x0a267d6c;
        draw.gpr[29] = 0x0bfe0000;
        let mut rows = vec![];
        for _ in 0..1000 {
            match draw.pc {
                0x0a0b3f1c => break,
                0x0a0b3140 => {
                    rows.push(draw.gpr[5]);
                    draw.pc = draw.gpr[31];
                }
                _ => psp_hle::interp::step(&mut draw, &mut m),
            }
        }
        assert_eq!(rows, [0, 1, 2]);
        let base = 0x096fe9c4u32;
        for (i, jobs) in BOARD.iter().enumerate() {
            let ptr = base.wrapping_add(m.read_u32(base + 4 * (0x1bb + i as u32)));
            draw.pc = 0x0a09c680;
            draw.gpr[4] = m.read_u32(0x0a25dd28);
            draw.gpr[5] = 0x1bb + i as u32;
            draw.gpr[31] = 0x08804000;
            for _ in 0..5000 {
                if draw.pc == 0x08804000 {
                    break;
                }
                psp_hle::interp::step(&mut draw, &mut m);
            }
            assert_eq!(draw.gpr[2], ptr);
            assert!(matches_at(
                &m,
                ptr,
                ["G1 Single\0", "G2 Dual\0", "G3 Special\0"][i].as_bytes()
            ));
            assert_eq!(m.read_u8(COUNTS + i as u32), jobs.len() as u8);
            for (j, job) in jobs.iter().enumerate() {
                assert_eq!(m.read_u16(LIST + 202 * i as u32 + 2 * j as u32), job.id);
            }
        }
        m.write_u32(CURSOR, 1);
        tick(&mut m);
        m.write_u8(PHASE, 7);
        m.write_u16(0x0a267dc8, 10814);
        m.write_u16(CHAR + 0x60472, 10814);
        m.write_u8(BOOKED, 1);
        tick(&mut m);
        assert_eq!(m.read_u32(0x0a0b3fac), 0x24150007);
        assert_eq!(m.read_u32(base + 4 * 0x1bb), 0x5452);
        m.write_u32(NEXT, 0);
        tick(&mut m);
        assert_eq!(m.read_u16(FILES), 4059);
        m.write_bytes(crate::GUEST_TASK_NAME_ADDR, b"game_task.ovl\0");
        m.write_u32(QUEST, 0x80);
        m.write_bytes(QUEST + 4, b"v005");
        m.write_u16(QUEST + 0x9c, 10814);
        m.write_u32(0x09fbe794, 0x09000000);
        m.write_bytes(0x09000000, &[0; 32]);
        m.write_u32(0x09000008, 0x09200000);
        m.write_u32(0x09200000, 0x0a1a5cc8);
        m.write_u16(0x09200060, 0);
        m.write_u32(0x0a1a5cc8 + 0xa8, 0x088a58dc);
        m.write_bytes(ACTORS, &[0; 80]);
        for i in 0..3 {
            let actor = 0x0a500000 + i * 0x10000;
            m.write_u32(ACTORS + 4 * i, actor);
            m.write_u8(actor + 0x62, [32, 7, 56][i as usize]);
            m.write_u32(actor + 0x1e0, 3.2f32.to_bits());
            m.write_u32(actor + 0x1e4, 0.75f32.to_bits());
            m.write_u16(actor + 0x288, 4500);
            m.write_u16(actor + 0x246, 4500);
            tick(&mut m);
            m.write_u32(actor + 0x1e0, 3.2f32.to_bits());
            tick(&mut m);
            tick(&mut m);
            assert_eq!(m.read_u16(actor + 0x246), if i == 1 { 4500 } else { 6750 });
            let expected = if i == 1 { 3.2f32 } else { 3.2f32 * 1.2 };
            assert_eq!(m.read_u32(actor + 0x1e0), expected.to_bits());
            assert_eq!(m.read_u32(actor + 0x1e4), 0.75f32.to_bits());
        }

        let manager = 0x09fb2ca0;
        m.write_u32(0x09fbe874, manager);
        m.write_u32(manager + 16, manager + 20);
        m.write_u32(manager + 0x34, 3);
        m.write_u32(manager + 0x58, 1);
        m.write_u32(manager + 0x5c, 120);
        tick(&mut m);
        assert_eq!(m.read_u8(STATUS + 8), 0);
        m.write_u32(manager + 0x58, 2);
        tick(&mut m);
        assert_eq!(m.read_u8(STATUS + 8), 1);
        assert_eq!(m.read_u32(manager + 0x5c), 120);
        assert_ne!(m.read_u32(0x04000000 + (6 * 512 + 176) * 4), 0);
        let prompt = crate::quest_actions::ReturnPrompt::default();
        prompt.forward_touch(&mut m, true);
        prompt.request();
        prompt.forward_touch(&mut m, true);
        tick(&mut m);
        assert_eq!(m.read_u32(manager + 0x5c), 1);
        assert_eq!(m.read_u8(STATUS + 8), 0);

        m.write_u32(manager + 0x5c, 120);
        tick(&mut m);
        let mut pad = crate::CpuState::new();
        pad.load_elf(&elf, &mut PspMemory::new());
        pad.ctrl_buttons = 1;
        pad.gpr[29] = 0x0bfd0000;
        pad.gpr[4] = 0x0bfc0000;
        pad.gpr[5] = 1;
        pad.gpr[31] = 0x08804000;
        pad.pc = 0x08803e00;
        for _ in 0..500 {
            if pad.pc == 0x08804000 {
                break;
            }
            psp_hle::interp::step(&mut pad, &mut m);
        }
        assert_eq!(pad.pc, 0x08804000);
        assert_eq!(m.read_u8(STATUS + 9), 1);
        assert_eq!(m.read_u32(0x0bfc0004) & 1, 0);
        tick(&mut m);
        assert_eq!(m.read_u32(manager + 0x5c), 1);
    }
}
