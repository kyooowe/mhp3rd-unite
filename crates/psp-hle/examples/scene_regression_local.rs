use psp_hle::{cpu::CpuState, interp, memory::PspMemory};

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
    let mut title = false;
    for i in 0..400 {
        step(&mut cpu, &mut mem, 0, 10);
        let mut warm = 0;
        for y in (32..248).step_by(8) {
            for x in (280..468).step_by(8) {
                let c = psp_hle::ge::decode_fb_pixel(&mem, cpu.display_fb_addr, cpu.display_buf_width.max(480), cpu.display_pixel_format, x, y);
                let (r, g, b) = (c & 255, (c >> 8) & 255, (c >> 16) & 255);
                warm += usize::from(r > 140 && r > g + 35 && r > b + 55);
            }
        }
        if warm > 200 { title = true; println!("title at {}", (i + 1) * 10); break; }
    }
    assert!(title);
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

    cpu.ge.capture_geometry(true);
    let mut presenter = cpu.ge.geometry_presenter().unwrap();
    let mut previous: Option<psp_hle::ge::GeometryFrame> = None;
    let mut picture = vec![0; (480 * 272 * scale * scale) as usize];
    let mut matched = 0;
    let mut dark = 0;
    let mut worst = 0.0f32;
    let mut native_dark = 0;
    let mut last_flip = 0;
    let mut last_revision = None;
    let black = |pixel: u32| pixel & 0x00ff_ffff == 0;
    for i in 0..3100 {
        let tap_circle = (2000..=2520).step_by(40).any(|s| (s..s + 6).contains(&i));
        let tap_stand = (2580..2590).contains(&i);
        let btns = if tap_circle {
            0x2000
        } else if tap_stand {
            0x8000
        } else if i >= 2620 {
            0x20
        } else {
            0
        };
        cpu.ctrl_ly = if i >= 2650 { 20 } else { 128 };
        step(&mut cpu, &mut mem, btns, 1);
        let (fb, stride, fmt) = (cpu.display_fb_addr, cpu.display_buf_width.max(480), cpu.display_pixel_format);
        let status = cpu.ge.vulkan_frame_status(fb, stride, fmt);
        if last_flip == cpu.display_flip_count && (!cpu.vblank_wait || last_revision == Some(status)) { continue; }
        last_flip = cpu.display_flip_count;
        last_revision = Some(status);
        let Some(next) = cpu.ge.take_geometry_frame(fb, stride, fmt) else { continue; };
        if let Some(mut old) = previous.take() {
            if i >= 1750 && old.match_next(&next) && presenter.render(&old, 0.5, scale, &mut picture) {
                let native = cpu.ge.scaled_framebuffer(&mem, fb, stride, fmt).unwrap();
                matched += 1;
                let mut holes = 0;
                let mut native_black = 0;
                let mut count = 0;
                for (&a, &b) in picture.iter().zip(native).step_by(17) {
                    holes += usize::from(black(a) && !black(b));
                    native_black += usize::from(black(b));
                    count += 1;
                }
                let fraction = holes as f32 / count as f32;
                worst = worst.max(fraction);
                if fraction > 0.01 { dark += 1; }
                if native_black * 100 > count { native_dark += 1; }
                if i % 60 < 2 || fraction > 0.15 {
                    println!("f={i} holes={fraction:.4} native black={native_black}/{count}");
                }
            }
        }
        previous = Some(next);
    }
    println!("matched={matched} frames_with_holes={dark} max_holes={worst:.4} native_dark={native_dark}");
}
