use super::{ButtonPulseQueue, ScreenInput, PSP_CIRCLE, PSP_CROSS};

/// Handles mouse interactions on the intro / splash / red title screens.
pub fn handle(input: &ScreenInput<'_>, pulses: &mut ButtonPulseQueue) {
    let Some(pos) = input.hover_pos else {
        return;
    };
    if !input.rect.contains(pos) {
        return;
    }
    if input.left_click {
        pulses.push(PSP_CIRCLE);
    }
    if input.right_click {
        pulses.push(PSP_CROSS);
    }
}
