#[path="../src/dev_play.rs"] mod dev_play; const TITLE_MENU_ROW_ADDR:u32=0x09f4fb80;
use psp_hle::{cpu::CpuState,memory::PspMemory};use std::time::{Duration,Instant};
fn guest_label(mem: &PspMemory, base: u32) -> String {
    let bytes: Vec<_> = (0..28).map(|i| mem.read_u8(base+32+i)).take_while(|&c| c != 0).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}
fn stage(mem: &PspMemory) -> String { guest_label(mem, 0x0A055E80) }
fn task(mem: &PspMemory) -> String { guest_label(mem, 0x0A05E600) }
fn village_ready(mem: &PspMemory) -> bool {
    let character=mem.read_u32(0x08AB3640);
    let next=mem.read_u32(0x0A25DD28);
    let scene=mem.read_u32(0x08ABAE14);
    task(mem) == "lobby_task.ovl" && stage(mem).starts_with("P_v00a00") &&
        character >= 0x08800000 && next >= 0x08800000 && scene >= 0x08800000 &&
        mem.is_valid_range(character+0x60472,8) && mem.is_valid_range(next,0x2c) &&
        mem.is_valid_range(scene,0x24) && mem.read_u32(next)==0 && mem.read_u32(scene+0x20)&4==0
}
fn move_to_quest(mem: &mut PspMemory) {
    assert!(village_ready(mem),"village was not ready at profile launch: task={} stage={}",task(mem),stage(mem));
    let quest: u16 = std::env::var("MAP_QUEST_ID").unwrap().parse().unwrap();
    let chr=mem.read_u32(0x08AB3640);
    let next=mem.read_u32(0x0A25DD28);
    let scene=mem.read_u32(0x08ABAE14);
    mem.write_u16(chr+0x60472,quest);
    mem.write_u32(next+0x28,u32::MAX);
    mem.write_u8(chr+0x60478,if quest>=10000 {3} else {2});
    mem.write_u32(next,30);
    mem.write_u8(chr+0x60479,0);
    mem.write_u32(scene+0x20,mem.read_u32(scene+0x20)|4);
    println!("NATIVE_DEPARTURE quest={quest} QPC_MS={:.3}",0.0);
}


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

fn main(){let start=Instant::now();
    let mut iso = psp_iso::iso9660::IsoReader::open(std::env::var_os("MHP3RD_ISO").unwrap()).unwrap();
    let raw = iso.read_file("PSP_GAME/SYSDIR/EBOOT.BIN").unwrap();
    let bytes = if raw.starts_with(b"~PSP") { psp_decrypt::decrypt_psp(&raw).unwrap() } else { raw };
    let mut cpu = CpuState::new();
    let mut mem = PspMemory::new();
    cpu.load_elf(&psp_elf::PspElf::parse(&bytes).unwrap(), &mut mem);
    cpu.configure_disc("NPJB40001");
    cpu.iso = Some(iso);
    cpu.savedata_directory = Some(std::env::var_os("MHP3RD_MOVIE_SAVE").unwrap().into());
    cpu.logging_enabled = false;
let save=dev_play::DevSave::copy_from(cpu.savedata_directory.as_ref().unwrap()).unwrap();
cpu.savedata_directory=Some(save.0.clone());
dev_play::prepare(&mut cpu,&mut mem,&std::sync::atomic::AtomicBool::new(false)).unwrap();
let a=psp_hle::weapon::hunter(&mem).unwrap();
let mut prev=(0,0,0,0);
for i in 0..3350{
cpu.ctrl_buttons=match i {1450..=1462=>0x1000,1700..=1702=>0x1200,1950..=1979=>0x1200,2200..=2205=>0x200,2206..=2211=>0x1200,2450..=2458=>0x1200,2700..=2714=>0x1200,2950..=2952=>0x200,2953..=2955=>0x1200,_=>0};
cpu.ge.skip_render=true;
psp_hle::interp::run_frame(&mut cpu,&mut mem,1500000);
let v=(mem.read_u32(a+0x27c)&8,mem.read_u8(a+0x220),mem.read_u32(a+0x14a8),cpu.ctrl_buttons);
if v!=prev||i%200==0{println!("SNS {i} {:?} frame={:.1} len={:.1} hp={} ",v,f32::from_bits(mem.read_u32(a+0xf84)),f32::from_bits(mem.read_u32(a+0xf94)),mem.read_u16(a+0x246));prev=v;}
}
}
