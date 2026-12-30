//! Offline Gathering Hall receptionist. The game owns departure, rewards and saving.
use crate::dev_play::{self, matches_at};
use eframe::egui::{self, vec2, Align2, Color32, FontId, Rect, Stroke};
use psp_hle::memory::PspMemory;

const MONEY: u32 = 0x09fa_c8d4;
const QUEST: u32 = 0x08a3_a630;
const ACTORS: u32 = 0x0a1b_0ae0;
const RANKS: [&str; 3] = ["G1  Single", "G2  Dual", "G3  Special"];

#[derive(Clone, Copy)]
struct Job {
    id: u16,
    name: &'static str,
    targets: [u8; 2],
    fee: u32,
}

const fn job(id: u16, name: &'static str, first: u8, second: u8, fee: u32) -> Job {
    Job {
        id,
        name,
        targets: [first, second],
        fee,
    }
}

// NPJB40001 Hall quest IDs, objectives and fees checked against the loaded v005 headers.
const BOARD: [&[Job]; 3] = [
    &[
        job(10817, "Zinogre", 40, 0, 800),
        job(10818, "Tigrex", 58, 0, 900),
        job(10802, "Duramboros", 46, 0, 850),
        job(10807, "Diablos", 6, 0, 900),
        job(10808, "Black Diablos", 20, 0, 950),
        job(10820, "Glacial Agnaktor", 57, 0, 900),
        job(10816, "Deviljho", 7, 0, 1000),
    ],
    &[
        job(10722, "Barioth + Jade Barroth", 5, 54, 1000),
        job(10814, "Green Nargacuga + Purple Ludroth", 32, 56, 1050),
        job(10803, "Nargacuga + Duramboros", 59, 46, 1200),
        job(10815, "Rathalos + Rathian", 2, 1, 1250),
        job(10811, "Sand Barioth + Black Diablos", 53, 20, 1300),
        job(10821, "Baleful Gigginox + Glacial Agnaktor", 52, 57, 1200),
        job(10825, "Steel Uragaan + Black Tigrex", 55, 23, 1350),
    ],
    &[
        job(10805, "Silver Rathalos", 18, 0, 900),
        job(10804, "Gold Rathian", 15, 0, 800),
        job(10836, "Akantor", 60, 0, 3200),
        job(10837, "Ukanlos", 61, 0, 3200),
        job(10839, "Jhen Mohran", 25, 0, 2000),
        job(10840, "Amatsu", 41, 0, 3000),
        job(10838, "Alatreon", 24, 0, 3200),
        job(10819, "Deviljho", 7, 0, 1000),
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

#[derive(Default)]
pub struct Desk {
    visible: bool,
    pub open: bool,
    rank: usize,
    row: usize,
    previous: u32,
    release: bool,
    accept: bool,
    balance: u32,
    booked: bool,
    active: Option<Active>,
}

impl Desk {
    pub fn rank(&self) -> Option<usize> {
        self.active
            .as_ref()
            .filter(|a| a.entered)
            .map(|_| self.rank + 1)
    }

    pub fn frame(&mut self, m: &mut PspMemory, eligible: bool, buttons: u32) -> bool {
        let pressed = buttons & !self.previous;
        self.previous = buttons;
        let hall = dev_play::idle_lobby(m, b"P_v00a01");
        if let Some(active) = &mut self.active {
            active.update(m);
            if (active.entered && matches_at(m, crate::GUEST_TASK_NAME_ADDR, b"lobby_task.ovl\0"))
                || hall.is_some()
            {
                self.active = None;
            }
        }
        self.visible = eligible && hall.is_some() && self.active.is_none();
        if !self.visible {
            self.open = false;
            self.accept = false;
        }
        if self.release {
            self.release = buttons != 0;
            return self.release;
        }
        if !self.visible {
            return false;
        }
        let state = hall.unwrap();
        self.balance = m.read_u32(MONEY);
        self.booked = m.read_u16(state.0 + 0x60472) != 1;
        if !self.open {
            self.open = pressed & 1 != 0;
            return self.open;
        }
        if pressed & (1 | 0x4000) != 0 {
            self.open = false;
            self.release = true;
            self.accept = false;
            return true;
        }
        if pressed & 0xa0 != 0 {
            self.rank = (self.rank + if pressed & 0x20 != 0 { 1 } else { 2 }) % 3;
            self.row = 0;
        }
        if pressed & 0x50 != 0 {
            let count = BOARD[self.rank].len();
            self.row = (self.row + if pressed & 0x40 != 0 { 1 } else { count - 1 }) % count;
        }
        let selected = BOARD[self.rank][self.row];
        if (std::mem::take(&mut self.accept) || pressed & 0x2000 != 0)
            && !self.booked
            && (selected.fee..=9_999_999).contains(&self.balance)
        {
            m.write_u32(MONEY, self.balance - selected.fee);
            dev_play::depart(m, state, selected.id);
            self.active = Some(Active {
                job: selected,
                scaled: [false; 2],
                entered: false,
            });
            self.visible = false;
            self.open = false;
            self.release = true;
        }
        true
    }
}

const GOLD: Color32 = Color32::from_rgb(255, 209, 123);
const PAPER: Color32 = Color32::from_rgb(250, 242, 217);
const INK: Color32 = Color32::from_rgb(22, 28, 37);
const TEAL: Color32 = Color32::from_rgb(29, 97, 95);

fn suzu(p: &egui::Painter, rect: Rect) {
    // Original pixel portrait for the Hall attendant.
    let unit = rect.width() / 16.;
    for (y, line) in [
        "......rrr.......",
        "....rrrrrrr.....",
        "...rrrgggrrr....",
        "..rrgggrgggrr...",
        "..ggbbbbbbbgg...",
        "..bbbbsbsbbbbg..",
        "..bbsssssssbbgg.",
        ".bbbsbsssbssbbr.",
        ".bbbsbsssbssbb..",
        ".bbbssssssssbb..",
        "..bbbssrrssbb...",
        "..bbbtsssstbb...",
        "...tttgswgttt...",
        "..ttwttgwttwtt..",
        ".tttwwtgttwwttt.",
        ".ttttwgggwwtttt.",
    ]
    .iter()
    .enumerate()
    {
        for (x, c) in line.bytes().enumerate() {
            let color = match c {
                b'b' => Color32::from_rgb(54, 35, 46),
                b'r' => Color32::from_rgb(207, 66, 60),
                b'g' => GOLD,
                b's' => Color32::from_rgb(255, 198, 154),
                b'w' => PAPER,
                b't' => Color32::from_rgb(58, 159, 147),
                _ => continue,
            };
            let at = rect.min + vec2(x as f32, y as f32) * unit;
            p.rect_filled(
                Rect::from_min_size(at, vec2(unit + 0.3, unit + 0.3)),
                0.,
                color,
            );
        }
    }
}

impl Desk {
    pub fn draw(&mut self, ui: &mut egui::Ui, area: Rect) {
        if !self.visible {
            return;
        }
        let p = ui.painter();
        let scale = (area.width() / 700.).min(area.height() / 400.).min(1.7);
        if !self.open {
            let size = vec2(164., 44.) * scale;
            let r = Rect::from_center_size(area.center_top() + vec2(0., 31. * scale), size);
            p.rect_filled(r, 8., INK);
            suzu(
                p,
                Rect::from_min_size(r.min + vec2(4., 2.) * scale, vec2(40., 40.) * scale),
            );
            p.text(
                r.min + vec2(49., 14.) * scale,
                Align2::LEFT_CENTER,
                "Suzu  /  G-Rank",
                FontId::proportional(14. * scale),
                GOLD,
            );
            p.text(
                r.min + vec2(49., 31.) * scale,
                Align2::LEFT_CENTER,
                if cfg!(target_os = "android") {
                    "Tap to talk"
                } else {
                    "Talk  [Select]"
                },
                FontId::proportional(12. * scale),
                PAPER,
            );
            if ui
                .interact(r, ui.id().with("suzu"), egui::Sense::click())
                .clicked()
            {
                self.open = true;
            }
            return;
        }
        let frame = Rect::from_center_size(area.center(), vec2(660., 376.) * scale);
        let at = |x, y| frame.min + vec2(x, y) * scale;
        let rect = |x, y, w, h| Rect::from_min_size(at(x, y), vec2(w, h) * scale);
        let label = |x, y, t: &str, size, color| {
            p.text(
                at(x, y),
                Align2::LEFT_CENTER,
                t,
                FontId::proportional(size * scale),
                color,
            );
        };
        let button = |r: Rect, t: &str, selected: bool| {
            let response = ui.interact(r, ui.id().with(("guild", t)), egui::Sense::click());
            let fill = if selected {
                TEAL
            } else if response.hovered() {
                Color32::from_rgb(65, 72, 81)
            } else {
                Color32::from_rgb(40, 49, 62)
            };
            p.rect_filled(r, 5., fill);
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                t,
                FontId::proportional(15. * scale),
                if selected { GOLD } else { PAPER },
            );
            response.clicked()
        };
        p.rect_filled(area, 0., Color32::from_black_alpha(166));
        p.rect_filled(frame, 12., INK);
        p.line_segment([at(18., 70.), at(642., 70.)], Stroke::new(1_f32, GOLD));
        suzu(p, rect(14., 5., 60., 60.));
        label(84., 22., "Suzu  /  G-Rank receptionist", 19., GOLD);
        label(84., 47., "Which hunt shall I arrange for you?", 14., PAPER);
        if button(rect(554., 15., 88., 40.), "Close", false) {
            self.open = false;
            self.release = true;
            return;
        }
        for (i, title) in RANKS.iter().enumerate() {
            if button(
                rect(18. + i as f32 * 110., 81., 106., 35.),
                title,
                self.rank == i,
            ) {
                self.rank = i;
                self.row = 0;
            }
        }
        let step = 245.0 / BOARD[self.rank].len() as f32;
        for (i, q) in BOARD[self.rank].iter().enumerate() {
            if button(
                rect(18., 122. + i as f32 * step, 326., step - 3.),
                q.name,
                self.row == i,
            ) {
                self.row = i;
            }
        }
        let q = BOARD[self.rank][self.row];
        let goal = match q.id {
            10839 => "Slay or repel",
            10836..=10840 => "Slay",
            _ => "Hunt",
        };
        label(366., 99., goal, 16., GOLD);
        if let Some((first, second)) = q.name.split_once(" + ") {
            label(366., 122., first, 15., PAPER);
            label(366., 141., second, 15., PAPER);
        } else {
            label(366., 129., q.name, 15., PAPER);
        }
        label(366., 164., "Target health   150%", 15., PAPER);
        label(
            366.,
            189.,
            if q.id == 10839 {
                "Time limit   30 min"
            } else {
                "Time limit   50 min"
            },
            15.,
            PAPER,
        );
        label(
            366.,
            214.,
            &format!("Reward   {} z", q.fee * 12),
            15.,
            PAPER,
        );
        label(
            366.,
            239.,
            &format!("Contract fee   {} z", q.fee),
            15.,
            PAPER,
        );
        label(
            366.,
            264.,
            &format!("On hand   {} z", self.balance),
            15.,
            PAPER,
        );
        let reason = if self.booked {
            Some("Cancel your current quest first.")
        } else if self.balance < q.fee {
            Some("You need more zenny.")
        } else {
            None
        };
        label(
            366.,
            294.,
            reason.unwrap_or("Solo hunt using your current save."),
            14.,
            GOLD,
        );
        if reason.is_none() && button(rect(366., 316., 276., 44.), "Accept and depart", true) {
            self.accept = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;
    const CHAR: u32 = 0x09f4_f450;
    const NEXT: u32 = 0x0a25_dd2c;
    fn hall() -> PspMemory {
        let mut m = PspMemory::new();
        m.write_bytes(crate::GUEST_TASK_NAME_ADDR, b"lobby_task.ovl\0");
        m.write_bytes(0x0a05_5ea0, b"P_v00a01");
        m.write_u32(0x08ab_3640, CHAR);
        m.write_u32(0x0a25_dd28, NEXT);
        m.write_u32(0x08ab_ae14, 0x0910_0000);
        m.write_u32(MONEY, 5000);
        m.write_u16(CHAR + 0x60472, 1);
        m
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
    fn desk_requires_idle_hall_and_never_replaces_another_booking() {
        let mut m = hall();
        let mut d = Desk::default();
        assert!(!d.frame(&mut m, false, 1));
        m.write_bytes(0x0a05_5ea0, b"P_v00a00");
        d.frame(&mut m, true, 0);
        assert!(!d.frame(&mut m, true, 1));
        m.write_bytes(0x0a05_5ea0, b"P_v00a01");
        m.write_u32(NEXT, 12);
        assert!(!d.frame(&mut m, true, 0));
        assert!(!d.visible);
        m.write_u32(NEXT, 0);
        m.write_u16(CHAR + 0x60472, 10840);
        for key in [1, 0, 0x2000, 0] {
            assert!(d.frame(&mut m, true, key));
        }
        assert_eq!(m.read_u32(MONEY), 5000);
        assert_eq!(m.read_u16(CHAR + 0x60472), 10840);
        m.write_u16(CHAR + 0x60472, 1);
        m.write_u32(MONEY, 10);
        d.frame(&mut m, true, 0x2000);
        assert_eq!(m.read_u32(NEXT), 0);
        assert_eq!(m.read_u32(MONEY), 10);
    }

    #[test]
    fn controller_accepts_once_and_releases_guest_input() {
        let mut m = hall();
        let mut d = Desk::default();
        for key in [1, 0, 0x80, 0, 0x40, 0, 0x2000, 0x2000] {
            assert!(d.frame(&mut m, true, key));
        }
        assert_eq!(m.read_u32(MONEY), 4200);
        assert_eq!(m.read_u16(CHAR + 0x60472), 10804);
        assert_eq!(m.read_u32(NEXT), 30);
        assert!(!d.frame(&mut m, false, 0));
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

    #[test]
    fn controller_wraps_to_g3_deviljho_and_charges_once() {
        let mut m = hall();
        let mut d = Desk::default();
        for key in [1, 0, 0x80, 0, 0x10, 0, 0x2000, 0x2000] {
            assert!(d.frame(&mut m, true, key));
        }
        assert_eq!(m.read_u16(CHAR + 0x60472), 10819);
        assert_eq!(m.read_u32(MONEY), 4000);
    }

    #[test]
    fn tap_portrait_rank_row_and_depart() {
        assert_eq!(tap_g3_row(178.), 10804);
        assert_eq!(tap_g3_row(362.), 10819);
    }

    fn tap_g3_row(y: f32) -> u16 {
        let mut m = hall();
        let mut d = Desk::default();
        d.frame(&mut m, true, 0);
        let ctx = egui::Context::default();
        let area = Rect::from_min_size(pos2(0., 0.), vec2(700., 400.));
        for pos in [
            pos2(350., 31.),
            pos2(300., 110.),
            pos2(160., y),
            pos2(520., 345.),
        ] {
            for down in [None, Some(true), Some(false)] {
                let mut input = egui::RawInput {
                    screen_rect: Some(area),
                    ..Default::default()
                };
                input.events.push(egui::Event::PointerMoved(pos));
                if let Some(pressed) = down {
                    input.events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    });
                }
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| d.draw(ui, area));
                });
                d.frame(&mut m, true, 0);
            }
        }
        m.read_u16(CHAR + 0x60472)
    }
}
