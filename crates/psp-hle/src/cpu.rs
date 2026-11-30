use std::collections::HashMap;

use psp_elf::PspElf;

use crate::memory::{PspMemory, VRAM_BASE};
use crate::nid;

pub type RecompiledFn = fn(&mut CpuState, &mut PspMemory);

pub struct CpuState {
    pub gpr: [u32; 32],
    pub fpr: [f32; 32],
    pub vfpu: [f32; 128],
    pub lo: u32,
    pub hi: u32,
    pub pc: u32,
    pub running: bool,
    pub vblank_wait: bool,
    pub insn_count: u64,
    pub display_fb_addr: u32,
    pub display_buf_width: u32,
    pub display_pixel_format: u32,
    pub functions: HashMap<u32, RecompiledFn>,
    pub nid_map: HashMap<u32, u32>, // stub_addr -> NID
    pub hle_logs: Vec<String>,
}

impl Default for CpuState {
    fn default() -> Self {
        let mut gpr = [0u32; 32];
        // Default PSP user-mode stack pointer near top of 32MB/64MB user space
        gpr[29] = 0x09FF_F000;
        Self {
            gpr,
            fpr: [0.0; 32],
            vfpu: [0.0; 128],
            lo: 0,
            hi: 0,
            pc: 0,
            running: false,
            vblank_wait: false,
            insn_count: 0,
            display_fb_addr: VRAM_BASE,
            display_buf_width: 512,
            display_pixel_format: 3,
            functions: HashMap::new(),
            nid_map: HashMap::new(),
            hle_logs: Vec::new(),
        }
    }
}

impl CpuState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn load_elf(&mut self, elf: &PspElf, mem: &mut PspMemory) {
        mem.load_elf(elf);
        self.pc = elf.e_entry;
        if let Some(ref info) = elf.module_info {
            self.gpr[28] = info.gp;
        }
        self.nid_map.clear();
        for imp in &elf.imports {
            for (i, &nid) in imp.nids.iter().enumerate() {
                self.nid_map.insert(imp.stub_addr.wrapping_add((i as u32) * 8), nid);
            }
        }
        self.running = true;
    }

    pub fn call(&mut self, addr: u32, mem: &mut PspMemory) {
        if let Some(&func) = self.functions.get(&addr) {
            func(self, mem);
        } else if let Some(&nid_val) = self.nid_map.get(&addr) {
            self.dispatch_nid(nid_val, mem);
        } else {
            self.hle_logs
                .push(format!("[HLE] Unmapped call @ 0x{addr:08X}"));
        }
    }

    pub fn syscall(&mut self, code: u32, mem: &mut PspMemory) {
        self.dispatch_nid(code, mem);
    }

    pub fn dispatch_nid(&mut self, nid_val: u32, mem: &mut PspMemory) {
        nid::dispatch(nid_val, self, mem);
    }
}
