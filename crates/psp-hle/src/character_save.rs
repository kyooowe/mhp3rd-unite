use std::collections::HashMap;
use std::path::Path;

use crate::memory::PspMemory;

const CONFIRM: u32 = 0x2000;
const LEFT: u32 = 0x80;

enum Prompt {
    SaveCharacter,
    ChooseSlot,
    ConfirmLocation,
    StartGame,
    MemoryStickNotice,
    CheckingMemoryStick,
    WritingSave,
}

#[derive(Default)]
pub(crate) struct ConfirmationCues {
    glyphs: [u8; 7],
    yes_selected: [bool; 2],
    no_selected: [bool; 2],
}

impl ConfirmationCues {
    pub(crate) fn observe(&mut self, x: f32, y: f32, u: f32, v: f32, color: u32) {
        use Prompt::*;
        // Screen and atlas coordinates of three letters per English NPJB40001
        // prompt. Each complete signature distinguishes it from other dialogs.
        let glyph = (x as u16, y as u16, u as u16, v as u16);
        let (prompt, letter) = match glyph {
            (170, 119, 32, 162) => (SaveCharacter, 0),
            (184, 119, 192, 162) => (SaveCharacter, 1),
            (303, 119, 48, 144) => (SaveCharacter, 2),
            (135, 228, 112, 162) => (ChooseSlot, 0),
            (184, 228, 160, 162) => (ChooseSlot, 1),
            (338, 228, 96, 162) => (ChooseSlot, 2),
            (142, 220, 0, 198) => (ConfirmLocation, 0),
            (170, 220, 176, 162) => (ConfirmLocation, 1),
            (331, 220, 48, 144) => (ConfirmLocation, 2),
            (135, 119, 64, 162) => (StartGame, 0),
            (240, 119, 160, 162) => (StartGame, 1),
            (338, 119, 48, 144) => (StartGame, 2),
            (90, 111, 112, 162) => (MemoryStickNotice, 0),
            (352, 127, 48, 0) => (MemoryStickNotice, 1),
            (303, 183, 96, 144) => (MemoryStickNotice, 2),
            (128, 111, 64, 144) => (CheckingMemoryStick, 0),
            (191, 111, 192, 144) => (CheckingMemoryStick, 1),
            (345, 111, 96, 162) => (CheckingMemoryStick, 2),
            (209, 111, 32, 162) => (WritingSave, 0),
            (237, 111, 160, 144) => (WritingSave, 1),
            (265, 111, 96, 162) => (WritingSave, 2),
            (202, 183 | 236, 192, 198) if color == 0xff00_84ff => {
                self.yes_selected[usize::from(glyph.1 == 236)] = true;
                return;
            }
            (265, 183 | 236, 240, 180) if color == 0xff00_84ff => {
                self.no_selected[usize::from(glyph.1 == 236)] = true;
                return;
            }
            _ => return,
        };
        self.glyphs[prompt as usize] |= 1 << letter;
    }

    fn shows(&self, prompt: Prompt) -> bool {
        self.glyphs[prompt as usize] == 0b111
    }
}

#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    ChooseSlot,
    ConfirmLocation,
    WaitForWrite,
    StartGame,
    ContinueNotice,
    EnteringGame,
}

#[derive(Default)]
pub(crate) struct CharacterSaveFlow {
    stage: Stage,
    save_prompt_age: u8,
    buttons: u32,
    pulse_frames: u8,
    choice_moved: bool,
    automatic_write: bool,
    progress_screen: bool,
}

impl CharacterSaveFlow {
    pub(crate) fn observe_savedata(&mut self, mode: u32, result: u32, root: &Path) {
        match mode {
            // After accepting the save prompt the game loads the character
            // container before it presents the slot picker.
            0 if self.save_prompt_age > 0 && matches!(result, 0 | 0x8011_0307) => {
                self.save_prompt_age = 0;
                self.automatic_write = false;
                self.stage = if Self::has_no_save_folder(root) {
                    Stage::ChooseSlot
                } else {
                    Stage::WaitForWrite
                };
            }
            1 if matches!(
                self.stage,
                Stage::ChooseSlot | Stage::ConfirmLocation | Stage::WaitForWrite
            ) =>
            {
                self.stage = if result == 0 {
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
            && matches!(
                self.stage,
                Stage::ChooseSlot | Stage::WaitForWrite | Stage::StartGame
            )
    }

    pub(crate) fn advance(
        &mut self,
        cues: ConfirmationCues,
        manual_buttons: u32,
        root: Option<&Path>,
        rendered: bool,
    ) {
        if rendered {
            self.progress_screen =
                cues.shows(Prompt::CheckingMemoryStick) || cues.shows(Prompt::WritingSave);
        }
        self.save_prompt_age = self.save_prompt_age.saturating_sub(1);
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
            return;
        }
        match self.stage {
            Stage::ChooseSlot if cues.shows(Prompt::ChooseSlot) => {
                self.stage = Stage::WaitForWrite;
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
                    self.stage = Stage::WaitForWrite;
                }
            }
            Stage::StartGame if cues.shows(Prompt::StartGame) => {
                self.confirm_yes(&cues, 0, Stage::ContinueNotice);
            }
            Stage::ContinueNotice if cues.shows(Prompt::MemoryStickNotice) => {
                self.press(CONFIRM);
                self.stage = Stage::EnteringGame;
            }
            _ => {}
        }
    }

    pub(crate) fn finish_intro_movie(
        &mut self,
        mem: &PspMemory,
        caller: u32,
        handle: u32,
        flags: &mut HashMap<u32, u32>,
    ) {
        if !matches!(self.stage, Stage::EnteringGame) || caller != 0x0a00_5d1c {
            return;
        }
        let Some(context) = handle.checked_sub(0x83c) else {
            return;
        };
        // Only the verified NPJB40001 village-intro player state. Its workers
        // poll bit 3 for end-of-stream and release their buffers before loading.
        if !mem.is_valid_range(context, 0x83c)
            || mem.read_u32(context) != 0x0069_0006
            || mem.read_u32(context + 12) != u32::from_le_bytes(*b"PSMF")
        {
            return;
        }
        if let Some(flags) = flags.get_mut(&mem.read_u32(context + 0x830)) {
            *flags |= 0x08;
            self.stage = Stage::Idle;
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

    #[test]
    fn automatic_slot_choice_requires_save_consent_and_an_empty_directory() {
        let probe =
            std::env::temp_dir().join(format!("mhp3rd-confirm-test-{}", std::process::id()));
        std::fs::create_dir(&probe).unwrap();
        let mut flow = CharacterSaveFlow::default();
        flow.observe_savedata(0, 0x8011_0307, &probe);
        flow.advance(cue(Prompt::ChooseSlot), 0, Some(&probe), true);
        assert_eq!(flow.buttons(), 0);

        flow.advance(cue(Prompt::SaveCharacter), CONFIRM, Some(&probe), true);
        flow.observe_savedata(0, 0x8011_0307, &probe);
        flow.advance(cue(Prompt::ChooseSlot), 0, Some(&probe), true);
        assert_eq!(flow.buttons(), CONFIRM);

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
        flow.observe_savedata(1, 0x8011_0385, &probe);
        let mut start = cue(Prompt::StartGame);
        start.yes_selected[0] = true;
        flow.advance(start, 0, Some(&probe), true);
        assert_eq!(flow.buttons(), 0);

        std::fs::remove_dir(existing).unwrap();
        std::fs::remove_dir(probe).unwrap();
    }
}
