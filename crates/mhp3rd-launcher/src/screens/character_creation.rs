use super::{ButtonPulseQueue, GameScreen, ScreenInput, PSP_CIRCLE, PSP_CROSS};

/// Handles mouse interactions on the Character Creation screen.
pub fn handle(input: &ScreenInput<'_>, pulses: &mut ButtonPulseQueue) -> Option<GameScreen> {
    let pos = input.hover_pos?;
    if !input.rect.contains(pos) {
        return None;
    }
    if input.left_click {
        pulses.push(PSP_CIRCLE);
    }
    if input.right_click {
        pulses.push(PSP_CROSS);
    }
    None
}
