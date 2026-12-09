use std::path::Path;

use crate::savedata::LOAD_NO_DATA;

const CONFIRM: u32 = 0x2000;
const LEFT: u32 = 0x80;
const HIGHLIGHT_COLOR: u32 = 0xff00_84ff;
const SHADOW_COLOR: u32 = 0xff25_3039;
const MAX_OBSERVED_GLYPHS: usize = 512;

#[derive(Clone, Copy)]
enum Prompt {
    SaveCharacter,
    ChooseSlot,
    ConfirmLocation,
    StartGame,
    MemoryStickNotice,
    CheckingMemoryStick,
    WritingSave,
}

#[derive(Clone, Copy)]
struct Glyph {
    x: i16,
    y: i16,
    uv: u32,
    color: u32,
}

#[derive(Default)]
pub(crate) struct ConfirmationCues {
    glyphs: [u8; 7],
    yes_selected: [bool; 2],
    no_selected: [bool; 2],
    observed: Vec<Glyph>,
    resolved: bool,
}

impl ConfirmationCues {
    pub(crate) fn observe(&mut self, x: f32, y: f32, u: f32, v: f32, color: u32) {
        if color == SHADOW_COLOR || (color >> 24) == 0 || self.observed.len() >= MAX_OBSERVED_GLYPHS {
            return;
        }
        let u_slot = u.round() as u16;
        let v_slot = v.round() as u16;
        let uv = (u32::from(u_slot) << 16) | u32::from(v_slot);
        self.observed.push(Glyph {
            x: x.round() as i16,
            y: y.round() as i16,
            uv,
            color,
        });
        self.resolved = false;
    }

    #[cfg(test)]
    pub(crate) fn observed_count(&self) -> usize {
        self.observed.len()
    }

    fn shows(&self, prompt: Prompt) -> bool {
        self.glyphs[prompt as usize] == 0b111
    }

    fn resolve(&mut self) {
        if self.resolved {
            return;
        }
        self.resolved = true;
        if self.observed.is_empty() {
            return;
        }

        // Sort top-to-bottom, left-to-right, and collapse duplicate draws at the same pixel.
        self.observed.sort_unstable_by_key(|g| (g.y, g.x));
        self.observed.dedup_by(|a, b| a.y == b.y && a.x == b.x && a.uv == b.uv);

        let mut lines: Vec<&[Glyph]> = Vec::new();
        let mut start = 0usize;
        while start < self.observed.len() {
            let y = self.observed[start].y;
            let mut end = start + 1;
            while end < self.observed.len() && self.observed[end].y == y {
                end += 1;
            }
            lines.push(&self.observed[start..end]);
            start = end;
        }

        let mut has_press_to_continue: Option<(u32, u32, u32)> = None; // (e, o, r)
        let mut has_memory_stick_words: Vec<(u32, u32, u32)> = Vec::new(); // (e, o, r)
        let mut has_memory_stick_duo = false;
        let mut has_please_do_not_remove = false;
        let mut has_please_do_not_turn_off = false;
        let mut has_checking_ms = false;
        let mut has_yes_no_row = false;

        for &line in &lines {
            let words = split_words(line);
            if line[0].y == 183 || line[0].y == 236 {
                let row = usize::from(line[0].y == 236);
                let mut found_yes = false;
                let mut found_no = false;
                for w in &words {
                    let g = &line[w.start..w.end];
                    if g.len() == 3 && g[0].x == 202 {
                        found_yes = true;
                        if g.iter().all(|ch| ch.color == HIGHLIGHT_COLOR) {
                            self.yes_selected[row] = true;
                        }
                    } else if g.len() == 2 && g[0].x == 265 {
                        found_no = true;
                        if g.iter().all(|ch| ch.color == HIGHLIGHT_COLOR) {
                            self.no_selected[row] = true;
                        }
                    }
                }
                if found_yes && found_no {
                    has_yes_no_row = true;
                }
            }

            if let Some(eor) = match_press_to_continue(line, &words) {
                has_press_to_continue = Some(eor);
            }
            if match_memory_stick_duo(line, &words) {
                has_memory_stick_duo = true;
            }
            for eor in match_memory_stick_pairs(line, &words) {
                has_memory_stick_words.push(eor);
            }
            if match_please_do_not_remove(line, &words) {
                has_please_do_not_remove = true;
            }
            if match_please_do_not_turn_off(line, &words) {
                has_please_do_not_turn_off = true;
            }
            if match_checking_memory_stick(line, &words) {
                has_checking_ms = true;
            }
            if match_save_character(line, &words) {
                self.glyphs[Prompt::SaveCharacter as usize] = 0b111;
            }
            if match_choose_slot(line, &words) {
                self.glyphs[Prompt::ChooseSlot as usize] = 0b111;
            }
            if match_confirm_location(line, &words) {
                self.glyphs[Prompt::ConfirmLocation as usize] = 0b111;
            }
            if match_start_game(line, &words) {
                self.glyphs[Prompt::StartGame as usize] = 0b111;
            }
        }

        let has_memory_stick_with_press = has_press_to_continue.is_some_and(|eor| {
            has_memory_stick_duo
                || has_please_do_not_remove
                || has_memory_stick_words.contains(&eor)
        });
        if has_memory_stick_with_press {
            self.glyphs[Prompt::MemoryStickNotice as usize] = 0b111;
        }
        if has_checking_ms {
            self.glyphs[Prompt::CheckingMemoryStick as usize] = 0b111;
        }
        let has_memory_stick = has_memory_stick_duo || !has_memory_stick_words.is_empty();
        if (has_please_do_not_remove || has_please_do_not_turn_off)
            && has_memory_stick
            && !has_memory_stick_with_press
            && has_press_to_continue.is_none()
            && !has_yes_no_row
        {
            self.glyphs[Prompt::WritingSave as usize] = 0b111;
        }
    }
}

#[derive(Clone, Copy)]
struct WordSpan {
    start: usize,
    end: usize,
    gap_from_prev: i16,
}

impl WordSpan {
    fn len(self) -> usize {
        self.end - self.start
    }
}

fn split_words(line: &[Glyph]) -> Vec<WordSpan> {
    let mut words = Vec::new();
    let mut start = 0usize;
    let mut gap = 0i16;
    for i in 1..line.len() {
        let dx = line[i].x - line[i - 1].x;
        if dx > 10 {
            words.push(WordSpan {
                start,
                end: i,
                gap_from_prev: gap,
            });
            start = i;
            gap = dx;
        }
    }
    words.push(WordSpan {
        start,
        end: line.len(),
        gap_from_prev: gap,
    });
    words
}

fn is_space(gap: i16) -> bool {
    (11..=19).contains(&gap)
}

fn all_distinct(uvs: &[u32]) -> bool {
    for i in 0..uvs.len() {
        for j in (i + 1)..uvs.len() {
            if uvs[i] == uvs[j] {
                return false;
            }
        }
    }
    true
}

/// Structural matcher for `"Press [O] to continue"` independent of glyph atlas slots and `y`.
fn match_press_to_continue(line: &[Glyph], words: &[WordSpan]) -> Option<(u32, u32, u32)> {
    for win in words.windows(3) {
        if win[0].len() != 5 || win[1].len() != 2 || win[2].len() != 8 {
            continue;
        }
        // Button glyph sits in a wider gap (~28-40px) between "Press" and "to".
        if !(24..=45).contains(&win[1].gap_from_prev) || !is_space(win[2].gap_from_prev) {
            continue;
        }
        let w0 = &line[win[0].start..win[0].end];
        let w1 = &line[win[1].start..win[1].end];
        let w2 = &line[win[2].start..win[2].end];
        let matches = w0[3].uv == w0[4].uv // s
            && w0[2].uv == w2[7].uv // e
            && w1[0].uv == w2[3].uv // t
            && w1[1].uv == w2[1].uv // o
            && w2[2].uv == w2[5].uv // n
            && all_distinct(&[
                w0[0].uv, w0[1].uv, w0[2].uv, w0[3].uv, w1[0].uv, w1[1].uv, w2[0].uv, w2[2].uv,
                w2[4].uv, w2[6].uv,
            ]);
        if matches {
            return Some((w0[2].uv, w1[1].uv, w0[1].uv));
        }
    }
    None
}

fn match_memory_stick_duo(line: &[Glyph], words: &[WordSpan]) -> bool {
    words.windows(3).any(|win| {
        if win[0].len() != 6 || win[1].len() != 5 || win[2].len() != 3 {
            return false;
        }
        if !is_space(win[1].gap_from_prev) || !is_space(win[2].gap_from_prev) {
            return false;
        }
        let w0 = &line[win[0].start..win[0].end];
        let w1 = &line[win[1].start..win[1].end];
        let w2 = &line[win[2].start..win[2].end];
        w0[3].uv == w2[2].uv // o
            && all_distinct(&[
                w0[0].uv, w0[1].uv, w0[2].uv, w0[3].uv, w0[4].uv, w0[5].uv, w1[0].uv, w1[1].uv,
                w1[2].uv, w1[3].uv, w1[4].uv, w2[0].uv, w2[1].uv,
            ])
    })
}

fn match_memory_stick_pairs(line: &[Glyph], words: &[WordSpan]) -> Vec<(u32, u32, u32)> {
    let mut out = Vec::new();
    for win in words.windows(2) {
        if win[0].len() != 6 || win[1].len() != 5 || !is_space(win[1].gap_from_prev) {
            continue;
        }
        let w0 = &line[win[0].start..win[0].end];
        let w1 = &line[win[1].start..win[1].end];
        if all_distinct(&[
            w0[0].uv, w0[1].uv, w0[2].uv, w0[3].uv, w0[4].uv, w0[5].uv, w1[0].uv, w1[1].uv,
            w1[2].uv, w1[3].uv, w1[4].uv,
        ]) {
            out.push((w0[1].uv, w0[3].uv, w0[4].uv)); // (e, o, r)
        }
    }
    out
}

fn match_please_do_not_remove(line: &[Glyph], words: &[WordSpan]) -> bool {
    words.windows(5).any(|win| {
        if win[0].len() != 6
            || win[1].len() != 2
            || win[2].len() != 3
            || win[3].len() != 6
            || win[4].len() != 3
        {
            return false;
        }
        if !win[1..].iter().all(|w| is_space(w.gap_from_prev)) {
            return false;
        }
        let w0 = &line[win[0].start..win[0].end];
        let w1 = &line[win[1].start..win[1].end];
        let w2 = &line[win[2].start..win[2].end];
        let w3 = &line[win[3].start..win[3].end];
        let w4 = &line[win[4].start..win[4].end];
        w0[2].uv == w0[5].uv
            && w0[2].uv == w3[1].uv
            && w0[2].uv == w3[5].uv
            && w0[2].uv == w4[2].uv // e
            && w1[1].uv == w2[1].uv
            && w1[1].uv == w3[3].uv // o
            && w2[2].uv == w4[0].uv // t
            && all_distinct(&[
                w0[0].uv, w0[1].uv, w0[2].uv, w0[3].uv, w0[4].uv, w1[0].uv, w1[1].uv, w2[0].uv,
                w2[2].uv, w3[0].uv, w3[2].uv, w3[4].uv, w4[1].uv,
            ])
    })
}

fn match_please_do_not_turn_off(line: &[Glyph], words: &[WordSpan]) -> bool {
    words.windows(5).any(|win| {
        if win[0].len() != 6
            || win[1].len() != 2
            || win[2].len() != 3
            || win[3].len() != 4
            || win[4].len() != 3
        {
            return false;
        }
        if !win[1..].iter().all(|w| is_space(w.gap_from_prev)) {
            return false;
        }
        let w0 = &line[win[0].start..win[0].end];
        let w1 = &line[win[1].start..win[1].end];
        let w2 = &line[win[2].start..win[2].end];
        let w3 = &line[win[3].start..win[3].end];
        let w4 = &line[win[4].start..win[4].end];
        w0[2].uv == w0[5].uv // e
            && w1[1].uv == w2[1].uv
            && w1[1].uv == w4[0].uv // o
            && w2[2].uv == w3[0].uv // t
            && w4[1].uv == w4[2].uv // f
            && all_distinct(&[
                w0[0].uv, w0[1].uv, w0[2].uv, w0[3].uv, w0[4].uv, w1[0].uv, w1[1].uv, w2[0].uv,
                w2[2].uv, w3[1].uv, w3[2].uv, w3[3].uv, w4[1].uv,
            ])
    })
}

fn match_checking_memory_stick(line: &[Glyph], words: &[WordSpan]) -> bool {
    words.windows(5).any(|win| {
        if win[0].len() != 8
            || win[1].len() != 3
            || win[2].len() != 6
            || win[3].len() != 5
            || win[4].len() != 3
        {
            return false;
        }
        if !win[1..].iter().all(|w| is_space(w.gap_from_prev)) {
            return false;
        }
        let w0 = &line[win[0].start..win[0].end];
        let w1 = &line[win[1].start..win[1].end];
        let w2 = &line[win[2].start..win[2].end];
        let w3 = &line[win[3].start..win[3].end];
        let w4 = &line[win[4].start..win[4].end];
        w0[2].uv == w2[1].uv // e
            && w0[3].uv == w3[3].uv // c
            && w0[4].uv == w3[4].uv // k
            && w0[5].uv == w3[2].uv // i
            && w1[1].uv == w2[3].uv
            && w1[1].uv == w4[2].uv // o
            && w1[2].uv == w2[4].uv // r
    })
}

fn match_save_character(line: &[Glyph], words: &[WordSpan]) -> bool {
    words.windows(3).any(|win| {
        if win[0].len() != 4 || win[1].len() != 4 || win[2].len() != 10 {
            return false;
        }
        if !is_space(win[1].gap_from_prev) || !is_space(win[2].gap_from_prev) {
            return false;
        }
        let w0 = &line[win[0].start..win[0].end];
        let w1 = &line[win[1].start..win[1].end];
        let w2 = &line[win[2].start..win[2].end];
        w0[1].uv == w2[2].uv
            && w0[1].uv == w2[4].uv // a
            && w0[3].uv == w2[7].uv // e
            && w1[1].uv == w2[1].uv // h
            && w2[3].uv == w2[8].uv // r
            && w2[0].uv == w2[5].uv // c
    })
}

fn match_choose_slot(line: &[Glyph], words: &[WordSpan]) -> bool {
    words.windows(5).any(|win| {
        if win[0].len() != 6
            || win[1].len() != 6
            || win[2].len() != 1
            || win[3].len() != 4
            || win[4].len() != 9
        {
            return false;
        }
        if !win[1..].iter().all(|w| is_space(w.gap_from_prev)) {
            return false;
        }
        let w0 = &line[win[0].start..win[0].end];
        let w1 = &line[win[1].start..win[1].end];
        let w2 = &line[win[2].start..win[2].end];
        let w3 = &line[win[3].start..win[3].end];
        let w4 = &line[win[4].start..win[4].end];
        w0[1].uv == w1[2].uv // l
            && w0[2].uv == w0[5].uv
            && w0[2].uv == w1[1].uv
            && w0[2].uv == w1[3].uv
            && w0[2].uv == w3[3].uv // e
            && w0[4].uv == w1[0].uv // s
            && w2[0].uv == w3[1].uv
            && w2[0].uv == w4[3].uv // a
            && w4[1].uv == w4[6].uv // o
    })
}

fn match_confirm_location(line: &[Glyph], words: &[WordSpan]) -> bool {
    words.windows(6).any(|win| {
        if win[0].len() != 5
            || win[1].len() != 3
            || win[2].len() != 4
            || win[3].len() != 2
            || win[4].len() != 4
            || win[5].len() != 5
        {
            return false;
        }
        if !win[1..].iter().all(|w| is_space(w.gap_from_prev)) {
            return false;
        }
        let w0 = &line[win[0].start..win[0].end];
        let w1 = &line[win[1].start..win[1].end];
        let w2 = &line[win[2].start..win[2].end];
        let w3 = &line[win[3].start..win[3].end];
        let w4 = &line[win[4].start..win[4].end];
        let w5 = &line[win[5].start..win[5].end];
        w0[1].uv == w1[1].uv
            && w0[1].uv == w3[1].uv // o
            && w0[2].uv == w1[2].uv // u
            && w0[3].uv == w2[0].uv // l
            && w2[3].uv == w4[3].uv
            && w2[3].uv == w5[1].uv
            && w2[3].uv == w5[3].uv // e
    })
}

fn match_start_game(line: &[Glyph], words: &[WordSpan]) -> bool {
    words.windows(7).any(|win| {
        if win[0].len() != 2
            || win[1].len() != 3
            || win[2].len() != 4
            || win[3].len() != 2
            || win[4].len() != 5
            || win[5].len() != 3
            || win[6].len() != 5
        {
            return false;
        }
        if !win[1..].iter().all(|w| is_space(w.gap_from_prev)) {
            return false;
        }
        let w0 = &line[win[0].start..win[0].end];
        let w1 = &line[win[1].start..win[1].end];
        let w2 = &line[win[2].start..win[2].end];
        let w3 = &line[win[3].start..win[3].end];
        let w4 = &line[win[4].start..win[4].end];
        let w5 = &line[win[5].start..win[5].end];
        let w6 = &line[win[6].start..win[6].end];
        w0[1].uv == w1[1].uv
            && w0[1].uv == w3[1].uv // o
            && w2[1].uv == w4[2].uv
            && w2[1].uv == w6[1].uv // a
            && w2[3].uv == w3[0].uv
            && w2[3].uv == w4[1].uv
            && w2[3].uv == w4[4].uv
            && w2[3].uv == w5[0].uv // t
            && w5[2].uv == w6[3].uv // e
    })
}

#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    ChooseSlot,
    ConfirmLocation,
    ConfirmSelectedEmptySlot,
    WaitForWrite,
    StartGame,
    ContinueNotice,
}

#[derive(Default)]
pub(crate) struct CharacterSaveFlow {
    stage: Stage,
    save_prompt_age: u8,
    notice_cooldown: u8,
    buttons: u32,
    pulse_frames: u8,
    choice_moved: bool,
    automatic_write: bool,
    progress_screen: bool,
    notice_screen: bool,
}

impl CharacterSaveFlow {
    pub(crate) fn observe_savedata(&mut self, mode: u32, result: u32, root: &Path) {
        match mode {
            // After accepting the save prompt the game loads the character
            // container before it presents the slot picker.
            0 if self.save_prompt_age > 0 && matches!(result, 0 | LOAD_NO_DATA) => {
                self.save_prompt_age = 0;
                self.choice_moved = false;
                self.automatic_write = false;
                self.stage = if result == LOAD_NO_DATA && Self::has_no_save_folder(root) {
                    Stage::ChooseSlot
                } else {
                    // The player already agreed to save and will choose the slot.
                    Stage::ConfirmSelectedEmptySlot
                };
            }
            1 if matches!(
                self.stage,
                Stage::ChooseSlot
                    | Stage::ConfirmLocation
                    | Stage::ConfirmSelectedEmptySlot
                    | Stage::WaitForWrite
            ) =>
            {
                self.stage = if result == 0 && self.automatic_write {
                    Stage::StartGame
                } else {
                    Stage::Idle
                };
                self.choice_moved = false;
                self.automatic_write = false;
            }
            _ => {}
        }
    }

    pub(crate) fn buttons(&self) -> u32 {
        self.buttons
    }

    pub(crate) fn create_only(&self) -> bool {
        self.automatic_write
    }

    pub(crate) fn can_speed_up(&self) -> bool {
        self.progress_screen
    }

    pub(crate) fn is_memory_stick_screen(&self) -> bool {
        self.progress_screen || self.notice_screen
    }

    pub(crate) fn advance(
        &mut self,
        mut cues: ConfirmationCues,
        manual_buttons: u32,
        root: Option<&Path>,
        rendered: bool,
    ) {
        cues.resolve();
        if rendered {
            self.progress_screen =
                cues.shows(Prompt::CheckingMemoryStick) || cues.shows(Prompt::WritingSave);
            self.notice_screen = cues.shows(Prompt::MemoryStickNotice);
            if !self.notice_screen {
                self.notice_cooldown = 0;
            }
        }
        self.save_prompt_age = self.save_prompt_age.saturating_sub(1);
        self.notice_cooldown = self.notice_cooldown.saturating_sub(1);
        if cues.shows(Prompt::SaveCharacter) {
            self.save_prompt_age = 120;
            self.automatic_write = false;
        }
        if self.pulse_frames > 0 {
            self.pulse_frames -= 1;
            if self.pulse_frames == 0 {
                self.buttons = 0;
            }
            return;
        }
        if manual_buttons != 0 {
            match self.stage {
                Stage::ChooseSlot if cues.shows(Prompt::ChooseSlot) => self.stage = Stage::Idle,
                Stage::ConfirmLocation if cues.shows(Prompt::ConfirmLocation) => {
                    self.stage = Stage::Idle;
                }
                // The confirm tap that selected this slot may still be down.
                Stage::ConfirmSelectedEmptySlot
                    if cues.shows(Prompt::ConfirmLocation) && manual_buttons & !CONFIRM != 0 =>
                {
                    self.stage = Stage::Idle;
                }
                Stage::StartGame if cues.shows(Prompt::StartGame) => self.stage = Stage::Idle,
                _ => {}
            }
            return;
        }
        if cues.shows(Prompt::MemoryStickNotice) {
            if self.notice_cooldown == 0 {
                self.press(CONFIRM);
                self.notice_cooldown = 20;
                if matches!(self.stage, Stage::ContinueNotice) {
                    self.stage = Stage::Idle;
                }
            }
            return;
        }
        match self.stage {
            Stage::ChooseSlot if cues.shows(Prompt::ChooseSlot) => {
                self.stage = Stage::Idle;
                if root.is_some_and(Self::has_no_save_folder) {
                    self.press(CONFIRM);
                    self.stage = Stage::ConfirmLocation;
                    self.choice_moved = false;
                }
            }
            Stage::ConfirmLocation if cues.shows(Prompt::ConfirmLocation) => {
                if root.is_some_and(Self::has_no_save_folder) {
                    self.automatic_write = cues.yes_selected[1];
                    self.confirm_yes(&cues, 1, Stage::WaitForWrite);
                } else {
                    self.stage = Stage::Idle;
                }
            }
            Stage::ConfirmSelectedEmptySlot if cues.shows(Prompt::ConfirmLocation) => {
                // Occupied slots use a different prompt and require explicit consent.
                self.confirm_yes(&cues, 1, Stage::WaitForWrite);
            }
            Stage::StartGame if cues.shows(Prompt::StartGame) => {
                self.confirm_yes(&cues, 0, Stage::ContinueNotice);
            }
            _ => {}
        }
    }

    fn has_no_save_folder(root: &Path) -> bool {
        matches!(root.join("ULJM05800").try_exists(), Ok(false))
    }

    fn confirm_yes(&mut self, cues: &ConfirmationCues, row: usize, next: Stage) {
        if cues.yes_selected[row] {
            self.press(CONFIRM);
            self.stage = next;
        } else if cues.no_selected[row] && !self.choice_moved {
            self.press(LEFT);
            self.choice_moved = true;
        }
    }

    fn press(&mut self, buttons: u32) {
        self.buttons = buttons;
        self.pulse_frames = 3;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(prompt: Prompt) -> ConfirmationCues {
        let mut cues = ConfirmationCues::default();
        cues.glyphs[prompt as usize] = 0b111;
        cues
    }

    fn observe_line(cues: &mut ConfirmationCues, mut x: i16, y: i16, text: &str, color: u32) {
        for ch in text.chars() {
            if ch == ' ' {
                x += 7;
                continue;
            }
            if ch == '\u{25CB}' {
                // Button icon gap matching the PSP circle button glyph width.
                x += 21;
                continue;
            }
            // Assign an arbitrary dynamic-like (u, v) uniquely determined by char value.
            let code = ch as u32;
            let u = ((code * 16) % 256) as f32;
            let v = (((code * 3) % 14) * 18) as f32;
            cues.observe(f32::from(x), f32::from(y), u, v, color);
            x += 7;
        }
    }

    #[test]
    fn automatic_slot_choice_requires_save_consent_and_an_empty_directory() {
        let probe =
            std::env::temp_dir().join(format!("mhp3rd-confirm-test-{}", std::process::id()));
        std::fs::create_dir(&probe).unwrap();
        let mut flow = CharacterSaveFlow::default();
        flow.observe_savedata(0, LOAD_NO_DATA, &probe);
        flow.advance(cue(Prompt::ChooseSlot), 0, Some(&probe), true);
        assert_eq!(flow.buttons(), 0);

        flow.advance(cue(Prompt::SaveCharacter), CONFIRM, Some(&probe), true);
        flow.observe_savedata(0, LOAD_NO_DATA, &probe);
        flow.advance(cue(Prompt::ChooseSlot), 0, Some(&probe), true);
        assert_eq!(flow.buttons(), CONFIRM);
        for _ in 0..3 {
            flow.advance(ConfirmationCues::default(), 0, Some(&probe), true);
        }
        let mut location = cue(Prompt::ConfirmLocation);
        location.yes_selected[1] = true;
        flow.advance(location, 0, Some(&probe), true);
        assert_eq!(flow.buttons(), CONFIRM);
        assert!(flow.create_only());
        flow.observe_savedata(1, 0, &probe);
        for _ in 0..3 {
            flow.advance(ConfirmationCues::default(), 0, Some(&probe), true);
        }
        let mut start = cue(Prompt::StartGame);
        start.yes_selected[0] = true;
        flow.advance(start, 0, Some(&probe), true);
        assert_eq!(flow.buttons(), CONFIRM);
        assert!(!flow.create_only());

        let mut flow = CharacterSaveFlow::default();
        let existing = probe.join("ULJM05800");
        std::fs::create_dir(&existing).unwrap();
        flow.advance(cue(Prompt::SaveCharacter), CONFIRM, Some(&probe), true);
        flow.observe_savedata(0, 0, &probe);
        flow.advance(cue(Prompt::CheckingMemoryStick), 0, Some(&probe), true);
        assert!(flow.can_speed_up());
        flow.advance(ConfirmationCues::default(), 0, Some(&probe), false);
        assert!(flow.can_speed_up());
        flow.advance(cue(Prompt::ChooseSlot), 0, Some(&probe), true);
        assert!(!flow.can_speed_up());
        flow.advance(cue(Prompt::ConfirmLocation), 0, Some(&probe), true);
        assert_eq!(flow.buttons(), 0);
        for yes_selected in [false, true] {
            let mut overwrite = ConfirmationCues::default();
            observe_line(&mut overwrite, 153, 111, "Character already exists.", 0xffff_ffff);
            observe_line(
                &mut overwrite,
                121,
                127,
                "Delete previously saved character?",
                0xffff_ffff,
            );
            let (yes_color, no_color) = if yes_selected {
                (HIGHLIGHT_COLOR, 0xffff_ffff)
            } else {
                (0xffff_ffff, HIGHLIGHT_COLOR)
            };
            observe_line(&mut overwrite, 202, 183, "Yes", yes_color);
            observe_line(&mut overwrite, 265, 183, "No", no_color);
            flow.advance(overwrite, 0, Some(&probe), true);
            assert_eq!(flow.buttons(), 0);
            assert!(!flow.create_only());
        }

        let mut location = cue(Prompt::ConfirmLocation);
        location.no_selected[1] = true;
        flow.advance(location, CONFIRM, Some(&probe), true);
        assert_eq!(flow.buttons(), 0);
        let mut location = cue(Prompt::ConfirmLocation);
        location.no_selected[1] = true;
        flow.advance(location, 0, Some(&probe), true);
        assert_eq!(flow.buttons(), LEFT);
        for _ in 0..3 {
            flow.advance(ConfirmationCues::default(), 0, Some(&probe), true);
        }
        let mut location = cue(Prompt::ConfirmLocation);
        location.yes_selected[1] = true;
        flow.advance(location, 0, Some(&probe), true);
        assert_eq!(flow.buttons(), CONFIRM);
        assert!(!flow.create_only());
        flow.observe_savedata(1, 0, &probe);
        for _ in 0..3 {
            flow.advance(ConfirmationCues::default(), 0, Some(&probe), true);
        }
        let mut start = cue(Prompt::StartGame);
        start.yes_selected[0] = true;
        flow.advance(start, 0, Some(&probe), true);
        assert_eq!(flow.buttons(), 0);

        std::fs::remove_dir(existing).unwrap();
        std::fs::remove_dir(probe).unwrap();
    }

    #[test]
    fn continue_and_shifted_memory_stick_notices_auto_confirm_and_speed_up() {
        let mut flow = CharacterSaveFlow::default();

        // Checking Memory Stick on Continue / Boot / In-Game (Stage::Idle) enables speed up.
        let mut checking = ConfirmationCues::default();
        observe_line(&mut checking, 128, 111, "Checking for Memory Stick Duo", 0xffff_ffff);
        observe_line(
            &mut checking,
            104,
            143,
            "Please do not turn off the PSP",
            0xffff_ffff,
        );
        flow.advance(checking, 0, None, true);
        assert!(flow.can_speed_up());
        assert!(flow.is_memory_stick_screen());
        assert_eq!(flow.buttons(), 0);

        // Continue's shifted-y notice ("Character selected." pushes body lines down by 8px)
        // turns speed up off and auto-confirms even when stage is Idle.
        let mut notice = ConfirmationCues::default();
        observe_line(&mut notice, 174, 103, "Character selected.", 0xffff_ffff);
        observe_line(
            &mut notice,
            90,
            119,
            "Please do not remove the Memory Stick Duo",
            0xffff_ffff,
        );
        observe_line(
            &mut notice,
            86,
            135,
            "while playing Monster Hunter Portable 3rd",
            0xffff_ffff,
        );
        observe_line(&mut notice, 170, 183, "Press \u{25CB} to continue", 0xffff_ffff);
        flow.advance(notice, 0, None, true);
        assert!(!flow.can_speed_up());
        assert!(flow.is_memory_stick_screen());
        assert_eq!(flow.buttons(), CONFIRM);
        flow.advance(ConfirmationCues::default(), 0, None, false);
        assert!(flow.is_memory_stick_screen());
        flow.advance(cue(Prompt::ChooseSlot), 0, None, true);
        assert!(!flow.is_memory_stick_screen());
    }

    #[test]
    fn saving_progress_speeds_up_and_non_memory_stick_splash_does_not_auto_confirm() {
        let mut flow = CharacterSaveFlow::default();

        // Non-Memory Stick screen with "Press O to continue" must NOT auto-confirm.
        let mut splash = ConfirmationCues::default();
        observe_line(&mut splash, 174, 143, "English Patch Team", 0xffff_ffff);
        observe_line(&mut splash, 170, 183, "Press \u{25CB} to continue", 0xffff_ffff);
        flow.advance(splash, 0, None, true);
        assert_eq!(flow.buttons(), 0);
        assert!(!flow.can_speed_up());
        assert!(!flow.is_memory_stick_screen());

        // "Saving..." Memory Stick progress screen speeds up in Stage::Idle (in-game / Continue).
        let mut saving = ConfirmationCues::default();
        observe_line(&mut saving, 209, 111, "Saving...", 0xffff_ffff);
        observe_line(&mut saving, 145, 143, "Please do not remove the", 0xffff_ffff);
        observe_line(&mut saving, 165, 159, "Memory Stick Duo", 0xffff_ffff);
        flow.advance(saving, 0, None, true);
        assert!(flow.can_speed_up());
        assert_eq!(flow.buttons(), 0);
    }

    #[test]
    fn yes_no_selection_detects_highlight_independently_of_atlas_slot() {
        let mut cues = ConfirmationCues::default();
        observe_line(&mut cues, 135, 119, "Do you want to start the game?", 0xffff_ffff);
        observe_line(&mut cues, 202, 183, "Yes", HIGHLIGHT_COLOR);
        observe_line(&mut cues, 265, 183, "No", 0xffff_ffff);
        cues.resolve();
        assert!(cues.shows(Prompt::StartGame));
        assert!(cues.yes_selected[0]);
        assert!(!cues.no_selected[0]);
    }

    #[test]
    fn recognizes_the_character_creation_save_prompt() {
        let mut cues = ConfirmationCues::default();
        observe_line(&mut cues, 170, 119, "Save this character?", 0xffff_ffff);
        cues.resolve();
        assert!(cues.shows(Prompt::SaveCharacter));
    }

    #[test]
    fn manual_slot_input_disables_automatic_confirmation() {
        let mut flow = CharacterSaveFlow {
            stage: Stage::ChooseSlot,
            ..Default::default()
        };
        flow.advance(cue(Prompt::ChooseSlot), LEFT, None, true);
        assert!(matches!(flow.stage, Stage::Idle));
        assert_eq!(flow.buttons(), 0);
        assert!(!flow.create_only());
    }
}
