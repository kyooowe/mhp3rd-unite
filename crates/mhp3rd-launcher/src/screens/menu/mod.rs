pub mod continue_game;
pub mod download;
pub mod new_game;
pub mod options;

use eframe::egui;

use super::{ButtonPulseQueue, GameScreen, ScreenInput, PSP_CIRCLE, PSP_CROSS, PSP_DOWN, PSP_UP};

pub struct MenuItemSpec {
    pub screen: GameScreen,
    pub center_y: f32,
}

pub const MENU_ITEMS: [MenuItemSpec; 4] = [
    MenuItemSpec { screen: GameScreen::NewGame, center_y: new_game::CENTER_Y },
    MenuItemSpec { screen: GameScreen::Continue, center_y: continue_game::CENTER_Y },
    MenuItemSpec { screen: GameScreen::Options, center_y: options::CENTER_Y },
    MenuItemSpec { screen: GameScreen::Download, center_y: download::CENTER_Y },
];

#[derive(Default)]
pub struct MainMenuState {
    pub cursor_row: usize,
    pub last_pointer_pos: Option<egui::Pos2>,
    pub prev_manual_dpad: u32,
}

impl MainMenuState {
    pub fn reset(&mut self) {
        self.cursor_row = 0;
        self.last_pointer_pos = None;
    }
}

/// Detects whether the current framebuffer is showing the main oval parchment menu.
pub fn detect_title_menu(pixels: &[egui::Color32], width: usize, scale: usize) -> bool {
    let is_parchment = |px: usize, py: usize| -> bool {
        let idx = (py * scale) * width + (px * scale);
        pixels.get(idx).is_some_and(|c| c.r() > 170 && c.g() > 140 && c.b() > 110)
    };
    let is_gold_corner = |px: usize, py: usize| -> bool {
        let idx = (py * scale) * width + (px * scale);
        pixels.get(idx).is_some_and(|c| c.r() > 80 && c.g() > 50 && c.b() < 55)
    };
    is_parchment(240, 48)
        && is_parchment(240, 220)
        && is_gold_corner(12, 12)
        && is_gold_corner(468, 12)
}

/// Handles hover, Yukumo highlight rendering, and click navigation on the main oval menu.
pub fn handle(
    input: &ScreenInput<'_>,
    state: &mut MainMenuState,
    pulses: &mut ButtonPulseQueue,
    desired_row_out: &mut Option<u8>,
) -> Option<GameScreen> {
    let dpad = input.manual_buttons & (PSP_UP | PSP_DOWN);
    let rising = dpad & !state.prev_manual_dpad;
    if (rising & PSP_UP) != 0 {
        state.cursor_row = state.cursor_row.saturating_sub(1);
    }
    if (rising & PSP_DOWN) != 0 {
        state.cursor_row = (state.cursor_row + 1).min(MENU_ITEMS.len() - 1);
    }
    state.prev_manual_dpad = dpad;

    let pos = input.hover_pos?;
    if !input.rect.contains(pos) || input.rect.width() <= 1.0 || input.rect.height() <= 1.0 {
        return None;
    }

    let psp_x = ((pos.x - input.rect.min.x) / input.rect.width()) * 480.0;
    let psp_y = ((pos.y - input.rect.min.y) / input.rect.height()) * 272.0;

    let mut next_screen = None;
    if (46.0..=240.0).contains(&psp_x) && (52.0..=196.0).contains(&psp_y) {
        input.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        let target_row = MENU_ITEMS
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (a.center_y - psp_y).abs().total_cmp(&(b.center_y - psp_y).abs()))
            .map(|(i, _)| i)
            .unwrap_or(0);

        draw_yukumo_highlight(input.painter, input.rect, MENU_ITEMS[target_row].center_y);

        if state.last_pointer_pos != Some(pos) || input.left_click {
            *desired_row_out = Some(target_row as u8);
            state.cursor_row = target_row;
        }
        if input.left_click {
            next_screen = Some(MENU_ITEMS[target_row].screen);
        }
    }

    if input.left_click {
        pulses.push(PSP_CIRCLE);
    }
    if input.right_click {
        pulses.push(PSP_CROSS);
        next_screen = Some(GameScreen::Intro);
    }
    state.last_pointer_pos = Some(pos);
    next_screen
}

fn draw_yukumo_highlight(painter: &egui::Painter, rect: egui::Rect, center_y_psp: f32) {
    let row_y0 = rect.min.y + ((center_y_psp - 12.0) / 272.0) * rect.height();
    let row_y1 = rect.min.y + ((center_y_psp + 12.0) / 272.0) * rect.height();
    let row_x0 = rect.min.x + (44.0 / 480.0) * rect.width();
    let row_x1 = rect.min.x + (236.0 / 480.0) * rect.width();
    let row_rect = egui::Rect::from_min_max(egui::pos2(row_x0, row_y0), egui::pos2(row_x1, row_y1));

    painter.rect_filled(
        row_rect.expand(2.0),
        8.0,
        egui::Color32::from_rgba_unmultiplied(184, 56, 44, 34),
    );
    painter.rect(
        row_rect,
        6.0,
        egui::Color32::from_rgba_unmultiplied(22, 34, 56, 78),
        egui::Stroke::new(
            1.5_f32,
            egui::Color32::from_rgba_unmultiplied(228, 180, 82, 195),
        ),
        egui::StrokeKind::Inside,
    );
    let accent_w = (row_rect.height() * 0.16).clamp(3.0, 6.0);
    let accent_rect = egui::Rect::from_min_max(
        egui::pos2(row_rect.min.x + 2.0, row_rect.min.y + 3.0),
        egui::pos2(row_rect.min.x + 2.0 + accent_w, row_rect.max.y - 3.0),
    );
    painter.rect_filled(
        accent_rect,
        2.0,
        egui::Color32::from_rgba_unmultiplied(214, 69, 53, 225),
    );
    let cy = row_rect.center().y;
    let cx = rect.min.x + (56.0 / 480.0) * rect.width();
    let r = (row_rect.height() * 0.17).clamp(3.0, 5.5);
    painter.add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(cx, cy - r),
            egui::pos2(cx + r, cy),
            egui::pos2(cx, cy + r),
            egui::pos2(cx - r, cy),
        ],
        egui::Color32::from_rgba_unmultiplied(238, 194, 98, 235),
        egui::Stroke::NONE,
    ));
}
