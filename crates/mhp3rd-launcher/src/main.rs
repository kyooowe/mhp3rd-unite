mod android_perf;
mod cheats;
mod config;
#[cfg(not(target_os = "android"))]
mod controller;
mod dev_play;
use dev_play::Launch;
mod g_rank;
mod guild;
mod iso_patch;
mod frame_interpolation;
#[cfg(any(test,target_os="android"))]
mod mobile_policy;
mod performance;
#[cfg(any(test, target_os = "android"))]
mod mobile;
mod mods;
mod mouse;
mod navigation;
mod item_wheel;
mod quest_hud;
mod quest_actions;
mod targeting;
mod saves;
mod scene;
mod weapon_hud;
#[cfg(any(test, target_os = "android"))]
mod touch;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use config::{AspectRatio, FpsTarget, KeyBindings, LauncherConfig, WindowMode};
use eframe::egui;
use eframe::egui_wgpu;
use frame_interpolation::FrameImage;
#[cfg(not(target_os = "android"))]
use gilrs::Gilrs;
use mods::ModEntry;
use psp_elf::PspElf;
use psp_hle::cpu::CpuState;
use psp_hle::ge::VulkanFrameStatus;
use psp_hle::memory::PspMemory;
use psp_hle::nid::nid_name;
use psp_iso::eboot::EbootFormat;
use psp_iso::iso9660::{IsoEntry, IsoReader};
use psp_iso::{inspect_psp_iso, list_iso_entries, PspDiscSummary};
use saves::SaveSlot;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Home,
    Graphics,
    Controls,
    Mods,
    Saves,
    Online,
    RecompLab,
    #[cfg(target_os = "android")]
    Files,
}

enum ExtractProgress {
    Step {
        current: usize,
        total: usize,
        label: String,
    },
    Done {
        count: usize,
        out_dir: PathBuf,
        decrypt_note: Option<String>,
    },
    Error(String),
}

struct SharedFramebuffer {
    #[cfg(target_os = "android")]
    weapon_icon: Option<Arc<psp_hle::ge::WeaponIcon>>,
    #[cfg(target_os = "android")]
    wheel_visible: bool,
    #[cfg(target_os = "android")]
    touch_menu: touch::MenuState,
    #[cfg(target_os = "android")]
    quest_interact: bool,
    #[cfg(target_os = "android")]
    wheel_offset: f32,
    previews: psp_hle::ge::item_preview::Previews,
    #[cfg(target_os = "android")]
    edge_previews: psp_hle::ge::item_preview::EdgePreviews,
    quest: Option<Arc<quest_hud::Panel>>,
    combat: Option<psp_hle::weapon::Combat>,
    size: [usize; 2],
    pixels: Vec<egui::Color32>,
    vulkan: Option<Arc<psp_hle::ge::VulkanFrame>>,
    seq: u64,
    captured: Instant,
    interpolate: bool,
    geometry: Option<psp_hle::ge::GeometryFrame>,
}

struct RuntimeShared {
    #[cfg(not(target_os = "android"))]
    stick_velocity: Mutex<Option<[f32; 2]>>,
    prompt_device: AtomicU8,
    dev_status: Mutex<Option<(&'static str, u32)>>,
    direct_vulkan: bool,
    profile: Option<Mutex<performance::Worker>>,
    stop: AtomicBool,
    running: AtomicBool,
    pending_tap_buttons: AtomicU32,
    #[cfg(any(test, target_os = "android"))]
    guard_tap: touch::guard::GuardTap,
    visibility: scene::Visibility,
    native_skip: bool,
    return_prompt: quest_actions::ReturnPrompt,
    guild: Mutex<guild::Desk>,
    adhoc: bool,
    ctrl_buttons: AtomicU32,
    ctrl_lx: AtomicU8,
    ctrl_ly: AtomicU8,
    mouse: Mutex<mouse::MouseInput>,
    targets: Mutex<targeting::Hud>,
    keyboard_prompts: Mutex<Option<psp_hle::ge::KeyboardPrompts>>,
    resolution_scale: AtomicU32,
    #[cfg(any(test, target_os = "android"))]
    item_drag: AtomicU32,
    #[cfg(any(test, target_os = "android"))]
    item_release_drag: AtomicU32,
    item_hud_percent: AtomicU8,
    status_hud_percent: AtomicU8,
    buff_hud_percent: AtomicU8,
    map_hud_percent: AtomicU8,
    select_box_hud_percent: AtomicU8,
    adaptive_resolution: AtomicBool,
    master_volume_bits: AtomicU32,
    bgm_volume_bits: AtomicU32,
    sfx_volume_bits: AtomicU32,
    frame_interval_us: AtomicU64,
    capture_geometry: AtomicBool,
    frame_seq: AtomicU64,
    fb: Mutex<SharedFramebuffer>,
    repaint_ctx: Mutex<Option<(egui::Context, egui::ViewportId)>>,
    text_request: Mutex<Option<psp_hle::utility::TextRequest>>,
    text_response: Mutex<Option<(u64, Option<Vec<String>>)>>,
}

impl RuntimeShared {
    fn new(running: bool, resolution_scale: u32, frame_interval_us: u64) -> Self {
        Self {
            #[cfg(not(target_os = "android"))]
            stick_velocity: Mutex::new(None),
            prompt_device: AtomicU8::new(if cfg!(target_os = "android") { weapon_hud::PLAYSTATION } else { weapon_hud::KEYBOARD }),
            dev_status: Mutex::new(None),
            direct_vulkan: false,
            profile: None,
            stop: AtomicBool::new(false),
            running: AtomicBool::new(running),
            pending_tap_buttons: AtomicU32::new(0),
            #[cfg(any(test, target_os = "android"))]
            guard_tap: Default::default(),
            visibility: Default::default(),
            native_skip: false,
            return_prompt: Default::default(),
            guild: Mutex::default(),
            adhoc: false,
            ctrl_buttons: AtomicU32::new(0),
            ctrl_lx: AtomicU8::new(128),
            ctrl_ly: AtomicU8::new(128),
            mouse: Mutex::default(),
            targets: Mutex::default(),
            keyboard_prompts: Mutex::new(None),
            resolution_scale: AtomicU32::new(resolution_scale),
            #[cfg(any(test, target_os = "android"))]
            item_drag: AtomicU32::new(0),
            #[cfg(any(test, target_os = "android"))]
            item_release_drag: AtomicU32::new(0),
            item_hud_percent: AtomicU8::new(100),
            status_hud_percent: AtomicU8::new(100),
            buff_hud_percent: AtomicU8::new(100),
            map_hud_percent: AtomicU8::new(100),
            select_box_hud_percent: AtomicU8::new(100),
            adaptive_resolution: AtomicBool::new(false),
            master_volume_bits: AtomicU32::new(1.0_f32.to_bits()),
            bgm_volume_bits: AtomicU32::new(0.85_f32.to_bits()),
            sfx_volume_bits: AtomicU32::new(1.0_f32.to_bits()),
            frame_interval_us: AtomicU64::new(frame_interval_us),
            capture_geometry: AtomicBool::new(false),
            frame_seq: AtomicU64::new(0),
            fb: Mutex::new(SharedFramebuffer {
                #[cfg(target_os = "android")]
                weapon_icon: None,
                #[cfg(target_os = "android")]
                wheel_visible: false,
                #[cfg(target_os = "android")]
                touch_menu: Default::default(),
                #[cfg(target_os = "android")]
                quest_interact: false,
                #[cfg(target_os = "android")]
                wheel_offset: 0.,
                previews: Default::default(),
                #[cfg(target_os = "android")]
                edge_previews: Default::default(),
                quest: None,
                combat: None,
                size: [480, 272],
                pixels: vec![egui::Color32::from_rgb(10, 12, 16); 480 * 272],
                vulkan: None,
                seq: 0,
                captured: Instant::now(),
                interpolate: false,
                geometry: None,
            }),
            repaint_ctx: Mutex::new(None),
            text_request: Mutex::new(None),
            text_response: Mutex::new(None),
        }
    }
}

#[derive(Default)]
struct KeyboardTaps {
    recent: [u32; 2],
    #[cfg(any(test, target_os = "android"))]
    chain_press: u32,
    #[cfg(any(test, target_os = "android"))]
    item_press: u32,
}

impl KeyboardTaps {
    fn buttons_for_frame(&mut self, shared: &RuntimeShared, text_entry_active: bool) -> u32 {
        let taps = shared.pending_tap_buttons.swap(0, Ordering::AcqRel);
        if text_entry_active {
            *self = Self::default();
            return 0;
        }

        #[cfg(any(test, target_os = "android"))]
        let taps = {
            // Strip touch metadata before storing the three-frame PSP input.
            self.chain_press = touch::chain::decode(taps);
            self.item_press = taps & touch::items::MASK;
            taps & 0xffff
        };

        // Some guest menus sample the controller less often than the worker runs a frame.
        // Keep a quick key tap down for three emulated frames, then release it.
        let buttons = taps | self.recent[0] | self.recent[1];
        self.recent = [taps, self.recent[0]];
        buttons | shared.ctrl_buttons.load(Ordering::Relaxed)
    }
}

struct RuntimeSession {
    #[cfg(target_os="android")]
    policy: mobile_policy::Policy,
    launch: Launch,
    shared: Arc<RuntimeShared>,
    worker: Option<JoinHandle<()>>,
    presentation: frame_interpolation::FrameInterpolation,
    #[cfg(not(target_os = "android"))]
    gilrs: Option<Gilrs>,
    last_presented_seq: u64,
    overlay: performance::Overlay,
    wheel: item_wheel::Wheel,
    quest: Option<Arc<quest_hud::Panel>>,
    combat: Option<psp_hle::weapon::Combat>,
    window_mode_applied: Option<WindowMode>,
    window_aspect_applied: Option<AspectRatio>,
    window_resolution_applied: Option<Option<[u32; 2]>>,
    text_request_id: Option<u64>,
    text_values: Vec<String>,
    #[cfg(target_os = "android")]
    touch: touch::Overlay,
}

#[derive(Default)]
struct RenderResolution {
    requested: u32,
    active: u32,
    slow_frames: u8,
    fast_frames: u8,
    frames_without_3d: u8,
    budget: Duration,
    average_work: Duration,
}

impl RenderResolution {
    fn scale(&mut self, requested: u32) -> u32 {
        if requested != self.requested {
            *self = Self {
                requested,
                active: requested,
                ..Self::default()
            };
        }
        self.active
    }

    fn observe(&mut self, work: Duration, budget: Duration, draws_3d: bool) {
        if budget > self.budget && !self.budget.is_zero() {
            // A lower FPS setting gives the next resolution more room.
            self.active = (self.active + 1).min(self.requested);
        }
        if budget != self.budget || self.average_work.is_zero() {
            self.budget = budget;
            self.average_work = work;
            self.slow_frames = 0;
            self.fast_frames = 0;
        } else {
            // The guest can alternate a full render with a CPU-only VBlank.
            self.average_work = (self.average_work * 7 + work) / 8;
        }
        if draws_3d {
            self.frames_without_3d = 0;
        } else {
            self.frames_without_3d = self.frames_without_3d.saturating_add(1);
            // The guest may spread its 3D display lists over several worker
            // iterations. Ignore the short gaps between those draws.
            if self.frames_without_3d < 30 {
                return;
            }
        }
        if draws_3d && self.average_work > budget && self.active > 1 {
            self.fast_frames = 0;
            self.slow_frames += 1;
            if self.slow_frames >= 6 {
                self.active = self.active.div_ceil(2);
                self.slow_frames = 0;
                self.average_work = Duration::ZERO;
            }
            return;
        }
        self.slow_frames = self.slow_frames.saturating_sub(1);
        if self.active >= self.requested {
            return;
        }
        let next = self.active + 1;
        let cheap_enough = !draws_3d
            || self.average_work * (next * next) < budget * (self.active * self.active) * 3 / 4;
        self.fast_frames = if cheap_enough {
            self.fast_frames + 1
        } else {
            0
        };
        if self.fast_frames >= 120 {
            self.active = if draws_3d { next } else { self.requested };
            self.fast_frames = 0;
        }
    }
}

impl Drop for RuntimeSession {
    fn drop(&mut self) {
        #[cfg(target_os="android")]
        platform::REQUEST_HZ.store(0, Ordering::Relaxed);
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(target_os = "windows")]
mod win_timer {
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn timeBeginPeriod(uPeriod: u32) -> u32;
        fn timeEndPeriod(uPeriod: u32) -> u32;
    }

    pub struct TimerPeriodGuard(bool);

    impl TimerPeriodGuard {
        pub fn enable_1ms() -> Self {
            // SAFETY: timeBeginPeriod(1) is balanced by timeEndPeriod(1) on Drop.
            let ok = unsafe { timeBeginPeriod(1) == 0 };
            Self(ok)
        }
    }

    impl Drop for TimerPeriodGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    timeEndPeriod(1);
                }
            }
        }
    }
}

fn sleep_until_precise(deadline: Instant) {
    // The Windows worker requests a 1 ms timer period. Leave one period
    // for the final spin without spending two periods busy on each VBlank.
    // Avoid spending up to 2 ms of every mobile VBlank spinning.
    let spin_margin = if cfg!(target_os = "android") {
        Duration::from_micros(200)
    } else {
        Duration::from_millis(if cfg!(windows) { 1 } else { 2 })
    };
    let now = Instant::now();
    if let Some(remaining) = deadline.checked_duration_since(now) {
        if remaining > spin_margin {
            std::thread::sleep(remaining - spin_margin);
        }
        while Instant::now() < deadline {
            std::hint::spin_loop();
        }
    }
}

const GUEST_VBLANK: Duration = Duration::from_micros(16_667);
const DEMO_SPLASH_FLAG_ADDR: u32 = 0x09F4_FB7C;
const GUEST_TASK_NAME_ADDR: u32 = 0x0A05_E620;
const FAST_BOOT_MAX_FRAMES: u16 = 1800;
const FAST_BOOT_MENU_FADE_FRAMES: u8 = 28;
const PSP_START_BUTTON: u32 = 0x0008;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FastBootStep {
    SkippingSplash { saw_splash_flag: bool },
    SettlingMenu { remaining: u8 },
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FastBoot {
    step: FastBootStep,
    frames: u16,
}

impl FastBoot {
    fn new(enabled: bool) -> Self {
        Self {
            step: if enabled {
                FastBootStep::SkippingSplash {
                    saw_splash_flag: false,
                }
            } else {
                FastBootStep::Done
            },
            frames: 0,
        }
    }

    fn is_active(&self) -> bool {
        self.step != FastBootStep::Done
    }

    /// Advances fast-boot by one guest frame before emulation runs.
    /// Returns `(skip_render, suppress_publish, injected_buttons, just_finished)`.
    fn begin_frame(
        &mut self,
        mem: &PspMemory,
        in_movie: bool,
        blocked: bool,
        manual_buttons: u32,
    ) -> (bool, bool, u32, bool) {
        if !self.is_active() {
            return (false, false, 0, false);
        }

        if blocked || self.frames >= FAST_BOOT_MAX_FRAMES {
            self.step = FastBootStep::Done;
            return (false, false, 0, true);
        }

        let in_demo = b"demo_task.ovl\0"
            .iter()
            .enumerate()
            .all(|(i, &byte)| mem.read_u8(GUEST_TASK_NAME_ADDR + i as u32) == byte);
        let splash_flag = mem.read_u32(DEMO_SPLASH_FLAG_ADDR);

        match &mut self.step {
            FastBootStep::SkippingSplash { saw_splash_flag } => {
                self.frames += 1;
                if in_demo && splash_flag != 0 {
                    *saw_splash_flag = true;
                }
                if *saw_splash_flag && !in_demo {
                    self.step = FastBootStep::Done;
                    return (false, false, 0, true);
                }
                if *saw_splash_flag && in_demo && splash_flag == 0 {
                    self.step = FastBootStep::SettlingMenu {
                        remaining: FAST_BOOT_MENU_FADE_FRAMES,
                    };
                    return self.step_settling_menu();
                }

                let inject_start = *saw_splash_flag
                    && in_demo
                    && splash_flag == 1
                    && !in_movie
                    && manual_buttons == 0
                    && self.frames > 60
                    && (self.frames % 16) < 4;
                (
                    true,
                    true,
                    if inject_start { PSP_START_BUTTON } else { 0 },
                    false,
                )
            }
            FastBootStep::SettlingMenu { .. } => {
                self.frames += 1;
                if !in_demo {
                    self.step = FastBootStep::Done;
                    return (false, false, 0, true);
                }
                self.step_settling_menu()
            }
            FastBootStep::Done => (false, false, 0, false),
        }
    }

    fn step_settling_menu(&mut self) -> (bool, bool, u32, bool) {
        if let FastBootStep::SettlingMenu { remaining } = &mut self.step {
            if *remaining > 0 {
                *remaining -= 1;
                // Render the final two frames so both PSP double buffers draw
                // the settled Game Menu before the first frame is published.
                return (*remaining > 1, true, 0, false);
            }
            self.step = FastBootStep::Done;
            return (false, false, 0, true);
        }
        (false, false, 0, false)
    }
}

#[derive(Default)]
struct WorkerPacing {
    deferred: u8,
    published_3d: bool,
    lead: Duration,
}

impl WorkerPacing {
    // A transition can clear the display one guest frame before the loading
    // artwork arrives. Preserve the clock if ordinary gameplay resumes.
    fn defer_clear(&mut self, hidden_clear: bool) -> bool {
        if hidden_clear && self.deferred < 2 {
            self.published_3d = false;
            self.lead = Duration::ZERO;
            self.deferred += 1;
            true
        } else {
            self.deferred = 0;
            false
        }
    }

    // A 30 Hz frame normally alternates with one idle 60 Hz VBlank. Borrow
    // up to 3 ms from that idle wait without advancing the guest clock.
    fn wake_at(&mut self, now: Instant, deadline: Instant, idle: bool, rendered: bool) -> Instant {
        self.lead = if self.published_3d && idle {
            Duration::from_millis(3).min(deadline.saturating_duration_since(now))
        } else {
            Duration::ZERO
        };
        self.published_3d = rendered;
        deadline - self.lead
    }

    fn publish_at(&self, ready: Instant, last: Instant, clock: Instant) -> Instant {
        // Return only the borrowed time. Never wait past the next VBlank.
        (last + GUEST_VBLANK * 2)
            .min(ready + self.lead)
            .min(clock + GUEST_VBLANK)
    }

    fn resume_deadline(&self, hidden_clear: bool, loading: bool, clock: Instant) -> Option<Instant> {
        (self.deferred != 0 && !hidden_clear && !loading).then_some(clock)
    }
}

fn spawn_emulation_worker(
    mut cpu: CpuState,
    mut mem: PspMemory,
    shared: Arc<RuntimeShared>,
    dev_save: Option<dev_play::DevSave>,
    launch: Launch,
) -> JoinHandle<()> {
    std::thread::Builder::new()
        .name("psp-hle-emu".into())
        .spawn(move || {
            #[cfg(target_os = "windows")]
            let _timer_guard = win_timer::TimerPeriodGuard::enable_1ms();
            cpu.ge.track_interaction = cpu.is_portable_3rd_hd();
            cpu.ge.touch_menu = cfg!(target_os = "android") && cpu.is_portable_3rd_hd();
            let mut challenge = None;
            // Start host audio only after the unrendered quest setup completes.
            if dev_save.is_some() {
                #[cfg(target_os = "android")]
                mem.set_scaled_tracking(false);
                let result = dev_play::prepare_with_progress(
                    &mut cpu, &mut mem, &shared.stop, launch,
                    |stage, frame| {
                        *shared.dev_status.lock().unwrap() = Some((stage, frame));
                        #[cfg(target_os = "android")]
                        while platform::paused() && !shared.stop.load(Ordering::Relaxed) {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                    },
                );
                let result = result.and_then(|()| {
                    if launch == Launch::GRank && !shared.stop.load(Ordering::Relaxed) {
                        challenge = Some(g_rank::Hunt::start(&mut mem)?);
                    }
                    Ok(())
                });
                *shared.dev_status.lock().unwrap() = result.err().map(|message| (message, 0));
                if result.is_err() || shared.stop.load(Ordering::Relaxed) {
                    shared.running.store(false, Ordering::Relaxed);
                    return;
                }
                shared.pending_tap_buttons.store(0, Ordering::Relaxed);
            }
            #[cfg(target_os = "android")]
            let mut audio_output =
                psp_hle::audio::AudioOutput::start(Arc::clone(&cpu.audio_mixer));
            #[cfg(not(target_os = "android"))]
            let _audio_output =
                psp_hle::audio::AudioOutput::start(Arc::clone(&cpu.audio_mixer));
            #[cfg(target_os = "android")]
            let mut last_audio_check = Instant::now();
            let mut scratch_pixels: Vec<egui::Color32> = Vec::new();
            let mut previous_movie_picture = Vec::new();
            let mut last_vblank_at = Instant::now();
            let mut pacing = WorkerPacing::default();
            let mut last_publish_at = Instant::now();
            let mut last_list_count = u64::MAX;
            let mut last_fb_state: Option<(u32, u32, u32, usize)> = None;
            let mut last_vulkan_revision = None;
            let mut last_display_flip = 0;
            let mut last_fb_gens: Vec<u64> = Vec::new();
            let mut menu_fast_forward_frames = 0u8;
            let mut prev_menu_action_buttons = 0u32;
            let mut on_title_menu = false;
            #[cfg(not(target_os = "android"))]
            let mut last_camera_poll = Instant::now();
            let mut quest_tracker = quest_hud::Tracker::default();
            let mut targets = targeting::Tracker::default();
            let mut menu_render_cooldown = 0u8;
            let mut save_render_cooldown = 0u8;
            let mut loading_screen = false;
            let mut rendered_title_menu_row = 0;
            let mut keyboard_taps = KeyboardTaps::default();
            #[cfg(target_os = "android")]
            let mut chain = touch::chain::Chain::default();
            #[cfg(target_os = "android")]
            cpu.ge.center_item_hud(true);
            #[cfg(target_os = "android")]
            let mut item_input = touch::items::Input::default();
            let mut resolution = RenderResolution::default();
            let mut fast_boot = FastBoot::new(dev_save.is_none() && cpu.is_portable_3rd_hd());
            let perf_hint = android_perf::PerfHintSession::start_worker();

            #[cfg(target_os = "android")]
            let mut last_task = [0u8; 16];
            let mut select_down = false;
            let mut consume_select = false;
            let mut gather = quest_actions::Gather::default();
            let mut last_lobby_cues = psp_hle::mouse_menu::LobbyCues::default();
            let mut scenes = scene::Detector::default();
            let mut skip_pulse = scene::SkipPulse::default();
            #[cfg(not(target_os = "android"))]
            let mut skip_input = scene::SkipInput::default();
            while !shared.stop.load(Ordering::Relaxed) && cpu.running {
                let tick_started = Instant::now();
                #[cfg(target_os = "android")]
                {
                    if platform::paused() {
                        cpu.audio_mixer.set_muted(true);
                        shared.guard_tap.clear();
                        chain = Default::default();
                        keyboard_taps = Default::default();
                        shared.ctrl_buttons.store(0, Ordering::Relaxed);
                        shared.pending_tap_buttons.store(0, Ordering::Relaxed);
                        shared.ctrl_lx.store(128, Ordering::Relaxed);
                        shared.ctrl_ly.store(128, Ordering::Relaxed);
                        cpu.mouse_camera.update(None);
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    }
                    {
                        let task: [u8; 16] = std::array::from_fn(|i| mem.read_u8(GUEST_TASK_NAME_ADDR + i as u32));
                        if task != last_task {
                            last_task = task;
                            let name = task.split(|b| *b == 0).next().unwrap_or_default();
                            if name.ends_with(b".ovl") {
                                eprintln!("Guest task {}", String::from_utf8_lossy(name));
                            }
                        }
                    }
                }
                if let Some(prompts) = shared
                    .keyboard_prompts
                    .lock()
                    .ok()
                    .and_then(|mut slot| slot.take())
                {
                    cpu.ge.set_keyboard_prompts(prompts);
                    menu_render_cooldown = 0;
                }
                let controls_enabled = matches!(shared.visibility.get(), scene::Scene::Controls | scene::Scene::ItemBox);
                let mut buttons = keyboard_taps.buttons_for_frame(
                    &shared, (cfg!(target_os = "android") && !controls_enabled) || cpu.osk.request.is_some(),
                );
                #[cfg(not(target_os = "android"))]
                {
                    buttons = skip_input.filter(&shared.visibility, buttons);
                }
                let interactive = controls_enabled && cpu.osk.request.is_none() && !cpu.is_playing_movie();
                let menu = interactive.then(|| psp_hle::mouse_menu::active(&mem)).flatten();
                let playing = interactive && menu.is_none() && psp_hle::mouse_camera::gameplay(&mem);
                #[cfg(target_os = "android")]
                if playing {
                    buttons |= shared.guard_tap.next();
                    buttons |= chain.advance(&mem, keyboard_taps.chain_press, buttons);
                    let drag = f32::from_bits(shared.item_drag.load(Ordering::Acquire));
                    let release_drag = if keyboard_taps.item_press != 0 {
                        f32::from_bits(shared.item_release_drag.swap(0, Ordering::AcqRel))
                    } else {
                        0.
                    };
                    buttons |= item_input.advance(&mut mem, keyboard_taps.item_press, buttons, drag, release_drag);
                } else {
                    item_input = Default::default();
                    chain = Default::default();
                    shared.guard_tap.clear();
                }
                #[cfg(target_os = "android")]
                cpu.ge.set_item_drag(item_input.offset);
                let (motion, attack) = {
                    let mut mouse = shared.mouse.lock().unwrap();
                    buttons |= mouse.navigation.advance(
                        menu, cpu.ge.menu_cues, buttons != 0, Some(&mut mem),
                    );
                    mouse.frame(playing)
                };
                #[cfg(not(target_os = "android"))]
                let motion = {
                    let now = Instant::now();
                    let velocity = *shared.stick_velocity.lock().unwrap();
                    let elapsed = (now - last_camera_poll).as_secs_f32();
                    last_camera_poll = now;
                    controller::camera(motion, velocity, playing, elapsed)
                };
                let hunting = playing && cpu.is_portable_3rd_hd();
                {
                    let mut hud = shared.targets.lock().unwrap();
                    targets.frame(&mut hud, &mem, &mut cpu.mouse_camera, hunting, &mut buttons, motion);
                    cpu.ge.map_top = if hud.enabled && hunting { hud.map_top } else { 0. };
                }
                buttons |= attack;
                if let Some((id, response)) =
                    shared.text_response.lock().ok().and_then(|mut r| r.take())
                {
                    cpu.osk.complete(&mut mem, id, response);
                }
                let in_movie = cpu.is_playing_movie();
                if in_movie && shared.visibility.skipping(scene::Scene::Movie) {
                    cpu.mpeg.request_skip();
                }
                buttons |= skip_pulse.buttons(&shared.visibility);
                let (
                    fast_boot_skip_render,
                    fast_boot_suppress_publish,
                    fast_boot_buttons,
                    fast_boot_finished,
                ) = fast_boot.begin_frame(
                    &mem,
                    in_movie,
                    cpu.osk.request.is_some(),
                    buttons,
                );
                if fast_boot_finished {
                    cpu.disarm_opening_movie_skip();
                }
                cpu.ctrl_lx = if controls_enabled { shared.ctrl_lx.load(Ordering::Relaxed) } else { 128 };
                cpu.ctrl_ly = if controls_enabled { shared.ctrl_ly.load(Ordering::Relaxed) } else { 128 };
                if launch == Launch::Normal && !shared.adhoc && cpu.is_portable_3rd_hd() {
                    shared.guild.lock().unwrap().frame(&mut mem);
                    if hunting { cheats::one_hit(&mut mem); }
                }
                let select = buttons & 1 != 0;
                if !select { consume_select = false; }
                if !shared.native_skip && select && !select_down && shared.return_prompt.visible() {
                    shared.return_prompt.request();
                    consume_select = true;
                }
                select_down = select;
                if consume_select { buttons &= !1; }
                // The launcher has no synchronized ad-hoc ready messages.
                // Never shorten a timer when networking is enabled.
                let solo = !shared.adhoc && hunting && shared.visibility.get() == scene::Scene::Controls;
                if shared.native_skip {
                    shared.return_prompt.forward_touch(&mut mem, solo);
                } else {
                    shared.return_prompt.update(&mut mem, solo);
                }
                let gathering = playing && buttons == 0x2000
                    && cpu.ctrl_lx.abs_diff(128) <= 24 && cpu.ctrl_ly.abs_diff(128) <= 24
                    && mem.read_u32(GUEST_TASK_NAME_ADDR) == u32::from_le_bytes(*b"game")
                    && psp_hle::weapon::hunter(&mem).is_some_and(|a| mem.read_u32(a + 0x27c) & 8 == 0);
                buttons = gather.filter(buttons, gathering, last_lobby_cues.quest_interact);
                cpu.ctrl_buttons = buttons | fast_boot_buttons;

                let action_bits = buttons & 0x0000_6008; // PSP_CIRCLE | PSP_CROSS | PSP_START
                let rising_action = action_bits & !prev_menu_action_buttons;
                prev_menu_action_buttons = action_bits;
                let interpolation_enabled = shared.capture_geometry.load(Ordering::Relaxed);
                if rising_action != 0 && on_title_menu && !interpolation_enabled {
                    menu_fast_forward_frames = 15;
                    on_title_menu = false;
                }

                cpu.ge.capture_geometry(
                    interpolation_enabled
                        && !in_movie
                        && cpu.osk.request.is_none()
                        && !fast_boot.is_active(),
                );
                let selected_interval_us = shared.frame_interval_us.load(Ordering::Relaxed);
                let requested_scale = shared.resolution_scale.load(Ordering::Relaxed).clamp(1, 8);
                cpu.ge
                    .set_item_hud_percent(shared.item_hud_percent.load(Ordering::Relaxed));
                cpu.ge
                    .set_status_hud_percent(shared.status_hud_percent.load(Ordering::Relaxed));
                cpu.ge
                    .set_buff_hud_percent(shared.buff_hud_percent.load(Ordering::Relaxed));
                cpu.ge
                    .set_map_hud_percent(shared.map_hud_percent.load(Ordering::Relaxed));
                cpu.ge
                    .set_select_box_hud_percent(shared.select_box_hud_percent.load(Ordering::Relaxed));
                let adaptive_resolution = shared.adaptive_resolution.load(Ordering::Relaxed);
                let scene_scale = if adaptive_resolution {
                    resolution.scale(requested_scale)
                } else {
                    resolution = RenderResolution::default();
                    requested_scale
                };
                let scale = if in_movie {
                    // The viewport already scales the movie on the GPU.
                    1
                } else {
                    scene_scale
                };
                let buffer_native = !in_movie
                    && scene_scale == 1
                    && (requested_scale > 1 || cpu.ge.vulkan_enabled());
                mem.set_scaled_tracking(scale > 1 || buffer_native);
                cpu.ge.set_render_resolution(scale, buffer_native);
                let skip_static_menu = on_title_menu
                    && !interpolation_enabled
                    && buttons == 0
                    && menu_render_cooldown > 0
                    && mem.read_u32(TITLE_MENU_ROW_ADDR) == rendered_title_menu_row;
                let speed_up_save = !in_movie && buttons == 0 && cpu.can_speed_up_character_save();
                let skip_save_frame = speed_up_save && save_render_cooldown > 0;
                cpu.ge.skip_render = fast_boot_skip_render
                    || (in_movie && cpu.mpeg.skip_requested())
                    || (!in_movie
                        && (menu_fast_forward_frames > 0 || skip_static_menu || skip_save_frame));
                save_render_cooldown = if skip_save_frame {
                    save_render_cooldown - 1
                } else if speed_up_save {
                    // Periodically resume rendering while GE scans the progress screen.
                    29
                } else {
                    0
                };

                #[cfg(target_os = "android")]
                if last_audio_check.elapsed() >= Duration::from_millis(500) {
                    last_audio_check = Instant::now();
                    psp_hle::audio::AudioOutput::ensure_running(
                        &mut audio_output,
                        &cpu.audio_mixer,
                    );
                }
                cpu.audio_mixer.set_volumes(
                    f32::from_bits(shared.master_volume_bits.load(Ordering::Relaxed)),
                    f32::from_bits(shared.bgm_volume_bits.load(Ordering::Relaxed)),
                    f32::from_bits(shared.sfx_volume_bits.load(Ordering::Relaxed)),
                );
                let interval_us = shared.frame_interval_us.load(Ordering::Relaxed);
                cpu.audio_mixer.set_muted(
                    fast_boot.is_active() || skip_save_frame || interval_us == 0,
                );
                let pixels_before = cpu.ge.pixels_written;
                let draws_before = cpu.ge.non_through_prim_count;
                let lists_before = cpu.ge.list_count;
                let work_started = Instant::now();
                psp_hle::interp::run_frame(&mut cpu, &mut mem, 1_500_000);
                if let Some(hunt) = &mut challenge {
                    if let Some(outcome) = hunt.outcome(&mut mem) {
                        *shared.dev_status.lock().unwrap() = Some((outcome, 0));
                        break;
                    }
                }
                if skip_save_frame {
                    for _ in 0..15 {
                        if save_render_cooldown == 0
                            || shared.stop.load(Ordering::Relaxed)
                            || !cpu.running
                            || cpu.is_playing_movie()
                            || !cpu.can_speed_up_character_save()
                            || shared.ctrl_buttons.load(Ordering::Relaxed) != 0
                            || shared.pending_tap_buttons.load(Ordering::Acquire) != 0
                            || cpu.osk.request.is_some()
                        {
                            break;
                        }
                        cpu.ge.skip_render = true;
                        psp_hle::interp::run_frame(&mut cpu, &mut mem, 1_500_000);
                        cpu.hle_logs.clear();
                        save_render_cooldown -= 1;
                    }
                }
                if let Ok(mut request) = shared.text_request.lock() {
                    *request = cpu.osk.request.clone();
                }
                cpu.hle_logs.clear();

                {
                    let lists = cpu.ge.list_count != lists_before;
                    let draws = cpu.ge.non_through_prim_count != draws_before;
                    let next = scenes.update(&mut cpu, &mem, fast_boot.is_active(), lists, draws);
                    if next != shared.visibility.get() {
                        keyboard_taps = Default::default();
                        shared.pending_tap_buttons.store(0, Ordering::Relaxed);
                        shared.ctrl_buttons.store(0, Ordering::Relaxed);
                        shared.ctrl_lx.store(128, Ordering::Relaxed);
                        shared.ctrl_ly.store(128, Ordering::Relaxed);
                        #[cfg(target_os = "android")]
                        {
                            shared.guard_tap.clear();
                            chain = Default::default();
                            shared.mouse.lock().unwrap().swipe(egui::Vec2::ZERO, false);
                        }
                        shared.visibility.publish(next);
                    }
                }

                menu_render_cooldown = menu_render_cooldown.saturating_sub(1);

                if menu_fast_forward_frames > 0 {
                    menu_fast_forward_frames -= 1;
                }

                let list_changed = cpu.ge.list_count != last_list_count;
                let stride = cpu.display_buf_width.max(480);
                let fb = cpu.display_fb_addr;
                let fmt = cpu.display_pixel_format;
                let scale_usize = cpu.ge.resolution_scale() as usize;
                let fb_state = (fb, stride, fmt, scale_usize);
                let mut fb_dirty = last_fb_state != Some(fb_state);
                if !fb_dirty && mem.tracks_guest_writes() {
                    let bpp = if fmt == 3 { 4u32 } else { 2u32 };
                    let start = fb & 0x1fff_ffff;
                    let page_start = start & !4095;
                    let end = start.saturating_add(
                        stride
                            .saturating_mul(272)
                            .saturating_mul(bpp)
                            .saturating_sub(1),
                    );
                    let page_end = end & !4095;
                    let page_count = ((page_end.saturating_sub(page_start)) / 4096) as usize + 1;
                    if last_fb_gens.len() != page_count {
                        fb_dirty = true;
                    } else {
                        for (i, &prev) in last_fb_gens.iter().enumerate() {
                            if mem.page_generation(page_start.wrapping_add((i as u32) * 4096))
                                != prev
                            {
                                fb_dirty = true;
                                break;
                            }
                        }
                    }
                }
                let content_changed = last_list_count == u64::MAX
                    || list_changed
                    || fb_dirty
                    || (!mem.tracks_guest_writes() && cpu.vblank_wait);
                let in_movie_now = cpu.is_playing_movie();
                let draws_3d = cpu.ge.non_through_prim_count != draws_before;
                let memory_stick_screen = cpu.is_memory_stick_screen();
                let direct = shared.direct_vulkan && !in_movie && !in_movie_now;
                let (frame_status, loading_hint) = if direct {
                    cpu.ge.inspect_frame(fb, stride, fmt)
                } else {
                    (VulkanFrameStatus::Unavailable, false)
                };
                if !interpolation_enabled
                    || in_movie
                    || in_movie_now
                    || memory_stick_screen
                    || cpu.osk.request.is_some()
                    || draws_3d
                {
                    loading_screen = false;
                } else if cpu.ge.list_count != lists_before {
                    loading_screen = if direct { loading_hint } else { cpu.ge.has_loading_frame(fb, stride, fmt) };
                }
                if memory_stick_screen {
                    // Keep Memory Stick dialogs visible without interpolating them.
                    cpu.ge.take_geometry_frame(fb, stride, fmt);
                }
                let skipping_movie = in_movie_now && cpu.mpeg.skip_requested();
                if !in_movie_now {
                    previous_movie_picture.clear();
                }
                let paced = interpolation_enabled
                    && Duration::from_micros(selected_interval_us) == GUEST_VBLANK
                    && !memory_stick_screen
                    && cpu.osk.request.is_none()
                    && !on_title_menu
                    && !cpu.ge.skip_render
                    && !fast_boot.is_active();
                let gameplay = paced
                    && matches!(frame_status, VulkanFrameStatus::Ready(_))
                    && !loading_screen;
                let hidden_clear = paced
                    && frame_status == VulkanFrameStatus::Clearing
                    && last_vulkan_revision.is_some()
                    && list_changed
                    && !draws_3d
                    && last_publish_at.elapsed() < Duration::from_millis(50);
                let ready = Instant::now();
                if gameplay && cpu.vblank_wait && draws_3d && !pacing.lead.is_zero() {
                    sleep_until_precise(pacing.publish_at(ready, last_publish_at, last_vblank_at));
                } else if let Some(deadline) =
                    pacing.resume_deadline(hidden_clear, loading_screen, last_vblank_at)
                {
                    sleep_until_precise(deadline);
                }
                let now = Instant::now();
                let publish_due = if fast_boot_suppress_publish {
                    false
                } else if in_movie_now {
                    cpu.vblank_wait && !skipping_movie
                } else {
                    menu_fast_forward_frames == 0
                        && !skip_static_menu
                        && !skip_save_frame
                        && (!direct
                            || cpu.vblank_wait
                            || cpu.display_flip_count != last_display_flip)
                        && (last_list_count == u64::MAX
                            || (frame_changed(
                                frame_status,
                                last_vulkan_revision,
                                content_changed,
                                fb_dirty,
                                list_changed,
                                now.duration_since(last_publish_at),
                            ) && now.duration_since(last_publish_at)
                                >= Duration::from_micros(selected_interval_us.min(8_000))))
                };
                if publish_due {
                    let size = [480 * scale_usize, 272 * scale_usize];
                    let total = size[0] * size[1];
                    let (vulkan, recorded) = if direct && matches!(frame_status, VulkanFrameStatus::Ready(_)) {
                        cpu.ge.present_snapshot(&mem, fb, stride, fmt, interpolation_enabled)
                    } else {
                        (None, None)
                    };
                    if vulkan.is_some() {
                        scratch_pixels.clear();
                    } else if let Some(surface) = cpu.ge.scaled_framebuffer(&mem, fb, stride, fmt) {
                        scratch_pixels.clear();
                        scratch_pixels
                            .reserve(surface.len().saturating_sub(scratch_pixels.capacity()));
                        scratch_pixels.extend(surface.iter().map(|&word| {
                            egui::Color32::from_rgb(
                                word as u8,
                                (word >> 8) as u8,
                                (word >> 16) as u8,
                            )
                        }));
                    } else {
                        scratch_pixels.resize(total, egui::Color32::BLACK);
                        for y in 0..272 {
                            let row_off = y as usize * 480;
                            for x in 0..480 {
                                let word =
                                    psp_hle::ge::decode_fb_pixel(&mem, fb, stride, fmt, x, y);
                                scratch_pixels[row_off + x as usize] = egui::Color32::from_rgb(
                                    word as u8,
                                    (word >> 8) as u8,
                                    (word >> 16) as u8,
                                );
                            }
                        }
                    }
                    if in_movie_now {
                        blend_movie_picture(&mut previous_movie_picture, &mut scratch_pixels);
                    }
                    last_vulkan_revision = match (vulkan.is_some(), frame_status) {
                        (true, VulkanFrameStatus::Ready(revision)) => Some(revision),
                        _ => None,
                    };
                    if mem.tracks_guest_writes() {
                        let bpp = if fmt == 3 { 4u32 } else { 2u32 };
                        let start = fb & 0x1fff_ffff;
                        let page_start = start & !4095;
                        let end = start.saturating_add(
                            stride
                                .saturating_mul(272)
                                .saturating_mul(bpp)
                                .saturating_sub(1),
                        );
                        let page_end = end & !4095;
                        let page_count =
                            ((page_end.saturating_sub(page_start)) / 4096) as usize + 1;
                        last_fb_gens.clear();
                        for i in 0..page_count {
                            last_fb_gens.push(
                                mem.page_generation(page_start.wrapping_add((i as u32) * 4096)),
                            );
                        }
                    }
                    last_fb_state = Some(fb_state);
                    on_title_menu = vulkan.is_none()
                        && detect_title_menu(&scratch_pixels, size[0], scale_usize);
                    if on_title_menu && cpu.ge.pixels_written != pixels_before {
                        rendered_title_menu_row = mem.read_u32(TITLE_MENU_ROW_ADDR);
                        menu_render_cooldown = 15;
                    }
                    let show_hud = !in_movie && !in_movie_now && !loading_screen
                        && cpu.osk.request.is_none() && cpu.ge.quest_hud_visible();
                    let quest = if mem.read_u32(GUEST_TASK_NAME_ADDR) != u32::from_le_bytes(*b"game") {
                        quest_tracker = quest_hud::Tracker::default();
                        None
                    } else if show_hud {
                        quest_tracker.sample(&mem)
                    } else {
                        None
                    };
                    let previews = if show_hud { cpu.ge.item_previews(&mem) } else { Default::default() };
                    #[cfg(target_os = "android")]
                    let edge_previews = if show_hud { cpu.ge.item_edge_previews(&mem) } else { Default::default() };
                    let geometry = if vulkan.is_none() && interpolation_enabled {
                        cpu.ge.take_geometry_frame(fb, stride, fmt)
                    } else { recorded };
                    if cpu.ge.list_count != last_list_count {
                        last_lobby_cues = cpu.ge.take_lobby_cues();
                    }
                    if let Ok(mut guard) = shared.fb.lock() {
                        std::mem::swap(&mut guard.pixels, &mut scratch_pixels);
                        guard.quest = quest;
                        guard.previews = previews;
                        #[cfg(target_os = "android")]
                        {
                            guard.edge_previews = edge_previews;
                            guard.wheel_offset = item_input.offset;
                            guard.wheel_visible = show_hud && cpu.ge.item_hud_visible() && playing;
                            #[cfg(target_os = "android")]
                            let lobby = last_lobby_cues;
                            guard.quest_interact = playing && lobby.quest_interact;
                            guard.touch_menu = if in_movie || in_movie_now
                                || loading_screen || cpu.osk.request.is_some()
                            {
                                touch::MenuState::Closed
                            } else if std::array::from_fn::<u8, 15, _>(|i| {
                                mem.read_u8(GUEST_TASK_NAME_ADDR + i as u32)
                            }) == *b"lobby_task.ovl\0"
                                && playing
                            {
                                if lobby.hot_spring {
                                    guard.wheel_visible = false;
                                    touch::MenuState::HotSpring
                                } else if lobby.save_data {
                                    guard.wheel_visible = false;
                                    touch::MenuState::SaveData
                                } else {
                                    let stage = std::array::from_fn::<u8, 8, _>(|i| {
                                        mem.read_u8(0x0a05_5ea0 + i as u32)
                                    });
                                    let in_hall = stage == *b"P_v00a01";
                                    let has_destination =
                                        stage[..6] == *b"P_v00a" && stage != *b"P_v00a00";
                                    touch::MenuState::Village(touch::VillagePrompt {
                                        in_hall,
                                        has_destination,
                                        at_door: lobby.lobby_door,
                                        change: lobby.spring_action
                                            == Some(psp_hle::mouse_menu::SpringAction::Change),
                                        soak: lobby.spring_action
                                            == Some(psp_hle::mouse_menu::SpringAction::Soak),
                                        square: lobby.lobby_square,
                                        circle: lobby.lobby_circle,
                                    })
                                }
                            } else if playing {
                                touch::MenuState::Closed
                            } else if menu == Some(psp_hle::mouse_menu::Menu::Start) {
                                if cpu.ge.menu_cues.beacon {
                                    touch::MenuState::Beacon
                                } else {
                                    touch::MenuState::Options
                                }
                            } else {
                                touch::MenuState::Navigation
                            };
                        }
                        #[cfg(target_os = "android")]
                        if let Some(icon) = &cpu.ge.weapon_icon {
                            if !guard.weapon_icon.as_ref().is_some_and(|old| Arc::ptr_eq(old, icon)) {
                                guard.weapon_icon = Some(Arc::clone(icon));
                            }
                        }
                        // Touch actions must work even when a render pass omits the status bar.
                        let sample_weapon = if cfg!(target_os = "android") {
                            playing && !cpu.ge.menu_cues.hot_spring && !in_movie_now && cpu.osk.request.is_none()
                        } else {
                            show_hud
                        };
                        guard.combat = if sample_weapon {
                            let moving = cpu.ctrl_lx.abs_diff(128) > 24 || cpu.ctrl_ly.abs_diff(128) > 24;
                            psp_hle::weapon::sample(&mem, buttons, moving)
                        } else {
                            None
                        };
                        guard.vulkan = vulkan;
                        guard.size = size;
                        guard.captured = now;
                        guard.geometry = geometry;
                        guard.interpolate = !in_movie
                            && !in_movie_now
                            && !memory_stick_screen
                            && cpu.osk.request.is_none()
                            && (draws_3d || loading_screen || guard.geometry.is_some());
                        guard.seq = guard.seq.wrapping_add(1);
                        shared.frame_seq.store(guard.seq, Ordering::Release);
                    }
                    if let Ok(slot) = shared.repaint_ctx.lock() {
                        if let Some((ctx, vp_id)) = slot.as_ref() {
                            ctx.request_repaint_of(*vp_id);
                        }
                    }
                    last_list_count = cpu.ge.list_count;
                    last_display_flip = cpu.display_flip_count;
                    last_publish_at = now;
                }

                if let Some(profile) = &shared.profile {
                    let work = work_started.elapsed().saturating_sub(now.duration_since(ready));
                    let gpu = cpu.ge.profile_gpu_tick();
                    profile.lock().unwrap().tick(work, gpu, scale_usize, publish_due, last_vulkan_revision.is_some(), cpu.ge.vulkan_enabled());
                }
                if adaptive_resolution
                    && !in_movie
                    && !in_movie_now
                    && !cpu.ge.skip_render
                    && !fast_boot.is_active()
                {
                    let budget_us = if selected_interval_us == 0 {
                        16_667
                    } else {
                        selected_interval_us
                    };
                    resolution.observe(
                        work_started
                            .elapsed()
                            .saturating_sub(now.duration_since(ready)),
                        Duration::from_micros(budget_us),
                        draws_3d,
                    );
                }

                if cpu.vblank_wait {
                    if let Some(hint) = &perf_hint {
                        hint.report_work(tick_started.elapsed().as_nanos() as i64);
                    }
                    let interval_us = if in_movie_now {
                        16_667
                    } else if loading_screen {
                        // Advance the loader as soon as work completes. Frame publication
                        // remains paced separately.
                        0
                    } else if on_title_menu && menu_fast_forward_frames == 0 {
                        selected_interval_us.max(16_667)
                    } else {
                        selected_interval_us
                    };
                    if interval_us > 0
                        && !skipping_movie
                        && !fast_boot.is_active()
                        && (in_movie_now || (menu_fast_forward_frames == 0 && !speed_up_save))
                    {
                        let iv = Duration::from_micros(interval_us);
                        if pacing.defer_clear(hidden_clear && !publish_due) {
                            last_vblank_at += iv;
                            continue;
                        }
                        let idle = gameplay && !publish_due && !list_changed && !fb_dirty;
                        let rendered = gameplay && draws_3d && publish_due;
                        let wake = pacing.wake_at(Instant::now(), last_vblank_at + iv, idle, rendered);
                        sleep_until_precise(wake);
                        let now = Instant::now();
                        last_vblank_at = if now.duration_since(last_vblank_at) >= iv * 2 {
                            now
                        } else {
                            last_vblank_at + iv
                        };
                    } else {
                        pacing = WorkerPacing::default();
                        last_vblank_at = Instant::now();
                    }
                }
            }
            shared.running.store(false, Ordering::Relaxed);
        })
        .expect("spawn emulation worker thread")
}

fn frame_changed(
    status: VulkanFrameStatus,
    previous_revision: Option<u64>,
    content_changed: bool,
    fb_dirty: bool,
    list_changed: bool,
    age: Duration,
) -> bool {
    match status {
        VulkanFrameStatus::Ready(revision) => previous_revision != Some(revision) || fb_dirty,
        // A clear or a framebuffer switch can occur before the next drawing list arrives.
        VulkanFrameStatus::Clearing
            if previous_revision.is_some() && age < Duration::from_millis(50) =>
        {
            false
        }
        VulkanFrameStatus::Unavailable
            if previous_revision.is_some() && !list_changed && age < Duration::from_millis(50) =>
        {
            false
        }
        _ => content_changed,
    }
}

fn blend_movie_picture(previous: &mut Vec<egui::Color32>, picture: &mut [egui::Color32]) {
    if previous.len() != picture.len() {
        previous.clear();
        previous.extend_from_slice(picture);
        return;
    }
    if previous.as_slice() == picture {
        return;
    }
    // A new source picture gets one midpoint refresh, then its original colors.
    let midpoint = |a: u8, b: u8| ((u16::from(a) + u16::from(b) + 1) / 2) as u8;
    for (old, new) in previous.iter_mut().zip(picture) {
        let original = *new;
        *new = egui::Color32::from_rgb(
            midpoint(old.r(), original.r()),
            midpoint(old.g(), original.g()),
            midpoint(old.b(), original.b()),
        );
        *old = original;
    }
}

struct LauncherApp {
    config: LauncherConfig,
    wgpu_display: Option<egui_wgpu::RenderState>,
    resolved_bindings: ResolvedKeyBindings,
    weapon_keys: psp_hle::ge::KeyboardPrompts,
    tab: Tab,
    disc: Option<PspDiscSummary>,
    iso_entries: Vec<IsoEntry>,
    icon_tex: Option<egui::TextureHandle>,
    mods_list: Vec<ModEntry>,
    save_slots: Vec<SaveSlot>,
    rebinding_action: Option<String>,
    #[cfg(not(target_os = "android"))]
    controls_weapon: usize,
    #[cfg(not(target_os = "android"))]
    controls_drawn: bool,
    status_msg: Option<String>,
    error_msg: Option<String>,
    lab_filter: String,
    game_running_since: Option<Instant>,
    runtime: Option<RuntimeSession>,
    patch_dialog: Option<(PathBuf, bool)>,
    extract_rx: Option<Receiver<ExtractProgress>>,
    extract_progress: Option<(f32, String)>,
    dev_logs: Vec<String>,
}

impl LauncherApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        #[cfg(target_os = "android")]
        mobile::install_title_font(&cc.egui_ctx);
        let mut style = (*cc.egui_ctx.style()).clone();
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = egui::Color32::from_rgb(18, 20, 24);
        visuals.window_fill = egui::Color32::from_rgb(24, 27, 34);
        visuals.extreme_bg_color = egui::Color32::from_rgb(14, 16, 20);
        visuals.widgets.noninteractive.bg_fill = egui::Color32::from_rgb(26, 29, 36);
        visuals.widgets.noninteractive.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(44, 49, 60));
        visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(36, 40, 50);
        visuals.widgets.inactive.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(56, 62, 76));
        visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(48, 54, 68);
        visuals.widgets.active.bg_fill = egui::Color32::from_rgb(52, 110, 200);
        visuals.selection.bg_fill = egui::Color32::from_rgb(44, 96, 178);
        visuals.selection.stroke = egui::Stroke::new(1.0_f32, egui::Color32::WHITE);
        visuals.window_corner_radius = 10.0.into();
        visuals.widgets.inactive.corner_radius = 8.0.into();
        visuals.widgets.hovered.corner_radius = 8.0.into();
        visuals.widgets.active.corner_radius = 8.0.into();
        style.visuals = visuals;
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(14.0, 8.0);
        cc.egui_ctx.set_style(style);

        let config = LauncherConfig::load();
        #[cfg(target_os = "android")]
        let config = {
            let mut config = LauncherConfig { item_hud_percent: config.item_hud_percent.max(75), ..config };
            if !LauncherConfig::config_path().exists() { mobile_policy::apply_preset(&mut config); }
            config
        };
        let resolved_bindings = ResolvedKeyBindings::from_config(&config.controls);
        let mut app = Self {
            config,
            wgpu_display: cc.wgpu_render_state.clone(),
            weapon_keys: resolved_bindings.keyboard_prompts(),
            resolved_bindings,
            tab: Tab::Home,
            disc: None,
            iso_entries: Vec::new(),
            icon_tex: None,
            mods_list: mods::scan_mods(),
            save_slots: saves::scan_saves(),
            rebinding_action: None,
            #[cfg(not(target_os = "android"))]
            controls_weapon: psp_hle::weapon::Weapon::SwordShield.index(),
            #[cfg(not(target_os = "android"))]
            controls_drawn: true,
            status_msg: None,
            error_msg: None,
            lab_filter: String::new(),
            game_running_since: None,
            runtime: None,
            patch_dialog: None,
            extract_rx: None,
            extract_progress: None,
            dev_logs: vec!["[INFO] MHP3rd Unite Launcher initialized".to_string()],
        };

        if let Some(path) = app.config.iso_path.clone() {
            if path.exists() {
                app.log(
                    "INFO",
                    format!("Auto-loading saved disc path: {}", path.display()),
                );
                app.load_iso(&cc.egui_ctx, path);
            } else {
                app.log(
                    "WARN",
                    format!("Saved disc path not found: {}", path.display()),
                );
            }
        }
        app
    }

    fn log(&mut self, level: &str, msg: impl AsRef<str>) {
        self.dev_logs.push(format!("[{level}] {}", msg.as_ref()));
    }

    fn pick_iso(&mut self, ctx: &egui::Context) {
        #[cfg(target_os = "android")]
        platform::request(platform::DISC, ctx);
        #[cfg(not(target_os = "android"))]
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("PSP Disc Image", &["iso", "ISO", "cso", "CSO"])
            .set_title("Select Monster Hunter Portable 3rd ISO / CSO")
            .pick_file()
        {
            self.load_iso(ctx, path);
            self.tab = Tab::Home;
        }
    }

    fn load_iso(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.error_msg = None;
        self.status_msg = None;
        self.icon_tex = None;
        self.iso_entries.clear();

        let path_disp = path.display().to_string();
        self.log("INFO", format!("Opening disc image: {path_disp}"));

        match inspect_psp_iso(&path) {
            Ok(summary) => {
                if let Some(ref icon_bytes) = summary.icon0_png {
                    self.icon_tex = decode_png_texture(ctx, "icon0", icon_bytes);
                }
                if let Ok(entries) = list_iso_entries(&path) {
                    self.iso_entries = entries;
                }

                let eboot_desc = match summary.eboot.as_ref().map(|e| &e.format) {
                    Some(EbootFormat::EncryptedPsp) => "~PSP encrypted".to_string(),
                    Some(EbootFormat::DecryptedElf { e_entry, .. }) => {
                        format!("Decrypted ELF (entry=0x{e_entry:08X})")
                    }
                    _ => "Missing/Unknown".to_string(),
                };
                self.log(
                    "INFO",
                    format!(
                        "Parsed {} [{}] (Ver {}, FW {}, EBOOT: {}, PRXs: {}, Files: {})",
                        summary.title,
                        summary.disc_id,
                        summary.disc_version,
                        summary.system_ver,
                        eboot_desc,
                        summary.prx_files.len(),
                        summary.total_files
                    ),
                );

                self.config.iso_path = Some(path);
                let _ = self.config.save();
                self.status_msg = Some(format!("Loaded {} ({})", summary.title, summary.disc_id));
                self.disc = Some(summary);
            }
            Err(err) => {
                self.disc = None;
                self.log("ERROR", format!("Failed to load {path_disp}: {err}"));
                self.error_msg = Some(format!("Failed to load disc image: {err}"));
            }
        }
    }

    fn patch_button(&mut self, ui: &mut egui::Ui, width: f32) {
        let Some(disc) = &self.disc else { return };
        let undo = disc.eboot.as_ref().is_some_and(|e| e.size_bytes == iso_patch::ELF_LEN
            && matches!(e.format, EbootFormat::DecryptedElf { .. }));
        let available = !disc.is_cso && disc.disc_id == "NPJB40001"
            && self.runtime.is_none() && self.extract_rx.is_none();
        let button = egui::Button::new(if undo { "Unpatch ISO" } else { "Patch ISO" })
            .min_size(egui::vec2(width, 34.));
        if ui.add_enabled(available, button)
            .on_disabled_hover_text("Requires an idle launcher and an NPJB40001 HD ISO.")
            .on_hover_text(if undo {
                "Remove the Unite patch and restore the original ISO in place."
            } else {
                "Add Skip Quest and G-Rank to the selected ISO in place. No second ISO is created."
            })
            .clicked()
        {
            self.patch_dialog = self.config.iso_path.clone().map(|path| (path, undo));
        }
    }

    fn show_patch_dialog(&mut self, ctx: &egui::Context) {
        let Some((path, undo)) = self.patch_dialog.clone() else { return };
        if self.config.iso_path.as_ref() != Some(&path) || self.runtime.is_some() {
            self.patch_dialog = None;
            return;
        }
        let mut confirm = false;
        let response = egui::Modal::new(egui::Id::new("iso_patch")).show(ctx, |ui| {
            ui.set_max_width(420.);
            ui.heading(if undo { "Unpatch ISO?" } else { "Patch ISO in place?" });
            ui.label(path.display().to_string());
            ui.separator();
            ui.label(if undo {
                "Restore the original executable and remove the G-Rank and Skip Quest patch."
            } else {
                "Add Suzu's 22 G-Rank hunts and the Skip Quest tab. This modifies the selected file directly. No second ISO will be created."
            });
            ui.label("Keep the game and other emulators closed while writing.");
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() { self.patch_dialog = None; }
                confirm = ui.button(if undo { "Unpatch ISO" } else { "Patch ISO" }).clicked();
            });
        });
        if response.should_close() { self.patch_dialog = None; }
        if confirm {
            self.patch_dialog = None;
            match iso_patch::apply(&path, undo) {
                Ok(()) => {
                    self.load_iso(ctx, path);
                    if self.error_msg.is_none() {
                        self.status_msg = Some(if undo { "ISO unpatched. Original executable and file size restored." } else {
                            "G-Rank and Skip Quest installed. Ready to play."
                        }.into());
                    }
                }
                Err(e) => self.error_msg = Some(format!("ISO update failed: {e}")),
            }
        }
    }

    fn extract_files(&mut self, include_data_bin: bool) {
        if self.extract_rx.is_some() {
            return;
        }
        let Some(iso_path) = self.config.iso_path.clone() else {
            return;
        };
        let Some(disc) = self.disc.as_ref() else {
            return;
        };

        let out_dir = PathBuf::from("extracted").join(&disc.disc_id);
        let mut targets = vec![
            "PSP_GAME/PARAM.SFO".to_string(),
            "PSP_GAME/SYSDIR/EBOOT.BIN".to_string(),
        ];
        if disc.has_boot_bin {
            targets.push("PSP_GAME/SYSDIR/BOOT.BIN".to_string());
        }
        targets.extend(disc.prx_files.clone());
        if include_data_bin && disc.data_bin_size.is_some() {
            targets.push("PSP_GAME/USRDIR/DATA.BIN".to_string());
        }

        let (tx, rx) = mpsc::channel();
        self.extract_rx = Some(rx);
        self.extract_progress = Some((0.0, "Starting extraction...".into()));
        self.error_msg = None;
        self.log(
            "INFO",
            format!(
                "Starting background extraction ({} targets)...",
                targets.len()
            ),
        );

        std::thread::spawn(move || {
            let mut reader = match IsoReader::open(&iso_path) {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(ExtractProgress::Error(format!(
                        "Failed to open disc image: {e}"
                    )));
                    return;
                }
            };

            let total = targets.len().max(1);
            let mut count = 0usize;
            for (idx, rel) in targets.iter().enumerate() {
                let _ = tx.send(ExtractProgress::Step {
                    current: idx,
                    total,
                    label: format!("Extracting {rel} ({}/{total})", idx + 1),
                });
                if let Ok(bytes) = reader.read_file(rel) {
                    let dest = out_dir.join(rel);
                    if let Some(parent) = dest.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    if fs::write(&dest, bytes).is_ok() {
                        count += 1;
                    }
                }
            }

            // Built-in pure-Rust ~PSP decryption
            let eboot_path = out_dir.join("PSP_GAME/SYSDIR/EBOOT.BIN");
            let mut decrypt_note = None;
            if eboot_path.exists() {
                if let Ok(raw) = fs::read(&eboot_path) {
                    if raw.starts_with(b"~PSP") {
                        let _ = tx.send(ExtractProgress::Step {
                            current: total,
                            total,
                            label: "Decrypting EBOOT.BIN (~PSP -> ELF)...".into(),
                        });
                        let dec_out = out_dir.join("PSP_GAME/SYSDIR/EBOOT_DEC.BIN");
                        match psp_decrypt::decrypt_psp(&raw) {
                            Ok(elf) => {
                                if fs::write(&dec_out, &elf).is_ok() {
                                    decrypt_note = Some(format!(
                                        "Decrypted EBOOT.BIN ({} bytes ELF) -> {}",
                                        elf.len(),
                                        dec_out.display()
                                    ));
                                }
                            }
                            Err(e) => {
                                decrypt_note = Some(format!("Built-in decryption failed: {e}"));
                            }
                        }
                    }
                }
            }

            let _ = tx.send(ExtractProgress::Done {
                count,
                out_dir,
                decrypt_note,
            });
        });
    }

    fn poll_background_tasks(&mut self, ctx: &egui::Context) {
        // Poll extraction/decryption progress
        if let Some(rx) = self.extract_rx.take() {
            let mut keep = true;
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    ExtractProgress::Step {
                        current,
                        total,
                        label,
                    } => {
                        let frac = (current as f32 / total.max(1) as f32).clamp(0.0, 1.0);
                        self.extract_progress = Some((frac, label));
                    }
                    ExtractProgress::Done {
                        count,
                        out_dir,
                        decrypt_note,
                    } => {
                        let summary = format!("Extracted {count} file(s) to {}", out_dir.display());
                        self.log("INFO", &summary);
                        if let Some(note) = decrypt_note {
                            self.log("WARN", &note);
                        }
                        self.status_msg = Some(summary);
                        self.extract_progress = None;
                        keep = false;
                    }
                    ExtractProgress::Error(e) => {
                        self.log("ERROR", &e);
                        self.error_msg = Some(e);
                        self.extract_progress = None;
                        keep = false;
                    }
                }
            }
            if keep {
                self.extract_rx = Some(rx);
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
    }

    fn boot_builtin_runtime(&mut self, launch: Launch) {
        if launch == Launch::GRank && self.config.adhoc.enabled {
            self.error_msg = Some("G-Rank is solo only. Disable Ad-Hoc before departing.".into());
            return;
        }
        let Some(disc) = self.disc.as_ref() else {
            return;
        };
        let dec_path = PathBuf::from("extracted")
            .join(&disc.disc_id)
            .join("PSP_GAME/SYSDIR/EBOOT_DEC.BIN");
        let raw_path = PathBuf::from("extracted")
            .join(&disc.disc_id)
            .join("PSP_GAME/SYSDIR/EBOOT.BIN");
        let disc_id = disc.disc_id.clone();

        // A modded ISO may share the disc ID of a previously extracted game.
        let direct = matches!(disc.eboot.as_ref().map(|e| &e.format),
            Some(EbootFormat::DecryptedElf { .. }));
        let target = if direct {
            let Some(path) = self.config.iso_path.clone() else { return };
            path
        } else if dec_path.exists() {
            dec_path.clone()
        } else if raw_path.exists() {
            raw_path
        } else {
            let msg = "Extract System files first before booting the built-in runtime.";
            self.log("WARN", msg);
            self.error_msg = Some(msg.into());
            return;
        };

        let executable = if direct {
            IsoReader::open(&target)
                .and_then(|mut iso| iso.read_file("PSP_GAME/SYSDIR/EBOOT.BIN"))
                .map_err(|e| e.to_string())
        } else {
            fs::read(&target).map_err(|e| e.to_string())
        };
        match executable {
            Ok(bytes) => {
                let elf_bytes = if bytes.starts_with(b"~PSP") {
                    self.log(
                        "INFO",
                        "Decrypting ~PSP EBOOT.BIN with built-in Kirk decrypter...",
                    );
                    match psp_decrypt::decrypt_psp(&bytes) {
                        Ok(dec) => {
                            let _ = fs::write(&dec_path, &dec);
                            self.log(
                                "INFO",
                                format!(
                                    "Decrypted EBOOT.BIN -> {} ({} bytes)",
                                    dec_path.display(),
                                    dec.len()
                                ),
                            );
                            dec
                        }
                        Err(e) => {
                            let msg = format!("Decryption failed: {e}");
                            self.log("ERROR", &msg);
                            self.error_msg = Some(msg);
                            return;
                        }
                    }
                } else {
                    bytes
                };

                match PspElf::parse(&elf_bytes) {
                    Ok(elf) => {
                        let mut mem = PspMemory::new();
                        let mut cpu = CpuState::new();
                        cpu.logging_enabled = false;
                        cpu.load_elf(&elf, &mut mem);
                        cpu.configure_disc(&disc_id);
                        if direct && guild::native(&mem) {
                            mem.write_u8(guild::STATUS + 4,
                                (launch != Launch::Normal || self.config.adhoc.enabled) as u8);
                        }
                        let dev_save = if launch != Launch::Normal {
                            match dev_play::DevSave::copy_from(&saves::savedata_dir()) {
                                Ok(save) => Some(save),
                                Err(e) => {
                                    self.error_msg = Some(format!("Direct launch requires a saved hunter. Could not copy the save ({e})."));
                                    return;
                                }
                            }
                        } else {
                            None
                        };
                        cpu.savedata_directory = Some(dev_save.as_ref()
                            .map_or_else(saves::savedata_dir, |save| save.0.clone()));
                        #[cfg(not(target_os = "android"))]
                        cpu.ge
                            .set_keyboard_prompts(self.resolved_bindings.keyboard_prompts());
                        let pack_dir = std::env::var_os("MHP3RD_TEXTURE_PACK")
                            .map(PathBuf::from)
                            .unwrap_or_else(|| PathBuf::from("textures"));
                        if pack_dir.is_dir() {
                            let pack = psp_hle::texture_pack::TexturePack::scan(
                                &pack_dir,
                                decode_texture_image,
                            );
                            if !pack.is_empty() {
                                self.log(
                                    "INFO",
                                    &format!(
                                        "Loaded {} HD texture replacement(s) from {}",
                                        pack.len(),
                                        pack_dir.display()
                                    ),
                                );
                                cpu.ge.set_texture_pack(Some(pack));
                            }
                        }
                        if let Some(dump_dir) = std::env::var_os("MHP3RD_DUMP_TEXTURES") {
                            if let Some(dumper) = psp_hle::texture_pack::TextureDumper::new(
                                &dump_dir,
                                encode_texture_png,
                            ) {
                                self.log(
                                    "INFO",
                                    &format!(
                                        "Dumping native textures to {}",
                                        PathBuf::from(dump_dir).display()
                                    ),
                                );
                                cpu.ge.set_texture_dump(Some(dumper));
                            }
                        }
                        let mut display = None;
                        if self.config.vulkan {
                            let adapter = if let Some(window) = &self.wgpu_display {
                                cpu.ge
                                    .enable_vulkan_on_device(
                                        window.device.clone(),
                                        window.queue.clone(),
                                    )
                                    .map(|()| {
                                        display = Some(window.clone());
                                        format!(
                                            "{} with direct presentation",
                                            window.adapter.get_info().name
                                        )
                                    })
                            } else {
                                cpu.ge.enable_vulkan()
                            };
                            match adapter {
                                Ok(adapter) => {
                                    self.log("INFO", &format!("Vulkan 3D renderer using {adapter}"))
                                }
                                Err(error) => {
                                    self.log("WARN", &format!("Using CPU rendering: {error}"))
                                }
                            }
                        }
                        if let Some(ref iso_path) = self.config.iso_path {
                            if let Ok(iso) = IsoReader::open(iso_path) {
                                cpu.iso = Some(iso);
                            }
                        }
                        let msg = format!(
                            "Booted built-in runtime @ PC=0x{:08X} ({} import libraries, {} NID stubs)",
                            cpu.pc,
                            elf.imports.len(),
                            cpu.nid_map.len()
                        );
                        self.log("INFO", &msg);
                        self.status_msg = Some(msg);
                        let scale = self.config.resolution_scale.clamp(1, 8);
                        mem.set_scaled_tracking(scale > 1);
                        #[cfg(target_os="android")]
                        { cpu.ge.texture_budget = match platform::TIER.load(Ordering::Relaxed) { 1 => 64, 3 => 192, _ => 128 } * 1024 * 1024; }
                        cpu.ge.set_resolution_scale(scale);
                        let frame_interval_us = self.config.fps_target.emulation_interval_us();
                        let mut shared = RuntimeShared::new(cpu.running, scale, frame_interval_us);
                        shared.direct_vulkan = display.is_some();
                        if self.config.performance_overlay {
                            shared.profile = Some(Default::default());
                        }
                        if launch != Launch::Normal {
                            *shared.dev_status.lock().unwrap() = Some(("Starting game", 0));
                        }
                        shared
                            .item_hud_percent
                            .store(self.config.item_hud_percent, Ordering::Relaxed);
                        shared
                            .status_hud_percent
                            .store(self.config.status_hud_percent, Ordering::Relaxed);
                        shared
                            .buff_hud_percent
                            .store(self.config.buff_hud_percent, Ordering::Relaxed);
                        shared
                            .map_hud_percent
                            .store(self.config.map_hud_percent, Ordering::Relaxed);
                        shared
                            .select_box_hud_percent
                            .store(self.config.select_box_hud_percent, Ordering::Relaxed);
                        shared
                            .adaptive_resolution
                            .store(self.config.adaptive_resolution, Ordering::Relaxed);
                        shared
                            .master_volume_bits
                            .store(self.config.master_volume.to_bits(), Ordering::Relaxed);
                        shared
                            .bgm_volume_bits
                            .store(self.config.bgm_volume.to_bits(), Ordering::Relaxed);
                        shared
                            .sfx_volume_bits
                            .store(self.config.sfx_volume.to_bits(), Ordering::Relaxed);
                        shared.adhoc = self.config.adhoc.enabled;
                        shared.native_skip = guild::native(&mem) && mem.read_u8(guild::STATUS+4)==0
                            && mem.read_u32(0x088a_49a0)==0x0e20_0f80;
                        let shared = Arc::new(shared);
                        shared
                            .capture_geometry
                            .store(self.config.fps_target.interpolates(), Ordering::Relaxed);
                        let presentation = frame_interpolation::FrameInterpolation::new(
                            cpu.ge.geometry_presenter(),
                            display,
                        );
                        let worker = spawn_emulation_worker(cpu, mem, Arc::clone(&shared), dev_save, launch);
                        self.runtime = Some(RuntimeSession {
                            #[cfg(target_os="android")]
                            policy: Default::default(),
                            launch,
                            shared,
                            worker: Some(worker),
                            presentation,
                            #[cfg(not(target_os = "android"))]
                            gilrs: controller::init(),
                            last_presented_seq: u64::MAX,
                            overlay: Default::default(),
                            wheel: Default::default(),
                            quest: None,
                            combat: None,
                            window_mode_applied: None,
                            window_aspect_applied: None,
                            window_resolution_applied: None,
                            text_request_id: None,
                            text_values: Vec::new(),
                            #[cfg(target_os = "android")]
                            touch: Default::default(),
                        });
                        self.game_running_since = Some(Instant::now());
                    }
                    Err(e) => {
                        let msg = format!("Cannot boot {}: {e}", target.display());
                        self.log("ERROR", &msg);
                        self.error_msg = Some(msg);
                    }
                }
            }
            Err(e) => {
                let msg = format!("Failed to read {}: {e}", target.display());
                self.log("ERROR", &msg);
                self.error_msg = Some(msg);
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if let Some(first) = dropped.into_iter().next() {
            self.load_iso(ctx, first);
        }
    }

    fn handle_key_rebind(&mut self, ctx: &egui::Context) {
        let Some(action) = self.rebinding_action.clone() else {
            return;
        };
        let pressed: Option<String> = ctx.input(|i| {
            if let Some(key) = i.events.iter().find_map(|ev| match ev {
                egui::Event::Key {
                    key, pressed: true, ..
                } => Some(*key),
                _ => None,
            }) {
                return Some(format!("{key:?}"));
            }
            if i.modifiers.shift {
                return Some("Shift".to_string());
            }
            if i.modifiers.ctrl {
                return Some("Ctrl".to_string());
            }
            if i.modifiers.alt {
                return Some("Alt".to_string());
            }
            None
        });
        if let Some(key_name) = pressed {
            self.config.controls.bindings.insert(action, key_name);
            self.refresh_keyboard_bindings();
            self.rebinding_action = None;
            let _ = self.config.save();
        }
    }

    fn refresh_keyboard_bindings(&mut self) {
        self.resolved_bindings = ResolvedKeyBindings::from_config(&self.config.controls);
        self.weapon_keys = self.resolved_bindings.keyboard_prompts();
        if let Some(runtime) = &self.runtime {
            if let Ok(mut pending) = runtime.shared.keyboard_prompts.lock() {
                *pending = Some(self.resolved_bindings.keyboard_prompts());
            }
        }
    }
}

impl eframe::App for LauncherApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background_tasks(ctx);
        #[cfg(target_os = "android")]
        {
            platform::update(self, ctx);
            if self.runtime.is_some() {
                self.show_game_viewport(ctx);
            } else {
                mobile::show(self, ctx);
            }
        }
        #[cfg(not(target_os = "android"))]
        self.desktop(ctx);
        self.show_patch_dialog(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(started) = self.game_running_since.take() {
            self.config.total_playtime_secs += started.elapsed().as_secs();
        }
        let _ = self.config.save();
    }
}

impl LauncherApp {
    #[cfg(not(target_os = "android"))]
    fn desktop(&mut self, ctx: &egui::Context) {
        self.handle_dropped_files(ctx);
        self.handle_key_rebind(ctx);
        egui::TopBottomPanel::top("top_bar")
            .exact_height(46.0)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        egui::RichText::new("MHP3rd Unite")
                            .size(17.0)
                            .strong()
                            .color(egui::Color32::from_rgb(240, 243, 248)),
                    );
                    pill_badge(ui, "v0.1", egui::Color32::from_rgb(44, 50, 64));
                    ui.separator();

                    ui.selectable_value(&mut self.tab, Tab::Home, "Home");
                    ui.selectable_value(&mut self.tab, Tab::Graphics, "Graphics");
                    ui.selectable_value(&mut self.tab, Tab::Controls, "Controls");
                    ui.selectable_value(&mut self.tab, Tab::Mods, "Mods");
                    ui.selectable_value(&mut self.tab, Tab::Saves, "Saves");
                    ui.selectable_value(&mut self.tab, Tab::Online, "Online");
                    ui.selectable_value(&mut self.tab, Tab::RecompLab, "Recomp Lab");

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Select ISO/CSO...").clicked() {
                            self.pick_iso(ctx);
                        }
                    });
                });
            });

        egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if let Some(ref err) = self.error_msg {
                    ui.colored_label(egui::Color32::LIGHT_RED, err);
                } else if let Some(ref msg) = self.status_msg {
                    ui.colored_label(egui::Color32::LIGHT_GREEN, msg);
                } else {
                    ui.label("Select an MHP3rd ISO or CSO to begin.");
                }
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| match self.tab {
            Tab::Home => self.ui_home(ui, ctx),
            Tab::Graphics => self.ui_graphics(ui),
            Tab::Controls => self.ui_controls(ui),
            Tab::Mods => self.ui_mods(ui),
            Tab::Saves => self.ui_saves(ui),
            Tab::Online => self.ui_online(ui),
            Tab::RecompLab => self.ui_recomp_lab(ui),
        });

        self.show_game_viewport(ctx);
    }

}

impl LauncherApp {
    fn show_game_viewport(&mut self, ctx: &egui::Context) {
        let Some(mut rt) = self.runtime.take() else {
            return;
        };

        let scale = self.config.resolution_scale.clamp(1, 8);
        #[cfg(target_os="android")]
        let (scale, fps, divisor) = rt.policy.effective(&self.config, scale);
        #[cfg(target_os="android")]
        { rt.presentation.interpolation_divisor = divisor; }
        #[cfg(not(target_os="android"))]
        let fps = self.config.fps_target;
        rt.shared.resolution_scale.store(scale, Ordering::Relaxed);
        rt.shared
            .item_hud_percent
            .store(self.config.item_hud_percent, Ordering::Relaxed);
        rt.shared
            .status_hud_percent
            .store(self.config.status_hud_percent, Ordering::Relaxed);
        rt.shared
            .buff_hud_percent
            .store(self.config.buff_hud_percent, Ordering::Relaxed);
        rt.shared
            .map_hud_percent
            .store(self.config.map_hud_percent, Ordering::Relaxed);
        rt.shared
            .select_box_hud_percent
            .store(self.config.select_box_hud_percent, Ordering::Relaxed);
        rt.shared
            .adaptive_resolution
            .store(self.config.adaptive_resolution, Ordering::Relaxed);
        rt.shared
            .master_volume_bits
            .store(self.config.master_volume.to_bits(), Ordering::Relaxed);
        rt.shared
            .bgm_volume_bits
            .store(self.config.bgm_volume.to_bits(), Ordering::Relaxed);
        rt.shared
            .sfx_volume_bits
            .store(self.config.sfx_volume.to_bits(), Ordering::Relaxed);
        let frame_interval_us = fps.frame_interval_us();
        rt.shared.frame_interval_us.store(
            self.config.fps_target.emulation_interval_us(),
            Ordering::Relaxed,
        );
        let frame_interval =
            (frame_interval_us > 0).then(|| Duration::from_micros(frame_interval_us));
        let interpolation_interval =
            frame_interval.filter(|_| fps.interpolates());
        rt.shared
            .capture_geometry
            .store(interpolation_interval.is_some(), Ordering::Relaxed);
        let mut close_requested = false;
        #[cfg(not(target_os = "android"))]
        let parent_center = ctx.input(|i| i.viewport().outer_rect.map(|r| r.center()));
        let vp_id = if cfg!(target_os = "android") {
            egui::ViewportId::ROOT
        } else {
            egui::ViewportId::from_hash_of("mhp3rd_game_viewport")
        };
        #[cfg(not(target_os = "android"))]
        let (builder, custom_resolution) = {
            let (initial_width, initial_height) = match self.config.aspect_ratio {
                AspectRatio::Native16x9 => (960.0, 540.0),
                AspectRatio::Ultrawide21x9 => (1260.0, 540.0),
                AspectRatio::Stretch => (960.0, 544.0),
            };
            let custom_resolution = self
                .config
                .window_resolution
                .map(|[width, height]| [width.clamp(320, 7680), height.clamp(180, 4320)]);
            let pixels_per_point = ctx.pixels_per_point();
            let (initial_width, initial_height) = custom_resolution
                .map(|[width, height]| {
                    (
                        width as f32 / pixels_per_point,
                        height as f32 / pixels_per_point,
                    )
                })
                .unwrap_or((initial_width, initial_height));
            let [render_width, render_height] = rt
                .shared
                .fb
                .lock()
                .map_or([480 * scale as usize, 272 * scale as usize], |fb| fb.size);
            let mode = match rt.launch {
                Launch::Normal => "Built-in Runtime",
                Launch::Dev => "Dev Play - Amatsu (temporary save)",
                Launch::GRank => "G3 - Eye of the Tempest (temporary save)",
            };
            let builder = egui::ViewportBuilder::default()
                .with_title(format!(
                    "MHP3rd Unite — {mode} ({render_width}×{render_height})"
                ))
                .with_inner_size([initial_width, initial_height])
                .with_resizable(true);
            (builder, custom_resolution)
        };

        #[allow(unused_mut)]
        let mut render = |ctx: &egui::Context, _class: egui::ViewportClass| {
            if let Ok(mut slot) = rt.shared.repaint_ctx.lock() {
                if slot.is_none() {
                    *slot = Some((ctx.clone(), vp_id));
                }
            }
            #[cfg(not(target_os = "android"))]
            {
                let mode = self.config.window_mode();
                if rt.window_mode_applied != Some(mode) {
                    rt.window_aspect_applied = None;
                    rt.window_resolution_applied = None;
                    let scale = ctx.pixels_per_point();
                    ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(egui::vec2(
                        320.0 / scale,
                        180.0 / scale,
                    )));
                    ctx.send_viewport_cmd(egui::ViewportCommand::MaxInnerSize(egui::vec2(
                        7680.0 / scale,
                        4320.0 / scale,
                    )));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(
                        mode == WindowMode::Windowed,
                    ));
                    match mode {
                        WindowMode::Windowed => {}
                        WindowMode::Borderless => {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true))
                        }
                        WindowMode::Fullscreen => {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true))
                        }
                    }
                    rt.window_mode_applied = Some(mode);
                }
                let aspect_changed = rt.window_aspect_applied != Some(self.config.aspect_ratio);
                let resolution_changed = rt.window_resolution_applied != Some(custom_resolution);
                if mode == WindowMode::Windowed && (aspect_changed || resolution_changed) {
                    let (default_width, default_height) = match self.config.aspect_ratio {
                        AspectRatio::Native16x9 => (960.0, 540.0),
                        AspectRatio::Ultrawide21x9 => (1260.0, 540.0),
                        AspectRatio::Stretch => (960.0, 544.0),
                    };
                    let scale = ctx.pixels_per_point();
                    let (width, height) = custom_resolution
                        .map(|[width, height]| (width as f32 / scale, height as f32 / scale))
                        .unwrap_or((default_width, default_height));
                    ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(egui::vec2(
                        320.0 / scale,
                        180.0 / scale,
                    )));
                    ctx.send_viewport_cmd(egui::ViewportCommand::MaxInnerSize(egui::vec2(
                        7680.0 / scale,
                        4320.0 / scale,
                    )));
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(width, height)));
                    if custom_resolution.is_none() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(egui::vec2(
                            width, height,
                        )));
                        ctx.send_viewport_cmd(egui::ViewportCommand::MaxInnerSize(egui::vec2(
                            width, height,
                        )));
                    }
                    if let Some(center) = parent_center {
                        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(
                            center - egui::vec2(width / 2.0, height / 2.0),
                        ));
                    }
                    rt.window_aspect_applied = Some(self.config.aspect_ratio);
                    rt.window_resolution_applied = Some(custom_resolution);
                }
            }
            if ctx.input(|i| i.viewport().close_requested()) {
                close_requested = true;
            }

            if rt.launch != Launch::Normal {
                let status = *rt.shared.dev_status.lock().unwrap();
                if let Some((stage, frame)) = status {
                    let running = rt.shared.running.load(Ordering::Relaxed);
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.fill(egui::Color32::from_rgb(10, 12, 16)))
                        .show(ctx, |ui| {
                            ui.add_space((ui.available_height() * 0.5 - 70.).max(0.));
                            ui.vertical_centered(|ui| {
                                if rt.launch == Launch::GRank {
                                    ui.heading(g_rank::TITLE);
                                    ui.label("Slay Amatsu at Sacred Pinnacle. One faint ends the hunt.");
                                    ui.label("150% health, 120% attack  |  Your equipment and pouch  |  Temporary save");
                                } else {
                                    ui.heading("Dev Play");
                                }
                                ui.add_space(8.);
                                ui.label(stage);
                                if running {
                                    ui.horizontal(|ui| {
                                        ui.allocate_space(egui::vec2((ui.available_width() * 0.5 - 65.).max(0.), 0.));
                                        ui.spinner();
                                        ui.label(format!("Frame {frame}"));
                                    });
                                }
                                ui.add_space(12.);
                                let label = if running { "Cancel" } else { "Back to launcher" };
                                close_requested |= ui.add_sized([156., 44.], egui::Button::new(label)).clicked();
                            });
                        });
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return;
                }
            }
            let text_request = rt.shared.text_request.lock().ok().and_then(|r| r.clone());
            #[cfg(not(target_os = "android"))]
            let manual_buttons = if text_request.is_some() {
                if let Some(g) = rt.gilrs.as_mut() {
                    controller::poll(g, &self.config, false);
                }
                *rt.shared.stick_velocity.lock().unwrap() = None;
                rt.shared.ctrl_lx.store(128, Ordering::Relaxed);
                rt.shared.ctrl_ly.store(128, Ordering::Relaxed);
                rt.shared.pending_tap_buttons.store(0, Ordering::Relaxed);
                0
            } else {
                poll_input_to_cpu(
                    ctx,
                    &self.resolved_bindings,
                    &self.config,
                    rt.gilrs.as_mut(),
                    &rt.shared,
                )
            };
            #[cfg(not(target_os = "android"))]
            rt.shared
                .ctrl_buttons
                .store(manual_buttons, Ordering::Relaxed);

            let device = rt.shared.prompt_device.load(Ordering::Relaxed);
            let targets_enabled = self.config.target_camera_lock
                && (cfg!(target_os = "android") || device != weapon_hud::KEYBOARD);
            {
                let mut hud = rt.shared.targets.lock().unwrap();
                hud.enabled = targets_enabled;
                hud.continuous = self.config.target_camera_follow;
            }
            let scene = rt.shared.visibility.get();
            let controls = scene == scene::Scene::Controls;
            let show_overlay = controls;
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(egui::Color32::BLACK))
                .show(ctx, |ui| {
                    let latest_seq = rt.shared.frame_seq.load(Ordering::Acquire);
                    let now = Instant::now();
                    if !rt.presentation.has_image()
                        || (latest_seq != rt.last_presented_seq
                            && rt.presentation.can_take_source(interpolation_interval, now))
                    {
                        let mut upload = None;
                        if let Ok(mut guard) = rt.shared.fb.lock() {
                            let img = if let Some(frame) = guard.vulkan.take() {
                                FrameImage::Vulkan {
                                    size: guard.size,
                                    frame,
                                }
                            } else {
                                FrameImage::Cpu(egui::ColorImage {
                                    size: guard.size,
                                    pixels: std::mem::take(&mut guard.pixels),
                                })
                            };
                            upload = Some((
                                img,
                                guard.captured,
                                guard.interpolate,
                                guard.geometry.take(),
                            ));
                            rt.quest = guard.quest.clone();
                            rt.combat = guard.combat;
                            #[cfg(target_os = "android")]
                            {
                                rt.touch.items.visible = guard.wheel_visible;
                                rt.touch.set_menu(guard.touch_menu);
                                rt.touch.set_quest_interact(guard.quest_interact);
                                rt.wheel.offset = guard.wheel_offset;
                            }
                            // Texture creation and uploads can wait on the renderer.
                            // Release the worker's frame slot before doing either.
                            let previews = guard.previews.clone();
                            #[cfg(target_os = "android")]
                            let edges = guard.edge_previews.clone();
                            #[cfg(target_os = "android")]
                            let weapon_icon = guard.weapon_icon.clone();
                            rt.last_presented_seq = guard.seq;
                            drop(guard);
                            rt.wheel.sync(ctx, &previews);
                            #[cfg(target_os = "android")]
                            rt.wheel.sync_edges(ctx, &edges);
                            #[cfg(target_os = "android")]
                            if let Some(icon) = &weapon_icon {
                                rt.touch.sync_icon(ctx, icon);
                            }
                        }
                        if let Some((img, captured, interpolate, geometry)) = upload {
                            rt.presentation.upload(
                                ctx,
                                img,
                                captured,
                                interpolate && interpolation_interval.is_some(),
                                geometry,
                            );
                        }
                    }

                    let avail = ui.available_size();
                    let size = match self.config.aspect_ratio {
                        AspectRatio::Stretch => avail,
                        aspect => {
                            let ratio = match aspect {
                                AspectRatio::Native16x9 => 16.0 / 9.0,
                                AspectRatio::Ultrawide21x9 => 21.0 / 9.0,
                                AspectRatio::Stretch => unreachable!(),
                            };
                            let width = avail.x.min(avail.y * ratio);
                            egui::vec2(width, width / ratio)
                        }
                    };
                    let rect = egui::Rect::from_center_size(ui.max_rect().center(), size);
                    #[cfg(not(target_os = "android"))]
                    mouse::viewport(
                        ctx,
                        &self.config,
                        &rt.shared.mouse,
                        text_request.is_some() || close_requested || matches!(scene, scene::Scene::Movie | scene::Scene::Entrance),
                        rect,
                    );
                    if let Some(next) = rt.presentation.paint(
                        ui.painter(),
                        rect,
                        interpolation_interval,
                        self.config.adaptive_resolution,
                        now,
                    ) {
                        ctx.request_repaint_after(next);
                    }
                    #[cfg(target_os = "android")]
                    rt.policy.observe(now, rt.presentation.painted, rt.presentation.generated, fps, self.config.adaptive_resolution);
                    if let Some(profile) = &rt.shared.profile {
                        let gpu = if rt.presentation.generated {
                            rt.presentation.profile_gpu_frame()
                        } else {
                            None
                        };
                        rt.overlay.paint(ui.painter(), rect, profile, rt.presentation.painted, gpu, now, frame_interval);
                    }
                    if let Some(panel) = rt.quest.as_ref().filter(|_| show_overlay && text_request.is_none()) {
                        quest_hud::paint(ui.painter(), rect, panel, rt.launch == Launch::GRank, rt.shared.guild.lock().unwrap().rank());
                    }
                    if show_overlay && text_request.is_none() {
                        #[cfg(target_os = "android")]
                        {
                            rt.touch.set_viewport(rect);
                            rt.touch.items.layout(rect, self.config.item_hud_percent);
                        }
                        rt.wheel.paint(ui.painter(), rect, self.config.item_hud_percent);
                    }
                    if !rt.shared.native_skip && show_overlay && text_request.is_none() && rt.shared.return_prompt.visible() {
                        let button = quest_actions::skip_rect(ctx.screen_rect());
                        let label = if cfg!(target_os = "android") {
                            "Skip".to_owned()
                        } else if device == weapon_hud::KEYBOARD {
                            format!("Skip  [{}]", self.weapon_keys.select)
                        } else {
                            "Skip  [Select]".to_owned()
                        };
                        let gold = egui::Color32::from_rgb(255,207,124);
                        ui.painter().rect(button, 14, egui::Color32::from_black_alpha(200),
                            egui::Stroke::new(1.0_f32, gold), egui::StrokeKind::Inside);
                        ui.painter().text(button.center(), egui::Align2::CENTER_CENTER, label,
                            egui::FontId::proportional(button.height()*0.34),gold);
                    }
                    let target_inset = if targets_enabled && show_overlay && text_request.is_none() {
                        let mut hud = rt.shared.targets.lock().unwrap();
                        let inset = hud.paint(ui.painter(), rect);
                        // Keep the minimap below the controller badges, seven hints and gauge.
                        #[cfg(not(target_os = "android"))]
                        {
                            let scale = self.config.weapon_hud_percent.clamp(60, 150) as f32 / 100.;
                            hud.map_top = if inset > 0. && self.config.weapon_hud {
                                let rows = if self.config.weapon_hints { 8.2 } else { 1.2 };
                                (inset / rect.height() + 0.022 + rows * 0.026 * scale) * 272.
                            } else {
                                0.
                            };
                        }
                        inset
                    } else {
                        0.
                    };
                    if self.config.weapon_hud && text_request.is_none() {
                        #[cfg(not(target_os = "android"))]
                        let input = weapon_hud::Input {
                            keys: &self.weapon_keys,
                            device,
                            mouse: rt.shared.mouse.lock().unwrap().captured(),
                        };
                        #[cfg(target_os = "android")]
                        if let Some(combat) = rt.combat.filter(|_| show_overlay) {
                            weapon_hud::paint_mobile(ui.painter(), rect, &self.config, combat, target_inset);
                        }
                        #[cfg(not(target_os = "android"))]
                        weapon_hud::paint_desktop(ui.painter(), rect, &self.config, scene, rt.combat, input, target_inset);
                    }
                    if controls && text_request.is_none() {
                        rt.shared.guild.lock().unwrap().draw(ui, rect);
                    }
                });

            if let Some(request) = text_request.as_ref() {
                let first_frame = rt.text_request_id != Some(request.id);
                if first_frame {
                    rt.text_request_id = Some(request.id);
                    rt.text_values = request.fields.iter().map(|f| f.initial.clone()).collect();
                }
                egui::Window::new("Name your hunter")
                    .id(egui::Id::new("hunter-name-dialog"))
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                    .default_width(360.0)
                    .show(ctx, |ui| {
                        let mut confirm = false;
                        for (i, field) in request.fields.iter().enumerate() {
                            if !field.description.is_empty() {
                                ui.label(&field.description);
                            }
                            let edit = ui.add(
                                egui::TextEdit::singleline(&mut rt.text_values[i])
                                    .desired_width(f32::INFINITY),
                            );
                            #[cfg(target_os = "android")]
                            platform::name_keys(ui, &mut rt.text_values[i]);
                            let mut units = 0;
                            let keep_bytes =
                                rt.text_values[i].char_indices().find_map(|(offset, ch)| {
                                    units += ch.len_utf16();
                                    (units > field.max_units).then_some(offset)
                                });
                            if let Some(end) = keep_bytes {
                                rt.text_values[i].truncate(end);
                            }
                            if first_frame && i == 0 {
                                edit.request_focus();
                            }
                            confirm |= edit.lost_focus()
                                && ui.input(|input| input.key_pressed(egui::Key::Enter));
                        }
                        let mut cancel = ui.input(|input| input.key_pressed(egui::Key::Escape));
                        ui.horizontal(|ui| {
                            confirm |= ui.button("Confirm").clicked();
                            cancel |= ui.button("Cancel").clicked();
                        });
                        if confirm || cancel {
                            if let Ok(mut response) = rt.shared.text_response.lock() {
                                *response = Some((
                                    request.id,
                                    if cancel {
                                        None
                                    } else {
                                        Some(rt.text_values.clone())
                                    },
                                ));
                            }
                        }
                    });
            } else {
                rt.text_request_id = None;
            }

            #[cfg(target_os = "android")]
            {
                close_requested |= rt.touch.frame(
                    ctx,
                    &rt.shared,
                    !show_overlay || text_request.is_some() || platform::paused(),
                    self.config.touch,
                    rt.combat.map(|c| touch::Attack { weapon: c.weapon, drawn: c.drawn }),
                    rt.launch == Launch::Dev,
                );
                if text_request.is_none() && !platform::paused() {
                    touch::scene::skip_button(ctx, &rt.shared.visibility, scene);
                }
            }
            let is_running = rt.shared.running.load(Ordering::Relaxed);
            if is_running {
                match frame_interval {
                    // The worker wakes the UI for each new source. Interpolation
                    // and touch events schedule earlier paints when needed.
                    Some(iv) if cfg!(target_os = "android") => ctx.request_repaint_after(iv),
                    Some(iv) => ctx.request_repaint_after(iv.min(Duration::from_millis(16))),
                    None => ctx.request_repaint_after(Duration::from_millis(8)),
                }
            }
        };
        #[cfg(not(target_os = "android"))]
        ctx.show_viewport_immediate(vp_id, builder, render);
        #[cfg(target_os = "android")]
        render(ctx, egui::ViewportClass::Root);

        if rt.shared.running.load(Ordering::Relaxed) {
            ctx.request_repaint_after(Duration::from_secs(1));
        }

        if close_requested {
            if let Some(started) = self.game_running_since.take() {
                let secs = started.elapsed().as_secs();
                self.config.total_playtime_secs += secs;
                let _ = self.config.save();
                self.log("INFO", format!("Closed game viewport (+{secs}s playtime)"));
            }
        } else {
            self.runtime = Some(rt);
        }
    }
}

impl LauncherApp {
    #[cfg(not(target_os = "android"))]
    fn ui_home(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.disc.is_none() {
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(80.0);
                    ui.heading("No MHP3rd Disc Image Selected");
                    ui.add_space(8.0);
                    if let Some(ref err) = self.error_msg {
                        ui.colored_label(egui::Color32::LIGHT_RED, err);
                        ui.add_space(8.0);
                    } else {
                        ui.label("Select your Monster Hunter Portable 3rd (.iso or .cso) image to validate and prepare game files.");
                        ui.add_space(16.0);
                    }
                    if ui
                        .add_sized([220.0, 40.0], egui::Button::new("Browse for .ISO / .CSO..."))
                        .clicked()
                    {
                        self.pick_iso(ctx);
                    }
                    ui.add_space(8.0);
                    #[cfg(not(target_os = "android"))]
                    ui.label(egui::RichText::new("Tip: You can also drag and drop the file onto this window.").weak());
                });
            });
            return;
        }

        let disc = self.disc.as_ref().unwrap().clone();
        let avail_w = ui.available_width();

        // Two-column dashboard with exact pixel-aligned heights
        let left_w = (avail_w * 0.60 - 6.0).max(340.0);
        let right_w = (avail_w - left_w - 12.0).max(220.0);
        let col_h = (ui.available_height() - 4.0).max(290.0);
        let frame_chrome = 34.0; // 16px top + 16px bottom inner_margin + 2px stroke

        ui.horizontal_top(|ui| {
            // Left Card: Game Info + Action Bar (matched to full column height)
            egui::Frame::group(ui.style())
                .fill(egui::Color32::from_rgb(24, 27, 34))
                .corner_radius(10.0)
                .inner_margin(16.0)
                .show(ui, |ui| {
                    let inner_w = left_w - 32.0;
                    ui.set_width(inner_w);
                    ui.set_min_height(col_h - frame_chrome);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            if let Some(ref icon) = self.icon_tex {
                                ui.add(
                                    egui::Image::new((icon.id(), egui::vec2(150.0, 84.0)))
                                        .corner_radius(6.0),
                                );
                                ui.add_space(10.0);
                            }

                            ui.vertical(|ui| {
                                ui.heading(egui::RichText::new(&disc.title).strong());
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    pill_badge(
                                        ui,
                                        if disc.is_cso { "CSO" } else { "ISO" },
                                        egui::Color32::from_rgb(55, 65, 85),
                                    );
                                    pill_badge(
                                        ui,
                                        &disc.disc_id,
                                        egui::Color32::from_rgb(55, 65, 85),
                                    );
                                    pill_badge(
                                        ui,
                                        &format!("v{}", disc.disc_version),
                                        egui::Color32::from_rgb(55, 65, 85),
                                    );
                                    pill_badge(
                                        ui,
                                        &format!("FW {}", disc.system_ver),
                                        egui::Color32::from_rgb(55, 65, 85),
                                    );
                                });
                                ui.add_space(4.0);

                                if disc.is_mhp3rd {
                                    ui.colored_label(
                                        egui::Color32::from_rgb(100, 220, 130),
                                        "Verified Monster Hunter Portable 3rd Disc",
                                    );
                                } else {
                                    ui.colored_label(
                                        egui::Color32::YELLOW,
                                        "Warning: Unknown Disc ID (expected ULJM05800 / NPJH50398 / NPJB40001)",
                                    );
                                }

                                if let Some(ref p) = self.config.iso_path {
                                    ui.label(
                                        egui::RichText::new(p.display().to_string())
                                            .small()
                                            .weak(),
                                    );
                                }
                            });
                        });

                        ui.add_space(14.0);
                        ui.separator();
                        ui.add_space(12.0);

                        // Primary full-width Play CTA (built-in psp-hle runtime)
                        let play_btn = egui::Button::new(
                            egui::RichText::new("Play (Built-in Runtime)")
                                .size(15.0)
                                .strong()
                                .color(egui::Color32::WHITE),
                        )
                        .fill(egui::Color32::from_rgb(44, 96, 178))
                        .min_size(egui::vec2(inner_w, 40.0));
                        if ui.add_enabled(self.extract_rx.is_none(), play_btn).clicked() {
                            self.boot_builtin_runtime(Launch::Normal);
                        }
                        ui.add_space(6.0);
                        self.patch_button(ui, inner_w);
                        ui.add_space(6.0);
                        let dev_btn = egui::Button::new("Dev Play - Amatsu + Full Buffs")
                            .min_size(egui::vec2(inner_w, 34.0));
                        let supported = self.disc.as_ref().is_some_and(|d| d.disc_id.eq_ignore_ascii_case("NPJB40001"));
                        let quest = egui::Button::new("G3 - Eye of the Tempest  |  Amatsu")
                            .min_size(egui::vec2(inner_w, 34.0));
                        if ui.add_enabled(supported && !self.config.adhoc.enabled, quest)
                            .on_disabled_hover_text("Requires NPJB40001 with Ad-Hoc disabled.")
                            .on_hover_text("Solo challenge. Amatsu has 150% health and 120% attack. One faint ends the hunt. Uses a temporary copy of your default hunter. No rewards transfer.")
                            .clicked()
                        {
                            self.boot_builtin_runtime(Launch::GRank);
                        }
                        ui.add_space(6.0);
                        if ui.add_enabled(supported, dev_btn)
                            .on_hover_text("Start Sacred Pinnacle with the default saved hunter. Dev progress is discarded when you close the game.")
                            .clicked()
                        {
                            self.boot_builtin_runtime(Launch::Dev);
                        }

                        if let Some((frac, ref label)) = self.extract_progress {
                            ui.add_space(6.0);
                            ui.add(
                                egui::ProgressBar::new(frac)
                                    .text(label)
                                    .animate(true),
                            );
                        }

                        ui.add_space(8.0);

                        let sub_w = ((inner_w - 20.0) / 3.0).max(80.0);
                        let sub_h = 36.0;
                        let busy = self.extract_rx.is_some();
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(!busy, egui::Button::new("Extract System").min_size(egui::vec2(sub_w, sub_h)))
                                .clicked()
                            {
                                self.extract_files(false);
                            }

                            if ui
                                .add_enabled(!busy, egui::Button::new("Cache DATA.BIN").min_size(egui::vec2(sub_w, sub_h)))
                                .clicked()
                            {
                                self.extract_files(true);
                            }

                            if ui
                                .add_sized([sub_w, sub_h], egui::Button::new("Change Disc..."))
                                .clicked()
                            {
                                self.pick_iso(ctx);
                            }
                        });
                    });
                });

            // Right Column: Session Overview + Separate Playtime Session Card
            let right_inner_w = right_w - 32.0;
            let gap = ui.spacing().item_spacing.y;
            let top_card_h = ((col_h - gap) * 0.58).max(175.0);
            let bot_card_h = (col_h - gap - top_card_h).max(95.0);

            ui.vertical(|ui| {
                egui::Frame::group(ui.style())
                    .fill(egui::Color32::from_rgb(24, 27, 34))
                    .corner_radius(10.0)
                    .inner_margin(16.0)
                    .show(ui, |ui| {
                        ui.set_width(right_inner_w);
                        ui.set_min_height(top_card_h - frame_chrome);
                        ui.vertical(|ui| {
                            ui.heading("Session Overview");
                            ui.add_space(6.0);
                            ui.separator();
                            ui.add_space(6.0);

                            let fps_str = self.config.fps_target.label();
                            let ar_str = match self.config.aspect_ratio {
                                AspectRatio::Native16x9 => "16:9",
                                AspectRatio::Ultrawide21x9 => "21:9",
                                AspectRatio::Stretch => "Stretch",
                            };
                            ui.label(format!(
                                "Display: {}x PSP • {} • {}",
                                self.config.resolution_scale, fps_str, ar_str
                            ));

                            let eboot_str = match disc.eboot.as_ref().map(|e| &e.format) {
                                Some(EbootFormat::EncryptedPsp) => "~PSP Encrypted",
                                Some(EbootFormat::DecryptedElf { .. }) => "Decrypted ELF",
                                _ => "Unknown",
                            };
                            ui.label(format!("EBOOT.BIN: {eboot_str}"));

                            if let Some(sz) = disc.data_bin_size {
                                ui.label(format!(
                                    "DATA.BIN: {:.2} GB",
                                    sz as f64 / (1024.0 * 1024.0 * 1024.0)
                                ));
                            }

                            ui.label(format!(
                                "Mods Enabled: {} / {}",
                                self.config.enabled_mods.len(),
                                self.mods_list.len()
                            ));
                            ui.label(format!("Save Slots: {}", self.save_slots.len()));
                            ui.label(format!(
                                "Ad-Hoc: {}",
                                if self.config.adhoc.enabled {
                                    "Enabled"
                                } else {
                                    "Disabled"
                                }
                            ));
                        });
                    });

                egui::Frame::group(ui.style())
                    .fill(egui::Color32::from_rgb(24, 27, 34))
                    .corner_radius(10.0)
                    .inner_margin(16.0)
                    .show(ui, |ui| {
                        ui.set_width(right_inner_w);
                        ui.set_min_height(bot_card_h - frame_chrome);
                        ui.vertical(|ui| {
                            ui.heading("Playtime Session");
                            ui.add_space(6.0);
                            ui.separator();
                            ui.add_space(6.0);

                            let current_secs = self
                                .game_running_since
                                .map(|s| s.elapsed().as_secs())
                                .unwrap_or(0);
                            let total_secs = self.config.total_playtime_secs + current_secs;

                            if self.game_running_since.is_some() {
                                ui.colored_label(
                                    egui::Color32::from_rgb(100, 220, 130),
                                    format!("In-Game: {}", format_duration(current_secs)),
                                );
                                ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                            } else {
                                ui.label(
                                    egui::RichText::new("Current Session: 00h 00m 00s (Idle)")
                                        .weak(),
                                );
                            }

                            ui.label(format!("Total Playtime: {}", format_duration(total_secs)));
                        });
                    });
            });
        });
    }

    #[cfg(not(target_os = "android"))]
    fn ui_graphics(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;

        egui::ScrollArea::vertical().show(ui, |ui| {
            let card_w = ui.available_width();

            // Display & Graphics Card
            settings_card(ui, card_w, "Display & Graphics", |ui| {
                egui::Grid::new("gfx_grid")
                    .num_columns(2)
                    .spacing([24.0, 10.0])
                    .min_col_width(220.0)
                    .show(ui, |ui| {
                        ui.label("3D Renderer");
                        changed |= ui.checkbox(&mut self.config.vulkan, "Vulkan (next game launch)").changed();
                        ui.end_row();

                        ui.label(if self.config.adaptive_resolution { "Maximum Internal Resolution" } else { "Internal Resolution" });
                        ui.horizontal(|ui| {
                            changed |= ui
                                .add(
                                    egui::Slider::new(&mut self.config.resolution_scale, 1..=8)
                                        .show_value(false),
                                )
                                .changed();
                            let w = 480 * self.config.resolution_scale;
                            let h = 272 * self.config.resolution_scale;
                            ui.label(
                                egui::RichText::new(format!(
                                    "{}x ({w}×{h})",
                                    self.config.resolution_scale
                                ))
                                .weak(),
                            );
                        });
                        ui.end_row();
                        ui.label("Adaptive Resolution");
                        changed |= ui.checkbox(&mut self.config.adaptive_resolution, "Lower resolution to meet the frame budget").changed();
                        ui.end_row();

                        ui.label("Anti-Aliasing (MSAA, unavailable)");
                        ui.add_enabled_ui(false, |ui| {
                        ui.horizontal(|ui| {
                            for s in [1u32, 2, 4, 8] {
                                let lbl = if s == 1 { "Off".into() } else { format!("{s}x") };
                                changed |= ui
                                    .selectable_value(&mut self.config.msaa_samples, s, lbl)
                                    .changed();
                            }
                        });
                        });
                        ui.end_row();

                        ui.label("Anisotropic Filtering (unavailable)");
                        ui.add_enabled_ui(false, |ui| {
                        ui.horizontal(|ui| {
                            for a in [1u32, 2, 4, 8, 16] {
                                let lbl = if a == 1 { "Off".into() } else { format!("{a}x") };
                                changed |= ui
                                    .selectable_value(&mut self.config.anisotropic_filtering, a, lbl)
                                    .changed();
                            }
                        });
                        });
                        ui.end_row();

                        ui.label("Window Resolution (windowed)");
                        ui.horizontal(|ui| {
                            let mut custom = self.config.window_resolution.is_some();
                            if ui.checkbox(&mut custom, "Custom").changed() {
                                self.config.window_resolution = custom.then_some([960, 540]);
                                changed = true;
                            }
                            if let Some(size) = &mut self.config.window_resolution {
                                changed |= ui.add(egui::DragValue::new(&mut size[0]).range(320..=7680).speed(1)).changed();
                                ui.label("x");
                                changed |= ui.add(egui::DragValue::new(&mut size[1]).range(180..=4320).speed(1)).changed();
                                ui.label("px");
                            }
                        });
                        ui.end_row();

                        ui.label("Frame Rate").on_hover_text(
                            "60, 90, and 120 FPS use frame interpolation for 3D scenes at normal speed. Fast-forward modes speed up gameplay.",
                        );
                        ui.vertical(|ui| {
                            for row in [
                                [FpsTarget::Fps30, FpsTarget::Fps60, FpsTarget::Fps90, FpsTarget::Fps120].as_slice(),
                                &[FpsTarget::Fps144, FpsTarget::Fps165, FpsTarget::Fps180],
                                &[FpsTarget::Uncapped],
                            ] {
                                ui.horizontal(|ui| {
                                    for &target in row {
                                        changed |= ui
                                            .selectable_value(
                                                &mut self.config.fps_target,
                                                target,
                                                target.label(),
                                            )
                                            .changed();
                                    }
                                });
                            }
                        });
                        ui.end_row();

                        ui.label("Aspect Ratio");
                        ui.horizontal(|ui| {
                            changed |= ui
                                .selectable_value(&mut self.config.aspect_ratio, AspectRatio::Native16x9, "16:9")
                                .changed();
                            changed |= ui
                                .selectable_value(&mut self.config.aspect_ratio, AspectRatio::Ultrawide21x9, "21:9 Ultrawide")
                                .changed();
                            changed |= ui
                                .selectable_value(&mut self.config.aspect_ratio, AspectRatio::Stretch, "Stretch")
                                .changed();
                        });
                        ui.end_row();

                        for (label, percent) in [
                            ("Item HUD Size", &mut self.config.item_hud_percent),
                            ("Status HUD Size", &mut self.config.status_hud_percent),
                            ("Buff HUD Size", &mut self.config.buff_hud_percent),
                            ("Map HUD Size", &mut self.config.map_hud_percent),
                            ("Select Box HUD Size", &mut self.config.select_box_hud_percent),
                        ] {
                            ui.label(label);
                            changed |= ui
                                .add(egui::Slider::new(percent, 50..=100).suffix("%"))
                                .on_hover_text("100% restores the original size.")
                                .changed();
                            ui.end_row();
                        }

                        ui.label("Weapon Controls HUD");
                        changed |= ui.checkbox(&mut self.config.weapon_hud, "Show weapon HUD during quests").changed();
                        ui.end_row();
                        ui.label("Weapon HUD Details");
                        ui.add_enabled_ui(self.config.weapon_hud, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                changed |= ui.checkbox(&mut self.config.weapon_hints, "Move hints").changed();
                                changed |= ui.checkbox(&mut self.config.weapon_gauges, "Weapon gauges").changed();
                                changed |= ui.checkbox(&mut self.config.weapon_ammo, "Ammo counters").changed();
                            });
                        });
                        ui.end_row();
                        ui.label("Weapon HUD Size");
                        changed |= ui.add_enabled(self.config.weapon_hud,
                            egui::Slider::new(&mut self.config.weapon_hud_percent, 60..=150).suffix("%")).changed();
                        ui.end_row();
                        ui.label("Weapon HUD Opacity");
                        changed |= ui.add_enabled(self.config.weapon_hud,
                            egui::Slider::new(&mut self.config.weapon_hud_opacity, 20..=100).suffix("%")).changed();
                        ui.end_row();

                        ui.label("Window Mode");
                        ui.horizontal(|ui| {
                            let mut mode = self.config.window_mode();
                            let mut mode_changed = false;
                            mode_changed |= ui.selectable_value(&mut mode, WindowMode::Windowed, "Windowed").changed();
                            mode_changed |= ui.selectable_value(&mut mode, WindowMode::Borderless, "Borderless").changed();
                            mode_changed |= ui.selectable_value(&mut mode, WindowMode::Fullscreen, "Fullscreen").changed();
                            if mode_changed {
                                self.config.window_mode = Some(mode);
                                self.config.fullscreen = mode == WindowMode::Fullscreen;
                                changed = true;
                            }
                        });
                        ui.end_row();

                        ui.label("Display Options");
                        ui.horizontal(|ui| {
                            changed |= ui.checkbox(&mut self.config.vsync, "VSync (restart required)").changed();
                        });
                        ui.end_row();
                    });
            });

            ui.add_space(6.0);

            // Audio Card
            settings_card(ui, card_w, "Audio", |ui| {
                egui::Grid::new("audio_grid")
                    .num_columns(2)
                    .spacing([24.0, 10.0])
                    .min_col_width(220.0)
                    .show(ui, |ui| {
                        ui.label("Master Volume");
                        changed |= volume_slider(ui, &mut self.config.master_volume);
                        ui.end_row();

                        ui.label("BGM Volume");
                        changed |= volume_slider(ui, &mut self.config.bgm_volume);
                        ui.end_row();

                        ui.label("SFX Volume");
                        changed |= volume_slider(ui, &mut self.config.sfx_volume);
                        ui.end_row();
                    });
            });
        });

        if changed {
            let _ = self.config.save();
        }
    }

    #[cfg(not(target_os = "android"))]
    fn ui_controls(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;

        egui::ScrollArea::vertical().show(ui, |ui| {
            let card_w = ui.available_width();

            settings_card(ui, card_w, "Camera & Input Enhancements", |ui| {
                egui::Grid::new("cam_grid")
                    .num_columns(2)
                    .spacing([24.0, 10.0])
                    .min_col_width(220.0)
                    .show(ui, |ui| {
                        ui.label("Mouse Controls");
                        changed |= ui
                            .checkbox(&mut self.config.mouse_camera, "Mouse look, attack and menu clicks")
                            .changed();
                        ui.end_row();
                        ui.label("Mouse Sensitivity");
                        changed |= ui
                            .add(egui::Slider::new(&mut self.config.mouse_sensitivity, 0.01..=0.5)
                                .fixed_decimals(2))
                            .changed();
                        ui.end_row();
                        ui.label("During gameplay");
                        ui.label("Click to capture. Press Esc to release.");
                        ui.end_row();
                        ui.label("In menus");
                        ui.label("Left-click to select, right-click to go back.");
                        ui.end_row();

                        ui.label("Analog Camera");
                        changed |= ui
                            .checkbox(
                                &mut self.config.right_stick_camera,
                                "True Right-Stick Analog Camera",
                            )
                            .changed();
                        ui.end_row();

                        ui.label("Target Lock");
                        changed |= ui
                            .checkbox(
                                &mut self.config.target_camera_lock,
                                "Controller target camera (R3 to cycle, L to center)",
                            )
                            .changed();
                        ui.end_row();

                        ui.label("Tracking");
                        changed |= ui.add_enabled(
                            self.config.target_camera_lock,
                            egui::Checkbox::new(&mut self.config.target_camera_follow, "Follow selected monster"),
                        ).changed();
                        ui.end_row();

                        ui.label("Vertical Axis");
                        changed |= ui
                            .checkbox(
                                &mut self.config.controls.invert_camera_y,
                                "Invert Camera Y-Axis",
                            )
                            .changed();
                        ui.end_row();
                    });
            });

            ui.add_space(6.0);

            settings_card(ui, card_w, "Controller", |ui| {
                changed |= self.config.controller.ui(ui);
            });
            ui.add_space(6.0);
            settings_card(ui, card_w, "Weapon Attack Keys", |ui| {
                let weapons = psp_hle::weapon::Weapon::ALL;
                self.controls_weapon = self.controls_weapon.min(weapons.len() - 1);
                let weapon = weapons[self.controls_weapon];
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Weapon").weak());
                    egui::ComboBox::from_id_salt("pc_controls_weapon")
                        .selected_text(weapon.name())
                        .show_ui(ui, |ui| {
                            for (i, w) in weapons.iter().enumerate() {
                                ui.selectable_value(&mut self.controls_weapon, i, w.name());
                            }
                        });
                    ui.add_space(8.0);
                    ui.selectable_value(&mut self.controls_drawn, true, "Drawn");
                    ui.selectable_value(&mut self.controls_drawn, false, "Sheathed");
                });
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(if self.config.mouse_camera {
                        "Synced with the weapon HUD and your live keyboard + mouse bindings."
                    } else {
                        "Synced with the weapon HUD and your live keyboard bindings."
                    })
                    .small()
                    .weak(),
                );
                ui.add_space(8.0);
                let input = weapon_hud::Input {
                    keys: &self.weapon_keys,
                    device: weapon_hud::KEYBOARD,
                    mouse: self.config.mouse_camera,
                };
                egui::Grid::new("pc_weapon_attack_keys")
                    .num_columns(2)
                    .spacing([18.0, 6.0])
                    .striped(true)
                    .show(ui, |ui| {
                        for (name, mask) in weapon_hud::preview_moves(weapon, self.controls_drawn) {
                            ui.label(name);
                            ui.label(
                                egui::RichText::new(weapon_hud::mask_label(
                                    mask,
                                    weapon_hud::Input {
                                        keys: input.keys,
                                        device: input.device,
                                        mouse: input.mouse,
                                    },
                                    &self.config,
                                ))
                                .monospace()
                                .strong(),
                            );
                            ui.end_row();
                        }
                    });
            });
            ui.add_space(6.0);
            settings_card(ui, card_w, "Keyboard Bindings", |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Click any binding button and press a key to remap.")
                            .weak(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Reset to Defaults").clicked() {
                            self.config.controls = KeyBindings::default();
                            self.refresh_keyboard_bindings();
                            self.rebinding_action = None;
                            changed = true;
                        }
                    });
                });
                ui.add_space(8.0);

                let keys: Vec<(String, String)> = self
                    .config
                    .controls
                    .bindings
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();

                egui::Grid::new("keybind_grid")
                    .num_columns(2)
                    .spacing([24.0, 6.0])
                    .min_col_width(220.0)
                    .show(ui, |ui| {
                        for (action, bound) in keys {
                            ui.label(&action);
                            let is_listening = self.rebinding_action.as_deref() == Some(&action);
                            let btn_text = if is_listening {
                                "Press any key..."
                            } else {
                                bound.as_str()
                            };
                            if ui
                                .add_sized([160.0, 26.0], egui::Button::new(btn_text))
                                .clicked()
                            {
                                self.rebinding_action = Some(action);
                            }
                            ui.end_row();
                        }
                    });
            });
        });

        if changed {
            let _ = self.config.save();
        }
    }

    #[cfg(not(target_os = "android"))]
    fn ui_mods(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;

        egui::ScrollArea::vertical().show(ui, |ui| {
            let card_w = ui.available_width();

            settings_card(ui, card_w, "Mods & Patches", |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "Drop mod folders into ./{}/ — mounted virtually without modifying your ISO.",
                            mods::mods_dir().display()
                        ))
                        .weak(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Refresh ./mods").clicked() {
                            self.mods_list = mods::scan_mods();
                        }
                    });
                });
                ui.add_space(8.0);

                if self.mods_list.is_empty() {
                    ui.label(egui::RichText::new("No mods found in ./mods.").weak());
                    return;
                }

                egui::Grid::new("mods_grid")
                    .num_columns(3)
                    .spacing([20.0, 8.0])
                    .min_col_width(140.0)
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new("Mod").strong());
                        ui.label(egui::RichText::new("Author / Version").strong());
                        ui.label(egui::RichText::new("Files").strong());
                        ui.end_row();

                        for m in &self.mods_list {
                            let mut enabled = self.config.enabled_mods.contains(&m.id);
                            let tooltip = if m.description.is_empty() {
                                m.path.display().to_string()
                            } else {
                                format!("{}\n{}", m.description, m.path.display())
                            };
                            if ui
                                .checkbox(&mut enabled, &m.name)
                                .on_hover_text(tooltip)
                                .changed()
                            {
                                if enabled {
                                    if !self.config.enabled_mods.contains(&m.id) {
                                        self.config.enabled_mods.push(m.id.clone());
                                    }
                                } else {
                                    self.config.enabled_mods.retain(|id| id != &m.id);
                                }
                                changed = true;
                            }
                            ui.label(
                                egui::RichText::new(format!("v{} • {}", m.version, m.author))
                                    .weak(),
                            );
                            ui.label(format!("{} files", m.file_count));
                            ui.end_row();
                        }
                    });
            });
        });

        if changed {
            let _ = self.config.save();
        }
    }

    #[cfg(not(target_os = "android"))]
    fn ui_saves(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            let card_w = ui.available_width();

            settings_card(ui, card_w, "Save Data Manager", |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Import PSP/PPSSPP Save Folder...").clicked() {
                        if let Some(folder) = rfd::FileDialog::new()
                            .set_title("Select a PSP SAVEDATA slot folder (e.g. ULJM05800)")
                            .pick_folder()
                        {
                            match saves::import_save_folder(&folder) {
                                Ok(dest) => {
                                    self.save_slots = saves::scan_saves();
                                    self.status_msg =
                                        Some(format!("Imported save to {}", dest.display()));
                                }
                                Err(e) => {
                                    self.error_msg = Some(format!("Save import failed: {e}"));
                                }
                            }
                        }
                    }
                    if ui.button("Backup All Saves").clicked() {
                        match saves::backup_all_saves() {
                            Ok(dest) => {
                                self.status_msg =
                                    Some(format!("Backed up saves to {}", dest.display()));
                            }
                            Err(e) => {
                                self.error_msg = Some(format!("Backup failed: {e}"));
                            }
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Refresh").clicked() {
                            self.save_slots = saves::scan_saves();
                        }
                    });
                });
                ui.add_space(8.0);

                if self.save_slots.is_empty() {
                    ui.label(egui::RichText::new("No save slots found in ./savedata.").weak());
                    return;
                }

                let slots = self.save_slots.clone();
                egui::Grid::new("saves_grid")
                    .num_columns(4)
                    .spacing([20.0, 8.0])
                    .min_col_width(110.0)
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new("Slot").strong());
                        ui.label(egui::RichText::new("Size").strong());
                        ui.label(egui::RichText::new("Status").strong());
                        ui.label(egui::RichText::new("Action").strong());
                        ui.end_row();

                        for slot in slots {
                            ui.label(egui::RichText::new(&slot.folder_name).strong());
                            ui.label(format!("{:.1} KB", slot.size_bytes as f64 / 1024.0));
                            if slot.has_sfo {
                                ui.colored_label(egui::Color32::LIGHT_GREEN, "PARAM.SFO OK");
                            } else {
                                ui.label(egui::RichText::new("No SFO").weak());
                            }
                            if ui.button("Export...").clicked() {
                                if let Some(dest) = rfd::FileDialog::new()
                                    .set_title("Select destination SAVEDATA folder")
                                    .pick_folder()
                                {
                                    match saves::export_save_folder(&slot, &dest) {
                                        Ok(p) => {
                                            self.status_msg =
                                                Some(format!("Exported to {}", p.display()));
                                        }
                                        Err(e) => {
                                            self.error_msg = Some(format!("Export failed: {e}"));
                                        }
                                    }
                                }
                            }
                            ui.end_row();
                        }
                    });
            });
        });
    }

    fn ui_online(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;

        egui::ScrollArea::vertical().show(ui, |ui| {
            let card_w = ui.available_width();

            settings_card(ui, card_w, "Online / Ad-Hoc Multiplayer", |ui| {
                egui::Grid::new("adhoc_grid")
                    .num_columns(2)
                    .spacing([24.0, 10.0])
                    .min_col_width(220.0)
                    .show(ui, |ui| {
                        ui.label("Ad-Hoc Networking");
                        changed |= ui
                            .checkbox(
                                &mut self.config.adhoc.enabled,
                                "Enable Ad-Hoc Networking (Gathering Hall)",
                            )
                            .changed();
                        ui.end_row();

                        ui.label("Hunter Nickname");
                        changed |= ui
                            .text_edit_singleline(&mut self.config.adhoc.hunter_nickname)
                            .changed();
                        ui.end_row();

                        ui.label("Relay / Server Host");
                        changed |= ui
                            .text_edit_singleline(&mut self.config.adhoc.relay_host)
                            .changed();
                        ui.end_row();

                        ui.label("Relay Port");
                        let mut port_val = self.config.adhoc.relay_port as i32;
                        if ui
                            .add(egui::DragValue::new(&mut port_val).range(1..=65535))
                            .changed()
                        {
                            self.config.adhoc.relay_port = port_val as u16;
                            changed = true;
                        }
                        ui.end_row();

                        ui.label("Mod & Quest Sync");
                        changed |= ui
                            .checkbox(
                                &mut self.config.adhoc.auto_sync_mods,
                                "Verify matching mod/quest list when joining friends",
                            )
                            .changed();
                        ui.end_row();
                    });
            });
        });

        if changed {
            let _ = self.config.save();
        }
    }

    fn inspect_elf(&mut self, elf_path: PathBuf) {
        match fs::read(&elf_path) {
            Ok(bytes) => match PspElf::parse(&bytes) {
                Ok(elf) => {
                    let mod_name = elf
                        .module_info
                        .as_ref()
                        .map(|m| m.name.as_str())
                        .unwrap_or("?");
                    self.log(
                        "INFO",
                        format!(
                            "ELF '{}' entry=0x{:08X}, {} sections, {} import stubs",
                            mod_name,
                            elf.e_entry,
                            elf.sections.len(),
                            elf.imports.len()
                        ),
                    );
                    for imp in &elf.imports {
                        let known: Vec<String> = imp
                            .nids
                            .iter()
                            .take(4)
                            .map(|&n| format!("0x{n:08X}({})", nid_name(n)))
                            .collect();
                        self.log(
                            "INFO",
                            format!(
                                "  Import {} ({} NIDs): {}",
                                imp.library,
                                imp.nids.len(),
                                known.join(", ")
                            ),
                        );
                    }
                    if let Some(off) = elf.vaddr_to_offset(elf.e_entry) {
                        let slice = &elf.raw()[off..elf.raw().len().min(off + 64)];
                        let lifted = allegrex::lifter::lift_function(
                            "entry_preview",
                            elf.e_entry,
                            slice,
                        );
                        self.log("INFO", format!("Lifted entry preview:\n{lifted}"));
                    }
                    let mut mem = PspMemory::new();
                    mem.load_elf(&elf);
                    let mut cpu = CpuState::new();
cpu.logging_enabled = false;
                    cpu.pc = elf.e_entry;
                    self.log("INFO", format!("Loaded ELF into PspMemory (SP=0x{:08X}, PC=0x{:08X})", cpu.gpr[29], cpu.pc));
                }
                Err(e) => {
                    self.log("ERROR", format!("ELF parse error: {e}"));
                }
            },
            Err(e) => {
                self.log("ERROR", format!("Failed to read {}: {e}", elf_path.display()));
            }
        }
    }

    fn ui_recomp_lab(&mut self, ui: &mut egui::Ui) {
        let card_w = ui.available_width();
        let mut clear_logs = false;
        let mut copy_logs = false;

        egui::ScrollArea::vertical().show(ui, |ui| {
            // Dev Logs Card (always visible)
            settings_card(ui, card_w, "Dev Logs", |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{} log entries", self.dev_logs.len())).weak(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Clear").clicked() {
                            clear_logs = true;
                        }
                        if ui.button("Copy All").clicked() {
                            copy_logs = true;
                        }
                        if ui.button("Inspect Decrypted ELF...").clicked() {
                            #[cfg(target_os = "android")]
                            platform::request(platform::ELF,ui.ctx());
                            #[cfg(not(target_os = "android"))]
                            if let Some(elf_path) = rfd::FileDialog::new()
                                .add_filter("PSP Decrypted ELF / PRX", &["bin", "BIN", "elf", "ELF", "prx", "PRX"])
                                .set_title("Select Decrypted EBOOT.BIN / ELF")
                                .pick_file()
                            {
                                self.inspect_elf(elf_path);
                            }
                        }
                    });
                });
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .id_salt("dev_logs_scroll")
                    .max_height(130.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in &self.dev_logs {
                            let color = if line.starts_with("[ERROR]") {
                                egui::Color32::LIGHT_RED
                            } else if line.starts_with("[WARN]") {
                                egui::Color32::YELLOW
                            } else {
                                egui::Color32::from_rgb(195, 205, 220)
                            };
                            ui.label(egui::RichText::new(line).monospace().small().color(color));
                        }
                    });
            });

            if clear_logs {
                self.dev_logs.clear();
            }
            if copy_logs {
                ui.ctx().copy_text(self.dev_logs.join("\n"));
                self.status_msg = Some("Copied dev logs to clipboard".into());
            }

            let Some(ref disc) = self.disc else {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(
                        "Load an ISO/CSO to inspect EBOOT.BIN, PRX modules, and ISO9660 entries.",
                    )
                    .weak(),
                );
                return;
            };

            ui.add_space(6.0);

            settings_card(ui, card_w, "Executable & Archive Inspection", |ui| {
                if let Some(ref eboot) = disc.eboot {
                    let fmt_str = match &eboot.format {
                        EbootFormat::EncryptedPsp => {
                            "Encrypted ~PSP (needs Kirk decryption for static lifting)".to_string()
                        }
                        EbootFormat::DecryptedElf {
                            e_type,
                            e_machine,
                            e_entry,
                            phnum,
                            shnum,
                        } => format!(
                            "Decrypted ELF (type=0x{e_type:04X}, machine=0x{e_machine:04X}, entry=0x{e_entry:08X}, ph={phnum}, sh={shnum})"
                        ),
                        EbootFormat::Unknown(m) => format!("Unknown magic: {:02X?}", m),
                    };
                    ui.label(format!("EBOOT.BIN: {} bytes — {}", eboot.size_bytes, fmt_str));
                } else {
                    ui.label("EBOOT.BIN: Not found");
                }

                ui.label(format!(
                    "BOOT.BIN: {}",
                    if disc.has_boot_bin { "Present" } else { "Not present" }
                ));

                if let Some(data_sz) = disc.data_bin_size {
                    ui.label(format!(
                        "USRDIR/DATA.BIN: {:.2} MB ({data_sz} bytes)",
                        data_sz as f64 / (1024.0 * 1024.0)
                    ));
                }

                ui.label(format!(
                    "PRX modules: {} | Total ISO files: {}",
                    disc.prx_files.len(),
                    disc.total_files
                ));
            });

            ui.add_space(6.0);

            settings_card(ui, card_w, "ISO9660 File Tree", |ui| {
                ui.horizontal(|ui| {
                    ui.label("Filter files:");
                    ui.text_edit_singleline(&mut self.lab_filter);
                });
                ui.add_space(4.0);

                let filter = self.lab_filter.to_ascii_uppercase();
                egui::ScrollArea::vertical()
                    .id_salt("iso_tree_scroll")
                    .max_height(200.0)
                    .show(ui, |ui| {
                        for entry in &self.iso_entries {
                            if !filter.is_empty()
                                && !entry.path.to_ascii_uppercase().contains(&filter)
                            {
                                continue;
                            }
                            let kind = if entry.is_dir { "[DIR]" } else { "[FILE]" };
                            ui.label(
                                egui::RichText::new(format!(
                                    "{kind} {} ({} bytes, LBA {})",
                                    entry.path, entry.size, entry.lba
                                ))
                                .monospace()
                                .small(),
                            );
                        }
                    });
            });
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoundKey {
    Key(egui::Key),
    Shift,
    Ctrl,
    Alt,
}

impl BoundKey {
    fn parse(name: &str) -> Option<Self> {
        let trimmed = name.trim();
        if trimmed.eq_ignore_ascii_case("Shift")
            || trimmed.eq_ignore_ascii_case("LShift")
            || trimmed.eq_ignore_ascii_case("RShift")
        {
            return Some(Self::Shift);
        }
        if trimmed.eq_ignore_ascii_case("Ctrl")
            || trimmed.eq_ignore_ascii_case("Control")
            || trimmed.eq_ignore_ascii_case("LCtrl")
            || trimmed.eq_ignore_ascii_case("RCtrl")
        {
            return Some(Self::Ctrl);
        }
        if trimmed.eq_ignore_ascii_case("Alt")
            || trimmed.eq_ignore_ascii_case("LAlt")
            || trimmed.eq_ignore_ascii_case("RAlt")
        {
            return Some(Self::Alt);
        }
        if let Some(key) = egui::Key::from_name(trimmed) {
            return Some(Self::Key(key));
        }
        egui::Key::ALL
            .iter()
            .copied()
            .find(|k| format!("{k:?}").eq_ignore_ascii_case(trimmed))
            .map(Self::Key)
    }

    #[inline]
    fn is_down(self, i: &egui::InputState) -> bool {
        match self {
            Self::Key(k) => i.key_down(k),
            Self::Shift => i.modifiers.shift,
            Self::Ctrl => i.modifiers.ctrl,
            Self::Alt => i.modifiers.alt,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct ResolvedKeyBindings {
    cross: Option<BoundKey>,
    circle: Option<BoundKey>,
    square: Option<BoundKey>,
    triangle: Option<BoundKey>,
    l_trigger: Option<BoundKey>,
    r_trigger: Option<BoundKey>,
    start: Option<BoundKey>,
    select: Option<BoundKey>,
    dpad_up: Option<BoundKey>,
    dpad_down: Option<BoundKey>,
    dpad_left: Option<BoundKey>,
    dpad_right: Option<BoundKey>,
    move_up: Option<BoundKey>,
    move_down: Option<BoundKey>,
    move_left: Option<BoundKey>,
    move_right: Option<BoundKey>,
}

impl ResolvedKeyBindings {
    fn keyboard_prompts(&self) -> psp_hle::ge::KeyboardPrompts {
        let label = |binding| -> String {
            use egui::Key;
            match binding {
                Some(BoundKey::Shift) => "Shift",
                Some(BoundKey::Ctrl) => "Ctrl",
                Some(BoundKey::Alt) => "Alt",
                Some(BoundKey::Key(key)) => match key {
                    Key::ArrowUp => "↑",
                    Key::ArrowLeft => "←",
                    Key::ArrowDown => "↓",
                    Key::ArrowRight => "→",
                    Key::Escape => "Esc",
                    Key::Backspace => "Bksp",
                    Key::Insert => "Ins",
                    Key::Delete => "Del",
                    Key::PageUp => "PgUp",
                    Key::PageDown => "PgDn",
                    key => key.symbol_or_name(),
                },
                None => "—",
            }
            .into()
        };
        psp_hle::ge::KeyboardPrompts {
            circle: label(self.circle),
            cross: label(self.cross),
            triangle: label(self.triangle),
            square: label(self.square),
            left_trigger: label(self.l_trigger),
            right_trigger: label(self.r_trigger),
            start: label(self.start),
            select: label(self.select),
            movement: [
                self.move_up,
                self.move_left,
                self.move_down,
                self.move_right,
            ]
            .map(label),
            dpad: [
                self.dpad_up,
                self.dpad_left,
                self.dpad_down,
                self.dpad_right,
            ]
            .map(label),
        }
    }

    fn from_config(controls: &KeyBindings) -> Self {
        let resolve = |action: &str| {
            controls
                .bindings
                .get(action)
                .and_then(|name| BoundKey::parse(name))
        };
        Self {
            cross: resolve("Cross (Evade / Confirm)"),
            circle: resolve("Circle (Gather / Cancel)"),
            square: resolve("Square (Use Item / Sheathe)"),
            triangle: resolve("Triangle (Attack)"),
            l_trigger: resolve("L Trigger (Camera Reset / Target)"),
            r_trigger: resolve("R Trigger (Sprint / Guard)"),
            start: resolve("Start (Menu)"),
            select: resolve("Select (Kick / Gesture)"),
            dpad_up: resolve("Camera Up (D-Pad Up)"),
            dpad_down: resolve("Camera Down (D-Pad Down)"),
            dpad_left: resolve("Camera Left (D-Pad Left)"),
            dpad_right: resolve("Camera Right (D-Pad Right)"),
            move_up: resolve("Move Up"),
            move_down: resolve("Move Down"),
            move_left: resolve("Move Left"),
            move_right: resolve("Move Right"),
        }
    }
}

const TITLE_MENU_ROW_ADDR: u32 = 0x09F4_FB80;

fn detect_title_menu(pixels: &[egui::Color32], width: usize, scale: usize) -> bool {
    let is_parchment = |px: usize, py: usize| -> bool {
        let idx = (py * scale) * width + (px * scale);
        pixels
            .get(idx)
            .is_some_and(|c| c.r() > 170 && c.g() > 140 && c.b() > 110)
    };
    let is_gold_corner = |px: usize, py: usize| -> bool {
        let idx = (py * scale) * width + (px * scale);
        pixels
            .get(idx)
            .is_some_and(|c| c.r() > 80 && c.g() > 50 && c.b() < 55)
    };
    if !(is_parchment(240, 48)
        && is_parchment(240, 220)
        && is_gold_corner(12, 12)
        && is_gold_corner(468, 12))
    {
        return false;
    }
    [68usize, 106, 142, 178].into_iter().all(|py| {
        let row_offset = (py * scale) * width;
        let label_pixels = (80usize..200)
            .filter(|&px| {
                pixels
                    .get(row_offset + px * scale)
                    .is_some_and(|c| c.r() < 140 && c.g() < 120 && c.b() < 100)
            })
            .count();
        // Menu labels are dark text on parchment. A modal can cover the whole row.
        (5..=60).contains(&label_pixels)
    })
}

#[cfg(not(target_os = "android"))]
fn poll_input_to_cpu(
    ctx: &egui::Context,
    bindings: &ResolvedKeyBindings,
    config: &LauncherConfig,
    gilrs: Option<&mut Gilrs>,
    shared: &RuntimeShared,
) -> u32 {
    // PSP SceCtrlButtons bitmasks
    const PSP_SELECT: u32 = 0x0000_0001;
    const PSP_START: u32 = 0x0000_0008;
    const PSP_UP: u32 = 0x0000_0010;
    const PSP_RIGHT: u32 = 0x0000_0020;
    const PSP_DOWN: u32 = 0x0000_0040;
    const PSP_LEFT: u32 = 0x0000_0080;
    const PSP_L: u32 = 0x0000_0100;
    const PSP_R: u32 = 0x0000_0200;
    const PSP_TRIANGLE: u32 = 0x0000_1000;
    const PSP_CIRCLE: u32 = 0x0000_2000;
    const PSP_CROSS: u32 = 0x0000_4000;
    const PSP_SQUARE: u32 = 0x0000_8000;

    let mut buttons = 0u32;
    let mut tap_buttons = 0u32;
    let mut lx = 128i32;
    let mut ly = 128i32;

    // 1. Zero-allocation keyboard polling from pre-resolved bindings + rising-edge tap capture
    ctx.input(|i| {
        let down = |k: Option<BoundKey>| k.is_some_and(|b| b.is_down(i));
        if down(bindings.cross) {
            buttons |= PSP_CROSS;
        }
        if down(bindings.circle) {
            buttons |= PSP_CIRCLE;
        }
        if down(bindings.square) {
            buttons |= PSP_SQUARE;
        }
        if down(bindings.triangle) {
            buttons |= PSP_TRIANGLE;
        }
        if down(bindings.l_trigger) {
            buttons |= PSP_L;
        }
        if down(bindings.r_trigger) {
            buttons |= PSP_R;
        }
        if down(bindings.start) {
            buttons |= PSP_START;
        }
        if down(bindings.select) {
            buttons |= PSP_SELECT;
        }
        if down(bindings.dpad_up) {
            buttons |= PSP_UP;
        }
        if down(bindings.dpad_down) {
            buttons |= PSP_DOWN;
        }
        if down(bindings.dpad_left) {
            buttons |= PSP_LEFT;
        }
        if down(bindings.dpad_right) {
            buttons |= PSP_RIGHT;
        }

        for ev in &i.events {
            if let egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                ..
            } = ev
            {
                let match_key = |b: Option<BoundKey>| b == Some(BoundKey::Key(*key));
                if match_key(bindings.cross) {
                    tap_buttons |= PSP_CROSS;
                }
                if match_key(bindings.circle) {
                    tap_buttons |= PSP_CIRCLE;
                }
                if match_key(bindings.square) {
                    tap_buttons |= PSP_SQUARE;
                }
                if match_key(bindings.triangle) {
                    tap_buttons |= PSP_TRIANGLE;
                }
                if match_key(bindings.l_trigger) {
                    tap_buttons |= PSP_L;
                }
                if match_key(bindings.r_trigger) {
                    tap_buttons |= PSP_R;
                }
                if match_key(bindings.start) {
                    tap_buttons |= PSP_START;
                }
                if match_key(bindings.select) {
                    tap_buttons |= PSP_SELECT;
                }
                if match_key(bindings.dpad_up) {
                    tap_buttons |= PSP_UP;
                }
                if match_key(bindings.dpad_down) {
                    tap_buttons |= PSP_DOWN;
                }
                if match_key(bindings.dpad_left) {
                    tap_buttons |= PSP_LEFT;
                }
                if match_key(bindings.dpad_right) {
                    tap_buttons |= PSP_RIGHT;
                }
            }
        }

        let dx = i32::from(down(bindings.move_right)) - i32::from(down(bindings.move_left));
        let dy = i32::from(down(bindings.move_down)) - i32::from(down(bindings.move_up));
        if dx != 0 {
            lx = 128 + dx * 127;
        }
        if dy != 0 {
            ly = 128 + dy * 127;
        }
    });
    let pad = gilrs.and_then(|g| controller::poll(g, config, ctx.input(|i| i.focused)));
    *shared.stick_velocity.lock().unwrap() = pad.as_ref().and_then(|p| p.velocity);
    let keyboard = ctx.input(|i| {
        i.pointer.motion().unwrap_or_default().length_sq() > 0.
            || i.pointer.delta().length_sq() > 0.
            || i.events.iter().any(|e| matches!(e,
                egui::Event::Key { pressed: true, .. }
                | egui::Event::PointerButton { pressed: true, .. }
                | egui::Event::MouseWheel { .. }
            ))
    });
    if keyboard || pad.is_none() {
        shared.prompt_device.store(weapon_hud::KEYBOARD, Ordering::Relaxed);
    }
    if let Some(pad) = pad {
        if let Some(family) = pad.family.filter(|_| !keyboard) {
            shared.prompt_device.store(family, Ordering::Relaxed);
        }
        if pad.cycle_target && !keyboard && config.target_camera_lock {
            let mut hud = shared.targets.lock().unwrap();
            hud.enabled = true;
            hud.command = Some(targeting::Command::Cycle);
        }
        buttons |= pad.buttons;
        tap_buttons |= pad.taps;
        let [x,y] = pad.movement;
        if x != 0. { lx = (128. + x * 127.).round() as i32; }
        if y != 0. { ly = (128. + y * 127.).round() as i32; }
    }
    if tap_buttons != 0 {
        shared.pending_tap_buttons.fetch_or(tap_buttons, Ordering::Relaxed);
    }

    shared.ctrl_lx.store(lx as u8, Ordering::Relaxed);
    shared.ctrl_ly.store(ly as u8, Ordering::Relaxed);
    buttons
}

fn settings_card(ui: &mut egui::Ui, width: f32, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style())
        .fill(egui::Color32::from_rgb(24, 27, 34))
        .corner_radius(10.0)
        .inner_margin(16.0)
        .show(ui, |ui| {
            ui.set_width((width - 34.0).max(200.0));
            ui.vertical(|ui| {
                ui.heading(title);
                ui.add_space(4.0);
                ui.separator();
                ui.add_space(6.0);
                body(ui);
            });
        });
}

fn volume_slider(ui: &mut egui::Ui, val: &mut f32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        changed = ui
            .add(egui::Slider::new(val, 0.0..=1.0).show_value(false))
            .changed();
        ui.label(egui::RichText::new(format!("{:.0}%", *val * 100.0)).weak());
    });
    changed
}

fn format_duration(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    format!("{h:02}h {m:02}m {s:02}s")
}

fn pill_badge(ui: &mut egui::Ui, text: &str, bg: egui::Color32) {
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = egui::vec2(7.0, 2.0);
        ui.add(
            egui::Button::new(
                egui::RichText::new(text)
                    .small()
                    .strong()
                    .color(egui::Color32::from_rgb(230, 234, 240)),
            )
            .fill(bg)
            .stroke(egui::Stroke::NONE)
            .corner_radius(4.0)
            .sense(egui::Sense::hover()),
        );
    });
}

fn decode_png_texture(
    ctx: &egui::Context,
    name: &str,
    bytes: &[u8],
) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color_image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some(ctx.load_texture(name, color_image, egui::TextureOptions::LINEAR))
}

fn decode_texture_image(bytes: &[u8]) -> Option<(u32, u32, Vec<u32>)> {
    let rgba = image::load_from_memory(bytes).ok()?.to_rgba8();
    let w = rgba.width();
    let h = rgba.height();
    let pixels = rgba
        .as_raw()
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    Some((w, h, pixels))
}

fn encode_texture_png(path: &std::path::Path, width: u32, height: u32, pixels: &[u32]) -> bool {
    let mut raw = Vec::with_capacity(pixels.len() * 4);
    for &p in pixels {
        raw.extend_from_slice(&p.to_le_bytes());
    }
    image::RgbaImage::from_raw(width, height, raw).is_some_and(|img| img.save(path).is_ok())
}

#[cfg(not(target_os = "android"))]
fn main() -> eframe::Result<()> {
    let vsync = LauncherConfig::load().vsync;
    let mut options = eframe::NativeOptions {
        vsync,
        renderer: eframe::Renderer::Glow,
        centered: true,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([890.0, 550.0])
            .with_resizable(false)
            .with_drag_and_drop(true),
        ..Default::default()
    };
    match psp_hle::ge::VulkanDevice::new() {
        Ok(vulkan) => {
            options.renderer = eframe::Renderer::Wgpu;
            options.wgpu_options.wgpu_setup =
                egui_wgpu::WgpuSetup::Existing(egui_wgpu::WgpuSetupExisting {
                    instance: vulkan.instance,
                    adapter: vulkan.adapter,
                    device: vulkan.device,
                    queue: vulkan.queue,
                });
            options.wgpu_options.present_mode = if vsync {
                egui_wgpu::wgpu::PresentMode::AutoVsync
            } else {
                egui_wgpu::wgpu::PresentMode::AutoNoVsync
            };
        }
        Err(error) => eprintln!("Vulkan window unavailable, using OpenGL: {error}"),
    }

    eframe::run_native(
        "MHP3rd Unite — Launcher",
        options,
        Box::new(|cc| Ok(Box::new(LauncherApp::new(cc)))),
    )
}

#[cfg(test)]
mod tests {
    use super::{
        poll_input_to_cpu, BoundKey, KeyBindings, KeyboardTaps, ResolvedKeyBindings, RuntimeShared,
    };
    use eframe::egui;

    #[test]
    fn only_idle_vblanks_after_a_render_can_lend_time() {
        use super::{WorkerPacing, GUEST_VBLANK};
        use std::time::{Duration, Instant};
        let mut pacing = WorkerPacing::default();
        let start = Instant::now();
        let due = start + GUEST_VBLANK;
        assert_eq!(pacing.wake_at(start, due, true, false), due);
        assert_eq!(pacing.wake_at(start, due, false, true), due);
        let early = pacing.wake_at(start, due, true, false);
        assert_eq!(due - early, Duration::from_millis(3));
        let ready = due + Duration::from_millis(5);
        assert_eq!(pacing.publish_at(ready, start, due), ready + (due - early));
        let target = due + GUEST_VBLANK;
        assert_eq!(pacing.publish_at(target - Duration::from_millis(1), start, due), target);
        assert!(pacing.publish_at(target + GUEST_VBLANK, start, due) <= target);
        assert_eq!(pacing.wake_at(start, due, true, false), due);
        pacing.wake_at(start, due, false, true);
        assert_eq!(pacing.wake_at(due, due, true, false), due);
    }

    #[test]
    fn hidden_clear_lookahead_is_bounded_and_preserves_the_game_clock() {
        use std::time::{Duration, Instant};
        let mut pacing = super::WorkerPacing::default();
        let tick = Duration::from_micros(16_667);
        let start = Instant::now();
        assert!(!pacing.defer_clear(false));
        assert_eq!(pacing.resume_deadline(false, false, start), None);
        assert!(pacing.defer_clear(true));
        assert_eq!(pacing.resume_deadline(true, false, start + tick), None);
        assert!(pacing.defer_clear(true));
        let due = start + tick * 2;
        assert_eq!(pacing.resume_deadline(false, false, due), Some(due));
        assert_eq!(pacing.resume_deadline(false, true, due), None);
        assert!(!pacing.defer_clear(true));
        assert_eq!(pacing.resume_deadline(false, false, due), None);
    }

    #[test]
    fn gpu_publication_holds_clear_only_buffers_and_skips_duplicate_targets() {
        use super::{frame_changed, VulkanFrameStatus};
        use std::time::Duration;
        let fresh = Duration::from_millis(17);
        assert!(!frame_changed(
            VulkanFrameStatus::Clearing,
            Some(10),
            true,
            true,
            true,
            fresh
        ));
        assert!(!frame_changed(
            VulkanFrameStatus::Ready(10),
            Some(10),
            true,
            false,
            true,
            fresh
        ));
        assert!(frame_changed(
            VulkanFrameStatus::Ready(11),
            Some(10),
            true,
            false,
            true,
            fresh
        ));
        assert!(frame_changed(
            VulkanFrameStatus::Clearing,
            Some(10),
            true,
            true,
            true,
            Duration::from_millis(55)
        ));
        assert!(!super::LauncherConfig::default().adaptive_resolution);
    }
    #[test]
    fn resolution_scales_down_for_slow_3d_and_recovers_in_menus() {
        use std::time::Duration;

        let mut resolution = super::RenderResolution::default();
        let budget = Duration::from_millis(16);
        let slow = Duration::from_millis(30);
        assert_eq!(resolution.scale(4), 4);
        for _ in 0..5 {
            resolution.observe(slow, budget, true);
        }
        assert_eq!(resolution.scale(4), 4);
        resolution.observe(slow, budget, true);
        assert_eq!(resolution.scale(4), 2);
        for _ in 0..149 {
            resolution.observe(budget, budget, false);
        }
        assert_eq!(resolution.scale(4), 4);
    }

    #[test]
    fn resolution_uses_the_selected_frame_rate_budget() {
        use std::time::Duration;

        assert_eq!(
            super::LauncherConfig::default().fps_target,
            super::FpsTarget::Fps60
        );

        for (target, work_ms, expected) in [
            (super::FpsTarget::Fps30, 22, 1),
            (super::FpsTarget::Fps60, 22, 1),
            (super::FpsTarget::Fps60, 12, 2),
            (super::FpsTarget::Fps90, 12, 2),
            (super::FpsTarget::Fps120, 12, 2),
            (super::FpsTarget::Fps144, 12, 1),
            (super::FpsTarget::Fps165, 12, 1),
            (super::FpsTarget::Fps180, 12, 1),
        ] {
            let mut resolution = super::RenderResolution::default();
            resolution.scale(2);
            let budget = Duration::from_micros(target.emulation_interval_us());
            for _ in 0..12 {
                resolution.observe(Duration::from_millis(work_ms), budget, true);
            }
            assert_eq!(resolution.scale(2), expected, "{target:?}");
        }
    }

    #[test]
    fn lowering_the_fps_target_retries_a_higher_resolution() {
        use std::time::Duration;

        let mut resolution = super::RenderResolution::default();
        resolution.scale(2);
        for _ in 0..6 {
            resolution.observe(Duration::from_millis(22), Duration::from_millis(16), true);
        }
        assert_eq!(resolution.scale(2), 1);
        resolution.observe(Duration::from_millis(10), Duration::from_millis(33), true);
        assert_eq!(resolution.scale(2), 2);
    }

    #[test]
    fn movie_refresh_inserts_one_midpoint_per_source_picture() {
        let mut previous = Vec::new();
        let mut picture = [egui::Color32::BLACK];
        super::blend_movie_picture(&mut previous, &mut picture);
        assert_eq!(picture, [egui::Color32::BLACK]);

        let next = egui::Color32::from_rgb(30, 100, 254);
        picture[0] = next;
        super::blend_movie_picture(&mut previous, &mut picture);
        assert_eq!(picture, [egui::Color32::from_rgb(15, 50, 127)]);
        picture[0] = next;
        super::blend_movie_picture(&mut previous, &mut picture);
        assert_eq!(picture, [next]);
    }

    #[test]
    fn modal_overlay_is_not_classified_as_the_title_menu() {
        let parchment = egui::Color32::from_rgb(208, 188, 160);
        let dark = egui::Color32::from_rgb(48, 48, 40);
        let gold = egui::Color32::from_rgb(120, 84, 32);
        let mut pixels = vec![parchment; 480 * 272];
        pixels[12 * 480 + 12] = gold;
        pixels[12 * 480 + 468] = gold;
        for y in [68, 106, 142, 178] {
            pixels[y * 480 + 80..y * 480 + 100].fill(dark);
        }
        assert!(super::detect_title_menu(&pixels, 480, 1));

        for y in 58..217 {
            pixels[y * 480 + 15..y * 480 + 465].fill(dark);
        }
        assert!(!super::detect_title_menu(&pixels, 480, 1));
    }

    #[test]
    fn quick_arrow_taps_reach_the_game_for_three_frames() {
        let ctx = egui::Context::default();
        let shared = RuntimeShared::new(true, 4, 0);
        let bindings = ResolvedKeyBindings::from_config(&KeyBindings::default());
        let mut taps = KeyboardTaps::default();

        for (key, button) in [
            (egui::Key::ArrowLeft, 0x80),
            (egui::Key::ArrowRight, 0x20),
            (egui::Key::ArrowUp, 0x10),
            (egui::Key::ArrowDown, 0x40),
        ] {
            let events = [true, false].map(|pressed| egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = ctx.run(
                egui::RawInput {
                    events: events.into(),
                    ..Default::default()
                },
                |ctx| assert_eq!(poll_input_to_cpu(ctx, &bindings, &super::LauncherConfig::default(), None, &shared), 0),
            );

            for _ in 0..3 {
                assert_eq!(taps.buttons_for_frame(&shared, false), button);
            }
            assert_eq!(taps.buttons_for_frame(&shared, false), 0);
        }
    }

    #[test]
    fn opening_name_entry_discards_buffered_gameplay_keys() {
        use std::sync::atomic::Ordering;

        let shared = RuntimeShared::new(true, 4, 0);
        let mut taps = KeyboardTaps::default();
        shared.pending_tap_buttons.store(0x2000, Ordering::Relaxed);
        assert_eq!(taps.buttons_for_frame(&shared, false), 0x2000);
        shared.pending_tap_buttons.store(0x80, Ordering::Relaxed);
        assert_eq!(taps.buttons_for_frame(&shared, true), 0);
        assert_eq!(taps.buttons_for_frame(&shared, false), 0);
    }

    #[test]
    fn keyboard_prompts_use_the_same_remapped_keys_as_input() {
        let mut controls = KeyBindings::default();
        controls
            .bindings
            .insert("L Trigger (Camera Reset / Target)".into(), "Tab".into());
        controls
            .bindings
            .insert("Triangle (Attack)".into(), "K".into());
        controls.bindings.insert("Move Up".into(), "I".into());
        controls
            .bindings
            .insert("Camera Down (D-Pad Down)".into(), "PageDown".into());
        let resolved = ResolvedKeyBindings::from_config(&controls);
        let prompts = resolved.keyboard_prompts();
        assert_eq!(prompts.left_trigger, "Tab");
        assert_eq!(prompts.right_trigger, "Shift");
        assert_eq!(prompts.cross, "Space");
        assert_eq!(prompts.triangle, "K");
        assert_eq!(prompts.movement, ["I", "A", "S", "D"]);
        assert_eq!(prompts.dpad, ["\u{2191}", "\u{2190}", "PgDn", "\u{2192}"]);
        assert_eq!(resolved.triangle, Some(BoundKey::Key(egui::Key::K)));
    }
    #[test]
    fn resolved_key_bindings_match_modifiers_and_keys() {
        let mut input = egui::InputState::default();
        input.modifiers.shift = true;
        input.modifiers.ctrl = true;
        input.keys_down.insert(egui::Key::W);
        input.keys_down.insert(egui::Key::Escape);
        input.keys_down.insert(egui::Key::ArrowUp);

        let resolved = ResolvedKeyBindings::from_config(&KeyBindings::default());
        assert_eq!(resolved.r_trigger, Some(BoundKey::Shift));
        assert!(resolved.r_trigger.unwrap().is_down(&input));
        assert!(BoundKey::parse("Ctrl").unwrap().is_down(&input));
        assert!(!BoundKey::parse("Alt").unwrap().is_down(&input));
        assert!(resolved.move_up.unwrap().is_down(&input));
        assert!(BoundKey::parse("w").unwrap().is_down(&input));
        assert!(resolved.start.unwrap().is_down(&input));
        assert!(resolved.dpad_up.unwrap().is_down(&input));
        assert!(!resolved.cross.unwrap().is_down(&input));
    }

    fn write_demo_state(
        mem: &mut psp_hle::memory::PspMemory,
        in_demo: bool,
        splash_flag: u32,
        menu_row: u32,
    ) {
        let task: &[u8; 14] = if in_demo {
            b"demo_task.ovl\0"
        } else {
            b"boot_task.ovl\0"
        };
        for (i, &byte) in task.iter().enumerate() {
            mem.write_u8(super::GUEST_TASK_NAME_ADDR + i as u32, byte);
        }
        mem.write_u32(super::DEMO_SPLASH_FLAG_ADDR, splash_flag);
        mem.write_u32(super::TITLE_MENU_ROW_ADDR, menu_row);
    }

    #[test]
    fn fast_boot_skips_splash_and_renders_two_menu_frames_before_publish() {
        for menu_row in [0u32, 1u32] {
            let mut mem = psp_hle::memory::PspMemory::new();
            let mut fast_boot = super::FastBoot::new(true);

            // Initial boot before demo_task.ovl starts: no Start injected.
            for _ in 0..8 {
                let (skip, suppress, btn, done) = fast_boot.begin_frame(&mem, false, false, 0);
                assert_eq!((skip, suppress, btn, done), (true, true, 0, false));
            }

            // Splash/logo/Press Start active in demo_task.ovl.
            write_demo_state(&mut mem, true, 1, menu_row);
            // Frames 9..60: skip without Start injection.
            for _ in 8..60 {
                let (skip, suppress, btn, done) = fast_boot.begin_frame(&mem, false, false, 0);
                assert_eq!((skip, suppress, btn, done), (true, true, 0, false));
            }

            // Manual button suppresses Start injection.
            assert_eq!(
                fast_boot.begin_frame(&mem, false, false, 0x4000),
                (true, true, 0, false)
            );
            // Playing movie suppresses Start injection.
            assert_eq!(
                fast_boot.begin_frame(&mem, true, false, 0),
                (true, true, 0, false)
            );

            // Pulses Start cleanly once frames > 60 and (frames % 16) < 4.
            let mut saw_start = false;
            for _ in 0..16 {
                let (skip, suppress, btn, done) = fast_boot.begin_frame(&mem, false, false, 0);
                assert!(skip && suppress && !done);
                if btn == super::PSP_START_BUTTON {
                    saw_start = true;
                    break;
                }
            }
            assert!(saw_start);

            // Start transitions demo_task.ovl onto the Game Menu (`splash_flag == 0`).
            write_demo_state(&mut mem, true, 0, menu_row);
            let mut rendered_during_settle = 0;
            loop {
                let (skip, suppress, btn, done) = fast_boot.begin_frame(&mem, false, false, 0);
                assert_eq!(btn, 0);
                if done {
                    assert!(!skip && !suppress);
                    break;
                }
                assert!(suppress);
                if !skip {
                    rendered_during_settle += 1;
                }
            }
            assert_eq!(rendered_during_settle, 2);
            assert!(!fast_boot.is_active());
            assert_eq!(mem.read_u32(super::TITLE_MENU_ROW_ADDR), menu_row);
            assert_eq!(
                fast_boot.begin_frame(&mem, false, false, 0),
                (false, false, 0, false)
            );
        }
    }

    #[test]
    fn fast_boot_exits_safely_on_blocked_unexpected_task_or_timeout() {
        let mut mem = psp_hle::memory::PspMemory::new();

        // Disabled fast-boot is immediately inactive.
        let mut disabled = super::FastBoot::new(false);
        assert!(!disabled.is_active());
        assert_eq!(
            disabled.begin_frame(&mem, false, false, 0),
            (false, false, 0, false)
        );

        // Blocked by Memory Stick dialog or OSK exits safely.
        let mut blocked = super::FastBoot::new(true);
        assert_eq!(
            blocked.begin_frame(&mem, false, true, 0),
            (false, false, 0, true)
        );
        assert!(!blocked.is_active());

        // Unexpected exit from demo_task.ovl after seeing splash exits safely.
        write_demo_state(&mut mem, true, 1, 0);
        let mut left_demo = super::FastBoot::new(true);
        assert_eq!(
            left_demo.begin_frame(&mem, false, false, 0),
            (true, true, 0, false)
        );
        write_demo_state(&mut mem, false, 1, 0);
        assert_eq!(
            left_demo.begin_frame(&mem, false, false, 0),
            (false, false, 0, true)
        );
        assert!(!left_demo.is_active());

        // Frame timeout exits safely.
        write_demo_state(&mut mem, true, 1, 0);
        let mut timed_out = super::FastBoot::new(true);
        for _ in 0..super::FAST_BOOT_MAX_FRAMES {
            assert_eq!(timed_out.begin_frame(&mem, false, false, 0).3, false);
        }
        assert_eq!(
            timed_out.begin_frame(&mem, false, false, 0),
            (false, false, 0, true)
        );
        assert!(!timed_out.is_active());
    }

    #[test]
    fn cpu_portable_3rd_hd_tracks_disc_and_disarms_movie_skip() {
        let mut cpu = psp_hle::cpu::CpuState::default();
        assert!(!cpu.is_portable_3rd_hd());

        cpu.configure_disc("NPJB40001");
        assert!(cpu.is_portable_3rd_hd());
        cpu.disarm_opening_movie_skip();
        assert!(cpu.is_portable_3rd_hd());

        cpu.configure_disc("ULJM05800");
        assert!(!cpu.is_portable_3rd_hd());
    }
}
