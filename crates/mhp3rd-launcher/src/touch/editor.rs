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
    grab: Option<Vec2>,
}

impl Editor {
    pub fn tabs(&mut self, ui: &mut Ui) {
        for (n, label) in ["General", "Layout", "Combos"].iter().enumerate() {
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
        let available = ui.available_size();
        let aspect = ui.ctx().screen_rect().aspect_ratio();
        let w = (available.x - 194.)
            .min((available.y - 30.) * aspect)
            .max(100.);
        let (area, response) = ui.allocate_exact_size(vec2(w, w / aspect), Sense::click_and_drag());
        let controls = layout_for(area, *s, Some(Attack::PREVIEW));
        if controls[self.selected].r == 0. {
            self.selected = 3;
        }
        if response.drag_started() || response.clicked() {
            self.grab = None;
            if let Some(pos) = ui
                .input(|i| i.pointer.press_origin())
                .or(response.interact_pointer_pos())
            {
                if let Some((i, c)) = controls
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.r > 0. && c.center.distance(pos) <= c.r.max(14.))
                    .min_by(|(_, a), (_, b)| {
                        a.center.distance(pos).total_cmp(&b.center.distance(pos))
                    })
                {
                    self.selected = i;
                    self.grab = Some(c.center - pos);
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
        if response.drag_stopped() {
            self.grab = None;
        }
        let p = ui.painter_at(area);
        p.rect_filled(area, 12., Color32::from_rgb(43, 65, 72));
        Overlay::preview(p.clone(), area, *s);
        let current = layout_for(area, *s, Some(Attack::PREVIEW))[self.selected];
        p.circle_stroke(
            current.center,
            current.r + 2.,
            Stroke::new(2_f32, Color32::GOLD),
        );
        let side = Rect::from_min_size(area.right_top() + vec2(14., 0.), vec2(175., available.y));
        ui.scope_builder(egui::UiBuilder::new().max_rect(side), |ui| {
            let name = match current.role {
                Stick => "Stick",
                Dpad => "D-pad",
                Key(PRIMARY) => "Attack",
                Key(SECONDARY) => "Secondary",
                Key(0x4000) => "Evade",
                Key(0x8000) => "Item / Sheathe",
                _ => current.label,
            };
            ui.label(RichText::new(name).color(Color32::GOLD).size(18.));
            ui.spacing_mut().slider_width = 104.;
            ui.label("Individual size");
            ui.add(Slider::new(&mut s.positions[self.selected].size, 60..=160).suffix("%"));
            if ui.button("Reset selected").clicked() {
                s.positions[self.selected] = Placement::default();
            }
            if ui.button("Reset layout").clicked() {
                s.positions = [Placement::default(); TOTAL];
            }
            ui.label("Tap to select. Drag to move.");
        });
    }
}
