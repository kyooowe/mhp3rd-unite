use super::*;
use egui::{vec2, Align, Layout, RichText, Sense, Slider, Ui};

#[derive(Clone, Copy)]
pub struct Editor {
    pub tab: usize,
    pub dirty: bool,
    pub weapon: usize,
    selected: usize,
    view: usize,
    dock_bottom: bool,
    grab: Option<Vec2>,
    #[cfg(test)]
    test_buttons: [Pos2; 3],
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            tab: 0,
            dirty: false,
            weapon: Weapon::SwordShield.index(),
            selected: 0,
            view: 0,
            dock_bottom: false,
            grab: None,
            #[cfg(test)]
            test_buttons: [Pos2::ZERO; 3],
        }
    }
}

impl Editor {
    pub fn tabs(&mut self, ui: &mut Ui) {
        if self.tab > 1 {
            self.tab = 0;
        }
        for (n, label) in ["General", "Move & resize"].iter().enumerate() {
            ui.selectable_value(&mut self.tab, n, *label);
        }
    }
    pub fn arrange(&mut self, ui: &mut Ui, s: &mut Settings) {
        let area = ui.max_rect();
        let active_weapon = Weapon::ALL[self.weapon.min(Weapon::ALL.len() - 1)];
        let profile = Some(Attack {
            weapon: active_weapon,
            drawn: self.view != 1,
        });
        let controls = layout_for(area, *s, profile);
        let enabled = |i: usize| i < BASE && controls[i].r > 0.;
        if !enabled(self.selected) {
            self.selected = 3;
        }
        let width = (area.width() - 16.).min(560.);
        let panel_h = 148.;
        let top = if self.dock_bottom {
            area.bottom() - (panel_h + 8.)
        } else {
            area.top() + 8.
        };
        let panel = Rect::from_min_size(
            pos2(area.center().x - width * 0.5, top),
            vec2(width, panel_h),
        );
        let response = ui.interact(area, ui.id().with("touch-canvas"), Sense::click_and_drag());
        if response.drag_started() || response.clicked() {
            self.grab = None;
            if let Some(pos) = ui
                .input(|i| i.pointer.press_origin())
                .or(response.interact_pointer_pos())
                .filter(|pos| !panel.contains(*pos))
            {
                let nearest = controls
                    .iter()
                    .enumerate()
                    .filter(|(i, c)| enabled(*i) && c.center.distance(pos) <= c.r.max(20.))
                    .min_by(|(i, a), (j, b)| {
                        // A button selected from the list can be pulled out of a stack.
                        let priority = |index: usize, c: &Control| {
                            response.drag_started()
                                && index == self.selected
                                && c.center.distance(pos) <= c.r
                        };
                        priority(*j, b)
                            .cmp(&priority(*i, a))
                            .then_with(|| a.center.distance(pos).total_cmp(&b.center.distance(pos)))
                    });
                if let Some((i, c)) = nearest {
                    self.selected = i;
                    if response.drag_started() {
                        self.grab = Some(c.center - pos);
                    }
                }
            }
        }
        if response.dragged() || response.drag_stopped() {
            if let (Some(offset), Some(pos)) = (self.grab, response.interact_pointer_pos()) {
                let point = area.shrink(controls[self.selected].r).clamp(pos + offset);
                let v = (point - area.min) / area.size();
                s.placement_mut(Some(active_weapon), self.selected).center = Some([v.x, v.y]);
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.grab = None;
        }
        let p = ui.painter_at(area);
        p.rect_filled(area, 0., Color32::from_rgb(13, 25, 30));
        let mut preview = *s;
        preview.opacity = preview.opacity.max(65);
        let shown = layout_for(area, preview, profile);
        Overlay {
            attack: profile,
            ..Default::default()
        }
        .paint(p.clone(), area, &shown, preview, 0, Vec2::ZERO);
        let current = shown[self.selected];
        p.circle_stroke(
            current.center,
            current.r + 3.,
            Stroke::new(2_f32, Color32::GOLD),
        );
        if self.grab.is_some() {
            return;
        }
        let name = |c: Control| match c.role {
            Stick => "Move stick",
            Dpad => "D-pad",
            _ => c.label,
        };
        p.rect_filled(panel, 12., Color32::from_rgb(26, 49, 59));
        ui.scope_builder(egui::UiBuilder::new().max_rect(panel.shrink(7.)), |ui| {
            let spacing = ui.spacing_mut();
            spacing.interact_size.y = 41.;
            spacing.item_spacing = vec2(5., 6.);
            spacing.button_padding = vec2(7., 5.);
            let w = ui.available_width();
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("weapon")
                    .width(w * 0.30)
                    .selected_text(active_weapon.name())
                    .show_ui(ui, |ui| {
                        for (i, w) in Weapon::ALL.iter().enumerate() {
                            ui.selectable_value(&mut self.weapon, i, w.name());
                        }
                    });
                let views = ["Drawn", "Sheathed"];
                if self.view >= views.len() {
                    self.view = 0;
                }
                egui::ComboBox::from_id_salt("stance")
                    .width(w * 0.19)
                    .selected_text(views[self.view])
                    .show_ui(ui, |ui| {
                        for (i, label) in views.iter().enumerate() {
                            ui.selectable_value(&mut self.view, i, *label);
                        }
                    });
                if ui
                    .button(if self.dock_bottom {
                        "Move up"
                    } else {
                        "Move down"
                    })
                    .clicked()
                {
                    self.dock_bottom = !self.dock_bottom;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_sized(
                            [62., 41.],
                            egui::Button::new(RichText::new("Done").color(Color32::BLACK))
                                .fill(Color32::from_rgb(255, 201, 112)),
                        )
                        .clicked()
                    {
                        self.tab = 0;
                    }
                });
            });
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("control")
                    .width(w * 0.30)
                    .selected_text(RichText::new(name(current)).color(Color32::GOLD))
                    .show_ui(ui, |ui| {
                        for (i, c) in shown.iter().enumerate().filter(|(i, _)| enabled(*i)) {
                            ui.selectable_value(&mut self.selected, i, name(*c));
                        }
                    });
                let size = &mut s.placement_mut(Some(active_weapon), self.selected).size;
                ui.label(format!("Size {}%", *size));
                ui.spacing_mut().slider_width = (w - 260.).max(82.);
                ui.add(Slider::new(size, 60..=160).show_value(false));
            });
            ui.horizontal(|ui| {
                let reset_btn = ui.button("Reset button");
                if reset_btn.clicked() {
                    s.reset_slot(Some(active_weapon), self.selected);
                }
                let reset_weapon = ui.button("Reset weapon");
                if reset_weapon.clicked() {
                    s.reset_weapon(active_weapon);
                }
                let reset_all = ui.button("Reset all");
                if reset_all.clicked() {
                    s.reset_all_layouts();
                }
                #[cfg(test)]
                {
                    self.test_buttons = [
                        reset_btn.rect.center(),
                        reset_weapon.rect.center(),
                        reset_all.rect.center(),
                    ];
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput};

    fn frame(
        ctx: &egui::Context,
        editor: &mut Editor,
        s: &mut Settings,
        area: Rect,
        pos: Pos2,
        down: Option<bool>,
    ) {
        let mut events = vec![Event::PointerMoved(pos)];
        if let Some(pressed) = down {
            events.push(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
        }
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(area),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        editor.arrange(ui, s);
                        assert!(
                            ui.min_rect().right() <= area.right() + 1.,
                            "editor overflow {:?}",
                            ui.min_rect()
                        );
                    });
            },
        );
    }

    #[test]
    fn dock_toolbar_and_reset_layout_buttons() {
        let ctx = egui::Context::default();
        let mut editor = Editor {
            tab: 1,
            ..Default::default()
        };
        let mut s = Settings::default();
        s.positions[11].center = Some([0.5, 0.16]);
        let area = Rect::from_min_size(Pos2::ZERO, vec2(800., 400.));
        let tap = |editor: &mut Editor, s: &mut Settings, pos| {
            for down in [None, Some(true), Some(false)] {
                frame(&ctx, editor, s, area, pos, down);
            }
        };
        tap(&mut editor, &mut s, pos2(445., 35.));
        assert!(editor.dock_bottom);
        editor.selected = 11;
        let start = layout_for(area, s, Some(Attack::PREVIEW))[11].center;
        let end = pos2(552., 112.);
        for (pos, down) in [
            (start, None),
            (start, Some(true)),
            (end, None),
            (end, Some(false)),
        ] {
            frame(&ctx, &mut editor, &mut s, area, pos, down);
        }
        let controls = layout_for(area, s, Some(Attack::PREVIEW));
        assert!(controls[11].center.distance(end) < 0.1);
        let reset_btn = editor.test_buttons[0];
        tap(&mut editor, &mut s, reset_btn);
        assert_eq!(s.placement(Some(Weapon::SwordShield), 11), Placement::default());
        s.placement_mut(Some(Weapon::SwordShield), 3).size = 120;
        s.placement_mut(Some(Weapon::GreatSword), 3).size = 140;
        let reset_weapon = editor.test_buttons[1];
        tap(&mut editor, &mut s, reset_weapon);
        assert_eq!(s.placement(Some(Weapon::SwordShield), 3), Placement::default());
        assert_eq!(s.placement(Some(Weapon::GreatSword), 3).size, 140);
        let reset_all = editor.test_buttons[2];
        tap(&mut editor, &mut s, reset_all);
        assert_eq!(s, Settings { size: s.size, opacity: s.opacity, ..Settings::default() });
    }

    #[test]
    fn drag_resize_save_and_use_on_a_different_screen() {
        for width in [568., 800., 960.] {
            let ctx = egui::Context::default();
            let mut editor = Editor {
                tab: 1,
                ..Default::default()
            };
            let mut settings = Settings::default();
            let area = Rect::from_min_size(Pos2::ZERO, vec2(width, 320.));
            let attack = Some(Attack::PREVIEW);
            let start = layout_for(area, settings, attack)[3].center;
            let end = pos2(width * 0.48, 180.);
            for (pos, down) in [
                (start, None),
                (start, Some(true)),
                (end, None),
                (end, Some(false)),
            ] {
                frame(&ctx, &mut editor, &mut settings, area, pos, down);
            }
            assert_eq!(editor.selected, 3);
            assert!(layout_for(area, settings, attack)[3].center.distance(end) < 0.1);
            let panel_w = (area.width() - 16.).min(560.);
            let slider = pos2(area.center().x + panel_w * 0.5 - 40., 82.);
            for down in [None, Some(true), Some(false)] {
                frame(&ctx, &mut editor, &mut settings, area, slider, down);
            }
            assert!(
                settings.placement(Some(Weapon::SwordShield), 3).size > 100,
                "{width}: {:?}",
                settings.placement(Some(Weapon::SwordShield), 3)
            );
            let restored: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
            let game = Rect::from_min_size(Pos2::ZERO, area.size() * 2.);
            let controls = layout_for(game, restored, attack);
            assert!(controls[3].center.distance(end * 2.) < 0.1);
            let old_radius = layout_for(game, Settings::default(), attack)[3].r;
            assert!(controls[3].r > old_radius);
            let mut overlay = Overlay::default();
            overlay.event(
                &controls,
                TouchId(1),
                TouchPhase::Start,
                controls[3].center + vec2(controls[3].r * 0.95, 0.),
                0.,
            );
            assert_eq!(overlay.state(&controls).0, PRIMARY);
            let done = pos2(area.center().x + 230., 35.);
            for down in [None, Some(true), Some(false)] {
                frame(&ctx, &mut editor, &mut settings, area, done, down);
            }
            assert_eq!(editor.tab, 0);
        }
    }
}
