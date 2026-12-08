use psp_hle::{cpu::CpuState, interp, memory::PspMemory};
use std::{io::Write, time::Instant};
fn main() {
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
    let step = |cpu: &mut CpuState, mem: &mut PspMemory, buttons, n| {
        cpu.ctrl_buttons = buttons;
        for _ in 0..n {
            interp::run_frame(cpu, mem, 1_500_000);
            cpu.hle_logs.clear();
            assert!(cpu.running);
        }
    };
    for _ in 0..400 {
        step(&mut cpu, &mut mem, 0, 10);
        let mut warm = 0;
        for y in (32..248).step_by(8) {
            for x in (280..468).step_by(8) {
                let c = psp_hle::ge::decode_fb_pixel(&mem, cpu.display_fb_addr, cpu.display_buf_width.max(480), cpu.display_pixel_format, x, y);
                let (r, g, b) = (c & 255, (c >> 8) & 255, (c >> 16) & 255);
                warm += usize::from(r > 140 && r > g + 35 && r > b + 55);
            }
        }
        if warm > 200 { break; }
    }
    for (b, n) in [(0,30),(8,18),(0,135),(0x2000,8),(0,620),(0x2000,6),(0,40),(0x2000,6)] {
        step(&mut cpu, &mut mem, b, n);
    }
    for _ in 0..500 {
        step(&mut cpu, &mut mem, 0, 1);
        if cpu.is_playing_movie() { break; }
    }
    assert!(cpu.is_playing_movie());
    for f in 0..8500 {
        let b = if (10..=24).contains(&f) { 0x2000 } else { 0 };
        cpu.ge.skip_render = cpu.mpeg.skip_requested();
        step(&mut cpu, &mut mem, b, 1);
        if !cpu.is_playing_movie() { break; }
    }
    assert!(!cpu.is_playing_movie());
    let scale: u32 = std::env::var("MHP3RD_PROBE_SCALE").unwrap_or("2".into()).parse().unwrap();
    let vulkan = std::env::var_os("MHP3RD_PROBE_VULKAN").is_some();
    if vulkan { println!("adapter: {}", cpu.ge.enable_vulkan().unwrap()); }
    cpu.ge.skip_render = false;
    mem.set_scaled_tracking(true);
    cpu.ge.set_render_resolution(scale, true);
    let mut then = Instant::now();
    let mut count = 0;
    let max_frames: usize = std::env::var("MHP3RD_PROBE_FRAMES").ok().and_then(|s| s.parse().ok()).unwrap_or(2520);
    let mut last_list_count = u64::MAX;
    for f in 0..max_frames {
        step(&mut cpu, &mut mem, 0, 1);
        if cpu.ge.list_count != last_list_count {
            let _ = cpu.ge.scaled_framebuffer(&mem, cpu.display_fb_addr, cpu.display_buf_width.max(480), cpu.display_pixel_format);
            last_list_count = cpu.ge.list_count;
        }
        count += usize::from(cpu.vblank_wait);
        if f % 120 == 119 {
            println!("frame={f}, updates={count}, ms/update={:.2}, draws={}",then.elapsed().as_secs_f64()*1000.0/count.max(1) as f64,cpu.ge.non_through_prim_count);
            then=Instant::now();
            count=0;
        }
        if f == 2159 || f == 2399 {
            let pixels = cpu.ge.scaled_framebuffer(&mem,cpu.display_fb_addr,cpu.display_buf_width.max(480),cpu.display_pixel_format).unwrap();
            let mut out=std::io::BufWriter::new(std::fs::File::create(format!("target/vk-{vulkan}-{scale}-{f}.ppm")).unwrap());
            writeln!(out,"P6\n{} {}\n255",480*scale,272*scale).unwrap();
            for &p in pixels { out.write_all(&[p as u8, (p>>8) as u8,(p>>16) as u8]).unwrap(); }
        }
    }
    if std::env::var_os("MHP3RD_PROBE_PACE").is_some() {
        for _ in 0..24 {
            step(&mut cpu, &mut mem, 0x2000, 6);
            step(&mut cpu, &mut mem, 0, 45);
        }
        step(&mut cpu, &mut mem, 0, 90);
        let iv = std::time::Duration::from_micros(16_667);
        let mut last_vblank_at = Instant::now();
        let start = Instant::now();
        let mut vblanks = 0usize;
        let mut fb_swaps = 0usize;
        let mut draws_frames = 0usize;
        let mut last_fb = cpu.display_fb_addr;
        let mut last_draws = cpu.ge.non_through_prim_count;
        let mut work_total = std::time::Duration::ZERO;
        let mut sleep_total = std::time::Duration::ZERO;
        for _ in 0..120 {
            let w0 = Instant::now();
            step(&mut cpu, &mut mem, 0, 1);
            if cpu.ge.list_count != last_list_count {
                let _ = cpu.ge.scaled_framebuffer(&mem, cpu.display_fb_addr, cpu.display_buf_width.max(480), cpu.display_pixel_format);
                last_list_count = cpu.ge.list_count;
            }
            if cpu.display_fb_addr != last_fb {
                fb_swaps += 1;
                last_fb = cpu.display_fb_addr;
            }
            if cpu.ge.non_through_prim_count != last_draws {
                draws_frames += 1;
                last_draws = cpu.ge.non_through_prim_count;
            }
            work_total += w0.elapsed();
            if cpu.vblank_wait {
                vblanks += 1;
                let elapsed = last_vblank_at.elapsed();
                if elapsed < iv {
                    let s0 = Instant::now();
                    std::thread::sleep(iv - elapsed);
                    sleep_total += s0.elapsed();
                }
                let now = Instant::now();
                last_vblank_at = if now.duration_since(last_vblank_at) >= iv * 2 {
                    now
                } else {
                    last_vblank_at + iv
                };
            }
        }
        let wall = start.elapsed().as_secs_f64();
        println!(
            "PACE 120 iters: wall={wall:.3}s vblanks={vblanks} ({:.1} Hz) fb_swaps={fb_swaps} ({:.1} FPS) draws_frames={draws_frames} ({:.1} FPS) avg_work={:.2}ms avg_sleep={:.2}ms",
            vblanks as f64 / wall,
            fb_swaps as f64 / wall,
            draws_frames as f64 / wall,
            work_total.as_secs_f64() * 1000.0 / 120.0,
            sleep_total.as_secs_f64() * 1000.0 / 120.0,
        );
    }
}
