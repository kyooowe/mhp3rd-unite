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
pub struct LobbyCues {
    pub hot_spring: bool,
    pub save_data: bool,
    pub spring_action: Option<SpringAction>,
    pub lobby_square: bool,
    pub lobby_door: bool,
    pub lobby_circle: bool,
    pub quest_interact: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MenuCues {
    pub beacon: bool,
    pub hot_spring: bool,
    pub save_data: bool,
    pub prev_save_data: bool,
    save_candidate: bool,
    save_s: bool,
    pub spring_action: Option<SpringAction>,
    spring_candidate: Option<SpringAction>,
    pub lobby_square: bool,
    pub lobby_door: bool,
    door_candidate: bool,
    square_candidate: bool,
    pub lobby_circle: bool,
    circle_candidate: bool,
    pub quest_interact: bool,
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
        let in_quest = mem.read_slice(0x0a05_e620, 14) == Some(b"game_task.ovl\0")
            && crate::mouse_camera::gameplay(mem);
        let in_hall = mem.read_slice(0x0a05_5ea0, 8) == Some(b"P_v00a01");
        let (x0, x1) = (rect[0].min(rect[2]), rect[0].max(rect[2]));
        let (y0, y1) = (rect[1].min(rect[3]), rect[1].max(rect[3]));
        let norm_uv = [
            uv[0].min(uv[2]),
            uv[1].min(uv[3]),
            uv[0].max(uv[2]),
            uv[1].max(uv[3]),
        ];
        let uv_near = |a: [f32; 4], b: [f32; 4]| {
            (a[0] - b[0]).abs() <= 1.
                && (a[1] - b[1]).abs() <= 1.
                && (a[2] - b[2]).abs() <= 1.
                && (a[3] - b[3]).abs() <= 1.
        };
        if in_quest && matches!(prim, 4 | 6) {
            let (w, h) = (x1 - x0, y1 - y0);
            let icon_size = (10.0..=20.0).contains(&w) && (10.0..=20.0).contains(&h);
            let floating_icon = icon_size && x0 >= 16. && x1 <= 464. && y0 >= 24. && y1 <= 252.;
            if floating_icon
                && (uv_near(norm_uv, [0., 0., 16., 16.])
                    || uv_near(norm_uv, [129., 1., 143., 15.]))
            {
                self.quest_interact = true;
            }
        }
        // Width 144 is shared by the Gathering Hall hot spring prompt
        // ("Stand Up" + "Gestures", P_v00a01 only) and the bed "Save Game Data"
        // prompt in the player's House. Outside P_v00a01, keep square/circle
        // detection active until the "Sa" glyphs confirm Save Game Data so
        // other 144px village/farm/house prompts are never blocked or hidden.
        if prim == 4 && rect == [0., 6., 144., 22.] && uv == [53., 112., 54., 128.] {
            if in_lobby && in_hall {
                self.hot_spring = true;
                self.spring_candidate = None;
                self.square_candidate = false;
                self.circle_candidate = false;
                return true;
            } else if in_lobby {
                self.save_candidate = true;
                self.save_s = false;
                self.square_candidate = true;
                self.circle_candidate = true;
                self.spring_candidate = None;
                return self.prev_save_data;
            }
        }
        // Lobby prompt ribbons share the top-left [0, 6, width, 22] background.
        // Detect the exact button glyph drawn inside (Square ~B03 for doors,
        // exits, hot spring & departure prep; Circle ~B00 for NPCs & boxes).
        if in_lobby && !self.hot_spring && !self.save_data && matches!(prim, 4 | 6)
            && x0 == 0. && y0 == 6. && y1 == 22.
            && uv == [53., 112., 54., 128.]
        {
            self.square_candidate = true;
            self.circle_candidate = true;
            // Exits ("Exit" <= ~74px, "Return to Yukumo Village" >= ~214px) sit outside
            // Farm/Hall activity ribbon widths ("Mine Ore" ~102px .. "Soak" 200px).
            self.door_candidate = x1 <= 92. || x1 >= 204.;
            self.spring_candidate = if in_hall {
                match x1 {
                    130. => Some(SpringAction::Change),
                    200. => Some(SpringAction::Soak),
                    _ => None,
                }
            } else { None };
        }
        if self.save_candidate {
            let [x, y, right, bottom] = rect;
            if prim == 4 && y == 6. && bottom == 22. {
                let is_piece = (x == 0. && right == 144. && uv == [53., 112., 54., 128.])
                    || (x == 144. && right == 152. && uv == [54., 112., 62., 128.])
                    || (x == 120. && right == 149. && uv == [63., 112., 92., 128.]);
                if is_piece && (self.prev_save_data || self.save_data) {
                    return true;
                }
            }
            if prim == 6 {
                let is_glyph = right == x + 6. && bottom == y + 13.
                    && uv[2] - uv[0] == 14. && uv[3] - uv[1] == 17.;
                if is_glyph && y == 8. {
                    if (19.0..=21.0).contains(&x) && uv_near(uv, [32., 162., 46., 179.]) {
                        self.save_s = true;
                    } else if self.save_s && (25.0..=29.0).contains(&x)
                        && uv_near(uv, [144., 162., 158., 179.])
                    {
                        self.save_data = true;
                        self.lobby_square = false;
                        self.lobby_circle = false;
                    }
                }
                if self.prev_save_data || self.save_data {
                    let text = is_glyph && y == 8. && (20.0..=140.0).contains(&x);
                    if text || (rect == [4., 7., 18., 21.] && uv == [174., 1., 188., 15.]) {
                        return true;
                    }
                }
            }
        }
        // Detect Square (Enter/Exit/Change/Soak/Departure Prep) and Circle
        // (Interact/Talk/Item Box) prompts in lobby_task.ovl, either on the
        // top-left ribbon or floating over the targeted NPC/item box/entrance.
        if in_lobby && !self.hot_spring && !self.save_data && matches!(prim, 4 | 6) {
            let (w, h) = (x1 - x0, y1 - y0);
            let icon_size = (10.0..=20.0).contains(&w) && (10.0..=20.0).contains(&h);
            let top_left_icon = x0 <= 24. && y0 <= 24. && w <= 20. && h <= 20.;
            let floating_icon = icon_size && x0 >= 16. && x1 <= 464. && y0 >= 24. && y1 <= 252.;
            let square_uv = uv_near(norm_uv, [48., 0., 64., 16.])
                || uv_near(norm_uv, [174., 1., 188., 15.]);
            let circle_uv = uv_near(norm_uv, [0., 0., 16., 16.])
                || uv_near(norm_uv, [129., 1., 143., 15.]);
            let dpad_uv = uv_near(norm_uv, [144., 16., 159., 31.]);
            if square_uv {
                if top_left_icon && self.square_candidate {
                    if let Some(action) = self.spring_candidate.take() {
                        self.spring_action = Some(action);
                    } else {
                        self.lobby_square = true;
                        if self.door_candidate {
                            self.lobby_door = true;
                        }
                    }
                    self.square_candidate = false;
                    self.door_candidate = false;
                } else if floating_icon {
                    self.lobby_square = true;
                }
            } else if circle_uv {
                if top_left_icon && self.circle_candidate {
                    self.lobby_circle = true;
                    if self.door_candidate {
                        self.lobby_door = true;
                    }
                    self.circle_candidate = false;
                    self.door_candidate = false;
                } else if floating_icon {
                    self.lobby_circle = true;
                }
            } else if dpad_uv && top_left_icon && y0 <= 12. && self.circle_candidate {
                // Multi-NPC "[D-pad] Select Target" ribbon replaces the Circle icon
                // while Circle still talks to the red-arrow-targeted NPC.
                self.lobby_circle = true;
                self.circle_candidate = false;
                self.door_candidate = false;
            }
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
        for (stage, width, action, lobby_square) in [
            (b"P_v00a00", 130., None, true),
            (b"P_v00a01", 130., Some(SpringAction::Change), false),
            (b"P_v00a01", 200., Some(SpringAction::Soak), false),
            (b"P_v00a01", 137., None, true),
        ] {
            let mut c = MenuCues::default();
            m.write_bytes(0x0a05_5ea0, stage);
            assert!(!c.touch_shortcut(&m, 4, [0., 6., width, 22.], [53., 112., 54., 128.]));
            assert_eq!(c.spring_action, None);
            assert!(!c.lobby_square);
            assert!(!c.touch_shortcut(&m, 6, [4., 7., 18., 21.], [174., 1., 188., 15.]));
            assert_eq!(c.spring_action, action);
            assert_eq!(c.lobby_square, lobby_square);
        }
    }

    #[test]
    fn lobby_prompts_detect_square_and_circle_but_not_seated_strip() {
        let mut m = PspMemory::default();
        m.write_bytes(0x0a05_e620, b"lobby_task.ovl\0");
        m.write_bytes(0x0a05_5ea0, b"P_v00a01");
        // Top-left Square ribbon for Exit / Return to Yukumo Village.
        let mut e = MenuCues::default();
        assert!(!e.touch_shortcut(&m, 4, [0., 6., 180., 22.], [53., 112., 54., 128.]));
        assert!(!e.lobby_square);
        assert!(!e.touch_shortcut(&m, 6, [4., 7., 18., 21.], [174., 1., 188., 15.]));
        assert!(e.lobby_square);
        assert!(!e.lobby_circle);
        assert_eq!(e.spring_action, None);

        // Top-left Circle ribbon (e.g. Talk / Item Box).
        let mut c = MenuCues::default();
        assert!(!c.touch_shortcut(&m, 4, [0., 6., 120., 22.], [53., 112., 54., 128.]));
        assert!(!c.lobby_circle);
        assert!(!c.touch_shortcut(&m, 6, [4., 7., 18., 21.], [129., 1., 143., 15.]));
        assert!(c.lobby_circle);
        assert!(!c.lobby_square);

        // Floating 16x16 Circle and Square prompts near center.
        let mut f = MenuCues::default();
        assert!(!f.touch_shortcut(&m, 6, [259., 137., 275., 153.], [0., 0., 16., 16.]));
        assert!(f.lobby_circle);
        assert!(!f.lobby_square);
        let mut fs = MenuCues::default();
        assert!(!fs.touch_shortcut(&m, 6, [259., 137., 275., 153.], [48., 0., 64., 16.]));
        assert!(fs.lobby_square);
        assert!(!fs.lobby_circle);

        // Seated hot spring gesture strip must not trigger lobby_circle or lobby_square.
        let mut s = MenuCues::default();
        assert!(s.touch_shortcut(&m, 4, [0., 6., 144., 22.], [53., 112., 54., 128.]));
        assert!(s.hot_spring);
        assert!(s.touch_shortcut(&m, 6, [4., 7., 18., 21.], [174., 1., 188., 15.]));
        assert!(s.touch_shortcut(&m, 6, [47., 23., 61., 37.], [129., 1., 143., 15.]));
        assert!(!s.lobby_circle);
        assert!(!s.lobby_square);

        // Multi-NPC "[D-pad] Select Target" ribbon enables Interact without flagging a door.
        let mut target = MenuCues::default();
        assert!(!target.touch_shortcut(&m, 4, [0., 6., 120., 22.], [53., 112., 54., 128.]));
        assert!(!target.touch_shortcut(&m, 6, [4., 7., 19., 22.], [144., 16., 159., 31.]));
        assert!(target.lobby_circle);
        assert!(!target.lobby_square);
        assert!(!target.lobby_door);

        // Second-row D-pad glyph (y0 == 23) must not trigger Select Target.
        let mut row2 = MenuCues::default();
        assert!(!row2.touch_shortcut(&m, 4, [0., 6., 120., 22.], [53., 112., 54., 128.]));
        assert!(!row2.touch_shortcut(&m, 6, [5., 23., 20., 38.], [144., 16., 159., 31.]));
        assert!(!row2.lobby_circle);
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
        m.write_bytes(0x0a05_5ea0, b"P_v00a01");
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
    fn bed_save_data_prompt_replaces_hot_spring_and_hides_top_left_hud() {
        let mut m = PspMemory::default();
        m.write_bytes(0x0a05_e620, b"lobby_task.ovl\0");
        m.write_bytes(0x0a05_5ea0, b"P_v00a02");
        // Frame 1 detects Save Game Data without prematurely hiding unknown 144px prompts.
        let mut c = MenuCues::default();
        assert!(!c.touch_shortcut(&m, 4, [0., 6., 144., 22.], [53., 112., 54., 128.]));
        assert!(!c.hot_spring);
        assert!(!c.touch_shortcut(&m, 6, [4., 7., 18., 21.], [174., 1., 188., 15.]));
        // 'S' then 'a' for "Save Game Data" confirms save_data and clears lobby_square.
        assert!(!c.touch_shortcut(&m, 6, [20., 8., 26., 21.], [32., 162., 46., 179.]));
        assert!(!c.save_data);
        assert!(c.touch_shortcut(&m, 6, [27., 8., 33., 21.], [144., 162., 158., 179.]));
        assert!(c.save_data);
        assert!(!c.hot_spring);
        assert!(!c.lobby_square);
        // Frame 2 (with prev_save_data) suppresses the entire top-left HUD.
        let mut c2 = MenuCues { prev_save_data: true, ..Default::default() };
        assert!(c2.touch_shortcut(&m, 4, [0., 6., 144., 22.], [53., 112., 54., 128.]));
        assert!(c2.touch_shortcut(&m, 4, [120., 6., 149., 22.], [63., 112., 92., 128.]));
        assert!(c2.touch_shortcut(&m, 4, [144., 6., 152., 22.], [54., 112., 62., 128.]));
        assert!(c2.touch_shortcut(&m, 6, [4., 7., 18., 21.], [174., 1., 188., 15.]));
        assert!(c2.touch_shortcut(&m, 6, [20., 8., 26., 21.], [32., 162., 46., 179.]));
        assert!(c2.touch_shortcut(&m, 6, [111., 8., 117., 21.], [144., 162., 158., 179.]));
        // Another 144px prompt outside P_v00a01 (e.g. Farm entrance) still exposes Enter.
        let mut f = MenuCues::default();
        assert!(!f.touch_shortcut(&m, 4, [0., 6., 144., 22.], [53., 112., 54., 128.]));
        assert!(!f.touch_shortcut(&m, 6, [4., 7., 18., 21.], [174., 1., 188., 15.]));
        assert!(!f.touch_shortcut(&m, 6, [20., 8., 26., 21.], [99., 162., 113., 179.]));
        assert!(!f.save_data);
        assert!(f.lobby_square);
        assert!(!f.lobby_door);

        // Farm/Hall exit ribbons ("Exit" / "Return to Yukumo Village") mark lobby_door.
        let mut exit = MenuCues::default();
        assert!(!exit.touch_shortcut(&m, 4, [0., 6., 214., 22.], [53., 112., 54., 128.]));
        assert!(!exit.touch_shortcut(&m, 6, [4., 7., 18., 21.], [174., 1., 188., 15.]));
        assert!(exit.lobby_square);
        assert!(exit.lobby_door);

        // Quest floating Circle prompt activates quest_interact during live gameplay.
        let mut qm = PspMemory::default();
        qm.write_bytes(0x0a05_e620, b"game_task.ovl\0");
        qm.write_u32(0x09ff_53b0, 0x09ff_53b4);
        let mut qc = MenuCues::default();
        assert!(!qc.touch_shortcut(&qm, 6, [259., 137., 275., 153.], [16., 0., 0., 16.]));
        assert!(qc.quest_interact);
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
