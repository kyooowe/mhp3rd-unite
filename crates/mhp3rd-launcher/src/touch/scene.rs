//! Android control visibility follows guest scene changes, independently of FPS.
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
        if psp_hle::mouse_menu::active(mem).is_some() {
            return Controls;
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
use egui::{self, Color32, TouchPhase};

pub fn skip_button(ctx: &egui::Context, visibility: &Visibility, scene: Scene) {
    if !matches!(scene, Scene::Movie | Scene::Entrance) || !ctx.input(|i| i.focused) {
        return;
    }
    let area = ctx.screen_rect();
    let h = (area.height() * 0.09).clamp(44., 60.);
    let rect = egui::Rect::from_min_size(
        area.right_top() + egui::vec2(-2.8 * h, 0.35 * h),
        egui::vec2(2.4 * h, h),
    );
    let pressed = ctx.input(|i| i.events.iter().any(|event| {
        matches!(event, egui::Event::Touch {phase: TouchPhase::Start, pos, ..} if rect.contains(*pos))
    }));
    if pressed {
        visibility.skip(scene);
    }
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("cutscene-skip"),
    ));
    let gold = Color32::from_rgb(255, 207, 124);
    painter.rect(
        rect,
        (h / 2.) as u8,
        Color32::from_black_alpha(182),
        egui::Stroke::new(1., gold),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        if visibility.skipping(scene) {
            "Skipping…"
        } else {
            "Skip"
        },
        egui::FontId::proportional(h * 0.38),
        gold,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        touch::{Overlay, Settings},
        RuntimeShared,
    };

    #[test]
    fn loading_hides_controls_and_cutscenes_only_accept_skip() {
        let shared = RuntimeShared::new(true, 1, 0);
        let mut overlay = Overlay::default();
        let ctx = egui::Context::default();
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960., 540.));
        let v = &shared.visibility;
        for scene in [
            Scene::Loading,
            Scene::Entrance,
            Scene::Controls,
            Scene::Movie,
            Scene::Loading,
        ] {
            v.publish(scene);
            assert!(!v.skipping(scene));
            for hit in [false, true] {
                let pos = if hit {
                    egui::pos2(880., 40.)
                } else {
                    area.center()
                };
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(area),
                        events: vec![egui::Event::Touch {
                            device_id: egui::TouchDeviceId(0),
                            id: egui::TouchId(1),
                            phase: TouchPhase::Start,
                            pos,
                            force: None,
                        }],
                        ..Default::default()
                    },
                    |ctx| {
                        overlay.frame(
                            ctx,
                            &shared,
                            scene != Scene::Controls,
                            Settings::default(),
                            None,
                            false,
                        );
                        skip_button(ctx, v, scene);
                    },
                );
                let cutscene = matches!(scene, Scene::Entrance | Scene::Movie);
                assert_eq!(v.skipping(scene), hit && cutscene);
                if scene != Scene::Controls {
                    let labels: Vec<_> = output
                        .shapes
                        .iter()
                        .filter_map(|s| match &s.shape {
                            egui::Shape::Text(t) => Some(t.galley.text()),
                            _ => None,
                        })
                        .collect();
                    if cutscene {
                        assert_eq!(labels, vec![if hit { "Skipping…" } else { "Skip" }]);
                    } else {
                        assert!(output.shapes.is_empty());
                    }
                    assert_eq!(shared.ctrl_buttons.load(Relaxed), 0);
                    assert_eq!(shared.pending_tap_buttons.load(Relaxed), 0);
                    assert_eq!(shared.ctrl_lx.load(Relaxed), 128);
                }
            }
        }
        v.skip(Scene::Movie);
        assert_eq!(v.get(), Scene::Loading);
        assert!(!v.skipping(Scene::Movie));
    }
}
