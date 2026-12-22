use eframe::egui::{self, pos2, vec2, Color32, Pos2, Rect, Stroke};
use psp_hle::{
    memory::{PspMemory, RAM_BASE},
    mouse_camera::MouseCamera,
};
use std::collections::HashMap;

enum Portrait {
    Pixels(egui::ColorImage),
    Texture(egui::TextureHandle),
}

// Read the current disc's quest UI atlas. NPJB40001 stores (u, v, palette)
// separately for each species, including alternate colors of the same monster.
fn portrait(mem: &PspMemory, species: u8) -> Option<egui::ColorImage> {
    let base = mem.read_u32(0x09fb_c868);
    let offset = base.checked_sub(RAM_BASE)? as usize;
    let archive = mem.ram.get(offset..)?;
    if archive.get(..8)? != b".TMH0.14" {
        return None;
    }
    let word = |bytes: &[u8], at: usize| -> Option<usize> {
        Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize)
    };
    if word(archive, 8)? < 4 {
        return None;
    }
    let mut entry = archive.get(16..)?;
    for _ in 0..3 {
        entry = entry.get(word(entry, 0)?..)?;
    }
    if word(entry, 24)? != 4
        || word(entry, 28)? != (352 | (352 << 16))
        || word(entry, 16)? != 0xf210
        || word(entry, 0)? != 0x10230
        || word(entry, 0xf228)? != 3
    {
        return None;
    }
    let pixels = entry.get(32..0xf220)?;
    let colors = entry.get(0xf230..0x10230)?;
    let record = 0x089f_cd5c + 6 * u32::from(species);
    let [u, v, palette] = [0, 2, 4].map(|n| usize::from(mem.read_u16(record + n)));
    if u > 294 || v > 294 || u % 42 != 0 || v % 42 != 0 || palette >= 64 {
        return None;
    }
    let mut rgba = Vec::with_capacity(40 * 40 * 4);
    // The 42-pixel cells have a one-pixel gutter. PSP CLUT4 sprites
    // are swizzled in 16-byte by 8-row blocks, low nibble first.
    for y in v + 1..v + 41 {
        for x in u + 1..u + 41 {
            let byte = pixels[(y / 8) * 176 * 8 + (x / 32) * 128 + (y % 8) * 16 + (x / 2) % 16];
            let index = (byte >> (4 * (x % 2))) & 15;
            let c = palette * 64 + usize::from(index) * 4;
            rgba.extend_from_slice(&colors[c..c + 4]);
        }
    }
    Some(egui::ColorImage::from_rgba_unmultiplied([40, 40], &rgba))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Id {
    address: u32,
    species: u8,
}

#[derive(Clone, Copy)]
struct Monster {
    id: Id,
    position: [f32; 3],
}

#[derive(Clone, Copy)]
pub enum Command {
    Select(Id),
    Cycle,
    Recenter,
}

#[derive(Default)]
pub struct Hud {
    pub enabled: bool,
    pub map_top: f32,
    pub continuous: bool,
    pub command: Option<Command>,
    icons: Vec<Id>,
    portraits: HashMap<u8, Portrait>,
    selected: Option<Id>,
    following: bool,
}

#[derive(Default)]
pub struct Tracker {
    monsters: Vec<Monster>,
    selected: Option<Id>,
    manual: u8,
    held: u8,
}

// NPJB40001 actor layout and large species IDs from the local Yakumo
// monster_state reference. The manager also contains small monsters.
fn scan(mem: &PspMemory, monsters: &mut Vec<Monster>) {
    monsters.clear();
    if mem.read_u32(0x0a05_e600) != 0x336f574d
        || mem.read_u32(0x0a05_e608) != 0x0a05_e600
        || !(b"game_task.ovl\0")
            .iter()
            .enumerate()
            .all(|(i, &b)| mem.read_u8(0x0a05_e620 + i as u32) == b)
    {
        return;
    }
    for slot in 0..20 {
        let address = mem.read_u32(0x0a1b_0ae0 + 4 * slot);
        if !(0x0880_0000..=0x0bff_fd74).contains(&address)
            || address % 4 != 0
            || mem.read_u32(address + 4) & 4 != 0
            || monsters.iter().any(|m| m.id.address == address)
        {
            continue;
        }
        let species = mem.read_u8(address + 0x62);
        let hp = mem.read_u16(address + 0x246) as i16;
        let max = mem.read_u16(address + 0x288) as i16;
        if !matches!(species,1..=9 | 12 | 14..=16 | 18..=20 | 23..=25 | 32 | 40..=47 | 51..=62)
            || hp <= 0
            || hp > max
        {
            continue;
        }
        let position = [0x80, 0x84, 0x88].map(|o| f32::from_bits(mem.read_u32(address + o)));
        if position
            .iter()
            .all(|x| x.is_finite() && x.abs() < 1_000_000.)
        {
            monsters.push(Monster {
                id: Id { address, species },
                position,
            });
        }
    }
}

impl Tracker {
    pub fn frame(
        &mut self,
        hud: &mut Hud,
        mem: &PspMemory,
        camera: &mut MouseCamera,
        playing: bool,
        buttons: &mut u32,
        motion: Option<[f32; 2]>,
    ) {
        let command = hud.command.take();
        hud.icons.clear();
        hud.following = false;
        hud.selected = None;
        if hud.enabled {
            scan(mem, &mut self.monsters);
        } else {
            self.monsters.clear();
        }
        if !self.monsters.iter().any(|m| Some(m.id) == self.selected) {
            self.selected = None;
        }
        if !playing || self.monsters.is_empty() {
            self.held = 0;
            self.manual = 0;
            camera.update_target(motion, None, false, false);
            return;
        }
        hud.icons.extend(self.monsters.iter().map(|m| m.id));
        for id in &hud.icons {
            if let std::collections::hash_map::Entry::Vacant(slot) = hud.portraits.entry(id.species)
            {
                if let Some(image) = portrait(mem, id.species) {
                    slot.insert(Portrait::Pixels(image));
                }
            }
        }
        let first = hud.icons.first().copied();
        // Reserve a short L tap for centering. Pass holds and item chords
        // through to the PSP, including the entire release after a chord.
        let mut recenter = false;
        if *buttons & 0x100 != 0 {
            self.held = self.held.saturating_add(1);
            if *buttons & !0x100 != 0 {
                self.held = 12;
            }
            if self.held < 12 {
                *buttons &= !0x100;
            }
        } else {
            recenter = (1..12).contains(&self.held);
            self.held = 0;
        }
        match command {
            Some(Command::Select(id)) if hud.icons.contains(&id) => {
                self.selected = (self.selected != Some(id)).then_some(id);
                recenter = self.selected.is_some();
            }
            Some(Command::Cycle) => {
                self.selected = match self.selected {
                    Some(id) => hud
                        .icons
                        .iter()
                        .position(|&i| i == id)
                        .and_then(|n| hud.icons.get(n + 1).copied()),
                    None => first,
                };
                recenter = self.selected.is_some();
            }
            Some(Command::Recenter) => recenter = true,
            _ => {}
        }
        if recenter {
            self.selected = self.selected.or(first);
            self.manual = 0;
        } else if *buttons & 0xf0 != 0 || motion.is_some_and(|[x, y]| x != 0. || y != 0.) {
            self.manual = 90;
        } else {
            self.manual = self.manual.saturating_sub(1);
        }
        hud.selected = self.selected;
        hud.following = hud.continuous && self.selected.is_some() && self.manual == 0;
        let target = self
            .monsters
            .iter()
            .find(|m| Some(m.id) == self.selected)
            .map(|m| m.position);
        camera.update_target(
            motion,
            target.filter(|_| self.manual == 0),
            recenter,
            hud.following,
        );
    }
}

impl Hud {
    fn layout(&self, view: Rect) -> impl Iterator<Item = (Rect, Command)> + '_ {
        let mobile = cfg!(target_os = "android");
        let size = (view.height() * if mobile { 0.105 } else { 0.064 })
            .min(view.width() * 0.29 / (self.icons.len() + 1) as f32);
        self.icons
            .iter()
            .copied()
            .map(Command::Select)
            .chain(std::iter::once(Command::Recenter))
            .enumerate()
            .map(move |(i, cmd)| {
                let x = view.right()
                    - view.height() * if mobile { 0.022 } else { 0.03 }
                    - size * (0.5 + (self.icons.len() - i) as f32 * 1.09);
                (
                    Rect::from_center_size(
                        pos2(
                            x,
                            view.top() + view.height() * if mobile { 0.072 } else { 0.046 },
                        ),
                        vec2(size, size),
                    ),
                    cmd,
                )
            })
    }

    #[cfg(any(test, target_os = "android"))]
    pub fn tap(&mut self, view: Rect, pos: Pos2) -> bool {
        if self.icons.is_empty() {
            return false;
        }
        let hit = self
            .layout(view)
            .find(|(rect, _)| rect.contains(pos))
            .map(|(_, cmd)| cmd);
        if hit.is_some() {
            self.command = hit;
        }
        hit.is_some()
    }

    pub fn paint(&mut self, p: &egui::Painter, view: Rect) -> f32 {
        if self.icons.is_empty() {
            return 0.;
        }
        for (&species, icon) in &mut self.portraits {
            if let Portrait::Pixels(image) = icon {
                *icon = Portrait::Texture(p.ctx().load_texture(
                    format!("monster-{species}"),
                    image.clone(),
                    egui::TextureOptions::NEAREST,
                ));
            }
        }
        let mut inset = 0f32;
        for (i, (rect, cmd)) in self.layout(view).enumerate() {
            let c = rect.center();
            let u = rect.width() / 16.;
            let active = match cmd {
                Command::Select(id) => Some(id) == self.selected,
                _ => self.following,
            };
            let gold = Color32::from_rgb(255, 208, 102);
            let ink = if active {
                gold
            } else {
                Color32::from_rgb(233, 224, 201)
            };
            let fill = if active {
                Color32::from_rgb(114, 44, 30)
            } else {
                Color32::from_black_alpha(184)
            };
            p.rect_filled(rect, 2. * u, fill);
            p.rect_stroke(
                rect,
                2. * u,
                Stroke::new(u.max(1.) * 0.65, ink),
                egui::StrokeKind::Inside,
            );
            inset = inset.max(if cfg!(target_os = "android") {
                view.right() - rect.left()
            } else {
                rect.bottom() - view.top()
            });
            if let Command::Select(id) = cmd {
                if let Some(Portrait::Texture(texture)) = self.portraits.get(&id.species) {
                    p.image(
                        texture.id(),
                        rect.shrink(u),
                        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                        Color32::WHITE,
                    );
                } else {
                    p.text(
                        c,
                        egui::Align2::CENTER_CENTER,
                        "?",
                        egui::FontId::proportional(10. * u),
                        ink,
                    );
                }
                if self.icons.len() > 1 {
                    p.text(
                        rect.right_bottom() - vec2(u, u),
                        egui::Align2::RIGHT_BOTTOM,
                        (i + 1).to_string(),
                        egui::FontId::proportional(6. * u),
                        Color32::WHITE,
                    );
                }
            } else {
                p.circle_stroke(c, 4. * u, Stroke::new(u, ink));
                p.circle_filled(c, 1.15 * u, ink);
                for axis in [vec2(1., 0.), vec2(0., 1.), vec2(-1., 0.), vec2(0., -1.)] {
                    p.line_segment([c + axis * 3. * u, c + axis * 6. * u], Stroke::new(u, ink));
                }
            }
        }
        inset
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: u32 = 0x0900_0000;
    const B: u32 = A + 0x3000;

    fn quest() -> PspMemory {
        let mut mem = PspMemory::new();
        mem.write_u32(0x0a05_e600, 0x336f574d);
        mem.write_u32(0x0a05_e608, 0x0a05_e600);
        mem.write_bytes(0x0a05_e620, b"game_task.ovl\0");
        for (slot, address) in [A, B, A, B + 0x3000].into_iter().enumerate() {
            mem.write_u32(0x0a1b_0ae0 + slot as u32 * 4, address);
            mem.write_u8(address + 0x62, if slot == 3 { 10 } else { 41 });
            mem.write_u16(address + 0x246, 500);
            mem.write_u16(address + 0x288, 1000);
            mem.write_u32(address + 0x80, 500f32.to_bits());
        }
        mem
    }

    #[test]
    fn select_switch_release_and_reject_stale_taps() {
        let mut mem = quest();
        let mut tracker = Tracker::default();
        let mut camera = MouseCamera::default();
        let mut hud = Hud {
            enabled: true,
            continuous: true,
            ..Default::default()
        };
        let mut step = |hud: &mut Hud, mem: &PspMemory| {
            tracker.frame(hud, mem, &mut camera, true, &mut 0, None)
        };
        step(&mut hud, &mem);
        assert_eq!(hud.icons.len(), 2);
        let view = Rect::from_min_size(Pos2::ZERO, vec2(800., 450.));
        let centers: Vec<_> = hud.layout(view).map(|(r, _)| r.center()).collect();
        assert!(hud.tap(view, centers[1]));
        step(&mut hud, &mem);
        assert_eq!(hud.selected.unwrap().address, B);
        assert!(hud.following);
        assert!(hud.tap(view, centers[0]));
        step(&mut hud, &mem);
        assert_eq!(hud.selected.unwrap().address, A);
        mem.write_u32(A + 4, 4);
        step(&mut hud, &mem);
        assert!(hud.selected.is_none() && !hud.following);
        hud.command = Some(Command::Cycle);
        step(&mut hud, &mem);
        assert_eq!(hud.selected.unwrap().address, B);
        mem.write_u16(B + 0x246, 0);
        step(&mut hud, &mem);
        assert!(hud.icons.is_empty() && hud.selected.is_none());
        mem.write_u32(A + 4, 0);
        step(&mut hud, &mem);
        assert!(hud.selected.is_none());
        hud.command = Some(Command::Select(Id {
            address: B,
            species: 41,
        }));
        step(&mut hud, &mem);
        assert!(hud.selected.is_none());
    }

    #[test]
    fn taps_preserve_chords_and_manual_camera_overrides_follow() {
        let mem = quest();
        let mut tracker = Tracker::default();
        let mut camera = MouseCamera::default();
        let mut hud = Hud {
            enabled: true,
            continuous: true,
            ..Default::default()
        };
        let mut step = |hud: &mut Hud, mut buttons, motion| {
            tracker.frame(hud, &mem, &mut camera, true, &mut buttons, motion);
            buttons
        };
        assert_eq!(step(&mut hud, 0x8100, None), 0x8100);
        step(&mut hud, 0, None);
        assert!(hud.selected.is_none());
        assert_eq!(step(&mut hud, 0x100, None), 0);
        step(&mut hud, 0, None);
        assert!(hud.following);
        step(&mut hud, 0, Some([15., 0.]));
        assert!(!hud.following);
        for _ in 0..90 {
            step(&mut hud, 0, None);
        }
        assert!(hud.following);
        hud.command = Some(Command::Cycle);
        step(&mut hud, 0, None);
        assert_eq!(hud.selected.unwrap().address, B);
        hud.command = Some(Command::Cycle);
        step(&mut hud, 0, None);
        assert!(hud.selected.is_none());
        hud.command = Some(Command::Cycle);
        step(&mut hud, 0, None);
        assert!(hud.following);
        // Switching to keyboard/mouse cancels tracking and passes native L through.
        hud.enabled = false;
        hud.command = Some(Command::Cycle);
        assert_eq!(step(&mut hud, 0x100, None), 0x100);
        assert!(hud.icons.is_empty());
        assert!(!hud.following);
        hud.enabled = true;
        step(&mut hud, 0, None);
        assert!(hud.selected.is_none());
        assert!(!hud.icons.is_empty());
    }
}
