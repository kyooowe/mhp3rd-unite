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

    cpu.ge.touch_menu=true;
    let mut last=None;
    let route=std::env::var("ROUTE").unwrap_or_default();
    for i in 0..4100 {
        let mut btn=if (2000..=2520).step_by(40).any(|s| (s..s+6).contains(&i)){0x2000}else if (2580..2590).contains(&i){0x8000}else{0};
        cpu.ctrl_lx=128;cpu.ctrl_ly=128;
        for cmd in route.split_whitespace() {
            let a:Vec<u32>=cmd.split(',').map(|n|n.parse().unwrap()).collect();
            if (a[0]..a[1]).contains(&i){cpu.ctrl_lx=a[2] as u8;cpu.ctrl_ly=a[3] as u8;btn=a[4];}
        }
        cpu.ge.skip_render=i<1650 || i%2==0;
        step(&mut cpu,&mut mem,btn,1);
        let hub=mem.read_u32(0xa25dd28);
        let scene=mem.read_u32(0x8abae14);
        let state=(String::from_utf8_lossy(&mem.ram[0x2055ea0..0x2055eaa]).to_string(),mem.read_u32(hub),mem.read_u32(scene.wrapping_add(32)),cpu.ge.menu_cues.hot_spring);
        if last.as_ref()!=Some(&state)||i%50==1{println!("FRAME {i} {state:?}");last=Some(state);}
        if i==2680 {
          for (j,w) in mem.ram.windows(6).enumerate(){if w.eq_ignore_ascii_case(b"Get Ch")||w.eq_ignore_ascii_case(b"Inside")||w.eq_ignore_ascii_case(b"Hot Sp"){println!("TEXT {:x} {:?}",0x8000000+j,String::from_utf8_lossy(&mem.ram[j..j+32]));}}
        }
    }
}
