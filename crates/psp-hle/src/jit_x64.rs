#![allow(clippy::too_many_arguments)]

#[cfg(all(target_arch = "x86_64", target_os = "windows"))]
mod x64_impl {
    use std::mem::offset_of;
    use allegrex::decode::{decode, Insn};

    use crate::cpu::{CpuState, RETURN_SENTINEL};
    use crate::interp::{self, exec_simple};
    use crate::memory::{PspMemory, RAM_BASE, RAM_SIZE};

    const CACHE_SIZE: usize = 65_536;
    const SLAB_BYTES: usize = 16 * 1024 * 1024;
    const MAX_BLOCK_INSNS: usize = 64;

    const RAX: u8 = 0;
    const RCX: u8 = 1;
    const RDX: u8 = 2;
    const RBX: u8 = 3;
    const RSP: u8 = 4;
    const RBP: u8 = 5;
    const R8: u8 = 8;
    const R9: u8 = 9;
    const R10: u8 = 10;
    const R11: u8 = 11;
    const R12: u8 = 12;
    const R13: u8 = 13;
    const R14: u8 = 14;
    const R15: u8 = 15;

    const GPR_OFF: i32 = offset_of!(CpuState, gpr) as i32;
    const FPR_OFF: i32 = offset_of!(CpuState, fpr) as i32;
    const LO_OFF: i32 = offset_of!(CpuState, lo) as i32;
    const HI_OFF: i32 = offset_of!(CpuState, hi) as i32;
    const PC_OFF: i32 = offset_of!(CpuState, pc) as i32;
    const FCC_OFF: i32 = offset_of!(CpuState, fcr31_cc) as i32;
    const INSN_OFF: i32 = offset_of!(CpuState, insn_count) as i32;

    const ENV_CPU_OFF: i32 = offset_of!(JitEnv, cpu) as i32;
    const ENV_RAM_OFF: i32 = offset_of!(JitEnv, ram) as i32;
    const ENV_PAGE_GEN_OFF: i32 = offset_of!(JitEnv, ram_page_gen) as i32;
    const ENV_CODE_PAGES_OFF: i32 = offset_of!(JitEnv, ram_code_pages) as i32;
    const ENV_WRITE_GEN_OFF: i32 = offset_of!(JitEnv, write_gen_ptr) as i32;
    const ENV_TRACK_OFF: i32 = offset_of!(JitEnv, track_writes) as i32;

    #[repr(C)]
    pub struct JitEnv {
        pub cpu: *mut CpuState,
        pub mem: *mut PspMemory,
        pub ram: *mut u8,
        pub ram_page_gen: *mut u64,
        pub ram_code_pages: *const u8,
        pub write_gen_ptr: *mut u64,
        pub code_epoch_ptr: *mut u64,
        pub track_writes: u8,
    }

    type JitBlockFn = unsafe extern "C" fn(*mut JitEnv) -> u32;

    #[derive(Clone, Copy, Default)]
    struct BlockEntry {
        pc: u32,
        code_epoch: u64,
        func: Option<JitBlockFn>,
        steps: u8,
        fallback: bool,
    }

    struct CodeSlab {
        ptr: *mut u8,
        used: usize,
        cap: usize,
    }

    unsafe impl Send for CodeSlab {}

    impl CodeSlab {
        fn new(cap: usize) -> Option<Self> {
            use windows::Win32::System::Memory::{
                VirtualAlloc, MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE,
            };
            let ptr = unsafe {
                VirtualAlloc(None, cap, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE)
            } as *mut u8;
            if ptr.is_null() {
                None
            } else {
                Some(Self { ptr, used: 0, cap })
            }
        }

        fn alloc(&mut self, bytes: &[u8]) -> Option<JitBlockFn> {
            let aligned = (self.used + 15) & !15;
            if aligned + bytes.len() > self.cap {
                return None;
            }
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.ptr.add(aligned), bytes.len());
                let fptr: JitBlockFn = std::mem::transmute(self.ptr.add(aligned));
                self.used = aligned + bytes.len();
                Some(fptr)
            }
        }

        fn reset(&mut self) {
            self.used = 0;
        }
    }

    impl Drop for CodeSlab {
        fn drop(&mut self) {
            use windows::Win32::System::Memory::{VirtualFree, MEM_RELEASE};
            if !self.ptr.is_null() {
                unsafe {
                    let _ = VirtualFree(self.ptr as *mut _, 0, MEM_RELEASE);
                }
            }
        }
    }

    pub struct JitCache {
        entries: Vec<BlockEntry>,
        slab: Option<CodeSlab>,
        disabled: bool,
    }

    impl Default for JitCache {
        fn default() -> Self {
            Self {
                entries: vec![BlockEntry::default(); CACHE_SIZE],
                slab: None,
                disabled: false,
            }
        }
    }

    impl JitCache {
        fn reset_all(&mut self) {
            for e in &mut self.entries {
                *e = BlockEntry::default();
            }
            if let Some(slab) = &mut self.slab {
                slab.reset();
            }
        }
    }

    struct Label {
        pos: Option<usize>,
        fixups: Vec<usize>,
    }

    impl Label {
        fn new() -> Self {
            Self {
                pos: None,
                fixups: Vec::new(),
            }
        }
    }

    struct Asm {
        code: Vec<u8>,
    }

    impl Asm {
        fn new() -> Self {
            Self {
                code: Vec::with_capacity(512),
            }
        }

        fn emit(&mut self, b: u8) {
            self.code.push(b);
        }

        fn emit32(&mut self, v: u32) {
            self.code.extend_from_slice(&v.to_le_bytes());
        }

        fn emit64(&mut self, v: u64) {
            self.code.extend_from_slice(&v.to_le_bytes());
        }

        fn bind(&mut self, label: &mut Label) {
            let target = self.code.len();
            label.pos = Some(target);
            for &off in &label.fixups {
                let rel = (target as isize - (off as isize + 4)) as i32;
                self.code[off..off + 4].copy_from_slice(&rel.to_le_bytes());
            }
            label.fixups.clear();
        }

        fn rex(&mut self, w: bool, r: u8, x: u8, b: u8) {
            let mut val = 0x40u8;
            if w {
                val |= 8;
            }
            if (r & 8) != 0 {
                val |= 4;
            }
            if (x & 8) != 0 {
                val |= 2;
            }
            if (b & 8) != 0 {
                val |= 1;
            }
            if val != 0x40 {
                self.emit(val);
            }
        }

        fn modrm_disp(&mut self, reg: u8, base: u8, disp: i32) {
            let reg_low = reg & 7;
            let base_low = base & 7;
            let need_sib = base_low == 4;
            if disp == 0 && base_low != 5 {
                self.emit((reg_low << 3) | base_low);
                if need_sib {
                    self.emit(0x24);
                }
            } else if (-128..=127).contains(&disp) {
                self.emit(0x40 | (reg_low << 3) | base_low);
                if need_sib {
                    self.emit(0x24);
                }
                self.emit(disp as i8 as u8);
            } else {
                self.emit(0x80 | (reg_low << 3) | base_low);
                if need_sib {
                    self.emit(0x24);
                }
                self.emit32(disp as u32);
            }
        }

        fn modrm_sib(&mut self, reg: u8, base: u8, index: u8, scale_bits: u8) {
            let reg_low = reg & 7;
            let base_low = base & 7;
            let index_low = index & 7;
            debug_assert_ne!(index, RSP);
            let sib = (scale_bits << 6) | (index_low << 3) | base_low;
            if base_low == 5 {
                self.emit(0x40 | (reg_low << 3) | 4);
                self.emit(sib);
                self.emit(0);
            } else {
                self.emit((reg_low << 3) | 4);
                self.emit(sib);
            }
        }

        fn push(&mut self, r: u8) {
            self.rex(false, 0, 0, r);
            self.emit(0x50 + (r & 7));
        }

        fn pop(&mut self, r: u8) {
            self.rex(false, 0, 0, r);
            self.emit(0x58 + (r & 7));
        }

        fn ret(&mut self) {
            self.emit(0xC3);
        }

        fn mov_rr32(&mut self, dst: u8, src: u8) {
            self.rex(false, src, 0, dst);
            self.emit(0x89);
            self.emit(0xC0 | ((src & 7) << 3) | (dst & 7));
        }

        fn mov_rr64(&mut self, dst: u8, src: u8) {
            self.rex(true, src, 0, dst);
            self.emit(0x89);
            self.emit(0xC0 | ((src & 7) << 3) | (dst & 7));
        }

        fn mov_ri32(&mut self, dst: u8, imm: u32) {
            self.rex(false, 0, 0, dst);
            self.emit(0xB8 + (dst & 7));
            self.emit32(imm);
        }

        fn mov_ri64(&mut self, dst: u8, imm: u64) {
            self.rex(true, 0, 0, dst);
            self.emit(0xB8 + (dst & 7));
            self.emit64(imm);
        }

        fn mov_rm32(&mut self, dst: u8, base: u8, disp: i32) {
            self.rex(false, dst, 0, base);
            self.emit(0x8B);
            self.modrm_disp(dst, base, disp);
        }

        fn mov_rm64(&mut self, dst: u8, base: u8, disp: i32) {
            self.rex(true, dst, 0, base);
            self.emit(0x8B);
            self.modrm_disp(dst, base, disp);
        }

        fn mov_mr32(&mut self, base: u8, disp: i32, src: u8) {
            self.rex(false, src, 0, base);
            self.emit(0x89);
            self.modrm_disp(src, base, disp);
        }

        fn mov_mr64(&mut self, base: u8, disp: i32, src: u8) {
            self.rex(true, src, 0, base);
            self.emit(0x89);
            self.modrm_disp(src, base, disp);
        }

        fn mov_mi32(&mut self, base: u8, disp: i32, imm: u32) {
            self.rex(false, 0, 0, base);
            self.emit(0xC7);
            self.modrm_disp(0, base, disp);
            self.emit32(imm);
        }

        fn mov_mi8(&mut self, base: u8, disp: i32, imm: u8) {
            self.rex(false, 0, 0, base);
            self.emit(0xC6);
            self.modrm_disp(0, base, disp);
            self.emit(imm);
        }

        fn movzx_rm8(&mut self, dst: u8, base: u8, disp: i32) {
            self.rex(false, dst, 0, base);
            self.emit(0x0F);
            self.emit(0xB6);
            self.modrm_disp(dst, base, disp);
        }

        fn mov_rm32_sib(&mut self, dst: u8, base: u8, idx: u8, scale: u8) {
            self.rex(false, dst, idx, base);
            self.emit(0x8B);
            self.modrm_sib(dst, base, idx, scale);
        }

        fn movzx_rm16_sib(&mut self, dst: u8, base: u8, idx: u8, scale: u8) {
            self.rex(false, dst, idx, base);
            self.emit(0x0F);
            self.emit(0xB7);
            self.modrm_sib(dst, base, idx, scale);
        }

        fn movsx_rm16_sib(&mut self, dst: u8, base: u8, idx: u8, scale: u8) {
            self.rex(false, dst, idx, base);
            self.emit(0x0F);
            self.emit(0xBF);
            self.modrm_sib(dst, base, idx, scale);
        }

        fn movzx_rm8_sib(&mut self, dst: u8, base: u8, idx: u8, scale: u8) {
            self.rex(false, dst, idx, base);
            self.emit(0x0F);
            self.emit(0xB6);
            self.modrm_sib(dst, base, idx, scale);
        }

        fn movsx_rm8_sib(&mut self, dst: u8, base: u8, idx: u8, scale: u8) {
            self.rex(false, dst, idx, base);
            self.emit(0x0F);
            self.emit(0xBE);
            self.modrm_sib(dst, base, idx, scale);
        }

        fn mov_mr32_sib(&mut self, base: u8, idx: u8, scale: u8, src: u8) {
            self.rex(false, src, idx, base);
            self.emit(0x89);
            self.modrm_sib(src, base, idx, scale);
        }

        fn mov_mr64_sib(&mut self, base: u8, idx: u8, scale: u8, src: u8) {
            self.rex(true, src, idx, base);
            self.emit(0x89);
            self.modrm_sib(src, base, idx, scale);
        }

        fn mov_mr16_sib(&mut self, base: u8, idx: u8, scale: u8, src: u8) {
            self.emit(0x66);
            self.rex(false, src, idx, base);
            self.emit(0x89);
            self.modrm_sib(src, base, idx, scale);
        }

        fn mov_mr8_sib(&mut self, base: u8, idx: u8, scale: u8, src: u8) {
            let need_rex = src >= 4 || base >= 8 || idx >= 8;
            if need_rex {
                self.emit(
                    0x40 | (((src >> 3) & 1) << 2)
                        | (((idx >> 3) & 1) << 1)
                        | ((base >> 3) & 1),
                );
            }
            self.emit(0x88);
            self.modrm_sib(src, base, idx, scale);
        }

        fn alu_ri32(&mut self, subop: u8, dst: u8, imm: i32) {
            self.rex(false, 0, 0, dst);
            if (-128..=127).contains(&imm) {
                self.emit(0x83);
                self.emit(0xC0 | ((subop & 7) << 3) | (dst & 7));
                self.emit(imm as i8 as u8);
            } else {
                self.emit(0x81);
                self.emit(0xC0 | ((subop & 7) << 3) | (dst & 7));
                self.emit32(imm as u32);
            }
        }

        fn alu_ri64(&mut self, subop: u8, dst: u8, imm: i32) {
            self.rex(true, 0, 0, dst);
            if (-128..=127).contains(&imm) {
                self.emit(0x83);
                self.emit(0xC0 | ((subop & 7) << 3) | (dst & 7));
                self.emit(imm as i8 as u8);
            } else {
                self.emit(0x81);
                self.emit(0xC0 | ((subop & 7) << 3) | (dst & 7));
                self.emit32(imm as u32);
            }
        }

        fn add_mi64(&mut self, base: u8, disp: i32, imm: i32) {
            self.rex(true, 0, 0, base);
            if (-128..=127).contains(&imm) {
                self.emit(0x83);
                self.modrm_disp(0, base, disp);
                self.emit(imm as i8 as u8);
            } else {
                self.emit(0x81);
                self.modrm_disp(0, base, disp);
                self.emit32(imm as u32);
            }
        }

        fn alu_rr32(&mut self, opcode: u8, dst: u8, src: u8) {
            self.rex(false, src, 0, dst);
            self.emit(opcode);
            self.emit(0xC0 | ((src & 7) << 3) | (dst & 7));
        }

        fn alu_rm32(&mut self, opcode: u8, reg: u8, base: u8, disp: i32) {
            self.rex(false, reg, 0, base);
            self.emit(opcode);
            self.modrm_disp(reg, base, disp);
        }

        fn cmp_mi32(&mut self, base: u8, disp: i32, imm: i32) {
            self.rex(false, 0, 0, base);
            if (-128..=127).contains(&imm) {
                self.emit(0x83);
                self.modrm_disp(7, base, disp);
                self.emit(imm as i8 as u8);
            } else {
                self.emit(0x81);
                self.modrm_disp(7, base, disp);
                self.emit32(imm as u32);
            }
        }

        fn cmp_sib_b0(&mut self, base: u8, idx: u8) {
            self.rex(false, 0, idx, base);
            self.emit(0x80);
            self.modrm_sib(7, base, idx, 0);
            self.emit(0);
        }

        fn cmp_m_b0(&mut self, base: u8, disp: i32) {
            self.rex(false, 0, 0, base);
            self.emit(0x80);
            self.modrm_disp(7, base, disp);
            self.emit(0);
        }

        fn not32(&mut self, r: u8) {
            self.rex(false, 0, 0, r);
            self.emit(0xF7);
            self.emit(0xD0 | (r & 7));
        }

        fn shift_ri32(&mut self, subop: u8, r: u8, imm: u8) {
            self.rex(false, 0, 0, r);
            self.emit(0xC1);
            self.emit(0xC0 | ((subop & 7) << 3) | (r & 7));
            self.emit(imm);
        }

        fn shift_rcl32(&mut self, subop: u8, r: u8) {
            self.rex(false, 0, 0, r);
            self.emit(0xD3);
            self.emit(0xC0 | ((subop & 7) << 3) | (r & 7));
        }

        fn movsx_r8_r32(&mut self, dst: u8, src: u8) {
            self.rex(false, dst, 0, src);
            self.emit(0x0F);
            self.emit(0xBE);
            self.emit(0xC0 | ((dst & 7) << 3) | (src & 7));
        }

        fn movsx_r16_r32(&mut self, dst: u8, src: u8) {
            self.rex(false, dst, 0, src);
            self.emit(0x0F);
            self.emit(0xBF);
            self.emit(0xC0 | ((dst & 7) << 3) | (src & 7));
        }

        fn bswap32(&mut self, r: u8) {
            self.rex(false, 0, 0, r);
            self.emit(0x0F);
            self.emit(0xC8 + (r & 7));
        }

        fn test_rr32(&mut self, a: u8, b: u8) {
            self.rex(false, b, 0, a);
            self.emit(0x85);
            self.emit(0xC0 | ((b & 7) << 3) | (a & 7));
        }

        fn setcc_al(&mut self, cc: u8) {
            self.emit(0x0F);
            self.emit(0x90 + cc);
            self.emit(0xC0);
        }

        fn movzx_al_r32(&mut self, dst: u8) {
            self.rex(false, dst, 0, RAX);
            self.emit(0x0F);
            self.emit(0xB6);
            self.emit(0xC0 | ((dst & 7) << 3));
        }

        fn cmovcc32(&mut self, cc: u8, dst: u8, src: u8) {
            self.rex(false, dst, 0, src);
            self.emit(0x0F);
            self.emit(0x40 + cc);
            self.emit(0xC0 | ((dst & 7) << 3) | (src & 7));
        }

        fn cmovcc64(&mut self, cc: u8, dst: u8, src: u8) {
            self.rex(true, dst, 0, src);
            self.emit(0x0F);
            self.emit(0x40 + cc);
            self.emit(0xC0 | ((dst & 7) << 3) | (src & 7));
        }

        fn jmp(&mut self, label: &mut Label) {
            self.emit(0xE9);
            if let Some(target) = label.pos {
                let rel = (target as isize - (self.code.len() as isize + 4)) as i32;
                self.emit32(rel as u32);
            } else {
                label.fixups.push(self.code.len());
                self.emit32(0);
            }
        }

        fn jcc(&mut self, cc: u8, label: &mut Label) {
            self.emit(0x0F);
            self.emit(0x80 + cc);
            if let Some(target) = label.pos {
                let rel = (target as isize - (self.code.len() as isize + 4)) as i32;
                self.emit32(rel as u32);
            } else {
                label.fixups.push(self.code.len());
                self.emit32(0);
            }
        }

        fn call_abs(&mut self, addr: u64) {
            self.mov_ri64(RAX, addr);
            self.emit(0xFF);
            self.emit(0xD0);
        }

        fn imul_r32(&mut self, r: u8) {
            self.rex(false, 0, 0, r);
            self.emit(0xF7);
            self.emit(0xE8 | (r & 7));
        }

        fn mul_r32(&mut self, r: u8) {
            self.rex(false, 0, 0, r);
            self.emit(0xF7);
            self.emit(0xE0 | (r & 7));
        }

        // Scalar SSE2 FPU helpers (xmm0 / xmm1)
        fn movss_load(&mut self, xmm: u8, base: u8, disp: i32) {
            self.emit(0xF3);
            self.rex(false, xmm, 0, base);
            self.emit(0x0F);
            self.emit(0x10);
            self.modrm_disp(xmm, base, disp);
        }

        fn movss_store(&mut self, base: u8, disp: i32, xmm: u8) {
            self.emit(0xF3);
            self.rex(false, xmm, 0, base);
            self.emit(0x0F);
            self.emit(0x11);
            self.modrm_disp(xmm, base, disp);
        }

        fn sse_ss_rr(&mut self, op: u8, dst: u8, src: u8) {
            self.emit(0xF3);
            self.rex(false, dst, 0, src);
            self.emit(0x0F);
            self.emit(op);
            self.emit(0xC0 | ((dst & 7) << 3) | (src & 7));
        }

        fn ucomiss_0_1(&mut self) {
            self.emit(0x0F);
            self.emit(0x2E);
            self.emit(0xC1);
        }

        #[allow(dead_code)]
        fn movd_rx32(&mut self, r: u8, xmm: u8) {
            self.emit(0x66);
            self.rex(false, xmm, 0, r);
            self.emit(0x0F);
            self.emit(0x7E);
            self.emit(0xC0 | ((xmm & 7) << 3) | (r & 7));
        }

        #[allow(dead_code)]
        fn movd_xr32(&mut self, xmm: u8, r: u8) {
            self.emit(0x66);
            self.rex(false, xmm, 0, r);
            self.emit(0x0F);
            self.emit(0x6E);
            self.emit(0xC0 | ((xmm & 7) << 3) | (r & 7));
        }
    }

    const CC_Z: u8 = 4;
    const CC_NZ: u8 = 5;
    const CC_B: u8 = 2;
    const CC_AE: u8 = 3;
    const CC_P: u8 = 10;
    const CC_L: u8 = 12;
    const CC_GE: u8 = 13;
    const CC_LE: u8 = 14;
    const CC_G: u8 = 15;

    extern "C" fn jit_exec_helper(env: *mut JitEnv, pc: u32, word: u32) {
        unsafe {
            let e = &mut *env;
            let insn = decode(word, pc);
            exec_simple(&mut *e.cpu, &mut *e.mem, pc, insn);
            (*e.cpu).gpr[0] = 0;
        }
    }

    extern "C" fn jit_mem_read_u8(env: *mut JitEnv, addr: u32) -> u32 {
        unsafe { (*(*env).mem).read_u8(addr) as u32 }
    }

    extern "C" fn jit_mem_read_i8(env: *mut JitEnv, addr: u32) -> u32 {
        unsafe { (*(*env).mem).read_u8(addr) as i8 as i32 as u32 }
    }

    extern "C" fn jit_mem_read_u16(env: *mut JitEnv, addr: u32) -> u32 {
        unsafe { (*(*env).mem).read_u16(addr) as u32 }
    }

    extern "C" fn jit_mem_read_i16(env: *mut JitEnv, addr: u32) -> u32 {
        unsafe { (*(*env).mem).read_u16(addr) as i16 as i32 as u32 }
    }

    extern "C" fn jit_mem_read_u32(env: *mut JitEnv, addr: u32) -> u32 {
        unsafe { (*(*env).mem).read_u32(addr) }
    }

    extern "C" fn jit_mem_write_u8(env: *mut JitEnv, addr: u32, val: u32) {
        unsafe { (*(*env).mem).write_u8(addr, val as u8) }
    }

    extern "C" fn jit_mem_write_u16(env: *mut JitEnv, addr: u32, val: u32) {
        unsafe { (*(*env).mem).write_u16(addr, val as u16) }
    }

    extern "C" fn jit_mem_write_u32(env: *mut JitEnv, addr: u32, val: u32) {
        unsafe { (*(*env).mem).write_u32(addr, val) }
    }

    #[inline]
    fn gpr_off(reg: u8) -> i32 {
        GPR_OFF + (reg as i32) * 4
    }

    #[inline]
    fn fpr_off(reg: u8) -> i32 {
        FPR_OFF + (reg as i32) * 4
    }

    fn is_block_stopper(pc: u32, insn: Insn) -> bool {
        matches!(
            insn,
            Insn::Syscall { .. } | Insn::Break { .. } | Insn::VfpuBranch { .. }
        ) || (matches!(insn, Insn::Addu { .. }) && matches!(pc, 0x0a00_3070 | 0x0a00_31c8))
    }

    fn emit_load_mem(a: &mut Asm, rs: u8, off: i16, size: u8, signed: bool, helper: u64) {
        // EAX = address, returns loaded value in EAX
        if rs == 0 {
            a.mov_ri32(RAX, off as i32 as u32);
        } else {
            a.mov_rm32(RAX, RBX, gpr_off(rs));
            if off != 0 {
                a.alu_ri32(0, RAX, off as i32);
            }
        }
        a.mov_rr32(RDX, RAX); // keep original vaddr in EDX for slow path
        a.alu_ri32(4, RAX, 0x1FFF_FFFF); // AND 0x1FFF_FFFF
        a.alu_ri32(5, RAX, RAM_BASE as i32); // SUB RAM_BASE
        let limit = (RAM_SIZE - size as usize) as i32;
        a.alu_ri32(7, RAX, limit); // CMP limit
        let mut slow = Label::new();
        let mut done = Label::new();
        a.jcc(CC_AE, &mut slow);
        // If RAM write tracking isn't needed for reads: direct load from [R12 + RAX]
        // Note: RAX is upper-zeroed by 32-bit sub/and!
        match (size, signed) {
            (1, false) => a.movzx_rm8_sib(RAX, R12, RAX, 0),
            (1, true) => a.movsx_rm8_sib(RAX, R12, RAX, 0),
            (2, false) => a.movzx_rm16_sib(RAX, R12, RAX, 0),
            (2, true) => a.movsx_rm16_sib(RAX, R12, RAX, 0),
            _ => a.mov_rm32_sib(RAX, R12, RAX, 0),
        }
        a.jmp(&mut done);
        a.bind(&mut slow);
        a.mov_rr64(RCX, R13);
        // RDX already holds vaddr
        a.call_abs(helper);
        a.bind(&mut done);
    }

    fn emit_store_mem(a: &mut Asm, rs: u8, off: i16, val_reg: u8, size: u8, helper: u64) {
        // Writes val_reg (32-bit, must not be RAX/RCX/RDX) to [gpr[rs] + off]
        if rs == 0 {
            a.mov_ri32(RAX, off as i32 as u32);
        } else {
            a.mov_rm32(RAX, RBX, gpr_off(rs));
            if off != 0 {
                a.alu_ri32(0, RAX, off as i32);
            }
        }
        a.mov_rr32(RDX, RAX); // keep vaddr in EDX
        a.alu_ri32(4, RAX, 0x1FFF_FFFF);
        a.alu_ri32(5, RAX, RAM_BASE as i32);
        let limit = (RAM_SIZE - size as usize) as i32;
        a.alu_ri32(7, RAX, limit);
        let mut slow = Label::new();
        let mut done = Label::new();
        let mut do_write = Label::new();
        a.jcc(CC_AE, &mut slow);

        // If size > 1 and write crosses a 4KB page boundary, take slow path
        if size > 1 {
            a.mov_rr32(RCX, RAX);
            a.alu_ri32(4, RCX, 0xFFF);
            a.alu_ri32(7, RCX, 4096 - size as i32);
            a.jcc(CC_G, &mut slow);
        }

        // Check code page: if ram_code_pages[rax >> 12] != 0 -> slow path to bump code_epoch
        a.mov_rr32(R8, RAX);
        a.shift_ri32(5, R8, 12); // SHR R8D, 12
        a.mov_rm64(R9, R13, ENV_CODE_PAGES_OFF);
        a.cmp_sib_b0(R9, R8);
        a.jcc(CC_NZ, &mut slow);

        // Check track_writes
        a.cmp_m_b0(R13, ENV_TRACK_OFF);
        a.jcc(CC_Z, &mut do_write);
        a.mov_rm64(R9, R13, ENV_WRITE_GEN_OFF);
        a.mov_rm64(R11, R9, 0);
        a.alu_ri64(0, R11, 1);
        a.mov_ri32(RCX, 1);
        a.cmovcc64(CC_Z, R11, RCX);
        a.mov_mr64(R9, 0, R11);
        a.mov_rm64(R9, R13, ENV_PAGE_GEN_OFF);
        a.mov_mr64_sib(R9, R8, 3, R11);

        a.bind(&mut do_write);
        match size {
            1 => a.mov_mr8_sib(R12, RAX, 0, val_reg),
            2 => a.mov_mr16_sib(R12, RAX, 0, val_reg),
            _ => a.mov_mr32_sib(R12, RAX, 0, val_reg),
        }
        a.jmp(&mut done);

        a.bind(&mut slow);
        a.mov_rr64(RCX, R13);
        // RDX already holds vaddr
        a.mov_rr32(R8, val_reg);
        a.call_abs(helper);
        a.bind(&mut done);
    }

    fn emit_simple(a: &mut Asm, pc: u32, word: u32, insn: Insn) {
        match insn {
            Insn::Nop => {}
            Insn::Addiu { rt, rs, imm } => {
                if rt != 0 {
                    if rs == 0 {
                        a.mov_mi32(RBX, gpr_off(rt), imm as i32 as u32);
                    } else {
                        a.mov_rm32(RAX, RBX, gpr_off(rs));
                        a.alu_ri32(0, RAX, imm as i32);
                        a.mov_mr32(RBX, gpr_off(rt), RAX);
                    }
                }
            }
            Insn::Addu { rd, rs, rt } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rs));
                    if rt != 0 {
                        a.alu_rm32(0x03, RAX, RBX, gpr_off(rt));
                    }
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Subu { rd, rs, rt } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rs));
                    if rt != 0 {
                        a.alu_rm32(0x2B, RAX, RBX, gpr_off(rt));
                    }
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::And { rd, rs, rt } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rs));
                    a.alu_rm32(0x23, RAX, RBX, gpr_off(rt));
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Or { rd, rs, rt } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rs));
                    a.alu_rm32(0x0B, RAX, RBX, gpr_off(rt));
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Xor { rd, rs, rt } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rs));
                    a.alu_rm32(0x33, RAX, RBX, gpr_off(rt));
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Nor { rd, rs, rt } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rs));
                    a.alu_rm32(0x0B, RAX, RBX, gpr_off(rt));
                    a.not32(RAX);
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Andi { rt, rs, imm } => {
                if rt != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rs));
                    a.alu_ri32(4, RAX, imm as i32);
                    a.mov_mr32(RBX, gpr_off(rt), RAX);
                }
            }
            Insn::Ori { rt, rs, imm } => {
                if rt != 0 {
                    if rs == 0 {
                        a.mov_mi32(RBX, gpr_off(rt), imm as u32);
                    } else {
                        a.mov_rm32(RAX, RBX, gpr_off(rs));
                        a.alu_ri32(1, RAX, imm as i32);
                        a.mov_mr32(RBX, gpr_off(rt), RAX);
                    }
                }
            }
            Insn::Xori { rt, rs, imm } => {
                if rt != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rs));
                    a.alu_ri32(6, RAX, imm as i32);
                    a.mov_mr32(RBX, gpr_off(rt), RAX);
                }
            }
            Insn::Lui { rt, imm } => {
                if rt != 0 {
                    a.mov_mi32(RBX, gpr_off(rt), (imm as u32) << 16);
                }
            }
            Insn::Slt { rd, rs, rt } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rs));
                    a.alu_rm32(0x3B, RAX, RBX, gpr_off(rt));
                    a.setcc_al(CC_L);
                    a.movzx_al_r32(RAX);
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Sltu { rd, rs, rt } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rs));
                    a.alu_rm32(0x3B, RAX, RBX, gpr_off(rt));
                    a.setcc_al(CC_B);
                    a.movzx_al_r32(RAX);
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Slti { rt, rs, imm } => {
                if rt != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rs));
                    a.alu_ri32(7, RAX, imm as i32);
                    a.setcc_al(CC_L);
                    a.movzx_al_r32(RAX);
                    a.mov_mr32(RBX, gpr_off(rt), RAX);
                }
            }
            Insn::Sltiu { rt, rs, imm } => {
                if rt != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rs));
                    a.alu_ri32(7, RAX, imm as i32);
                    a.setcc_al(CC_B);
                    a.movzx_al_r32(RAX);
                    a.mov_mr32(RBX, gpr_off(rt), RAX);
                }
            }
            Insn::Sll { rd, rt, sa } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rt));
                    if sa != 0 {
                        a.shift_ri32(4, RAX, sa);
                    }
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Srl { rd, rt, sa } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rt));
                    if sa != 0 {
                        a.shift_ri32(5, RAX, sa);
                    }
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Sra { rd, rt, sa } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rt));
                    if sa != 0 {
                        a.shift_ri32(7, RAX, sa);
                    }
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Rotr { rd, rt, sa } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rt));
                    if sa != 0 {
                        a.shift_ri32(1, RAX, sa);
                    }
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Sllv { rd, rt, rs } => {
                if rd != 0 {
                    a.mov_rm32(RCX, RBX, gpr_off(rs));
                    a.mov_rm32(RAX, RBX, gpr_off(rt));
                    a.shift_rcl32(4, RAX);
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Srlv { rd, rt, rs } => {
                if rd != 0 {
                    a.mov_rm32(RCX, RBX, gpr_off(rs));
                    a.mov_rm32(RAX, RBX, gpr_off(rt));
                    a.shift_rcl32(5, RAX);
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Srav { rd, rt, rs } => {
                if rd != 0 {
                    a.mov_rm32(RCX, RBX, gpr_off(rs));
                    a.mov_rm32(RAX, RBX, gpr_off(rt));
                    a.shift_rcl32(7, RAX);
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Movz { rd, rs, rt } => {
                if rd != 0 {
                    a.cmp_mi32(RBX, gpr_off(rt), 0);
                    let mut skip = Label::new();
                    a.jcc(CC_NZ, &mut skip);
                    a.mov_rm32(RAX, RBX, gpr_off(rs));
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                    a.bind(&mut skip);
                }
            }
            Insn::Movn { rd, rs, rt } => {
                if rd != 0 {
                    a.cmp_mi32(RBX, gpr_off(rt), 0);
                    let mut skip = Label::new();
                    a.jcc(CC_Z, &mut skip);
                    a.mov_rm32(RAX, RBX, gpr_off(rs));
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                    a.bind(&mut skip);
                }
            }
            Insn::Min { rd, rs, rt } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rs));
                    a.mov_rm32(RCX, RBX, gpr_off(rt));
                    a.alu_rr32(0x3B, RAX, RCX);
                    a.cmovcc32(CC_G, RAX, RCX);
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Max { rd, rs, rt } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rs));
                    a.mov_rm32(RCX, RBX, gpr_off(rt));
                    a.alu_rr32(0x3B, RAX, RCX);
                    a.cmovcc32(CC_L, RAX, RCX);
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Seb { rd, rt } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rt));
                    a.movsx_r8_r32(RAX, RAX);
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Seh { rd, rt } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rt));
                    a.movsx_r16_r32(RAX, RAX);
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Wsbw { rd, rt } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, gpr_off(rt));
                    a.bswap32(RAX);
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Mult { rs, rt } => {
                a.mov_rm32(RAX, RBX, gpr_off(rs));
                a.mov_rm32(RCX, RBX, gpr_off(rt));
                a.imul_r32(RCX);
                a.mov_mr32(RBX, LO_OFF, RAX);
                a.mov_mr32(RBX, HI_OFF, RDX);
            }
            Insn::Multu { rs, rt } => {
                a.mov_rm32(RAX, RBX, gpr_off(rs));
                a.mov_rm32(RCX, RBX, gpr_off(rt));
                a.mul_r32(RCX);
                a.mov_mr32(RBX, LO_OFF, RAX);
                a.mov_mr32(RBX, HI_OFF, RDX);
            }
            Insn::Mfhi { rd } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, HI_OFF);
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Mflo { rd } => {
                if rd != 0 {
                    a.mov_rm32(RAX, RBX, LO_OFF);
                    a.mov_mr32(RBX, gpr_off(rd), RAX);
                }
            }
            Insn::Mthi { rs } => {
                a.mov_rm32(RAX, RBX, gpr_off(rs));
                a.mov_mr32(RBX, HI_OFF, RAX);
            }
            Insn::Mtlo { rs } => {
                a.mov_rm32(RAX, RBX, gpr_off(rs));
                a.mov_mr32(RBX, LO_OFF, RAX);
            }
            Insn::Lb { rt, rs, off } => {
                emit_load_mem(a, rs, off, 1, true, jit_mem_read_i8 as *const () as u64);
                if rt != 0 {
                    a.mov_mr32(RBX, gpr_off(rt), RAX);
                }
            }
            Insn::Lbu { rt, rs, off } => {
                emit_load_mem(a, rs, off, 1, false, jit_mem_read_u8 as *const () as u64);
                if rt != 0 {
                    a.mov_mr32(RBX, gpr_off(rt), RAX);
                }
            }
            Insn::Lh { rt, rs, off } => {
                emit_load_mem(a, rs, off, 2, true, jit_mem_read_i16 as *const () as u64);
                if rt != 0 {
                    a.mov_mr32(RBX, gpr_off(rt), RAX);
                }
            }
            Insn::Lhu { rt, rs, off } => {
                emit_load_mem(a, rs, off, 2, false, jit_mem_read_u16 as *const () as u64);
                if rt != 0 {
                    a.mov_mr32(RBX, gpr_off(rd_or_rt(rt)), RAX);
                }
            }
            Insn::Lw { rt, rs, off } => {
                emit_load_mem(a, rs, off, 4, false, jit_mem_read_u32 as *const () as u64);
                if rt != 0 {
                    a.mov_mr32(RBX, gpr_off(rt), RAX);
                }
            }
            Insn::Sb { rt, rs, off } => {
                a.mov_rm32(R10, RBX, gpr_off(rt));
                emit_store_mem(a, rs, off, R10, 1, jit_mem_write_u8 as *const () as u64);
            }
            Insn::Sh { rt, rs, off } => {
                a.mov_rm32(R10, RBX, gpr_off(rt));
                emit_store_mem(a, rs, off, R10, 2, jit_mem_write_u16 as *const () as u64);
            }
            Insn::Sw { rt, rs, off } => {
                a.mov_rm32(R10, RBX, gpr_off(rt));
                emit_store_mem(a, rs, off, R10, 4, jit_mem_write_u32 as *const () as u64);
            }
            Insn::Lwc1 { ft, rs, off } => {
                emit_load_mem(a, rs, off, 4, false, jit_mem_read_u32 as *const () as u64);
                a.mov_mr32(RBX, fpr_off(ft), RAX);
            }
            Insn::Swc1 { ft, rs, off } => {
                a.mov_rm32(R10, RBX, fpr_off(ft));
                emit_store_mem(a, rs, off, R10, 4, jit_mem_write_u32 as *const () as u64);
            }
            Insn::Mfc1 { rt, fs } => {
                if rt != 0 {
                    a.mov_rm32(RAX, RBX, fpr_off(fs));
                    a.mov_mr32(RBX, gpr_off(rt), RAX);
                }
            }
            Insn::Mtc1 { rt, fs } => {
                a.mov_rm32(RAX, RBX, gpr_off(rt));
                a.mov_mr32(RBX, fpr_off(fs), RAX);
            }
            Insn::FpuS { funct, ft, fs, fd } if matches!(funct, 0x00..=0x07 | 0x30..=0x3F) => {
                match funct {
                    0x00 | 0x01 | 0x02 | 0x03 => {
                        a.movss_load(0, RBX, fpr_off(fs));
                        a.movss_load(1, RBX, fpr_off(ft));
                        let op = match funct {
                            0x00 => 0x58, // addss
                            0x01 => 0x5C, // subss
                            0x02 => 0x59, // mulss
                            _ => 0x5E,    // divss
                        };
                        a.sse_ss_rr(op, 0, 1);
                        a.movss_store(RBX, fpr_off(fd), 0);
                    }
                    0x04 => {
                        a.movss_load(0, RBX, fpr_off(fs));
                        a.sse_ss_rr(0x51, 0, 0); // sqrtss
                        a.movss_store(RBX, fpr_off(fd), 0);
                    }
                    0x05 => {
                        a.mov_rm32(RAX, RBX, fpr_off(fs));
                        a.alu_ri32(4, RAX, 0x7FFF_FFFF);
                        a.mov_mr32(RBX, fpr_off(fd), RAX);
                    }
                    0x06 => {
                        a.mov_rm32(RAX, RBX, fpr_off(fs));
                        a.mov_mr32(RBX, fpr_off(fd), RAX);
                    }
                    0x07 => {
                        a.mov_rm32(RAX, RBX, fpr_off(fs));
                        a.alu_ri32(6, RAX, i32::MIN);
                        a.mov_mr32(RBX, fpr_off(fd), RAX);
                    }
                    _ => {
                        // 0x30..=0x3F: compare
                        a.movss_load(0, RBX, fpr_off(fs));
                        a.movss_load(1, RBX, fpr_off(ft));
                        a.ucomiss_0_1();
                        let mut unordered = Label::new();
                        let mut done = Label::new();
                        a.jcc(CC_P, &mut unordered);
                        let mut cc_true = false;
                        if (funct & 6) == 0 {
                            a.mov_mi8(RBX, FCC_OFF, 0);
                        } else {
                            // Clear AL, set if eq or lt
                            a.mov_ri32(RAX, 0);
                            if (funct & 2) != 0 {
                                a.setcc_al(CC_Z);
                                cc_true = true;
                            }
                            if (funct & 4) != 0 {
                                if cc_true {
                                    a.mov_rr32(RCX, RAX);
                                    a.setcc_al(CC_B);
                                    a.alu_rr32(0x09, RAX, RCX);
                                } else {
                                    a.setcc_al(CC_B);
                                }
                            }
                            a.mov_mr8_simple_fcc(RAX);
                        }
                        a.jmp(&mut done);
                        a.bind(&mut unordered);
                        a.mov_mi8(RBX, FCC_OFF, funct & 1);
                        a.bind(&mut done);
                    }
                }
            }
            _ => {
                // Fast ABI fallback to Rust `exec_simple` for VFPU / rare instructions.
                a.mov_rr64(RCX, R13);
                a.mov_ri32(RDX, pc);
                a.mov_ri32(R8, word);
                a.call_abs(jit_exec_helper as *const () as u64);
            }
        }
    }

    #[inline]
    fn rd_or_rt(r: u8) -> u8 {
        r
    }

    impl Asm {
        fn mov_mr8_simple_fcc(&mut self, src: u8) {
            self.rex(false, src, 0, RBX);
            self.emit(0x88);
            self.modrm_disp(src, RBX, FCC_OFF);
        }
    }

    fn emit_eval_branch(a: &mut Asm, pc: u32, insn: Insn) -> (bool, Option<u32>) {
        // Leaves `r14d = taken (0/1)` and `r15d = next_pc`, plus static_target if known.
        let fallthrough = pc.wrapping_add(8);
        let branch_target = |off: i16| pc.wrapping_add(4).wrapping_add(((off as i32) << 2) as u32);
        match insn {
            Insn::J { target } => {
                a.mov_ri32(R14, 1);
                a.mov_ri32(R15, target);
                (false, Some(target))
            }
            Insn::Jal { target } => {
                a.mov_mi32(RBX, gpr_off(31), fallthrough);
                a.mov_ri32(R14, 1);
                a.mov_ri32(R15, target);
                (false, Some(target))
            }
            Insn::Jr { rs } => {
                a.mov_ri32(R14, 1);
                a.mov_rm32(R15, RBX, gpr_off(rs));
                (false, None)
            }
            Insn::Jalr { rd, rs } => {
                a.mov_rm32(R15, RBX, gpr_off(rs));
                if rd != 0 {
                    a.mov_mi32(RBX, gpr_off(rd), fallthrough);
                }
                a.mov_ri32(R14, 1);
                (false, None)
            }
            Insn::Beq { rs, rt, off } | Insn::Beql { rs, rt, off } => {
                let target = branch_target(off);
                let is_likely = matches!(insn, Insn::Beql { .. });
                a.mov_rm32(RAX, RBX, gpr_off(rs));
                if rt == 0 {
                    a.alu_ri32(7, RAX, 0);
                } else {
                    a.alu_rm32(0x3B, RAX, RBX, gpr_off(rt));
                }
                a.setcc_al(CC_Z);
                a.movzx_al_r32(R14);
                a.mov_ri32(R15, fallthrough);
                a.mov_ri32(RCX, target);
                a.cmovcc32(CC_Z, R15, RCX);
                (is_likely, None)
            }
            Insn::Bne { rs, rt, off } | Insn::Bnel { rs, rt, off } => {
                let target = branch_target(off);
                let is_likely = matches!(insn, Insn::Bnel { .. });
                a.mov_rm32(RAX, RBX, gpr_off(rs));
                if rt == 0 {
                    a.alu_ri32(7, RAX, 0);
                } else {
                    a.alu_rm32(0x3B, RAX, RBX, gpr_off(rt));
                }
                a.setcc_al(CC_NZ);
                a.movzx_al_r32(R14);
                a.mov_ri32(R15, fallthrough);
                a.mov_ri32(RCX, target);
                a.cmovcc32(CC_NZ, R15, RCX);
                (is_likely, None)
            }
            Insn::Blez { rs, off } => {
                let target = branch_target(off);
                a.cmp_mi32(RBX, gpr_off(rs), 0);
                a.setcc_al(CC_LE);
                a.movzx_al_r32(R14);
                a.mov_ri32(R15, fallthrough);
                a.mov_ri32(RCX, target);
                a.cmovcc32(CC_LE, R15, RCX);
                (false, None)
            }
            Insn::Bgtz { rs, off } => {
                let target = branch_target(off);
                a.cmp_mi32(RBX, gpr_off(rs), 0);
                a.setcc_al(CC_G);
                a.movzx_al_r32(R14);
                a.mov_ri32(R15, fallthrough);
                a.mov_ri32(RCX, target);
                a.cmovcc32(CC_G, R15, RCX);
                (false, None)
            }
            Insn::Bltz { rs, off } => {
                let target = branch_target(off);
                a.cmp_mi32(RBX, gpr_off(rs), 0);
                a.setcc_al(CC_L);
                a.movzx_al_r32(R14);
                a.mov_ri32(R15, fallthrough);
                a.mov_ri32(RCX, target);
                a.cmovcc32(CC_L, R15, RCX);
                (false, None)
            }
            Insn::Bgez { rs, off } => {
                let target = branch_target(off);
                a.cmp_mi32(RBX, gpr_off(rs), 0);
                a.setcc_al(CC_GE);
                a.movzx_al_r32(R14);
                a.mov_ri32(R15, fallthrough);
                a.mov_ri32(RCX, target);
                a.cmovcc32(CC_GE, R15, RCX);
                (false, None)
            }
            Insn::Bc1f { off } => {
                let target = branch_target(off);
                a.movzx_rm8(RAX, RBX, FCC_OFF);
                a.alu_ri32(7, RAX, 0);
                a.setcc_al(CC_Z);
                a.movzx_al_r32(R14);
                a.mov_ri32(R15, fallthrough);
                a.mov_ri32(RCX, target);
                a.cmovcc32(CC_Z, R15, RCX);
                (false, None)
            }
            Insn::Bc1t { off } => {
                let target = branch_target(off);
                a.movzx_rm8(RAX, RBX, FCC_OFF);
                a.alu_ri32(7, RAX, 0);
                a.setcc_al(CC_NZ);
                a.movzx_al_r32(R14);
                a.mov_ri32(R15, fallthrough);
                a.mov_ri32(RCX, target);
                a.cmovcc32(CC_NZ, R15, RCX);
                (false, None)
            }
            _ => unreachable!(),
        }
    }

    fn compile_block(
        cpu: &CpuState,
        mem: &mut PspMemory,
        cache: &mut JitCache,
        entry_pc: u32,
    ) -> BlockEntry {
        let epoch = mem.code_epoch();
        let read_ram_word = |ram: &[u8], addr: u32| -> Option<u32> {
            let paddr = addr & 0x1FFF_FFFF;
            let off = paddr.wrapping_sub(RAM_BASE) as usize;
            if off <= RAM_SIZE - 4 {
                Some(u32::from_le_bytes(ram[off..off + 4].try_into().unwrap()))
            } else {
                None
            }
        };

        let Some(first_word) = read_ram_word(&mem.ram, entry_pc) else {
            return BlockEntry {
                pc: entry_pc,
                code_epoch: epoch,
                func: None,
                steps: 0,
                fallback: true,
            };
        };
        let first_insn = decode(first_word, entry_pc);
        if is_block_stopper(entry_pc, first_insn) {
            return BlockEntry {
                pc: entry_pc,
                code_epoch: epoch,
                func: None,
                steps: 0,
                fallback: true,
            };
        }

        if cache.slab.is_none() {
            cache.slab = CodeSlab::new(SLAB_BYTES);
            if cache.slab.is_none() {
                cache.disabled = true;
                return BlockEntry {
                    pc: entry_pc,
                    code_epoch: epoch,
                    func: None,
                    steps: 0,
                    fallback: true,
                };
            }
        }

        let mut a = Asm::new();
        // Prologue
        a.push(RBX);
        a.push(RBP);
        a.push(R12);
        a.push(R13);
        a.push(R14);
        a.push(R15);
        // Reserve 40 bytes (32 shadow space + 8 align -> 6*8 + 8 + 40 = 96 = 16-aligned)
        a.alu_ri64(5, RSP, 40);
        a.mov_rr64(R13, RCX);
        a.mov_rm64(RBX, R13, ENV_CPU_OFF);
        a.mov_rm64(R12, R13, ENV_RAM_OFF);

        let mut cur_pc = entry_pc;
        let mut count = 0usize;
        let mut ended_by_branch = false;

        while count < MAX_BLOCK_INSNS {
            if count > 0 && cpu.lookup_nid(cur_pc).is_some() {
                break;
            }
            let Some(word) = read_ram_word(&mem.ram, cur_pc) else {
                break;
            };
            let insn = decode(word, cur_pc);
            if is_block_stopper(cur_pc, insn) {
                break;
            }
            let off = ((cur_pc & 0x1FFF_FFFF) - RAM_BASE) as usize;
            mem.mark_code_page(off);

            if insn.has_delay_slot() {
                let delay_pc = cur_pc.wrapping_add(4);
                let Some(delay_word) = read_ram_word(&mem.ram, delay_pc) else {
                    break;
                };
                let delay_insn = decode(delay_word, delay_pc);
                if delay_insn.has_delay_slot() || is_block_stopper(delay_pc, delay_insn) {
                    if count == 0 {
                        return BlockEntry {
                            pc: entry_pc,
                            code_epoch: epoch,
                            func: None,
                            steps: 0,
                            fallback: true,
                        };
                    }
                    break;
                }
                let d_off = ((delay_pc & 0x1FFF_FFFF) - RAM_BASE) as usize;
                mem.mark_code_page(d_off);

                let (is_likely, _) = emit_eval_branch(&mut a, cur_pc, insn);
                if is_likely {
                    let mut skip_delay = Label::new();
                    a.test_rr32(R14, R14);
                    a.jcc(CC_Z, &mut skip_delay);
                    emit_simple(&mut a, delay_pc, delay_word, delay_insn);
                    a.bind(&mut skip_delay);
                } else {
                    emit_simple(&mut a, delay_pc, delay_word, delay_insn);
                }
                count += 1;
                a.mov_mr32(RBX, PC_OFF, R15);
                ended_by_branch = true;
                break;
            } else {
                emit_simple(&mut a, cur_pc, word, insn);
                count += 1;
                cur_pc = cur_pc.wrapping_add(4);
            }
        }

        if count == 0 {
            return BlockEntry {
                pc: entry_pc,
                code_epoch: epoch,
                func: None,
                steps: 0,
                fallback: true,
            };
        }

        if !ended_by_branch {
            a.mov_mi32(RBX, PC_OFF, cur_pc);
        }
        a.add_mi64(RBX, INSN_OFF, count as i32);
        a.mov_ri32(RAX, count as u32);
        a.alu_ri64(0, RSP, 40);
        a.pop(R15);
        a.pop(R14);
        a.pop(R13);
        a.pop(R12);
        a.pop(RBP);
        a.pop(RBX);
        a.ret();

        let func = if let Some(slab) = &mut cache.slab {
            if let Some(f) = slab.alloc(&a.code) {
                Some(f)
            } else {
                cache.reset_all();
                cache.slab.as_mut().and_then(|s| s.alloc(&a.code))
            }
        } else {
            None
        };
        BlockEntry {
            pc: entry_pc,
            code_epoch: epoch,
            func,
            steps: count as u8,
            fallback: func.is_none(),
        }
    }

    pub fn run_chunk(cpu: &mut CpuState, mem: &mut PspMemory, max_steps: usize) -> usize {
        if max_steps == 0 || !cpu.running || cpu.vblank_wait {
            return 0;
        }
        if std::env::var_os("MHP3RD_NO_JIT").is_some() {
            let mut steps = 0;
            while cpu.running && !cpu.vblank_wait && steps < max_steps {
                interp::step(cpu, mem);
                steps += 1;
            }
            return steps;
        }
        let mut cache = cpu
            .jit
            .take()
            .unwrap_or_else(|| Box::new(JitCache::default()));
        if cache.disabled {
            cpu.jit = Some(cache);
            let mut steps = 0;
            while cpu.running && !cpu.vblank_wait && steps < max_steps {
                interp::step(cpu, mem);
                steps += 1;
            }
            return steps;
        }

        let (ram, ram_page_gen, ram_code_pages, write_gen_ptr, code_epoch_ptr, track_writes) =
            mem.jit_pointers();
        let mut env = JitEnv {
            cpu: cpu as *mut CpuState,
            mem: mem as *mut PspMemory,
            ram,
            ram_page_gen,
            ram_code_pages,
            write_gen_ptr,
            code_epoch_ptr,
            track_writes,
        };

        let mut steps = 0usize;
        while cpu.running && !cpu.vblank_wait && steps < max_steps {
            let pc = cpu.pc;
            if pc == RETURN_SENTINEL || cpu.lookup_nid(pc).is_some() {
                interp::step(cpu, mem);
                steps += 1;
                env.track_writes = u8::from(mem.tracks_guest_writes());
                continue;
            }
            let paddr = pc & 0x1FFF_FFFF;
            let ram_off = paddr.wrapping_sub(RAM_BASE) as usize;
            if ram_off > RAM_SIZE - 4 {
                interp::step(cpu, mem);
                steps += 1;
                continue;
            }
            let slot = ((pc >> 2) as usize) & (CACHE_SIZE - 1);
            let epoch = mem.code_epoch();
            let mut entry = cache.entries[slot];
            if entry.pc != pc || entry.code_epoch != epoch {
                entry = compile_block(cpu, mem, &mut cache, pc);
                cache.entries[slot] = entry;
            }
            if entry.fallback || (max_steps - steps) < entry.steps as usize {
                interp::step(cpu, mem);
                steps += 1;
                env.track_writes = u8::from(mem.tracks_guest_writes());
                continue;
            }
            let func = entry.func.unwrap();
            let ran = unsafe { func(&mut env as *mut JitEnv) } as usize;
            steps += ran;
        }

        cpu.jit = Some(cache);
        steps
    }
}

#[cfg(not(all(target_arch = "x86_64", target_os = "windows")))]
mod x64_impl {
    use crate::cpu::CpuState;
    use crate::interp;
    use crate::memory::PspMemory;

    #[derive(Default)]
    pub struct JitCache;

    pub fn run_chunk(cpu: &mut CpuState, mem: &mut PspMemory, max_steps: usize) -> usize {
        let mut steps = 0usize;
        while cpu.running && !cpu.vblank_wait && steps < max_steps {
            interp::step(cpu, mem);
            steps += 1;
        }
        steps
    }
}

pub use x64_impl::{run_chunk, JitCache};

#[cfg(all(test, target_arch = "x86_64", target_os = "windows"))]
mod tests {
    use super::*;
    use crate::cpu::CpuState;
    use crate::interp;
    use crate::memory::{PspMemory, RAM_BASE};

    fn run_both(words: &[u32], init: impl Fn(&mut CpuState, &mut PspMemory), max_steps: usize) {
        let mut cpu_i = CpuState::new();
        let mut mem_i = PspMemory::new();
        let mut cpu_j = CpuState::new();
        let mut mem_j = PspMemory::new();
        mem_i.set_scaled_tracking(true);
        mem_j.set_scaled_tracking(true);

        let entry = RAM_BASE + 0x1000;
        for (i, &w) in words.iter().enumerate() {
            let addr = entry + (i as u32) * 4;
            mem_i.write_u32(addr, w);
            mem_j.write_u32(addr, w);
        }
        cpu_i.pc = entry;
        cpu_j.pc = entry;
        cpu_i.running = true;
        cpu_j.running = true;
        init(&mut cpu_i, &mut mem_i);
        init(&mut cpu_j, &mut mem_j);

        let mut steps_i = 0usize;
        while cpu_i.running && !cpu_i.vblank_wait && steps_i < max_steps {
            interp::step(&mut cpu_i, &mut mem_i);
            steps_i += 1;
        }
        let steps_j = run_chunk(&mut cpu_j, &mut mem_j, max_steps);

        assert_eq!(steps_j, steps_i, "step count mismatch");
        assert_eq!(cpu_j.pc, cpu_i.pc, "pc mismatch");
        assert_eq!(cpu_j.gpr, cpu_i.gpr, "gpr mismatch");
        assert_eq!(
            cpu_j.fpr.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            cpu_i.fpr.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            "fpr mismatch"
        );
        assert_eq!(cpu_j.lo, cpu_i.lo, "lo mismatch");
        assert_eq!(cpu_j.hi, cpu_i.hi, "hi mismatch");
        assert_eq!(cpu_j.fcr31_cc, cpu_i.fcr31_cc, "fcr31_cc mismatch");
        assert_eq!(cpu_j.insn_count, cpu_i.insn_count, "insn_count mismatch");
        assert_eq!(mem_j.ram[..0x20000], mem_i.ram[..0x20000], "ram mismatch");
        assert_eq!(mem_j.vram[..0x4000], mem_i.vram[..0x4000], "vram mismatch");
    }

    #[test]
    fn jit_matches_interp_alu_branches_memory_and_fpu() {
        // Loop summing 1..=10 into $v0 ($2), storing to RAM and VRAM, testing branches & FPU.
        let program = [
            0x2404_000A, // addiu $a0, $0, 10
            0x2402_0000, // addiu $v0, $0, 0
            0x3C05_0801, // lui   $a1, 0x0801 (0x0801_0000)
            // loop (pc + 12):
            0x0044_1021, // addu  $v0, $v0, $a0
            0xACA2_0000, // sw    $v0, 0($a1)
            0x24A5_0004, // addiu $a1, $a1, 4
            0x1480_FFFC, // bne   $a0, $0, loop (off = -4)
            0x2484_FFFF, // addiu $a0, $a0, -1 (delay slot modifies $a0!)
            // FPU check: 3.5 + 2.25 -> $f2, compare lt
            0x3C06_4060, // lui   $a2, 0x4060 (3.5f)
            0x4486_0000, // mtc1  $a2, $f0
            0x3C07_4010, // lui   $a3, 0x4010 (2.25f)
            0x4487_0800, // mtc1  $a3, $f1
            0x4601_0080, // add.s $f2, $f0, $f1
            0x4600_083C, // c.lt.s $f1, $f0 (true)
            0x4501_0001, // bc1t  +1 -> skip nop
            0x0000_0000, // nop
            0x2408_002A, // addiu $t0, $0, 42
            // Store to VRAM fallback path
            0x3C09_0400, // lui   $t1, 0x0400
            0xAD28_0000, // sw    $t0, 0($t1)
            0x0000_000D, // break 0 (halts cleanly)
        ];
        run_both(&program, |_, _| {}, 200);
    }

    #[test]
    fn jit_matches_interp_beql_and_mult_shifts() {
        let program = [
            0x2404_0005, // addiu $a0, $0, 5
            0x2405_FFFC, // addiu $a1, $0, -4
            0x0085_0018, // mult  $a0, $a1
            0x0000_3012, // mflo  $a2
            0x0000_3810, // mfhi  $a3
            0x5084_0001, // beql  $a0, $a0, +1 (taken -> executes delay slot)
            0x2408_0001, // addiu $t0, $0, 1
            0x5484_0001, // bnel  $a0, $a0, +1 (not taken -> skips delay slot)
            0x2409_0063, // addiu $t1, $0, 99
            0x0005_5083, // sra   $t2, $a1, 2
            0x7C05_58A0, // seb   $t3, $a1
            0x0000_000D, // break 0
        ];
        run_both(&program, |_, _| {}, 50);
    }

    #[test]
    fn jit_invalidates_on_self_modifying_write() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        let entry = RAM_BASE + 0x2000;
        mem.write_u32(entry, 0x2402_0001); // addiu $v0, $0, 1
        mem.write_u32(entry + 4, 0x0000_000D); // break 0
        cpu.pc = entry;
        cpu.running = true;
        run_chunk(&mut cpu, &mut mem, 1);
        assert_eq!(cpu.gpr[2], 1);

        // Overwrite entry with addiu $v0, $0, 77
        mem.write_u32(entry, 0x2402_004D);
        cpu.pc = entry;
        cpu.running = true;
        run_chunk(&mut cpu, &mut mem, 1);
        assert_eq!(cpu.gpr[2], 77);
    }

    #[test]
    #[ignore = "requires local MHP3rd ISO"]
    fn jit_diff_boot_eboot() {
        let mut iso = psp_iso::iso9660::IsoReader::open(std::env::var_os("MHP3RD_ISO").unwrap()).unwrap();
        let raw = iso.read_file("PSP_GAME/SYSDIR/EBOOT.BIN").unwrap();
        let bytes = if raw.starts_with(b"~PSP") { psp_decrypt::decrypt_psp(&raw).unwrap() } else { raw };
        let elf = psp_elf::PspElf::parse(&bytes).unwrap();
        let mut cpu_i = CpuState::new();
        let mut mem_i = PspMemory::new();
        cpu_i.logging_enabled = false;
        cpu_i.load_elf(&elf, &mut mem_i);
        cpu_i.configure_disc("NPJB40001");

        let mut cpu_j = CpuState::new();
        let mut mem_j = PspMemory::new();
        cpu_j.logging_enabled = false;
        cpu_j.load_elf(&elf, &mut mem_j);
        cpu_j.configure_disc("NPJB40001");

        let mut total = 0usize;
        while total < 600_000 {
            let prev_pc = cpu_j.pc;
            let sj = run_chunk(&mut cpu_j, &mut mem_j, 64);
            assert!(sj > 0);
            for k in 0..sj {
                interp::step(&mut cpu_i, &mut mem_i);
                if (total + k + 1) % 300_000 == 0 && cpu_i.running && !cpu_i.vblank_wait {
                    cpu_i.yield_thread();
                }
            }
            total += sj;
            if cpu_i.pc != cpu_j.pc || cpu_i.gpr != cpu_j.gpr || cpu_i.lo != cpu_j.lo || cpu_i.hi != cpu_j.hi {
                let mut listing = String::new();
                for off in 0..sj.min(32) {
                    let a = prev_pc.wrapping_add((off as u32) * 4);
                    let w = mem_i.read_u32(a);
                    let d = allegrex::decode::decode(w, a);
                    listing.push_str(&format!("  0x{a:08X}: 0x{w:08X} {d:?}\n"));
                }
                panic!(
                    "First divergence at step {total}, block_start=0x{prev_pc:08X} (ran {sj}):\npc_i=0x{:08X} pc_j=0x{:08X}\ngpr_i={:?}\ngpr_j={:?}\nblock:\n{listing}",
                    cpu_i.pc, cpu_j.pc, cpu_i.gpr, cpu_j.gpr
                );
            }
        }
        println!("600k boot steps matched 100%");
    }
}
