//! Headless Sword & Shield regression replay. Set MHP3RD_ISO to the NPJB40001
//! disc and MHP3RD_MOVIE_SAVE to a save root with a Sword & Shield hunter.
//! The replay uses the same disposable save copy as Android Dev Play.
mod dev_play {
//! NPJB40001 only. All guest writes are confined to the disposable direct-launch session.
use super::{CpuState, FastBoot, PspMemory, GUEST_TASK_NAME_ADDR, TITLE_MENU_ROW_ADDR};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Launch {
    Normal,
    Dev,
    GRank,
}

pub const HUNTER_FILE: &str = "ULJM05800/MHP3RD.BIN.runtime";

pub struct DevSave(pub PathBuf);

impl DevSave {
    pub fn copy_from(source: &Path) -> io::Result<Self> {
        let file = Path::new(HUNTER_FILE);
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("mhp3rd-amatsu-{}-{id}", std::process::id()));
        fs::create_dir(&root)?;
        let save = Self(root);
        fs::create_dir(save.0.join("ULJM05800"))?;
        if fs::copy(source.join(file), save.0.join(file))? == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Empty character save",
            ));
        }
        Ok(save)
    }
}

impl Drop for DevSave {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const STAGE: u32 = 0x0a05_5ea0;
const AMATSU: u16 = 10840;

pub(crate) fn matches_at(m: &PspMemory, at: u32, name: &[u8]) -> bool {
    name.iter()
        .enumerate()
        .all(|(i, b)| m.read_u8(at + i as u32) == *b)
}
fn ptr(m: &PspMemory, at: u32, len: u32) -> Option<u32> {
    let p = m.read_u32(at);
    (p % 4 == 0 && (0x0880_0000..=0x0c00_0000 - len).contains(&p)).then_some(p)
}

fn village(m: &PspMemory) -> Option<(u32, u32, u32)> {
    idle_lobby(m, b"P_v00a00")
}

pub(crate) fn idle_lobby(m: &PspMemory, stage: &[u8]) -> Option<(u32, u32, u32)> {
    if !matches_at(m, GUEST_TASK_NAME_ADDR, b"lobby_task.ovl\0")
        || !matches_at(m, STAGE, stage)
    {
        return None;
    }
    let character = ptr(m, 0x08ab_3640, 0x6047a)?;
    let next = ptr(m, 0x0a25_dd28, 0x2c)?;
    let scene = ptr(m, 0x08ab_ae14, 0x24)?;
    (m.read_u32(next) == 0 && m.read_u32(scene + 0x20) & 4 == 0).then_some((character, next, scene))
}

pub(crate) fn depart(m: &mut PspMemory, (character, next, scene): (u32, u32, u32), quest: u16) {
    // Request the game's own solo high-rank departure.
    m.write_u16(character + 0x60472, quest);
    m.write_u8(character + 0x60478, 3);
    // Carry the offline Hall gate state through the return trip.
    let gate_flag = ptr(m, 0x09fc_8be8, 0x014f_a828)
        .map_or(0, |state| (m.read_u32(state + 0x014f_a824) & 1) as u8);
    m.write_u8(character + 0x60479, gate_flag);
    m.write_u32(next + 0x28, u32::MAX);
    m.write_u32(next, 30);
    m.write_u32(scene + 0x20, m.read_u32(scene + 0x20) | 4);
}

fn ready_hunter(m: &PspMemory) -> Option<u32> {
    if !matches_at(m, GUEST_TASK_NAME_ADDR, b"game_task.ovl\0")
        || !matches_at(m, STAGE, b"P_m13a00")
        || !psp_hle::mouse_camera::gameplay(m)
    {
        return None;
    }
    let monster = ptr(m, 0x0a1b_0ae0, 0x248)?;
    let hunter = psp_hle::weapon::hunter(m)?;
    (m.read_u8(monster + 0x62) == 41
        && m.read_u16(monster + 0x246) > 0
        && (1..=150).contains(&m.read_u16(hunter + 0x246))
        && m.read_u16(hunter + 0xbca) > 0)
        .then_some(hunter)
}

// Dev Play starts directly in the quest, bypassing the village item box.
// Give empty test hunters a usable wheel in the disposable session only.
fn stock_empty_pouch(m: &mut PspMemory, hunter: u32) {
    let Some(character) = ptr(m, 0x08ab_3640, 0x60b87) else {
        return;
    };
    let pouch = character + 0x603ae;
    if m.read_u8(character + 0x60b86) != 32
        || (0..32).any(|slot| m.read_u32(pouch + slot * 4) != 0)
    {
        return;
    }
    // NPJB40001 item IDs and stack sizes. The game reads each slot as
    // a 16-bit item ID followed by a 16-bit quantity.
    let items = [39, 8, 20, 40, 9];
    let count = if cfg!(target_os = "android") { 5 } else { 3 };
    for (slot, id) in (0..count).zip(items) {
        m.write_u16(pouch + slot * 4, id);
        m.write_u16(pouch + slot * 4 + 2, 5);
    }
    m.write_u16(hunter + 0xbec, 0);
}

fn buff(m: &mut PspMemory, a: u32) {
    // Ancient Potion. Stamina uses six internal units per displayed point.
    for off in [0x246, 0x286, 0x288] {
        m.write_u16(a + off, 150);
    }
    m.write_u16(a + 0xbca, 900);
    m.write_u32(a + 0x520, 900f32.to_bits());
    // Mega Demondrug, Mega Armorskin and the two seed bonuses.
    m.write_u8(a + 0xde9, 7);
    m.write_u8(a + 0xdea, 25);
    m.write_u8(a + 0xdeb, 10);
    m.write_u32(a + 0xdec, 20f32.to_bits());
    // Native 30 Hz timers for Mega Dash Juice, Cool/Hot Drink, Immunizer,
    // Might Seed and Adamant Seed. Leave expiry and fainting to the game.
    for (off, ticks) in [
        (0xbbe, 10800),
        (0xbc0, 18000),
        (0xbc2, 18000),
        (0xbc4, 9000),
        (0xdf0, 5400),
        (0xdf2, 5400),
    ] {
        m.write_u16(a + off, ticks);
    }
    for off in [0x14b4, 0x14b8] {
        m.write_u16(a + off, m.read_u16(a + off) | 0x2630);
    }
}

#[allow(dead_code)] // Standalone timing examples.
pub fn prepare(
    cpu: &mut CpuState,
    m: &mut PspMemory,
    stop: &AtomicBool,
) -> Result<(), &'static str> {
    prepare_with_progress(cpu, m, stop, Launch::Dev, |_, _| {})
}

pub fn prepare_with_progress(
    cpu: &mut CpuState,
    m: &mut PspMemory,
    stop: &AtomicBool,
    launch: Launch,
    mut progress: impl FnMut(&'static str, u32),
) -> Result<(), &'static str> {
    if !cpu.is_portable_3rd_hd() {
        return Err("Direct launch requires NPJB40001.");
    }
    let mut boot = FastBoot::new(true);
    let mut menu_frames = 0;
    let mut village_frames = 0;
    let mut departed = false;
    let mut confirmed = false;
    let mut last_stage = "";
    for frame in 0..9000 {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        if !cpu.running || cpu.osk.request.is_some() {
            #[cfg(target_os = "android")]
            eprintln!(
                "Dev Play: stopped early at frame {frame} (running={}, osk={})",
                cpu.running,
                cpu.osk.request.is_some()
            );
            break;
        }
        let (_, _, buttons, finished) = boot.begin_frame(m, cpu.is_playing_movie(), false, 0);
        if finished {
            #[cfg(target_os = "android")]
            eprintln!("Dev Play: fast boot finished at frame {frame}");
            cpu.disarm_opening_movie_skip();
        }
        cpu.ctrl_buttons = buttons;
        if !boot.is_active() && !departed {
            menu_frames += 1;
            // Confirm Continue and the default hunter, never New Game.
            if menu_frames >= 160 && menu_frames % 160 < 8 && !cpu.is_playing_movie() {
                if matches_at(m, GUEST_TASK_NAME_ADDR, b"demo_task.ovl\0") && !confirmed {
                    if m.read_u32(TITLE_MENU_ROW_ADDR) != 1 {
                        return Err("Direct launch needs a saved hunter with Continue selected.");
                    }
                    cpu.ctrl_buttons = 0x2000;
                } else if matches_at(m, GUEST_TASK_NAME_ADDR, b"cont_task.ovl\0") {
                    confirmed = true;
                    cpu.ctrl_buttons = 0x2000;
                }
            }
            if let Some(scene) = village(m) {
                // The lobby briefly reports ready during its entrance fade.
                village_frames += 1;
                if village_frames >= 850 {
                    #[cfg(target_os = "android")]
                    eprintln!("Dev Play: departing village for Amatsu at frame {frame}");
                    cpu.ge.skip_render=false;return Ok(());
                    departed = true;
                }
            } else {
                village_frames = 0;
            }
        }
        #[cfg(target_os = "android")]
        if frame > 0 && frame % 600 == 0 {
            let mut task_buf = [0u8; 16];
            let mut stage_buf = [0u8; 16];
            for i in 0..16 {
                task_buf[i] = m.read_u8(GUEST_TASK_NAME_ADDR + i as u32);
                stage_buf[i] = m.read_u8(STAGE + i as u32);
            }
            let task = std::str::from_utf8(task_buf.split(|&b| b == 0).next().unwrap_or(&[])).unwrap_or("?");
            let stage = std::str::from_utf8(stage_buf.split(|&b| b == 0).next().unwrap_or(&[])).unwrap_or("?");
            eprintln!("Dev Play: frame={frame} boot={} confirmed={confirmed} village={village_frames} departed={departed} task={task} stage={stage}", boot.is_active());
        }
        cpu.ge.skip_render = true;
        let stage = if departed {
            "Loading Sacred Pinnacle"
        } else if village_frames > 0 {
            "Preparing Amatsu quest"
        } else if confirmed {
            "Entering village"
        } else if !boot.is_active() {
            "Loading hunter"
        } else {
            "Starting game"
        };
        if last_stage != stage || frame % 30 == 0 {
            progress(stage, frame);
            last_stage = stage;
        }
        psp_hle::interp::run_frame(cpu, m, 1_500_000);
        cpu.hle_logs.clear();
        if departed {
            if let Some(a) = ready_hunter(m) {
                if launch == Launch::Dev {
                    buff(m, a);
                    stock_empty_pouch(m, a);
                }
                cpu.ctrl_buttons = 0;
                cpu.ge.skip_render = false;
                return Ok(());
            }
        }
    }
    Err("Direct launch could not start Amatsu. Check the saved hunter and game version.")
}


}
#[path = "../src/touch/guard.rs"]
mod guard;
const TITLE_MENU_ROW_ADDR: u32 = 0x09f4fb80;
use psp_hle::{cpu::CpuState, memory::PspMemory};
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

fn main() {
    let mut iso =
        psp_iso::iso9660::IsoReader::open(std::env::var_os("MHP3RD_ISO").unwrap()).unwrap();
    let raw = iso.read_file("PSP_GAME/SYSDIR/EBOOT.BIN").unwrap();
    let bytes = if raw.starts_with(b"~PSP") {
        psp_decrypt::decrypt_psp(&raw).unwrap()
    } else {
        raw
    };
    let mut cpu = CpuState::new();
    let mut mem = PspMemory::new();
    cpu.load_elf(&psp_elf::PspElf::parse(&bytes).unwrap(), &mut mem);
    cpu.configure_disc("NPJB40001");
    cpu.iso = Some(iso);
    cpu.savedata_directory = Some(std::env::var_os("MHP3RD_MOVIE_SAVE").unwrap().into());
    cpu.logging_enabled = false;
    dev_play::prepare(
        &mut cpu,
        &mut mem,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();

use std::io::BufRead;
std::fs::write("target/hunter-live.bin",&mem.ram).unwrap();
for l in std::io::stdin().lock().lines(){
 for seg in l.unwrap().split(';'){
 if seg=="trace"{
let mut log=String::new();
for _ in 0..4 {
psp_hle::interp::run_frame(&mut cpu,&mut mem,1);
for i in 0..1500000{
 if cpu.vblank_wait{break}
 if i%300000==299999{cpu.yield_thread();}
 let op=mem.read_u32(cpu.pc);
 let addr=cpu.gpr[((op>>21)&31)as usize].wrapping_add(op as i16 as i32 as u32);
 if (32..=38).contains(&(op>>26)) && (0x9f4f450..0x9fb2000).contains(&addr) {
 log+=&format!("{:x} {:x} {} {:x}\n",cpu.pc,addr,op>>26,mem.read_u32(addr));
 }
 psp_hle::interp::step(&mut cpu,&mut mem);
}
}
std::fs::write("target/hunter-trace.txt",log).unwrap();continue;}
if seg=="end"{return}
 if seg=="dump"{std::fs::write("target/hunter-live.bin",&mem.ram).unwrap();continue}
 if seg.starts_with("load,"){let a=u32::from_str_radix(&seg[5..],16).unwrap();mem.write_bytes(a,&std::fs::read("target/changes.bin").unwrap());continue}
 if seg.is_empty(){continue}
 let v:Vec<u32>=seg.split(',').map(|i|i.parse().unwrap()).collect();
 for i in 0..v[0]{
 cpu.ctrl_buttons=*v.get(1).unwrap_or(&0);cpu.ctrl_lx=*v.get(2).unwrap_or(&128) as u8;cpu.ctrl_ly=*v.get(3).unwrap_or(&128) as u8;
 cpu.ge.skip_render=i+6<v[0];psp_hle::interp::run_frame(&mut cpu,&mut mem,1_500_000);cpu.hle_logs.clear();
 }}
 let img=image::RgbImage::from_fn(480,272,|x,y|{let c=psp_hle::ge::decode_fb_pixel(&mem,cpu.display_fb_addr,cpu.display_buf_width.max(480),cpu.display_pixel_format,x,y);image::Rgb([c as u8,(c>>8)as u8,(c>>16)as u8])});
 img.save("target/hunter-check.png").unwrap();
 println!("DONE state={} actor={:x} scene={:x}",mem.read_u32(0xa25dd2c),mem.read_u32(0x08ab3640),mem.read_u32(0xa055ea4));
}}
