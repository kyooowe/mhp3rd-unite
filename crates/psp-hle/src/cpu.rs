use std::collections::HashMap;
use std::path::PathBuf;

use psp_elf::PspElf;
use psp_iso::iso9660::IsoReader;

use crate::ge::GeState;
use crate::memory::{PspMemory, VRAM_BASE};
use crate::nid;

#[cfg(all(target_arch = "aarch64", any(target_os = "android", target_os = "linux")))]
pub(crate) use crate::jit_a64 as jit_backend;
#[cfg(not(all(target_arch = "aarch64", any(target_os = "android", target_os = "linux"))))]
pub(crate) use crate::jit_x64 as jit_backend;

pub type RecompiledFn = fn(&mut CpuState, &mut PspMemory);

pub const RETURN_SENTINEL: u32 = 0xFFFF_FFF0;
pub const HEAP_START: u32 = 0x0A30_0000;
pub const HEAP_END: u32 = 0x0BF0_0000;
// The runtime budgets 1.5 million guest instructions per 60 Hz frame.
pub(crate) const SCHEDULER_TICKS_PER_US: u64 = 90;
const VBLANK_TICKS: u64 = 1_500_000;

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
    pub priority: i32,
    pub waiting_sema: Option<(u32, i32)>,
    pub waiting_ef: Option<(u32, u32, u32, u32)>,
    pub waiting_mutex: Option<(u32, u32)>,
    pub waiting_frame: bool,
    pub waiting_vblank: bool,
    pub wait_vblanks: u8,
    pub(crate) delay_until: Option<u64>,
    pub sleeping: bool,
    pub wakeup_count: i32,
}

pub struct PspMutex {
    pub owner: Option<usize>,
    pub count: u32,
    pub recursive: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PspVTimer {
    pub active: bool,
    pub handler: u32,
    pub common: u32,
    pub next_tick: u64,
}

pub struct OpenFile {
    pub iso_path: String,
    pub lba: Option<u32>,
    pub size: u64,
    pub pos: u64,
    pub last_async_res: i64,
}

#[repr(C, align(16))]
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
    pub dispatch_suspended: bool,
    pub insn_count: u64,
    idle_ticks: u64,
    next_vblank_tick: Option<u64>,
    next_delay_tick: Option<u64>,
    pub(crate) next_vtimer_tick: Option<u64>,
    pub display_fb_addr: u32,
    pub display_buf_width: u32,
    pub display_pixel_format: u32,
    pub display_flip_count: u64,
    pub ctrl_buttons: u32,
    pub(crate) opening_movie_skip: OpeningMovieSkip,
    portable_3rd_hd: bool,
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
    pub vtimers: HashMap<u32, PspVTimer>,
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
    pub audio_mixer: std::sync::Arc<crate::audio::AudioMixer>,
    pub atrac: crate::atrac3::AtracState,
    pub sas: crate::sas::SasState,
    pub mouse_camera: crate::mouse_camera::MouseCamera,
    pub hle_logs: Vec<String>,
    pub logging_enabled: bool,
    pub insn_cache: Vec<(u32, u32, allegrex::decode::Insn)>,
    pub(crate) jit: Option<Box<jit_backend::JitCache>>,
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
            dispatch_suspended: false,
            insn_count: 0,
            idle_ticks: 0,
            next_vblank_tick: None,
            next_delay_tick: None,
            next_vtimer_tick: None,
            display_fb_addr: VRAM_BASE,
            display_flip_count: 0,
            display_buf_width: 512,
            display_pixel_format: 3,
            ctrl_buttons: 0,
            opening_movie_skip: OpeningMovieSkip::Disabled,
            portable_3rd_hd: false,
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
            vtimers: HashMap::new(),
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
            audio_mixer: crate::audio::AudioMixer::new(),
            atrac: crate::atrac3::AtracState::default(),
            sas: crate::sas::SasState::default(),
            mouse_camera: Default::default(),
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
        self.portable_3rd_hd = portable_3rd_hd;
        self.character_save_flow = Default::default();
        self.ge.confirmation_cues = portable_3rd_hd.then(Default::default);
        self.opening_movie_skip = if portable_3rd_hd {
            OpeningMovieSkip::Armed
        } else {
            OpeningMovieSkip::Disabled
        };
    }

    pub fn is_portable_3rd_hd(&self) -> bool {
        self.portable_3rd_hd
    }

    pub fn disarm_opening_movie_skip(&mut self) {
        self.opening_movie_skip = OpeningMovieSkip::Disabled;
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

    pub(crate) fn scheduler_tick(&self) -> u64 {
        self.insn_count.saturating_add(self.idle_ticks)
    }

    fn advance_scheduler_to(&mut self, tick: u64) {
        self.idle_ticks += tick.saturating_sub(self.scheduler_tick());
    }

    pub(crate) fn begin_scheduler_frame(&mut self) {
        if let Some(tick) = self.next_vblank_tick {
            if !self.vblank_wait {
                return;
            }
            self.advance_scheduler_to(tick);
        }
        self.next_vblank_tick = Some(self.scheduler_tick() + VBLANK_TICKS);
        self.vblank_wait = false;
        for thread in &mut self.threads {
            thread.waiting_frame = false;
            thread.waiting_vblank = false;
            thread.wait_vblanks = thread.wait_vblanks.saturating_sub(1);
        }
        self.wake_delayed_threads();
        if self
            .current_thread_idx
            .is_some_and(|idx| !Self::is_runnable(&self.threads[idx]))
        {
            self.yield_thread();
        }
    }

    pub(crate) fn delay_current_thread(&mut self, microseconds: u32) {
        if let Some(idx) = self.current_thread_idx {
            let tick = self.scheduler_tick() + u64::from(microseconds) * SCHEDULER_TICKS_PER_US;
            self.threads[idx].delay_until = Some(tick);
            self.next_delay_tick = Some(self.next_delay_tick.map_or(tick, |next| next.min(tick)));
        }
    }

    pub(crate) fn refresh_next_vtimer_tick(&mut self) {
        self.next_vtimer_tick = self
            .vtimers
            .values()
            .filter(|vt| vt.active && vt.handler != 0)
            .map(|vt| vt.next_tick)
            .min();
    }

    pub(crate) fn delay_due_before_vblank(&self) -> bool {
        let next_wake = match (self.next_delay_tick, self.next_vtimer_tick) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        next_wake
            .zip(self.next_vblank_tick)
            .is_some_and(|(deadline, vblank)| deadline < vblank && self.scheduler_tick() < vblank)
    }

    pub(crate) fn steps_until_scheduler_event(&self) -> usize {
        let deadline = self
            .next_delay_tick
            .unwrap_or(u64::MAX)
            .min(self.next_vtimer_tick.unwrap_or(u64::MAX))
            .min(self.next_vblank_tick.unwrap_or(u64::MAX));
        deadline
            .saturating_sub(self.scheduler_tick())
            .try_into()
            .unwrap_or(usize::MAX)
    }

    fn wake_delayed_threads(&mut self) {
        let now = self.scheduler_tick();
        self.next_delay_tick = None;
        for thread in &mut self.threads {
            if thread.delay_until.is_some_and(|tick| now >= tick) {
                thread.delay_until = None;
            }
            if let Some(tick) = thread.delay_until.filter(|_| thread.started) {
                self.next_delay_tick = Some(self.next_delay_tick.map_or(tick, |next| next.min(tick)));
            }
        }
    }

    pub(crate) fn is_runnable(thread: &PspThread) -> bool {
        thread.started
            && !thread.sleeping
            && thread.waiting_sema.is_none()
            && thread.waiting_ef.is_none()
            && thread.waiting_mutex.is_none()
            && !thread.waiting_frame
            && thread.wait_vblanks == 0
            && thread.delay_until.is_none()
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
        self.wake_delayed_threads();
        if self
            .next_vblank_tick
            .is_some_and(|tick| self.scheduler_tick() >= tick)
        {
            self.vblank_wait = true;
        }
        let Some(cur) = self.current_thread_idx else {
            return false;
        };
        let cur_runnable = Self::is_runnable(&self.threads[cur]);
        if cur_runnable && self.dispatch_suspended {
            return false;
        }
        let n = self.threads.len();
        let next_runnable = |threads: &[PspThread]| {
            (1..=n)
                .map(|step| (cur + step) % n)
                .filter(|&idx| {
                    let t = &threads[idx];
                    if !Self::is_runnable(t) {
                        return false;
                    }
                    if cur_runnable {
                        t.priority <= threads[cur].priority
                    } else {
                        true
                    }
                })
                .min_by_key(|&idx| threads[idx].priority)
        };
        let mut next = next_runnable(&self.threads);
        if next.is_none() && !cur_runnable && !self.vblank_wait && self.delay_due_before_vblank() {
            let next_wake = match (self.next_delay_tick, self.next_vtimer_tick) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            if let Some(tick) = next_wake {
                self.advance_scheduler_to(tick);
                self.wake_delayed_threads();
                next = next_runnable(&self.threads);
            }
        }
        if next.is_none() && !cur_runnable {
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
                next = next_runnable(&self.threads);
            }
        }
        let Some(next_idx) = next else {
            if !cur_runnable
                && (self.next_delay_tick.is_some()
                    || self.next_vtimer_tick.is_some()
                    || self.threads.iter().any(|t| t.started && t.wait_vblanks > 0))
            {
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
