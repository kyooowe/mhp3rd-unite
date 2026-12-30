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
                    depart(m, scene, AMATSU);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_save_is_disposable_and_separate() {
        let source = std::env::temp_dir().join(format!(
            "amatsu-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&source).unwrap();
        let original = DevSave(source);
        assert!(DevSave::copy_from(&original.0).is_err());
        let file = "ULJM05800/MHP3RD.BIN.runtime";
        fs::create_dir(original.0.join("ULJM05800")).unwrap();
        fs::write(original.0.join(file), b"original").unwrap();
        let copy = DevSave::copy_from(&original.0).unwrap();
        let path = copy.0.clone();
        assert_eq!(fs::read(path.join(file)).unwrap(), b"original");
        fs::write(path.join(file), b"temp").unwrap();
        drop(copy);
        assert!(!path.exists());
        assert_eq!(fs::read(original.0.join(file)).unwrap(), b"original");
    }

    #[test]
    fn departure_requires_idle_village_and_sets_high_rank_quest() {
        let mut m = PspMemory::new();
        let (player, next, scene) = (0x09000000, 0x09100000, 0x09200000);
        m.write_u32(0x08ab_3640, player);
        m.write_u32(0x0a25_dd28, next);
        m.write_u32(0x08ab_ae14, scene);
        assert_eq!(village(&m), None);
        m.write_bytes(GUEST_TASK_NAME_ADDR, b"lobby_task.ovl\0");
        m.write_bytes(STAGE, b"P_v00a00d.ovl\0");
        let state = village(&m).unwrap();
        depart(&mut m, state, AMATSU);
        assert_eq!(m.read_u16(player + 0x60472), 10840);
        assert_eq!(m.read_u8(player + 0x60478), 3);
        assert_eq!(m.read_u32(next), 30);
        assert_eq!(village(&m), None);
        assert_eq!(ready_hunter(&m), None);
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn dev_play_stocks_only_an_empty_pouch() {
        let mut m = PspMemory::new();
        let character = 0x09f4_f450;
        let hunter = 0x0964_98d0;
        let pouch = character + 0x603ae;
        m.write_u32(0x08ab_3640, character);
        m.write_u8(character + 0x60b86, 32);
        m.write_u16(hunter + 0xbec, 31);
        m.write_u32(pouch + 31 * 4, 0x0002_0028);
        stock_empty_pouch(&mut m, hunter);
        assert_eq!(m.read_u32(pouch), 0);
        assert_eq!(m.read_u16(hunter + 0xbec), 31);
        assert_eq!(m.read_u32(pouch + 31 * 4), 0x0002_0028);
        m.write_u32(pouch + 31 * 4, 0);
        stock_empty_pouch(&mut m, hunter);
        assert_eq!(m.read_u16(hunter + 0xbec), 0);
        for slot in 0..3 {
            assert_ne!(m.read_u16(pouch + slot * 4), 0);
            assert_eq!(m.read_u16(pouch + slot * 4 + 2), 5);
        }
    }

    #[test]
    fn preset_preserves_other_flags() {
        let mut m = PspMemory::new();
        let player = 0x096498d0;
        m.write_u16(player + 0x14b4, 1);
        buff(&mut m, player);
        assert_eq!(m.read_u16(player + 0x246), 150);
        assert_eq!(m.read_u16(player + 0xbca), 900);
        assert_eq!(m.read_u16(player + 0x14b4), 0x2631);
        assert_eq!(m.read_u16(player + 0xbbe), 10800);
        assert_eq!(m.read_u16(player + 0xdf0), 5400);
        assert_eq!(m.read_u16(player + 0xdf2), 5400);
    }
}
