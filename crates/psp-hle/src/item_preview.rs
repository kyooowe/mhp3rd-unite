//! NPJB40001 quest wheel previews and direct selection for touch input.
use super::{sample_texel, GeState};
use crate::memory::PspMemory;
use std::sync::Arc;

/// Shared PSP coordinates for the native HUD, overlays and touch hit testing.
pub fn point(x: f32, y: f32, percent: u8, centered: bool) -> (f32, f32) {
    let scale = percent.clamp(50, 100) as f32 / 100.;
    let x = if centered {
        240. + (x - 392.) * scale
    } else {
        465. + (x - 465.) * scale
    };
    (x, 270. + (y - 270.) * scale)
}

const PLAYER: u32 = 0x08ab_3640;
const ITEMS: u32 = 0x089d_0fa4;
const ICONS: u32 = 0x089f_e63c;
const PALETTES: u32 = 0x089f_e758;
const RECTS: u32 = 0x089f_ef24;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct Icon {
    u: u32,
    v: u32,
    palette: u32,
    supply: bool,
}

fn neighbor(m: &PspMemory, player: u32, selected: u32, left: bool) -> Option<(u16, Icon)> {
    let count = m.read_u8(player + 0x60b86) as u32;
    if count > 32 || selected >= count {
        return None;
    }
    for step in 1..count {
        let index = (selected + if left { count - step } else { step }) % count;
        let slot = player + 0x603ae + index * 4;
        let id = m.read_u16(slot) as u32;
        if id == 0 || m.read_u16(slot + 2) as i16 <= 0 {
            continue;
        }
        let item = ITEMS + 20 * id;
        if item + 20 > ICONS {
            continue;
        }
        let flags = m.read_u8(item + 3);
        if flags & 8 == 0 {
            continue;
        }
        let shape = ICONS + 4 * m.read_u8(item + 4) as u32;
        let color = PALETTES + 4 * m.read_u8(item + 5) as u32;
        if shape >= PALETTES || color >= PALETTES + 31 * 4 {
            return None;
        }
        let tile = m.read_u32(shape);
        let palette = m.read_u16(color) as u32;
        if tile >= 100 || palette >= 32 {
            return None;
        }
        let rect = RECTS + tile * 8;
        let u = m.read_u16(rect) as u32;
        let v = m.read_u16(rect + 2) as u32;
        if u > 232 || v > 232 || m.read_u32(rect + 4) != 0x0018_0018 {
            return None;
        }
        return Some((
            index as u16,
            Icon {
                u,
                v,
                palette,
                supply: flags & 4 != 0,
            },
        ));
    }
    None
}

// The hunter uses this same pouch index to draw the name, quantity, and
// icon and to resolve item use. Do not emulate L or write any pouch data.
pub fn select_neighbor(m: &mut PspMemory, left: bool) -> bool {
    let Some(actor) = crate::weapon::hunter(m) else {
        return false;
    };
    let player = m.read_u32(PLAYER);
    if player < 0x0880_0000 || m.read_slice(player, 0x60b87).is_none() {
        return false;
    }
    let selected = m.read_u16(actor + 0xbec);
    let Some((index, _)) = neighbor(m, player, selected as u32, left) else {
        return false;
    };
    m.write_u16(actor + 0xbec, index);
    true
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct Atlas {
    base: u32,
    swizzled: bool,
}

pub struct Preview {
    pub rgba: [u8; 24 * 24 * 4],
    atlas: Atlas,
    icon: Icon,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            rgba: [0; 24 * 24 * 4],
            atlas: Atlas::default(),
            icon: Icon::default(),
        }
    }
}

impl Preview {
    fn decode(m: &PspMemory, atlas: Atlas, icon: Icon) -> Self {
        let mut rgba = [0; 24 * 24 * 4];
        // The 256x256 indexed sheet is followed by its 16-color palette banks.
        let mut clut = [0; 256];
        for (u, v, bank) in [(icon.u, icon.v, icon.palette), (0, 0, 0)] {
            for i in 0..16 {
                clut[i] = m.read_u32(atlas.base + 0x8010 + bank * 64 + i as u32 * 4);
            }
            for (i, pixel) in rgba.chunks_exact_mut(4).enumerate() {
                let color = sample_texel(
                    m,
                    &clut,
                    0,
                    15,
                    0,
                    atlas.base,
                    256,
                    4,
                    atlas.swizzled,
                    u + (i % 24) as u32,
                    v + (i / 24) as u32,
                );
                if color >> 24 != 0 {
                    pixel.copy_from_slice(&color.to_le_bytes());
                }
            }
            if !icon.supply {
                break;
            }
        }
        Self { rgba, atlas, icon }
    }
}

// Inner left/right, then outer left/right. The desktop wheel only uses the inner pair.
pub type Previews = [Option<Arc<Preview>>; 4];
// Next item past the outer left/right edges, slid in during a five-slot swipe.
pub type EdgePreviews = [Option<Arc<Preview>>; 2];

fn preview_icons(m: &PspMemory, player: u32, selected: u32, centered: bool) -> [Option<Icon>; 4] {
    let mut icons = [None; 4];
    for (side, left) in [true, false].into_iter().enumerate() {
        let Some((first, icon)) = neighbor(m, player, selected, left) else {
            continue;
        };
        icons[side] = Some(icon);
        if centered {
            // Walk from the first usable slot, skipping gaps and wrapping exactly
            // like a second swipe. Never echo the equipped slot on a short list.
            if let Some((second, icon)) = neighbor(m, player, first as u32, left) {
                if second as u32 != selected {
                    icons[side + 2] = Some(icon);
                }
            }
        }
    }
    icons
}

fn edge_icons(m: &PspMemory, player: u32, selected: u32, centered: bool) -> [Option<Icon>; 2] {
    let mut icons = [None; 2];
    if !centered {
        return icons;
    }
    for (side, left) in [true, false].into_iter().enumerate() {
        let Some((first, _)) = neighbor(m, player, selected, left) else {
            continue;
        };
        let Some((second, _)) = neighbor(m, player, first as u32, left) else {
            continue;
        };
        if second as u32 != selected {
            icons[side] = neighbor(m, player, second as u32, left).map(|(_, icon)| icon);
        }
    }
    icons
}

#[derive(Default)]
pub(super) struct Wheel {
    atlas: Option<Atlas>,
    expanded: bool,
    cache: Previews,
    edge_cache: EdgePreviews,
}

impl Wheel {
    pub(super) fn begin_list(&mut self) {
        self.atlas = None;
        self.expanded = false;
    }
    pub(super) fn observe(&mut self, rect: [f32; 4], base: u32, swizzled: bool) {
        if rect == [378., 214., 406., 242.] {
            self.atlas = Some(Atlas { base, swizzled });
        } else {
            // The game animates its own neighbors when the selector opens.
            self.expanded = true;
        }
    }
}

impl GeState {
    fn wheel_context(&self, m: &PspMemory) -> Option<(Atlas, u32, u32)> {
        let atlas = self.wheel.atlas.filter(|_| !self.wheel.expanded)?;
        let player = m.read_u32(PLAYER);
        let hunter = crate::weapon::hunter(m)?;
        if player < 0x0880_0000 || m.read_slice(player, 0x60b87).is_none() {
            return None;
        }
        Some((atlas, player, m.read_u16(hunter + 0xbec) as u32))
    }

    pub fn item_previews(&mut self, m: &PspMemory) -> Previews {
        let Some((atlas, player, selected)) = self.wheel_context(m) else {
            return Default::default();
        };
        let icons = preview_icons(m, player, selected, self.centered_items);
        let cache = &mut self.wheel.cache;
        std::array::from_fn(|side| Self::decode_cached(m, atlas, icons[side]?, &mut cache[side]))
    }

    pub fn item_edge_previews(&mut self, m: &PspMemory) -> EdgePreviews {
        let Some((atlas, player, selected)) = self.wheel_context(m) else {
            return Default::default();
        };
        let icons = edge_icons(m, player, selected, self.centered_items);
        let cache = &mut self.wheel.edge_cache;
        std::array::from_fn(|side| Self::decode_cached(m, atlas, icons[side]?, &mut cache[side]))
    }

    fn decode_cached(
        m: &PspMemory,
        atlas: Atlas,
        icon: Icon,
        cached: &mut Option<Arc<Preview>>,
    ) -> Option<Arc<Preview>> {
        if !cached
            .as_ref()
            .is_some_and(|p| p.atlas == atlas && p.icon == icon)
        {
            *cached = Some(Arc::new(Preview::decode(m, atlas, icon)));
        }
        cached.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_past_empty_depleted_and_nonselectable_slots() {
        let mut m = PspMemory::new();
        let player = 0x09f4_f450;
        m.write_u8(player + 0x60b86, 6);
        for (index, id) in [1, 0, 2, 3, 4, 5].into_iter().enumerate() {
            let slot = player + 0x603ae + index as u32 * 4;
            m.write_u16(slot, id);
            m.write_u16(slot + 2, if id == 2 { 0 } else { 1 });
            let item = ITEMS + id as u32 * 20;
            m.write_u8(
                item + 3,
                match id {
                    3 => 0,
                    4 => 12,
                    _ => 8,
                },
            );
            m.write_u8(item + 4, id as u8);
            m.write_u32(ICONS + id as u32 * 4, id as u32);
            let rect = RECTS + id as u32 * 8;
            m.write_u16(rect, id * 24);
            m.write_u32(rect + 4, 0x0018_0018);
        }
        let left = neighbor(&m, player, 0, true).unwrap();
        let right = neighbor(&m, player, 0, false).unwrap();
        assert_eq!((left.1.u, right.1.u), (120, 96));
        assert!(right.1.supply);
        assert_eq!(neighbor(&m, player, 5, false).unwrap().1.u, 24);
        // Three usable entries wrap, preserving the order of successive swipes.
        let slots = |m: &PspMemory, mobile| {
            preview_icons(m, player, 0, mobile).map(|i| i.map(|v| v.u / 24))
        };
        let edges = |m: &PspMemory, mobile| {
            edge_icons(m, player, 0, mobile).map(|i| i.map(|v| v.u / 24))
        };
        assert_eq!(slots(&m, true), [Some(5), Some(4), Some(4), Some(5)]);
        assert_eq!(edges(&m, true), [Some(1), Some(1)]);
        assert_eq!(slots(&m, false), [Some(5), Some(4), None, None]);
        assert_eq!(edges(&m, false), [None, None]);
        m.write_u32(player + 0x603ae + 4, 0x0001_0002);
        m.write_u32(player + 0x603ae + 8, 0x0001_0006);
        m.write_u8(ITEMS + 6 * 20 + 3, 8);
        m.write_u8(ITEMS + 6 * 20 + 4, 6);
        m.write_u32(ICONS + 24, 6);
        m.write_u16(RECTS + 48, 144);
        m.write_u32(RECTS + 52, 0x0018_0018);
        assert_eq!(slots(&m, true), [Some(5), Some(2), Some(4), Some(6)]);
        assert_eq!(edges(&m, true), [Some(6), Some(4)]);
        m.write_u8(player + 0x60b86, 2);
        assert_eq!(slots(&m, true), [Some(2), Some(2), None, None]);
        assert_eq!(edges(&m, true), [None, None]);
        m.write_u32(player + 0x603ae + 4, 0);
        m.write_u32(player + 0x603ae + 8, 0);
        m.write_u8(player + 0x60b86, 4);
        assert_eq!(neighbor(&m, player, 0, true), None);
        assert_eq!(neighbor(&m, player, 0, false), None);
        assert_eq!(neighbor(&m, player, 255, false), None);
    }

    #[test]
    fn expansion_wins_in_either_draw_order_and_resets_each_list() {
        let mut wheel = Wheel::default();
        let center = [378., 214., 406., 242.];
        let side = [417., 214., 441., 238.];
        for pair in [[center, side], [side, center]] {
            for rect in pair {
                wheel.observe(rect, 0x0939_e6b0, true);
            }
            assert!(wheel.expanded);
            wheel.begin_list();
            assert!(!wheel.expanded && wheel.atlas.is_none());
        }
    }
}
