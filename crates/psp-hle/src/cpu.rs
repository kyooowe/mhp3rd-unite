use std::collections::HashMap;
use std::path::PathBuf;

use psp_elf::PspElf;
use psp_iso::iso9660::IsoReader;

use crate::ge::GeState;
use crate::memory::{PspMemory, VRAM_BASE};
use crate::nid;

pub type RecompiledFn = fn(&mut CpuState, &mut PspMemory);

pub const RETURN_SENTINEL: u32 = 0xFFFF_FFF0;
pub const HEAP_START: u32 = 0x0A30_0000;
pub const HEAP_END: u32 = 0x0BF0_0000;

#[derive(Clone, Copy, Default)]
pub(crate) enum OpeningMovieSkip {
    #[default]
    Disabled,
    Armed,
    Waiting(u8),
    Pressing(u8),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SubIntrHandler {
    pub handler: u32,
    pub arg: u32,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct PspThread {
    pub id: u32,
    pub entry: u32,
    pub gpr: [u32; 32],
    pub fpr: [f32; 32],
    pub vfpu: [f32; 128],
    pub vfpu_prefix: [u32; 3],
    pub vfpu_cc: u8,
    pub fcr31_cc: bool,
    pub fcr31: u32,
    pub lo: u32,
    pub hi: u32,
    pub pc: u32,
    pub started: bool,
    pub waiting_sema: Option<(u32, i32)>,
    pub waiting_ef: Option<(u32, u32, u32, u32)>,
    pub waiting_mutex: Option<(u32, u32)>,
    pub waiting_frame: bool,
    pub waiting_vblank: bool,
    pub wait_vblanks: u8,
    pub sleeping: bool,
    pub wakeup_count: i32,
}

pub struct PspMutex {
    pub owner: Option<usize>,
    pub count: u32,
    pub recursive: bool,
}

pub struct OpenFile {
    pub iso_path: String,
    pub lba: Option<u32>,
    pub size: u64,
    pub pos: u64,
    pub last_async_res: i64,
}

pub struct CpuState {
    pub gpr: [u32; 32],
    pub fpr: [f32; 32],
    pub vfpu: [f32; 128],
    pub vfpu_prefix: [u32; 3],
    pub lo: u32,
    pub hi: u32,
    pub pc: u32,
    pub fcr31_cc: bool,
    pub fcr31: u32,
    pub vfpu_cc: u8,
    pub running: bool,
    pub vblank_wait: bool,
    pub switched_thread: bool,
    pub insn_count: u64,
    pub display_fb_addr: u32,
    pub display_buf_width: u32,
    pub display_pixel_format: u32,
    pub display_flip_count: u64,
    pub ctrl_buttons: u32,
    pub(crate) opening_movie_skip: OpeningMovieSkip,
    pub ctrl_lx: u8,
    pub ctrl_ly: u8,
    pub functions: HashMap<u32, RecompiledFn>,
    pub nid_map: HashMap<u32, u32>, // stub_addr -> NID
    nid_min: u32,
    nid_max: u32,
    nid_table: Vec<Option<u32>>,
    pub threads: Vec<PspThread>,
    pub current_thread_idx: Option<usize>,
    pub next_thread_id: u32,
    pub heap_next: u32,
    pub mem_blocks: HashMap<u32, u32>,
    pub next_block_id: u32,
    pub semas: HashMap<u32, i32>,
    pub event_flags: HashMap<u32, u32>,
    pub mutexes: HashMap<u32, PspMutex>,
    pub callbacks: HashMap<u32, (u32, u32)>,
    pub sub_intrs: HashMap<(u32, u32), SubIntrHandler>,
    pub savedata_status: u32,
    pub savedata_directory: Option<PathBuf>,
    pub(crate) character_save_flow: crate::character_save::CharacterSaveFlow,
    pub osk: crate::utility::OskState,
    pub mpeg: crate::mpeg::MpegState,
    pub iso: Option<IsoReader>,
    pub open_files: HashMap<u32, OpenFile>,
    pub next_fd: u32,
    pub ge: GeState,
    pub hle_logs: Vec<String>,
    pub logging_enabled: bool,
    pub insn_cache: Vec<(u32, u32, allegrex::decode::Insn)>,
    pub(crate) jit: Option<Box<crate::jit_x64::JitCache>>,
}

impl Default for CpuState {
    fn default() -> Self {
        let mut gpr = [0u32; 32];
        // Default PSP stack pointer in reserved 0x0800_0000..0x0880_0000 region
        // so user-mode heap clears above 0x0A00_0000 cannot overwrite thread stacks.
        gpr[29] = 0x083F_F000;
        gpr[31] = RETURN_SENTINEL;
        Self {
            gpr,
            fpr: [0.0; 32],
            vfpu: [0.0; 128],
            vfpu_prefix: [0xe4, 0xe4, 0],
            lo: 0,
            hi: 0,
            pc: 0,
            fcr31_cc: false,
            fcr31: 0,
            vfpu_cc: 0,
            running: false,
            vblank_wait: false,
            switched_thread: false,
            insn_count: 0,
            display_fb_addr: VRAM_BASE,
            display_flip_count: 0,
            display_buf_width: 512,
            display_pixel_format: 3,
            ctrl_buttons: 0,
            opening_movie_skip: OpeningMovieSkip::Disabled,
            ctrl_lx: 128,
            ctrl_ly: 128,
            functions: HashMap::new(),
            nid_map: HashMap::new(),
            nid_min: u32::MAX,
            nid_max: 0,
            nid_table: Vec::new(),
            threads: Vec::new(),
            current_thread_idx: None,
            next_thread_id: 1,
            heap_next: HEAP_START,
            mem_blocks: HashMap::new(),
            next_block_id: 1,
            semas: HashMap::new(),
            event_flags: HashMap::new(),
            mutexes: HashMap::new(),
            callbacks: HashMap::new(),
            sub_intrs: HashMap::new(),
            savedata_status: 0,
            savedata_directory: None,
            character_save_flow: Default::default(),
            osk: crate::utility::OskState::default(),
            mpeg: crate::mpeg::MpegState::default(),
            iso: None,
            open_files: HashMap::new(),
            next_fd: 10,
            ge: GeState::new(),
            hle_logs: Vec::new(),
            logging_enabled: true,
            insn_cache: vec![(0, 0, allegrex::decode::Insn::Nop); 65_536],
            jit: None,
        }
    }
}

impl CpuState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn configure_disc(&mut self, disc_id: &str) {
        let portable_3rd_hd = disc_id.eq_ignore_ascii_case("NPJB40001");
        self.character_save_flow = Default::default();
        self.ge.confirmation_cues = portable_3rd_hd.then(Default::default);
        self.opening_movie_skip = if portable_3rd_hd {
            OpeningMovieSkip::Armed
        } else {
            OpeningMovieSkip::Disabled
        };
    }

    pub fn can_speed_up_character_save(&self) -> bool {
        self.character_save_flow.can_speed_up()
    }

    pub fn is_memory_stick_screen(&self) -> bool {
        self.character_save_flow.is_memory_stick_screen()
    }

    pub fn is_playing_movie(&self) -> bool {
        self.mpeg.is_playing()
    }

    pub fn load_elf(&mut self, elf: &PspElf, mem: &mut PspMemory) {
        mem.load_elf(elf);
        self.pc = elf.e_entry;
        if let Some(ref info) = elf.module_info {
            self.gpr[28] = info.gp;
        }
        self.nid_map.clear();
        self.nid_min = u32::MAX;
        self.nid_max = 0;
        self.nid_table.clear();
        for imp in &elf.imports {
            for (i, &nid) in imp.nids.iter().enumerate() {
                let addr = imp.stub_addr.wrapping_add((i as u32) * 8);
                self.nid_map.insert(addr, nid);
                self.nid_min = self.nid_min.min(addr);
                self.nid_max = self.nid_max.max(addr);
            }
        }
        if self.nid_min <= self.nid_max {
            let span = (self.nid_max - self.nid_min) as usize;
            if span <= 1024 * 1024 {
                self.nid_table.resize((span >> 3) + 1, None);
                for (&addr, &nid) in &self.nid_map {
                    if ((addr - self.nid_min) & 7) == 0 {
                        self.nid_table[((addr - self.nid_min) >> 3) as usize] = Some(nid);
                    }
                }
            }
        }
        self.running = true;
    }

    #[inline(always)]
    pub fn lookup_nid(&self, pc: u32) -> Option<u32> {
        if self.nid_min <= self.nid_max {
            if pc < self.nid_min || pc > self.nid_max {
                return None;
            }
            if !self.nid_table.is_empty() && ((pc - self.nid_min) & 7) == 0 {
                return self.nid_table[((pc - self.nid_min) >> 3) as usize];
            }
            return self.nid_map.get(&pc).copied();
        }
        if !self.nid_map.is_empty() {
            return self.nid_map.get(&pc).copied();
        }
        None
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

    /// Saves current thread context (resuming at `pc`, or `$ra` when yielding from a stub)
    /// and switches to the next started thread.
    pub fn yield_thread(&mut self) {
        let _ = self.yield_thread_at(self.pc);
    }

    pub fn yield_thread_from_stub(&mut self) {
        self.switched_thread = self.yield_thread_at(self.gpr[31]);
    }

    fn yield_thread_at(&mut self, resume_pc: u32) -> bool {
        let Some(cur) = self.current_thread_idx else {
            return false;
        };
        let is_runnable = |t: &PspThread| {
            t.started
                && !t.sleeping
                && t.waiting_sema.is_none()
                && t.waiting_ef.is_none()
                && t.waiting_mutex.is_none()
                && !t.waiting_frame
                && t.wait_vblanks == 0
        };
        let n = self.threads.len();
        let mut next = None;
        for step in 1..=n {
            let idx = (cur + step) % n;
            if is_runnable(&self.threads[idx]) {
                next = Some(idx);
                break;
            }
        }
        if next.is_none() {
            let mut woke_frame = false;
            let mut woke_vblank = false;
            for t in &mut self.threads {
                if t.started && t.waiting_frame {
                    woke_frame = true;
                    woke_vblank |= t.waiting_vblank;
                    t.waiting_frame = false;
                    t.waiting_vblank = false;
                }
            }
            if woke_frame {
                if woke_vblank {
                    self.vblank_wait = true;
                }
                for step in 1..=n {
                    let idx = (cur + step) % n;
                    if is_runnable(&self.threads[idx]) {
                        next = Some(idx);
                        break;
                    }
                }
            }
        }
        let Some(next_idx) = next else {
            if self.threads.iter().any(|t| t.started && t.wait_vblanks > 0) {
                self.vblank_wait = true;
            }
            return false;
        };
        if next_idx == cur {
            return false;
        }

        self.threads[cur].gpr = self.gpr;
        self.threads[cur].fpr = self.fpr;
        self.threads[cur].vfpu = self.vfpu;
        self.threads[cur].vfpu_prefix = self.vfpu_prefix;
        self.threads[cur].vfpu_cc = self.vfpu_cc;
        self.threads[cur].fcr31_cc = self.fcr31_cc;
        self.threads[cur].fcr31 = self.fcr31;
        self.threads[cur].lo = self.lo;
        self.threads[cur].hi = self.hi;
        self.threads[cur].pc = resume_pc;

        self.gpr = self.threads[next_idx].gpr;
        self.fpr = self.threads[next_idx].fpr;
        self.vfpu = self.threads[next_idx].vfpu;
        self.vfpu_prefix = self.threads[next_idx].vfpu_prefix;
        self.vfpu_cc = self.threads[next_idx].vfpu_cc;
        self.fcr31_cc = self.threads[next_idx].fcr31_cc;
        self.fcr31 = self.threads[next_idx].fcr31;
        self.lo = self.threads[next_idx].lo;
        self.hi = self.threads[next_idx].hi;
        self.pc = self.threads[next_idx].pc;
        self.current_thread_idx = Some(next_idx);
        true
    }
}
