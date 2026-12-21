use crate::scene::{Scene, Visibility};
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
    use std::sync::atomic::Ordering::Relaxed;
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
