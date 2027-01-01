//! Offline Gathering Hall receptionist. The game owns departure, rewards and saving.
use crate::dev_play::matches_at;
use eframe::egui::{self, vec2, Align2, Color32, FontId, Rect};
use psp_hle::memory::PspMemory;

const QUEST: u32 = 0x08a3_a630;
const ACTORS: u32 = 0x0a1b_0ae0;
const RANKS: [&str; 3] = ["G1  Single", "G2  Dual", "G3  Special"];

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
    entered: bool,
}

impl Active {
    fn update(&mut self, m: &mut PspMemory) {
        if !matches_at(m, crate::GUEST_TASK_NAME_ADDR, b"game_task.ovl\0") {
            return;
        }
        self.entered = true;
        if self.scaled[0] && (self.job.targets[1] == 0 || self.scaled[1]) {
            return;
        }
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
            let Some(index) = (0..2).find(|&i| self.job.targets[i] == species && !self.scaled[i])
            else {
                continue;
            };
            let max = m.read_u16(actor + 0x288);
            if max == 0 || max > i16::MAX as u16 || m.read_u16(actor + 0x246) != max {
                continue;
            }
            let raised = (max + max / 2).min(i16::MAX as u16);
            m.write_u16(actor + 0x288, raised);
            m.write_u16(actor + 0x246, raised);
            self.scaled[index] = true;
        }
    }
}

// Offline Hall layout for NPJB40001. Keep the village and other stages' tables
// intact. Keep the table above the Charge Blade code and outside volatile RAM.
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
    near: bool,
    counter: bool,
    choosing: bool,
    rank: usize,
    active: Option<Active>,
}

impl Desk {
    pub fn rank(&self) -> Option<usize> {
        self.active
            .as_ref()
            .filter(|a| a.entered)
            .map(|_| self.rank + 1)
    }

    pub fn frame(&mut self, m: &mut PspMemory) {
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
                    entered: false,
                });
            }
        }
    }

    pub fn draw(&self, ui: &mut egui::Ui, area: Rect) {
        if !self.near && !self.choosing {
            return;
        }
        let scale = area.width() / 480.;
        let label = |x: f32, y: f32, w: f32, text: &str, highlight: bool| {
            let rect = Rect::from_center_size(
                area.min + vec2(x * scale, y * scale),
                vec2(w * scale, 16. * scale),
            );
            let fg = if highlight {
                Color32::from_rgb(255, 223, 139)
            } else {
                Color32::WHITE
            };
            ui.painter()
                .rect_filled(rect, 2. * scale, Color32::from_rgb(29, 40, 47));
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(11. * scale),
                fg,
            );
        };
        if self.near {
            label(240., 21., 110., "Suzu  /  G-Rank", true);
        }
        if self.choosing {
            for (i, title) in RANKS.iter().enumerate() {
                let active = i == self.rank;
                label(
                    if active { 342. } else { 366. },
                    16. + 38. * i as f32,
                    158.,
                    title,
                    active,
                );
            }
        }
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
            m.write_u16(actor + 0x288, 4500);
            m.write_u16(actor + 0x246, 4500);
            a.update(&mut m);
            a.update(&mut m);
            assert_eq!(m.read_u16(actor + 0x246), if i == 1 { 4500 } else { 6750 });
        }
        assert_eq!(m.read_u16(0x0a50_0288), 6750);

        // A later spawn can reuse the same memory address.
        a.job = BOARD[1][6];
        a.scaled = [false; 2];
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
}
