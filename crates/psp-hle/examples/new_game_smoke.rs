//! Headless crash regression for the NPJB40001 New Game transition.
//! Set MHP3RD_ISO, then run `cargo run --release -p psp-hle --example new_game_smoke`.
//! Set MHP3RD_CAPTURE to save framebuffer captures under target/.
//! This checks the menu/name-entry transitions, not full 3D gameplay or saving.
use psp_hle::{cpu::CpuState, interp, memory::PspMemory};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::var("MHP3RD_ISO").expect("set MHP3RD_ISO to your disc image");
    let summary = psp_iso::inspect_psp_iso(&path)?;
    assert_eq!(
        summary.disc_id, "NPJB40001",
        "input timing is for NPJB40001"
    );
    let mut iso = psp_iso::iso9660::IsoReader::open(path)?;
    let raw = iso.read_file("PSP_GAME/SYSDIR/EBOOT.BIN")?;
    let bytes = if raw.starts_with(b"~PSP") {
        psp_decrypt::decrypt_psp(&raw)?
    } else {
        raw
    };
    let elf = psp_elf::PspElf::parse(&bytes)?;
    let mut cpu = CpuState::new();
    let mut mem = PspMemory::new();
    cpu.load_elf(&elf, &mut mem);
    cpu.configure_disc(&summary.disc_id);
    cpu.iso = Some(iso);
    cpu.logging_enabled = std::env::var_os("MHP3RD_TRACE").is_some();
    let mut seen = std::collections::BTreeSet::new();
    let mut name_requests = std::collections::BTreeSet::new();
    let mut title_frame = None;
    let mut end_frame = 2200usize;
    for frame in 0..2200 {
        if frame >= end_frame {
            break;
        }
        cpu.ctrl_buttons = if let Some(title) = title_frame.filter(|_| name_requests.is_empty()) {
            match frame - title {
                20..=49 => 8,                                    // Start: title -> main menu
                f if f >= 150 && (f - 150) % 150 < 10 => 0x2000, // Confirm each New Game prompt.
                _ => 0,
            }
        } else {
            0
        };
        interp::run_frame(&mut cpu, &mut mem, 1_500_000);
        if title_frame.is_none() && frame % 10 == 0 && title_is_visible(&cpu, &mem) {
            title_frame = Some(frame);
            println!("Reached the title without controller input at frame {frame}");
        }
        if let Some(request) = cpu.osk.request.clone() {
            if name_requests.insert(request.id) {
                println!("Completing name-entry dialog at frame {frame}");
                end_frame = (frame + 60).min(2200);
            }
            cpu.osk
                .complete(&mut mem, request.id, Some(vec!["Hunter".into()]));
        }
        assert!(
            cpu.running,
            "runtime halted at frame {frame}: {:?}",
            cpu.hle_logs
        );
        for line in cpu.hle_logs.drain(..) {
            if cpu.logging_enabled && !line.starts_with("[GE]") && seen.insert(line.clone()) {
                println!("{frame}: {line}");
            }
        }
        if frame % 100 == 0 || frame + 1 == end_frame {
            println!(
                "frame={frame} lists={} 3d_draws={}",
                cpu.ge.list_count, cpu.ge.non_through_prim_count
            );
            if std::env::var_os("MHP3RD_CAPTURE").is_some() {
                use std::io::Write;
                let mut f = std::fs::File::create(format!("target/creation-{frame}.ppm"))?;
                write!(f, "P6\n480 272\n255\n")?;
                for y in 0..272 {
                    for x in 0..480 {
                        let c = psp_hle::ge::decode_fb_pixel(
                            &mem,
                            cpu.display_fb_addr,
                            cpu.display_buf_width.max(480),
                            cpu.display_pixel_format,
                            x,
                            y,
                        );
                        f.write_all(&[c as u8, (c >> 8) as u8, (c >> 16) as u8])?;
                    }
                }
            }
        }
    }
    assert!(
        !cpu.mem_blocks.is_empty(),
        "SysMem did not allocate the model heap"
    );
    assert!(cpu.ge.list_count > 0, "no display lists were submitted");
    assert!(
        title_frame.is_some(),
        "boot did not reach the title without input"
    );
    assert!(
        !name_requests.is_empty(),
        "New Game did not reach name entry"
    );
    assert!(cpu.osk.request.is_none(), "name entry did not finish");
    assert!(
        cpu.ge.proj_mtx.iter().all(|value| value.is_finite()),
        "invalid camera projection"
    );
    println!("New Game/name-entry check passed: {} frames, {} lists, {} name requests, {} 3D draws. Full character-preview rendering and saving remain separate checks.", end_frame, cpu.ge.list_count, name_requests.len(), cpu.ge.non_through_prim_count);
    Ok(())
}

fn title_is_visible(cpu: &CpuState, mem: &PspMemory) -> bool {
    // The animated title has a broad red/orange background on the right.
    // The preceding splash screens have far fewer pixels in this range.
    let mut warm_pixels = 0;
    for y in (32..248).step_by(8) {
        for x in (280..468).step_by(8) {
            let pixel = psp_hle::ge::decode_fb_pixel(
                mem,
                cpu.display_fb_addr,
                cpu.display_buf_width.max(480),
                cpu.display_pixel_format,
                x,
                y,
            );
            let red = pixel & 255;
            let green = (pixel >> 8) & 255;
            let blue = (pixel >> 16) & 255;
            warm_pixels += usize::from(red > 140 && red > green + 35 && red > blue + 55);
        }
    }
    warm_pixels > 200
}
