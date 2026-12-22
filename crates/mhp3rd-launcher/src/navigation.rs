use psp_hle::memory::PspMemory;
use psp_hle::mouse_menu::{self, Menu, MenuCues, Rows};

const UP: u32 = 0x10;
const RIGHT: u32 = 0x20;
const DOWN: u32 = 0x40;
const LEFT: u32 = 0x80;
const CONFIRM: u32 = 0x2000;
const BACK: u32 = 0x4000;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Target {
    Row(Rows, i32),
    Slot([i32; 2]),
    Direct,
}

#[derive(Clone, Copy, Debug)]
struct Request {
    target: Target,
    action: u32,
    ticks: u8,
}

#[derive(Default)]
pub(super) struct Navigation {
    pub menu: Option<Menu>,
    cues: MenuCues,
    request: Option<Request>,
    awaiting: Option<(Target, u8)>,
    pulse: u32,
    remaining: u8,
    // Only follow a box withdrawal into its own destination picker.
    withdrawal: Option<([i32; 2], u8, bool)>,
}

fn slot([x, y]: [i32; 2]) -> Option<[i32; 2]> {
    ((245..465).contains(&x) && (37..207).contains(&y)).then_some([(x - 245) / 22, (y - 37) / 17])
}

fn supply_slot([x, y]: [i32; 2]) -> Option<[i32; 2]> {
    ((252..460).contains(&x) && (37..137).contains(&y)).then_some([(x - 252) / 26, (y - 37) / 20])
}

impl Navigation {
    pub fn cancel(&mut self) {
        self.request = None;
        self.remaining = 0;
        self.awaiting = None;
        self.withdrawal = None;
    }

    pub fn pointer(
        &mut self,
        point: Option<[i32; 2]>,
        moved: bool,
        click: bool,
        double: bool,
        back: bool,
    ) {
        let _ = self.try_pointer(point, moved, click, double, back);
    }

    #[cfg(any(test, target_os = "android"))]
    pub fn tap(&mut self, point: Option<[i32; 2]>) -> bool {
        if self.try_pointer(point, false, true, false, false) {
            return true;
        }
        let has_cues = self.cues.rows.is_some()
            || self.cues.grid.is_some()
            || self.cues.supply.is_some()
            || self.cues.box_result;
        if self.menu.is_some() && has_cues {
            self.cancel();
            self.set(Target::Direct, BACK);
        } else if self.menu.is_some() && point.is_some() {
            self.set(Target::Direct, CONFIRM);
        }
        false
    }

    fn try_pointer(
        &mut self,
        point: Option<[i32; 2]>,
        moved: bool,
        click: bool,
        double: bool,
        back: bool,
    ) -> bool {
        let Some(menu) = self.menu else {
            return false;
        };
        if back {
            self.cancel();
            self.set(Target::Direct, BACK);
            return true;
        }
        let Some([x, y]) = point else {
            return false;
        };
        if double && menu == Menu::Box {
            if let Some((from, _, quick)) = &mut self.withdrawal {
                if slot([x, y]) == Some(*from) {
                    *quick = true;
                    return true;
                }
            }
        }
        if !click && (!moved || self.request.is_some_and(|r| r.action != 0)) {
            return false;
        }
        self.request = None;
        let cues = self.cues;
        if menu == Menu::Interaction {
            if cues.supply.is_some() {
                if let Some(at) = supply_slot([x, y]) {
                    self.set(Target::Slot(at), if click { CONFIRM } else { 0 });
                    return true;
                }
            }
            return false;
        }
        if menu == Menu::Box && cues.box_result {
            if click && (6..232).contains(&x) && (112..172).contains(&y) {
                self.set(Target::Direct, CONFIRM);
                return true;
            }
            return false;
        }
        if click {
            if let Some([a, b]) = cues.page_arrows {
                if (26..43).contains(&y) && (a - 5..b + 5).contains(&x) {
                    self.set(Target::Direct, if x < (a + b) / 2 { LEFT } else { RIGHT });
                    return true;
                }
            }
            if menu == Menu::Box && cues.grid.is_some() && (18..37).contains(&y) {
                match x {
                    377..=399 => {
                        self.set(Target::Direct, 0x100);
                        return true;
                    }
                    430..=452 => {
                        self.set(Target::Direct, 0x200);
                        return true;
                    }
                    _ => {}
                }
            }
        }
        if let Some(rows) = cues.rows {
            if (rows.left..rows.right).contains(&x)
                && (rows.top..rows.top + rows.step * rows.count).contains(&y)
            {
                let row = (y - rows.top) / rows.step;
                let action = if !click {
                    0
                } else if rows.left == 258 && rows.right == 466 && row < 11 {
                    if x < 391 {
                        0
                    } else if x < 428 {
                        LEFT
                    } else {
                        RIGHT
                    }
                } else {
                    CONFIRM
                };
                self.set(Target::Row(rows, row), action);
                return true;
            }
        } else if menu == Menu::Box && cues.grid.is_some() {
            if let Some(at) = slot([x, y]) {
                self.set(Target::Slot(at), if click { CONFIRM } else { 0 });
                if click {
                    self.withdrawal = Some((at, 100, double));
                }
                return true;
            }
        }
        false
    }

    fn set(&mut self, target: Target, action: u32) {
        self.request = Some(Request {
            target,
            action,
            ticks: 100,
        });
    }

    #[cfg(test)]
    fn frame(&mut self, menu: Option<Menu>, cues: MenuCues, manual: bool) -> u32 {
        self.advance(menu, cues, manual, None)
    }

    pub fn advance(
        &mut self,
        menu: Option<Menu>,
        cues: MenuCues,
        manual: bool,
        mut mem: Option<&mut PspMemory>,
    ) -> u32 {
        if menu != self.menu || menu.is_none() || manual {
            self.cancel();
        }
        self.menu = menu;
        self.cues = cues;
        if self.remaining > 0 {
            self.remaining -= 1;
            return if self.remaining >= 2 { self.pulse } else { 0 };
        }
        if let Some((from, ticks, quick)) = self.withdrawal {
            if ticks == 0 || cues.box_result {
                self.withdrawal = None;
            } else if quick
                && cues.source_slot == Some(from)
                && cues
                    .rows
                    .is_some_and(|r| r.left == 303 && r.top == 43 && r.count == 8)
            {
                self.withdrawal = None;
                self.set(Target::Direct, CONFIRM);
            } else {
                self.withdrawal = Some((from, ticks - 1, quick));
            }
        }
        // Multiple mouse updates may arrive before the next guest draw.
        // Replace our own pending focus immediately, but wait for the drawn
        // highlight before sending an action.
        if let Some((target, ticks)) = self.awaiting.take() {
            let drawn = match target {
                Target::Row(rows, row) => cues.rows == Some(rows) && cues.selected == row,
                Target::Slot(at) => cues.supply == Some(at) || cues.grid == Some(at),
                Target::Direct => true,
            };
            if !drawn {
                if let (Some(m), Some(menu), Some(req)) = (mem.as_deref_mut(), menu, self.request) {
                    let replaced = match (target, req.target) {
                        (Target::Row(old, from), Target::Row(new, to))
                            if old == new && cues.rows == Some(old) && from != to =>
                        {
                            mouse_menu::focus_row(m, menu, old, from, to)
                        }
                        (Target::Slot(from), Target::Slot(to))
                            if from != to && (cues.supply.is_some() || cues.grid.is_some()) =>
                        {
                            mouse_menu::focus_slot(m, menu, from, to)
                        }
                        _ => false,
                    };
                    if replaced {
                        self.awaiting = Some((req.target, 8));
                        if req.action == 0 {
                            self.request = None;
                        }
                        return 0;
                    }
                }
                if ticks == 0 {
                    self.cancel();
                } else {
                    self.awaiting = Some((target, ticks - 1));
                }
                return 0;
            }
        }
        let Some(mut req) = self.request.take() else {
            return 0;
        };
        if req.ticks == 0 {
            self.withdrawal = None;
            return 0;
        }
        let Some(menu) = menu else {
            return 0;
        };
        let direction = match req.target {
            Target::Row(rows, row) if cues.rows == Some(rows) => {
                if row != cues.selected
                    && mem
                        .as_deref_mut()
                        .is_some_and(|m| mouse_menu::focus_row(m, menu, rows, cues.selected, row))
                {
                    self.awaiting = Some((req.target, 8));
                    if req.action != 0 {
                        req.ticks -= 1;
                        self.request = Some(req);
                    }
                    return 0;
                }
                if row < cues.selected {
                    UP
                } else if row > cues.selected {
                    DOWN
                } else {
                    0
                }
            }
            Target::Slot([x, y]) if cues.rows.is_none() => {
                let current = match menu {
                    Menu::Interaction => cues.supply,
                    Menu::Box => cues.grid,
                    _ => None,
                };
                let Some([cx, cy]) = current else {
                    return 0;
                };
                if [cx, cy] != [x, y]
                    && mem
                        .as_deref_mut()
                        .is_some_and(|m| mouse_menu::focus_slot(m, menu, [cx, cy], [x, y]))
                {
                    self.awaiting = Some((req.target, 8));
                    if req.action != 0 {
                        req.ticks -= 1;
                        self.request = Some(req);
                    }
                    return 0;
                }
                if x < cx {
                    LEFT
                } else if x > cx {
                    RIGHT
                } else if y < cy {
                    UP
                } else if y > cy {
                    DOWN
                } else {
                    0
                }
            }
            Target::Direct => 0,
            _ => return 0,
        };
        let button = if direction != 0 {
            req.ticks -= 1;
            self.request = Some(req);
            direction
        } else {
            req.action
        };
        if button != 0 {
            // Two samples pressed and two released, even at 120 Hz presentation.
            self.pulse = button;
            self.remaining = 3;
        }
        button
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(left: i32, count: i32, current: i32) -> MenuCues {
        let mut cues = MenuCues::default();
        cues.rows = Some(Rows {
            left,
            right: 466,
            top: 43,
            step: 17,
            count,
        });
        cues.selected = current;
        cues
    }

    #[test]
    fn hover_only_moves_and_click_waits_for_the_requested_row() {
        let mut n = Navigation::default();
        let menu = Some(Menu::Start);
        let top = rows(347, 7, 0);
        let second = rows(347, 7, 1);
        n.frame(menu, top, false);
        n.pointer(Some([390, 65]), true, false, false, false);
        assert_eq!(n.frame(menu, top, false), DOWN);
        for _ in 0..5 {
            assert_ne!(n.frame(menu, second, false), CONFIRM);
        }
        n.pointer(Some([390, 50]), false, true, false, false);
        assert_eq!(n.frame(menu, second, false), UP);
        for _ in 0..3 {
            n.frame(menu, second, false);
        }
        assert_eq!(n.frame(menu, top, false), CONFIRM);
        assert_eq!(n.frame(None, top, false), 0);
    }

    #[test]
    fn settings_arrows_and_cancel_are_distinct_from_confirm() {
        let mut n = Navigation::default();
        let menu = Some(Menu::Start);
        let mut settings = rows(258, 12, 0);
        settings.value_arrows = Some([391, 464]);
        for (x, button) in [(395, LEFT), (460, RIGHT)] {
            n.frame(menu, settings, false);
            n.pointer(Some([x, 51]), false, true, false, false);
            assert_eq!(n.frame(menu, settings, false), button);
            n.cancel();
        }
        n.pointer(Some([380, 99]), true, true, false, false);
        n.pointer(Some([200, 115]), false, false, false, true);
        assert_eq!(n.frame(menu, settings, false), BACK);
        assert_eq!(n.frame(menu, settings, true), 0);
    }

    #[test]
    fn quick_withdrawal_requires_the_original_slot_and_destination_screen() {
        let mut n = Navigation::default();
        let menu = Some(Menu::Box);
        let mut grid = MenuCues::default();
        grid.grid = Some([1, 1]);
        n.frame(menu, grid, false);
        n.pointer(Some([278, 63]), false, true, false, false);
        assert_eq!(n.frame(menu, grid, false), CONFIRM);
        let mut pouch = rows(303, 8, 0);
        pouch.source_slot = Some([1, 1]);
        for _ in 0..4 {
            n.frame(menu, pouch, false);
        }
        n.pointer(Some([278, 63]), false, true, true, false);
        assert_eq!(n.frame(menu, pouch, false), CONFIRM);
        for _ in 0..6 {
            n.frame(menu, pouch, false);
        }
        assert_eq!(n.frame(menu, pouch, false), 0);
        n.frame(menu, grid, false);
        n.pointer(Some([278, 63]), false, true, true, false);
        assert_eq!(n.frame(menu, grid, false), CONFIRM);
        pouch.source_slot = Some([0, 1]);
        for _ in 0..3 {
            n.frame(menu, pouch, false);
        }
        assert_eq!(n.frame(menu, pouch, false), 0);
    }

    #[test]
    fn supply_click_jumps_once_and_waits_for_the_correct_draw() {
        let mut mem = PspMemory::default();
        mem.write_bytes(0x0a05_e620, b"game_task.ovl\0");
        mem.write_u32(0x09ff_53b0, 0x09ff_53b4);
        mem.write_u8(0x09ff_53cc, 1);
        let mut nav = Navigation::default();
        let mut cues = MenuCues::default();
        cues.supply = Some([0, 0]);
        let menu = Some(Menu::Interaction);
        nav.advance(menu, cues, false, Some(&mut mem));
        nav.pointer(Some([447, 127]), true, true, false, false);
        assert_eq!(nav.advance(menu, cues, false, Some(&mut mem)), 0);
        assert_eq!(mem.read_u16(0x09fb_4bec), 0x0407);
        assert_eq!(nav.advance(menu, cues, false, Some(&mut mem)), 0);
        cues.supply = Some([7, 4]);
        assert_eq!(nav.advance(menu, cues, false, Some(&mut mem)), CONFIRM);
    }

    #[test]
    fn settings_hover_jumps_to_last_row_without_a_button_press() {
        let mut mem = PspMemory::default();
        mem.write_bytes(0x0a05_e620, b"game_task.ovl\0");
        mem.write_u32(0x09ff_53b0, 0x09ff_53b4);
        mem.write_u8(0x09ff_53b8, 1);
        let mut nav = Navigation::default();
        let menu = Some(Menu::Start);
        let cues = rows(258, 12, 0);
        nav.advance(menu, cues, false, Some(&mut mem));
        nav.pointer(Some([330, 235]), true, false, false, false);
        assert_eq!(nav.advance(menu, cues, false, Some(&mut mem)), 0);
        assert_eq!(mem.read_u8(0x09ff_586e), 11);
        // The original draw is still on screen during a fast reversal.
        nav.pointer(Some([330, 49]), true, false, false, false);
        assert_eq!(nav.advance(menu, cues, false, Some(&mut mem)), 0);
        assert_eq!(mem.read_u8(0x09ff_586e), 0);
    }
}
