//! Headless Sword & Shield regression replay. Set MHP3RD_ISO to the NPJB40001
//! disc and MHP3RD_MOVIE_SAVE to a save root with a Sword & Shield hunter.
//! The replay uses the same disposable save copy as Android Dev Play.
#[path = "../src/dev_play.rs"]
mod dev_play;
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
    let save = dev_play::DevSave::copy_from(cpu.savedata_directory.as_ref().unwrap()).unwrap();
    cpu.savedata_directory = Some(save.0.clone());
    dev_play::prepare(
        &mut cpu,
        &mut mem,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    let a = psp_hle::weapon::hunter(&mem).unwrap();
    assert_eq!(
        psp_hle::weapon::sample(&mem, 0, false).unwrap().weapon,
        psp_hle::weapon::Weapon::SwordShield,
        "Use a Sword & Shield save"
    );
    // Compare one touchscreen press to a held chord in the same quest.
    // Wait out the entrance, draw the sword, then allow recovery between attacks.
    let tap = guard::GuardTap::default();
    let mut attacks = [None; 6];
    for i in 0..2620 {
        if i == 1751 {
            tap.press(0x1200, guard::Timing::Extend);
        }
        if i == 2202 {
            tap.press(0x2200, guard::Timing::Extend);
        }
        cpu.ctrl_buttons = match i {
            1450..=1462 => 0x1000,
            1600..=1602 | 1902..=1931 => 0x1200,
            2053..=2055 | 2353..=2382 => 0x2200,
            _ => tap.next(),
        };
        cpu.ge.skip_render = true;
        psp_hle::interp::run_frame(&mut cpu, &mut mem, 1500000);
        for (index, frame) in [1600, 1751, 1902, 2053, 2202, 2353].into_iter().enumerate() {
            if (frame..frame + 24).contains(&i) && mem.read_u8(a + 0x220) == 9 {
                attacks[index].get_or_insert(mem.read_u32(a + 0x14a8));
            }
        }
    }
    for (label, rows) in ["Rising Slash", "Guard Slash"]
        .into_iter()
        .zip(attacks.chunks_exact(3))
    {
        println!("{label} (short, buffered, held) {rows:?}");
        assert_eq!(rows[0], None);
        assert!(rows[1].is_some());
        assert_eq!(rows[1], rows[2]);
    }
    assert_ne!(attacks[1], attacks[4]);
    tap.clear();
}
