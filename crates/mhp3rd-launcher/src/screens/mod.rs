pub mod character_creation;
pub mod intro;
pub mod menu;

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use eframe::egui;

pub const PSP_START: u32 = 0x0000_0008;
pub const PSP_UP: u32 = 0x0000_0010;
pub const PSP_DOWN: u32 = 0x0000_0040;
pub const PSP_CIRCLE: u32 = 0x0000_2000;
pub const PSP_CROSS: u32 = 0x0000_4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameScreen {
    Intro,
    MainMenu,
    NewGame,
    Continue,
    Options,
    Download,
    CharacterCreation,
    InGame,
}

pub struct ScreenInput<'a> {
    pub ctx: &'a egui::Context,
    pub painter: &'a egui::Painter,
    pub rect: egui::Rect,
    pub hover_pos: Option<egui::Pos2>,
    pub left_click: bool,
    pub right_click: bool,
    pub manual_buttons: u32,
}

#[derive(Default)]
pub struct ButtonPulseQueue {
    queue: VecDeque<u32>,
    active: Option<(u32, Instant)>,
    cooldown_until: Option<Instant>,
}

impl ButtonPulseQueue {
    pub fn push(&mut self, button: u32) {
        self.queue.push_back(button);
    }

    pub fn tick(&mut self) -> u32 {
        let now = Instant::now();
        if let Some((btn, until)) = self.active {
            if now >= until {
                self.active = None;
                self.cooldown_until = Some(now + Duration::from_millis(25));
            } else {
                return btn;
            }
        }
        if let Some(until) = self.cooldown_until {
            if now < until {
                return 0;
            }
            self.cooldown_until = None;
        }
        if let Some(next_btn) = self.queue.pop_front() {
            self.active = Some((next_btn, now + Duration::from_millis(35)));
            return next_btn;
        }
        0
    }
}

pub struct ScreenRouter {
    pub active_screen: GameScreen,
    pub menu_state: menu::MainMenuState,
    pub pulses: ButtonPulseQueue,
}

impl Default for ScreenRouter {
    fn default() -> Self {
        Self {
            active_screen: GameScreen::Intro,
            menu_state: menu::MainMenuState::default(),
            pulses: ButtonPulseQueue::default(),
        }
    }
}

impl ScreenRouter {
    pub fn update(
        &mut self,
        input: ScreenInput<'_>,
        on_title_menu: bool,
        on_menu_screen: bool,
    ) -> (u32, Option<u8>) {
        self.active_screen = if on_title_menu {
            GameScreen::MainMenu
        } else if !on_menu_screen {
            GameScreen::InGame
        } else {
            match self.active_screen {
                GameScreen::NewGame => GameScreen::NewGame,
                GameScreen::Continue => GameScreen::Continue,
                GameScreen::Options => GameScreen::Options,
                GameScreen::Download => GameScreen::Download,
                GameScreen::CharacterCreation => GameScreen::CharacterCreation,
                GameScreen::Intro | GameScreen::MainMenu | GameScreen::InGame => GameScreen::Intro,
            }
        };

        if on_title_menu {
            self.active_screen = GameScreen::MainMenu;
        }

        let mut desired_menu_row = None;
        match self.active_screen {
            GameScreen::Intro => intro::handle(&input, &mut self.pulses),
            GameScreen::MainMenu => {
                if let Some(next) = menu::handle(
                    &input,
                    &mut self.menu_state,
                    &mut self.pulses,
                    &mut desired_menu_row,
                ) {
                    self.active_screen = next;
                }
            }
            GameScreen::NewGame => {
                if let Some(next) = menu::new_game::handle(&input, &mut self.pulses) {
                    self.active_screen = next;
                }
            }
            GameScreen::Continue => {
                if let Some(next) = menu::continue_game::handle(&input, &mut self.pulses) {
                    self.active_screen = next;
                }
            }
            GameScreen::Options => {
                if let Some(next) = menu::options::handle(&input, &mut self.pulses) {
                    self.active_screen = next;
                }
            }
            GameScreen::Download => {
                if let Some(next) = menu::download::handle(&input, &mut self.pulses) {
                    self.active_screen = next;
                }
            }
            GameScreen::CharacterCreation => {
                if let Some(next) = character_creation::handle(&input, &mut self.pulses) {
                    self.active_screen = next;
                }
            }
            GameScreen::InGame => {
                self.menu_state.reset();
            }
        }

        (self.pulses.tick(), desired_menu_row)
    }
}
