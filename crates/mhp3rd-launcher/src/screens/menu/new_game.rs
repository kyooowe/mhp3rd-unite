use crate::screens::{ButtonPulseQueue, GameScreen, ScreenInput, PSP_CIRCLE, PSP_CROSS};

pub const CENTER_Y: f32 = 68.4;

/// Handles mouse interactions inside the New Game flow before Character Creation.
pub fn handle(input: &ScreenInput<'_>, pulses: &mut ButtonPulseQueue) -> Option<GameScreen> {
    let pos = input.hover_pos?;
    if !input.rect.contains(pos) {
        return None;
    }
    if input.left_click {
        pulses.push(PSP_CIRCLE);
        return Some(GameScreen::CharacterCreation);
    }
    if input.right_click {
        pulses.push(PSP_CROSS);
        return Some(GameScreen::MainMenu);
    }
    None
}
