use std::collections::HashMap;

use crate::memory::{PspMemory, VRAM_BASE};

pub struct GeState {
    pub base_addr: u32,
    pub vaddr: u32,
    pub iaddr: u32,
    pub vtype: u32,
    pub fb_ptr: u32,
    pub fb_width: u32,
    pub pixel_format: u32,
    pub clear_mode: bool,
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
    pub world_idx: usize,
    pub view_mtx: [f32; 16],
    pub view_idx: usize,
    pub proj_mtx: [f32; 16],
    pub proj_idx: usize,
    pub vp_xscale: f32,
    pub vp_yscale: f32,
    pub vp_xoffset: f32,
    pub vp_yoffset: f32,
    pub list_count: u64,
    pub prim_count: u64,
    pub pixels_written: u64,
    pub callbacks: HashMap<u32, (u32, u32)>,
    pub next_cbid: u32,
}

impl Default for GeState {
    fn default() -> Self {
        Self::new()
    }
}

fn identity_mtx() -> [f32; 16] {
    [
        1.0, 0.0, 0.0, 0.0,
        0.0, 1.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]
}

impl GeState {
    pub fn new() -> Self {
        Self {
            base_addr: 0,
            vaddr: 0,
            iaddr: 0,
            vtype: 0,
            fb_ptr: VRAM_BASE,
            fb_width: 512,
            pixel_format: 3,
            clear_mode: false,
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
            world_idx: 0,
            view_mtx: identity_mtx(),
            view_idx: 0,
            proj_mtx: identity_mtx(),
            proj_idx: 0,
            vp_xscale: 240.0,
            vp_yscale: -136.0,
            vp_xoffset: 240.0,
            vp_yoffset: 136.0,
            list_count: 0,
            prim_count: 0,
            pixels_written: 0,
            callbacks: HashMap::new(),
            next_cbid: 1,
        }
    }

    pub fn execute_list(
        &mut self,
        mem: &mut PspMemory,
        mut pc: u32,
        stall: u32,
    ) -> Option<String> {
        self.list_count += 1;
        let mut call_stack: Vec<u32> = Vec::new();
        let mut cmds = 0usize;

        while cmds < 20_000 {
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
                0x01 => self.vaddr = self.base_addr | arg,
                0x02 => self.iaddr = self.base_addr | arg,
                0x04 => {
                    let prim_type = (arg >> 16) & 0x7;
                    let count = (arg & 0xFFFF) as usize;
                    self.prim_count += 1;
                    self.draw_prim(mem, prim_type, count);
                }
                0x08 => pc = self.base_addr | (arg & !3),
                0x0A => {
                    call_stack.push(pc);
                    pc = self.base_addr | (arg & !3);
                }
                0x0B => {
                    if let Some(ret) = call_stack.pop() {
                        pc = ret;
                    } else {
                        break;
                    }
                }
                0x0C | 0x0F => break,
                0x10 => self.base_addr = (arg & 0x000F_0000) << 8,
                0x12 => self.vtype = arg,
                0x1E => self.tex_enable = (arg & 1) != 0,
                0x21 => self.alpha_blend_enable = (arg & 1) != 0,
                0x22 => self.alpha_test_enable = (arg & 1) != 0,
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
                0x45 => self.vp_xoffset = f24_to_f32(arg),
                0x46 => self.vp_yoffset = f24_to_f32(arg),
                0x9C => {
                    let lo = arg & 0x00FF_FFFF;
                    self.fb_ptr = VRAM_BASE | ((self.fb_ptr & 0x00F0_0000) | lo);
                }
                0x9D => {
                    let hi = (arg & 0x00FF_FFFF) << 8;
                    self.fb_ptr = VRAM_BASE | ((self.fb_ptr & 0x00FF_FFFF) | (hi & 0x00F0_0000));
                    self.fb_width = (arg & 0x07FF).max(64);
                }
                0xA0 => self.tex_addr = (self.tex_addr & 0xFF00_0000) | arg,
                0xA8 => {
                    self.tex_addr = (self.tex_addr & 0x00FF_FFFF) | ((arg & 0x00FF_0000) << 8);
                    self.tex_buf_width = (arg & 0x07FF).max(1);
                }
                0xB0 => self.clut_addr = (self.clut_addr & 0xFF00_0000) | arg,
                0xB1 => self.clut_addr = (self.clut_addr & 0x00FF_FFFF) | ((arg & 0x00FF_0000) << 8),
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
                    let entries = if self.clut_format == 3 { blocks * 8 } else { blocks * 16 }.min(256);
                    for i in 0..entries {
                        self.clut[i] = match self.clut_format {
                            0 => decode_5650(mem.read_u16(self.clut_addr.wrapping_add((i * 2) as u32))),
                            1 => decode_5551(mem.read_u16(self.clut_addr.wrapping_add((i * 2) as u32))),
                            2 => decode_4444(mem.read_u16(self.clut_addr.wrapping_add((i * 2) as u32))),
                            3 => mem.read_u32(self.clut_addr.wrapping_add((i * 4) as u32)),
                            _ => 0xFFFF_FFFF,
                        };
                    }
                }
                0xC5 => {
                    self.clut_format = arg & 0x3;
                    self.clut_shift = (arg >> 2) & 0x1F;
                    self.clut_mask = (arg >> 8) & 0xFF;
                    self.clut_start = ((arg >> 16) & 0x1F) << 4;
                }
                0xC9 => self.tex_func = arg,
                0xD2 => self.pixel_format = arg & 0x3,
                0xD3 => self.clear_mode = (arg & 1) != 0,
                0xD4 => {
                    self.scissor_x1 = (arg & 0x3FF) as i32;
                    self.scissor_y1 = ((arg >> 10) & 0x3FF) as i32;
                }
                0xD5 => {
                    self.scissor_x2 = (arg & 0x3FF) as i32;
                    self.scissor_y2 = ((arg >> 10) & 0x3FF) as i32;
                }
                0xDB => {
                    self.alpha_test_func = arg & 0x7;
                    self.alpha_test_ref = (arg >> 8) & 0xFF;
                    self.alpha_test_mask = (arg >> 16) & 0xFF;
                }
                0xDF => self.blend_mode = arg,
                0xE0 => self.blend_sfix = arg & 0x00FF_FFFF,
                0xE1 => self.blend_dfix = arg & 0x00FF_FFFF,
                _ => {}
            }
        }

        Some(format!(
            "[GE] List #{} ({} cmds, fb=0x{:08X}, w={}, prims={}, px={})",
            self.list_count, cmds, self.fb_ptr, self.fb_width, self.prim_count, self.pixels_written
        ))
    }

    fn draw_prim(&mut self, mem: &mut PspMemory, prim_type: u32, count: usize) {
        if count == 0 {
            return;
        }
        let through = (self.vtype & (1 << 23)) != 0;
        let tex_fmt = self.vtype & 0x3;
        let col_fmt = (self.vtype >> 2) & 0x7;
        let nrm_fmt = (self.vtype >> 5) & 0x3;
        let pos_fmt = (self.vtype >> 7) & 0x3;
        let weight_fmt = (self.vtype >> 9) & 0x3;
        let idx_fmt = (self.vtype >> 11) & 0x3;

        if idx_fmt == 3 || weight_fmt != 0 || pos_fmt == 0 {
            return;
        }

        let tex_size = match tex_fmt { 1 => 2, 2 => 4, 3 => 8, _ => 0 };
        let col_size = match col_fmt { 4 | 5 | 6 => 2, 7 => 4, _ => 0 };
        let nrm_size = match nrm_fmt { 1 => 3, 2 => 6, 3 => 12, _ => 0 };
        let pos_size = match pos_fmt { 1 => 3, 2 => 6, 3 => 12, _ => 0 };

        let tex_align = if tex_fmt == 3 { 4 } else if tex_fmt == 2 { 2 } else { 1 };
        let col_align = if col_fmt == 7 { 4 } else if col_fmt >= 4 { 2 } else { 1 };
        let pos_align = if pos_fmt == 3 { 4 } else if pos_fmt == 2 { 2 } else { 1 };
        let max_align = tex_align.max(col_align).max(pos_align).max(1);

        let align_up = |v: usize, a: usize| (v + a - 1) & !(a - 1);
        let tex_off = 0usize;
        let col_off = align_up(tex_off + tex_size, col_align);
        let nrm_off = align_up(col_off + col_size, 1);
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

        if through && prim_type == 6 && count >= 2 {
            let mut idx = 0usize;
            while idx + 1 < count {
                let v0 = vertex_address(mem, idx);
                let v1 = vertex_address(mem, idx + 1);
                let (x0, y0, _) = read_pos_3d(mem, v0.wrapping_add(pos_off as u32), pos_fmt);
                let (x1, y1, _) = read_pos_3d(mem, v1.wrapping_add(pos_off as u32), pos_fmt);
                if std::env::var_os("MHP3RD_FONT_TRACE").is_some()
                    && (20.0..210.0).contains(&y0) && (20.0..110.0).contains(&x0)
                {
                    use std::io::Write;
                    if let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true)
                        .open(std::env::temp_dir().join("mhp3rd-font-vertices.log")) {
                        let _ = writeln!(log, "count={count} idx={idx} xy={x0},{y0}:{x1},{y1} vtype={:08x} addr={vertex_base:08x} stride={stride} tex={:08x}", self.vtype, self.tex_addr);
                        if x0 == 74.0 && y0 == 59.0 {
                            for offset in [32u32, 64, 96] {
                                let prev = vertex_base.wrapping_sub(offset);
                                let (x, y, _) = read_pos_3d(mem, prev.wrapping_add(pos_off as u32), pos_fmt);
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

                if std::env::var_os("MHP3RD_FONT_TRACE").is_some()
                    && (x1 - x0).abs() <= 40.0 && (y1 - y0).abs() <= 40.0
                    && (0.0..300.0).contains(&x0) && (20.0..250.0).contains(&y0)
                {
                    use std::io::Write;
                    if let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true)
                        .open(std::env::temp_dir().join("mhp3rd-font-trace.log"))
                    {
                        let _ = writeln!(log, "sprite xy={x0},{y0}:{x1},{y1} uv={u0},{v_0}:{u1},{v_1} tex={:08x} fmt={} stride={} clut={:08x} func={:x} color={color:08x} blend={:x} alpha={} test={}:{}:{} scissor={},{},{},{}", self.tex_addr, self.tex_format, self.tex_buf_width, self.clut_addr, self.tex_func, self.blend_mode, self.alpha_blend_enable, self.alpha_test_enable, self.alpha_test_func, self.alpha_test_ref, self.scissor_x1, self.scissor_y1, self.scissor_x2, self.scissor_y2);
                    }
                }

                let (min_x, max_x, lu0, lu1) = if x0 <= x1 {
                    ((x0 as i32).clamp(0, 480), (x1 as i32).clamp(0, 480), u0, u1)
                } else {
                    ((x1 as i32).clamp(0, 480), (x0 as i32).clamp(0, 480), u1, u0)
                };
                let (min_y, max_y, lv0, lv1) = if y0 <= y1 {
                    ((y0 as i32).clamp(0, 272), (y1 as i32).clamp(0, 272), v_0, v_1)
                } else {
                    ((y1 as i32).clamp(0, 272), (y0 as i32).clamp(0, 272), v_1, v_0)
                };
                let sx1 = self.scissor_x1.clamp(0, 479);
                let sy1 = self.scissor_y1.clamp(0, 271);
                let sx2 = (self.scissor_x2 + 1).clamp(0, 480);
                let sy2 = (self.scissor_y2 + 1).clamp(0, 272);
                let cx0 = min_x.max(sx1);
                let cx1 = max_x.min(sx2);
                let cy0 = min_y.max(sy1);
                let cy1 = max_y.min(sy2);
                let w = (max_x - min_x).max(1) as f32;
                let h = (max_y - min_y).max(1) as f32;

                for y in cy0..cy1 {
                    let ty = (y - min_y) as f32 / h;
                    let tv = (lv0 + (lv1 - lv0) * ty).max(0.0) as u32;
                    for x in cx0..cx1 {
                        let px_col = if self.tex_enable && tex_size > 0 && self.tex_addr != 0 {
                            let tx = (x - min_x) as f32 / w;
                            let tu = (lu0 + (lu1 - lu0) * tx).max(0.0) as u32;
                            let texel = self.sample_texel_uv(mem, tu, tv);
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
                            let dst = read_fb_pixel(mem, self.fb_ptr, self.fb_width, self.pixel_format, x as u32, y as u32);
                            blend_ge(px_col, dst, self.blend_mode, self.blend_sfix, self.blend_dfix)
                        } else {
                            px_col
                        };
                        write_fb_pixel(mem, self.fb_ptr, self.fb_width, self.pixel_format, x as u32, y as u32, final_col);
                        self.pixels_written += 1;
                    }
                }
                idx += 2;
            }
            return;
        }

        // Triangle / TriangleStrip / TriangleFan (prim_type 3, 4, 5)
        if matches!(prim_type, 3 | 4 | 5) && count >= 3 {
            let mut verts = Vec::with_capacity(count);
            for i in 0..count {
                let va = vertex_address(mem, i);
                let (px, py, pz) = read_pos_3d(mem, va.wrapping_add(pos_off as u32), pos_fmt);
                let (sx, sy) = if through {
                    (px, py)
                } else {
                    self.project_vertex(px, py, pz)
                };
                let (u, v) = if tex_size > 0 {
                    read_uv(mem, va.wrapping_add(tex_off as u32), tex_fmt)
                } else {
                    (0.0, 0.0)
                };
                let col = if col_size > 0 {
                    read_color(mem, va.wrapping_add(col_off as u32), col_fmt)
                } else {
                    0xFFFF_FFFF
                };
                verts.push((sx, sy, u, v, col));
            }

            let tris: Vec<(usize, usize, usize)> = match prim_type {
                3 => (0..count / 3).map(|t| (t * 3, t * 3 + 1, t * 3 + 2)).collect(),
                4 => (0..count - 2)
                    .map(|i| if i % 2 == 0 { (i, i + 1, i + 2) } else { (i + 1, i, i + 2) })
                    .collect(),
                5 => (1..count - 1).map(|i| (0, i, i + 1)).collect(),
                _ => Vec::new(),
            };

            let use_tex = self.tex_enable && tex_size > 0 && self.tex_addr != 0;
            for (i0, i1, i2) in tris {
                self.raster_triangle(mem, verts[i0], verts[i1], verts[i2], use_tex);
            }
        }
    }

    fn project_vertex(&self, x: f32, y: f32, z: f32) -> (f32, f32) {
        let wx = self.world_mtx[0] * x + self.world_mtx[4] * y + self.world_mtx[8] * z + self.world_mtx[12];
        let wy = self.world_mtx[1] * x + self.world_mtx[5] * y + self.world_mtx[9] * z + self.world_mtx[13];
        let wz = self.world_mtx[2] * x + self.world_mtx[6] * y + self.world_mtx[10] * z + self.world_mtx[14];

        let vx = self.view_mtx[0] * wx + self.view_mtx[4] * wy + self.view_mtx[8] * wz + self.view_mtx[12];
        let vy = self.view_mtx[1] * wx + self.view_mtx[5] * wy + self.view_mtx[9] * wz + self.view_mtx[13];
        let vz = self.view_mtx[2] * wx + self.view_mtx[6] * wy + self.view_mtx[10] * wz + self.view_mtx[14];

        let cx = self.proj_mtx[0] * vx + self.proj_mtx[4] * vy + self.proj_mtx[8] * vz + self.proj_mtx[12];
        let cy = self.proj_mtx[1] * vx + self.proj_mtx[5] * vy + self.proj_mtx[9] * vz + self.proj_mtx[13];
        let cw = self.proj_mtx[3] * vx + self.proj_mtx[7] * vy + self.proj_mtx[11] * vz + self.proj_mtx[15];

        let inv_w = if cw.abs() > 1e-6 { 1.0 / cw } else { 1.0 };
        let sx = (cx * inv_w) * self.vp_xscale + self.vp_xoffset;
        let sy = (cy * inv_w) * self.vp_yscale + self.vp_yoffset;
        (sx, sy)
    }

    fn raster_triangle(
        &mut self,
        mem: &mut PspMemory,
        v0: (f32, f32, f32, f32, u32),
        v1: (f32, f32, f32, f32, u32),
        v2: (f32, f32, f32, f32, u32),
        use_tex: bool,
    ) {
        let min_x = (v0.0.min(v1.0).min(v2.0).floor() as i32).max(self.scissor_x1).clamp(0, 479);
        let max_x = (v0.0.max(v1.0).max(v2.0).ceil() as i32).min(self.scissor_x2).clamp(0, 479);
        let min_y = (v0.1.min(v1.1).min(v2.1).floor() as i32).max(self.scissor_y1).clamp(0, 271);
        let max_y = (v0.1.max(v1.1).max(v2.1).ceil() as i32).min(self.scissor_y2).clamp(0, 271);

        let area = edge(v0.0, v0.1, v1.0, v1.1, v2.0, v2.1);
        if area.abs() < 1e-4 {
            return;
        }
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let w0 = edge(v1.0, v1.1, v2.0, v2.1, px, py) / area;
                let w1 = edge(v2.0, v2.1, v0.0, v0.1, px, py) / area;
                let w2 = edge(v0.0, v0.1, v1.0, v1.1, px, py) / area;
                if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                    let src = if use_tex {
                        let u = (w0 * v0.2 + w1 * v1.2 + w2 * v2.2).max(0.0) as u32;
                        let v = (w0 * v0.3 + w1 * v1.3 + w2 * v2.3).max(0.0) as u32;
                        let texel = self.sample_texel_uv(mem, u, v);
                        apply_tex_func(texel, v0.4, self.tex_func)
                    } else {
                        v0.4
                    };
                    if !alpha_test_pass(
                        src,
                        self.alpha_test_enable,
                        self.alpha_test_func,
                        self.alpha_test_ref,
                        self.alpha_test_mask,
                    ) {
                        continue;
                    }
                    let final_col = if self.alpha_blend_enable {
                        let dst = read_fb_pixel(mem, self.fb_ptr, self.fb_width, self.pixel_format, x as u32, y as u32);
                        blend_ge(src, dst, self.blend_mode, self.blend_sfix, self.blend_dfix)
                    } else {
                        src
                    };
                    write_fb_pixel(mem, self.fb_ptr, self.fb_width, self.pixel_format, x as u32, y as u32, final_col);
                    self.pixels_written += 1;
                }
            }
        }
    }

    fn sample_texel_uv(&self, mem: &PspMemory, raw_u: u32, raw_v: u32) -> u32 {
        let max_u = self.tex_width.max(1);
        let max_v = self.tex_height.max(1);
        let u = if self.tex_clamp_u {
            raw_u.min(max_u - 1)
        } else {
            raw_u & (max_u - 1)
        };
        let v = if self.tex_clamp_v {
            raw_v.min(max_v - 1)
        } else {
            raw_v & (max_v - 1)
        };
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
}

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

fn apply_tex_func(texel: u32, vert: u32, tex_func: u32) -> u32 {
    let mode = tex_func & 0x7;
    if mode == 3 {
        // REPLACE
        return texel;
    }
    // MODULATE (default): texel * vert / 255
    let r = (((texel & 0xFF) * (vert & 0xFF)) / 255) & 0xFF;
    let g = ((((texel >> 8) & 0xFF) * ((vert >> 8) & 0xFF)) / 255) & 0xFF;
    let b = ((((texel >> 16) & 0xFF) * ((vert >> 16) & 0xFF)) / 255) & 0xFF;
    let a = if (tex_func & 0x100) != 0 {
        ((((texel >> 24) & 0xFF) * ((vert >> 24) & 0xFF)) / 255) & 0xFF
    } else {
        (vert >> 24) & 0xFF
    };
    (a << 24) | (b << 16) | (g << 8) | r
}

fn blend_ge(src: u32, dst: u32, blend_mode: u32, sfix: u32, dfix: u32) -> u32 {
    let op = (blend_mode >> 8) & 0x7;
    let src_a = (src >> 24) & 0xFF;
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
        let s = (sc * sf) / 255;
        let d = (dc * df) / 255;
        match op {
            1 => s.saturating_sub(d),
            2 => d.saturating_sub(s),
            _ => (s + d).min(255),
        }
    };
    let r = chan(src & 0xFF, dst & 0xFF, sfix & 0xFF, dfix & 0xFF);
    let g = chan((src >> 8) & 0xFF, (dst >> 8) & 0xFF, (sfix >> 8) & 0xFF, (dfix >> 8) & 0xFF);
    let b = chan((src >> 16) & 0xFF, (dst >> 16) & 0xFF, (sfix >> 16) & 0xFF, (dfix >> 16) & 0xFF);
    0xFF00_0000 | (b << 16) | (g << 8) | r
}

fn edge(ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32) -> f32 {
    (cx - ax) * (by - ay) - (cy - ay) * (bx - ax)
}

fn f24_to_f32(arg: u32) -> f32 {
    f32::from_bits(arg << 8)
}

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
    0xFF00_0000 | (((c >> 11) & 0x1F) as u32) << 19 | (((c >> 5) & 0x3F) as u32) << 10 | ((c & 0x1F) as u32) << 3
}

fn decode_5551(c: u16) -> u32 {
    let a = if (c & 0x8000) != 0 { 0xFF00_0000 } else { 0 };
    a | (((c >> 10) & 0x1F) as u32) << 19 | (((c >> 5) & 0x1F) as u32) << 11 | ((c & 0x1F) as u32) << 3
}

fn decode_4444(c: u16) -> u32 {
    let a = (((c >> 12) & 0xF) as u32) * 17;
    (a << 24) | (((c >> 8) & 0xF) as u32) << 20 | (((c >> 4) & 0xF) as u32) << 12 | ((c & 0xF) as u32) << 4
}

pub fn decode_fb_pixel(mem: &PspMemory, fb: u32, stride: u32, fmt: u32, x: u32, y: u32) -> u32 {
    read_fb_pixel(mem, fb, stride, fmt, x, y)
}

fn read_fb_pixel(mem: &PspMemory, fb: u32, stride: u32, fmt: u32, x: u32, y: u32) -> u32 {
    let idx = y.wrapping_mul(stride).wrapping_add(x);
    match fmt {
        0 => decode_5650(mem.read_u16(fb.wrapping_add(idx * 2))),
        1 => decode_5551(mem.read_u16(fb.wrapping_add(idx * 2))),
        2 => decode_4444(mem.read_u16(fb.wrapping_add(idx * 2))),
        _ => mem.read_u32(fb.wrapping_add(idx * 4)),
    }
}

fn write_fb_pixel(mem: &mut PspMemory, fb: u32, stride: u32, fmt: u32, x: u32, y: u32, col: u32) {
    let idx = y.wrapping_mul(stride).wrapping_add(x);
    let r = col & 0xFF;
    let g = (col >> 8) & 0xFF;
    let b = (col >> 16) & 0xFF;
    let a = (col >> 24) & 0xFF;
    match fmt {
        0 => {
            let v = ((b >> 3) << 11) | ((g >> 2) << 5) | (r >> 3);
            mem.write_u16(fb.wrapping_add(idx * 2), v as u16);
        }
        1 => {
            let v = (if a >= 128 { 0x8000 } else { 0 }) | ((b >> 3) << 10) | ((g >> 3) << 5) | (r >> 3);
            mem.write_u16(fb.wrapping_add(idx * 2), v as u16);
        }
        2 => {
            let v = ((a >> 4) << 12) | ((b >> 4) << 8) | ((g >> 4) << 4) | (r >> 4);
            mem.write_u16(fb.wrapping_add(idx * 2), v as u16);
        }
        _ => mem.write_u32(fb.wrapping_add(idx * 4), col),
    }
}

fn swizzle_byte_offset(stride: u32, bpp_bits: u32, u: u32, v: u32) -> u32 {
    let row_bytes = (stride * bpp_bits) / 8;
    let blocks_per_row = (row_bytes / 16).max(1);
    let byte_x = (u * bpp_bits) / 8;
    let tile_idx = (v / 8) * blocks_per_row + (byte_x / 16);
    tile_idx * 128 + (v & 7) * 16 + (byte_x & 15)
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
            let nibble = if (u & 1) == 0 { b & 0xF } else { (b >> 4) & 0xF };
            clut_lookup(nibble as u32)
        }
        5 => {
            let b = mem.read_u8(base.wrapping_add(byte_off));
            clut_lookup(b as u32)
        }
        _ => 0xFFFF_FFFF,
    }
}

fn read_pos_3d(mem: &PspMemory, addr: u32, pos_fmt: u32) -> (f32, f32, f32) {
    match pos_fmt {
        1 => (
            mem.read_u8(addr) as i8 as f32,
            mem.read_u8(addr + 1) as i8 as f32,
            mem.read_u8(addr + 2) as i8 as f32,
        ),
        2 => (
            mem.read_u16(addr) as i16 as f32,
            mem.read_u16(addr + 2) as i16 as f32,
            mem.read_u16(addr + 4) as i16 as f32,
        ),
        3 => (
            f32::from_bits(mem.read_u32(addr)),
            f32::from_bits(mem.read_u32(addr + 4)),
            f32::from_bits(mem.read_u32(addr + 8)),
        ),
        _ => (0.0, 0.0, 0.0),
    }
}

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
        5 => {
            let v = mem.read_u16(addr);
            let r = ((v & 0x1F) << 3) as u32;
            let g = (((v >> 5) & 0x1F) << 3) as u32;
            let b = (((v >> 10) & 0x1F) << 3) as u32;
            0xFF00_0000 | (b << 16) | (g << 8) | r
        }
        6 => {
            let v = mem.read_u16(addr);
            let r = ((v & 0xF) << 4) as u32;
            let g = (((v >> 4) & 0xF) << 4) as u32;
            let b = (((v >> 8) & 0xF) as u32) << 4;
            0xFF00_0000 | (b << 16) | (g << 8) | r
        }
        _ => 0xFFFF_FFFF,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::RAM_BASE;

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
}
