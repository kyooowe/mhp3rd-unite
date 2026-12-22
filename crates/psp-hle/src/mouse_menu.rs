use crate::memory::PspMemory;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Start,
    Box,
    Interaction,
}

pub fn active(mem: &PspMemory) -> Option<Menu> {
    let task = 0x0a05_e620;
    if mem.read_slice(task, 15) == Some(b"lobby_task.ovl\0") {
        let state = mem.read_u32(0x0a25_dd28);
        if state == 0x0a25_dd2c {
            return match mem.read_u32(state) {
                12 => Some(Menu::Start),
                25 => Some(Menu::Box),
                _ => None,
            };
        }
    } else if mem.read_slice(task, 14) == Some(b"game_task.ovl\0") {
        let menu = mem.read_u32(0x09ff_53b0);
        if menu == 0x09ff_53b4 {
            if mem.read_u8(menu + 0x18) != 0 {
                return Some(Menu::Interaction);
            }
            if mem.read_u8(menu + 4) == 1 {
                return Some(Menu::Start);
            }
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rows {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub step: i32,
    pub count: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpringAction {
    Change,
    Soak,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MenuCues {
    pub beacon: bool,
    pub hot_spring: bool,
    pub spring_action: Option<SpringAction>,
    spring_candidate: Option<SpringAction>,
    pub lobby_circle: bool,
    circle_candidate: bool,
    pub rows: Option<Rows>,
    pub selected: i32,
    pub page_arrows: Option<[i32; 2]>,
    pub value_arrows: Option<[i32; 2]>,
    pub grid: Option<[i32; 2]>,
    pub supply: Option<[i32; 2]>,
    pub source_slot: Option<[i32; 2]>,
    pub box_result: bool,
    dividers: [(i32, i32, i32); 24],
    len: usize,
    arrow: Option<(i32, i32)>,
}

impl MenuCues {
    // NPJB40001 Map Zoom / Beacon ribbon. The cap precedes the stretched
    // background, text and two button glyphs in the same display list.
    pub(crate) fn touch_shortcut(
        &mut self, mem: &PspMemory, prim: u32, rect: [f32; 4], uv: [f32; 4],
    ) -> bool {
        let in_lobby = mem.read_slice(0x0a05_e620, 15) == Some(b"lobby_task.ovl\0");
        // Both standing actions use Square. Check the hall, ribbon and button
        // together so unrelated village prompts keep their own controls.
        if prim == 4 && rect[0] == 0. && rect[1] == 6. && rect[3] == 22.
            && uv == [53., 112., 54., 128.]
        {
            self.circle_candidate = in_lobby && !self.hot_spring;
            self.spring_candidate = if in_lobby
                && mem.read_slice(0x0a05_5ea0, 8) == Some(b"P_v00a01")
            {
                match rect[2] {
                    130. => Some(SpringAction::Change),
                    200. => Some(SpringAction::Soak),
                    _ => None,
                }
            } else { None };
        }
        if prim == 6 && rect == [4., 7., 18., 21.] && uv == [174., 1., 188., 15.] {
            self.spring_action = self.spring_candidate.take();
        }
        // Detect Circle (Confirm/Interact/Enter/Exit) prompts in lobby_task.ovl:
        // either on the top-left ribbon ([129,1,143,15]) or floating near center ([0,0,16,16]).
        if in_lobby && !self.hot_spring && matches!(prim, 4 | 6) {
            let circle_uv = matches!(uv, [0., 0., 16., 16.] | [129., 1., 143., 15.]);
            if circle_uv {
                if rect == [4., 7., 18., 21.] && self.circle_candidate {
                    self.lobby_circle = true;
                    self.circle_candidate = false;
                } else if rect[0] >= 120. && rect[2] <= 360. && rect[1] >= 40. && rect[3] <= 230. {
                    self.lobby_circle = true;
                }
            }
        }
        // The seated lobby prompt has two rows, each 144 guest pixels wide.
        // Standing and other nearby interactions use a different width.
        if prim == 4 && rect == [0., 6., 144., 22.] && uv == [53., 112., 54., 128.] {
            self.hot_spring = mem.read_slice(0x0a05_e620, 15) == Some(b"lobby_task.ovl\0");
            return self.hot_spring;
        }
        if self.hot_spring {
            let [x, y, right, bottom] = rect;
            if prim == 4 && (y == 6. || y == 22.) && bottom == y + 16. {
                return (x == 0. && right == 144. && uv == [53., 112., 54., 128.])
                    || (x == 144. && right == 152. && uv == [54., 112., 62., 128.])
                    || (x == 120. && right == 149. && uv == [63., 112., 92., 128.]);
            }
            if prim == 6 {
                let text = (y == 8. && (20.0..=69.0).contains(&x))
                    || (y == 24. && (62.0..=111.0).contains(&x));
                return (text && right == x + 6. && bottom == y + 13.
                    && uv[2] - uv[0] == 14. && uv[3] - uv[1] == 17.)
                    || (rect == [4., 7., 18., 21.] && uv == [174., 1., 188., 15.])
                    || (rect == [5., 23., 20., 38.] && uv == [144., 16., 159., 31.])
                    || (rect == [19., 23., 33., 37.] && uv == [159., 1., 173., 15.])
                    || (rect == [33., 23., 47., 37.] && uv == [144., 1., 158., 15.])
                    || (rect == [47., 23., 61., 37.] && uv == [129., 1., 143., 15.]);
            }
        }
        if prim == 4 && rect == [312., 255., 326., 271.] && uv == [97., 201., 111., 217.] {
            self.beacon = mem.read_slice(0x0a05_e620, 14) == Some(b"game_task.ovl\0")
                && active(mem) == Some(Menu::Start);
            return self.beacon;
        }
        if !self.beacon {
            return false;
        }
        match prim {
            4 => rect == [326., 255., 483., 271.] && uv == [111., 201., 112., 217.],
            6 => {
                let [x, y, right, bottom] = rect;
                (y == 257. && bottom == 270. && right == x + 6. && (340.0..=473.0).contains(&x)
                    && uv[2] - uv[0] == 14. && uv[3] - uv[1] == 17.)
                    || (rect == [325., 256., 339., 270.] && uv == [174., 1., 188., 15.])
                    || (rect == [423., 256., 437., 270.] && uv == [159., 1., 173., 15.])
            }
            _ => false,
        }
    }

    // The active list has a pulsing highlight. Inactive parents use another
    // atlas tile. Reconstruct row bounds from dividers, including submenus.
    pub(crate) fn observe(&mut self, [x, y, r, b]: [i32; 4], uv: [i32; 4]) {
        match uv {
            [81, 18, 82, 19] if b == y + 1 && self.len < self.dividers.len() => {
                self.dividers[self.len] = (x, y, r);
                self.len += 1;
            }
            [14, 99, 15, 100] if b > y && r > x => {
                let step = b - y + 1;
                let has = |line| self.dividers[..self.len].contains(&(x, line, r));
                let mut top = y;
                while has(top - 1) {
                    top -= step;
                }
                let mut bottom = b;
                while has(bottom) {
                    bottom += step;
                }
                let count = (bottom + 1 - top) / step;
                if count > 1 {
                    self.rows = Some(Rows {
                        left: x,
                        top,
                        right: r,
                        step,
                        count,
                    });
                    self.selected = (y - top) / step;
                }
            }
            [114, 17, 121, 28] if r > x => self.arrow = Some((x, y)),
            [114, 17, 121, 28] if r < x => {
                if let Some((left, ay)) = self.arrow.take() {
                    if ay == y && x > left {
                        if y == 30 {
                            self.page_arrows = Some([left, x]);
                        } else if x == 464 && y >= 43 {
                            self.value_arrows = Some([left, x]);
                        }
                    }
                }
            }
            [181, 45, 191, 66]
                if r == x + 10
                    && b == y + 21
                    && (255..=437).contains(&x)
                    && (37..=117).contains(&y)
                    && (x - 255) % 26 == 0
                    && (y - 37) % 20 == 0 =>
            {
                self.supply = Some([(x - 255) / 26, (y - 37) / 20]);
            }
            [148, 98, 157, 116] | [243, 1, 252, 19]
                if r == x + 9
                    && b == y + 18
                    && (247..=445).contains(&x)
                    && (37..=190).contains(&y)
                    && (x - 247) % 22 == 0
                    && (y - 37) % 17 == 0 =>
            {
                let slot = [(x - 247) / 22, (y - 37) / 17];
                if uv[0] == 148 {
                    self.grid = Some(slot);
                } else {
                    self.source_slot = Some(slot);
                }
            }
            [0, 0, 222, 56] if [x, y, r, b] == [8, 114, 230, 170] => self.box_result = true,
            _ => {}
        }
    }
}

// NPJB-40001 stores focus separately from inventory and option values.
// Only move it when the active screen and its drawn highlight agree with RAM.
// A click still waits for the game to draw the destination before confirming.
pub fn focus_row(mem: &mut PspMemory, menu: Menu, rows: Rows, current: i32, target: i32) -> bool {
    if !(0..rows.count).contains(&target) || rows.step != 17 || active(mem) != Some(menu) {
        return false;
    }
    let address = match (menu, rows.left, rows.top, rows.right, rows.count) {
        (Menu::Start, 347, 43, 466, 6 | 7) => 0x09ff_53bf,
        (Menu::Start, 258, 43, 466, 12) => 0x09ff_586e,
        (Menu::Start, 217, 94, 334, 4) => 0x09ff_53c1,
        (Menu::Box, 9, 22, 157, 7) => 0x0a26_a6d2,
        (Menu::Box, 303, 43, 466, 8) => 0x0a26_a6e6,
        _ => return false,
    };
    if mem.read_u8(address) as i32 != current {
        return false;
    }
    mem.write_u8(address, target as u8);
    true
}

pub fn focus_slot(mem: &mut PspMemory, menu: Menu, from: [i32; 2], to: [i32; 2]) -> bool {
    if active(mem) != Some(menu) {
        return false;
    }
    let [x, y] = to;
    match menu {
        Menu::Interaction if (0..8).contains(&x) && (0..5).contains(&y) => {
            let at = 0x09fb_4bec;
            if from != [mem.read_u8(at) as i32, mem.read_u8(at + 1) as i32] {
                return false;
            }
            mem.write_u8(at, x as u8);
            mem.write_u8(at + 1, y as u8);
        }
        Menu::Box if (0..10).contains(&x) && (0..10).contains(&y) => {
            let at = 0x0a26_a6e0;
            let index = mem.read_u16(at) as i32;
            if index >= 1000 || from != [index % 10, index / 10 % 10] {
                return false;
            }
            mem.write_u16(at, (index / 100 * 100 + y * 10 + x) as u16);
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_drawn_rows_and_ignores_the_inactive_parent() {
        let mut c = MenuCues::default();
        for y in [59, 76, 93, 110, 127] {
            c.observe([347, y, 466, y + 1], [81, 18, 82, 19]);
        }
        c.observe([347, 60, 466, 76], [17, 99, 18, 100]);
        assert!(c.rows.is_none());
        c.observe([347, 77, 466, 93], [14, 99, 15, 100]);
        assert_eq!(c.rows.unwrap().count, 6);
        assert_eq!(c.selected, 2);
        c.observe([247, 37, 256, 55], [148, 98, 157, 116]);
        c.observe([265, 37, 256, 55], [148, 98, 157, 116]);
        assert_eq!(c.grid, Some([0, 0]));
    }

    #[test]
    fn standing_spring_actions_require_hall_and_square() {
        let mut m = PspMemory::default();
        m.write_bytes(0x0a05_e620, b"lobby_task.ovl\0");
        for (stage, width, action) in [
            (b"P_v00a00", 130., None),
            (b"P_v00a01", 130., Some(SpringAction::Change)),
            (b"P_v00a01", 200., Some(SpringAction::Soak)),
            (b"P_v00a01", 137., None),
        ] {
            let mut c = MenuCues::default();
            m.write_bytes(0x0a05_5ea0, stage);
            assert!(!c.touch_shortcut(&m, 4, [0., 6., width, 22.], [53., 112., 54., 128.]));
            assert_eq!(c.spring_action, None);
            assert!(!c.touch_shortcut(&m, 6, [4., 7., 18., 21.], [174., 1., 188., 15.]));
            assert_eq!(c.spring_action, action);
        }
    }

    #[test]
    fn lobby_circle_detects_ribbon_and_floating_prompts_but_not_seated_strip() {
        let mut m = PspMemory::default();
        m.write_bytes(0x0a05_e620, b"lobby_task.ovl\0");
        let mut c = MenuCues::default();
        // Top-left Circle ribbon (e.g. Enter Gathering Hall / Exit / Talk).
        assert!(!c.touch_shortcut(&m, 4, [0., 6., 120., 22.], [53., 112., 54., 128.]));
        assert!(!c.lobby_circle);
        assert!(!c.touch_shortcut(&m, 6, [4., 7., 18., 21.], [129., 1., 143., 15.]));
        assert!(c.lobby_circle);

        // Floating 16x16 Circle prompt near center (e.g. Item Box / NPC).
        let mut f = MenuCues::default();
        assert!(!f.touch_shortcut(&m, 6, [259., 137., 275., 153.], [0., 0., 16., 16.]));
        assert!(f.lobby_circle);

        // Seated hot spring gesture strip must not trigger lobby_circle.
        let mut s = MenuCues::default();
        assert!(s.touch_shortcut(&m, 4, [0., 6., 144., 22.], [53., 112., 54., 128.]));
        assert!(s.hot_spring);
        assert!(s.touch_shortcut(&m, 6, [47., 23., 61., 37.], [129., 1., 143., 15.]));
        assert!(!s.lobby_circle);
    }

    #[test]
    fn spring_strip_only_hides_the_seated_lobby_prompt() {
        let mut m = PspMemory::default();
        let mut c = MenuCues::default();
        let bg = [53., 112., 54., 128.];
        let first = [0., 6., 144., 22.];
        let square = [4., 7., 18., 21.];
        let tile = [174., 1., 188., 15.];
        assert!(!c.touch_shortcut(&m, 4, first, bg));
        m.write_bytes(0x0a05_e620, b"lobby_task.ovl\0");
        assert!(!c.touch_shortcut(&m, 4, [0., 6., 200., 22.], bg));
        assert!(!c.touch_shortcut(&m, 6, square, tile));
        assert!(c.touch_shortcut(&m, 4, first, bg));
        assert!(c.hot_spring);
        assert!(c.touch_shortcut(&m, 6, square, tile));
        assert!(c.touch_shortcut(&m, 4, [0., 22., 144., 38.], bg));
        assert!(c.touch_shortcut(&m, 6, [62., 24., 68., 37.], [144., 216., 158., 233.]));
        assert!(c.touch_shortcut(&m, 6, [5., 23., 20., 38.], [144., 16., 159., 31.]));
        assert!(!c.touch_shortcut(&m, 6, [351., 8., 365., 22.], [18., 168., 32., 182.]));
    }

    #[test]
    fn beacon_strip_requires_quest_options_and_its_own_background() {
        let mut m = PspMemory::default();
        let mut c = MenuCues::default();
        let cap = [312., 255., 326., 271.];
        let tile = [97., 201., 111., 217.];
        let text = [340., 257., 346., 270.];
        let glyph = [240., 144., 254., 161.];
        m.write_bytes(0x0a05_e620, b"game_task.ovl\0");
        m.write_u32(0x09ff_53b0, 0x09ff_53b4);
        assert!(!c.touch_shortcut(&m, 4, cap, tile));
        m.write_u8(0x09ff_53b8, 1);
        assert!(!c.touch_shortcut(&m, 6, text, glyph));
        assert!(c.touch_shortcut(&m, 4, cap, tile));
        assert!(c.beacon);
        assert!(c.touch_shortcut(&m, 4, [326., 255., 483., 271.], [111., 201., 112., 217.]));
        assert!(c.touch_shortcut(&m, 6, text, glyph));
        assert!(c.touch_shortcut(&m, 6, [325., 256., 339., 270.], [174., 1., 188., 15.]));
        assert!(c.touch_shortcut(&m, 6, [423., 256., 437., 270.], [159., 1., 173., 15.]));
        assert!(!c.touch_shortcut(&m, 6, [340., 207., 346., 220.], glyph));
        assert!(!c.touch_shortcut(&m, 6, text, tile));
    }

    #[test]
    fn supply_cursor_is_distinct_from_storage_and_requires_live_interaction() {
        let mut c = MenuCues::default();
        c.observe([437, 117, 447, 138], [181, 45, 191, 66]);
        c.observe([457, 117, 447, 138], [181, 45, 191, 66]);
        assert_eq!(c.supply, Some([7, 4]));
        assert_eq!(c.grid, None);
        let mut m = PspMemory::default();
        m.write_bytes(0x0a05_e620, b"game_task.ovl\0");
        m.write_u32(0x09ff_53b0, 0x09ff_53b4);
        assert!(!focus_slot(&mut m, Menu::Interaction, [0, 0], [7, 4]));
        m.write_u8(0x09ff_53cc, 1);
        assert!(focus_slot(&mut m, Menu::Interaction, [0, 0], [7, 4]));
        assert_eq!(m.read_u16(0x09fb_4bec), 0x0407);
        assert!(!focus_slot(&mut m, Menu::Interaction, [0, 0], [1, 1]));
        assert!(!focus_slot(&mut m, Menu::Interaction, [7, 4], [8, 4]));
    }

    #[test]
    fn storage_hover_stays_on_current_page() {
        let mut m = PspMemory::default();
        m.write_bytes(0x0a05_e620, b"lobby_task.ovl\0");
        m.write_u32(0x0a25_dd28, 0x0a25_dd2c);
        m.write_u32(0x0a25_dd2c, 25);
        m.write_u16(0x0a26_a6e0, 708);
        assert!(focus_slot(&mut m, Menu::Box, [8, 0], [9, 9]));
        assert_eq!(m.read_u16(0x0a26_a6e0), 799);
    }
}
