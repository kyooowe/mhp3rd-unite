//! Control visibility follows guest scene changes, independently of FPS.
use psp_hle::{cpu::CpuState, memory::PspMemory};
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Scene {
    #[default]
    Loading,
    Controls,
    Movie,
    Entrance,
    ItemBox,
}

// Keep a skip request tied to the scene that displayed the button. A late
// touch must never send Start to a menu or skip a subsequent scene.
#[derive(Default)]
pub struct Visibility(AtomicU8);
const SKIP: u8 = 0x80;

impl Visibility {
    pub fn get(&self) -> Scene {
        match self.0.load(Relaxed) & !SKIP {
            1 => Scene::Controls,
            2 => Scene::Movie,
            3 => Scene::Entrance,
            4 => Scene::ItemBox,
            _ => Scene::Loading,
        }
    }

    pub fn publish(&self, scene: Scene) {
        if self.get() != scene {
            self.0.store(scene as u8, Relaxed);
        }
    }

    pub fn skip(&self, scene: Scene) {
        if matches!(scene, Scene::Movie | Scene::Entrance) {
            let _ = self
                .0
                .compare_exchange(scene as u8, scene as u8 | SKIP, Relaxed, Relaxed);
        }
    }

    pub fn skipping(&self, scene: Scene) -> bool {
        self.0.load(Relaxed) == (scene as u8 | SKIP)
    }
}

// Send the game's own skip input. Some scripts ignore input during the
// opening fade, so retry with a release gap while the same scene is active.
#[derive(Default)]
pub struct SkipPulse(u8);

impl SkipPulse {
    pub fn buttons(&mut self, visibility: &Visibility) -> u32 {
        let button = if visibility.skipping(Scene::Entrance) {
            0x0001 // Select
        } else if visibility.skipping(Scene::Movie) {
            0x2000 // Circle
        } else {
            self.0 = 0;
            return 0;
        };
        let pressed = self.0 < 6;
        self.0 = (self.0 + 1) % 16;
        if pressed { button } else { 0 }
    }
}

#[derive(Default)]
pub struct Detector {
    loading: bool,
    world: u32,
    waiting: bool,
    entrance: bool,
}

impl Detector {
    pub fn update(
        &mut self,
        cpu: &mut CpuState,
        mem: &PspMemory,
        booting: bool,
        lists: bool,
        draws_3d: bool,
    ) -> Scene {
        use Scene::*;
        let glyph = cpu.ge.take_loading_glyph();
        if lists && !cpu.ge.skip_render {
            self.loading = glyph && !draws_3d;
        }
        if booting {
            return Loading;
        }
        if cpu.osk.request.is_some() || cpu.is_memory_stick_screen() {
            self.loading = false;
            return Controls;
        }
        if cpu.is_playing_movie() {
            self.loading = false;
            return Movie;
        }
        let task = mem.read_u32(0x0a05_e620);
        let quest = task == u32::from_le_bytes(*b"game");
        let lobby = task == u32::from_le_bytes(*b"lobb");
        if self.world != task {
            self.world = task;
            self.waiting = quest || lobby;
            self.entrance = false;
        }
        if draws_3d && !cpu.ge.skip_render {
            self.waiting = false;
            self.loading = false;
        }
        if self.loading {
            return Loading;
        }
        if let Some(menu) = psp_hle::mouse_menu::active(mem) {
            return menu_scene(menu, cpu.ge.menu_cues.supply.is_some());
        }
        if self.waiting {
            return Loading;
        }
        if quest && psp_hle::mouse_camera::gameplay(mem) {
            // Scripted monster entrances keep gameplay() true. The hunter's
            // low flags change from 4 to 1 when player control resumes.
            if let Some(actor) = psp_hle::weapon::hunter(mem) {
                let scripted = mem.read_u8(actor + 0x27c) & 7 == 4;
                if scripted && (self.entrance || (draws_3d && !cpu.ge.quest_hud_visible())) {
                    self.entrance = true;
                    return Entrance;
                }
            }
        }
        self.entrance = false;
        Controls
    }
}

fn menu_scene(menu: psp_hle::mouse_menu::Menu, supply: bool) -> Scene {
    use psp_hle::mouse_menu::Menu;
    if cfg!(not(target_os = "android"))
        && (menu == Menu::Box || (menu == Menu::Interaction && supply))
    {
        Scene::ItemBox
    } else {
        Scene::Controls
    }
}

#[cfg(not(target_os = "android"))]
#[derive(Default)]
pub struct SkipInput {
    down: u32,
    consumed: u32,
}

#[cfg(not(target_os = "android"))]
impl SkipInput {
    // Require a fresh Start or Select press and swallow it through release so skipping
    // cannot also open the pause menu on the first interactive frame.
    pub fn filter(&mut self, visibility: &Visibility, buttons: u32) -> u32 {
        let scene = visibility.get();
        let skip = buttons & (crate::PSP_START_BUTTON | 1);
        let cutscene = matches!(scene, Scene::Movie | Scene::Entrance);
        if cutscene && skip & !self.down != 0 {
            visibility.skip(scene);
        }
        self.down = skip;
        self.consumed &= skip;
        if cutscene {
            self.consumed |= skip;
            0
        } else {
            buttons & !self.consumed
        }
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use psp_hle::mouse_menu::Menu;

    #[test]
    fn only_storage_and_supply_interactions_use_box_hints() {
        assert_eq!(menu_scene(Menu::Box, false), Scene::ItemBox);
        assert_eq!(menu_scene(Menu::Interaction, true), Scene::ItemBox);
        assert_eq!(menu_scene(Menu::Interaction, false), Scene::Controls);
        assert_eq!(menu_scene(Menu::Start, true), Scene::Controls);
    }

    #[test]
    fn native_skip_retries_and_stops_at_scene_change() {
        let vis = Visibility::default();
        let mut pulse = SkipPulse::default();
        for (scene, key) in [(Scene::Entrance, 1), (Scene::Movie, 0x2000)] {
            vis.publish(scene);
            assert_eq!(pulse.buttons(&vis), 0);
            vis.skip(scene);
            for tick in 0..19 {
                assert_eq!(pulse.buttons(&vis), if tick % 16 < 6 { key } else { 0 });
            }
            vis.publish(Scene::Controls);
            assert_eq!(pulse.buttons(&vis), 0);
        }
    }

    #[test]
    fn select_skips_entrance_without_leaking_into_gameplay() {
        let vis = Visibility::default();
        let mut input = SkipInput::default();
        vis.publish(Scene::Entrance);
        assert_eq!(input.filter(&vis, 1), 0);
        assert!(vis.skipping(Scene::Entrance));
        vis.publish(Scene::Controls);
        assert_eq!(input.filter(&vis, 1 | 8), 8);
        assert_eq!(input.filter(&vis, 0), 0);
        assert_eq!(input.filter(&vis, 1), 1);
    }

    #[test]
    fn desktop_skip_uses_fresh_start_and_never_opens_pause() {
        let vis = Visibility::default();
        let mut input = SkipInput::default();
        for scene in [Scene::Movie, Scene::Entrance] {
            vis.publish(Scene::Controls);
            assert_eq!(input.filter(&vis, 8), 8);
            vis.publish(scene);
            assert_eq!(input.filter(&vis, 8), 0);
            assert!(!vis.skipping(scene));
            assert_eq!(input.filter(&vis, 0), 0);
            assert_eq!(input.filter(&vis, 8), 0);
            assert!(vis.skipping(scene));
            vis.publish(Scene::Controls);
            assert_eq!(input.filter(&vis, 8), 0);
            assert_eq!(input.filter(&vis, 0), 0);
            assert_eq!(input.filter(&vis, 8), 8);
        }
    }
}
