use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};

use crate::memory::{PspMemory, VRAM_BASE};

#[path = "item_preview.rs"]
pub mod item_preview;
#[path = "keyboard_prompts.rs"]
mod keyboard_prompts;
pub use keyboard_prompts::KeyboardPrompts;

#[path = "vulkan_raster.rs"]
mod vulkan_raster;
pub use vulkan_raster::{
    GeometryFrame, GeometryPresenter, VulkanDevice, VulkanFrame, VulkanFrameStatus,
};

// A guard against malformed lists that never reach END. Valid scene lists can
// exceed 25,000 commands before drawing their effects and dialogue.
const MAX_LIST_COMMANDS: usize = 200_000;

struct ScaledSurface {
    pixels: Vec<u32>,
    page_versions: Vec<u64>,
}

#[derive(PartialEq, Eq)]
struct SpriteKey {
    texture: [u32; 5],
    sampling: [u32; 7],
    alpha_test: [u32; 4],
    uv: [u32; 4],
    bounds: [i32; 8],
    color: u32,
    scale: u32,
}

struct CachedSprite {
    key: SpriteKey,
    texture_bytes: Vec<u8>,
    page_start: u32,
    page_versions: Vec<u64>,
    palette: [u32; 256],
    pixels: Vec<u32>,
    covered: Vec<u8>,
    all_opaque: bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct TextureCacheKey {
    addr: u32,
    buf_width: u32,
    format: u32,
    width: u32,
    height: u32,
    swizzle: bool,
    tex_scale: u32,
    clut_shift: u32,
    clut_mask: u32,
    clut_start: u32,
}

impl TextureCacheKey {
    fn palette_matches(&self, cached: &[u32; 256], current: &[u32; 256]) -> bool {
        match self.format {
            0..=3 | 8..=10 => true,
            // A 4-bit index can only reach 16 palette slots. Other banks
            // often change between draws without changing this texture.
            4 => (0..16u32).all(|n| {
                let index = (((n >> self.clut_shift) & self.clut_mask) | self.clut_start) & 0xff;
                cached[index as usize] == current[index as usize]
            }),
            _ => cached == current,
        }
    }
}

struct UpscaledTexture {
    id: u64,
    key: TextureCacheKey,
    palette: [u32; 256],
    texture_bytes: Vec<u8>,
    page_start: u32,
    page_versions: Vec<u64>,
    scale: u32,
    uv_scale: [f32; 2],
    width: u32,
    height: u32,
    pixels: std::sync::Arc<Vec<u32>>,
    last_used: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Default))]
struct Draw3DState {
    world: bool,
    use_tex: bool,
    upscaled_idx: Option<usize>,
    color_write: bool,
    z_en: bool,
    z_func: u32,
    z_write: bool,
    a_test: bool,
    a_test_func: u32,
    a_test_ref: u32,
    a_test_mask: u32,
    a_blend: bool,
    blend_mode: u32,
    blend_sfix: u32,
    blend_dfix: u32,
    tex_func: u32,
    tex_filter: u32,
    clamp_u: bool,
    clamp_v: bool,
    min_zi: i32,
    max_zi: i32,
    scissor: [u32; 4],
}

#[derive(Clone, Copy)]
struct QueuedTriangle {
    v0: Vertex3D,
    v1: Vertex3D,
    v2: Vertex3D,
    min_x: i32,
    max_x: i32,
    sy0: i32,
    sy1: i32,
    inv_area: f32,
    batch_idx: usize,
    motion_key: Option<MotionKey>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum MotionKey {
    World(u64),
    Screen(u64),
    LoadingGlyph { key: u64, title_row: bool },
}

/// Last 3D perspective camera/viewport transform seen by the PSP GE in the current frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneCamera {
    pub view_mtx: [f32; 16],
    pub proj_mtx: [f32; 16],
    pub vp_xscale: f32,
    pub vp_yscale: f32,
    pub vp_xoffset: f32,
    pub vp_yoffset: f32,
}

#[derive(Clone, Copy, Debug)]
struct ScenePass {
    hunter_world: [f32;16],
    chest: [f32;16],
    cam: SceneCamera,
    vp_zscale: f32,
    vp_zoffset: f32,
    min_z: i32,
    max_z: i32,
    z_func: u32,
    fb_key: (u32, u32, u32),
    z_key: (u32, u32),
}

impl SceneCamera {
    /// Projects a world-space point into PSP screen coordinates `(sx, sy, view_depth)`.
    /// Returns `None` if the point lies behind or on the camera plane.
    pub fn project(&self, [wx, wy, wz]: [f32; 3]) -> Option<[f32; 3]> {
        let v = &self.view_mtx;
        let p = &self.proj_mtx;
        let vx = v[0] * wx + v[4] * wy + v[8] * wz + v[12];
        let vy = v[1] * wx + v[5] * wy + v[9] * wz + v[13];
        let vz = v[2] * wx + v[6] * wy + v[10] * wz + v[14];
        let cx = p[0] * vx + p[4] * vy + p[8] * vz + p[12];
        let cy = p[1] * vx + p[5] * vy + p[9] * vz + p[13];
        let cw = p[3] * vx + p[7] * vy + p[11] * vz + p[15];
        if !cw.is_finite() || cw <= 1e-4 {
            return None;
        }
        let inv_w = 1.0 / cw;
        let sx = (cx * inv_w) * self.vp_xscale + self.vp_xoffset;
        let sy = (cy * inv_w) * self.vp_yscale + self.vp_yoffset;
        if !sx.is_finite() || !sy.is_finite() {
            return None;
        }
        Some([sx, sy, cw])
    }
}

/// Local hunter nameplate sprite, decoded from the currently bound game atlas.
pub struct WeaponIcon {
    pub weapon: crate::weapon::Weapon,
    pub rgba: [u8; 12 * 15 * 4],
}

pub struct GeState {
    pub weapon_icon: Option<std::sync::Arc<WeaponIcon>>,
    weapon_icon_uv: Option<[f32; 2]>,
    vulkan: Option<vulkan_raster::AsyncVulkan>,
    pub base_addr: u32,
    pub offset_addr: u32,
    pub vaddr: u32,
    pub iaddr: u32,
    pub vtype: u32,
    pub fb_ptr: u32,
    pub fb_width: u32,
    pub pixel_format: u32,
    pub zbuf_ptr: u32,
    pub zbuf_width: u32,
    pub ztest_enable: bool,
    pub ztest_func: u32,
    pub zwrite_disable: bool,
    pub min_z: u16,
    pub max_z: u16,
    pub clear_mode: bool,
    pub clear_flags: u32,
    pub cull_enable: bool,
    pub cull_mode: u32,
    pub reverse_normal: bool,
    pub lighting_enable: bool,
    pub light_enable: [bool; 4],
    pub light_type: [u32; 4],
    pub light_pos: [[f32; 3]; 4],
    pub light_dir: [[f32; 3]; 4],
    pub light_ambient: [u32; 4],
    pub light_diffuse: [u32; 4],
    pub light_specular: [u32; 4],
    pub ambient_color: u32,
    pub ambient_alpha: u32,
    pub material_update: u32,
    pub material_emissive: u32,
    pub material_ambient: u32,
    pub material_diffuse: u32,
    pub material_specular: u32,
    pub material_alpha: u32,
    pub tex_enable: bool,
    pub alpha_blend_enable: bool,
    pub alpha_test_enable: bool,
    pub alpha_test_func: u32,
    pub alpha_test_ref: u32,
    pub alpha_test_mask: u32,
    pub tex_addr: u32,
    pub tex_buf_width: u32,
    pub tex_format: u32,
    pub tex_swizzle: bool,
    pub tex_func: u32,
    pub tex_width: u32,
    pub tex_height: u32,
    tex_scale: [f32; 2],
    tex_filter: u32,
    tex_offset: [f32; 2],
    pub tex_clamp_u: bool,
    pub tex_clamp_v: bool,
    pub clut_addr: u32,
    pub clut_format: u32,
    pub clut_shift: u32,
    pub clut_mask: u32,
    pub clut_start: u32,
    pub clut: [u32; 256],
    pub blend_mode: u32,
    pub blend_sfix: u32,
    pub blend_dfix: u32,
    pub scissor_x1: i32,
    pub scissor_y1: i32,
    pub scissor_x2: i32,
    pub scissor_y2: i32,
    pub world_mtx: [f32; 16],
    pub bone_mtx: [[f32; 16]; 8],
    bone_idx: usize,
    pub world_idx: usize,
    pub view_mtx: [f32; 16],
    pub view_idx: usize,
    pub proj_mtx: [f32; 16],
    pub proj_idx: usize,
    pub scene_camera: Option<SceneCamera>,
    cb_drawn: bool,
    pub charge_blade_visual: Option<(crate::charge_blade::VisualSnapshot, f32)>,
    pub vp_xscale: f32,
    pub vp_yscale: f32,
    pub vp_zscale: f32,
    pub vp_xoffset: f32,
    pub vp_yoffset: f32,
    pub vp_zoffset: f32,
    pub offset_x: f32,
    pub offset_y: f32,
    /// Use touch actions in place of the native quest shortcut strip.
    pub touch_menu: bool,
    pub track_interaction: bool,
    pub menu_cues: crate::mouse_menu::MenuCues,
    lobby_cues: crate::mouse_menu::LobbyCues,
    last_save_data: bool,
    pub list_count: u64,
    pub prim_count: u64,
    pub non_through_prim_count: u64,
    pub skip_render: bool,
    pub pixels_written: u64,
    pub callbacks: HashMap<u32, (u32, u32)>,
    pub next_cbid: u32,
    resolution_scale: u32,
    buffered_rendering: bool,
    scaled_surfaces: HashMap<(u32, u32, u32), ScaledSurface>,
    scaled_depths: HashMap<(u32, u32), Vec<u16>>,
    opaque_sprites: Vec<CachedSprite>,
    pub(crate) confirmation_cues: Option<crate::character_save::ConfirmationCues>,
    keyboard_prompts: Option<KeyboardPrompts>,
    item_hud_percent: u8,
    centered_items: bool,
    item_drag: f32,
    item_hud_active: bool,
    wheel: item_preview::Wheel,
    status_hud_percent: u8,
    buff_hud_percent: u8,
    loading_glyph_seen: bool,
    status_hud_active: bool,
    map_hud_percent: u8,
    /// Minimum minimap Y in native PSP pixels when the controller guide is stacked.
    pub map_top: f32,
    select_box_hud_percent: u8,
    quest_hud_context: bool,
    select_box_anchor: Option<(f32, f32)>,
    upscaled_textures: Vec<UpscaledTexture>,
    upscale_lru_tick: u64,
    tex_bytes_used: usize,
    pub texture_budget: usize,
    tex_addr_index: rustc_hash::FxHashMap<u32, Vec<usize>>,
    tex_rewrites: rustc_hash::FxHashMap<(u32, u32, u32, u32), u8>,
    list_tex_cache: rustc_hash::FxHashMap<TextureCacheKey, Option<usize>>,
    texture_pack: Option<crate::texture_pack::TexturePack>,
    texture_dump: Option<crate::texture_pack::TextureDumper>,
    in_execute_list: bool,
    synced_surfaces: HashSet<(u32, u32, u32)>,
    scratch_row: Vec<u32>,
    scratch_cov: Vec<bool>,
    scratch_verts: Vec<Vertex3D>,
    scratch_queued: Vec<bool>,
    scratch_tex_remap: Vec<Option<usize>>,
    queued_target: Option<((u32, u32, u32), (u32, u32))>,
    queued_batches: Vec<Draw3DState>,
    queued_tris: Vec<QueuedTriangle>,
}

fn font_trace_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("MHP3RD_FONT_TRACE").is_some())
}

impl Default for GeState {
    fn default() -> Self {
        Self::new()
    }
}

fn identity_mtx() -> [f32; 16] {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

impl GeState {
    pub fn new() -> Self {
        Self {
            base_addr: 0,
            offset_addr: 0,
            vaddr: 0,
            iaddr: 0,
            vtype: 0,
            fb_ptr: VRAM_BASE,
            fb_width: 512,
            pixel_format: 3,
            zbuf_ptr: 0,
            zbuf_width: 512,
            ztest_enable: false,
            ztest_func: 5,
            zwrite_disable: false,
            min_z: 0,
            max_z: 0xFFFF,
            clear_mode: false,
            clear_flags: 0,
            cull_enable: false,
            cull_mode: 0,
            reverse_normal: false,
            lighting_enable: false,
            light_enable: [false; 4],
            light_type: [0; 4],
            light_pos: [[0.0; 3]; 4],
            light_dir: [[0.0; 3]; 4],
            light_ambient: [0; 4],
            light_diffuse: [0x00FF_FFFF; 4],
            light_specular: [0; 4],
            ambient_color: 0x00FF_FFFF,
            ambient_alpha: 0xFF,
            material_update: 0,
            material_emissive: 0,
            material_ambient: 0x00FF_FFFF,
            material_diffuse: 0x00FF_FFFF,
            material_specular: 0,
            material_alpha: 0xFF,
            tex_enable: false,
            alpha_blend_enable: false,
            alpha_test_enable: false,
            alpha_test_func: 7,
            alpha_test_ref: 0,
            alpha_test_mask: 0xFF,
            tex_addr: 0,
            tex_buf_width: 1,
            tex_format: 3,
            tex_swizzle: false,
            tex_func: 0,
            tex_width: 512,
            tex_height: 512,
            tex_scale: [1.0; 2],
            tex_filter: 0,
            tex_offset: [0.0; 2],
            tex_clamp_u: true,
            tex_clamp_v: true,
            clut_addr: 0,
            clut_format: 3,
            clut_shift: 0,
            clut_mask: 0xFF,
            clut_start: 0,
            clut: [0xFFFF_FFFF; 256],
            blend_mode: 0x0000_0032,
            blend_sfix: 0x00FF_FFFF,
            blend_dfix: 0x00FF_FFFF,
            scissor_x1: 0,
            scissor_y1: 0,
            scissor_x2: 479,
            scissor_y2: 271,
            world_mtx: identity_mtx(),
            bone_mtx: [identity_mtx(); 8],
            bone_idx: 0,
            world_idx: 0,
            view_mtx: identity_mtx(),
            view_idx: 0,
            proj_mtx: identity_mtx(),
            proj_idx: 0,
            scene_camera: None,
            cb_drawn: false,
            charge_blade_visual: None,
            vp_xscale: 240.0,
            vp_yscale: -136.0,
            vp_zscale: 0.0,
            vp_xoffset: 240.0,
            vp_yoffset: 136.0,
            vp_zoffset: 0.0,
            offset_x: 0.0,
            offset_y: 0.0,
            touch_menu: false,
            track_interaction: false,
            menu_cues: Default::default(),
            lobby_cues: Default::default(),
            last_save_data: false,
            list_count: 0,
            prim_count: 0,
            non_through_prim_count: 0,
            skip_render: false,
            pixels_written: 0,
            callbacks: HashMap::default(),
            next_cbid: 1,
            vulkan: None,
            resolution_scale: 1,
            buffered_rendering: false,
            scaled_surfaces: HashMap::default(),
            scaled_depths: HashMap::default(),
            opaque_sprites: Vec::new(),
            confirmation_cues: None,
            keyboard_prompts: None,
            item_hud_percent: 100,
            centered_items: false,
            item_drag: 0.,
            item_hud_active: false,
            wheel: Default::default(),
            status_hud_percent: 100,
            buff_hud_percent: 100,
            weapon_icon: None,
            weapon_icon_uv: None,
            loading_glyph_seen: false,
            status_hud_active: false,
            map_hud_percent: 100,
            map_top: 0.,
            select_box_hud_percent: 100,
            quest_hud_context: true,
            select_box_anchor: None,
            upscaled_textures: Vec::new(),
            upscale_lru_tick: 0,
            tex_bytes_used: 0,
            texture_budget: 256 * 1024 * 1024,
            tex_addr_index: rustc_hash::FxHashMap::default(),
            tex_rewrites: rustc_hash::FxHashMap::default(),
            list_tex_cache: rustc_hash::FxHashMap::default(),
            texture_pack: None,
            texture_dump: None,
            in_execute_list: false,
            synced_surfaces: HashSet::default(),
            scratch_row: Vec::new(),
            scratch_cov: Vec::new(),
            scratch_verts: Vec::new(),
            scratch_queued: Vec::new(),
            scratch_tex_remap: Vec::new(),
            queued_target: None,
            queued_batches: Vec::new(),
            queued_tris: Vec::new(),
        }
    }

    pub fn center_item_hud(&mut self, enabled: bool) {
        self.centered_items = enabled;
    }

    pub fn set_item_drag(&mut self, offset: f32) {
        self.item_drag = offset.clamp(-1., 1.);
    }

    pub fn item_hud_visible(&self) -> bool {
        self.item_hud_active && self.status_hud_active
    }

    pub fn set_item_hud_percent(&mut self, percent: u8) {
        self.item_hud_percent = percent.clamp(50, 100);
    }

    pub fn set_status_hud_percent(&mut self, percent: u8) {
        self.status_hud_percent = percent.clamp(50, 100);
    }

    pub fn set_buff_hud_percent(&mut self, percent: u8) {
        self.buff_hud_percent = percent.clamp(50, 100);
    }

    pub fn set_map_hud_percent(&mut self, percent: u8) {
        self.map_hud_percent = percent.clamp(50, 100);
    }

    pub fn set_select_box_hud_percent(&mut self, percent: u8) {
        self.select_box_hud_percent = percent.clamp(50, 100);
    }

    fn scale_point_around(x: f32, y: f32, anchor: (f32, f32), percent: u8) -> (f32, f32) {
        let scale = percent as f32 / 100.0;
        (anchor.0 + (x - anchor.0) * scale, anchor.1 + (y - anchor.1) * scale)
    }

    fn in_quest_gameplay(mem: &PspMemory) -> bool {
        mem.read_slice(0x0a05_e620, 14) == Some(b"game_task.ovl\0")
            && crate::mouse_camera::gameplay(mem)
    }

    fn status_hud_point(&self, x: f32, y: f32) -> (f32, f32) {
        Self::scale_point_around(x, y, (2.0, 4.0), self.status_hud_percent)
    }

    pub fn take_lobby_cues(&mut self) -> crate::mouse_menu::LobbyCues {
        self.last_save_data = self.lobby_cues.save_data;
        std::mem::take(&mut self.lobby_cues)
    }

    pub fn quest_hud_visible(&self) -> bool {
        self.status_hud_active
    }

    fn observe_weapon_icon(&mut self, mem: &PspMemory, rect: [f32; 4], uv: [f32; 4]) {
        // Read the unscaled local nameplate, never a teammate or a menu item.
        if rect != [4., 52., 16., 67.]
            || !self.status_hud_active
            || (self.tex_width, self.tex_height, self.tex_format) != (256, 256, 4)
        {
            return;
        }
        let [u, v, right, bottom] = uv;
        if self.weapon_icon_uv == Some([u, v])
            || right - u != 12.
            || bottom - v != 15.
            || !(0.0..=244.).contains(&u)
            || !(0.0..=241.).contains(&v)
        {
            return;
        }
        let Some(combat) = crate::weapon::sample(mem, 0, false) else {
            return;
        };
        let mut rgba = [0; 12 * 15 * 4];
        for (n, pixel) in rgba.chunks_exact_mut(4).enumerate() {
            let texel = self.sample_texel_uv(
                mem,
                u as i32 + (n % 12) as i32,
                v as i32 + (n / 12) as i32,
            );
            pixel.copy_from_slice(&texel.to_le_bytes());
        }
        if rgba.chunks_exact(4).any(|p| p[3] != 0) {
            self.weapon_icon_uv = Some([u, v]);
            self.weapon_icon = Some(std::sync::Arc::new(WeaponIcon {
                weapon: combat.weapon,
                rgba,
            }));
        }
    }

    fn scale_status_hud(&mut self, prim: u32, vertices: &mut [Vertex3D]) {
        let [a, _, _, d] = vertices else { return };
        if prim != 4 || self.vtype != 0x80011e {
            return;
        }
        // Sharpness is drawn before the clock, with the minimap in between.
        // Recognize it independently so neither the map nor menus move.
        if !self.status_hud_active {
            if (self.tex_width, self.tex_height) != (256, 256) {
                return;
            }
            self.status_hud_active = (a.sx, a.sy, a.u, a.v) == (2.0, 4.0, 0.0, 17.0)
                && (d.sx, d.sy, d.u, d.v) == (69.0, 50.0, 67.0, 63.0);
            let sharpness = (a.sx, a.sy, a.u, a.v) == (73.0, 19.0, 63.0, 0.0)
                || (a.sx, a.sy, a.u, a.v) == (66.0, 22.0, 68.0, 17.0);
            if !self.status_hud_active && !sharpness {
                return;
            }
        }
        if self.status_hud_percent == 100 {
            return;
        }
        if vertices.iter().all(|v| {
            v.sz == 0.0
                && v.sx >= 0.0
                && v.sy >= 0.0
                // Rations and health boosts extend the bar, fill and end cap
                // past the normal 350px boundary. Only widen the gauge rows.
                && ((v.sx <= 480.0 && (4.0..=19.0).contains(&v.sy))
                    || (v.sx <= 350.0 && v.sy <= 50.0)
                    || (v.sx <= 112.0 && v.sy <= 152.0))
        }) {
            for v in vertices {
                (v.sx, v.sy) = self.status_hud_point(v.sx, v.sy);
            }
        }
    }

    fn hud_sprite_rect(&mut self, rect: [f32; 4], textured: bool) -> [f32; 4] {
        let [x0, y0, x1, y1] = rect;
        // Effect slots start just beyond the 96px nameplate. The game
        // cycles multiple effects through a slot. Move the origin with the
        // nameplate but size the 12x16 icons and their 13px pitch together.
        if self.status_hud_active
            && textured
            && !self.clear_mode
            && self.vtype == 0x80011e
            && (self.tex_width, self.tex_height) == (256, 256)
            && (98.0..=150.0).contains(&x0)
            && (x0 - 98.0) % 13.0 == 0.0
            && (50.0..=136.0).contains(&y0)
            && x1 - x0 == 12.0
            && y1 - y0 == 16.0
        {
            let (left, top) = self.status_hud_point(98.0, 50.0);
            let scale = self.buff_hud_percent as f32 / 100.0;
            let pitch = self.buff_hud_percent.max(self.status_hud_percent) as f32 / 100.0;
            let x = left + (x0 - 98.0) * scale;
            let y = top + (y0 - 50.0) * pitch;
            return [x, y, x + 12.0 * scale, y + 16.0 * scale];
        }
        // Party icons and queued name glyphs use sprites instead of strips.
        if self.status_hud_percent < 100
            && self.status_hud_active
            && textured
            && !self.clear_mode
            && self.vtype == 0x80011e
            && x0 >= 2.0
            && x1 <= 112.0
            && y0 >= 50.0
            && y1 <= 152.0
            && (1.0..=16.0).contains(&(x1 - x0))
            && (1.0..=18.0).contains(&(y1 - y0))
        {
            let (x0, y0) = self.status_hud_point(x0, y0);
            let (x1, y1) = self.status_hud_point(x1, y1);
            return [x0, y0, x1, y1];
        }
        if let Some(scaled) = self.map_sprite_rect(rect, textured) {
            return scaled;
        }
        if let Some(scaled) = self.select_box_sprite_rect(rect, textured) {
            return scaled;
        }
        self.item_sprite_rect(rect, textured)
    }

    fn is_map_hud_candidate(&self) -> bool {
        self.quest_hud_context
            && !self.status_hud_active
            && !self.item_hud_active
            && self.vtype == 0x80011e
            && (self.tex_width, self.tex_height) == (256, 256)
    }

    fn map_hud_point(&self, x: f32, y: f32) -> (f32, f32) {
        // Keep the top of the map below the move guide as the map grows.
        let (x, y) = Self::scale_point_around(x, y, (476.0, 20.0), self.map_hud_percent);
        let top = 20. * (1. - self.map_hud_percent as f32 / 100.);
        (x, y + 28.0f32.max(self.map_top - top))
    }

    fn scale_map_hud(&self, prim: u32, vertices: &mut [Vertex3D]) {
        if prim != 4 || !self.is_map_hud_candidate() {
            return;
        }
        if vertices.iter().all(|v| {
            v.sz == 0.0 && (348.0..=480.0).contains(&v.sx) && (0.0..=150.0).contains(&v.sy)
        }) {
            for v in vertices {
                (v.sx, v.sy) = self.map_hud_point(v.sx, v.sy);
            }
        }
    }

    fn map_sprite_rect(&self, rect: [f32; 4], textured: bool) -> Option<[f32; 4]> {
        if !textured || self.clear_mode || !self.is_map_hud_candidate() {
            return None;
        }
        let [x0, y0, x1, y1] = rect;
        if (348.0..=480.0).contains(&x0)
            && (348.0..=480.0).contains(&x1)
            && (0.0..=150.0).contains(&y0)
            && (0.0..=150.0).contains(&y1)
        {
            let (sx0, sy0) = self.map_hud_point(x0, y0);
            let (sx1, sy1) = self.map_hud_point(x1, y1);
            Some([sx0, sy0, sx1, sy1])
        } else {
            None
        }
    }

    fn is_select_box_hud_candidate(&self) -> bool {
        self.select_box_hud_percent < 100
            && self.quest_hud_context
            && self.vtype == 0x80011e
            && (self.tex_width, self.tex_height) == (256, 256)
    }

    fn select_box_anchor_for_bounds(&mut self, min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> Option<(f32, f32)> {
        let w = max_x - min_x;
        let h = max_y - min_y;
        if w > 44.0
            || h > 44.0
            || min_x < 185.0
            || max_x > 295.0
            || min_y < 85.0
            || max_y > 190.0
        {
            return None;
        }
        let cx = (min_x + max_x) * 0.5;
        let cy = (min_y + max_y) * 0.5;
        match self.select_box_anchor {
            None => {
                if w.max(h) >= 20.0 {
                    let anchor = (cx, cy);
                    self.select_box_anchor = Some(anchor);
                    Some(anchor)
                } else {
                    None
                }
            }
            Some(anchor) if (cx - anchor.0).abs() <= 36.0 && (cy - anchor.1).abs() <= 36.0 => {
                Some(anchor)
            }
            _ => None,
        }
    }

    fn scale_select_box_hud(&mut self, prim: u32, vertices: &mut [Vertex3D]) {
        if prim != 4 || !self.is_select_box_hud_candidate() || vertices.is_empty() {
            return;
        }
        let (mut min_x, mut max_x, mut min_y, mut max_y) =
            (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
        for v in vertices.iter() {
            if v.sz != 0.0 {
                return;
            }
            min_x = min_x.min(v.sx);
            max_x = max_x.max(v.sx);
            min_y = min_y.min(v.sy);
            max_y = max_y.max(v.sy);
        }
        if let Some(anchor) = self.select_box_anchor_for_bounds(min_x, min_y, max_x, max_y) {
            for v in vertices {
                (v.sx, v.sy) =
                    Self::scale_point_around(v.sx, v.sy, anchor, self.select_box_hud_percent);
            }
        }
    }

    fn select_box_sprite_rect(&mut self, rect: [f32; 4], textured: bool) -> Option<[f32; 4]> {
        if !textured || self.clear_mode || !self.is_select_box_hud_candidate() {
            return None;
        }
        let [x0, y0, x1, y1] = rect;
        // Skip small font glyphs (e.g. obtained-item banners overlapping the
        // carving diamond); only scale icon/button-sized select-box sprites.
        if (x1 - x0).abs() < 12.0 || (y1 - y0).abs() < 12.0 {
            return None;
        }
        let anchor = self.select_box_anchor_for_bounds(
            x0.min(x1),
            y0.min(y1),
            x0.max(x1),
            y0.max(y1),
        )?;
        let (sx0, sy0) = Self::scale_point_around(x0, y0, anchor, self.select_box_hud_percent);
        let (sx1, sy1) = Self::scale_point_around(x1, y1, anchor, self.select_box_hud_percent);
        Some([sx0, sy0, sx1, sy1])
    }

    fn scale_item_hud(&mut self, prim: u32, vertices: &mut [Vertex3D]) {
        // The quest selector starts with the left cap of its three-piece
        // nameplate. Check both screen and atlas coordinates so other menus
        // in the same corner cannot start a selector.
        let [a, _, _, d] = vertices else { return };
        if prim != 4 || self.vtype != 0x80011e {
            return;
        }
        if !self.item_hud_active {
            self.item_hud_active = (self.tex_width, self.tex_height) == (256, 256)
                && (a.sx, a.sy, a.u, a.v) == (321.0, 252.0, 224.0, 68.0)
                && (d.sx, d.sy, d.u, d.v) == (329.0, 270.0, 232.0, 86.0);
        }
        // Hide just the control hints and their backing plates on touch.
        // The neighboring circle at (403,236) holds the stack count.
        if self.centered_items && self.item_hud_active
            && (self.tex_width, self.tex_height) == (256, 256)
            && matches!((a.sx, a.sy, d.sx, d.sy),
                (346., 222., 366., 234.) | (362., 235., 381., 254.)
                | (364., 237., 380., 253.) | (321., 240., 353., 257.)
                | (464., 240., 432., 257.) | (332., 241., 348., 257.)
                | (438., 241., 454., 257.))
        {
            for v in vertices { v.sx = 0.; }
            return;
        }
        // The collapsed selector's L/Q prompt would sit behind the left
        // preview. Keep it on the outside, before applying the HUD scale.
        if self.item_hud_active
            && (self.tex_width, self.tex_height) == (256, 256)
            && (a.sx, a.sy, d.sx, d.sy) == (346., 222., 366., 234.)
            && (a.u, a.v, d.u, d.v) == (129., 32., 149., 44.)
        {
            for v in vertices.iter_mut() {
                v.sx -= 36.;
            }
        }
        if self.item_hud_active
            && (self.centered_items || self.item_hud_percent < 100)
            && vertices.iter().all(|v| {
                (304.0..=480.0).contains(&v.sx) && (168.0..=272.0).contains(&v.sy) && v.sz == 0.0
            })
        {
            for v in vertices {
                (v.sx, v.sy) = self.item_hud_point(v.sx, v.sy);
            }
        }
    }

    fn item_hud_point(&self, x: f32, y: f32) -> (f32, f32) {
        item_preview::point(x, y, self.item_hud_percent, self.centered_items)
    }

    fn item_sprite_rect(&mut self, rect: [f32; 4], textured: bool) -> [f32; 4] {
        let [x0, y0, x1, y1] = rect;
        if !self.item_hud_active || !textured || self.clear_mode {
            return rect;
        }
        let (w, h) = (x1 - x0, y1 - y0);
        // The selected item and sliding neighbors are sprites, unlike the
        // strips making up the wheel. Preserve fractional positions so the
        // sprite center stays on the frame center at every HUD scale.
        let icon = self.vtype == 0x80011e
            && (self.tex_width, self.tex_height) == (256, 256)
            && x0 >= 304.0 && x1 <= 480.0 && y0 >= 204.0 && y1 <= 252.0
            && (20.0..=32.0).contains(&w) && w == h;
        let label = x0 >= 321.0 && x1 <= 465.0 && y0 >= 251.0 && y1 <= 271.0;
        let quantity = x0 >= 400.0 && x1 <= 422.0 && y0 >= 235.0 && y1 <= 254.0;
        let glyph = (label || quantity) && (1.0..=16.0).contains(&w) && (1.0..=18.0).contains(&h);
        if icon && self.tex_format == 4 && self.tex_buf_width == 256 {
            self.wheel.observe(rect, self.tex_addr, self.tex_swizzle);
        }
        if (self.centered_items || self.item_hud_percent < 100) && (icon || glyph) {
            // Keep the native icon layers (including disabled/supply marks)
            // in step with the adjacent preview icons while dragging.
            let (x0, y0, x1, y1) = if self.centered_items && icon && rect == [378., 214., 406., 242.] {
                let dx = self.item_drag * 41.;
                let inset = self.item_drag.abs() * 4.;
                let lift = self.item_drag.abs() * 2.;
                (x0 + dx + inset, y0 + inset - lift, x1 + dx - inset, y1 - inset - lift)
            } else { (x0, y0, x1, y1) };
            let (x0, y0) = self.item_hud_point(x0, y0);
            let (x1, y1) = self.item_hud_point(x1, y1);
            let scaled = [x0, y0, x1, y1];
            return if glyph { scaled.map(f32::round) } else { scaled };
        }
        rect
    }

    pub fn set_texture_pack(&mut self, pack: Option<crate::texture_pack::TexturePack>) {
        self.flush_queued_3d();
        if let Some(gpu) = self.vulkan.as_mut() {
            for texture in &self.upscaled_textures {
                gpu.retire_image(texture.id);
            }
        }
        self.upscaled_textures.clear();
        self.tex_bytes_used = 0;
        self.tex_addr_index.clear();
        self.tex_rewrites.clear();
        self.list_tex_cache.clear();
        self.opaque_sprites.clear();
        self.texture_pack = pack;
    }

    pub fn set_texture_dump(&mut self, dumper: Option<crate::texture_pack::TextureDumper>) {
        self.texture_dump = dumper;
    }

    pub fn set_keyboard_prompts(&mut self, prompts: KeyboardPrompts) {
        self.flush_queued_3d();
        if let Some(gpu) = self.vulkan.as_mut() {
            for texture in &self.upscaled_textures {
                gpu.retire_image(texture.id);
            }
        }
        self.upscaled_textures.clear();
        self.tex_bytes_used = 0;
        self.tex_addr_index.clear();
        self.tex_rewrites.clear();
        self.list_tex_cache.clear();
        self.opaque_sprites.clear();
        self.keyboard_prompts = Some(prompts);
    }

    pub fn set_resolution_scale(&mut self, scale: u32) {
        self.set_render_resolution(scale, false);
    }

    pub fn enable_vulkan(&mut self) -> Result<String, String> {
        let (renderer, adapter) = vulkan_raster::VulkanRaster::new()?;
        self.vulkan = Some(vulkan_raster::AsyncVulkan::spawn(renderer));
        Ok(adapter)
    }

    pub fn enable_vulkan_on_device(
        &mut self,
        device: wgpu::Device,
        queue: wgpu::Queue,
    ) -> Result<(), String> {
        let renderer = vulkan_raster::VulkanRaster::on_device(device, queue)?;
        self.vulkan = Some(vulkan_raster::AsyncVulkan::spawn(renderer));
        Ok(())
    }

    /// Sample all guest raster passes in one worker tick, asynchronously.
    pub fn profile_gpu_tick(&mut self) -> Option<f32> {
        self.vulkan.as_mut()?.profile_tick()
    }

    pub fn vulkan_enabled(&self) -> bool {
        self.vulkan.is_some()
    }

    pub fn geometry_presenter(&self) -> Option<GeometryPresenter> {
        self.vulkan.as_ref()?.geometry_presenter()
    }

    pub fn capture_geometry(&mut self, enabled: bool) {
        if let Some(gpu) = &mut self.vulkan {
            gpu.capture_geometry(enabled);
        }
    }

    pub fn take_geometry_frame(
        &mut self,
        fb: u32,
        stride: u32,
        format: u32,
    ) -> Option<GeometryFrame> {
        self.vulkan
            .as_mut()?
            .take_geometry_frame((fb & 0x1fff_ffff, stride, format))
    }

    /// Includes software and non-interpolated frames. Consume once per guest tick.
    pub fn take_loading_glyph(&mut self) -> bool {
        std::mem::take(&mut self.loading_glyph_seen)
    }

    pub fn has_loading_frame(&self, fb: u32, stride: u32, format: u32) -> bool {
        self.vulkan
            .as_ref()
            .is_some_and(|gpu| gpu.has_loading_frame((fb & 0x1fff_ffff, stride, format)))
    }

    pub fn inspect_frame(&self, fb: u32, stride: u32, fmt: u32) -> (VulkanFrameStatus, bool) {
        self.vulkan.as_ref().map_or((VulkanFrameStatus::Unavailable, false),
            |gpu| gpu.inspect((fb & 0x1fff_ffff, stride, fmt)))
    }

    pub fn vulkan_frame_status(&self, fb: u32, stride: u32, format: u32) -> VulkanFrameStatus {
        self.vulkan
            .as_ref()
            .map_or(VulkanFrameStatus::Unavailable, |gpu| {
                gpu.frame_status((fb & 0x1fff_ffff, stride, format))
            })
    }

    /// Use the parallel framebuffer renderer at native resolution when needed.
    pub fn set_render_resolution(&mut self, scale: u32, buffer_native: bool) {
        let scale = scale.clamp(1, 8);
        let buffered_rendering = scale > 1 || buffer_native;
        if self.resolution_scale != scale || self.buffered_rendering != buffered_rendering {
            self.queued_tris.clear();
            self.queued_batches.clear();
            self.queued_target = None;
            self.resolution_scale = scale;
            self.buffered_rendering = buffered_rendering;
            self.opaque_sprites.clear();
            self.scaled_surfaces.clear();
            self.scaled_depths.clear();
            self.list_tex_cache.clear();
            self.synced_surfaces.clear();
            if let Some(gpu) = self.vulkan.as_mut() {
                gpu.clear_targets();
            }
        }
    }

    pub fn resolution_scale(&self) -> u32 {
        self.resolution_scale
    }

    fn in_result_overlay(mem: &PspMemory) -> bool {
        mem.read_slice(0x0a1b_b020, 11) == Some(b"result.ovl\0")
    }

    fn sync_scaled_surface(&mut self, mem: &PspMemory, fb: u32, stride: u32, fmt: u32) {
        if !self.buffered_rendering {
            return;
        }
        let key = (fb & 0x1fff_ffff, stride, fmt);
        if self.synced_surfaces.contains(&key) {
            return;
        }
        self.flush_queued_3d();
        // Limit cached surfaces to keep memory bounded when games use many targets.
        if !self.scaled_surfaces.contains_key(&key) && self.scaled_surfaces.len() >= 4 {
            self.scaled_surfaces.clear();
            self.synced_surfaces.clear();
            if let Some(gpu) = self.vulkan.as_mut() {
                gpu.clear_color_targets();
            }
        }
        let scale = self.resolution_scale as usize;
        let bytes_per_pixel = if fmt == 3 { 4usize } else { 2usize };
        let page_start = key.0 & !4095;
        let end = key.0 as u64 + stride as u64 * 272 * bytes_per_pixel as u64;
        let page_count = ((end - page_start as u64 + 4095) / 4096) as usize;
        let result_overlay = self.vulkan.is_some() && Self::in_result_overlay(mem);
        let surface = self
            .scaled_surfaces
            .entry(key)
            .or_insert_with(|| ScaledSurface {
                pixels: vec![if result_overlay { 0xFF00_0000 } else { 0 }; 480 * 272 * scale * scale],
                page_versions: vec![u64::MAX; page_count],
            });
        let mut any_dirty = false;
        for (i, version) in surface.page_versions.iter().enumerate() {
            let current = mem.page_generation(page_start.wrapping_add((i * 4096) as u32));
            if *version != current {
                any_dirty = true;
                break;
            }
        }
        if any_dirty {
            if let Some(gpu) = self.vulkan.as_mut() {
                gpu.readback_color(key, &mut surface.pixels, false);
            }
            let mut dirty = vec![false; page_count];
            for (i, version) in surface.page_versions.iter_mut().enumerate() {
                let current = mem.page_generation(page_start.wrapping_add((i * 4096) as u32));
                if *version != current {
                    *version = current;
                    dirty[i] = true;
                }
            }
            // Vulkan does not write quest frames back into guest VRAM. On the
            // reward screen (result.ovl), avoid copying stale VRAM textures or
            // font atlases into the display surface as garbage pixels.
            if !result_overlay {
                let width = 480 * scale;
                for y in 0..272usize {
                    for x in 0..480usize {
                        let addr = key.0 as u64 + ((y * stride as usize + x) * bytes_per_pixel) as u64;
                        let page = ((addr - page_start as u64) / 4096) as usize;
                        if !dirty.get(page).copied().unwrap_or(false) {
                            continue;
                        }
                        let color = read_fb_pixel(mem, fb, stride, fmt, x as u32, y as u32);
                        for sy in 0..scale {
                            let start = (y * scale + sy) * width + x * scale;
                            surface.pixels[start..start + scale].fill(color);
                        }
                    }
                }
            }
        }
        self.synced_surfaces.insert(key);
    }

    pub fn scaled_framebuffer(
        &mut self,
        mem: &PspMemory,
        fb: u32,
        stride: u32,
        fmt: u32,
    ) -> Option<&[u32]> {
        if !self.buffered_rendering {
            return None;
        }
        self.flush_queued_3d();
        // Guest writes may happen after the last display list.
        let key = (fb & 0x1fff_ffff, stride, fmt);
        self.synced_surfaces.remove(&key);
        self.sync_scaled_surface(mem, fb, stride, fmt);
        if let (Some(gpu), Some(surface)) =
            (self.vulkan.as_mut(), self.scaled_surfaces.get_mut(&key))
        {
            gpu.readback_color(key, &mut surface.pixels, true);
        }
        self.scaled_surfaces
            .get(&key)
            .map(|surface| surface.pixels.as_slice())
    }

    pub fn vulkan_framebuffer(
        &mut self,
        mem: &PspMemory,
        fb: u32,
        stride: u32,
        fmt: u32,
    ) -> Option<std::sync::Arc<VulkanFrame>> {
        self.present_snapshot(mem, fb, stride, fmt, false).0
    }

    pub fn present_snapshot(&mut self, mem: &PspMemory, fb: u32, stride: u32, fmt: u32, geometry: bool)
        -> (Option<std::sync::Arc<VulkanFrame>>, Option<GeometryFrame>)
    {
        if !self.buffered_rendering || self.vulkan.is_none() {
            return (None, None);
        }
        self.flush_queued_3d();
        let key = (fb & 0x1fff_ffff, stride, fmt);
        self.synced_surfaces.remove(&key);
        self.sync_scaled_surface(mem, fb, stride, fmt);
        self.vulkan.as_mut().unwrap().present_color(key, geometry)
    }

    pub fn execute_list(&mut self, mem: &mut PspMemory, list_addr: u32, stall_addr: u32) -> Option<String> {
        self.execute_list_inner(mem, list_addr, stall_addr, true)
    }

    pub fn execute_list_quiet(&mut self, mem: &mut PspMemory, list_addr: u32, stall_addr: u32) {
        let _ = self.execute_list_inner(mem, list_addr, stall_addr, false);
    }

    fn execute_list_inner(
        &mut self,
        mem: &mut PspMemory,
        mut pc: u32,
        stall: u32,
        log: bool,
    ) -> Option<String> {
        self.synced_surfaces.clear();
        self.list_tex_cache.clear();
        self.cb_drawn = false;
        self.in_execute_list = true;
        self.item_hud_active = false;
        self.wheel.begin_list();
        self.status_hud_active = false;
        self.quest_hud_context = Self::in_quest_gameplay(mem);
        self.select_box_anchor = None;
        self.menu_cues = Default::default();
        self.menu_cues.prev_save_data = self.last_save_data;
        self.list_count += 1;
        let mut call_stack: Vec<(u32, u32)> = Vec::new();
        let mut cmds = 0usize;
        while cmds < MAX_LIST_COMMANDS {
            if stall != 0 && pc == stall {
                break;
            }
            let word = mem.read_u32(pc);
            pc = pc.wrapping_add(4);
            cmds += 1;

            let op = (word >> 24) as u8;
            let arg = word & 0x00FF_FFFF;
            match op {
                0x00 => {} // NOP
                0x01 => {
                    self.vaddr = (self.base_addr | arg).wrapping_add(self.offset_addr) & 0x0fff_ffff
                }
                0x02 => {
                    self.iaddr = (self.base_addr | arg).wrapping_add(self.offset_addr) & 0x0fff_ffff
                }
                0x04 => {
                    let prim_type = (arg >> 16) & 0x7;
                    let count = (arg & 0xFFFF) as usize;
                    self.prim_count += 1;
                    self.draw_prim(mem, prim_type, count);
                }
                0x08 => {
                    pc = (self.base_addr | (arg & !3)).wrapping_add(self.offset_addr) & 0x0fff_ffff
                }
                0x0A => {
                    call_stack.push((pc, self.offset_addr));
                    pc = (self.base_addr | (arg & !3)).wrapping_add(self.offset_addr) & 0x0fff_ffff;
                }
                0x0B => {
                    if let Some((ret, offset)) = call_stack.pop() {
                        pc = ret;
                        self.offset_addr = offset;
                    }
                }
                0x0C => break, // END
                0x0F => {}     // FINISH precedes END; the HLE wrapper calls the finish callback.
                0x10 => self.base_addr = (arg & 0x000F_0000) << 8,
                0x12 => self.vtype = arg,
                0x13 => self.offset_addr = arg << 8,
                0x14 => self.offset_addr = pc.wrapping_sub(4),
                0x17 => self.lighting_enable = (arg & 1) != 0,
                0x18..=0x1B => self.light_enable[(op - 0x18) as usize] = (arg & 1) != 0,
                0x1D => self.cull_enable = (arg & 1) != 0,
                0x1E => self.tex_enable = (arg & 1) != 0,
                0x21 => self.alpha_blend_enable = (arg & 1) != 0,
                0x22 => self.alpha_test_enable = (arg & 1) != 0,
                0x23 => self.ztest_enable = (arg & 1) != 0,
                0x2A => self.bone_idx = (arg & 0x7F) as usize,
                0x2B => {
                    if self.bone_idx < 96 {
                        let matrix = self.bone_idx / 12;
                        let element = self.bone_idx % 12;
                        self.bone_mtx[matrix][(element / 3) * 4 + element % 3] = f24_to_f32(arg);
                        self.bone_idx += 1;
                    }
                }
                0x3A => self.world_idx = (arg & 0xF) as usize,
                0x3B => {
                    if self.world_idx < 12 {
                        let col = self.world_idx / 3;
                        let row = self.world_idx % 3;
                        self.world_mtx[col * 4 + row] = f24_to_f32(arg);
                        self.world_idx += 1;
                    }
                }
                0x3C => self.view_idx = (arg & 0xF) as usize,
                0x3D => {
                    if self.view_idx < 12 {
                        let col = self.view_idx / 3;
                        let row = self.view_idx % 3;
                        self.view_mtx[col * 4 + row] = f24_to_f32(arg);
                        self.view_idx += 1;
                    }
                }
                0x3E => self.proj_idx = (arg & 0xF) as usize,
                0x3F => {
                    if self.proj_idx < 16 {
                        self.proj_mtx[self.proj_idx] = f24_to_f32(arg);
                        self.proj_idx += 1;
                    }
                }
                0x42 => self.vp_xscale = f24_to_f32(arg),
                0x43 => self.vp_yscale = f24_to_f32(arg),
                0x44 => self.vp_zscale = f24_to_f32(arg),
                0x45 => self.vp_xoffset = f24_to_f32(arg),
                0x46 => self.vp_yoffset = f24_to_f32(arg),
                0x47 => self.vp_zoffset = f24_to_f32(arg),
                0x48 => self.tex_scale[0] = f24_to_f32(arg),
                0x49 => self.tex_scale[1] = f24_to_f32(arg),
                0x4A => self.tex_offset[0] = f24_to_f32(arg),
                0x4B => self.tex_offset[1] = f24_to_f32(arg),
                0x4C => self.offset_x = (arg & 0xffff) as f32 / 16.0,
                0x4D => self.offset_y = (arg & 0xffff) as f32 / 16.0,
                0x51 => self.reverse_normal = (arg & 1) != 0,
                0x53 => self.material_update = arg & 0x7,
                0x54 => self.material_emissive = arg & 0x00FF_FFFF,
                0x55 => self.material_ambient = arg & 0x00FF_FFFF,
                0x56 => self.material_diffuse = arg & 0x00FF_FFFF,
                0x57 => self.material_specular = arg & 0x00FF_FFFF,
                0x58 => self.material_alpha = arg & 0xFF,
                0x5C => self.ambient_color = arg & 0x00FF_FFFF,
                0x5D => self.ambient_alpha = arg & 0xFF,
                0x5F..=0x62 => self.light_type[(op - 0x5F) as usize] = arg & 0x3,
                0x63..=0x6E => {
                    let idx = (op - 0x63) as usize;
                    self.light_pos[idx / 3][idx % 3] = f24_to_f32(arg);
                }
                0x6F..=0x7A => {
                    let idx = (op - 0x6F) as usize;
                    self.light_dir[idx / 3][idx % 3] = f24_to_f32(arg);
                }
                0x8F..=0x9A => {
                    let idx = (op - 0x8F) as usize;
                    let color = arg & 0x00FF_FFFF;
                    match idx % 3 {
                        0 => self.light_ambient[idx / 3] = color,
                        1 => self.light_diffuse[idx / 3] = color,
                        _ => self.light_specular[idx / 3] = color,
                    }
                }
                0x9B => self.cull_mode = arg & 1,
                0x9C => {
                    let lo = arg & 0x00FF_FFFF;
                    self.fb_ptr = VRAM_BASE | ((self.fb_ptr & 0x00F0_0000) | lo);
                }
                0x9D => {
                    let hi = (arg & 0x00FF_FFFF) << 8;
                    self.fb_ptr = VRAM_BASE | ((self.fb_ptr & 0x00FF_FFFF) | (hi & 0x00F0_0000));
                    self.fb_width = (arg & 0x07FF).max(64);
                }
                0x9E => {
                    let lo = arg & 0x00FF_FFFF;
                    self.zbuf_ptr = VRAM_BASE | ((self.zbuf_ptr & 0x00F0_0000) | lo);
                }
                0x9F => {
                    let hi = (arg & 0x00FF_FFFF) << 8;
                    self.zbuf_ptr =
                        VRAM_BASE | ((self.zbuf_ptr & 0x00FF_FFFF) | (hi & 0x00F0_0000));
                    self.zbuf_width = (arg & 0x07FF).max(64);
                }
                0xA0 => self.tex_addr = (self.tex_addr & 0xFF00_0000) | arg,
                0xA8 => {
                    self.tex_addr = (self.tex_addr & 0x00FF_FFFF) | ((arg & 0x00FF_0000) << 8);
                    self.tex_buf_width = (arg & 0x07FF).max(1);
                }
                0xB0 => self.clut_addr = (self.clut_addr & 0xFF00_0000) | arg,
                0xB1 => {
                    self.clut_addr = (self.clut_addr & 0x00FF_FFFF) | ((arg & 0x00FF_0000) << 8)
                }
                0xB8 => {
                    self.tex_width = 1u32 << (arg & 0xF).min(10);
                    self.tex_height = 1u32 << ((arg >> 8) & 0xF).min(10);
                }
                0xC2 => self.tex_swizzle = (arg & 1) != 0,
                0xC3 => self.tex_format = arg & 0xF,
                0xC7 => {
                    self.tex_clamp_u = (arg & 1) != 0;
                    self.tex_clamp_v = ((arg >> 8) & 1) != 0;
                }
                0xC4 => {
                    // CLOAD: load (arg & 0x3F) * 8 CLUT entries
                    let blocks = ((arg & 0x3F) as usize).min(32);
                    let entries = if self.clut_format == 3 {
                        blocks * 8
                    } else {
                        blocks * 16
                    }
                    .min(256);
                    for i in 0..entries {
                        self.clut[i] = match self.clut_format {
                            0 => decode_5650(
                                mem.read_u16(self.clut_addr.wrapping_add((i * 2) as u32)),
                            ),
                            1 => decode_5551(
                                mem.read_u16(self.clut_addr.wrapping_add((i * 2) as u32)),
                            ),
                            2 => decode_4444(
                                mem.read_u16(self.clut_addr.wrapping_add((i * 2) as u32)),
                            ),
                            3 => mem.read_u32(self.clut_addr.wrapping_add((i * 4) as u32)),
                            _ => 0xFFFF_FFFF,
                        };
                    }
                    self.list_tex_cache.clear();
                }
                0xC5 => {
                    self.clut_format = arg & 0x3;
                    self.clut_shift = (arg >> 2) & 0x1F;
                    self.clut_mask = (arg >> 8) & 0xFF;
                    self.clut_start = ((arg >> 16) & 0x1F) << 4;
                    self.list_tex_cache.clear();
                }
                0xC6 => self.tex_filter = arg,
                0xCB | 0xCC => self.list_tex_cache.clear(),
                0xC9 => self.tex_func = arg,
                0xD2 => self.pixel_format = arg & 0x3,
                0xD3 => {
                    self.clear_mode = (arg & 1) != 0;
                    self.clear_flags = (arg >> 8) & 0x7;
                }
                0xD4 => {
                    self.scissor_x1 = (arg & 0x3FF) as i32;
                    self.scissor_y1 = ((arg >> 10) & 0x3FF) as i32;
                }
                0xD5 => {
                    self.scissor_x2 = (arg & 0x3FF) as i32;
                    self.scissor_y2 = ((arg >> 10) & 0x3FF) as i32;
                }
                0xD6 => self.min_z = (arg & 0xFFFF) as u16,
                0xD7 => self.max_z = (arg & 0xFFFF) as u16,
                0xDB => {
                    self.alpha_test_func = arg & 0x7;
                    self.alpha_test_ref = (arg >> 8) & 0xFF;
                    self.alpha_test_mask = (arg >> 16) & 0xFF;
                }
                0xDE => self.ztest_func = arg & 0x7,
                0xDF => self.blend_mode = arg,
                0xE0 => self.blend_sfix = arg & 0x00FF_FFFF,
                0xE1 => self.blend_dfix = arg & 0x00FF_FFFF,
                0xE7 => self.zwrite_disable = (arg & 1) != 0,
                _ => {}
            }
        }

        self.flush_queued_3d();
        self.in_execute_list = false;
        log.then(|| {
            format!(
                "[GE] List #{} ({} cmds, fb=0x{:08X}, w={}, prims={}, px={})",
                self.list_count, cmds, self.fb_ptr, self.fb_width, self.prim_count, self.pixels_written
            )
        })
    }

    fn draw_prim(&mut self, mem: &mut PspMemory, prim_type: u32, count: usize) {
        if count == 0 {
            return;
        }
        if !self.skip_render {
            if self.buffered_rendering {
                let key = (self.fb_ptr & 0x1fff_ffff, self.fb_width, self.pixel_format);
                let target = (key, (self.zbuf_ptr & 0x1fff_ffff, self.zbuf_width));
                if !self.queued_tris.is_empty() && self.queued_target != Some(target) {
                    self.flush_queued_3d();
                }
                if !self.synced_surfaces.contains(&key) {
                    let bytes = if key.2 == 3 { 4u64 } else { 2u64 };
                    let start = key.0 as u64;
                    let end = start + key.1 as u64 * 272 * bytes;
                    self.scaled_surfaces.retain(|other, _| {
                        let other_bytes = if other.2 == 3 { 4u64 } else { 2u64 };
                        let other_start = other.0 as u64;
                        let other_end = other_start + other.1 as u64 * 272 * other_bytes;
                        *other == key || end <= other_start || other_end <= start
                    });
                    self.synced_surfaces
                        .retain(|other| self.scaled_surfaces.contains_key(other));
                    if let Some(gpu) = self.vulkan.as_mut() {
                        let keep: Vec<_> = self.scaled_surfaces.keys().copied().collect();
                        gpu.retain_color_targets(keep);
                    }
                }
            }
            self.sync_scaled_surface(mem, self.fb_ptr, self.fb_width, self.pixel_format);
        }
        let through = (self.vtype & (1 << 23)) != 0;
        let tex_fmt = self.vtype & 0x3;
        let col_fmt = (self.vtype >> 2) & 0x7;
        let nrm_fmt = (self.vtype >> 5) & 0x3;
        let pos_fmt = (self.vtype >> 7) & 0x3;
        let weight_fmt = (self.vtype >> 9) & 0x3;
        let idx_fmt = (self.vtype >> 11) & 0x3;

        if idx_fmt == 3 || pos_fmt == 0 {
            return;
        }

        let tex_size = match tex_fmt {
            1 => 2,
            2 => 4,
            3 => 8,
            _ => 0,
        };
        let col_size = match col_fmt {
            4 | 5 | 6 => 2,
            7 => 4,
            _ => 0,
        };
        let nrm_size = match nrm_fmt {
            1 => 3,
            2 => 6,
            3 => 12,
            _ => 0,
        };
        let pos_size = match pos_fmt {
            1 => 3,
            2 => 6,
            3 => 12,
            _ => 0,
        };
        let weight_size = match weight_fmt {
            1 => 1,
            2 => 2,
            3 => 4,
            _ => 0,
        };
        let weight_count = if weight_fmt == 0 {
            0
        } else {
            ((self.vtype >> 14) & 7) as usize + 1
        };

        let tex_align = if tex_fmt == 3 {
            4
        } else if tex_fmt == 2 {
            2
        } else {
            1
        };
        let col_align = if col_fmt == 7 {
            4
        } else if col_fmt >= 4 {
            2
        } else {
            1
        };
        let pos_align = if pos_fmt == 3 {
            4
        } else if pos_fmt == 2 {
            2
        } else {
            1
        };
        let normal_align = match nrm_fmt {
            2 => 2,
            3 => 4,
            _ => 1,
        };
        let max_align = tex_align
            .max(col_align)
            .max(pos_align)
            .max(normal_align)
            .max(weight_size)
            .max(1);

        let align_up = |v: usize, a: usize| (v + a - 1) & !(a - 1);
        let tex_off = align_up(weight_size * weight_count, tex_align);
        let col_off = align_up(tex_off + tex_size, col_align);
        let nrm_off = align_up(col_off + col_size, normal_align);
        let pos_off = align_up(nrm_off + nrm_size, pos_align);
        let stride = align_up(pos_off + pos_size, max_align);

        if stride == 0 {
            return;
        }

        let vertex_base = self.vaddr;
        let index_base = self.iaddr;
        let vertex_address = |mem: &PspMemory, i: usize| {
            let index = match idx_fmt {
                1 => mem.read_u8(index_base.wrapping_add(i as u32)) as u32,
                2 => mem.read_u16(index_base.wrapping_add((i * 2) as u32)) as u32,
                _ => i as u32,
            };
            vertex_base.wrapping_add(index.wrapping_mul(stride as u32))
        };
        // PRIM consumes vertices or indices, including across consecutive draws.
        if idx_fmt == 0 {
            self.vaddr = self.vaddr.wrapping_add((count * stride) as u32);
        } else {
            self.iaddr = self.iaddr.wrapping_add((count * idx_fmt as usize) as u32);
        }
        let textured = self.tex_enable && tex_size > 0 && self.tex_addr != 0;
        // A previously loaded Sword & Shield can survive a weapon swap.
        // Consume its indices normally, but omit only the local weapon PMO.
        let cb_actor = if !through && self.buffered_rendering && self.charge_blade_visual.is_some()
            && matches!(prim_type, 3..=5) && !self.skip_render {
            crate::weapon::hunter(mem)
        } else { None };
        if let Some(actor) = cb_actor {
            if crate::charge_blade_visual::equipment_group(
                mem, actor, 7, vertex_base, self.vtype, stride as u32,
            ).is_some() {
                return;
            }
        }
        // Consume the vertex stream before suppressing mobile shortcut ribbons.
        if (self.touch_menu || self.track_interaction) && through && textured && !self.clear_mode
            && (self.tex_width, self.tex_height) == (256, 256)
        {
            let clut4_atlas = self.tex_format == 4;
            let mut suppress = false;
            if prim_type == 4 && count == 4 {
                let a = vertex_address(mem, 0);
                let b = vertex_address(mem, 3);
                let (x, y, z0) = read_pos_3d(mem, a + pos_off as u32, pos_fmt, true);
                let (right, bottom, z1) = read_pos_3d(mem, b + pos_off as u32, pos_fmt, true);
                let (x0, x1) = (x.min(right), x.max(right));
                let (y0, y1) = (y.min(bottom), y.max(bottom));
                let (w, h) = (x1 - x0, y1 - y0);
                // Floating interaction prompt diamond (NPC, Item Box, carving, gathering, mining, fishing).
                if self.vtype == 0x80011e && z0 == 0.0 && z1 == 0.0
                    && (20.0..=44.0).contains(&w) && (20.0..=44.0).contains(&h)
                    && x0 >= 185.0 && x1 <= 295.0 && y0 >= 85.0 && y1 <= 190.0
                {
                    if mem.read_slice(0x0a05_e620, 15) == Some(b"lobby_task.ovl\0")
                        && crate::mouse_camera::gameplay(mem)
                    {
                        self.menu_cues.lobby_circle = true;
                    } else if Self::in_quest_gameplay(mem) {
                        self.menu_cues.quest_interact = true;
                    }
                }
                if clut4_atlas {
                    let in_shortcut_zone = (y0 >= 255. && x0 >= 312.) || (y0 <= 24. && x0 <= 144.);
                    let in_center_zone = x0 >= 16. && x1 <= 464. && y0 >= 24. && y1 <= 252.;
                    if in_shortcut_zone || (!self.menu_cues.hot_spring && in_center_zone) {
                        let (u, v) = read_uv(mem, a + tex_off as u32, tex_fmt);
                        let (u1, v1) = read_uv(mem, b + tex_off as u32, tex_fmt);
                        suppress = self.menu_cues.touch_shortcut(mem, prim_type, [x, y, right, bottom], [u, v, u1, v1]);
                    }
                }
            } else if prim_type == 6 && count >= 2 && clut4_atlas {
                let mut idx = 0usize;
                while idx + 1 < count {
                    let a = vertex_address(mem, idx);
                    let b = vertex_address(mem, idx + 1);
                    let (x, y, _) = read_pos_3d(mem, a + pos_off as u32, pos_fmt, true);
                    let (right, bottom, _) = read_pos_3d(mem, b + pos_off as u32, pos_fmt, true);
                    let (x0, x1) = (x.min(right), x.max(right));
                    let (y0, y1) = (y.min(bottom), y.max(bottom));
                    let in_shortcut_zone = (y0 >= 255. && x0 >= 312.) || (y0 <= 24. && x0 <= 144.);
                    let in_center_zone = x0 >= 16. && x1 <= 464. && y0 >= 24. && y1 <= 252.;
                    if in_shortcut_zone || (!self.menu_cues.hot_spring && in_center_zone) {
                        let (u, v) = read_uv(mem, a + tex_off as u32, tex_fmt);
                        let (u1, v1) = read_uv(mem, b + tex_off as u32, tex_fmt);
                        suppress |= self.menu_cues.touch_shortcut(mem, prim_type, [x, y, right, bottom], [u, v, u1, v1]);
                    }
                    idx += 2;
                }
                suppress &= count == 2;
            }
            if self.menu_cues.hot_spring {
                self.lobby_cues.hot_spring = true;
            }
            if self.menu_cues.save_data {
                self.lobby_cues.save_data = true;
            }
            if self.menu_cues.spring_action.is_some() {
                self.lobby_cues.spring_action = self.menu_cues.spring_action;
            }
            if self.menu_cues.lobby_square {
                self.lobby_cues.lobby_square = true;
            }
            if self.menu_cues.lobby_door {
                self.lobby_cues.lobby_door = true;
            }
            if self.menu_cues.lobby_circle {
                self.lobby_cues.lobby_circle = true;
            }
            if self.menu_cues.quest_interact {
                self.lobby_cues.quest_interact = true;
            }
            if self.touch_menu && suppress {
                return;
            }
        }
        if textured && through && prim_type == 6 && count >= 2 {
            if let Some(cues) = &mut self.confirmation_cues {
                let mut idx = 0usize;
                while idx + 1 < count {
                    let v0 = vertex_address(mem, idx);
                    let v1 = vertex_address(mem, idx + 1);
                    let (x0, y0, _) =
                        read_pos_3d(mem, v0.wrapping_add(pos_off as u32), pos_fmt, true);
                    let (x1, y1, _) =
                        read_pos_3d(mem, v1.wrapping_add(pos_off as u32), pos_fmt, true);
                    if x1 - x0 == 6.0 && y1 - y0 == 13.0 {
                        let (u0, v_0) = read_uv(mem, v0.wrapping_add(tex_off as u32), tex_fmt);
                        let (u1, v_1) = read_uv(mem, v1.wrapping_add(tex_off as u32), tex_fmt);
                        if u1 - u0 == 14.0 && v_1 - v_0 == 17.0 {
                            let color = if col_size > 0 {
                                read_color(mem, v1.wrapping_add(col_off as u32), col_fmt)
                            } else {
                                0xFFFF_FFFF
                            };
                            cues.observe(x0, y0, u0, v_0, color);
                        }
                    }
                    idx += 2;
                }
            }
        }
        if self.skip_render {
            return;
        }
        if through && prim_type == 6 && count >= 2 {
            let scale = self.resolution_scale as i32;
            let surface_key = (self.fb_ptr & 0x1fff_ffff, self.fb_width, self.pixel_format);
            let z_key = (self.zbuf_ptr & 0x1fff_ffff, self.zbuf_width);
            let textured = self.tex_enable && tex_size > 0 && self.tex_addr != 0;
            let keyboard_atlas = textured && !self.clear_mode && self.uses_keyboard_atlas(mem);
            if self.buffered_rendering && self.vulkan.is_some() && !font_trace_enabled() {
                if self.clear_mode {
                    let sx1 = self.scissor_x1.clamp(0, 479);
                    let sy1 = self.scissor_y1.clamp(0, 271);
                    let sx2 = (self.scissor_x2 + 1).clamp(0, 480);
                    let sy2 = (self.scissor_y2 + 1).clamp(0, 272);
                    let write_color = (self.clear_flags & 1) != 0;
                    let write_depth = (self.clear_flags & 4) != 0;
                    let mut idx = 0usize;
                    while idx + 1 < count {
                        let v0 = vertex_address(mem, idx);
                        let v1 = vertex_address(mem, idx + 1);
                        let (x0, y0, _) =
                            read_pos_3d(mem, v0.wrapping_add(pos_off as u32), pos_fmt, true);
                        let (x1, y1, z1) =
                            read_pos_3d(mem, v1.wrapping_add(pos_off as u32), pos_fmt, true);
                        let color = if col_size > 0 {
                            read_color(mem, v1.wrapping_add(col_off as u32), col_fmt)
                        } else {
                            0xFFFF_FFFF
                        };
                        let min_x = (x0.min(x1) as i32).clamp(0, 480);
                        let max_x = (x0.max(x1) as i32).clamp(0, 480);
                        let min_y = (y0.min(y1) as i32).clamp(0, 272);
                        let max_y = (y0.max(y1) as i32).clamp(0, 272);
                        let cx0 = min_x.max(sx1);
                        let cx1 = max_x.min(sx2);
                        let cy0 = min_y.max(sy1);
                        let cy1 = max_y.min(sy2);
                        if cx0 < cx1 && cy0 < cy1 {
                            let clear_z = z1.round().clamp(0.0, 65535.0) as u16;
                            if write_color {
                                self.pixels_written += ((cx1 - cx0) * (cy1 - cy0)) as u64;
                            }
                            if write_color || write_depth {
                                if self.queued_tris.is_empty()
                                    && cx0 == 0
                                    && cy0 == 0
                                    && cx1 == 480
                                    && cy1 == 272
                                {
                                    let gpu = self.vulkan.as_mut().unwrap();
                                    if write_color {
                                        gpu.set_color_clear(
                                            surface_key,
                                            self.resolution_scale as usize,
                                            color,
                                        );
                                    }
                                    if write_depth {
                                        gpu.set_depth_clear(
                                            z_key,
                                            self.resolution_scale as usize,
                                            clear_z,
                                        );
                                    }
                                } else {
                                    self.queued_target = Some((surface_key, z_key));
                                    let state = Draw3DState {
                                        world: false,
                                        use_tex: false,
                                        upscaled_idx: None,
                                        color_write: write_color,
                                        z_en: true,
                                        z_func: 1,
                                        z_write: write_depth,
                                        a_test: false,
                                        a_test_func: 1,
                                        a_test_ref: 0,
                                        a_test_mask: 0xff,
                                        a_blend: false,
                                        blend_mode: 0,
                                        blend_sfix: 0,
                                        blend_dfix: 0,
                                        tex_func: 0,
                                        tex_filter: 0,
                                        clamp_u: false,
                                        clamp_v: false,
                                        min_zi: 0,
                                        max_zi: 65535,
                                        scissor: [
                                            cx0 as u32,
                                            cy0 as u32,
                                            (cx1 - cx0) as u32,
                                            (cy1 - cy0) as u32,
                                        ],
                                    };
                                    self.push_queued_quad(
                                        state,
                                        [cx0 as f32, cy0 as f32, cx1 as f32, cy1 as f32],
                                        [0.0; 4],
                                        clear_z as f32,
                                        color,
                                        None,
                                    );
                                }
                            }
                        }
                        idx += 2;
                    }
                    return;
                }
                let upscaled_idx = if textured {
                    self.prepare_texture(mem, self.resolution_scale)
                } else {
                    None
                };
                let state = Draw3DState {
                    world: false,
                    use_tex: textured,
                    upscaled_idx,
                    color_write: true,
                    z_en: false,
                    z_func: 1,
                    z_write: false,
                    a_test: self.alpha_test_enable,
                    a_test_func: self.alpha_test_func,
                    a_test_ref: self.alpha_test_ref,
                    a_test_mask: self.alpha_test_mask,
                    a_blend: self.alpha_blend_enable,
                    blend_mode: self.blend_mode,
                    blend_sfix: self.blend_sfix,
                    blend_dfix: self.blend_dfix,
                    tex_func: self.tex_func,
                    tex_filter: 0,
                    clamp_u: self.tex_clamp_u,
                    clamp_v: self.tex_clamp_v,
                    min_zi: self.min_z as i32,
                    max_zi: self.max_z as i32,
                    scissor: self.scissor_rect(),
                };
                if (!textured || upscaled_idx.is_some())
                    && vulkan_raster::VulkanRaster::supports_state(&state)
                {
                    let sx1 = self.scissor_x1.clamp(0, 479);
                    let sy1 = self.scissor_y1.clamp(0, 271);
                    let sx2 = (self.scissor_x2 + 1).clamp(0, 480);
                    let sy2 = (self.scissor_y2 + 1).clamp(0, 272);
                    self.queued_target = Some((surface_key, z_key));
                    let mut idx = 0usize;
                    while idx + 1 < count {
                        let v0 = vertex_address(mem, idx);
                        let v1 = vertex_address(mem, idx + 1);
                        let (x0, y0, _) =
                            read_pos_3d(mem, v0.wrapping_add(pos_off as u32), pos_fmt, true);
                        let (x1, y1, _) =
                            read_pos_3d(mem, v1.wrapping_add(pos_off as u32), pos_fmt, true);
                        let (u0, v_0) = if tex_size > 0 {
                            read_uv(mem, v0.wrapping_add(tex_off as u32), tex_fmt)
                        } else {
                            (0.0, 0.0)
                        };
                        let (u1, v_1) = if tex_size > 0 {
                            read_uv(mem, v1.wrapping_add(tex_off as u32), tex_fmt)
                        } else {
                            (0.0, 0.0)
                        };
                        let color = if col_size > 0 {
                            read_color(mem, v1.wrapping_add(col_off as u32), col_fmt)
                        } else {
                            0xFFFF_FFFF
                        };
                        let [y0, y1] = if keyboard_atlas {
                            keyboard_prompts::align_prompt_sprite(
                                x0,
                                [y0, y1],
                                [u0, v_0, u1, v_1],
                                scale == 1,
                            )
                        } else {
                            [y0, y1]
                        };
                        let (min_x, max_x, lu0, lu1) = if x0 <= x1 {
                            ((x0 as i32).clamp(0, 480), (x1 as i32).clamp(0, 480), u0, u1)
                        } else {
                            ((x1 as i32).clamp(0, 480), (x0 as i32).clamp(0, 480), u1, u0)
                        };
                        let (min_y, max_y, lv0, lv1) = if y0 <= y1 {
                            (
                                (y0 as i32).clamp(0, 272),
                                (y1 as i32).clamp(0, 272),
                                v_0,
                                v_1,
                            )
                        } else {
                            (
                                (y1 as i32).clamp(0, 272),
                                (y0 as i32).clamp(0, 272),
                                v_1,
                                v_0,
                            )
                        };
                        let cx0 = min_x.max(sx1);
                        let cx1 = max_x.min(sx2);
                        let cy0 = min_y.max(sy1);
                        let cy1 = max_y.min(sy2);
                        if cx0 < cx1 && cy0 < cy1 {
                            self.pixels_written += ((cx1 - cx0) * (cy1 - cy0)) as u64;
                            if textured && x0 == 4. {
                                self.observe_weapon_icon(mem, [x0, y0, x1, y1], [u0, v_0, u1, v_1]);
                            }
                            let rect = self.hud_sprite_rect(
                                [min_x as f32, min_y as f32, max_x as f32, max_y as f32],
                                textured,
                            );
                            self.push_queued_quad(
                                state,
                                rect,
                                [lu0, lv0, lu1, lv1],
                                0.0,
                                color,
                                textured
                                    .then(|| {
                                        screen_motion_key(
                                            self.tex_addr,
                                            rect,
                                            [lu0, lv0, lu1, lv1],
                                        )
                                    })
                                    .filter(|_| {
                                        self.vulkan.as_ref().is_some_and(|gpu| gpu.capturing())
                                    }),
                            );
                        }
                        idx += 2;
                    }
                    return;
                }
            }
            self.flush_queued_3d();
            let mut scaled_surface = if self.buffered_rendering {
                let mut surface = self
                    .scaled_surfaces
                    .remove(&surface_key)
                    .expect("scaled surface was prepared");
                if let Some(gpu) = self.vulkan.as_mut() {
                    gpu.readback_color(surface_key, &mut surface.pixels, false);
                }
                if self.clear_mode && (self.clear_flags & 4) != 0 && self.vulkan.is_some() {
                    let len = (480 * self.resolution_scale as usize)
                        * (272 * self.resolution_scale as usize);
                    let depth = self
                        .scaled_depths
                        .entry(z_key)
                        .or_insert_with(|| vec![0xFFFF; len]);
                    self.vulkan
                        .as_mut()
                        .unwrap()
                        .readback_depth(z_key, depth, false);
                }
                Some(surface)
            } else {
                None
            };
            let prompt_texture = if !self.buffered_rendering && keyboard_atlas {
                self.prepare_texture(mem, 1)
            } else {
                None
            };
            let mut idx = 0usize;
            while idx + 1 < count {
                let v0 = vertex_address(mem, idx);
                let v1 = vertex_address(mem, idx + 1);
                let (x0, y0, _) = read_pos_3d(mem, v0.wrapping_add(pos_off as u32), pos_fmt, true);
                let (x1, y1, z1) = read_pos_3d(mem, v1.wrapping_add(pos_off as u32), pos_fmt, true);
                if font_trace_enabled()
                    && (20.0..210.0).contains(&y0)
                    && (20.0..110.0).contains(&x0)
                {
                    use std::io::Write;
                    if let Ok(mut log) = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(std::env::temp_dir().join("mhp3rd-font-vertices.log"))
                    {
                        let _ = writeln!(log, "count={count} idx={idx} xy={x0},{y0}:{x1},{y1} vtype={:08x} addr={vertex_base:08x} stride={stride} tex={:08x}", self.vtype, self.tex_addr);
                        if x0 == 74.0 && y0 == 59.0 {
                            for offset in [32u32, 64, 96] {
                                let prev = vertex_base.wrapping_sub(offset);
                                let (x, y, _) = read_pos_3d(
                                    mem,
                                    prev.wrapping_add(pos_off as u32),
                                    pos_fmt,
                                    true,
                                );
                                let _ = writeln!(log, "previous -{offset} pos={x},{y} words={:08x},{:08x},{:08x},{:08x}", mem.read_u32(prev), mem.read_u32(prev+4), mem.read_u32(prev+8), mem.read_u32(prev+12));
                            }
                        }
                    }
                }
                let (u0, v_0) = if tex_size > 0 {
                    read_uv(mem, v0.wrapping_add(tex_off as u32), tex_fmt)
                } else {
                    (0.0, 0.0)
                };
                let (u1, v_1) = if tex_size > 0 {
                    read_uv(mem, v1.wrapping_add(tex_off as u32), tex_fmt)
                } else {
                    (0.0, 0.0)
                };
                let color = if col_size > 0 {
                    read_color(mem, v1.wrapping_add(col_off as u32), col_fmt)
                } else {
                    0xFFFF_FFFF
                };

                if font_trace_enabled()
                    && (x1 - x0).abs() <= 40.0
                    && (y1 - y0).abs() <= 40.0
                    && (0.0..300.0).contains(&x0)
                    && (20.0..250.0).contains(&y0)
                {
                    use std::io::Write;
                    if let Ok(mut log) = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(std::env::temp_dir().join("mhp3rd-font-trace.log"))
                    {
                        let _ = writeln!(log, "sprite xy={x0},{y0}:{x1},{y1} uv={u0},{v_0}:{u1},{v_1} tex={:08x} fmt={} stride={} clut={:08x} func={:x} color={color:08x} blend={:x} alpha={} test={}:{}:{} scissor={},{},{},{}", self.tex_addr, self.tex_format, self.tex_buf_width, self.clut_addr, self.tex_func, self.blend_mode, self.alpha_blend_enable, self.alpha_test_enable, self.alpha_test_func, self.alpha_test_ref, self.scissor_x1, self.scissor_y1, self.scissor_x2, self.scissor_y2);
                    }
                }

                let aligned_y = if keyboard_atlas {
                    keyboard_prompts::align_prompt_sprite(
                        x0,
                        [y0, y1],
                        [u0, v_0, u1, v_1],
                        scale == 1,
                    )
                } else {
                    [y0, y1]
                };
                if textured && x0 == 4. {
                    self.observe_weapon_icon(mem, [x0, y0, x1, y1], [u0, v_0, u1, v_1]);
                }
                let prompt_moved = aligned_y != [y0, y1];
                let [x0, y0, x1, y1] =
                    self.hud_sprite_rect([x0, aligned_y[0], x1, aligned_y[1]], textured);
                let (min_x, max_x, lu0, lu1) = if x0 <= x1 {
                    ((x0 as i32).clamp(0, 480), (x1 as i32).clamp(0, 480), u0, u1)
                } else {
                    ((x1 as i32).clamp(0, 480), (x0 as i32).clamp(0, 480), u1, u0)
                };
                let (min_y, max_y, lv0, lv1) = if y0 <= y1 {
                    (
                        (y0 as i32).clamp(0, 272),
                        (y1 as i32).clamp(0, 272),
                        v_0,
                        v_1,
                    )
                } else {
                    (
                        (y1 as i32).clamp(0, 272),
                        (y0 as i32).clamp(0, 272),
                        v_1,
                        v_0,
                    )
                };
                let sx1 = self.scissor_x1.clamp(0, 479);
                let sy1 = self.scissor_y1.clamp(0, 271);
                let sx2 = (self.scissor_x2 + 1).clamp(0, 480);
                let sy2 = (self.scissor_y2 + 1).clamp(0, 272);
                let cx0 = min_x.max(sx1);
                let cx1 = max_x.min(sx2);
                let cy0 = min_y.max(sy1);
                let cy1 = max_y.min(sy2);

                if self.clear_mode && cx0 < cx1 && cy0 < cy1 {
                    let clear_z = z1.round().clamp(0.0, 65535.0) as u16;
                    if (self.clear_flags & 1) != 0 {
                        if !self.buffered_rendering {
                            let packed = pack_fb_pixel(self.pixel_format, color);
                            let bytes = packed.to_le_bytes();
                            let bpp = if self.pixel_format >= 3 { 4 } else { 2 };
                            for y in cy0..cy1 {
                                let pixel = (y as u32)
                                    .wrapping_mul(self.fb_width)
                                    .wrapping_add(cx0 as u32);
                                let addr = self.fb_ptr.wrapping_add(pixel.wrapping_mul(bpp as u32));
                                if !mem.fill_graphics_row(addr, (cx1 - cx0) as usize, &bytes[..bpp])
                                {
                                    for x in cx0..cx1 {
                                        write_fb_pixel(
                                            mem,
                                            self.fb_ptr,
                                            self.fb_width,
                                            self.pixel_format,
                                            x as u32,
                                            y as u32,
                                            color,
                                        );
                                    }
                                }
                            }
                        }
                        self.pixels_written += ((cx1 - cx0) * (cy1 - cy0)) as u64;
                        if let Some(surface) = scaled_surface.as_mut() {
                            let width = 480 * scale as usize;
                            for y in cy0 * scale..cy1 * scale {
                                let start = y as usize * width + (cx0 * scale) as usize;
                                let end = y as usize * width + (cx1 * scale) as usize;
                                surface.pixels[start..end].fill(color);
                            }
                        }
                    }
                    if (self.clear_flags & 4) != 0 {
                        if !self.buffered_rendering && self.zbuf_ptr != 0 {
                            let z_bytes = clear_z.to_le_bytes();
                            for y in cy0..cy1 {
                                let addr =
                                    z_addr(self.zbuf_ptr, self.zbuf_width, cx0 as u32, y as u32);
                                if !mem.fill_graphics_row(addr, (cx1 - cx0) as usize, &z_bytes) {
                                    for x in cx0..cx1 {
                                        mem.write_u16(
                                            z_addr(
                                                self.zbuf_ptr,
                                                self.zbuf_width,
                                                x as u32,
                                                y as u32,
                                            ),
                                            clear_z,
                                        );
                                    }
                                }
                            }
                        }
                        if self.buffered_rendering {
                            let scale = self.resolution_scale as usize;
                            let width = 480 * scale;
                            let depth = self.scaled_depth_mut();
                            for y in (cy0 as usize * scale)..(cy1 as usize * scale) {
                                let start = y * width + cx0 as usize * scale;
                                let end = y * width + cx1 as usize * scale;
                                depth[start..end].fill(clear_z);
                            }
                        }
                    }
                    idx += 2;
                    continue;
                }
                let tex_in_vram = {
                    let paddr = self.tex_addr & 0x1fff_ffff;
                    paddr >= VRAM_BASE && paddr < VRAM_BASE + crate::memory::VRAM_SIZE as u32
                };
                if self.vulkan.is_some() && textured && tex_in_vram && Self::in_result_overlay(mem) {
                    if let Some(surface) = scaled_surface.as_mut().filter(|_| cx0 < cx1 && cy0 < cy1) {
                        let width = 480 * scale as usize;
                        for y in cy0 * scale..cy1 * scale {
                            let start = y as usize * width + (cx0 * scale) as usize;
                            let end = y as usize * width + (cx1 * scale) as usize;
                            surface.pixels[start..end].fill(0xFF00_0000);
                        }
                    }
                    idx += 2;
                    continue;
                }
                let w = (max_x - min_x).max(1) as f32;
                let height = if prompt_moved {
                    (y1 as i32 - y0 as i32).abs()
                } else {
                    max_y - min_y
                };
                let h = height.max(1) as f32;

                let opaque_blend =
                    self.alpha_blend_enable && self.blend_mode == 0x32 && color >> 24 == 255;
                let solid_fill = !textured
                    && (!self.alpha_blend_enable || opaque_blend)
                    && alpha_test_pass(
                        color,
                        self.alpha_test_enable,
                        self.alpha_test_func,
                        self.alpha_test_ref,
                        self.alpha_test_mask,
                    );
                if !self.buffered_rendering {
                    if solid_fill && cx0 < cx1 && cy0 < cy1 {
                        let fill_color = if opaque_blend {
                            color | 0xff00_0000
                        } else {
                            color
                        };
                        let r = fill_color & 255;
                        let g = (fill_color >> 8) & 255;
                        let b = (fill_color >> 16) & 255;
                        let a = (fill_color >> 24) & 255;
                        let packed = match self.pixel_format {
                            0 => ((b >> 3) << 11) | ((g >> 2) << 5) | (r >> 3),
                            1 => {
                                (if a >= 128 { 0x8000 } else { 0 })
                                    | ((b >> 3) << 10)
                                    | ((g >> 3) << 5)
                                    | (r >> 3)
                            }
                            2 => ((a >> 4) << 12) | ((b >> 4) << 8) | ((g >> 4) << 4) | (r >> 4),
                            _ => fill_color,
                        };
                        let bytes = packed.to_le_bytes();
                        let bpp = if self.pixel_format >= 3 { 4 } else { 2 };
                        for y in cy0..cy1 {
                            let pixel = (y as u32)
                                .wrapping_mul(self.fb_width)
                                .wrapping_add(cx0 as u32);
                            let addr = self.fb_ptr.wrapping_add(pixel.wrapping_mul(bpp as u32));
                            if !mem.fill_graphics_row(addr, (cx1 - cx0) as usize, &bytes[..bpp]) {
                                for x in cx0..cx1 {
                                    write_fb_pixel(
                                        mem,
                                        self.fb_ptr,
                                        self.fb_width,
                                        self.pixel_format,
                                        x as u32,
                                        y as u32,
                                        fill_color,
                                    );
                                }
                            }
                        }
                        self.pixels_written += ((cx1 - cx0) * (cy1 - cy0)) as u64;
                    } else {
                        for y in cy0..cy1 {
                            let ty = (y - min_y) as f32 / h;
                            let tv = (lv0 + (lv1 - lv0) * ty).max(0.0) as u32;
                            for x in cx0..cx1 {
                                let px_col = if textured {
                                    let tx = (x - min_x) as f32 / w;
                                    let tu = (lu0 + (lu1 - lu0) * tx).max(0.0) as u32;
                                    let texel = self.sample_prepared_or_native(
                                        mem,
                                        prompt_texture,
                                        tu as i32,
                                        tv as i32,
                                    );
                                    apply_tex_func(texel, color, self.tex_func)
                                } else {
                                    color
                                };
                                if !alpha_test_pass(
                                    px_col,
                                    self.alpha_test_enable,
                                    self.alpha_test_func,
                                    self.alpha_test_ref,
                                    self.alpha_test_mask,
                                ) {
                                    continue;
                                }
                                let final_col = if self.alpha_blend_enable {
                                    let dst = read_fb_pixel(
                                        mem,
                                        self.fb_ptr,
                                        self.fb_width,
                                        self.pixel_format,
                                        x as u32,
                                        y as u32,
                                    );
                                    blend_ge(
                                        px_col,
                                        dst,
                                        self.blend_mode,
                                        self.blend_sfix,
                                        self.blend_dfix,
                                    )
                                } else {
                                    px_col
                                };
                                write_fb_pixel(
                                    mem,
                                    self.fb_ptr,
                                    self.fb_width,
                                    self.pixel_format,
                                    x as u32,
                                    y as u32,
                                    final_col,
                                );
                                self.pixels_written += 1;
                            }
                        }
                    }
                } else if cx0 < cx1 && cy0 < cy1 {
                    self.pixels_written += ((cx1 - cx0) * (cy1 - cy0)) as u64;
                }
                if let Some(surface) = scaled_surface.as_mut().filter(|_| cx0 < cx1 && cy0 < cy1) {
                    let width = 480 * scale as usize;

                    let solid_alpha_blend = !textured
                        && self.alpha_blend_enable
                        && self.blend_mode == 0x32
                        && (color >> 24) < 255
                        && alpha_test_pass(
                            color,
                            self.alpha_test_enable,
                            self.alpha_test_func,
                            self.alpha_test_ref,
                            self.alpha_test_mask,
                        );
                    if solid_fill {
                        let fill_color = if opaque_blend {
                            color | 0xff00_0000
                        } else {
                            color
                        };
                        for y in cy0 * scale..cy1 * scale {
                            let start = y as usize * width + (cx0 * scale) as usize;
                            let end = y as usize * width + (cx1 * scale) as usize;
                            surface.pixels[start..end].fill(fill_color);
                        }
                    } else if solid_alpha_blend {
                        let src_a = (color >> 24) & 0xff;
                        if src_a > 0 {
                            let inv_a = 255 - src_a;
                            let src_rb = (color & 0x00ff_00ff) * src_a;
                            let src_g = ((color >> 8) & 0xff) * src_a;
                            let start_x = (cx0 * scale) as usize;
                            let end_x = (cx1 * scale) as usize;
                            for y in cy0 * scale..cy1 * scale {
                                let row_start = y as usize * width + start_x;
                                let row_end = y as usize * width + end_x;
                                for dst in &mut surface.pixels[row_start..row_end] {
                                    let d = *dst;
                                    let rb = ((src_rb + (d & 0x00ff_00ff) * inv_a + 0x0080_0080)
                                        >> 8)
                                        & 0x00ff_00ff;
                                    let g = ((src_g + ((d >> 8) & 0xff) * inv_a + 128) >> 8) & 0xff;
                                    *dst = 0xff00_0000 | rb | (g << 8);
                                }
                            }
                        }
                    } else {
                        let start_x = cx0 * scale;
                        let end_x = cx1 * scale;
                        let row_width = (end_x - start_x) as usize;
                        let rows = ((cy1 - cy0) * scale) as usize;
                        let cacheable = textured
                            && row_width * rows >= 4_096
                            && (!self.alpha_blend_enable || self.blend_mode == 0x32);
                        let texture_bytes =
                            cacheable.then(|| self.sprite_texture_bytes(mem)).flatten();
                        let alpha_test_key = if self.alpha_test_enable {
                            [
                                1,
                                self.alpha_test_func,
                                self.alpha_test_ref,
                                self.alpha_test_mask,
                            ]
                        } else {
                            [0, 0, 0, 0]
                        };
                        let sprite_key = SpriteKey {
                            texture: [
                                self.tex_addr,
                                self.tex_buf_width,
                                self.tex_format,
                                self.tex_width,
                                self.tex_height,
                            ],
                            sampling: [
                                self.tex_swizzle as u32,
                                self.tex_clamp_u as u32,
                                self.tex_clamp_v as u32,
                                self.tex_func,
                                self.clut_shift,
                                self.clut_mask,
                                self.clut_start,
                            ],
                            alpha_test: alpha_test_key,
                            uv: [lu0, lv0, lu1, lv1].map(f32::to_bits),
                            bounds: [min_x, min_y, max_x, max_y, cx0, cy0, cx1, cy1],
                            color,
                            scale: scale as u32,
                        };
                        let first = (cy0 * scale) as usize * width + start_x as usize;
                        let track_pages = mem.tracks_guest_writes();
                        let sprite_page_start = (self.tex_addr & 0x1fff_ffff) & !4095;
                        let sprite_page_count = texture_bytes.map_or(0, |b| {
                            let s = self.tex_addr & 0x1fff_ffff;
                            let e = (s + b.len().saturating_sub(1) as u32) & !4095;
                            ((e - sprite_page_start) / 4096) as usize + 1
                        });
                        if let Some(bytes) = texture_bytes {
                            if let Some(entry) = self.opaque_sprites.iter().find(|entry| {
                                entry.key == sprite_key
                                    && (self.tex_format < 4
                                        || self.tex_format >= 8
                                        || entry.palette == self.clut)
                                    && if track_pages
                                        && entry.page_start == sprite_page_start
                                        && entry.page_versions.len() == sprite_page_count
                                    {
                                        entry.page_versions.iter().enumerate().all(|(i, &v)| {
                                            v == mem.page_generation(
                                                sprite_page_start + (i as u32) * 4096,
                                            )
                                        })
                                    } else {
                                        entry.texture_bytes == bytes
                                    }
                            }) {
                                if entry.all_opaque
                                    || (!self.alpha_blend_enable && entry.covered.is_empty())
                                {
                                    for (dst, src) in surface.pixels[first..]
                                        .chunks_mut(width)
                                        .zip(entry.pixels.chunks_exact(row_width))
                                    {
                                        dst[..row_width].copy_from_slice(src);
                                    }
                                } else if entry.covered.is_empty() {
                                    for (dst_row, src_row) in surface.pixels[first..]
                                        .chunks_mut(width)
                                        .zip(entry.pixels.chunks_exact(row_width))
                                    {
                                        for (dst, &src) in
                                            dst_row[..row_width].iter_mut().zip(src_row.iter())
                                        {
                                            let sa = src >> 24;
                                            if sa == 255 {
                                                *dst = src;
                                            } else if sa == 0 {
                                                *dst |= 0xff00_0000;
                                            } else {
                                                let inv_a = 255 - sa;
                                                let rb = (((src & 0x00ff_00ff) * sa
                                                    + (*dst & 0x00ff_00ff) * inv_a
                                                    + 0x0080_0080)
                                                    >> 8)
                                                    & 0x00ff_00ff;
                                                let g = ((((src >> 8) & 0xff) * sa
                                                    + ((*dst >> 8) & 0xff) * inv_a
                                                    + 128)
                                                    >> 8)
                                                    & 0xff;
                                                *dst = 0xff00_0000 | rb | (g << 8);
                                            }
                                        }
                                    }
                                } else {
                                    for ((dst_row, src_row), cov_row) in surface.pixels[first..]
                                        .chunks_mut(width)
                                        .zip(entry.pixels.chunks_exact(row_width))
                                        .zip(entry.covered.chunks_exact(row_width))
                                    {
                                        for ((dst, &src), &cov) in dst_row[..row_width]
                                            .iter_mut()
                                            .zip(src_row.iter())
                                            .zip(cov_row.iter())
                                        {
                                            if cov != 0 {
                                                *dst = if !self.alpha_blend_enable {
                                                    src
                                                } else {
                                                    let sa = src >> 24;
                                                    if sa == 255 {
                                                        src
                                                    } else if sa == 0 {
                                                        *dst | 0xff00_0000
                                                    } else {
                                                        let inv_a = 255 - sa;
                                                        let rb = (((src & 0x00ff_00ff) * sa
                                                            + (*dst & 0x00ff_00ff) * inv_a
                                                            + 0x0080_0080)
                                                            >> 8)
                                                            & 0x00ff_00ff;
                                                        let g = ((((src >> 8) & 0xff) * sa
                                                            + ((*dst >> 8) & 0xff) * inv_a
                                                            + 128)
                                                            >> 8)
                                                            & 0xff;
                                                        0xff00_0000 | rb | (g << 8)
                                                    }
                                                };
                                            }
                                        }
                                    }
                                }
                                idx += 2;
                                continue;
                            }
                        }
                        let upscaled_idx = if textured {
                            self.prepare_texture(mem, self.resolution_scale)
                        } else {
                            None
                        };
                        let (u_scale, v_scale) = upscaled_idx
                            .map(|u_i| {
                                let t = &self.upscaled_textures[u_i];
                                (t.uv_scale[0] * t.width as f32, t.uv_scale[1] * t.height as f32)
                            })
                            .unwrap_or((1.0, 1.0));
                        let mut all_opaque = texture_bytes.is_some();
                        let mut all_covered = texture_bytes.is_some();
                        let mut cached_pixels = if texture_bytes.is_some() {
                            Vec::with_capacity(row_width * rows)
                        } else {
                            Vec::new()
                        };
                        let mut cached_cov = Vec::new();
                        let mut scratch_row = std::mem::take(&mut self.scratch_row);
                        let mut scratch_cov = std::mem::take(&mut self.scratch_cov);
                        scratch_row.resize(row_width, 0);
                        scratch_cov.resize(row_width, false);
                        let source_row = &mut scratch_row[..row_width];
                        let coverage = &mut scratch_cov[..row_width];
                        let du_dx = (lu1 - lu0) / (w * scale as f32);
                        let u_start = lu0
                            + (lu1 - lu0) * ((start_x as f32 + 0.5) / scale as f32 - min_x as f32)
                                / w;
                        let mut copy_row = false;
                        let mut cached_v = None;
                        for y in cy0 * scale..cy1 * scale {
                            let ty = ((y as f32 + 0.5) / scale as f32 - min_y as f32) / h;
                            let fv = (lv0 + (lv1 - lv0) * ty).max(0.0);
                            let tv = (fv * v_scale) as u32;
                            if cached_v != Some(tv) {
                                copy_row = true;
                                let mut previous_texel = None;
                                let mut fu = u_start;
                                for (offset, slot) in source_row.iter_mut().enumerate() {
                                    let src = if textured {
                                        let tu = (fu.max(0.0) * u_scale) as u32;
                                        fu += du_dx;
                                        match previous_texel {
                                            Some((u, value)) if u == tu => value,
                                            _ => {
                                                let texel = if let Some(u_idx) = upscaled_idx {
                                                    sample_upscaled_coords(
                                                        &self.upscaled_textures[u_idx],
                                                        tu as i32,
                                                        tv as i32,
                                                        self.tex_clamp_u,
                                                        self.tex_clamp_v,
                                                    )
                                                } else {
                                                    self.sample_texel_uv(mem, tu as i32, tv as i32)
                                                };
                                                let value =
                                                    apply_tex_func(texel, color, self.tex_func);
                                                previous_texel = Some((tu, value));
                                                value
                                            }
                                        }
                                    } else {
                                        color
                                    };
                                    *slot = src;
                                    let cov = alpha_test_pass(
                                        src,
                                        self.alpha_test_enable,
                                        self.alpha_test_func,
                                        self.alpha_test_ref,
                                        self.alpha_test_mask,
                                    );
                                    coverage[offset] = cov;
                                    all_covered &= cov;
                                    all_opaque &= cov && src >> 24 == 255;
                                    copy_row &= cov
                                        && (!self.alpha_blend_enable
                                            || (self.blend_mode == 0x32 && src >> 24 == 255));
                                }
                                cached_v = Some(tv);
                            }
                            if texture_bytes.is_some() {
                                cached_pixels.extend_from_slice(source_row);
                                if !all_covered {
                                    cached_cov.resize(cached_pixels.len() - row_width, 1);
                                    cached_cov.extend(coverage.iter().map(|&c| c as u8));
                                }
                            }
                            let row_start = y as usize * width + start_x as usize;
                            let dst_row = &mut surface.pixels[row_start..row_start + row_width];
                            if copy_row {
                                dst_row.copy_from_slice(&source_row);
                                continue;
                            }
                            for ((dst, &src), &covered) in dst_row
                                .iter_mut()
                                .zip(source_row.iter())
                                .zip(coverage.iter())
                            {
                                if covered {
                                    *dst = if !self.alpha_blend_enable {
                                        src
                                    } else if self.blend_mode == 0x32 && src >> 24 == 255 {
                                        src | 0xff00_0000
                                    } else if self.blend_mode == 0x32 && src >> 24 == 0 {
                                        *dst | 0xff00_0000
                                    } else {
                                        blend_ge(
                                            src,
                                            *dst,
                                            self.blend_mode,
                                            self.blend_sfix,
                                            self.blend_dfix,
                                        )
                                    };
                                }
                            }
                        }
                        self.scratch_row = scratch_row;
                        self.scratch_cov = scratch_cov;
                        if let Some(bytes) = texture_bytes {
                            let cov_vec = if all_covered { Vec::new() } else { cached_cov };
                            let entry_bytes = cached_pixels.len() * 4 + cov_vec.len() + bytes.len();
                            if entry_bytes <= 16 * 1024 * 1024 {
                                let used: usize = self
                                    .opaque_sprites
                                    .iter()
                                    .map(|entry| {
                                        entry.pixels.len() * 4
                                            + entry.covered.len()
                                            + entry.texture_bytes.len()
                                    })
                                    .sum();
                                if used + entry_bytes > 64 * 1024 * 1024
                                    || self.opaque_sprites.len() >= 128
                                {
                                    self.opaque_sprites.clear();
                                }
                                self.opaque_sprites.push(CachedSprite {
                                    key: sprite_key,
                                    texture_bytes: if track_pages {
                                        Vec::new()
                                    } else {
                                        bytes.to_vec()
                                    },
                                    page_start: sprite_page_start,
                                    page_versions: if track_pages {
                                        (0..sprite_page_count)
                                            .map(|i| {
                                                mem.page_generation(
                                                    sprite_page_start + (i as u32) * 4096,
                                                )
                                            })
                                            .collect()
                                    } else {
                                        Vec::new()
                                    },
                                    palette: self.clut,
                                    pixels: cached_pixels,
                                    covered: cov_vec,
                                    all_opaque,
                                });
                            }
                        }
                    }
                }
                idx += 2;
            }
            if let Some(surface) = scaled_surface {
                self.scaled_surfaces.insert(surface_key, surface);
            }
            return;
        }

        // Triangle / TriangleStrip / TriangleFan (prim_type 3, 4, 5)
        if matches!(prim_type, 3 | 4 | 5) && count >= 3 {
            if !through {
                self.non_through_prim_count += 1;
            }
            let mut verts = std::mem::take(&mut self.scratch_verts);
            verts.clear();
            verts.reserve(count);
            let cb_palette = self.charge_blade_visual.and_then(|(v,_)| {
                let actor = cb_actor?;
                let mut world_pose = v;
                // GE can consume this list a frame after the combat snapshot.
                world_pose.hunter_pos = [0x80, 0x84, 0x88]
                    .map(|off| f32::from_bits(mem.read_u32(actor + off)));
                crate::charge_blade_visual::hunter_palette(
                    mem, world_pose, &self.world_mtx, vertex_base, self.vtype,
                    weight_count, stride as u32, &self.bone_mtx,
                )
            });
            let needs_lighting = !through && self.lighting_enable;
            let vp_mtx = if !through {
                if self.proj_mtx[11].abs() > 0.1 && self.vp_xscale.abs() > 1.0 && self.vp_yscale.abs() > 1.0 {
                    let cam = SceneCamera {
                        view_mtx: self.view_mtx,
                        proj_mtx: self.proj_mtx,
                        vp_xscale: self.vp_xscale,
                        vp_yscale: self.vp_yscale,
                        vp_xoffset: self.vp_xoffset - self.offset_x,
                        vp_yoffset: self.vp_yoffset - self.offset_y,
                    };
                    self.scene_camera = Some(cam);
                    // Only the hunter's torso can select the weapon camera and depth target.
                    let chest = cb_actor.filter(|_| self.ztest_enable && !self.cb_drawn
                        && matches!(self.ztest_func, 4..=7)).and_then(|actor| {
                            crate::charge_blade_visual::chest_matrix(
                                mem, actor, vertex_base, self.vtype, &self.bone_mtx,
                            )
                        });
                    if let Some(chest) = chest {
                        let (vp_zscale, vp_zoffset) = if self.vp_zscale != 0.0 || self.vp_zoffset != 0.0 {
                            (self.vp_zscale, self.vp_zoffset)
                        } else {
                            (32767.5, 32767.5)
                        };
                        // Queue with the armor, before effects such as fire can
                        // write depth across the transparent part of a sprite.
                        self.emit_charge_blade(ScenePass {
                            hunter_world: self.world_mtx,
                            chest,
                            cam,
                            vp_zscale,
                            vp_zoffset,
                            min_z: self.min_z as i32,
                            max_z: self.max_z as i32,
                            z_func: self.ztest_func,
                            fb_key: (self.fb_ptr & 0x1fff_ffff, self.fb_width, self.pixel_format),
                            z_key: (self.zbuf_ptr & 0x1fff_ffff, self.zbuf_width),
                        });
                    }
                }
                Some(mul_proj_affine(&self.proj_mtx, &self.view_mtx))
            } else {
                None
            };
            let mvp_mtx = if !through && !needs_lighting {
                Some(mul_proj_affine(vp_mtx.as_ref().unwrap(), &self.world_mtx))
            } else {
                None
            };
            let pos_scale = match pos_fmt {
                1 => 1.0 / 128.0,
                2 => 1.0 / 32768.0,
                _ => 1.0,
            };
            let tex_divisor = match tex_fmt {
                1 => 128.0,
                2 => 32768.0,
                _ => 1.0,
            };
            let tex_u_mul = self.tex_scale[0] * self.tex_width as f32 / tex_divisor;
            let tex_v_mul = self.tex_scale[1] * self.tex_height as f32 / tex_divisor;
            let tex_u_add = self.tex_offset[0] * self.tex_width as f32;
            let tex_v_add = self.tex_offset[1] * self.tex_height as f32;
            let default_col =
                (self.material_alpha << 24) | (self.material_ambient & 0x00FF_FFFF);
            let light_cache = needs_lighting.then(|| self.build_draw_light_cache());
            let (vp_zscale, vp_zoffset) = if self.vp_zscale != 0.0 || self.vp_zoffset != 0.0 {
                (self.vp_zscale, self.vp_zoffset)
            } else {
                (32767.5, 32767.5)
            };
            let vp_ox = self.vp_xoffset - self.offset_x;
            let vp_oy = self.vp_yoffset - self.offset_y;
            let min_zf = self.min_z as f32;
            let max_zf = self.max_z as f32;
            let skin_nrm = needs_lighting && nrm_size > 0;
            let idx_slice = match idx_fmt {
                1 => mem.read_slice(index_base, count),
                2 => mem.read_slice(index_base, count * 2),
                _ => None,
            };
            let stride_u32 = stride as u32;
            let vbuf_slice = if idx_fmt == 0 {
                mem.read_slice(vertex_base, count * stride)
            } else {
                None
            };
            for i in 0..count {
                let vslice = if let Some(vbuf) = vbuf_slice {
                    let s = i * stride;
                    Some(&vbuf[s..s + stride])
                } else {
                    let va = if let Some(idx_bytes) = idx_slice {
                        let index = if idx_fmt == 1 {
                            idx_bytes[i] as u32
                        } else {
                            u16::from_le_bytes([idx_bytes[i * 2], idx_bytes[i * 2 + 1]]) as u32
                        };
                        vertex_base.wrapping_add(index.wrapping_mul(stride_u32))
                    } else {
                        vertex_address(mem, i)
                    };
                    mem.read_slice(va, stride)
                };
                let va = if vslice.is_none() {
                    vertex_address(mem, i)
                } else {
                    0
                };
                let (mut px, mut py, mut pz) = if let Some(vb) = vslice {
                    read_pos_3d_slice(&vb[pos_off..], pos_fmt, through)
                } else {
                    read_pos_3d(mem, va.wrapping_add(pos_off as u32), pos_fmt, through)
                };
                let (sx, sy, sz, inv_w, col) = if through {
                    let vcol = if col_size > 0 {
                        if let Some(vb) = vslice {
                            read_color_slice(&vb[col_off..], col_fmt)
                        } else {
                            read_color(mem, va.wrapping_add(col_off as u32), col_fmt)
                        }
                    } else {
                        default_col
                    };
                    (px, py, pz.clamp(min_zf, max_zf), 1.0, vcol)
                } else {
                    px *= pos_scale;
                    py *= pos_scale;
                    pz *= pos_scale;
                    let mut nx = 0.0f32;
                    let mut ny = 0.0f32;
                    let mut nz = 1.0f32;
                    if skin_nrm {
                        (nx, ny, nz) = if let Some(vb) = vslice {
                            read_normal_slice(&vb[nrm_off..], nrm_fmt)
                        } else {
                            read_normal(mem, va.wrapping_add(nrm_off as u32), nrm_fmt)
                        };
                    }
                    if self.reverse_normal {
                        nx = -nx;
                        ny = -ny;
                        nz = -nz;
                    }
                    if weight_count != 0 {
                        let mut skinned = [0.0f32; 3];
                        let mut skinned_nrm = [0.0f32; 3];
                        for bone in 0..weight_count {
                            let weight = if let Some(vb) = vslice {
                                read_weight_slice(&vb[bone * weight_size..], weight_fmt)
                            } else {
                                let addr = va.wrapping_add((bone * weight_size) as u32);
                                match weight_fmt {
                                    1 => mem.read_u8(addr) as f32 * (1.0 / 128.0),
                                    2 => mem.read_u16(addr) as f32 * (1.0 / 32768.0),
                                    _ => f32::from_bits(mem.read_u32(addr)),
                                }
                            };
                            if weight == 0.0 {
                                continue;
                            }
                            let m = &cb_palette.as_ref().unwrap_or(&self.bone_mtx)[bone];
                            skinned[0] += weight
                                * (m[0] * px + m[4] * py + m[8] * pz + m[12]);
                            skinned[1] += weight
                                * (m[1] * px + m[5] * py + m[9] * pz + m[13]);
                            skinned[2] += weight
                                * (m[2] * px + m[6] * py + m[10] * pz + m[14]);
                            if skin_nrm {
                                skinned_nrm[0] +=
                                    weight * (m[0] * nx + m[4] * ny + m[8] * nz);
                                skinned_nrm[1] +=
                                    weight * (m[1] * nx + m[5] * ny + m[9] * nz);
                                skinned_nrm[2] +=
                                    weight * (m[2] * nx + m[6] * ny + m[10] * nz);
                            }
                        }
                        [px, py, pz] = skinned;
                        if skin_nrm {
                            [nx, ny, nz] = skinned_nrm;
                        }
                    }
                    let vcol = if col_size > 0 {
                        Some(if let Some(vb) = vslice {
                            read_color_slice(&vb[col_off..], col_fmt)
                        } else {
                            read_color(mem, va.wrapping_add(col_off as u32), col_fmt)
                        })
                    } else {
                        None
                    };
                    if let Some(lc) = &light_cache {
                        let wm = &self.world_mtx;
                        let world_pos = [
                            wm[0] * px + wm[4] * py + wm[8] * pz + wm[12],
                            wm[1] * px + wm[5] * py + wm[9] * pz + wm[13],
                            wm[2] * px + wm[6] * py + wm[10] * pz + wm[14],
                        ];
                        let wnx = wm[0] * nx + wm[4] * ny + wm[8] * nz;
                        let wny = wm[1] * nx + wm[5] * ny + wm[9] * nz;
                        let wnz = wm[2] * nx + wm[6] * ny + wm[10] * nz;
                        let len_sq = wnx * wnx + wny * wny + wnz * wnz;
                        let world_nrm = if len_sq > 1e-12 {
                            let inv_len = 1.0 / len_sq.sqrt();
                            [wnx * inv_len, wny * inv_len, wnz * inv_len]
                        } else {
                            [0.0, 0.0, 1.0]
                        };
                        let (sx, sy, sz, inv_w) = self.project_clip_vertex_fast(
                            vp_mtx.as_ref().unwrap(),
                            world_pos,
                            vp_ox,
                            vp_oy,
                            vp_zscale,
                            vp_zoffset,
                            min_zf,
                            max_zf,
                        );
                        let col = lc.shade(vcol, world_pos, world_nrm);
                        (sx, sy, sz, inv_w, col)
                    } else {
                        let (sx, sy, sz, inv_w) = self.project_clip_vertex_fast(
                            mvp_mtx.as_ref().unwrap(),
                            [px, py, pz],
                            vp_ox,
                            vp_oy,
                            vp_zscale,
                            vp_zoffset,
                            min_zf,
                            max_zf,
                        );
                        (sx, sy, sz, inv_w, vcol.unwrap_or(default_col))
                    }
                };
                let (u, v) = if tex_size > 0 {
                    let (ru, rv) = if let Some(vb) = vslice {
                        read_uv_slice(&vb[tex_off..], tex_fmt)
                    } else {
                        read_uv(mem, va.wrapping_add(tex_off as u32), tex_fmt)
                    };
                    if through {
                        (ru, rv)
                    } else {
                        (ru * tex_u_mul + tex_u_add, rv * tex_v_mul + tex_v_add)
                    }
                } else {
                    (0.0, 0.0)
                };
                verts.push(Vertex3D {
                    sx,
                    sy,
                    sz,
                    inv_w,
                    u,
                    v,
                    col,
                });
            }

            if through && textured && !self.clear_mode {
                if prim_type == 4 && verts.len() == 4 {
                    if self.tex_format == 5 && self.tex_width == 512 && self.tex_height == 512
                        && loading_glyph_slot(&verts).is_some()
                    {
                        self.loading_glyph_seen = true;
                    }
                    let (a, b) = (verts[0], verts[3]);
                    if a.sx == 4. {
                        self.observe_weapon_icon(mem, [a.sx, a.sy, b.sx, b.sy], [a.u, a.v, b.u, b.v]);
                    }
                    self.menu_cues.observe(
                        [a.sx, a.sy, b.sx, b.sy].map(|n| n as i32),
                        [a.u, a.v, b.u, b.v].map(|n| n as i32),
                    );
                }
                self.scale_status_hud(prim_type, &mut verts);
                self.scale_map_hud(prim_type, &mut verts);
                self.scale_select_box_hud(prim_type, &mut verts);
                self.scale_item_hud(prim_type, &mut verts);
            }

            let tri_count = match prim_type {
                3 => count / 3,
                4 | 5 => count - 2,
                _ => 0,
            };

            let triangles = (0..tri_count)
                .map(|t| {
                    let (i0, i1, i2) = match prim_type {
                        3 => (t * 3, t * 3 + 1, t * 3 + 2),
                        4 if t % 2 == 0 => (t, t + 1, t + 2),
                        4 => (t + 1, t, t + 2),
                        _ => (0, t + 1, t + 2),
                    };
                    (t, [verts[i0], verts[i1], verts[i2]])
                })
                .filter(|(_, vertices)| vertices.iter().all(|vertex| vertex.inv_w > 0.0));
            let use_tex = self.tex_enable && tex_size > 0 && self.tex_addr != 0;
            if self.buffered_rendering {
                let upscaled_idx = if use_tex {
                    // Keep world materials at native size, including materials
                    // the guest uploads anew each frame. Stretched UI patches
                    // also need native samples to preserve their alpha coverage.
                    let texture_scale = if !through || stretches_texture(&verts) {
                        1
                    } else {
                        self.resolution_scale
                    };
                    self.prepare_texture(mem, texture_scale)
                } else {
                    None
                };
                if use_tex && upscaled_idx.is_none() {
                    self.flush_queued_3d();
                    let key = (self.fb_ptr & 0x1fff_ffff, self.fb_width, self.pixel_format);
                    let mut surface = self
                        .scaled_surfaces
                        .remove(&key)
                        .expect("scaled surface was prepared");
                    let z_key = (self.zbuf_ptr & 0x1fff_ffff, self.zbuf_width);
                    let depth_len = (480 * self.resolution_scale as usize)
                        * (272 * self.resolution_scale as usize);
                    let mut depth = self
                        .scaled_depths
                        .remove(&z_key)
                        .unwrap_or_else(|| vec![0xFFFF; depth_len]);
                    if let Some(gpu) = self.vulkan.as_mut() {
                        gpu.readback_color(key, &mut surface.pixels, false);
                        gpu.readback_depth(z_key, &mut depth, false);
                    }
                    for (_, [v0, v1, v2]) in triangles {
                        self.raster_triangle_with_buffers(
                            mem,
                            v0,
                            v1,
                            v2,
                            use_tex,
                            upscaled_idx,
                            Some((&mut surface.pixels, &mut depth)),
                        );
                    }
                    self.scaled_depths.insert(z_key, depth);
                    self.scaled_surfaces.insert(key, surface);
                } else {
                    let fb_key = (self.fb_ptr & 0x1fff_ffff, self.fb_width, self.pixel_format);
                    let z_key = (self.zbuf_ptr & 0x1fff_ffff, self.zbuf_width);
                    self.queued_target = Some((fb_key, z_key));
                    let state = Draw3DState {
                        world: !through,
                        use_tex,
                        upscaled_idx,
                        color_write: true,
                        z_en: self.ztest_enable,
                        z_func: self.ztest_func,
                        z_write: !self.zwrite_disable,
                        a_test: self.alpha_test_enable,
                        a_test_func: self.alpha_test_func,
                        a_test_ref: self.alpha_test_ref,
                        a_test_mask: self.alpha_test_mask,
                        a_blend: self.alpha_blend_enable,
                        blend_mode: self.blend_mode,
                        blend_sfix: self.blend_sfix,
                        blend_dfix: self.blend_dfix,
                        tex_func: self.tex_func,
                        tex_filter: self.tex_filter,
                        clamp_u: self.tex_clamp_u,
                        clamp_v: self.tex_clamp_v,
                        min_zi: self.min_z as i32,
                        max_zi: self.max_z as i32,
                        scissor: self.scissor_rect(),
                    };
                    let batch_idx = if self.queued_batches.last() == Some(&state) {
                        self.queued_batches.len() - 1
                    } else {
                        self.queued_batches.push(state);
                        self.queued_batches.len() - 1
                    };
                    let scale = self.resolution_scale as i32;
                    let left = self.scissor_x1.max(0);
                    let right = self.scissor_x2.min(479);
                    let top = self.scissor_y1.max(0);
                    let bottom = self.scissor_y2.min(271);
                    let capturing = self.vulkan.as_ref().is_some_and(|gpu| gpu.capturing());
                    let loading_glyph = if capturing
                        && through
                        && use_tex
                        && prim_type == 4
                        && self.tex_format == 5
                        && self.tex_width == 512
                        && self.tex_height == 512
                    {
                        loading_glyph_slot(&verts)
                    } else {
                        None
                    };
                    let motion_key = if !through && capturing {
                        use std::hash::{Hash, Hasher};
                        let mut hash = rustc_hash::FxHasher::default();
                        (
                            vertex_base,
                            if idx_fmt == 0 { 0 } else { index_base },
                            self.vtype,
                            if use_tex { self.tex_addr } else { 0 },
                            prim_type,
                        )
                            .hash(&mut hash);
                        Some(hash.finish())
                    } else {
                        None
                    };
                    for (triangle_index, [v0, v1, v2]) in triangles {
                        let min_x = (v0.sx.min(v1.sx).min(v2.sx).floor() as i32).max(left);
                        let max_x = (v0.sx.max(v1.sx).max(v2.sx).ceil() as i32).min(right);
                        let min_y = (v0.sy.min(v1.sy).min(v2.sy).floor() as i32).max(top);
                        let max_y = (v0.sy.max(v1.sy).max(v2.sy).ceil() as i32).min(bottom);
                        let world = motion_key.is_some();
                        if !keep_motion_span(min_y, max_y, top, bottom, 272, world)
                            || !keep_motion_span(min_x, max_x, left, right, 480, world)
                        {
                            continue;
                        }
                        let area = edge(v0.sx, v0.sy, v1.sx, v1.sy, v2.sx, v2.sy);
                        if area.abs() < 1e-4 {
                            continue;
                        }
                        if self.cull_enable
                            && ((self.cull_mode == 0 && area <= 0.0)
                                || (self.cull_mode == 1 && area >= 0.0))
                        {
                            continue;
                        }
                        self.queued_tris.push(QueuedTriangle {
                            v0,
                            v1,
                            v2,
                            min_x,
                            max_x,
                            sy0: min_y * scale,
                            sy1: (max_y + 1) * scale - 1,
                            inv_area: 1.0 / area,
                            batch_idx,
                            motion_key: if let Some((slot, title_row)) = loading_glyph {
                                Some(MotionKey::LoadingGlyph {
                                    key: slot * 2 + triangle_index as u64,
                                    title_row,
                                })
                            } else if through
                                && capturing
                                && use_tex
                                && prim_type == 4
                                && count == 4
                            {
                                let tl = verts[0];
                                let br = verts[3];
                                Some(MotionKey::Screen(
                                    screen_motion_key(
                                        self.tex_addr,
                                        [tl.sx, tl.sy, br.sx, br.sy],
                                        [tl.u, tl.v, br.u, br.v],
                                    )
                                    .wrapping_add(triangle_index as u64),
                                ))
                            } else {
                                motion_key.map(|key| {
                                    MotionKey::World(key.wrapping_add(triangle_index as u64))
                                })
                            },
                        });
                    }
                }
            } else {
                let prepared_texture =
                    if use_tex && (self.tex_filter & 0x101 != 0 || self.uses_keyboard_atlas(mem)) {
                        self.prepare_texture(mem, 1)
                    } else {
                        None
                    };
                for (_, [v0, v1, v2]) in triangles {
                    self.raster_triangle_with_buffers(
                        mem,
                        v0,
                        v1,
                        v2,
                        use_tex,
                        prepared_texture,
                        None,
                    );
                }
            }
            self.scratch_verts = verts;
        }
    }

    fn scaled_depth_mut(&mut self) -> &mut Vec<u16> {
        let scale = self.resolution_scale as usize;
        let key = (self.zbuf_ptr & 0x1fff_ffff, self.zbuf_width);
        let len = (480 * scale) * (272 * scale);
        self.scaled_depths
            .entry(key)
            .or_insert_with(|| vec![0xFFFF; len])
    }

    fn scissor_rect(&self) -> [u32; 4] {
        let x = self.scissor_x1.clamp(0, 479) as u32;
        let y = self.scissor_y1.clamp(0, 271) as u32;
        let right = (self.scissor_x2 + 1).clamp(0, 480) as u32;
        let bottom = (self.scissor_y2 + 1).clamp(0, 272) as u32;
        [x, y, right.saturating_sub(x), bottom.saturating_sub(y)]
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn project_clip_vertex_fast(
        &self,
        mtx: &[f32; 16],
        [px, py, pz]: [f32; 3],
        vp_ox: f32,
        vp_oy: f32,
        vp_zscale: f32,
        vp_zoffset: f32,
        min_z: f32,
        max_z: f32,
    ) -> (f32, f32, f32, f32) {
        let cx = mtx[0] * px + mtx[4] * py + mtx[8] * pz + mtx[12];
        let cy = mtx[1] * px + mtx[5] * py + mtx[9] * pz + mtx[13];
        let cz = mtx[2] * px + mtx[6] * py + mtx[10] * pz + mtx[14];
        let cw = mtx[3] * px + mtx[7] * py + mtx[11] * pz + mtx[15];

        let inv_w = if cw > 1e-6 {
            1.0 / cw
        } else if cw >= -1e-6 {
            1.0
        } else {
            return (0.0, 0.0, 0.0, -1.0);
        };
        let sx = (cx * inv_w) * self.vp_xscale + vp_ox;
        let sy = (cy * inv_w) * self.vp_yscale + vp_oy;
        let sz = ((cz * inv_w) * vp_zscale + vp_zoffset).clamp(min_z, max_z);
        (sx, sy, sz, inv_w)
    }

    #[inline]
    fn build_draw_light_cache(&self) -> DrawLightCache {
        const INV_255: f32 = 1.0 / 255.0;
        let unpack = |c: u32| -> [f32; 3] {
            [
                (c & 0xFF) as f32 * INV_255,
                ((c >> 8) & 0xFF) as f32 * INV_255,
                ((c >> 16) & 0xFF) as f32 * INV_255,
            ]
        };
        let mut total_amb = unpack(self.ambient_color);
        let emissive = unpack(self.material_emissive);
        let mut lights = [PrecompLight::default(); 4];
        let mut active_count = 0usize;
        for i in 0..4 {
            if !self.light_enable[i] {
                continue;
            }
            let la = unpack(self.light_ambient[i]);
            total_amb[0] += la[0];
            total_amb[1] += la[1];
            total_amb[2] += la[2];
            let ld = unpack(self.light_diffuse[i]);
            let pos = self.light_pos[i];
            let directional = self.light_type[i] == 0;
            let (dir, valid) = if directional {
                let len_sq = pos[0] * pos[0] + pos[1] * pos[1] + pos[2] * pos[2];
                if len_sq > 1e-12 {
                    let inv = 1.0 / len_sq.sqrt();
                    ([pos[0] * inv, pos[1] * inv, pos[2] * inv], true)
                } else {
                    ([0.0; 3], false)
                }
            } else {
                (pos, true)
            };
            lights[active_count] = PrecompLight {
                diffuse: ld,
                pos_or_dir: dir,
                directional,
                valid,
            };
            active_count += 1;
        }
        DrawLightCache {
            emissive,
            total_amb,
            mat_amb_fixed: unpack(self.material_ambient),
            mat_dif_fixed: unpack(self.material_diffuse),
            amb_from_vert: (self.material_update & 1) != 0,
            dif_from_vert: (self.material_update & 2) != 0,
            material_alpha: self.material_alpha,
            lights,
            active_count,
        }
    }

    #[allow(dead_code)]
    #[inline(always)]
    fn project_clip_vertex(&self, mtx: &[f32; 16], [px, py, pz]: [f32; 3]) -> (f32, f32, f32, f32) {
        let cx = mtx[0] * px + mtx[4] * py + mtx[8] * pz + mtx[12];
        let cy = mtx[1] * px + mtx[5] * py + mtx[9] * pz + mtx[13];
        let cz = mtx[2] * px + mtx[6] * py + mtx[10] * pz + mtx[14];
        let cw = mtx[3] * px + mtx[7] * py + mtx[11] * pz + mtx[15];

        let inv_w = if cw > 1e-6 {
            1.0 / cw
        } else if cw.abs() <= 1e-6 {
            1.0
        } else {
            return (0.0, 0.0, 0.0, -1.0);
        };
        let sx = (cx * inv_w) * self.vp_xscale + self.vp_xoffset - self.offset_x;
        let sy = (cy * inv_w) * self.vp_yscale + self.vp_yoffset - self.offset_y;
        let sz = if self.vp_zscale != 0.0 || self.vp_zoffset != 0.0 {
            ((cz * inv_w) * self.vp_zscale + self.vp_zoffset)
                .clamp(self.min_z as f32, self.max_z as f32)
        } else {
            ((cz * inv_w) * 32767.5 + 32767.5).clamp(self.min_z as f32, self.max_z as f32)
        };
        (sx, sy, sz, inv_w)
    }

    #[allow(dead_code)]
    fn project_world_vertex(&self, wx: f32, wy: f32, wz: f32) -> (f32, f32, f32, f32) {
        let vx = self.view_mtx[0] * wx
            + self.view_mtx[4] * wy
            + self.view_mtx[8] * wz
            + self.view_mtx[12];
        let vy = self.view_mtx[1] * wx
            + self.view_mtx[5] * wy
            + self.view_mtx[9] * wz
            + self.view_mtx[13];
        let vz = self.view_mtx[2] * wx
            + self.view_mtx[6] * wy
            + self.view_mtx[10] * wz
            + self.view_mtx[14];

        let cx = self.proj_mtx[0] * vx
            + self.proj_mtx[4] * vy
            + self.proj_mtx[8] * vz
            + self.proj_mtx[12];
        let cy = self.proj_mtx[1] * vx
            + self.proj_mtx[5] * vy
            + self.proj_mtx[9] * vz
            + self.proj_mtx[13];
        let cz = self.proj_mtx[2] * vx
            + self.proj_mtx[6] * vy
            + self.proj_mtx[10] * vz
            + self.proj_mtx[14];
        let cw = self.proj_mtx[3] * vx
            + self.proj_mtx[7] * vy
            + self.proj_mtx[11] * vz
            + self.proj_mtx[15];

        let inv_w = if cw > 1e-6 {
            1.0 / cw
        } else if cw.abs() <= 1e-6 {
            1.0
        } else {
            return (0.0, 0.0, 0.0, -1.0);
        };
        let sx = (cx * inv_w) * self.vp_xscale + self.vp_xoffset - self.offset_x;
        let sy = (cy * inv_w) * self.vp_yscale + self.vp_yoffset - self.offset_y;
        let sz = if self.vp_zscale != 0.0 || self.vp_zoffset != 0.0 {
            ((cz * inv_w) * self.vp_zscale + self.vp_zoffset)
                .clamp(self.min_z as f32, self.max_z as f32)
        } else {
            ((cz * inv_w) * 32767.5 + 32767.5).clamp(self.min_z as f32, self.max_z as f32)
        };
        (sx, sy, sz, inv_w)
    }

    #[cfg(test)]
    fn raster_triangle(
        &mut self,
        mem: &mut PspMemory,
        v0: Vertex3D,
        v1: Vertex3D,
        v2: Vertex3D,
        use_tex: bool,
    ) {
        if self.buffered_rendering {
            let upscaled_idx = if use_tex {
                self.prepare_texture(mem, self.resolution_scale)
            } else {
                None
            };
            let key = (self.fb_ptr & 0x1fff_ffff, self.fb_width, self.pixel_format);
            let mut surface = self
                .scaled_surfaces
                .remove(&key)
                .expect("scaled surface was prepared");
            let z_key = (self.zbuf_ptr & 0x1fff_ffff, self.zbuf_width);
            let depth_len =
                (480 * self.resolution_scale as usize) * (272 * self.resolution_scale as usize);
            let mut depth = self
                .scaled_depths
                .remove(&z_key)
                .unwrap_or_else(|| vec![0xFFFF; depth_len]);
            self.raster_triangle_with_buffers(
                mem,
                v0,
                v1,
                v2,
                use_tex,
                upscaled_idx,
                Some((&mut surface.pixels, &mut depth)),
            );
            self.scaled_depths.insert(z_key, depth);
            self.scaled_surfaces.insert(key, surface);
        } else {
            self.raster_triangle_with_buffers(mem, v0, v1, v2, use_tex, None, None);
        }
    }

    fn raster_triangle_with_buffers(
        &mut self,
        mem: &mut PspMemory,
        v0: Vertex3D,
        v1: Vertex3D,
        v2: Vertex3D,
        use_tex: bool,
        upscaled_idx: Option<usize>,
        scaled: Option<(&mut [u32], &mut [u16])>,
    ) {
        let min_x = (v0.sx.min(v1.sx).min(v2.sx).floor() as i32)
            .max(self.scissor_x1)
            .clamp(0, 479);
        let max_x = (v0.sx.max(v1.sx).max(v2.sx).ceil() as i32)
            .min(self.scissor_x2)
            .clamp(0, 479);
        let min_y = (v0.sy.min(v1.sy).min(v2.sy).floor() as i32)
            .max(self.scissor_y1)
            .clamp(0, 271);
        let max_y = (v0.sy.max(v1.sy).max(v2.sy).ceil() as i32)
            .min(self.scissor_y2)
            .clamp(0, 271);
        if min_x > max_x || min_y > max_y {
            return;
        }

        let area = edge(v0.sx, v0.sy, v1.sx, v1.sy, v2.sx, v2.sy);
        if area.abs() < 1e-4 {
            return;
        }
        if self.cull_enable
            && ((self.cull_mode == 0 && area <= 0.0) || (self.cull_mode == 1 && area >= 0.0))
        {
            return;
        }
        let inv_area = 1.0 / area;
        let uniform_col = v0.col == v1.col && v1.col == v2.col;
        let perspective_uv =
            (v0.inv_w - v1.inv_w).abs() > 1e-6 || (v1.inv_w - v2.inv_w).abs() > 1e-6;
        let u0w = v0.u * v0.inv_w;
        let u1w = v1.u * v1.inv_w;
        let u2w = v2.u * v2.inv_w;
        let v0w = v0.v * v0.inv_w;
        let v1w = v1.v * v1.inv_w;
        let v2w = v2.v * v2.inv_w;

        let span_bounds = |w_row: [f32; 3], dw_dx: [f32; 3], max_k: i32| -> Option<(i32, i32)> {
            let mut k0 = 0i32;
            let mut k1 = max_k;
            for i in 0..3 {
                let d = dw_dx[i];
                let w = w_row[i];
                if d > 1e-7 {
                    let k = (-w / d).floor() as i32 - 1;
                    if k > k0 {
                        k0 = k;
                    }
                } else if d < -1e-7 {
                    let k = (-w / d).ceil() as i32 + 1;
                    if k < k1 {
                        k1 = k;
                    }
                } else if w < -1e-5 {
                    return None;
                }
            }
            (k0 <= k1).then_some((k0, k1))
        };

        if let Some((pixels, depth)) = scaled {
            let scale = self.resolution_scale as i32;
            let state = Draw3DState {
                world: false,
                use_tex,
                upscaled_idx,
                color_write: true,
                z_en: self.ztest_enable,
                z_func: self.ztest_func,
                z_write: !self.zwrite_disable,
                a_test: self.alpha_test_enable,
                a_test_func: self.alpha_test_func,
                a_test_ref: self.alpha_test_ref,
                a_test_mask: self.alpha_test_mask,
                a_blend: self.alpha_blend_enable,
                blend_mode: self.blend_mode,
                blend_sfix: self.blend_sfix,
                blend_dfix: self.blend_dfix,
                tex_func: self.tex_func,
                tex_filter: self.tex_filter,
                clamp_u: self.tex_clamp_u,
                clamp_v: self.tex_clamp_v,
                min_zi: self.min_z as i32,
                max_zi: self.max_z as i32,
                scissor: self.scissor_rect(),
            };
            let tri = QueuedTriangle {
                v0,
                v1,
                v2,
                min_x,
                max_x,
                sy0: min_y * scale,
                sy1: (max_y + 1) * scale - 1,
                inv_area,
                batch_idx: 0,
                motion_key: None,
            };
            let tex_fb = GeTexFallback {
                mem,
                tex_addr: self.tex_addr,
                tex_width: self.tex_width,
                tex_height: self.tex_height,
                tex_buf_width: self.tex_buf_width,
                tex_format: self.tex_format,
                tex_swizzle: self.tex_swizzle,
                clut: &self.clut,
                clut_shift: self.clut_shift,
                clut_mask: self.clut_mask,
                clut_start: self.clut_start,
            };
            let upscaled_tex = upscaled_idx.map(|idx| &self.upscaled_textures[idx]);
            raster_tri_scaled_band(
                &state,
                &tri,
                scale,
                0,
                272 * scale - 1,
                upscaled_tex,
                Some(&tex_fb),
                pixels,
                depth,
            );
        } else {
            let linear =
                use_tex && use_linear_texture_filter(self.tex_filter, [v0, v1, v2], inv_area);
            let dw_dx = [
                (v2.sy - v1.sy) * inv_area,
                (v0.sy - v2.sy) * inv_area,
                (v1.sy - v0.sy) * inv_area,
            ];
            let dw_dy = [
                -(v2.sx - v1.sx) * inv_area,
                -(v0.sx - v2.sx) * inv_area,
                -(v1.sx - v0.sx) * inv_area,
            ];
            let dz_dx = dw_dx[0] * v0.sz + dw_dx[1] * v1.sz + dw_dx[2] * v2.sz;
            let px0 = min_x as f32 + 0.5;
            let py0 = min_y as f32 + 0.5;
            let mut w_row = [
                edge(v1.sx, v1.sy, v2.sx, v2.sy, px0, py0) * inv_area,
                edge(v2.sx, v2.sy, v0.sx, v0.sy, px0, py0) * inv_area,
                edge(v0.sx, v0.sy, v1.sx, v1.sy, px0, py0) * inv_area,
            ];
            let max_k = max_x - min_x;
            for y in min_y..=max_y {
                if let Some((k0, k1)) = span_bounds(w_row, dw_dx, max_k) {
                    let fk = k0 as f32;
                    let mut w0 = w_row[0] + fk * dw_dx[0];
                    let mut w1 = w_row[1] + fk * dw_dx[1];
                    let mut w2 = w_row[2] + fk * dw_dx[2];
                    let mut z_cur = w0 * v0.sz + w1 * v1.sz + w2 * v2.sz;
                    for k in k0..=k1 {
                        if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                            let x = (min_x + k) as u32;
                            let pz =
                                (z_cur + 0.5).clamp(self.min_z as f32, self.max_z as f32) as u16;
                            let mut z_pass = true;
                            if self.ztest_enable && self.zbuf_ptr != 0 {
                                let za = z_addr(self.zbuf_ptr, self.zbuf_width, x, y as u32);
                                let old_z = mem.read_u16(za);
                                if !z_test_pass(pz, old_z, self.ztest_func) {
                                    z_pass = false;
                                }
                            }
                            if z_pass {
                                let vert_col = if uniform_col {
                                    v0.col
                                } else {
                                    lerp_rgba(v0.col, v1.col, v2.col, w0, w1, w2)
                                };
                                let src = if use_tex {
                                    let (fu, fv) = if perspective_uv {
                                        let pw_sum = w0 * v0.inv_w + w1 * v1.inv_w + w2 * v2.inv_w;
                                        if pw_sum > 0.0 {
                                            let inv_sum = 1.0 / pw_sum;
                                            (
                                                (w0 * u0w + w1 * u1w + w2 * u2w) * inv_sum,
                                                (w0 * v0w + w1 * v1w + w2 * v2w) * inv_sum,
                                            )
                                        } else {
                                            (
                                                w0 * v0.u + w1 * v1.u + w2 * v2.u,
                                                w0 * v0.v + w1 * v1.v + w2 * v2.v,
                                            )
                                        }
                                    } else {
                                        (
                                            w0 * v0.u + w1 * v1.u + w2 * v2.u,
                                            w0 * v0.v + w1 * v1.v + w2 * v2.v,
                                        )
                                    };
                                    let sample = |u, v| {
                                        self.sample_prepared_or_native(mem, upscaled_idx, u, v)
                                    };
                                    let texel = if linear {
                                        sample_bilinear(
                                            (fu * 65536.0).floor() as i32,
                                            (fv * 65536.0).floor() as i32,
                                            sample,
                                        )
                                    } else {
                                        sample(fu.floor() as i32, fv.floor() as i32)
                                    };
                                    apply_tex_func(texel, vert_col, self.tex_func)
                                } else {
                                    vert_col
                                };
                                if alpha_test_pass(
                                    src,
                                    self.alpha_test_enable,
                                    self.alpha_test_func,
                                    self.alpha_test_ref,
                                    self.alpha_test_mask,
                                ) {
                                    if self.ztest_enable
                                        && self.zbuf_ptr != 0
                                        && !self.zwrite_disable
                                    {
                                        mem.write_u16(
                                            z_addr(self.zbuf_ptr, self.zbuf_width, x, y as u32),
                                            pz,
                                        );
                                    }
                                    let final_col = if self.alpha_blend_enable {
                                        let dst = read_fb_pixel(
                                            mem,
                                            self.fb_ptr,
                                            self.fb_width,
                                            self.pixel_format,
                                            x,
                                            y as u32,
                                        );
                                        blend_ge(
                                            src,
                                            dst,
                                            self.blend_mode,
                                            self.blend_sfix,
                                            self.blend_dfix,
                                        )
                                    } else {
                                        src
                                    };
                                    write_fb_pixel(
                                        mem,
                                        self.fb_ptr,
                                        self.fb_width,
                                        self.pixel_format,
                                        x,
                                        y as u32,
                                        final_col,
                                    );
                                    self.pixels_written += 1;
                                }
                            }
                        }
                        w0 += dw_dx[0];
                        w1 += dw_dx[1];
                        w2 += dw_dx[2];
                        z_cur += dz_dx;
                    }
                }
                w_row[0] += dw_dy[0];
                w_row[1] += dw_dy[1];
                w_row[2] += dw_dy[2];
            }
        }
    }

    // Only RAM textures can use the cache. Validate their bytes on every hit,
    // including guest writes that reuse the same texture address.
    fn sprite_texture_bytes<'a>(&self, mem: &'a PspMemory) -> Option<&'a [u8]> {
        let start = (self.tex_addr & 0x1fff_ffff).checked_sub(crate::memory::RAM_BASE)? as usize;
        let len = if matches!(self.tex_format, 8..=10) {
            let block_bytes = if self.tex_format == 8 { 8usize } else { 16usize };
            let blocks_x = (self.tex_width.checked_sub(1)? / 4 + 1) as usize;
            let blocks_y = (self.tex_height.checked_sub(1)? / 4 + 1) as usize;
            let stride_blocks = self.tex_buf_width.max(self.tex_width).div_ceil(4) as usize;
            let total_blocks = (blocks_y - 1)
                .checked_mul(stride_blocks)?
                .checked_add(blocks_x)?;
            total_blocks.checked_mul(block_bytes)?
        } else {
            let bits = match self.tex_format {
                0..=2 => 16,
                3 => 32,
                4 => 4,
                5 => 8,
                _ => return None,
            };
            let u = self.tex_width.checked_sub(1)?;
            let v = self.tex_height.checked_sub(1)?;
            let last = if self.tex_swizzle {
                swizzle_byte_offset(self.tex_buf_width, bits, u, v)
            } else {
                (v * self.tex_buf_width + u) * bits / 8
            };
            last as usize + (bits as usize).div_ceil(8)
        };
        mem.ram.get(start..start.checked_add(len)?)
    }

    #[inline(always)]
    fn sample_texel_uv(&self, mem: &PspMemory, raw_u: i32, raw_v: i32) -> u32 {
        let u = texture_coordinate(raw_u, self.tex_width.max(1), self.tex_clamp_u);
        let v = texture_coordinate(raw_v, self.tex_height.max(1), self.tex_clamp_v);
        sample_texel(
            mem,
            &self.clut,
            self.clut_shift,
            self.clut_mask,
            self.clut_start,
            self.tex_addr,
            self.tex_buf_width,
            self.tex_format,
            self.tex_swizzle,
            u,
            v,
        )
    }

    #[inline]
    fn sample_prepared_or_native(
        &self,
        mem: &PspMemory,
        texture: Option<usize>,
        u: i32,
        v: i32,
    ) -> u32 {
        if let Some(index) = texture {
            sample_upscaled_coords(
                &self.upscaled_textures[index],
                u,
                v,
                self.tex_clamp_u,
                self.tex_clamp_v,
            )
        } else {
            self.sample_texel_uv(mem, u, v)
        }
    }

    fn has_keyboard_atlas_format(&self) -> bool {
        self.tex_format == 4
            && self.tex_swizzle
            && self.tex_buf_width == 256
            && self.tex_width == 256
            && self.tex_height == 256
    }

    fn uses_keyboard_atlas(&self, mem: &PspMemory) -> bool {
        self.keyboard_prompts.is_some()
            && self.has_keyboard_atlas_format()
            && self
                .sprite_texture_bytes(mem)
                .is_some_and(KeyboardPrompts::is_atlas)
            && KeyboardPrompts::font().is_some()
    }

    fn prepare_texture(&mut self, mem: &PspMemory, scale: u32) -> Option<usize> {
        let mut tex_scale = scale.clamp(1, 4);
        if self.tex_width == 0
            || self.tex_height == 0
            || self.tex_width > 1024
            || self.tex_height > 1024
        {
            return None;
        }
        let rw_key = (self.tex_addr, self.tex_width, self.tex_height, self.tex_format);
        let rewrites = self.tex_rewrites.get(&rw_key).copied().unwrap_or(0);
        // Large atlases still need a prepared texture to keep draws on the GPU.
        // Native size bounds their decoded storage to 4 MiB, as for 512x512 at 2x.
        if rewrites >= 3 || self.tex_width > 512 || self.tex_height > 512 {
            tex_scale = 1;
        } else if self.tex_width * self.tex_height > 256 * 256 {
            tex_scale = tex_scale.min(2);
        }
        let key = TextureCacheKey {
            addr: self.tex_addr,
            buf_width: self.tex_buf_width,
            format: self.tex_format,
            width: self.tex_width,
            height: self.tex_height,
            swizzle: self.tex_swizzle,
            tex_scale,
            clut_shift: self.clut_shift,
            clut_mask: self.clut_mask,
            clut_start: self.clut_start,
        };
        if self.in_execute_list {
            if let Some(&cached) = self.list_tex_cache.get(&key) {
                return cached;
            }
        }
        let Some(bytes) = self.sprite_texture_bytes(mem) else {
            if self.in_execute_list {
                self.list_tex_cache.insert(key, None);
            }
            return None;
        };
        let track_pages = mem.tracks_guest_writes();
        let start_addr = self.tex_addr & 0x1fff_ffff;
        let page_start = start_addr & !4095;
        let page_end = (start_addr + bytes.len().saturating_sub(1) as u32) & !4095;
        let page_count = ((page_end - page_start) / 4096) as usize + 1;

        let mut refresh_page_versions = false;
        let mut stale_slot = None;
        let mut saw_same_key = false;
        let hit_pos = self.tex_addr_index.get(&self.tex_addr).and_then(|slots| {
            slots.iter().copied().find(|&pos| {
                let entry = &self.upscaled_textures[pos];
                if entry.key != key || !key.palette_matches(&entry.palette, &self.clut) {
                    return false;
                }
                saw_same_key = true;
                let pages_match = track_pages
                    && entry.page_start == page_start
                    && entry.page_versions.len() == page_count
                    && entry.page_versions.iter().enumerate().all(|(i, &version)| {
                        version == mem.page_generation(page_start + i as u32 * 4096)
                    });
                refresh_page_versions = track_pages && !pages_match;
                if refresh_page_versions && entry.texture_bytes.is_empty() {
                    stale_slot = Some(pos);
                }
                pages_match || entry.texture_bytes == bytes
            })
        });
        if let Some(pos) = hit_pos {
            self.upscale_lru_tick += 1;
            let entry = &mut self.upscaled_textures[pos];
            entry.last_used = self.upscale_lru_tick;
            if refresh_page_versions {
                entry.page_start = page_start;
                entry.page_versions.resize(page_count, 0);
                for (i, version) in entry.page_versions.iter_mut().enumerate() {
                    *version = mem.page_generation(page_start + i as u32 * 4096);
                }
            }
            if self.in_execute_list {
                self.list_tex_cache.insert(key, Some(pos));
            }
            return Some(pos);
        }
        if saw_same_key {
            if self.tex_rewrites.len() > 2048 {
                self.tex_rewrites.clear();
            }
            let count = self.tex_rewrites.entry(rw_key).or_insert(0);
            *count = count.saturating_add(1);
        }

        let w = self.tex_width as usize;
        let h = self.tex_height as usize;
        let mut base = vec![0u32; w * h];
        let mut decoded_fast = false;
        if self.tex_swizzle
            && self.tex_format == 4
            && (w & 31) == 0
            && (h & 7) == 0
            && self.tex_buf_width >= self.tex_width
        {
            let row_bytes = (self.tex_buf_width as usize * 4) / 8;
            let blocks_per_row = (row_bytes / 16).max(1);
            let w_tiles = w / 32;
            let h_tiles = h / 8;
            let needed = ((h_tiles - 1) * blocks_per_row + (w_tiles - 1)) * 128 + 128;
            if bytes.len() >= needed {
                let mut lut = [0u32; 16];
                for n in 0..16u32 {
                    let ci = (((n >> self.clut_shift) & self.clut_mask) | self.clut_start) & 0xFF;
                    lut[n as usize] = self.clut[ci as usize];
                }
                for ty in 0..h_tiles {
                    for tx in 0..w_tiles {
                        let tile_base = (ty * blocks_per_row + tx) * 128;
                        for r in 0..8 {
                            let src = &bytes[tile_base + r * 16..tile_base + r * 16 + 16];
                            let dst = &mut base
                                [(ty * 8 + r) * w + tx * 32..(ty * 8 + r) * w + tx * 32 + 32];
                            for (bi, &b) in src.iter().enumerate() {
                                dst[bi * 2] = lut[(b & 0xF) as usize];
                                dst[bi * 2 + 1] = lut[(b >> 4) as usize];
                            }
                        }
                    }
                }
                decoded_fast = true;
            }
        } else if matches!(self.tex_format, 8..=10) {
            let block_bytes = if self.tex_format == 8 { 8 } else { 16 };
            let stride_blocks = self.tex_buf_width.max(self.tex_width).div_ceil(4) as usize;
            let blocks_x = w.div_ceil(4);
            let blocks_y = h.div_ceil(4);
            let mut block_texels = [0u32; 16];
            for by in 0..blocks_y {
                for bx in 0..blocks_x {
                    let off = (by * stride_blocks + bx) * block_bytes;
                    decode_dxt_block(
                        &bytes[off..off + block_bytes],
                        self.tex_format,
                        &mut block_texels,
                    );
                    let row_end = (by * 4 + 4).min(h);
                    let col_end = (bx * 4 + 4).min(w);
                    for y in by * 4..row_end {
                        let dst_row = &mut base[y * w..y * w + w];
                        let src_row = (y - by * 4) * 4;
                        for x in bx * 4..col_end {
                            dst_row[x] = block_texels[src_row + (x - bx * 4)];
                        }
                    }
                }
            }
            decoded_fast = true;
        } else if self.tex_swizzle
            && self.tex_format == 5
            && (w & 15) == 0
            && (h & 7) == 0
            && self.tex_buf_width >= self.tex_width
        {
            let row_bytes = (self.tex_buf_width as usize * 8) / 8;
            let blocks_per_row = (row_bytes / 16).max(1);
            let w_tiles = w / 16;
            let h_tiles = h / 8;
            let needed = ((h_tiles - 1) * blocks_per_row + (w_tiles - 1)) * 128 + 128;
            if bytes.len() >= needed {
                let mut lut = [0u32; 256];
                for n in 0..256u32 {
                    let ci = (((n >> self.clut_shift) & self.clut_mask) | self.clut_start) & 0xFF;
                    lut[n as usize] = self.clut[ci as usize];
                }
                for ty in 0..h_tiles {
                    for tx in 0..w_tiles {
                        let tile_base = (ty * blocks_per_row + tx) * 128;
                        for r in 0..8 {
                            let src = &bytes[tile_base + r * 16..tile_base + r * 16 + 16];
                            let dst = &mut base
                                [(ty * 8 + r) * w + tx * 16..(ty * 8 + r) * w + tx * 16 + 16];
                            for (bi, &b) in src.iter().enumerate() {
                                dst[bi] = lut[b as usize];
                            }
                        }
                    }
                }
                decoded_fast = true;
            }
        } else if matches!(self.tex_format, 8..=10) {
            let block_bytes = if self.tex_format == 8 { 8 } else { 16 };
            let stride_blocks = self.tex_buf_width.max(self.tex_width).div_ceil(4) as usize;
            let blocks_x = w.div_ceil(4);
            let blocks_y = h.div_ceil(4);
            let mut block_texels = [0u32; 16];
            for by in 0..blocks_y {
                for bx in 0..blocks_x {
                    let off = (by * stride_blocks + bx) * block_bytes;
                    decode_dxt_block(
                        &bytes[off..off + block_bytes],
                        self.tex_format,
                        &mut block_texels,
                    );
                    let row_end = (by * 4 + 4).min(h);
                    let col_end = (bx * 4 + 4).min(w);
                    for y in by * 4..row_end {
                        let dst_row = &mut base[y * w..y * w + w];
                        let src_row = (y - by * 4) * 4;
                        for x in bx * 4..col_end {
                            dst_row[x] = block_texels[src_row + (x - bx * 4)];
                        }
                    }
                }
            }
            decoded_fast = true;
        }
        if !decoded_fast {
            for v in 0..self.tex_height {
                let row_dst = &mut base[v as usize * w..(v as usize + 1) * w];
                for u in 0..self.tex_width {
                    row_dst[u as usize] = sample_texel(
                        mem,
                        &self.clut,
                        self.clut_shift,
                        self.clut_mask,
                        self.clut_start,
                        self.tex_addr,
                        self.tex_buf_width,
                        self.tex_format,
                        self.tex_swizzle,
                        u,
                        v,
                    );
                }
            }
        }
        let mut replacement = None;
        if self.texture_pack.is_some() || self.texture_dump.is_some() {
            let hash = crate::texture_pack::hash_rgba(w as u32, h as u32, &base);
            if let Some(dumper) = self.texture_dump.as_mut() {
                dumper.dump_once(hash, w as u32, h as u32, &base);
            }
            if let Some(pack) = self.texture_pack.as_ref() {
                replacement = pack.load(hash);
            }
        }
        let (up_w, up_h, mut pixels, entry_scale) = if let Some((rw, rh, rpix)) = replacement {
            let s = (rw / (w as u32).max(1)).max(1);
            (rw as usize, rh as usize, rpix, s)
        } else if tex_scale <= 1 {
            (w, h, base, 1)
        } else {
            let (uw, uh, upix) = crate::xbrz::scale_rgba(&base, w, h, tex_scale);
            (uw, uh, upix, tex_scale)
        };
        let uv_scale = [1.0 / w as f32, 1.0 / h as f32];
        if let Some(prompts) = &self.keyboard_prompts {
            if up_w == w * entry_scale as usize
                && up_h == h * entry_scale as usize
                && self.has_keyboard_atlas_format()
                && KeyboardPrompts::is_atlas(bytes)
            {
                prompts.paint_atlas(&mut pixels, entry_scale as usize);
            }
        }

        let entry_bytes = pixels.len() * 4 + if track_pages { 0 } else { bytes.len() };
        // Tracked generations never revert. Only reuse a stale slot when the
        // replacement image keeps the same buffer size and is not queued.
        let replace = stale_slot.filter(|&idx| {
            self.upscaled_textures[idx].pixels.len() == pixels.len()
                && !self.queued_batches.iter().any(|b| b.upscaled_idx == Some(idx))
        });
        while replace.is_none()
            && (self.tex_bytes_used + entry_bytes > self.texture_budget
                || self.upscaled_textures.len() >= 2048)
            && !self.upscaled_textures.is_empty()
        {
            // Mark queued textures once per eviction instead of scanning
            // every pending draw for every cache entry.
            self.scratch_queued.clear();
            self.scratch_queued.resize(self.upscaled_textures.len(), false);
            for batch in &self.queued_batches {
                if let Some(idx) = batch.upscaled_idx {
                    self.scratch_queued[idx] = true;
                }
            }
            let lru_unused = self
                .upscaled_textures
                .iter()
                .enumerate()
                .filter(|(idx, _)| !self.scratch_queued[*idx])
                .min_by_key(|(_, e)| e.last_used)
                .map(|(idx, _)| idx);
            let lru_idx = if let Some(idx) = lru_unused {
                idx
            } else {
                self.flush_queued_3d();
                let Some((idx, _)) = self
                    .upscaled_textures
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, e)| e.last_used)
                else {
                    break;
                };
                idx
            };
            let last_idx = self.upscaled_textures.len() - 1;
            let old = self.upscaled_textures.swap_remove(lru_idx);
            if let Some(gpu) = self.vulkan.as_mut() {
                gpu.retire_image(old.id);
            }
            self.tex_bytes_used = self
                .tex_bytes_used
                .saturating_sub(old.pixels.len() * 4 + old.texture_bytes.len());
            if let Some(slots) = self.tex_addr_index.get_mut(&old.key.addr) {
                slots.retain(|&s| s != lru_idx);
            }
            self.list_tex_cache.remove(&old.key);
            if lru_idx != last_idx {
                let moved_key = &self.upscaled_textures[lru_idx].key;
                if let Some(slots) = self.tex_addr_index.get_mut(&moved_key.addr) {
                    for slot in slots {
                        if *slot == last_idx {
                            *slot = lru_idx;
                        }
                    }
                }
                for cached in self.list_tex_cache.values_mut() {
                    if *cached == Some(last_idx) {
                        *cached = Some(lru_idx);
                    }
                }
                for batch in &mut self.queued_batches {
                    if batch.upscaled_idx == Some(last_idx) {
                        batch.upscaled_idx = Some(lru_idx);
                    }
                }
            }
        }
        let page_versions: Vec<u64> = if track_pages {
            (0..page_count)
                .map(|i| mem.page_generation(page_start + (i as u32) * 4096))
                .collect()
        } else {
            Vec::new()
        };
        self.upscale_lru_tick += 1;
        let tick = self.upscale_lru_tick;
        let entry = UpscaledTexture {
            id: tick,
            key: key.clone(),
            palette: self.clut,
            texture_bytes: if track_pages {
                Vec::new()
            } else {
                bytes.to_vec()
            },
            page_start,
            page_versions,
            scale: entry_scale,
            uv_scale,
            width: up_w as u32,
            height: up_h as u32,
            pixels: std::sync::Arc::new(pixels),
            last_used: tick,
        };
        let idx = if let Some(idx) = replace {
            let old = &mut self.upscaled_textures[idx];
            debug_assert_eq!(old.pixels.len(), entry.pixels.len());
            if let Some(gpu) = self.vulkan.as_mut() {
                gpu.retire_image(old.id);
            }
            *old = entry;
            idx
        } else {
            self.tex_bytes_used += entry_bytes;
            let idx = self.upscaled_textures.len();
            self.upscaled_textures.push(entry);
            self.tex_addr_index.entry(key.addr).or_default().push(idx);
            idx
        };
        if self.in_execute_list {
            self.list_tex_cache.insert(key, Some(idx));
        }
        Some(idx)
    }

    // Synthetic cache key outside the PSP address space. Use the ordinary
    // texture cache so eviction and Vulkan image retirement work unchanged.
    fn weapon_finish(&mut self) -> usize {
        const KEY: u32 = u32::MAX;
        self.upscale_lru_tick += 1;
        let tick = self.upscale_lru_tick;
        if let Some(&idx) = self
            .tex_addr_index
            .get(&KEY)
            .and_then(|slots| slots.first())
        {
            self.upscaled_textures[idx].last_used = tick;
            return idx;
        }
        let (pixels, height) = if let Some(rgba) = crate::charge_blade_visual::imported_texture() {
            let pixels = rgba.chunks_exact(4)
                .map(|p| u32::from_le_bytes([p[0], p[1], p[2], p[3]]))
                .collect::<Vec<_>>();
            (pixels, 256)
        } else {
            let mut seed = 0xdefacedu32;
            let mut noise = || {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 24) as i32
            };
            let mut pixels = Vec::with_capacity(128 * 128);
            for _ in 0..128 {
                let grain = noise() / 10;
                for _ in 0..128 {
                    let light = (169 + grain + noise() / 4) as u8;
                    pixels.push(u32::from_le_bytes([light, light, light, 255]));
                }
            }
            for _ in 0..165 {
                let x = noise() as usize;
                let y = noise() as usize;
                let len = 3 + noise() as usize % 19;
                for i in 0..len {
                    let index = ((y + i / 4) % 128) * 128 + (x + i) % 128;
                    pixels[index] = if i % 3 == 0 { 0xffaaaaaa } else { 0xfff8f8f8 };
                }
            }
            (pixels, 128)
        };
        let idx = self.upscaled_textures.len();
        self.tex_bytes_used += pixels.len() * 4;
        self.upscaled_textures.push(UpscaledTexture {
            id: tick,
            key: TextureCacheKey {
                addr: KEY,
                buf_width: 128,
                format: 3,
                width: 128,
                height,
                swizzle: false,
                tex_scale: 1,
                clut_shift: 0,
                clut_mask: 0,
                clut_start: 0,
            },
            palette: [0; 256],
            texture_bytes: Vec::new(),
            page_start: 0,
            page_versions: Vec::new(),
            scale: 1,
            uv_scale: [1. / 128., 1. / height as f32],
            width: 128,
            height,
            pixels: std::sync::Arc::new(pixels),
            last_used: tick,
        });
        self.tex_addr_index.entry(KEY).or_default().push(idx);
        idx
    }

    fn emit_charge_blade(&mut self, mut pass: ScenePass) {
        if self.cb_drawn || !self.buffered_rendering {
            return;
        }
        let Some((mut visual, time)) = self.charge_blade_visual else {
            return;
        };
        self.cb_drawn = true;
        if !self.queued_tris.is_empty() && self.queued_target != Some((pass.fb_key, pass.z_key)) {
            self.flush_queued_3d();
        }
        // The actor transform is sampled at draw time. Sheathed geometry
        // additionally follows the spine, whose bind origin is at the hips.
        {
            let chest = pass.chest;
            let mut model = pass.hunter_world;
            visual.hunter_yaw = Some(0.);
            visual.hunter_pos = [0.;3];
            if !visual.drawn {
                model = mul_proj_affine(&model, &chest);
                visual.hunter_pos[1] = -100.;
            }
            pass.cam.view_mtx = mul_proj_affine(&pass.cam.view_mtx, &model);
        }
        let (opaque, translucent) =
            crate::charge_blade_visual::build_scene_triangles(visual, &pass.cam, time);
        if opaque.is_empty() && translucent.is_empty() {
            return;
        }
        let vp_mtx = mul_proj_affine(&pass.cam.proj_mtx, &pass.cam.view_mtx);
        let min_zf = pass.min_z as f32;
        let max_zf = pass.max_z as f32;
        let scale = self.resolution_scale as i32;
        self.queued_target = Some((pass.fb_key, pass.z_key));

        let finish = self.weapon_finish();
        let capturing = self.vulkan.as_ref().is_some_and(|gpu| gpu.capturing());
        let mut push_group = |tris: &[crate::charge_blade_visual::WorldTri],
                              z_write: bool,
                              a_blend: bool| {
            if tris.is_empty() {
                return;
            }
            let state = Draw3DState {
                world: true,
                use_tex: z_write,
                upscaled_idx: z_write.then_some(finish),
                color_write: true,
                z_en: true,
                z_func: pass.z_func,
                z_write,
                a_test: false,
                a_test_func: 7,
                a_test_ref: 0,
                a_test_mask: 0xFF,
                a_blend,
                blend_mode: 0x0000_0032,
                blend_sfix: 0x00FF_FFFF,
                blend_dfix: 0x00FF_FFFF,
                tex_func: 0,
                tex_filter: 0,
                clamp_u: false,
                clamp_v: false,
                min_zi: pass.min_z,
                max_zi: pass.max_z,
                scissor: [0, 0, 479, 271],
            };
            let batch_idx = if self.queued_batches.last() == Some(&state) {
                self.queued_batches.len() - 1
            } else {
                self.queued_batches.push(state);
                self.queued_batches.len() - 1
            };
            for (index, tri) in tris.iter().enumerate() {
                let project = |i:usize| -> Option<Vertex3D> {
                    let p=tri.v[i];
                    let cx = vp_mtx[0] * p[0] + vp_mtx[4] * p[1] + vp_mtx[8] * p[2] + vp_mtx[12];
                    let cy = vp_mtx[1] * p[0] + vp_mtx[5] * p[1] + vp_mtx[9] * p[2] + vp_mtx[13];
                    let cz = vp_mtx[2] * p[0] + vp_mtx[6] * p[1] + vp_mtx[10] * p[2] + vp_mtx[14];
                    let cw = vp_mtx[3] * p[0] + vp_mtx[7] * p[1] + vp_mtx[11] * p[2] + vp_mtx[15];
                    if !cw.is_finite() || cw <= 1e-4 {
                        return None;
                    }
                    let inv_w = 1.0 / cw;
                    let sx = (cx * inv_w) * pass.cam.vp_xscale + pass.cam.vp_xoffset;
                    let sy = (cy * inv_w) * pass.cam.vp_yscale + pass.cam.vp_yoffset;
                    let sz = ((cz * inv_w) * pass.vp_zscale + pass.vp_zoffset).clamp(min_zf, max_zf);
                    if !sx.is_finite() || !sy.is_finite() || !sz.is_finite() {
                        return None;
                    }
                    Some(Vertex3D {
                        sx,
                        sy,
                        sz,
                        inv_w,
                        u: tri.uv[i][0],
                        v: tri.uv[i][1],
                        col: tri.col,
                    })
                };
                let (Some(v0), Some(v1), Some(v2)) =
                    (project(0), project(1), project(2))
                else {
                    continue;
                };
                let min_x = (v0.sx.min(v1.sx).min(v2.sx).floor() as i32).max(0);
                let max_x = (v0.sx.max(v1.sx).max(v2.sx).ceil() as i32).min(479);
                let min_y = (v0.sy.min(v1.sy).min(v2.sy).floor() as i32).max(0);
                let max_y = (v0.sy.max(v1.sy).max(v2.sy).ceil() as i32).min(271);
                if min_x > max_x || min_y > max_y {
                    continue;
                }
                let area = edge(v0.sx, v0.sy, v1.sx, v1.sy, v2.sx, v2.sy);
                if area.abs() < 1e-4 {
                    continue;
                }
                self.queued_tris.push(QueuedTriangle {
                    v0,
                    v1,
                    v2,
                    min_x,
                    max_x,
                    sy0: min_y * scale,
                    sy1: (max_y + 1) * scale - 1,
                    inv_area: 1.0 / area,
                    batch_idx,
                    // Use the mesh index before clipping, so interpolated frames
                    // track the same surface as the hunter turns.
                    motion_key: (capturing && z_write).then_some(
                        MotionKey::World(0xcb00_0000_0000_0000 | index as u64)
                    ),
                });
            }
        };

        push_group(&opaque, true, false);
        push_group(&translucent, false, true);
    }

    fn flush_queued_3d(&mut self) {
        if self.queued_tris.is_empty() {
            self.queued_batches.clear();
            return;
        }
        let Some((fb_key, z_key)) = self.queued_target else {
            self.queued_tris.clear();
            self.queued_batches.clear();
            return;
        };
        let scale = self.resolution_scale as usize;
        let width = 480 * scale;
        let total_rows = 272 * scale;
        let Some(mut surface) = self.scaled_surfaces.remove(&fb_key) else {
            self.queued_tris.clear();
            self.queued_batches.clear();
            return;
        };
        let depth_len = width * total_rows;
        let mut depth = self
            .scaled_depths
            .remove(&z_key)
            .unwrap_or_else(|| vec![0xFFFF; depth_len]);

        if let Some(gpu) = self.vulkan.as_mut() {
            if self
                .queued_batches
                .iter()
                .all(vulkan_raster::AsyncVulkan::supports_state)
            {
                self.scratch_tex_remap.clear();
                self.scratch_tex_remap
                    .resize(self.upscaled_textures.len(), None);
                let mut tex_packets: Vec<vulkan_raster::TexPacket> = Vec::new();
                for batch in &mut self.queued_batches {
                    if let Some(slot) = batch.upscaled_idx {
                        let mapped = if let Some(idx) = self.scratch_tex_remap[slot] {
                            idx
                        } else {
                            let tex = &self.upscaled_textures[slot];
                            let idx = tex_packets.len();
                            tex_packets.push(vulkan_raster::TexPacket {
                                id: tex.id,
                                uv_scale: tex.uv_scale,
                                width: tex.width,
                                height: tex.height,
                                pixels: std::sync::Arc::clone(&tex.pixels),
                            });
                            self.scratch_tex_remap[slot] = Some(idx);
                            idx
                        };
                        batch.upscaled_idx = Some(mapped);
                    }
                }
                if gpu.can_draw_async(fb_key, z_key, scale) {
                    let (mut next_tris, mut next_batches) = gpu.take_recycled_arenas();
                    next_tris.clear();
                    next_batches.clear();
                    let tris = std::mem::replace(&mut self.queued_tris, next_tris);
                    let batches = std::mem::replace(&mut self.queued_batches, next_batches);
                    if gpu.submit_draw_async(scale, fb_key, z_key, tris, batches, tex_packets) {
                        self.scaled_depths.insert(z_key, depth);
                        self.scaled_surfaces.insert(fb_key, surface);
                        return;
                    }
                } else {
                    let tris = std::mem::take(&mut self.queued_tris);
                    let batches = std::mem::take(&mut self.queued_batches);
                    let orig_pixels = std::mem::take(&mut surface.pixels);
                    let (mut tris, mut batches, ret_pixels, ret_depth, ok) = gpu.draw_sync(
                        scale,
                        fb_key,
                        z_key,
                        tris,
                        batches,
                        tex_packets,
                        orig_pixels,
                        depth,
                    );
                    surface.pixels = ret_pixels;
                    depth = ret_depth;
                    if ok {
                        tris.clear();
                        batches.clear();
                        self.queued_tris = tris;
                        self.queued_batches = batches;
                        self.scaled_depths.insert(z_key, depth);
                        self.scaled_surfaces.insert(fb_key, surface);
                        return;
                    }
                    // Restore original texture indices if sync draw failed before software fallback.
                    for batch in &mut batches {
                        if let Some(mapped) = batch.upscaled_idx {
                            if let Some((orig, _)) = self
                                .scratch_tex_remap
                                .iter()
                                .enumerate()
                                .find(|(_, &m)| m == Some(mapped))
                            {
                                batch.upscaled_idx = Some(orig);
                            }
                        }
                    }
                    self.queued_tris = tris;
                    self.queued_batches = batches;
                }
            }
            gpu.readback_color(fb_key, &mut surface.pixels, false);
            gpu.readback_depth(z_key, &mut depth, false);
            // Offscreen motion references have no software raster span.
            self.queued_tris
                .retain(|tri| tri.min_x <= tri.max_x && tri.sy0 <= tri.sy1);
        }
        let est_px: u64 = self
            .queued_tris
            .iter()
            .map(|t| (t.sy1 - t.sy0 + 1) as u64 * ((t.max_x - t.min_x + 1) as u64 * scale as u64))
            .sum::<u64>()
            / 2;
        static RASTER_POOL: std::sync::OnceLock<Option<rayon::ThreadPool>> =
            std::sync::OnceLock::new();
        let pool = (est_px >= 65_536)
            .then(|| {
                RASTER_POOL
                    .get_or_init(|| {
                        let workers = std::thread::available_parallelism().ok()?.get().min(8);
                        if workers <= 1 {
                            return None;
                        }
                        rayon::ThreadPoolBuilder::new()
                            .num_threads(workers)
                            .build()
                            .ok()
                    })
                    .as_ref()
            })
            .flatten();

        let batches = &self.queued_batches;
        let tris = &self.queued_tris;
        let upscaled_textures = &self.upscaled_textures;
        let scale_i32 = scale as i32;

        if let Some(pool) = pool {
            use rayon::prelude::*;
            // Smaller bands let idle workers help when effects cover only part of the screen.
            let band_rows = total_rows.div_ceil(pool.current_num_threads() * 2);
            let chunk_len = band_rows * width;
            pool.install(|| {
                surface
                    .pixels
                    .par_chunks_mut(chunk_len)
                    .zip(depth.par_chunks_mut(chunk_len))
                    .enumerate()
                    .for_each(|(band, (pixels, depth))| {
                        let band_y0 = (band * band_rows) as i32;
                        let band_y1 = band_y0 + (pixels.len() / width) as i32 - 1;
                        for tri in tris {
                            if tri.sy1 < band_y0 || tri.sy0 > band_y1 {
                                continue;
                            }
                            let state = &batches[tri.batch_idx];
                            let tex = state.upscaled_idx.map(|i| &upscaled_textures[i]);
                            raster_tri_scaled_band(
                                state, tri, scale_i32, band_y0, band_y1, tex, None, pixels, depth,
                            );
                        }
                    });
            });
        } else {
            let band_y0 = 0i32;
            let band_y1 = total_rows as i32 - 1;
            for tri in tris {
                let state = &batches[tri.batch_idx];
                let up_tex = state.upscaled_idx.map(|i| &upscaled_textures[i]);
                raster_tri_scaled_band(
                    state,
                    tri,
                    scale_i32,
                    band_y0,
                    band_y1,
                    up_tex,
                    None,
                    &mut surface.pixels,
                    &mut depth,
                );
            }
        }

        self.scaled_depths.insert(z_key, depth);
        self.scaled_surfaces.insert(fb_key, surface);
        self.queued_tris.clear();
        self.queued_batches.clear();
    }

    fn push_queued_quad(
        &mut self,
        state: Draw3DState,
        rect: [f32; 4],
        uv: [f32; 4],
        sz: f32,
        col: u32,
        motion_key: Option<u64>,
    ) {
        let [x0, y0, x1, y1] = rect;
        let [u0, v0, u1, v1] = uv;
        let area = (x1 - x0) * (y1 - y0);
        if area.abs() < 1e-4 {
            return;
        }
        let batch_idx = if self.queued_batches.last() == Some(&state) {
            self.queued_batches.len() - 1
        } else {
            self.queued_batches.push(state);
            self.queued_batches.len() - 1
        };
        let scale = self.resolution_scale as i32;
        let min_x = x0 as i32;
        let max_x = x1 as i32;
        let sy0 = (y0 as i32) * scale;
        let sy1 = (y1 as i32) * scale - 1;
        let inv_area = 1.0 / area;
        let tl = Vertex3D {
            sx: x0,
            sy: y0,
            sz,
            inv_w: 1.0,
            u: u0,
            v: v0,
            col,
        };
        let tr = Vertex3D {
            sx: x1,
            sy: y0,
            sz,
            inv_w: 1.0,
            u: u1,
            v: v0,
            col,
        };
        let bl = Vertex3D {
            sx: x0,
            sy: y1,
            sz,
            inv_w: 1.0,
            u: u0,
            v: v1,
            col,
        };
        let br = Vertex3D {
            sx: x1,
            sy: y1,
            sz,
            inv_w: 1.0,
            u: u1,
            v: v1,
            col,
        };
        self.queued_tris.push(QueuedTriangle {
            v0: tl,
            v1: tr,
            v2: bl,
            min_x,
            max_x,
            sy0,
            sy1,
            inv_area: -inv_area,
            batch_idx,
            motion_key: motion_key.map(MotionKey::Screen),
        });
        self.queued_tris.push(QueuedTriangle {
            v0: tr,
            v1: br,
            v2: bl,
            min_x,
            max_x,
            sy0,
            sy1,
            inv_area: -inv_area,
            batch_idx,
            motion_key: motion_key.map(|key| MotionKey::Screen(key.wrapping_add(1))),
        });
    }
}

struct GeTexFallback<'a> {
    mem: &'a PspMemory,
    tex_addr: u32,
    tex_width: u32,
    tex_height: u32,
    tex_buf_width: u32,
    tex_format: u32,
    tex_swizzle: bool,
    clut: &'a [u32; 256],
    clut_shift: u32,
    clut_mask: u32,
    clut_start: u32,
}

impl GeTexFallback<'_> {
    #[inline]
    fn sample(&self, u: i32, v: i32, clamp_u: bool, clamp_v: bool) -> u32 {
        sample_texel(
            self.mem,
            self.clut,
            self.clut_shift,
            self.clut_mask,
            self.clut_start,
            self.tex_addr,
            self.tex_buf_width,
            self.tex_format,
            self.tex_swizzle,
            texture_coordinate(u, self.tex_width, clamp_u),
            texture_coordinate(v, self.tex_height, clamp_v),
        )
    }
}

fn use_linear_texture_filter(filter: u32, [a, b, c]: [Vertex3D; 3], screen_step: f32) -> bool {
    let min_linear = filter & 1 != 0;
    let mag_linear = filter & 0x100 != 0;
    if min_linear == mag_linear {
        return min_linear;
    }
    let du = |b: f32, c: f32, x: f32, y: f32| ((b * x - c * y) * screen_step).abs();
    let minifying = du(b.u - a.u, c.u - a.u, c.sy - a.sy, b.sy - a.sy) > 1.0
        || du(b.v - a.v, c.v - a.v, c.sy - a.sy, b.sy - a.sy) > 1.0
        || du(b.u - a.u, c.u - a.u, c.sx - a.sx, b.sx - a.sx) > 1.0
        || du(b.v - a.v, c.v - a.v, c.sx - a.sx, b.sx - a.sx) > 1.0;
    if minifying {
        min_linear
    } else {
        mag_linear
    }
}

#[inline]
fn sample_bilinear(u: i32, v: i32, sample: impl Fn(i32, i32) -> u32) -> u32 {
    // Linear filtering blends around texel centers, including at wrap seams.
    let u = u.saturating_sub(0x8000);
    let v = v.saturating_sub(0x8000);
    let x = u >> 16;
    let y = v >> 16;
    let fx = ((u >> 8) & 255) as u32;
    let fy = ((v >> 8) & 255) as u32;
    let top = lerp_texel(sample(x, y), sample(x + 1, y), fx);
    let bottom = lerp_texel(sample(x, y + 1), sample(x + 1, y + 1), fx);
    lerp_texel(top, bottom, fy)
}

#[inline]
fn lerp_texel(a: u32, b: u32, t: u32) -> u32 {
    let packed = |a: u32, b: u32| {
        (((a & 0x00ff_00ff) * (256 - t) + (b & 0x00ff_00ff) * t + 0x0080_0080) >> 8) & 0x00ff_00ff
    };
    packed(a, b) | packed(a >> 8, b >> 8) << 8
}

fn raster_tri_scaled_band(
    state: &Draw3DState,
    tri: &QueuedTriangle,
    scale: i32,
    band_y0: i32,
    band_y1: i32,
    upscaled_tex: Option<&UpscaledTexture>,
    tex_fallback: Option<&GeTexFallback<'_>>,
    pixels: &mut [u32],
    depth: &mut [u16],
) {
    let sy0 = tri.sy0.max(band_y0);
    let sy1 = tri.sy1.min(band_y1);
    if sy0 > sy1 {
        return;
    }
    let (v0, v1, v2) = (tri.v0, tri.v1, tri.v2);
    let inv_area = tri.inv_area;
    let uniform_col = v0.col == v1.col && v1.col == v2.col;
    let perspective_uv = (v0.inv_w - v1.inv_w).abs() > 1e-6 || (v1.inv_w - v2.inv_w).abs() > 1e-6;
    let u0w = v0.u * v0.inv_w;
    let u1w = v1.u * v1.inv_w;
    let u2w = v2.u * v2.inv_w;
    let v0w = v0.v * v0.inv_w;
    let v1w = v1.v * v1.inv_w;
    let v2w = v2.v * v2.inv_w;

    let inv_scale = 1.0 / scale as f32;
    let tex_scale = upscaled_tex.map(|t| t.scale as f32).unwrap_or(1.0);
    let width = 480 * scale as usize;
    let sx0 = tri.min_x * scale;
    let sx1 = (tri.max_x + 1) * scale - 1;
    let max_k = sx1 - sx0;
    let step = inv_area * inv_scale;
    let dw_dx = [
        (v2.sy - v1.sy) * step,
        (v0.sy - v2.sy) * step,
        (v1.sy - v0.sy) * step,
    ];
    let dw_dy = [
        -(v2.sx - v1.sx) * step,
        -(v0.sx - v2.sx) * step,
        -(v1.sx - v0.sx) * step,
    ];
    let dz_dx = dw_dx[0] * v0.sz + dw_dx[1] * v1.sz + dw_dx[2] * v2.sz;
    let dpw_dx = dw_dx[0] * v0.inv_w + dw_dx[1] * v1.inv_w + dw_dx[2] * v2.inv_w;
    let dpu_dx = dw_dx[0] * u0w + dw_dx[1] * u1w + dw_dx[2] * u2w;
    let dpv_dx = dw_dx[0] * v0w + dw_dx[1] * v1w + dw_dx[2] * v2w;
    let px0 = (sx0 as f32 + 0.5) * inv_scale;
    let py0 = (sy0 as f32 + 0.5) * inv_scale;
    let mut w_row = [
        edge(v1.sx, v1.sy, v2.sx, v2.sy, px0, py0) * inv_area,
        edge(v2.sx, v2.sy, v0.sx, v0.sy, px0, py0) * inv_area,
        edge(v0.sx, v0.sy, v1.sx, v1.sy, px0, py0) * inv_area,
    ];
    let c0 = [
        (v0.col & 0xFF) as f32,
        ((v0.col >> 8) & 0xFF) as f32,
        ((v0.col >> 16) & 0xFF) as f32,
        ((v0.col >> 24) & 0xFF) as f32,
    ];
    let c1 = [
        (v1.col & 0xFF) as f32,
        ((v1.col >> 8) & 0xFF) as f32,
        ((v1.col >> 16) & 0xFF) as f32,
        ((v1.col >> 24) & 0xFF) as f32,
    ];
    let c2 = [
        (v2.col & 0xFF) as f32,
        ((v2.col >> 8) & 0xFF) as f32,
        ((v2.col >> 16) & 0xFF) as f32,
        ((v2.col >> 24) & 0xFF) as f32,
    ];
    let dc_dx = if uniform_col {
        [0; 4]
    } else {
        [
            ((dw_dx[0] * c0[0] + dw_dx[1] * c1[0] + dw_dx[2] * c2[0]) * 65536.0) as i32,
            ((dw_dx[0] * c0[1] + dw_dx[1] * c1[1] + dw_dx[2] * c2[1]) * 65536.0) as i32,
            ((dw_dx[0] * c0[2] + dw_dx[1] * c1[2] + dw_dx[2] * c2[2]) * 65536.0) as i32,
            ((dw_dx[0] * c0[3] + dw_dx[1] * c1[3] + dw_dx[2] * c2[3]) * 65536.0) as i32,
        ]
    };
    let env = ScaledSpanEnv {
        tex_fallback,
        v0,
        v1,
        v2,
        u0w,
        u1w,
        u2w,
        v0w,
        v1w,
        v2w,
        c0,
        c1,
        c2,
        dc_dx,
        dw_dx,
        dw_dy,
        dz_fp: (dz_dx as f64 * 65536.0) as i64,
        dpw_dx,
        dpu_dx,
        dpv_dx,
        perspective_uv,
        z_en: state.z_en,
        z_func: state.z_func,
        z_write: state.z_write,
        a_test: state.a_test,
        a_test_func: state.a_test_func,
        a_test_ref: state.a_test_ref,
        a_test_mask: state.a_test_mask,
        a_blend: state.a_blend,
        blend_mode: state.blend_mode,
        blend_sfix: state.blend_sfix,
        blend_dfix: state.blend_dfix,
        tex_func: state.tex_func,
        linear_texture: use_linear_texture_filter(state.tex_filter, [v0, v1, v2], step),
        tex_scale,
        upscaled_tex,
        clamp_u: state.clamp_u,
        clamp_v: state.clamp_v,
        min_zi: state.min_zi,
        max_zi: state.max_zi,
        width,
        sx0,
        max_k,
        sy0,
        sy1,
        band_y0,
    };
    let pot_tex = state.use_tex
        && upscaled_tex.is_some_and(|t| t.width.is_power_of_two() && t.height.is_power_of_two());
    let simple_blend = !state.a_blend || state.blend_mode == 0x32;
    match (state.use_tex, uniform_col, simple_blend, pot_tex) {
        (true, true, true, true) => {
            raster_scaled_rows::<true, true, true, true>(&env, pixels, depth, &mut w_row)
        }
        (true, false, true, true) => {
            raster_scaled_rows::<true, false, true, true>(&env, pixels, depth, &mut w_row)
        }
        (true, true, false, true) => {
            raster_scaled_rows::<true, true, false, true>(&env, pixels, depth, &mut w_row)
        }
        (true, false, false, true) => {
            raster_scaled_rows::<true, false, false, true>(&env, pixels, depth, &mut w_row)
        }
        (true, true, true, false) => {
            raster_scaled_rows::<true, true, true, false>(&env, pixels, depth, &mut w_row)
        }
        (true, false, true, false) => {
            raster_scaled_rows::<true, false, true, false>(&env, pixels, depth, &mut w_row)
        }
        (true, true, false, false) => {
            raster_scaled_rows::<true, true, false, false>(&env, pixels, depth, &mut w_row)
        }
        (true, false, false, false) => {
            raster_scaled_rows::<true, false, false, false>(&env, pixels, depth, &mut w_row)
        }
        (false, true, true, _) => {
            raster_scaled_rows::<false, true, true, false>(&env, pixels, depth, &mut w_row)
        }
        (false, false, true, _) => {
            raster_scaled_rows::<false, false, true, false>(&env, pixels, depth, &mut w_row)
        }
        (false, true, false, _) => {
            raster_scaled_rows::<false, true, false, false>(&env, pixels, depth, &mut w_row)
        }
        (false, false, false, _) => {
            raster_scaled_rows::<false, false, false, false>(&env, pixels, depth, &mut w_row)
        }
    }
}

struct ScaledSpanEnv<'a> {
    tex_fallback: Option<&'a GeTexFallback<'a>>,
    v0: Vertex3D,
    v1: Vertex3D,
    v2: Vertex3D,
    u0w: f32,
    u1w: f32,
    u2w: f32,
    v0w: f32,
    v1w: f32,
    v2w: f32,
    c0: [f32; 4],
    c1: [f32; 4],
    c2: [f32; 4],
    dc_dx: [i32; 4],
    dw_dx: [f32; 3],
    dw_dy: [f32; 3],
    dz_fp: i64,
    dpw_dx: f32,
    dpu_dx: f32,
    dpv_dx: f32,
    perspective_uv: bool,
    z_en: bool,
    z_func: u32,
    z_write: bool,
    a_test: bool,
    a_test_func: u32,
    a_test_ref: u32,
    a_test_mask: u32,
    a_blend: bool,
    blend_mode: u32,
    blend_sfix: u32,
    blend_dfix: u32,
    tex_func: u32,
    linear_texture: bool,
    tex_scale: f32,
    upscaled_tex: Option<&'a UpscaledTexture>,
    clamp_u: bool,
    clamp_v: bool,
    min_zi: i32,
    max_zi: i32,
    width: usize,
    sx0: i32,
    max_k: i32,
    sy0: i32,
    sy1: i32,
    band_y0: i32,
}

#[allow(unused)]
fn raster_scaled_rows<
    const USE_TEX: bool,
    const UNIFORM_COL: bool,
    const SIMPLE_BLEND: bool,
    const POT_TEX: bool,
>(
    env: &ScaledSpanEnv<'_>,
    pixels: &mut [u32],
    depth: &mut [u16],
    w_row: &mut [f32; 3],
) {
    let (tex_pixels, w_mask, h_mask, w_shift) = if POT_TEX {
        let t = env.upscaled_tex.expect("pot texture present");
        let len = (t.width * t.height) as usize;
        assert!(t.pixels.len() >= len);
        (
            &t.pixels[..len],
            t.width - 1,
            t.height - 1,
            t.width.trailing_zeros(),
        )
    } else {
        (&[][..], 0, 0, 0)
    };
    let clamp_u = env.clamp_u;
    let clamp_v = env.clamp_v;
    let tex_func = env.tex_func;
    let tex_scale = env.tex_scale;
    let z_en = env.z_en;
    let z_func = env.z_func;
    let z_write = env.z_write;
    let a_test = env.a_test;
    let a_blend = env.a_blend;
    let blend_mode = env.blend_mode;
    let blend_sfix = env.blend_sfix;
    let blend_dfix = env.blend_dfix;
    let min_zi = env.min_zi;
    let max_zi = env.max_zi;
    let dw_dx = env.dw_dx;
    let dw_dy = env.dw_dy;
    let neg_inv_dx = dw_dx.map(|d| if d.abs() > 1e-7 { -1.0 / d } else { 0.0 });

    for y in env.sy0..=env.sy1 {
        let mut k0 = 0i32;
        let mut k1 = env.max_k;
        let mut valid = true;
        for i in 0..3 {
            let d = dw_dx[i];
            let w = w_row[i];
            // Leave a pixel of slack for rounding. Coverage is checked below.
            if d > 1e-7 {
                let k = ((w * neg_inv_dx[i]) as i32).saturating_sub(2);
                if k > k0 {
                    k0 = k;
                }
            } else if d < -1e-7 {
                let k = ((w * neg_inv_dx[i]) as i32).saturating_add(2);
                if k < k1 {
                    k1 = k;
                }
            } else if w < -1e-5 {
                valid = false;
                break;
            }
        }
        if valid && k0 <= k1 {
            while k0 <= k1 {
                let fk = k0 as f32;
                if w_row[0] + fk * dw_dx[0] >= 0.0
                    && w_row[1] + fk * dw_dx[1] >= 0.0
                    && w_row[2] + fk * dw_dx[2] >= 0.0
                {
                    break;
                }
                k0 += 1;
            }
            while k1 >= k0 {
                let fk = k1 as f32;
                if w_row[0] + fk * dw_dx[0] >= 0.0
                    && w_row[1] + fk * dw_dx[1] >= 0.0
                    && w_row[2] + fk * dw_dx[2] >= 0.0
                {
                    break;
                }
                k1 -= 1;
            }
            if k0 <= k1 {
                let fk = k0 as f32;
                let w0 = w_row[0] + fk * dw_dx[0];
                let w1 = w_row[1] + fk * dw_dx[1];
                let w2 = w_row[2] + fk * dw_dx[2];
                let mut z_fp = ((w0 as f64 * env.v0.sz as f64
                    + w1 as f64 * env.v1.sz as f64
                    + w2 as f64 * env.v2.sz as f64)
                    * 65536.0
                    + 32768.0) as i64;
                let (mut r_fp, mut g_fp, mut b_fp, mut a_fp) = if UNIFORM_COL {
                    (0, 0, 0, 0)
                } else {
                    (
                        ((w0 * env.c0[0] + w1 * env.c1[0] + w2 * env.c2[0]) * 65536.0 + 32768.0)
                            as i32,
                        ((w0 * env.c0[1] + w1 * env.c1[1] + w2 * env.c2[1]) * 65536.0 + 32768.0)
                            as i32,
                        ((w0 * env.c0[2] + w1 * env.c1[2] + w2 * env.c2[2]) * 65536.0 + 32768.0)
                            as i32,
                        ((w0 * env.c0[3] + w1 * env.c1[3] + w2 * env.c2[3]) * 65536.0 + 32768.0)
                            as i32,
                    )
                };
                let mut pw_cur = w0 * env.v0.inv_w + w1 * env.v1.inv_w + w2 * env.v2.inv_w;
                let mut pu_cur = w0 * env.u0w + w1 * env.u1w + w2 * env.u2w;
                let mut pv_cur = w0 * env.v0w + w1 * env.v1w + w2 * env.v2w;
                let span_len = (k1 - k0 + 1) as usize;
                let row_start = (y - env.band_y0) as usize * env.width + (env.sx0 + k0) as usize;
                let row_pixels = &mut pixels[row_start..row_start + span_len];
                let row_depth = &mut depth[row_start..row_start + span_len];

                let mut step_k = 0usize;
                while step_k < span_len {
                    let chunk = (span_len - step_k).min(16);
                    let (mut u_step, mut v_step, du, dv) = if USE_TEX {
                        let inv0 = if pw_cur > 0.0 { 1.0 / pw_cur } else { 1.0 };
                        let u_start = pu_cur * inv0;
                        let v_start = pv_cur * inv0;
                        if chunk > 1 && env.perspective_uv {
                            let fc = (chunk - 1) as f32;
                            let pw_end = pw_cur + fc * env.dpw_dx;
                            let inv1 = if pw_end > 0.0 { 1.0 / pw_end } else { inv0 };
                            let u_end = (pu_cur + fc * env.dpu_dx) * inv1;
                            let v_end = (pv_cur + fc * env.dpv_dx) * inv1;
                            let inv_c = 1.0 / fc;
                            (
                                u_start,
                                v_start,
                                (u_end - u_start) * inv_c,
                                (v_end - v_start) * inv_c,
                            )
                        } else if env.perspective_uv {
                            (u_start, v_start, 0.0, 0.0)
                        } else {
                            (u_start, v_start, env.dpu_dx * inv0, env.dpv_dx * inv0)
                        }
                    } else {
                        (0.0, 0.0, 0.0, 0.0)
                    };

                    let use_fp_uv = if POT_TEX {
                        let u0s = u_step * tex_scale;
                        let dus = du * tex_scale;
                        let u1s = u0s + (chunk - 1) as f32 * dus;
                        let v0s = v_step * tex_scale;
                        let dvs = dv * tex_scale;
                        let v1s = v0s + (chunk - 1) as f32 * dvs;
                        u0s >= 0.0
                            && u1s >= 0.0
                            && v0s >= 0.0
                            && v1s >= 0.0
                            && u0s < 32768.0
                            && u1s < 32768.0
                            && v0s < 32768.0
                            && v1s < 32768.0
                    } else {
                        false
                    };
                    let (mut u_fx, mut v_fx, du_fx, dv_fx) = if use_fp_uv {
                        (
                            (u_step * tex_scale * 65536.0) as i32,
                            (v_step * tex_scale * 65536.0) as i32,
                            (du * tex_scale * 65536.0) as i32,
                            (dv * tex_scale * 65536.0) as i32,
                        )
                    } else {
                        (0, 0, 0, 0)
                    };

                    for i in 0..chunk {
                        let idx = step_k + i;
                        let pz = ((z_fp >> 16) as i32).clamp(min_zi, max_zi) as u16;
                        if !z_en || z_test_pass(pz, row_depth[idx], z_func) {
                            let vert_col = if UNIFORM_COL {
                                env.v0.col
                            } else {
                                let r = ((r_fp >> 16).clamp(0, 255)) as u32;
                                let g = ((g_fp >> 16).clamp(0, 255)) as u32;
                                let b = ((b_fp >> 16).clamp(0, 255)) as u32;
                                let a = ((a_fp >> 16).clamp(0, 255)) as u32;
                                (a << 24) | (b << 16) | (g << 8) | r
                            };
                            let src = if USE_TEX {
                                let texel = if env.linear_texture {
                                    let (u, v) = if use_fp_uv {
                                        (u_fx, v_fx)
                                    } else {
                                        (
                                            (u_step * tex_scale * 65536.0).floor() as i32,
                                            (v_step * tex_scale * 65536.0).floor() as i32,
                                        )
                                    };
                                    if POT_TEX {
                                        sample_bilinear(u, v, |u, v| {
                                            let x = if clamp_u {
                                                (u.max(0) as u32).min(w_mask)
                                            } else {
                                                u as u32 & w_mask
                                            };
                                            let y = if clamp_v {
                                                (v.max(0) as u32).min(h_mask)
                                            } else {
                                                v as u32 & h_mask
                                            };
                                            tex_pixels[((y << w_shift) | x) as usize]
                                        })
                                    } else if let Some(tex) = env.upscaled_tex {
                                        sample_bilinear(u, v, |x, y| {
                                            sample_upscaled_coords(tex, x, y, clamp_u, clamp_v)
                                        })
                                    } else if let Some(fb) = env.tex_fallback {
                                        sample_bilinear(u, v, |x, y| {
                                            fb.sample(x, y, clamp_u, clamp_v)
                                        })
                                    } else {
                                        0xffff_ffff
                                    }
                                } else if POT_TEX {
                                    let (tu, tv) = if use_fp_uv {
                                        (u_fx >> 16, v_fx >> 16)
                                    } else {
                                        (
                                            (u_step * tex_scale).floor() as i32,
                                            (v_step * tex_scale).floor() as i32,
                                        )
                                    };
                                    let u = if clamp_u {
                                        (tu.max(0) as u32).min(w_mask)
                                    } else {
                                        tu as u32 & w_mask
                                    };
                                    let v = if clamp_v {
                                        (tv.max(0) as u32).min(h_mask)
                                    } else {
                                        tv as u32 & h_mask
                                    };
                                    tex_pixels[((v << w_shift) | u) as usize]
                                } else {
                                    let tu = (u_step * tex_scale).floor() as i32;
                                    let tv = (v_step * tex_scale).floor() as i32;
                                    if let Some(tex) = env.upscaled_tex {
                                        sample_upscaled_coords(tex, tu, tv, clamp_u, clamp_v)
                                    } else if let Some(fb) = env.tex_fallback {
                                        fb.sample(tu, tv, clamp_u, clamp_v)
                                    } else {
                                        0xFFFF_FFFF
                                    }
                                };
                                apply_tex_func(texel, vert_col, tex_func)
                            } else {
                                vert_col
                            };
                            if !a_test
                                || alpha_test_pass(
                                    src,
                                    true,
                                    env.a_test_func,
                                    env.a_test_ref,
                                    env.a_test_mask,
                                )
                            {
                                if z_en && z_write {
                                    row_depth[idx] = pz;
                                }
                                let dst = &mut row_pixels[idx];
                                *dst = if !a_blend {
                                    src
                                } else if SIMPLE_BLEND {
                                    let sa = src >> 24;
                                    if sa == 255 {
                                        src | 0xff00_0000
                                    } else if sa == 0 {
                                        *dst | 0xff00_0000
                                    } else {
                                        let inv_a = 255 - sa;
                                        let rb = (((src & 0x00ff_00ff) * sa
                                            + (*dst & 0x00ff_00ff) * inv_a
                                            + 0x0080_0080)
                                            >> 8)
                                            & 0x00ff_00ff;
                                        let g = ((((src >> 8) & 0xff) * sa
                                            + ((*dst >> 8) & 0xff) * inv_a
                                            + 128)
                                            >> 8)
                                            & 0xff;
                                        0xff00_0000 | rb | (g << 8)
                                    }
                                } else {
                                    blend_ge(src, *dst, blend_mode, blend_sfix, blend_dfix)
                                };
                            }
                        }
                        z_fp += env.dz_fp;
                        if !UNIFORM_COL {
                            r_fp += env.dc_dx[0];
                            g_fp += env.dc_dx[1];
                            b_fp += env.dc_dx[2];
                            a_fp += env.dc_dx[3];
                        }
                        if POT_TEX && use_fp_uv {
                            u_fx += du_fx;
                            v_fx += dv_fx;
                        } else if USE_TEX {
                            u_step += du;
                            v_step += dv;
                        }
                    }
                    pw_cur += chunk as f32 * env.dpw_dx;
                    pu_cur += chunk as f32 * env.dpu_dx;
                    pv_cur += chunk as f32 * env.dpv_dx;
                    step_k += chunk;
                }
            }
        }
        w_row[0] += dw_dy[0];
        w_row[1] += dw_dy[1];
        w_row[2] += dw_dy[2];
    }
}

#[inline(always)]
fn div255(x: u32) -> u32 {
    (x + 1 + (x >> 8)) >> 8
}

#[inline(always)]
fn sample_upscaled_coords(
    tex: &UpscaledTexture,
    raw_u: i32,
    raw_v: i32,
    clamp_u: bool,
    clamp_v: bool,
) -> u32 {
    let u = texture_coordinate(raw_u, tex.width, clamp_u);
    let v = texture_coordinate(raw_v, tex.height, clamp_v);
    tex.pixels[(v * tex.width + u) as usize]
}

#[inline]
fn texture_coordinate(raw: i32, size: u32, clamp: bool) -> u32 {
    if clamp {
        (raw.max(0) as u32).min(size - 1)
    } else if size.is_power_of_two() {
        raw as u32 & (size - 1)
    } else {
        raw.rem_euclid(size as i32) as u32
    }
}

#[cfg(test)]
fn scale2x_rgba(src: &[u32], w: usize, h: usize) -> Vec<u32> {
    let mut dst = vec![0; 4 * w * h];
    if w == 0 || h == 0 {
        return dst;
    }
    for (y, rows) in dst.chunks_exact_mut(w * 4).enumerate() {
        let row = |i: usize| &src[i * w..(i + 1) * w];
        let above = row(y.saturating_sub(1));
        let center = row(y);
        let below = row((y + 1).min(h - 1));
        let (top, bottom) = rows.split_at_mut(2 * w);
        let (top, _) = top.as_chunks_mut::<2>();
        let (bottom, _) = bottom.as_chunks_mut::<2>();
        // Use the same clamped neighbors at both borders as in the scalar filter.
        let step = |x: usize, left: u32, right: u32| {
            let p = center[x];
            let a = above[x];
            let b = below[x];
            let edge = (left != right) & (a != b);
            let first = [
                if edge & (left == a) { a } else { p },
                if edge & (right == a) { a } else { p },
            ];
            let second = [
                if edge & (left == b) { b } else { p },
                if edge & (right == b) { b } else { p },
            ];
            (first, second)
        };
        (top[0], bottom[0]) = step(0, center[0], center[1.min(w - 1)]);
        if w > 1 {
            #[cfg(target_arch = "x86_64")]
            // SAFETY: SSE2 is part of the x86-64 baseline.
            let end = unsafe { scale2x_interior(above, center, below, top, bottom) };
            #[cfg(not(target_arch = "x86_64"))]
            let end = 1;
            for x in end..w - 1 {
                (top[x], bottom[x]) = step(x, center[x - 1], center[x + 1]);
            }
            (top[w - 1], bottom[w - 1]) = step(w - 1, center[w - 2], center[w - 1]);
        }
    }
    dst
}

// SSE2 is available on every x86-64 CPU. Process four adjacent interior
// pixels per group. Return the start of the remaining scalar tail.
#[cfg(all(test, target_arch = "x86_64"))]
#[target_feature(enable = "sse2")]
fn scale2x_interior(
    above: &[u32],
    center: &[u32],
    below: &[u32],
    top: &mut [[u32; 2]],
    bottom: &mut [[u32; 2]],
) -> usize {
    use std::arch::x86_64::*;
    let end = 1 + (center.len() - 2) / 4 * 4;
    for x in (1..end).step_by(4) {
        let load = |row: &[u32], i: usize| {
            bytemuck::cast::<[u32; 4], __m128i>(row[i..i + 4].try_into().unwrap())
        };
        let p = load(center, x);
        let left = load(center, x - 1);
        let right = load(center, x + 1);
        let a = load(above, x);
        let b = load(below, x);
        // Where opposite neighbors agree, all four outputs keep the center.
        let flat = _mm_or_si128(_mm_cmpeq_epi32(left, right), _mm_cmpeq_epi32(a, b));
        let write = |out: &mut [[u32; 2]], v| {
            let diff = _mm_andnot_si128(flat, _mm_xor_si128(p, v));
            let pick = |n| _mm_xor_si128(p, _mm_and_si128(diff, _mm_cmpeq_epi32(n, v)));
            let l = pick(left);
            let r = pick(right);
            let pairs: [[u32; 2]; 4] =
                bytemuck::cast([_mm_unpacklo_epi32(l, r), _mm_unpackhi_epi32(l, r)]);
            out[x..x + 4].copy_from_slice(&pairs);
        };
        write(top, a);
        write(bottom, b);
    }
    end
}

#[inline(always)]
fn alpha_test_pass(col: u32, enabled: bool, func: u32, r: u32, mask: u32) -> bool {
    if !enabled {
        return true;
    }
    let a = ((col >> 24) & 0xFF) & mask;
    let rv = r & mask;
    match func {
        0 => false,
        1 => true,
        2 => a == rv,
        3 => a != rv,
        4 => a < rv,
        5 => a <= rv,
        6 => a > rv,
        _ => a >= rv,
    }
}

#[inline(always)]
fn apply_tex_func(texel: u32, vert: u32, tex_func: u32) -> u32 {
    let mode = tex_func & 0x7;
    if mode == 3 || (vert == 0xFFFF_FFFF && (tex_func & 0x100) != 0) {
        return texel;
    }
    // MODULATE (default): texel * vert / 255
    let r = div255((texel & 0xFF) * (vert & 0xFF));
    let g = div255(((texel >> 8) & 0xFF) * ((vert >> 8) & 0xFF));
    let b = div255(((texel >> 16) & 0xFF) * ((vert >> 16) & 0xFF));
    let a = if (tex_func & 0x100) != 0 {
        div255(((texel >> 24) & 0xFF) * ((vert >> 24) & 0xFF))
    } else {
        (vert >> 24) & 0xFF
    };
    (a << 24) | (b << 16) | (g << 8) | r
}

#[inline(always)]
fn blend_ge(src: u32, dst: u32, blend_mode: u32, sfix: u32, dfix: u32) -> u32 {
    let op = (blend_mode >> 8) & 0x7;
    let src_a = (src >> 24) & 0xFF;
    if blend_mode == 0x32 {
        if src_a == 255 {
            return src;
        }
        if src_a == 0 {
            return dst | 0xff00_0000;
        }
        let inv_a = 255 - src_a;
        let rb = (((src & 0x00ff_00ff) * src_a + (dst & 0x00ff_00ff) * inv_a + 0x0080_0080) >> 8)
            & 0x00ff_00ff;
        let g = ((((src >> 8) & 0xff) * src_a + ((dst >> 8) & 0xff) * inv_a + 128) >> 8) & 0xff;
        return 0xff00_0000 | rb | (g << 8);
    }
    let dst_a = (dst >> 24) & 0xFF;
    let src_f = blend_mode & 0xF;
    let dst_f = (blend_mode >> 4) & 0xF;
    let factor = |f: u32, fix: u32, other: u32| -> u32 {
        match f {
            0 => other,
            1 => 255 - other,
            2 => src_a,
            3 => 255 - src_a,
            4 => dst_a,
            5 => 255 - dst_a,
            6 => (src_a * 2).min(255),
            7 => 255u32.saturating_sub(src_a * 2),
            10 => fix & 0xFF,
            _ => src_a,
        }
    };
    let chan = |sc: u32, dc: u32, sf_fix: u32, df_fix: u32| -> u32 {
        let sf = factor(src_f, sf_fix, dc);
        let df = factor(dst_f, df_fix, sc);
        let s = div255(sc * sf);
        let d = div255(dc * df);
        match op {
            1 => s.saturating_sub(d),
            2 => d.saturating_sub(s),
            _ => (s + d).min(255),
        }
    };
    let r = chan(src & 0xFF, dst & 0xFF, sfix & 0xFF, dfix & 0xFF);
    let g = chan(
        (src >> 8) & 0xFF,
        (dst >> 8) & 0xFF,
        (sfix >> 8) & 0xFF,
        (dfix >> 8) & 0xFF,
    );
    let b = chan(
        (src >> 16) & 0xFF,
        (dst >> 16) & 0xFF,
        (sfix >> 16) & 0xFF,
        (dfix >> 16) & 0xFF,
    );
    0xFF00_0000 | (b << 16) | (g << 8) | r
}

fn edge(ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32) -> f32 {
    (cx - ax) * (by - ay) - (cy - ay) * (bx - ax)
}

fn f24_to_f32(arg: u32) -> f32 {
    f32::from_bits(arg << 8)
}

#[inline]
fn mul_proj_affine(p: &[f32; 16], a: &[f32; 16]) -> [f32; 16] {
    let mut out = [0.0f32; 16];
    for col in 0..3 {
        let ax = a[col * 4];
        let ay = a[col * 4 + 1];
        let az = a[col * 4 + 2];
        for row in 0..4 {
            out[col * 4 + row] = p[row] * ax + p[4 + row] * ay + p[8 + row] * az;
        }
    }
    let ax = a[12];
    let ay = a[13];
    let az = a[14];
    for row in 0..4 {
        out[12 + row] = p[row] * ax + p[4 + row] * ay + p[8 + row] * az + p[12 + row];
    }
    out
}

#[derive(Clone, Copy, Default)]
struct PrecompLight {
    diffuse: [f32; 3],
    pos_or_dir: [f32; 3],
    directional: bool,
    valid: bool,
}

struct DrawLightCache {
    emissive: [f32; 3],
    total_amb: [f32; 3],
    mat_amb_fixed: [f32; 3],
    mat_dif_fixed: [f32; 3],
    amb_from_vert: bool,
    dif_from_vert: bool,
    material_alpha: u32,
    lights: [PrecompLight; 4],
    active_count: usize,
}

impl DrawLightCache {
    #[inline]
    fn shade(&self, vcol: Option<u32>, world_pos: [f32; 3], nrm: [f32; 3]) -> u32 {
        const INV_255: f32 = 1.0 / 255.0;
        let v_rgb = vcol.map(|c| {
            [
                (c & 0xFF) as f32 * INV_255,
                ((c >> 8) & 0xFF) as f32 * INV_255,
                ((c >> 16) & 0xFF) as f32 * INV_255,
            ]
        });
        let mat_amb = if self.amb_from_vert {
            v_rgb.unwrap_or(self.mat_amb_fixed)
        } else {
            self.mat_amb_fixed
        };
        let mat_dif = if self.dif_from_vert {
            v_rgb.unwrap_or(self.mat_dif_fixed)
        } else {
            self.mat_dif_fixed
        };
        let mut acc = [
            self.emissive[0] + self.total_amb[0] * mat_amb[0],
            self.emissive[1] + self.total_amb[1] * mat_amb[1],
            self.emissive[2] + self.total_amb[2] * mat_amb[2],
        ];
        for l in &self.lights[..self.active_count] {
            if !l.valid {
                continue;
            }
            let ndotl = if l.directional {
                (nrm[0] * l.pos_or_dir[0] + nrm[1] * l.pos_or_dir[1] + nrm[2] * l.pos_or_dir[2])
                    .max(0.0)
            } else {
                let dx = l.pos_or_dir[0] - world_pos[0];
                let dy = l.pos_or_dir[1] - world_pos[1];
                let dz = l.pos_or_dir[2] - world_pos[2];
                let len_sq = dx * dx + dy * dy + dz * dz;
                if len_sq > 1e-12 {
                    ((nrm[0] * dx + nrm[1] * dy + nrm[2] * dz) / len_sq.sqrt()).max(0.0)
                } else {
                    0.0
                }
            };
            if ndotl > 0.0 {
                acc[0] += l.diffuse[0] * mat_dif[0] * ndotl;
                acc[1] += l.diffuse[1] * mat_dif[1] * ndotl;
                acc[2] += l.diffuse[2] * mat_dif[2] * ndotl;
            }
        }
        let r = (acc[0].clamp(0.0, 1.0) * 255.0).round() as u32;
        let g = (acc[1].clamp(0.0, 1.0) * 255.0).round() as u32;
        let b = (acc[2].clamp(0.0, 1.0) * 255.0).round() as u32;
        let a = if self.amb_from_vert {
            vcol.map(|c| (c >> 24) & 0xFF).unwrap_or(self.material_alpha)
        } else {
            self.material_alpha
        };
        (a << 24) | (b << 16) | (g << 8) | r
    }
}

#[inline(always)]
fn read_weight_slice(b: &[u8], weight_fmt: u32) -> f32 {
    match weight_fmt {
        1 => b[0] as f32 * (1.0 / 128.0),
        2 => u16::from_le_bytes([b[0], b[1]]) as f32 * (1.0 / 32768.0),
        _ => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
    }
}

#[inline(always)]
fn read_uv_slice(b: &[u8], tex_fmt: u32) -> (f32, f32) {
    match tex_fmt {
        1 => (b[0] as f32, b[1] as f32),
        2 => (
            u16::from_le_bytes([b[0], b[1]]) as f32,
            u16::from_le_bytes([b[2], b[3]]) as f32,
        ),
        3 => (
            f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            f32::from_le_bytes([b[4], b[5], b[6], b[7]]),
        ),
        _ => (0.0, 0.0),
    }
}

#[inline(always)]
fn read_pos_3d_slice(b: &[u8], pos_fmt: u32, through: bool) -> (f32, f32, f32) {
    match pos_fmt {
        1 => (
            b[0] as i8 as f32,
            b[1] as i8 as f32,
            if through {
                b[2] as f32
            } else {
                b[2] as i8 as f32
            },
        ),
        2 => (
            i16::from_le_bytes([b[0], b[1]]) as f32,
            i16::from_le_bytes([b[2], b[3]]) as f32,
            if through {
                u16::from_le_bytes([b[4], b[5]]) as f32
            } else {
                i16::from_le_bytes([b[4], b[5]]) as f32
            },
        ),
        3 => (
            f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            f32::from_le_bytes([b[4], b[5], b[6], b[7]]),
            f32::from_le_bytes([b[8], b[9], b[10], b[11]]),
        ),
        _ => (0.0, 0.0, 0.0),
    }
}

#[inline(always)]
fn read_normal_slice(b: &[u8], nrm_fmt: u32) -> (f32, f32, f32) {
    match nrm_fmt {
        1 => (
            b[0] as i8 as f32 * (1.0 / 127.0),
            b[1] as i8 as f32 * (1.0 / 127.0),
            b[2] as i8 as f32 * (1.0 / 127.0),
        ),
        2 => (
            i16::from_le_bytes([b[0], b[1]]) as f32 * (1.0 / 32767.0),
            i16::from_le_bytes([b[2], b[3]]) as f32 * (1.0 / 32767.0),
            i16::from_le_bytes([b[4], b[5]]) as f32 * (1.0 / 32767.0),
        ),
        3 => (
            f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            f32::from_le_bytes([b[4], b[5], b[6], b[7]]),
            f32::from_le_bytes([b[8], b[9], b[10], b[11]]),
        ),
        _ => (0.0, 0.0, 1.0),
    }
}

#[inline(always)]
fn read_color_slice(b: &[u8], col_fmt: u32) -> u32 {
    match col_fmt {
        7 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        4 => {
            let v = u16::from_le_bytes([b[0], b[1]]);
            let r = ((v & 0x1F) << 3) as u32;
            let g = (((v >> 5) & 0x3F) << 2) as u32;
            let b = (((v >> 11) & 0x1F) << 3) as u32;
            0xFF00_0000 | (b << 16) | (g << 8) | r
        }
        5 => decode_5551(u16::from_le_bytes([b[0], b[1]])),
        6 => decode_4444(u16::from_le_bytes([b[0], b[1]])),
        _ => 0xFFFF_FFFF,
    }
}

#[inline(always)]
fn read_uv(mem: &PspMemory, addr: u32, tex_fmt: u32) -> (f32, f32) {
    match tex_fmt {
        1 => (mem.read_u8(addr) as f32, mem.read_u8(addr + 1) as f32),
        2 => (mem.read_u16(addr) as f32, mem.read_u16(addr + 2) as f32),
        3 => (
            f32::from_bits(mem.read_u32(addr)),
            f32::from_bits(mem.read_u32(addr + 4)),
        ),
        _ => (0.0, 0.0),
    }
}

fn decode_5650(c: u16) -> u32 {
    0xFF00_0000
        | (((c >> 11) & 0x1F) as u32) << 19
        | (((c >> 5) & 0x3F) as u32) << 10
        | ((c & 0x1F) as u32) << 3
}

fn decode_5551(c: u16) -> u32 {
    let a = if (c & 0x8000) != 0 { 0xFF00_0000 } else { 0 };
    a | (((c >> 10) & 0x1F) as u32) << 19
        | (((c >> 5) & 0x1F) as u32) << 11
        | ((c & 0x1F) as u32) << 3
}

fn decode_4444(c: u16) -> u32 {
    let a = (((c >> 12) & 0xF) as u32) * 17;
    (a << 24)
        | (((c >> 8) & 0xF) as u32) << 20
        | (((c >> 4) & 0xF) as u32) << 12
        | ((c & 0xF) as u32) << 4
}

pub fn decode_fb_pixel(mem: &PspMemory, fb: u32, stride: u32, fmt: u32, x: u32, y: u32) -> u32 {
    read_fb_pixel(mem, fb, stride, fmt, x, y)
}

#[inline(always)]
fn read_fb_pixel(mem: &PspMemory, fb: u32, stride: u32, fmt: u32, x: u32, y: u32) -> u32 {
    let idx = y.wrapping_mul(stride).wrapping_add(x);
    match fmt {
        0 => decode_5650(mem.read_u16(fb.wrapping_add(idx * 2))),
        1 => decode_5551(mem.read_u16(fb.wrapping_add(idx * 2))),
        2 => decode_4444(mem.read_u16(fb.wrapping_add(idx * 2))),
        _ => mem.read_u32(fb.wrapping_add(idx * 4)),
    }
}

#[inline(always)]
fn write_fb_pixel(mem: &mut PspMemory, fb: u32, stride: u32, fmt: u32, x: u32, y: u32, col: u32) {
    let idx = y.wrapping_mul(stride).wrapping_add(x);
    let r = col & 0xFF;
    let g = (col >> 8) & 0xFF;
    let b = (col >> 16) & 0xFF;
    let a = (col >> 24) & 0xFF;
    match fmt {
        0 => {
            let v = ((b >> 3) << 11) | ((g >> 2) << 5) | (r >> 3);
            mem.write_graphics_u16(fb.wrapping_add(idx * 2), v as u16);
        }
        1 => {
            let v =
                (if a >= 128 { 0x8000 } else { 0 }) | ((b >> 3) << 10) | ((g >> 3) << 5) | (r >> 3);
            mem.write_graphics_u16(fb.wrapping_add(idx * 2), v as u16);
        }
        2 => {
            let v = ((a >> 4) << 12) | ((b >> 4) << 8) | ((g >> 4) << 4) | (r >> 4);
            mem.write_graphics_u16(fb.wrapping_add(idx * 2), v as u16);
        }
        _ => mem.write_graphics_u32(fb.wrapping_add(idx * 4), col),
    }
}

fn swizzle_byte_offset(stride: u32, bpp_bits: u32, u: u32, v: u32) -> u32 {
    let row_bytes = (stride * bpp_bits) / 8;
    let blocks_per_row = (row_bytes / 16).max(1);
    let byte_x = (u * bpp_bits) / 8;
    let tile_idx = (v / 8) * blocks_per_row + (byte_x / 16);
    tile_idx * 128 + (v & 7) * 16 + (byte_x & 15)
}

fn expand_dxt_565(value: u16) -> u32 {
    // DXT endpoints store red in the top 5 bits, unlike GE 5650 texels.
    let r = (((value >> 11) & 0x1F) as u32 * 255) / 31;
    let g = (((value >> 5) & 0x3F) as u32 * 255) / 63;
    let b = ((value & 0x1F) as u32 * 255) / 31;
    (b << 16) | (g << 8) | r
}

fn dxt_lerp_rgb(a: u32, b: u32, num: u32, den: u32) -> u32 {
    let mut out = 0u32;
    for shift in [0u32, 8, 16] {
        let ca = (a >> shift) & 0xFF;
        let cb = (b >> shift) & 0xFF;
        out |= ((ca * (den - num) + cb * num) / den) << shift;
    }
    out
}

/// Decodes one texel (or full 4x4 block) in PSP GE's DXT layout: 4 bytes of
/// 2-bit indices followed by two RGB565 endpoints, then 8 alpha bytes for DXT3/5.
fn dxt_palette(block: &[u8], fmt: u32) -> ([u32; 4], bool) {
    let c0 = u16::from_le_bytes([block[4], block[5]]);
    let c1 = u16::from_le_bytes([block[6], block[7]]);
    let p0 = expand_dxt_565(c0);
    let p1 = expand_dxt_565(c1);
    let one_bit_alpha = fmt == 8 && c0 <= c1;
    let p2 = if one_bit_alpha {
        dxt_lerp_rgb(p0, p1, 1, 2)
    } else {
        dxt_lerp_rgb(p0, p1, 1, 3)
    };
    let p3 = if one_bit_alpha {
        0
    } else {
        dxt_lerp_rgb(p0, p1, 2, 3)
    };
    ([p0, p1, p2, p3], one_bit_alpha)
}

fn dxt_alpha(block: &[u8], fmt: u32, one_bit_alpha: bool, selector: usize, idx: usize) -> u32 {
    match fmt {
        8 => {
            if one_bit_alpha && selector == 3 {
                0
            } else {
                0xFF
            }
        }
        9 => {
            let byte = block[8 + idx / 2];
            let nibble = if idx & 1 != 0 { byte >> 4 } else { byte & 0xF };
            (nibble as u32) * 17
        }
        10 => {
            let a0 = block[14] as u32;
            let a1 = block[15] as u32;
            let mut codes = 0u64;
            for i in 0..6 {
                codes |= (block[8 + i] as u64) << (i * 8);
            }
            let code = ((codes >> (idx * 3)) & 7) as u32;
            match code {
                0 => a0,
                1 => a1,
                _ if a0 > a1 => ((8 - code) * a0 + (code - 1) * a1) / 7,
                2..=5 => ((6 - code) * a0 + (code - 1) * a1) / 5,
                6 => 0,
                _ => 255,
            }
        }
        _ => 0xFF,
    }
}

fn decode_dxt_block(block: &[u8], fmt: u32, out: &mut [u32; 16]) {
    let (palette, one_bit_alpha) = dxt_palette(block, fmt);
    for row in 0..4usize {
        let bits = block[row];
        for col in 0..4usize {
            let selector = ((bits >> (col * 2)) & 3) as usize;
            let idx = row * 4 + col;
            let alpha = dxt_alpha(block, fmt, one_bit_alpha, selector, idx);
            out[idx] = (palette[selector] & 0x00FF_FFFF) | (alpha << 24);
        }
    }
}

fn sample_dxt_texel(mem: &PspMemory, base: u32, stride: u32, fmt: u32, u: u32, v: u32) -> u32 {
    let block_bytes = if fmt == 8 { 8u32 } else { 16u32 };
    let stride_blocks = stride.max(u + 1).div_ceil(4);
    let block_addr = base.wrapping_add(((v / 4) * stride_blocks + (u / 4)) * block_bytes);
    let mut block = [0u8; 16];
    for (i, dst) in block[..block_bytes as usize].iter_mut().enumerate() {
        *dst = mem.read_u8(block_addr.wrapping_add(i as u32));
    }
    let (palette, one_bit_alpha) = dxt_palette(&block, fmt);
    let col = (u & 3) as usize;
    let row = (v & 3) as usize;
    let selector = ((block[row] >> (col * 2)) & 3) as usize;
    let alpha = dxt_alpha(&block, fmt, one_bit_alpha, selector, row * 4 + col);
    (palette[selector] & 0x00FF_FFFF) | (alpha << 24)
}

fn sample_texel(
    mem: &PspMemory,
    clut: &[u32; 256],
    clut_shift: u32,
    clut_mask: u32,
    clut_start: u32,
    base: u32,
    stride: u32,
    fmt: u32,
    swizzle: bool,
    u: u32,
    v: u32,
) -> u32 {
    if matches!(fmt, 8..=10) {
        return sample_dxt_texel(mem, base, stride, fmt, u, v);
    }
    let bpp_bits = match fmt {
        4 => 4,
        5 => 8,
        0 | 1 | 2 => 16,
        _ => 32,
    };
    let byte_off = if swizzle {
        swizzle_byte_offset(stride, bpp_bits, u, v)
    } else {
        (v.saturating_mul(stride).saturating_add(u) * bpp_bits) / 8
    };
    let clut_lookup = |idx: u32| -> u32 {
        let ci = (((idx >> clut_shift) & clut_mask) | clut_start) & 0xFF;
        clut[ci as usize]
    };
    match fmt {
        0 => decode_5650(mem.read_u16(base.wrapping_add(byte_off))),
        1 => decode_5551(mem.read_u16(base.wrapping_add(byte_off))),
        2 => decode_4444(mem.read_u16(base.wrapping_add(byte_off))),
        3 => mem.read_u32(base.wrapping_add(byte_off)),
        4 => {
            let b = mem.read_u8(base.wrapping_add(byte_off));
            let nibble = if (u & 1) == 0 {
                b & 0xF
            } else {
                (b >> 4) & 0xF
            };
            clut_lookup(nibble as u32)
        }
        5 => {
            let b = mem.read_u8(base.wrapping_add(byte_off));
            clut_lookup(b as u32)
        }
        _ => 0xFFFF_FFFF,
    }
}

#[derive(Clone, Copy)]
struct Vertex3D {
    sx: f32,
    sy: f32,
    sz: f32,
    inv_w: f32,
    u: f32,
    v: f32,
    col: u32,
}

fn loading_glyph_slot(vertices: &[Vertex3D]) -> Option<(u64, bool)> {
    // The loading atlas uses a common 24×24 diamond under each letter.
    // The game alternates vertex buffers, so match by each diamond's screen slot.
    let [a, b, c, d] = vertices else { return None };
    if [(a.u, a.v), (b.u, b.v), (c.u, c.v), (d.u, d.v)]
        != [
            (216.0, 272.0),
            (240.0, 272.0),
            (216.0, 296.0),
            (240.0, 296.0),
        ]
    {
        return None;
    }
    let x = (a.sx + b.sx + c.sx + d.sx) * 0.25;
    let y = (a.sy + b.sy + c.sy + d.sy) * 0.25;
    if (14.0..=22.0).contains(&y) && (12.0..=94.0).contains(&x) {
        Some(((x / 36.0) as u64, true))
    } else if (252.0..=260.0).contains(&y) && (202.0..=470.0).contains(&x) {
        Some(((x / 36.0) as u64, false))
    } else {
        None
    }
}

// Keep both endpoints of a moving triangle across all four viewport edges.
// The matcher accepts 0.45 NDC (22.5% of the axis). Vulkan still applies the
// original scissor, and partial scissors such as HUD panels stay unchanged.
fn keep_motion_span(min: i32, max: i32, start: i32, end: i32, size: i32, world: bool) -> bool {
    let margin = (size * 225 + 999) / 1000;
    min <= max
        || (world
            && start <= end
            && ((start == 0 && (-margin..0).contains(&max))
                || (end == size - 1 && (size..size + margin).contains(&min))))
}

fn screen_motion_key(texture: u32, [x0, y0, x1, y1]: [f32; 4], uv: [f32; 4]) -> u64 {
    use std::hash::{Hash, Hasher};
    let center = |a: f32, b: f32| ((a + b) / 64.0).round() as i32;
    let mut hash = rustc_hash::FxHasher::default();
    (
        texture,
        center(x0, x1),
        center(y0, y1),
        uv.map(f32::to_bits),
    )
        .hash(&mut hash);
    hash.finish()
}

fn stretches_texture(vertices: &[Vertex3D]) -> bool {
    let mut min = [f32::INFINITY; 4];
    let mut max = [f32::NEG_INFINITY; 4];
    for vertex in vertices {
        for (axis, value) in [vertex.sx, vertex.sy, vertex.u, vertex.v]
            .into_iter()
            .enumerate()
        {
            min[axis] = min[axis].min(value);
            max[axis] = max[axis].max(value);
        }
    }
    let [width, height, u_span, v_span] = std::array::from_fn(|i| max[i] - min[i]);
    // Use native texels for patches enlarged at least eightfold in both axes.
    width >= 8.0 * u_span.max(1.0) && height >= 8.0 * v_span.max(1.0)
}

#[inline(always)]
fn z_addr(zbuf_ptr: u32, zbuf_width: u32, x: u32, y: u32) -> u32 {
    zbuf_ptr.wrapping_add(y.wrapping_mul(zbuf_width).wrapping_add(x).wrapping_mul(2))
}

#[inline(always)]
fn z_test_pass(new_z: u16, old_z: u16, func: u32) -> bool {
    match func {
        0 => false,
        1 => true,
        2 => new_z == old_z,
        3 => new_z != old_z,
        4 => new_z < old_z,
        5 => new_z <= old_z,
        6 => new_z > old_z,
        _ => new_z >= old_z,
    }
}

#[inline(always)]
fn lerp_rgba(c0: u32, c1: u32, c2: u32, w0: f32, w1: f32, w2: f32) -> u32 {
    let ch = |shift: u32| -> u32 {
        let v = w0 * ((c0 >> shift) & 0xFF) as f32
            + w1 * ((c1 >> shift) & 0xFF) as f32
            + w2 * ((c2 >> shift) & 0xFF) as f32;
        v.round().clamp(0.0, 255.0) as u32
    };
    (ch(24) << 24) | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

#[inline(always)]
fn pack_fb_pixel(fmt: u32, col: u32) -> u32 {
    let r = col & 255;
    let g = (col >> 8) & 255;
    let b = (col >> 16) & 255;
    let a = (col >> 24) & 255;
    match fmt {
        0 => ((b >> 3) << 11) | ((g >> 2) << 5) | (r >> 3),
        1 => (if a >= 128 { 0x8000 } else { 0 }) | ((b >> 3) << 10) | ((g >> 3) << 5) | (r >> 3),
        2 => ((a >> 4) << 12) | ((b >> 4) << 8) | ((g >> 4) << 4) | (r >> 4),
        _ => col,
    }
}

#[inline(always)]
fn read_pos_3d(mem: &PspMemory, addr: u32, pos_fmt: u32, through: bool) -> (f32, f32, f32) {
    match pos_fmt {
        1 => (
            mem.read_u8(addr) as i8 as f32,
            mem.read_u8(addr + 1) as i8 as f32,
            if through {
                mem.read_u8(addr + 2) as f32
            } else {
                mem.read_u8(addr + 2) as i8 as f32
            },
        ),
        2 => (
            mem.read_u16(addr) as i16 as f32,
            mem.read_u16(addr + 2) as i16 as f32,
            if through {
                mem.read_u16(addr + 4) as f32
            } else {
                mem.read_u16(addr + 4) as i16 as f32
            },
        ),
        3 => (
            f32::from_bits(mem.read_u32(addr)),
            f32::from_bits(mem.read_u32(addr + 4)),
            f32::from_bits(mem.read_u32(addr + 8)),
        ),
        _ => (0.0, 0.0, 0.0),
    }
}

#[inline(always)]
fn read_normal(mem: &PspMemory, addr: u32, nrm_fmt: u32) -> (f32, f32, f32) {
    match nrm_fmt {
        1 => (
            mem.read_u8(addr) as i8 as f32 / 127.0,
            mem.read_u8(addr + 1) as i8 as f32 / 127.0,
            mem.read_u8(addr + 2) as i8 as f32 / 127.0,
        ),
        2 => (
            mem.read_u16(addr) as i16 as f32 / 32767.0,
            mem.read_u16(addr + 2) as i16 as f32 / 32767.0,
            mem.read_u16(addr + 4) as i16 as f32 / 32767.0,
        ),
        3 => (
            f32::from_bits(mem.read_u32(addr)),
            f32::from_bits(mem.read_u32(addr + 4)),
            f32::from_bits(mem.read_u32(addr + 8)),
        ),
        _ => (0.0, 0.0, 1.0),
    }
}

#[inline(always)]
fn read_color(mem: &PspMemory, addr: u32, col_fmt: u32) -> u32 {
    match col_fmt {
        7 => mem.read_u32(addr),
        4 => {
            let v = mem.read_u16(addr);
            let r = ((v & 0x1F) << 3) as u32;
            let g = (((v >> 5) & 0x3F) << 2) as u32;
            let b = (((v >> 11) & 0x1F) << 3) as u32;
            0xFF00_0000 | (b << 16) | (g << 8) | r
        }
        5 => decode_5551(mem.read_u16(addr)),
        6 => decode_4444(mem.read_u16(addr)),
        _ => 0xFFFF_FFFF,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn status_hud_halves_gauges_and_name_without_scaling_the_map() {
        let mut ge = GeState::new();
        ge.set_status_hud_percent(50);
        ge.vtype = 0x80011e;
        ge.tex_width = 256;
        ge.tex_height = 256;
        let point = |sx, sy, u, v| Vertex3D {
            sx,
            sy,
            sz: 0.0,
            inv_w: 1.0,
            u,
            v,
            col: u32::MAX,
        };
        let mut gauge = [point(73.0, 19.0, 63.0, 0.0); 4];
        ge.scale_status_hud(4, &mut gauge);
        assert_eq!((gauge[0].sx, gauge[0].sy), (37.5, 11.5));
        let name = [19.0, 52.0, 24.0, 65.0];
        assert_eq!(ge.hud_sprite_rect(name, true), name);
        let mut clock = [point(2.0, 4.0, 0.0, 17.0); 4];
        clock[3] = point(69.0, 50.0, 67.0, 63.0);
        ge.scale_status_hud(4, &mut clock);
        assert_eq!((clock[3].sx, clock[3].sy), (35.5, 27.0));
        assert_eq!(ge.hud_sprite_rect(name, true), [10.5, 28.0, 13.0, 34.5]);
        let mut bar = [point(346.0, 19.0, 48.0, 15.0); 4];
        ge.scale_status_hud(4, &mut bar);
        assert_eq!((bar[0].sx, bar[0].sy), (174.0, 11.5));
        let map = [455.0, 104.0, 477.0, 128.0];
        assert_eq!(ge.hud_sprite_rect(map, true), map);
        let mut arrow = [point(464.0, 117.0, 99.0, 205.0); 4];
        ge.scale_status_hud(4, &mut arrow);
        assert_eq!((arrow[0].sx, arrow[0].sy), (464.0, 117.0));
        let mut mem = PspMemory::new();
        mem.write_u32(RAM_BASE, 0x0c00_0000);
        ge.execute_list_quiet(&mut mem, RAM_BASE, 0);
        assert_eq!(ge.hud_sprite_rect(name, true), name);
    }

    #[test]
    fn effect_slots_follow_nameplate_but_scale_independently() {
        let mut ge = GeState::new();
        ge.vtype = 0x80011e;
        ge.tex_width = 256;
        ge.tex_height = 256;
        let effect = [111., 50., 123., 66.];
        ge.set_buff_hud_percent(60);
        assert_eq!(ge.hud_sprite_rect(effect, true), effect);
        ge.status_hud_active = true;
        for status in [50, 75, 100] {
            ge.set_status_hud_percent(status);
            let name = [19., 52., 24., 65.];
            let label = ge.hud_sprite_rect(name, true);
            for size in [50, 60, 85, 100] {
                ge.set_buff_hud_percent(size);
                let first = ge.hud_sprite_rect([98., 50., 110., 66.], true);
                let second = ge.hud_sprite_rect(effect, true);
                let next_row = ge.hud_sprite_rect([111., 67., 123., 83.], true);
                assert_eq!((first[0], first[1]), ge.status_hud_point(98., 50.));
                assert!(first[2] < second[0] && second[3] < next_row[1]);
                let scale = size as f32 / 100.;
                assert!((second[2] - second[0] - 12. * scale).abs() < 0.001);
                assert!((second[3] - second[1] - 16. * scale).abs() < 0.001);
                assert_eq!(ge.hud_sprite_rect(name, true), label);
                assert_eq!(ge.hud_sprite_rect(effect, false), effect);
            }
        }
    }

    #[test]
    fn boosted_stamina_and_health_keep_their_fill_and_end_cap_attached() {
        let mut ge = GeState::new();
        ge.vtype = 0x80011e;
        ge.status_hud_active = true;
        let vertex = |sx, sy| Vertex3D {
            sx, sy, sz: 0., inv_w: 1., u: 0., v: 0., col: u32::MAX,
        };
        for percent in [50, 65, 85, 100] {
            ge.set_status_hud_percent(percent);
            for end in [330., 396., 462.] {
                let mut strip = |left, top, right, bottom| {
                    let mut quad = [
                        vertex(left, top), vertex(right, top),
                        vertex(left, bottom), vertex(right, bottom),
                    ];
                    ge.scale_status_hud(4, &mut quad);
                    quad
                };
                let frame = strip(66., 11., end, 19.);
                let fill = strip(66., 13., end, 15.);
                let cap = strip(end, 12., end + 16., 19.);
                let health = strip(66., 4., end, 12.);
                let other = strip(390., 25., 410., 45.);
                assert_eq!(frame[0].sx, ge.status_hud_point(66., 11.).0);
                assert_eq!(frame[3].sx, fill[3].sx);
                assert_eq!(frame[3].sx, cap[0].sx);
                assert_eq!(frame[3].sy, cap[3].sy);
                assert_eq!(frame[3].sx, health[3].sx);
                assert_eq!(cap[3].sx, ge.status_hud_point(end + 16., 19.).0);
                assert_eq!(other[0].sx, 390.);
            }
        }
    }

    #[test]
    fn touch_wheel_hides_hints_but_keeps_count_and_tracks_drag() {
        let mut ge = GeState::new();
        ge.vtype = 0x80011e;
        ge.tex_width = 256;
        ge.tex_height = 256;
        ge.item_hud_active = true;
        ge.center_item_hud(true);
        ge.set_item_hud_percent(75);
        for (x, y, right, bottom) in [
            (346., 222., 366., 234.), (362., 235., 381., 254.),
            (364., 237., 380., 253.), (321., 240., 353., 257.),
            (464., 240., 432., 257.), (332., 241., 348., 257.),
            (438., 241., 454., 257.), (403., 236., 421., 254.),
        ] {
            let vertex = |sx, sy| Vertex3D {
                sx, sy, sz: 0., inv_w: 1., u: 0., v: 0., col: u32::MAX,
            };
            let mut quad = [
                vertex(x, y), vertex(right, y), vertex(x, bottom), vertex(right, bottom),
            ];
            ge.scale_item_hud(4, &mut quad);
            assert_eq!(quad[0].sx != quad[3].sx, x == 403.);
        }
        for offset in [-1., -0.5, 0., 0.5, 1.] {
            ge.set_item_drag(offset);
            let [l, _, r, _] = ge.hud_sprite_rect([378., 214., 406., 242.], true);
            assert_eq!((l + r) / 2., 240. + offset * 41. * 0.75);
        }
    }

    #[test]
    fn mobile_centers_the_item_and_translates_name_and_count_together() {
        let mut ge = GeState::new();
        ge.vtype = 0x80011e;
        ge.tex_width = 256;
        ge.tex_height = 256;
        ge.item_hud_active = true;
        ge.center_item_hud(true);
        for percent in 50..=100 {
            ge.set_item_hud_percent(percent);
            let [l, _, r, _] = ge.hud_sprite_rect([378., 214., 406., 242.], true);
            assert!(((l + r) / 2. - 240.).abs() < 0.001);
            for glyph in [[390.,255.,400.,268.], [408.,239.,414.,252.]] {
                let rect = ge.hud_sprite_rect(glyph, true);
                assert_eq!(rect[0], ge.item_hud_point(glyph[0], glyph[1]).0.round());
                assert_eq!(rect[3], ge.item_hud_point(glyph[2], glyph[3]).1.round());
            }
        }
    }

    #[test]
    fn item_sprites_follow_the_selector_and_its_expanded_slots() {
        let mut ge = GeState::new();
        ge.vtype = 0x80011e;
        ge.tex_width = 256;
        ge.tex_height = 256;
        ge.set_item_hud_percent(50);
        let icon = [378., 214., 406., 242.];
        assert_eq!(ge.hud_sprite_rect(icon, true), icon);
        ge.item_hud_active = true;
        assert_eq!(ge.hud_sprite_rect(icon, true), [421.5, 242., 435.5, 256.]);
        assert_eq!(ge.hud_sprite_rect([408., 239., 414., 252.], true), [437., 255., 440., 261.]);
        assert_eq!(ge.hud_sprite_rect(icon, false), icon);
        for scale in [50, 60, 75, 100] {
            ge.set_item_hud_percent(scale);
            for slot in [icon, [317., 214., 339., 236.], [417., 214., 441., 238.]] {
                let [x, y, r, b] = ge.hud_sprite_rect(slot, true);
                let (cx, cy) = ge.item_hud_point((slot[0]+slot[2])/2., (slot[1]+slot[3])/2.);
                assert!(((x+r)/2.-cx).abs() < 0.001 && ((y+b)/2.-cy).abs() < 0.001);
            }
        }
    }

    #[test]
    fn item_hud_scales_only_after_the_nameplate_and_resets_each_list() {
        let mut ge = GeState::new();
        ge.set_item_hud_percent(70);
        ge.vtype = 0x80011e;
        ge.tex_width = 256;
        ge.tex_height = 256;
        let vertex = |sx, sy, u, v| Vertex3D {
            sx,
            sy,
            sz: 0.0,
            inv_w: 1.0,
            u,
            v,
            col: u32::MAX,
        };
        let mut cap = [
            vertex(321.0, 252.0, 224.0, 68.0),
            vertex(329.0, 252.0, 232.0, 68.0),
            vertex(321.0, 270.0, 224.0, 86.0),
            vertex(329.0, 270.0, 232.0, 86.0),
        ];
        let mut menu = cap;
        menu[0].u = 0.0;
        ge.scale_item_hud(4, &mut menu);
        assert_eq!(menu[0].sx, 321.0);
        ge.scale_item_hud(4, &mut cap);
        assert_eq!((cap[0].sx, cap[0].sy), (364.2, 257.4));
        assert_eq!((cap[3].u, cap[3].v), (232.0, 86.0));
        assert_eq!(ge.item_hud_point(465.0, 270.0), (465.0, 270.0));
        #[cfg(not(target_os = "android"))]
        for scale in [50, 75, 100] {
            ge.set_item_hud_percent(scale);
            let mut prompt = [
                vertex(346., 222., 129., 32.),
                vertex(366., 222., 149., 32.),
                vertex(346., 234., 129., 44.),
                vertex(366., 234., 149., 44.),
            ];
            ge.scale_item_hud(4, &mut prompt);
            assert_eq!(prompt[0].sx, ge.item_hud_point(310., 222.).0);
            assert_eq!(prompt[3].sx, ge.item_hud_point(330., 234.).0);
        }
        ge.set_item_hud_percent(70);
        let mut expanded = [vertex(474.0, 240.0, 128.0, 32.0); 4];
        ge.scale_item_hud(4, &mut expanded);
        assert_eq!((expanded[0].sx, expanded[0].sy), (471.3, 249.0));
        for (x, y) in [(50.0, 20.0), (452.0, 54.0), (240.0, 136.0)] {
            let mut other = [vertex(x, y, 0.0, 0.0); 4];
            ge.scale_item_hud(4, &mut other);
            assert_eq!((other[0].sx, other[0].sy), (x, y));
        }
        let glyph = [390.0, 255.0, 400.0, 268.0];
        assert_eq!(
            ge.item_sprite_rect(glyph, true),
            [413.0, 260.0, 420.0, 269.0]
        );
        let mut mem = PspMemory::new();
        mem.write_u32(RAM_BASE, 0x0c00_0000);
        ge.execute_list_quiet(&mut mem, RAM_BASE, 0);
        assert_eq!(ge.item_sprite_rect(glyph, true), glyph);
        ge.scale_item_hud(4, &mut menu);
        assert_eq!(menu[0].sx, 321.0);
    }

    #[test]
    fn loading_diamond_keeps_its_slot_as_it_rotates() {
        let vertex = |sx, sy, u, v| Vertex3D {
            sx,
            sy,
            sz: 0.0,
            inv_w: 1.0,
            u,
            v,
            col: u32::MAX,
        };
        let mut vertices = [
            vertex(6.0, 6.0, 216.0, 272.0),
            vertex(30.0, 6.0, 240.0, 272.0),
            vertex(6.0, 30.0, 216.0, 296.0),
            vertex(30.0, 30.0, 240.0, 296.0),
        ];
        assert_eq!(loading_glyph_slot(&vertices), Some((0, true)));
        for (vertex, [x, y]) in
            vertices
                .iter_mut()
                .zip([[17.0, 1.0], [34.0, 17.0], [1.0, 18.0], [18.0, 34.0]])
        {
            vertex.sx = x;
            vertex.sy = y;
        }
        assert_eq!(loading_glyph_slot(&vertices), Some((0, true)));
        vertices[0].u += 1.0;
        assert_eq!(loading_glyph_slot(&vertices), None);
    }

    #[test]
    fn resizing_map_preserves_clearance_and_marker_alignment() {
        let mut ge = GeState::new();
        ge.vtype = 0x80011e;
        ge.tex_width = 256;
        ge.tex_height = 256;
        for percent in [50, 60, 75, 100] {
            ge.set_map_hud_percent(percent);
            let tile = ge.hud_sprite_rect([376., 20., 476., 120.], true);
            assert_eq!(tile[1], 48.);
            assert_eq!(tile[2], 476.);
            assert!((tile[2] - tile[0] - percent as f32).abs() < 0.001);
            let marker = ge.map_hud_point(426., 70.);
            assert_eq!(marker, ((tile[0] + tile[2]) * 0.5, (tile[1] + tile[3]) * 0.5));
        }
    }

    #[test]
    fn map_hud_scales_top_right_sprites_and_markers_only_during_quest_gameplay() {
        let mut ge = GeState::new();
        ge.set_map_hud_percent(50);
        ge.vtype = 0x80011e;
        ge.tex_width = 256;
        ge.tex_height = 256;

        let map_tile = [449.0, 78.0, 475.0, 104.0];
        assert_eq!(
            ge.hud_sprite_rect(map_tile, true),
            [462.5, 77.0, 475.5, 90.0]
        );
        let area_num = [465.0, 114.0, 473.0, 121.0];
        assert_eq!(
            ge.hud_sprite_rect(area_num, true),
            [470.5, 95.0, 474.5, 98.5]
        );

        let point = |sx, sy, u, v| Vertex3D {
            sx,
            sy,
            sz: 0.0,
            inv_w: 1.0,
            u,
            v,
            col: u32::MAX,
        };
        let mut arrow = [
            point(466.0, 97.0, 99.0, 205.0),
            point(466.0, 89.0, 99.0, 217.0),
            point(458.0, 97.0, 111.0, 205.0),
            point(458.0, 89.0, 111.0, 217.0),
        ];
        ge.scale_map_hud(4, &mut arrow);
        assert_eq!((arrow[0].sx, arrow[0].sy), (471.0, 86.5));
        assert_eq!((arrow[3].sx, arrow[3].sy), (467.0, 82.5));

        // Status HUD bar outside the map region stays unchanged.
        let mut status_bar = [point(66.0, 4.0, 0.0, 0.0); 4];
        ge.scale_map_hud(4, &mut status_bar);
        assert_eq!((status_bar[0].sx, status_bar[0].sy), (66.0, 4.0));

        // Non-quest lists reset quest_hud_context and leave top-right sprites unscaled.
        let mut mem = PspMemory::new();
        mem.write_u32(RAM_BASE, 0x0c00_0000);
        ge.execute_list_quiet(&mut mem, RAM_BASE, 0);
        assert_eq!(ge.hud_sprite_rect(map_tile, true), map_tile);
    }

    #[test]
    fn select_box_hud_scales_prompt_diamond_and_button_without_touching_text_or_menus() {
        let mut ge = GeState::new();
        ge.set_select_box_hud_percent(50);
        ge.vtype = 0x80011e;
        ge.tex_width = 256;
        ge.tex_height = 256;

        // Floating small glyph alone does not establish a select box anchor.
        let small_glyph = [228.0, 132.0, 235.0, 145.0];
        assert_eq!(ge.hud_sprite_rect(small_glyph, true), small_glyph);

        let point = |sx, sy| Vertex3D {
            sx,
            sy,
            sz: 0.0,
            inv_w: 1.0,
            u: 0.0,
            v: 0.0,
            col: u32::MAX,
        };
        // 32x32 diamond backdrop centered at (251.0, 137.0) sets anchor and scales to 16x16.
        let mut diamond = [
            point(235.0, 121.0),
            point(267.0, 121.0),
            point(235.0, 153.0),
            point(267.0, 153.0),
        ];
        ge.scale_select_box_hud(4, &mut diamond);
        assert_eq!((diamond[0].sx, diamond[0].sy), (243.0, 129.0));
        assert_eq!((diamond[3].sx, diamond[3].sy), (259.0, 145.0));

        // Accompanying [E] button sprite scales toward the diamond center.
        let keycap = [259.0, 137.0, 275.0, 153.0];
        assert_eq!(
            ge.hud_sprite_rect(keycap, true),
            [255.0, 137.0, 263.0, 145.0]
        );
        // Obtained-item banner text overlapping the carving diamond stays unscaled.
        assert_eq!(ge.hud_sprite_rect(small_glyph, true), small_glyph);

        // Non-quest/menu context disables select box scaling.
        let mut mem = PspMemory::new();
        mem.write_u32(RAM_BASE, 0x0c00_0000);
        ge.execute_list_quiet(&mut mem, RAM_BASE, 0);
        assert_eq!(ge.hud_sprite_rect(keycap, true), keycap);
    }

    #[test]
    fn vertex_color_formats_preserve_alpha() {
        let mut mem = PspMemory::new();
        mem.write_u16(RAM_BASE, 0x7FFF);
        mem.write_u16(RAM_BASE + 2, 0xFFFF);
        assert_eq!(super::read_color(&mem, RAM_BASE, 5) >> 24, 0x00);
        assert_eq!(super::read_color(&mem, RAM_BASE + 2, 5) >> 24, 0xFF);

        mem.write_u16(RAM_BASE + 4, 0x019F);
        mem.write_u16(RAM_BASE + 6, 0x62CF);
        assert_eq!(super::read_color(&mem, RAM_BASE + 4, 6), 0x0010_90F0);
        assert_eq!(super::read_color(&mem, RAM_BASE + 6, 6), 0x6620_C0F0);
    }

    #[test]
    fn long_display_list_reaches_late_draws_and_stops_at_end() {
        let mut mem = PspMemory::new();
        let mut ge = GeState::new();
        let tail = RAM_BASE + 26_000 * 4;
        for (i, command) in [0x0406_0002, 0x0f00_0000, 0x0c00_0000, 0x0406_0002]
            .into_iter()
            .enumerate()
        {
            mem.write_u32(tail + i as u32 * 4, command);
        }
        ge.execute_list(&mut mem, RAM_BASE, 0);
        assert_eq!(ge.prim_count, 1);
    }

    #[test]
    fn relative_display_list_calls_restore_the_callers_origin() {
        let mut mem = PspMemory::new();
        let mut ge = GeState::new();
        // Relative CALL at origin RAM_BASE targets RAM_BASE + 0x100.
        for (i, command) in [0x1400_0000, 0x0a00_0100, 0x0100_0200, 0x0c00_0000]
            .into_iter()
            .enumerate()
        {
            mem.write_u32(RAM_BASE + i as u32 * 4, command);
        }
        mem.write_u32(RAM_BASE + 0x100, 0x1400_0000);
        mem.write_u32(RAM_BASE + 0x104, 0x0200_0030);
        mem.write_u32(RAM_BASE + 0x108, 0x0b00_0000);
        ge.execute_list(&mut mem, RAM_BASE, 0);
        assert_eq!(ge.iaddr, RAM_BASE + 0x130);
        assert_eq!(ge.vaddr, RAM_BASE + 0x200);
    }

    #[test]
    fn weighted_character_vertices_use_bones_and_viewport_offsets() {
        for weight_format in 1..=3 {
            let mut mem = PspMemory::new();
            let mut ge = GeState::new();
            ge.vaddr = RAM_BASE;
            ge.vtype = (weight_format << 9) | (7 << 2) | (3 << 7);
            ge.vp_xscale = 1.0;
            ge.vp_yscale = 1.0;
            ge.vp_xoffset = 2048.0;
            ge.vp_yoffset = 2048.0;
            ge.offset_x = 2048.0;
            ge.offset_y = 2048.0;
            ge.bone_mtx[0][12] = 10.0;
            ge.bone_mtx[0][13] = 20.0;
            for (i, (x, y)) in [(0.0f32, 0.0f32), (4.0, 0.0), (0.0, 4.0)]
                .into_iter()
                .enumerate()
            {
                let addr = RAM_BASE + i as u32 * 20;
                match weight_format {
                    1 => mem.write_u8(addr, 128),
                    2 => mem.write_u16(addr, 32768),
                    _ => mem.write_u32(addr, 1.0f32.to_bits()),
                }
                mem.write_u32(addr + 4, 0xff00_00ff);
                mem.write_u32(addr + 8, x.to_bits());
                mem.write_u32(addr + 12, y.to_bits());
                mem.write_u32(addr + 16, 0);
            }
            ge.draw_prim(&mut mem, 3, 3);
            assert_eq!(read_fb_pixel(&mem, VRAM_BASE, 512, 3, 11, 21), 0xff00_00ff);
            assert_eq!(ge.non_through_prim_count, 1);
            assert_eq!(ge.vaddr, RAM_BASE + 60);
        }
    }

    use super::*;
    use crate::memory::RAM_BASE;

    #[test]
    fn motion_only_extends_world_geometry_at_viewport_edges() {
        for (size, margin) in [(480, 108), (272, 62)] {
            let last = size - 1;
            assert!(keep_motion_span(0, -margin, 0, last, size, true));
            assert!(keep_motion_span(last + margin, last, 0, last, size, true));
            assert!(!keep_motion_span(0, -margin - 1, 0, last, size, true));
            assert!(!keep_motion_span(size + margin, last, 0, last, size, true));
            assert!(!keep_motion_span(0, -12, 0, last, size, false));
            assert!(!keep_motion_span(32, 28, 32, last, size, true));
            assert!(!keep_motion_span(251, 247, 0, 247, size, true));
            assert!(keep_motion_span(12, 13, 0, last, size, false));
        }
    }

    #[test]
    fn scaled_triangle_and_guest_framebuffer_writes_remain_consistent() {
        let mut mem = PspMemory::new();
        mem.set_scaled_tracking(true);
        let mut ge = GeState::new();
        ge.set_resolution_scale(2);
        ge.sync_scaled_surface(&mem, VRAM_BASE, 512, 3);
        ge.raster_triangle(
            &mut mem,
            Vertex3D {
                sx: 0.0,
                sy: 0.0,
                sz: 0.0,
                inv_w: 1.0,
                u: 0.0,
                v: 0.0,
                col: 0xffff_ffff,
            },
            Vertex3D {
                sx: 1.0,
                sy: 0.0,
                sz: 0.0,
                inv_w: 1.0,
                u: 0.0,
                v: 0.0,
                col: 0xffff_ffff,
            },
            Vertex3D {
                sx: 0.0,
                sy: 1.0,
                sz: 0.0,
                inv_w: 1.0,
                u: 0.0,
                v: 0.0,
                col: 0xffff_ffff,
            },
            false,
        );
        let pixels = ge.scaled_framebuffer(&mem, VRAM_BASE, 512, 3).unwrap();
        assert_eq!(pixels[0], 0xffff_ffff);
        assert_eq!(pixels[1 + 960], 0);

        mem.write_u32(VRAM_BASE, 0xff12_3456);
        let pixels = ge.scaled_framebuffer(&mem, VRAM_BASE, 512, 3).unwrap();
        assert_eq!(pixels[0], 0xff12_3456);
        assert_eq!(pixels[1 + 960], 0xff12_3456);
    }

    #[test]
    fn opaque_solid_fill_matches_pixel_writes_in_every_format() {
        for format in 0..=3 {
            let mut mem = PspMemory::new();
            let mut ge = GeState::new();
            ge.pixel_format = format;
            ge.fb_ptr = VRAM_BASE;
            ge.fb_width = 512;
            ge.alpha_blend_enable = true;
            ge.blend_mode = 0x32;
            ge.vaddr = RAM_BASE;
            ge.vtype = (1 << 23) | (7 << 2) | (2 << 7);
            for (i, (x, y)) in [(2u16, 2u16), (4, 4)].into_iter().enumerate() {
                let addr = RAM_BASE + (i * 12) as u32;
                mem.write_u32(addr, 0xff12_3456);
                mem.write_u16(addr + 4, x);
                mem.write_u16(addr + 6, y);
                mem.write_u16(addr + 8, 0);
            }
            write_fb_pixel(&mut mem, VRAM_BASE, 512, format, 5, 2, 0xff12_3456);
            let expected = read_fb_pixel(&mem, VRAM_BASE, 512, format, 5, 2);
            ge.draw_prim(&mut mem, 6, 2);
            assert_eq!(read_fb_pixel(&mem, VRAM_BASE, 512, format, 2, 2), expected);
            assert_eq!(read_fb_pixel(&mem, VRAM_BASE, 512, format, 3, 3), expected);
        }
    }

    #[test]
    fn scaled_opaque_sprites_fill_and_respect_clipping() {
        let mut mem = PspMemory::new();
        mem.set_scaled_tracking(true);
        let mut ge = GeState::new();
        ge.set_resolution_scale(4);
        ge.alpha_blend_enable = true;
        ge.blend_mode = 0x32;
        ge.vaddr = RAM_BASE;
        ge.vtype = (1 << 23) | (2 << 7);
        for (i, (x, y)) in [(2u16, 2u16), (4, 4)].into_iter().enumerate() {
            let address = RAM_BASE + (i * 6) as u32;
            mem.write_u16(address, x);
            mem.write_u16(address + 2, y);
            mem.write_u16(address + 4, 0);
        }
        ge.draw_prim(&mut mem, 6, 2);
        let pixels = ge.scaled_framebuffer(&mem, VRAM_BASE, 512, 3).unwrap();
        for y in 8..16 {
            for x in 8..16 {
                assert_eq!(pixels[y * 1920 + x], 0xffff_ffff);
            }
        }
        ge.vaddr = RAM_BASE;
        ge.scissor_x1 = 10;
        ge.scissor_x2 = 20;
        ge.draw_prim(&mut mem, 6, 2);
    }

    #[test]
    fn cached_sprite_tracks_palette_and_texture_writes() {
        let mut mem = PspMemory::new();
        let mut ge = GeState::new();
        ge.set_resolution_scale(2);
        ge.vtype = (1 << 23) | (2 << 7) | 2; // Through, i16 position and u16 UV.
        ge.tex_enable = true;
        ge.tex_format = 5; // 8-bit palette index
        ge.tex_func = 3;
        ge.tex_addr = RAM_BASE + 64;
        ge.tex_width = 1;
        ge.tex_height = 1;
        ge.tex_buf_width = 1;
        ge.clut[0] = 0xff11_2233;
        ge.clut[1] = 0xff44_5566;
        mem.write_u16(RAM_BASE + 14, 64);
        mem.write_u16(RAM_BASE + 16, 64);

        let draw = |ge: &mut GeState, mem: &mut PspMemory| {
            ge.vaddr = RAM_BASE;
            ge.draw_prim(mem, 6, 2);
            ge.scaled_framebuffer(mem, VRAM_BASE, 512, 3).unwrap()[0]
        };
        assert_eq!(draw(&mut ge, &mut mem), 0xff11_2233);
        assert_eq!(ge.opaque_sprites.len(), 1);
        assert_eq!(draw(&mut ge, &mut mem), 0xff11_2233);
        assert_eq!(ge.opaque_sprites.len(), 1);

        ge.clut[0] = 0xff77_8899;
        assert_eq!(draw(&mut ge, &mut mem), 0xff77_8899);
        mem.write_u8(ge.tex_addr, 1);
        assert_eq!(draw(&mut ge, &mut mem), 0xff44_5566);
        ge.alpha_test_enable = true;
        ge.alpha_test_func = 0;
        mem.set_scaled_tracking(true);
        mem.write_u32(VRAM_BASE, 0);
        ge.scaled_framebuffer(&mem, VRAM_BASE, 512, 3);
        assert_eq!(draw(&mut ge, &mut mem), 0);
    }

    #[test]
    fn indexed_glyph_sprites_advance_between_draws() {
        for index_format in [0, 1, 2] {
            let mut mem = PspMemory::new();
            let mut ge = GeState::new();
            ge.vaddr = RAM_BASE;
            ge.iaddr = RAM_BASE + 256;
            ge.vtype = (1 << 23) | (2 << 7) | (index_format << 11);
            for (i, (x, y)) in [(2, 2), (4, 4), (6, 2), (8, 4)].into_iter().enumerate() {
                let address = RAM_BASE + (i * 6) as u32;
                mem.write_u16(address, x);
                mem.write_u16(address + 2, y);
                mem.write_u16(address + 4, 0);
                if index_format == 1 {
                    mem.write_u8(RAM_BASE + 256 + i as u32, i as u8);
                } else {
                    mem.write_u16(RAM_BASE + 256 + (i * 2) as u32, i as u16);
                }
            }
            ge.draw_prim(&mut mem, 6, 2);
            ge.draw_prim(&mut mem, 6, 2);
            assert_eq!(decode_fb_pixel(&mem, VRAM_BASE, 512, 3, 2, 2), 0xFFFF_FFFF);
            assert_eq!(decode_fb_pixel(&mem, VRAM_BASE, 512, 3, 6, 2), 0xFFFF_FFFF);
            assert_eq!(ge.pixels_written, 8);
        }
    }

    #[test]
    fn scaled_stretched_panel_preserves_corner_coverage() {
        let mut mem = PspMemory::new();
        let mut ge = GeState::new();
        ge.vtype = (1 << 23) | (2 << 7) | 2; // Through, i16 position and u16 UV.
        ge.tex_enable = true;
        ge.tex_format = 3;
        ge.tex_func = 3;
        ge.tex_addr = RAM_BASE + 256;
        ge.tex_width = 8;
        ge.tex_height = 8;
        ge.tex_buf_width = 8;
        ge.alpha_blend_enable = true;
        ge.blend_mode = 0x32;

        let panel_color = 0xff12_3456;
        for v in 2..5 {
            for u in 2..5 {
                mem.write_u32(ge.tex_addr + (v * 8 + u) * 4, panel_color);
            }
        }
        let vertices = [
            (10, 10, 2, 2),
            (130, 10, 5, 2),
            (10, 106, 2, 5),
            (130, 106, 5, 5),
        ];
        for (i, (x, y, u, v)) in vertices.into_iter().enumerate() {
            let addr = RAM_BASE + (i * 10) as u32;
            mem.write_u16(addr, u);
            mem.write_u16(addr + 2, v);
            mem.write_u16(addr + 4, x);
            mem.write_u16(addr + 6, y);
            mem.write_u16(addr + 8, 0);
        }

        for scale in [2, 3, 4] {
            ge.set_resolution_scale(scale);
            ge.vaddr = RAM_BASE;
            ge.draw_prim(&mut mem, 4, 4);
            let pixels = ge.scaled_framebuffer(&mem, VRAM_BASE, 512, 3).unwrap();
            for (x, y) in [(12, 13), (127, 13), (12, 102), (127, 102)] {
                let offset = ((y * 480 * scale + x) * scale) as usize;
                assert_eq!(pixels[offset], panel_color, "{scale}x at ({x}, {y})");
            }
        }
    }

    #[test]
    fn indexed_texture_reuses_only_matching_palette_banks() {
        let mut mem = PspMemory::new();
        let mut ge = GeState::new();
        ge.tex_addr = RAM_BASE + 256;
        ge.tex_width = 32;
        ge.tex_buf_width = 32;
        ge.tex_height = 8;
        ge.tex_format = 4;
        ge.clut_mask = 0xff;
        ge.clut_start = 32;
        ge.clut_shift = 1;
        mem.write_bytes(ge.tex_addr, &[0xff; 128]);
        ge.clut[39] = 0xff11_2233;
        let first = ge.prepare_texture(&mem, 2).unwrap();
        assert_eq!(ge.upscaled_textures[first].pixels[0], 0xff11_2233);
        ge.clut[47] = 0xff44_5566;
        assert_eq!(ge.prepare_texture(&mem, 2), Some(first));
        ge.clut[39] = 0xff77_8899;
        let updated = ge.prepare_texture(&mem, 2).unwrap();
        assert_ne!(updated, first);
        assert_eq!(ge.upscaled_textures[updated].pixels[0], 0xff77_8899);

        ge.tex_format = 5;
        ge.clut_shift = 0;
        ge.clut_start = 0;
        let wide = ge.prepare_texture(&mem, 2).unwrap();
        ge.clut[255] = 0xffaa_bbcc;
        let changed = ge.prepare_texture(&mem, 2).unwrap();
        assert_ne!(changed, wide);
        assert_eq!(ge.upscaled_textures[changed].pixels[0], 0xffaa_bbcc);
    }

    #[test]
    fn tracked_rewrites_preserve_queued_pixels_and_reuse_unqueued_slots() {
        let mut mem = PspMemory::new();
        mem.set_scaled_tracking(true);
        let mut ge = GeState::new();
        ge.tex_addr = RAM_BASE;
        ge.tex_format = 3;
        ge.tex_width = 4;
        ge.tex_buf_width = 4;
        ge.tex_height = 4;
        mem.write_u32(RAM_BASE, 0xff00_0000);
        let original = ge.prepare_texture(&mem, 1).unwrap();
        ge.queued_batches.push(Draw3DState {
            world: false,
            use_tex: true,
            upscaled_idx: Some(original),
            ..Default::default()
        });
        let mut last_id = ge.upscaled_textures[original].id;
        for color in 0xff00_0001..=0xff00_0080 {
            mem.write_u32(RAM_BASE, color);
            let idx = ge.prepare_texture(&mem, 1).unwrap();
            assert_ne!(idx, original);
            let entry = &ge.upscaled_textures[idx];
            assert_eq!(entry.pixels[0], color);
            assert!(entry.id > last_id);
            last_id = entry.id;
            assert_eq!(ge.upscaled_textures[original].pixels[0], 0xff00_0000);
            assert_eq!(ge.upscaled_textures.len(), 2);
            assert_eq!(ge.tex_bytes_used, 2 * 4 * 4 * 4);
        }
    }

    #[test]
    fn large_swizzled_atlas_matches_native_samples_and_tracks_writes() {
        let mut mem = PspMemory::new();
        mem.set_scaled_tracking(true);
        let mut ge = GeState::new();
        ge.tex_addr = RAM_BASE + 256;
        ge.tex_format = 5;
        ge.tex_swizzle = true;
        ge.tex_width = 1024;
        ge.tex_buf_width = 1024;
        ge.tex_height = 512;
        ge.clut_mask = 0xff;
        ge.clut = std::array::from_fn(|i| 0xff00_0000 | i as u32);
        let bytes: Vec<_> = (0..1024 * 512u32).map(|i| (i ^ (i >> 8)) as u8).collect();
        mem.write_bytes(ge.tex_addr, &bytes);

        let idx = ge.prepare_texture(&mem, 4).unwrap();
        let atlas = &ge.upscaled_textures[idx];
        assert_eq!((atlas.width, atlas.height, atlas.scale), (1024, 512, 1));
        for (i, &pixel) in atlas.pixels.iter().enumerate() {
            let (u, v) = (i as i32 % 1024, i as i32 / 1024);
            assert_eq!(pixel, ge.sample_texel_uv(&mem, u, v));
        }
        assert_eq!(ge.prepare_texture(&mem, 1), Some(idx));
        let last = ge.tex_addr + bytes.len() as u32 - 1;
        mem.write_u8(last, 42);
        let updated = ge.prepare_texture(&mem, 1).unwrap();
        assert_eq!(
            ge.upscaled_textures[updated].pixels.last(),
            Some(&0xff00_002a)
        );

        ge.tex_width = 2048;
        assert!(ge.prepare_texture(&mem, 1).is_none());
    }

    #[test]
    fn dxt_textures_decode_psp_block_layout_and_bypass_clut_checks() {
        let mut mem = PspMemory::new();
        let mut ge = GeState::new();
        ge.tex_addr = RAM_BASE + 512;
        ge.tex_width = 4;
        ge.tex_height = 4;
        ge.tex_buf_width = 4;

        // DXT1 (format 8): c0=0x0000 <= c1=0xFFFF enables 1-bit alpha on selector 3.
        ge.tex_format = 8;
        let dxt1 = [0b11_10_01_00u8, 0, 0, 0, 0x00, 0x00, 0xFF, 0xFF];
        mem.write_bytes(ge.tex_addr, &dxt1);
        let idx = ge.prepare_texture(&mem, 1).unwrap();
        let tex = &ge.upscaled_textures[idx];
        assert_eq!(tex.pixels[0], 0xFF00_0000);
        assert_eq!(tex.pixels[1], 0xFFFF_FFFF);
        assert_eq!(tex.pixels[2], 0xFF7F_7F7F);
        assert_eq!(tex.pixels[3], 0x0000_0000);
        for x in 0..4 {
            assert_eq!(tex.pixels[x], ge.sample_texel_uv(&mem, x as i32, 0));
        }
        ge.clut[0] ^= 0x0011_2233;
        assert_eq!(ge.prepare_texture(&mem, 1), Some(idx));

        // DXT3 (format 9): always 4-color RGB interpolation + 4-bit alpha nibbles.
        ge.tex_format = 9;
        let dxt3 = [
            0b11_10_01_00u8,
            0,
            0,
            0,
            0x00,
            0x00,
            0x00,
            0xF8, // pure red (top 5 bits = 31)
            0xA5,
            0x0F,
            0,
            0,
            0,
            0,
            0,
            0,
        ];
        mem.write_bytes(ge.tex_addr + 64, &dxt3);
        ge.tex_addr += 64;
        let idx3 = ge.prepare_texture(&mem, 1).unwrap();
        let tex3 = &ge.upscaled_textures[idx3];
        assert_eq!(tex3.pixels[0], (5 * 17) << 24);
        assert_eq!(tex3.pixels[1], ((10 * 17) << 24) | 0x0000_00FF);
        assert_eq!(tex3.pixels[2], ((15 * 17) << 24) | 0x0000_0055);
        assert_eq!(tex3.pixels[3], 0x0000_00AA);

        // DXT5 (format 10): 3-bit alpha codes with alpha0=200 > alpha1=60.
        ge.tex_format = 10;
        let dxt5 = [
            0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF,
            0b00_010_001 | (0b011 << 6), // idx0=1 (60), idx1=2 ((6*200+60)/7=180), idx2=3 ((5*200+2*60)/7=160)
            0, 0, 0, 0, 0, 200, 60,
        ];
        mem.write_bytes(ge.tex_addr + 64, &dxt5);
        ge.tex_addr += 64;
        let idx5 = ge.prepare_texture(&mem, 1).unwrap();
        let tex5 = &ge.upscaled_textures[idx5];
        assert_eq!(tex5.pixels[0] >> 24, 60);
        assert_eq!(tex5.pixels[1] >> 24, 180);
        assert_eq!(tex5.pixels[2] >> 24, 160);
    }

    #[test]
    fn scale2x_matches_scalar_rule_at_edges_and_across_vector_groups() {
        for w in 1usize..=19 {
            for h in [1usize, 2, 7] {
                let src: Vec<u32> = (0..w * h)
                    .map(|i| [0, 0xff11_2233, 0x8011_2233, 0xffff_ffff][((i * 7) ^ (i / 3)) % 4])
                    .collect();
                let scaled = scale2x_rgba(&src, w, h);
                for y in 0..h {
                    for x in 0..w {
                        let p = src[y * w + x];
                        let up = src[y.saturating_sub(1) * w + x];
                        let down = src[(y + 1).min(h - 1) * w + x];
                        let left = src[y * w + x.saturating_sub(1)];
                        let right = src[y * w + (x + 1).min(w - 1)];
                        for (dy, v) in [up, down].into_iter().enumerate() {
                            for (dx, u) in [left, right].into_iter().enumerate() {
                                let expected = if left != right && up != down && u == v {
                                    u
                                } else {
                                    p
                                };
                                assert_eq!(scaled[(2 * y + dy) * 2 * w + 2 * x + dx], expected);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn upscaled_texture_smooths_diagonal_and_tracks_writes() {
        let mut mem = PspMemory::new();
        let mut ge = GeState::new();
        let a = 0xffd0_d0d0u32;
        let b = 0xffb0_b0b0u32;
        // 3x3 diagonal:
        // b a b
        // a b b
        // b b b
        let tex_addr = RAM_BASE + 256;
        let pixels = [b, a, b, a, b, b, b, b, b];
        for (i, &px) in pixels.iter().enumerate() {
            mem.write_u32(tex_addr + (i * 4) as u32, px);
        }
        ge.tex_enable = true;
        ge.tex_format = 3;
        ge.tex_func = 3;
        ge.tex_addr = tex_addr;
        ge.tex_width = 3;
        ge.tex_height = 3;
        ge.tex_buf_width = 3;

        for scale in [2u32, 3, 8] {
            ge.set_resolution_scale(scale);
            let idx = ge
                .prepare_texture(&mem, ge.resolution_scale)
                .expect("upscaled texture");
            let up = &ge.upscaled_textures[idx];
            let expected_scale = scale.min(4);
            assert_eq!(up.width, 3 * expected_scale);
            assert_eq!(up.height, 3 * expected_scale);
            // Center texel (1,1) is `b`, adjacent to `a` on its top-left diagonal.
            // xBRZ 2x anti-aliases the corner (3/4 toward `a`); 3x/4x fill it with `a`.
            let corner = sample_upscaled_coords(
                up,
                expected_scale as i32,
                expected_scale as i32,
                true,
                true,
            );
            if expected_scale == 2 {
                assert_ne!(corner, b);
                assert!((corner & 0xff) > (b & 0xff) && (corner & 0xff) <= (a & 0xff));
            } else {
                assert_eq!(corner, a);
            }
        }

        // Mutating texture memory creates a fresh cache entry reflecting the new texel.
        ge.set_resolution_scale(4);
        let prev_len = ge.upscaled_textures.len();
        mem.write_u32(tex_addr + 4, b);
        let idx = ge.prepare_texture(&mem, 4).expect("re-upscaled texture");
        assert_eq!(ge.upscaled_textures.len(), prev_len + 1);
        assert_eq!(
            sample_upscaled_coords(&ge.upscaled_textures[idx], 4, 4, true, true),
            b
        );
    }

    #[test]
    fn repeated_textures_wrap_negative_coordinates() {
        assert_eq!(texture_coordinate(-1, 16, false), 15);
        assert_eq!(texture_coordinate(-17, 16, false), 15);
        assert_eq!(texture_coordinate(-1, 24, false), 23);
        assert_eq!(texture_coordinate(-17, 16, true), 0);
        assert_eq!(texture_coordinate(17, 16, true), 15);
    }

    #[test]
    fn linear_texture_filter_blends_at_a_repeated_seam() {
        let texels = [0x2000_20ff, 0xa0ff_0000];
        let sample = |x, _| texels[texture_coordinate(x, 2, false) as usize];
        assert_eq!(sample_bilinear(0x8000, 0x8000, sample), texels[0]);
        assert_eq!(sample_bilinear(-0x8000, 0x8000, sample), texels[1]);
        assert_eq!(sample_bilinear(0, 0x8000, sample), 0x6080_1080);
    }

    #[test]
    fn clear_mode_and_ztest_keep_closer_triangles() {
        let mut mem = PspMemory::new();
        let mut ge = GeState::new();
        ge.fb_ptr = VRAM_BASE;
        ge.fb_width = 512;
        ge.pixel_format = 3;
        ge.zbuf_ptr = VRAM_BASE + 0x8_8000;
        ge.zbuf_width = 512;

        // Clear color + Z to 0xFFFF via through-sprite in clear mode (1x).
        ge.vaddr = RAM_BASE;
        ge.vtype = (1 << 23) | (7 << 2) | (2 << 7); // through + 8888 col + i16 pos
        for (i, (x, y, z)) in [(0i16, 0i16, 0u16), (10, 10, 0xFFFF)]
            .into_iter()
            .enumerate()
        {
            let a = RAM_BASE + (i * 12) as u32;
            mem.write_u32(a, 0xff11_2233);
            mem.write_u16(a + 4, x as u16);
            mem.write_u16(a + 6, y as u16);
            mem.write_u16(a + 8, z);
        }
        ge.clear_mode = true;
        ge.clear_flags = 7;
        ge.draw_prim(&mut mem, 6, 2);
        ge.clear_mode = false;
        assert_eq!(
            read_fb_pixel(&mem, ge.fb_ptr, ge.fb_width, 3, 2, 2),
            0xff11_2233
        );
        assert_eq!(
            mem.read_u16(z_addr(ge.zbuf_ptr, ge.zbuf_width, 2, 2)),
            0xFFFF
        );

        ge.ztest_enable = true;
        ge.ztest_func = 5; // LEQUAL
        let near_v = |sx, sy| Vertex3D {
            sx,
            sy,
            sz: 100.0,
            inv_w: 1.0,
            u: 0.0,
            v: 0.0,
            col: 0xff00_ff00,
        };
        let far_v = |sx, sy| Vertex3D {
            sx,
            sy,
            sz: 500.0,
            inv_w: 1.0,
            u: 0.0,
            v: 0.0,
            col: 0xff00_00ff,
        };
        ge.raster_triangle(
            &mut mem,
            near_v(0.0, 0.0),
            near_v(6.0, 0.0),
            near_v(0.0, 6.0),
            false,
        );
        ge.raster_triangle(
            &mut mem,
            far_v(0.0, 0.0),
            far_v(6.0, 0.0),
            far_v(0.0, 6.0),
            false,
        );
        assert_eq!(
            read_fb_pixel(&mem, ge.fb_ptr, ge.fb_width, 3, 1, 1),
            0xff00_ff00
        );

        // Native-size rendering can also use the parallel framebuffer.
        for scale in [1, 2] {
            mem.set_scaled_tracking(true);
            ge.set_render_resolution(scale, true);
            ge.sync_scaled_surface(&mem, ge.fb_ptr, ge.fb_width, ge.pixel_format);
            ge.clear_mode = true;
            ge.vaddr = RAM_BASE;
            ge.draw_prim(&mut mem, 6, 2);
            ge.clear_mode = false;
            ge.raster_triangle(
                &mut mem,
                near_v(0.0, 0.0),
                near_v(6.0, 0.0),
                near_v(0.0, 6.0),
                false,
            );
            ge.raster_triangle(
                &mut mem,
                far_v(0.0, 0.0),
                far_v(6.0, 0.0),
                far_v(0.0, 6.0),
                false,
            );
            let scaled = ge
                .scaled_framebuffer(&mem, ge.fb_ptr, ge.fb_width, 3)
                .unwrap();
            let offset = (scale * (480 * scale + 1)) as usize;
            assert_eq!(scaled[offset], 0xff00_ff00);
        }
    }

    #[test]
    fn cull_mode_skips_backfacing_triangles() {
        let mut mem = PspMemory::new();
        let mut ge = GeState::new();
        ge.cull_enable = true;
        ge.cull_mode = 0; // cull CW (area <= 0 in Y-down screen space), keep CCW (area > 0)
        let v = |sx, sy| Vertex3D {
            sx,
            sy,
            sz: 0.0,
            inv_w: 1.0,
            u: 0.0,
            v: 0.0,
            col: 0xffff_ffff,
        };
        // CW in Y-down screen space: area < 0 -> culled.
        ge.raster_triangle(&mut mem, v(0.0, 0.0), v(8.0, 0.0), v(0.0, 8.0), false);
        assert_eq!(ge.pixels_written, 0);
        // CCW in Y-down screen space: area > 0 -> drawn.
        ge.raster_triangle(&mut mem, v(0.0, 0.0), v(0.0, 8.0), v(8.0, 0.0), false);
        assert!(ge.pixels_written > 0);
    }

    #[test]
    fn lighting_shades_normals_with_material_diffuse_and_ambient() {
        let mut ge = GeState::new();
        ge.lighting_enable = true;
        ge.light_enable[0] = true;
        ge.light_type[0] = 0;
        ge.light_pos[0] = [0.0, 0.0, 1.0];
        ge.light_ambient[0] = 0x0040_4040;
        ge.light_diffuse[0] = 0x0080_8080;
        ge.ambient_color = 0x0000_0000;
        ge.material_ambient = 0x00ff_ffff;
        ge.material_diffuse = 0x0040_6090; // R=0x90, G=0x60, B=0x40 in ABGR
        ge.material_alpha = 0xff;
        let lc = ge.build_draw_light_cache();
        let front = lc.shade(None, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let back = lc.shade(None, [0.0, 0.0, 0.0], [0.0, 0.0, -1.0]);
        assert!((front & 0xFF) > (back & 0xFF));
        assert!(((front >> 16) & 0xFF) < (front & 0xFF));
    }

    #[test]
    fn confirmation_cues_are_observed_when_skip_render_is_enabled() {
        let mut mem = PspMemory::new();
        let mut ge = GeState::new();
        ge.confirmation_cues = Some(Default::default());
        ge.skip_render = true;
        ge.tex_enable = true;
        ge.tex_addr = VRAM_BASE;
        // through | i16 tex (2) | 8888 col (7) | i16 pos (2)
        ge.vtype = (1 << 23) | 2 | (7 << 2) | (2 << 7);
        ge.vaddr = RAM_BASE;
        // Stride with tex(4) + col(4) + pos(6, align 2) = 14 -> align 4 = 16 bytes per vertex.
        for (i, (u, v, x, y)) in [(32i16, 144i16, 128i16, 111i16), (46, 161, 134, 124)]
            .into_iter()
            .enumerate()
        {
            let a = RAM_BASE + (i * 16) as u32;
            mem.write_u16(a, u as u16);
            mem.write_u16(a + 2, v as u16);
            mem.write_u32(a + 4, 0xffff_ffff);
            mem.write_u16(a + 8, x as u16);
            mem.write_u16(a + 10, y as u16);
            mem.write_u16(a + 12, 0);
        }
        ge.draw_prim(&mut mem, 6, 2);
        assert_eq!(ge.pixels_written, 0);
        let cues = ge.confirmation_cues.take().unwrap();
        assert_eq!(cues.observed_count(), 1);
    }

    #[test]
    fn charge_blade_emits_depth_tested_native_3d_triangles_once_per_list() {
        let mut ge = GeState::new();
        ge.buffered_rendering = true;
        let mut view = [0.0_f32; 16];
        view[0] = 1.0;
        view[5] = 1.0;
        view[10] = 1.0;
        view[13] = -100.0;
        view[14] = -320.0;
        view[15] = 1.0;
        let mut proj = [0.0_f32; 16];
        proj[0] = 1.4;
        proj[5] = 2.4;
        proj[10] = -1.0;
        proj[11] = -1.0;
        let mut pass = ScenePass {
            hunter_world: identity_mtx(),
            chest: identity_mtx(),
            cam: SceneCamera {
                view_mtx: view,
                proj_mtx: proj,
                vp_xscale: 240.0,
                vp_yscale: -136.0,
                vp_xoffset: 240.0,
                vp_yoffset: 136.0,
            },
            vp_zscale: 32767.5,
            vp_zoffset: 32767.5,
            min_z: 0,
            max_z: 0xFFFF,
            z_func: 5,
            fb_key: (0, 512, 3),
            z_key: (0x0010_0000, 512),
        };
        ge.charge_blade_visual = Some((
            crate::charge_blade::VisualSnapshot {
                phial_type: crate::charge_blade::PhialType::Impact,
                mode: crate::charge_blade::Mode::Axe,
                current_move: crate::charge_blade::Move::SuperAmpedElementDischarge,
                move_progress: 0.5,
                drawn: true,
                phial_energy: 70,
                phials: 5,
                shield_timer: 60.0,
                guard_point: true,
                burst_pulse: 0.8,
                burst_count: 4,
                hunter_pos: [0.0, 0.0, 0.0],
                walking: false,
                stance_phase: 0.,
                hunter_yaw: Some(0.25),
            },
            1.0,
        ));
        ge.emit_charge_blade(pass);
        let first_count = ge.queued_tris.len();
        assert!(first_count > 100);
        assert!(ge.queued_batches[0].use_tex && !ge.queued_batches[1].use_tex);
        let slot=ge.queued_batches[0].upscaled_idx.unwrap();
        assert_eq!(ge.weapon_finish(),slot);
        let texture = &ge.upscaled_textures[slot];
        let expected = if cfg!(local_charge_blade) { 256 } else { 128 };
        assert_eq!(texture.pixels.len(), 128 * expected);
        assert_eq!(texture.uv_scale, [1. / 128., 1. / expected as f32]);
        assert_eq!(ge.queued_batches.len(), 2);
        assert!(ge.queued_batches[0].z_en && ge.queued_batches[0].z_write && !ge.queued_batches[0].a_blend);
        assert!(ge.queued_batches[1].z_en && !ge.queued_batches[1].z_write && ge.queued_batches[1].a_blend);
        ge.emit_charge_blade(pass);
        assert_eq!(ge.queued_tris.len(), first_count);

        // The same actor snapshot should move with the animated spine.
        let mut sample = |offset: f32| {
            ge.queued_tris.clear();
            ge.cb_drawn = false;
            pass.chest[13] = 100.;
            pass.chest[12] = offset;
            let v = &mut ge.charge_blade_visual.as_mut().unwrap().0;
            v.drawn = false;
            v.mode = crate::charge_blade::Mode::Sword;
            v.current_move = crate::charge_blade::Move::Idle;
            v.shield_timer = 0.;
            v.burst_pulse = 0.;
            ge.emit_charge_blade(pass);
            ge.queued_tris[0].v0.sx
        };
        let rest = sample(0.);
        assert!(sample(25.) > rest + 15.);

        // A torso draw must queue the weapon before any later sprite or HUD draw.
        let mut mem = PspMemory::new();
        let actor = 0x09eb22c0;
        let pmo = 0x09ea12e0;
        for (addr, value) in [
            (0x09fb_e794, 0x09000000),
            (0x09000008, actor),
            (0x088b_6b68, 0x8c42_0008),
            (0x088e_49c8, 0x3042_0008),
            (actor, 0x09100000),
            (0x091000a8, 0x088a_58dc),
            (actor + 0xe04, pmo),
            (actor + 0xe08, 0x040cc000),
            (pmo, 0x006f6d70),
            (pmo + 36, 0x70),
            (pmo + 44, 0x80),
            (pmo + 52, 0x100),
            (pmo + 0x70, 0x200),
            (pmo + 0x78, 0x40),
            (pmo + 0x7c, 0x120),
            (pmo + 0x80, 0x03010500),
            (pmo + 0x110, 0x12004b22),
        ] {
            mem.write_u32(addr, value);
        }
        ge.queued_tris.clear();
        ge.queued_batches.clear();
        ge.cb_drawn = false;
        ge.fb_ptr = VRAM_BASE;
        ge.fb_width = 512;
        ge.vtype = 0x4b22;
        ge.vaddr = 0x040cc040;
        ge.iaddr = RAM_BASE;
        ge.world_mtx = identity_mtx();
        ge.bone_mtx[1] = pass.chest;
        ge.view_mtx = view;
        ge.proj_mtx = proj;
        ge.vp_xscale = 240.;
        ge.vp_yscale = -136.;
        ge.vp_xoffset = 240.;
        ge.vp_yoffset = 136.;
        ge.ztest_enable = true;
        ge.ztest_func = 5;
        ge.draw_prim(&mut mem, 3, 3);
        assert!(ge.cb_drawn && ge.queued_tris.len() > 1);
        assert_eq!(ge.queued_batches[0].upscaled_idx, Some(slot));
    }
}
