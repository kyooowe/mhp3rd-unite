use super::*;
use egui::{vec2, Align, Layout, RichText, Sense, Slider, Ui};

const KEYS: [(&str, u32); 12] = [
    ("R", R),
    ("Triangle", PRIMARY),
    ("Circle", SECONDARY),
    ("Cross", 0x4000),
    ("L", 0x100),
    ("Square", 0x8000),
    ("Start", 8),
    ("Select", 1),
    ("Up", 16),
    ("Right", 32),
    ("Down", 64),
    ("Left", 128),
];

#[derive(Default, Clone, Copy)]
pub struct Editor {
    pub tab: usize,
    pub dirty: bool,
    slot: usize,
    selected: usize,
    view: usize,
    dock_bottom: bool,
    grab: Option<Vec2>,
}

impl Editor {
    pub fn tabs(&mut self, ui: &mut Ui) {
        for (n, label) in ["General", "Move & resize", "Combos"].iter().enumerate() {
            ui.selectable_value(&mut self.tab, n, *label);
        }
    }
    pub fn combos(&mut self, ui: &mut Ui, s: &mut Settings) {
        let width = ui.available_width();
        let gap = ui.spacing().item_spacing.x;
        ui.horizontal(|ui| {
            for (i, mask) in s.combos.iter().enumerate() {
                let label = RichText::new(format!("{}", i + 1)).color(if *mask == 0 {
                    Color32::WHITE
                } else {
                    Color32::from_rgb(109, 225, 190)
                });
                if ui
                    .add_sized(
                        [(width - gap * 9.) / 10., 44.],
                        egui::Button::new(label).selected(i == self.slot),
                    )
                    .clicked()
                {
                    self.slot = i;
                }
            }
        });
        let mask = &mut s.combos[self.slot];
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Combo {}", self.slot + 1)).color(Color32::GOLD));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Clear slot").clicked() {
                    *mask = 0;
                }
                let names = KEYS
                    .iter()
                    .filter_map(|(name, key)| (*mask & key != 0).then_some(*name))
                    .collect::<Vec<_>>();
                if names.is_empty() {
                    ui.label("Tap buttons to assign");
                } else {
                    ui.label(names.join(" + "));
                }
            });
        });
        for row in KEYS.chunks(4) {
            ui.horizontal(|ui| {
                for &(name, key) in row {
                    if ui
                        .add_sized(
                            [(width - gap * 3.) / 4., 44.],
                            egui::Button::new(name).selected(*mask & key != 0),
                        )
                        .clicked()
                    {
                        *mask ^= key;
                    }
                }
            });
        }
        ui.label(
            "Assigned slots appear as C1–C10 in quests. Hold a combo to hold all its buttons.",
        );
    }
    pub fn arrange(&mut self, ui: &mut Ui, s: &mut Settings) {
        let area = ui.max_rect();
        let profile = match self.view {
            1 => Some(Attack {
                drawn: false,
                ..Attack::PREVIEW
            }),
            2 => None,
            _ => Some(Attack::PREVIEW),
        };
        let controls = layout_for(area, *s, profile);
        let enabled = |i: usize| controls[i].r > 0. && (profile.is_some() || i < BASE);
        if !enabled(self.selected) {
            self.selected = 3;
        }
        let width = (area.width() - 16.).min(540.);
        let top = if self.dock_bottom {
            area.bottom() - 110.
        } else {
            area.top() + 8.
        };
        let panel =
            Rect::from_min_size(pos2(area.center().x - width * 0.5, top), vec2(width, 102.));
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
                s.positions[self.selected].center = Some([v.x, v.y]);
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.grab = None;
        }
        let p = ui.painter_at(area);
        p.rect_filled(area, 0., Color32::from_rgb(13, 25, 30));
        let mut preview = *s;
        preview.opacity = preview.opacity.max(65);
        let mut shown = layout_for(area, preview, profile);
        if profile.is_none() {
            for c in &mut shown[BASE..] {
                c.r = 0.;
            }
        }
        Overlay {
            attack: profile,
            ..Default::default()
        }
        .paint(p.clone(), area, &shown, preview, 0, Vec2::ZERO);
        let current = shown[self.selected];
        p.circle_stroke(
            current.center,
            current.r + 3.,
            Stroke::new(2., Color32::GOLD),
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
                let views = ["Drawn", "Sheathed", "Menus"];
                egui::ComboBox::from_id_salt("stance")
                    .width(w * 0.22)
                    .selected_text(views[self.view])
                    .show_ui(ui, |ui| {
                        for (i, label) in views.iter().enumerate() {
                            ui.selectable_value(&mut self.view, i, *label);
                        }
                    });
                egui::ComboBox::from_id_salt("control")
                    .width(w * 0.31)
                    .selected_text(RichText::new(name(current)).color(Color32::GOLD))
                    .show_ui(ui, |ui| {
                        for (i, c) in shown.iter().enumerate().filter(|(i, _)| enabled(*i)) {
                            ui.selectable_value(&mut self.selected, i, name(*c));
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
                let size = &mut s.positions[self.selected].size;
                ui.label(format!("Size {}%", *size));
                ui.spacing_mut().slider_width = (w - 290.).max(82.);
                ui.add(Slider::new(size, 60..=160).show_value(false));
                if ui.button("Reset button").clicked() {
                    s.positions[self.selected] = Placement::default();
                }
                if ui.button("Reset all").clicked() {
                    s.positions = [Placement::default(); TOTAL];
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
    fn dock_toolbar_and_separate_overlapping_combos_without_losing_bindings() {
        let ctx = egui::Context::default();
        let mut editor = Editor {
            tab: 1,
            ..Default::default()
        };
        let mut s = Settings::default();
        s.combos[0] = 0x1200;
        s.combos[1] = 0x3200;
        s.positions[BASE + 1].center = Some([0.5, 0.16]);
        s.positions[BASE].center = s.positions[BASE + 1].center;
        let area = Rect::from_min_size(Pos2::ZERO, vec2(800., 400.));
        let tap = |editor: &mut Editor, s: &mut Settings, pos| {
            for down in [None, Some(true), Some(false)] {
                frame(&ctx, editor, s, area, pos, down);
            }
        };
        tap(&mut editor, &mut s, pos2(460., 35.));
        assert!(editor.dock_bottom);
        editor.selected = BASE + 1;
        let start = pos2(400., 64.);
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
        assert!(controls[BASE].center.distance(start) < 0.1);
        assert!(controls[BASE + 1].center.distance(end) < 0.1);
        tap(&mut editor, &mut s, pos2(490., 360.));
        assert_eq!(s.positions[BASE + 1], Placement::default());
        assert!(s.positions[BASE].center.is_some());
        tap(&mut editor, &mut s, pos2(570., 360.));
        assert_eq!(s.positions, [Placement::default(); TOTAL]);
        assert_eq!(&s.combos[..2], &[0x1200, 0x3200]);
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
            let slider = pos2(area.center().x - 8., 82.);
            for down in [None, Some(true), Some(false)] {
                frame(&ctx, &mut editor, &mut settings, area, slider, down);
            }
            assert!(
                settings.positions[3].size > 100,
                "{width}: {:?}",
                settings.positions[3]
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
