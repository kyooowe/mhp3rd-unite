pub mod cpu;
pub mod ge;
pub mod interp;
pub mod memory;
pub mod nid;

#[cfg(test)]
mod tests {
    use crate::cpu::CpuState;
    use crate::memory::PspMemory;
    use crate::nid;

    #[test]
    fn memory_rw_and_uncached_mirror() {
        let mut mem = PspMemory::new();
        mem.write_u32(0x0880_0000, 0xDEAD_BEEF);
        // Uncached mirror at 0x4880_0000 should read the same word
        assert_eq!(mem.read_u32(0x4880_0000), 0xDEAD_BEEF);
    }

    #[test]
    fn hle_exit_game_stops_cpu() {
        let mut mem = PspMemory::new();
        let mut cpu = CpuState::new();
        cpu.running = true;
        cpu.dispatch_nid(nid::NID_SCE_KERNEL_EXIT_GAME, &mut mem);
        assert!(!cpu.running);
        assert_eq!(cpu.gpr[2], 0);
    }

    #[test]
    fn trace_mhp3rd_startup_if_present() {
        let p = std::path::Path::new("../../extracted/NPJB40001/PSP_GAME/SYSDIR/EBOOT_DEC.BIN");
        if !p.exists() {
            return;
        }
        let bytes = std::fs::read(p).unwrap();
        let elf = psp_elf::PspElf::parse(&bytes).unwrap();
        let target_nids = [
            0xB7F4_6618u32, 0x50F0_C1EC, 0x2A2B_3DE0, 0x67F1_7ED7,
            0x27F6_E642, 0x099E_F33C, 0xA834_319D, 0x0DA7_535E, 0x3EE3_0821,
        ];
        for imp in &elf.imports {
            for &n in &imp.nids {
                if target_nids.contains(&n) {
                    println!("  NID 0x{n:08X} -> {}", imp.library);
                }
            }
        }
        let mut mem = PspMemory::new();
        let mut cpu = CpuState::new();
        if let Some(iso_p) = std::env::var_os("MHP3RD_ISO") {
            cpu.iso = psp_iso::iso9660::IsoReader::open(iso_p).ok();
        }
        cpu.load_elf(&elf, &mut mem);
        for _ in 0..300 {
            crate::interp::run_frame(&mut cpu, &mut mem, 100_000);
        }
        println!("After 300 frames: PC=0x{:08X}, running={}, insns={}, ge_lists={}, ge_prims={}, ge_px={}", cpu.pc, cpu.running, cpu.insn_count, cpu.ge.list_count, cpu.ge.prim_count, cpu.ge.pixels_written);
        for t in &cpu.threads {
            println!("  Thread {}: PC=0x{:08X}, started={}, waiting_sema={:?}", t.id, t.pc, t.started, t.waiting_sema);
        }
        for (&fd, f) in &cpu.open_files {
            println!("  OpenFile fd={fd}: path={}, lba={:?}, pos={}/{}", f.iso_path, f.lba, f.pos, f.size);
        }
        let non_ge: Vec<&String> = cpu.hle_logs.iter().filter(|l| !l.starts_with("[GE]")).collect();
        println!("Non-GE HLE logs ({}):", non_ge.len());
        for line in non_ge.iter().take(40) {
            println!("  {line}");
        }
    }
}
