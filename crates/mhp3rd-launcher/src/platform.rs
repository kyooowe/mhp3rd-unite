//! NativeActivity owns Android storage intents. Only operation codes cross JNI.
//! A single pending operation prevents a second tap from replacing an import.
use super::*;
use std::sync::atomic::{AtomicI32, Ordering::SeqCst};
pub const DISC: i32 = 1;
pub const ELF: i32 = 2;
pub const IMPORT: i32 = 3;
pub const EXPORT: i32 = 4;
static OP: AtomicI32 = AtomicI32::new(0);
static RESULT: AtomicI32 = AtomicI32::new(0);

#[no_mangle]
pub extern "system" fn Java_org_mhp3rd_unite_MainActivity_nextRequest(
    _: *mut (),
    _: *mut (),
) -> i32 {
    OP.fetch_update(SeqCst, SeqCst, |v| (v > 0).then_some(-v))
        .unwrap_or(0)
}
#[no_mangle]
pub extern "system" fn Java_org_mhp3rd_unite_MainActivity_finishRequest(
    _: *mut (),
    _: *mut (),
    code: i32,
) {
    RESULT.store(code, SeqCst);
}
pub fn busy() -> bool {
    OP.load(SeqCst) != 0
}

pub fn request(code: i32, ctx: &egui::Context) {
    let _ = OP.compare_exchange(0, code, SeqCst, SeqCst);
    ctx.request_repaint();
}
pub fn export(name: &str, ctx: &egui::Context) {
    if OP.load(SeqCst) == 0 && fs::write("export-slot", name).is_ok() {
        request(EXPORT, ctx);
    }
}

pub fn update(app: &mut LauncherApp, ctx: &egui::Context) {
    // Keep gameplay at its original scale. Size the launcher separately so
    // its navigation and main action stay reachable on short phone screens.
    let size = ctx.screen_rect().size() * ctx.zoom_factor();
    let zoom = if app.runtime.is_some() {
        (size.x / 930.).min(size.y / 535.).clamp(0.4, 1.6)
    } else {
        (size.x / 760.).min(size.y / 412.).clamp(0.4, 1.45)
    };
    if (zoom - ctx.zoom_factor()).abs() > 0.01 {
        ctx.set_zoom_factor(zoom);
    }
    if OP.load(SeqCst) == 0 {
        return;
    }
    let result = RESULT.swap(0, SeqCst);
    if result == 0 {
        ctx.request_repaint_after(Duration::from_millis(150));
        app.status_msg = Some("Waiting for Android?".into());
        return;
    }
    OP.store(0, SeqCst);
    app.status_msg = None;
    app.error_msg = None;
    match result {
        DISC => {
            let temp = PathBuf::from("incoming.iso");
            let path = PathBuf::from("game.iso");
            match inspect_psp_iso(&temp) {
                Ok(_) => match fs::rename(&temp, &path) {
                    Ok(()) => {
                        app.load_iso(ctx, path);
                        app.tab = Tab::Home;
                        if app.disc.is_some() {
                            app.status_msg = None;
                        }
                    }
                    Err(e) => app.error_msg = Some(e.to_string()),
                },
                Err(e) => {
                    let _ = fs::remove_file(temp);
                    app.error_msg = Some(format!("Invalid ISO/CSO: {e}"));
                }
            }
        }
        ELF => app.inspect_elf("inspect.elf".into()),
        IMPORT => {
            app.save_slots = saves::scan_saves();
            app.status_msg = Some("Save imported".into());
        }
        EXPORT => app.status_msg = Some("Save exported".into()),
        -1 => {}
        _ => {
            app.error_msg =
                Some("Android file operation failed. Check storage space and folder access.".into())
        }
    }
}

pub static REQUEST_HZ: AtomicU32 = AtomicU32::new(0);
pub static ACTIVE_HZ: AtomicU32 = AtomicU32::new(60);
pub static MAX_HZ: AtomicU32 = AtomicU32::new(60);
pub static HEAT: AtomicU32 = AtomicU32::new(0);
pub static TIER: AtomicU32 = AtomicU32::new(2);

#[no_mangle]
pub extern "system" fn Java_org_mhp3rd_unite_MainActivity_displayPolicy(
    _: *mut (), _: *mut (), hz: i32, max: i32, heat: i32, tier: i32,
) -> i32 {
    ACTIVE_HZ.store(hz.max(1) as u32, Ordering::Relaxed);
    MAX_HZ.store(max.max(1) as u32, Ordering::Relaxed);
    HEAT.store(heat.max(0) as u32, Ordering::Relaxed);
    TIER.store(tier.clamp(1, 3) as u32, Ordering::Relaxed);
    REQUEST_HZ.load(Ordering::Relaxed) as i32
}

static PAUSED: AtomicBool = AtomicBool::new(false);
pub fn paused() -> bool {
    PAUSED.load(SeqCst)
}
#[no_mangle]
pub extern "system" fn Java_org_mhp3rd_unite_MainActivity_setPaused(
    _: *mut (),
    _: *mut (),
    paused: u8,
) {
    PAUSED.store(paused != 0, SeqCst);
}

// NativeActivity text input varies by IME. Keep names editable by touch
// even on devices that do not deliver composed text to winit.
pub fn name_keys(ui: &mut egui::Ui, value: &mut String) {
    let id = ui.next_auto_id().with("case");
    let upper = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(true);
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = egui::vec2(5., 4.);
        ui.spacing_mut().item_spacing = egui::vec2(4., 4.);
        for keys in ["1234567890", "QWERTYUIOP", "ASDFGHJKL", "ZXCVBNM-_"] {
            ui.horizontal(|ui| {
                for c in keys.chars() {
                    let c = if upper { c } else { c.to_ascii_lowercase() };
                    if ui
                        .add_sized([31., 32.], egui::Button::new(c.to_string()))
                        .clicked()
                    {
                        value.push(c);
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            if ui.button(if upper { "abc" } else { "ABC" }).clicked() {
                ui.data_mut(|d| d.insert_temp(id, !upper));
            }
            if ui.button("Space").clicked() {
                value.push(' ');
            }
            if ui.button("Backspace").clicked() {
                value.pop();
            }
            if ui.button("Clear").clicked() {
                value.clear();
            }
        });
    });
}
