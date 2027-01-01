pub mod audio;
mod atrac3;
mod character_save;
pub mod charge_blade;
pub mod charge_blade_visual;
pub mod cpu;
mod game_font;
pub mod ge;
pub mod interp;
mod jit_a64;
#[cfg(not(all(target_arch = "aarch64", any(target_os = "android", target_os = "linux"))))]
mod jit_x64;
pub mod memory;
pub mod mouse_camera;
pub mod mouse_menu;
pub mod weapon;
pub mod mpeg;
pub mod nid;
mod sas;
mod savedata;
mod skill_descriptions;
pub mod texture_pack;
mod vfpu;
mod xbrz;
pub mod utility;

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
    fn threads_keep_their_vector_registers_and_condition_codes() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        for _ in 0..2 {
            cpu.dispatch_nid(nid::NID_SCE_KERNEL_CREATE_THREAD, &mut mem);
            let id = cpu.gpr[2];
            cpu.gpr[4] = id;
            cpu.gpr[5] = 0;
            cpu.gpr[6] = 0;
            cpu.dispatch_nid(nid::NID_SCE_KERNEL_START_THREAD, &mut mem);
        }
        cpu.current_thread_idx = Some(0);
        cpu.vfpu[0] = 7.0;
        cpu.vfpu_prefix = [0x1b, 0xe4, 0x100];
        cpu.vfpu_cc = 0x31;
        cpu.fcr31_cc = true;
        cpu.fcr31 = 3;
        cpu.yield_thread();
        assert_eq!(cpu.current_thread_idx, Some(1));
        assert_eq!(cpu.vfpu[0], 0.0);
        assert_eq!(cpu.vfpu_prefix, [0xe4, 0xe4, 0]);
        cpu.vfpu[0] = 9.0;
        cpu.yield_thread();
        assert_eq!(cpu.vfpu[0], 7.0);
        assert_eq!(cpu.vfpu_prefix, [0x1b, 0xe4, 0x100]);
        assert_eq!(cpu.vfpu_cc, 0x31);
        assert!(cpu.fcr31_cc);
        assert_eq!(cpu.fcr31, 3);
    }

    #[test]
    fn mutexes_block_other_threads_and_transfer_ownership_on_unlock() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        for _ in 0..2 {
            cpu.dispatch_nid(nid::NID_SCE_KERNEL_CREATE_THREAD, &mut mem);
            cpu.gpr[4] = cpu.gpr[2];
            cpu.gpr[5] = 0;
            cpu.gpr[6] = 0;
            cpu.dispatch_nid(nid::NID_SCE_KERNEL_START_THREAD, &mut mem);
        }
        cpu.current_thread_idx = Some(0);
        cpu.gpr[5] = 0;
        cpu.gpr[6] = 0;
        cpu.dispatch_nid(nid::NID_SCE_KERNEL_CREATE_MUTEX, &mut mem);
        let id = cpu.gpr[2];
        assert!(id > 0);
        cpu.gpr[4] = id;
        cpu.gpr[5] = 1;
        cpu.dispatch_nid(nid::NID_SCE_KERNEL_LOCK_MUTEX, &mut mem);
        cpu.yield_thread();
        cpu.gpr[4] = id;
        cpu.gpr[5] = 1;
        cpu.dispatch_nid(nid::NID_SCE_KERNEL_LOCK_MUTEX, &mut mem);
        assert_eq!(cpu.current_thread_idx, Some(0));
        assert_eq!(cpu.threads[1].waiting_mutex, Some((id, 1)));
        cpu.gpr[4] = id;
        cpu.gpr[5] = 1;
        cpu.dispatch_nid(nid::NID_SCE_KERNEL_UNLOCK_MUTEX, &mut mem);
        assert_eq!(cpu.mutexes[&id].owner, Some(1));
        assert_eq!(cpu.threads[1].waiting_mutex, None);
    }

    #[test]
    fn ge_callbacks_preserve_interrupted_cpu_math_state() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        let start = 0x0880_0000;
        for (i, word) in [0x2408_0007, 0x4488_0000, 0x48e8_0000, 0x0108_0018, 0x03e0_0008, 0].into_iter().enumerate() {
            mem.write_u32(start + i as u32 * 4, word);
        }
        cpu.running = true;
        cpu.pc = start + 0x100;
        cpu.gpr[8] = 123;
        cpu.fpr[0] = 3.0;
        cpu.vfpu[0] = 4.0;
        cpu.hi = 5;
        cpu.lo = 6;
        crate::interp::call_guest_fn(&mut cpu, &mut mem, start, 1, 2);
        assert!(cpu.running);
        assert_eq!(cpu.pc, start + 0x100);
        assert_eq!(cpu.gpr[8], 123);
        assert_eq!(cpu.fpr[0], 3.0);
        assert_eq!(cpu.vfpu[0], 4.0);
        assert_eq!((cpu.hi, cpu.lo), (5, 6));
    }

    #[test]
    fn volatile_memory_returns_writable_space_for_monster_motion_data() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        let out = 0x0880_0100;
        let heap = cpu.heap_next;
        for _ in 0..2 {
            mem.write_u32(out, 0);
            mem.write_u32(out + 4, 0);
            cpu.gpr[4] = 0;
            cpu.gpr[5] = out;
            cpu.gpr[6] = out + 4;
            cpu.dispatch_nid(nid::NID_SCE_KERNEL_VOLATILE_MEM_LOCK, &mut mem);
            assert_eq!(cpu.gpr[2], 0);
            let base = mem.read_u32(out);
            let size = mem.read_u32(out + 4);
            assert_eq!((base, size), (0x0840_0000, 0x0040_0000));
            assert!(cpu.gpr[29] < base);
            // Two 1.5 MiB slots followed by a 1 MiB shared area.
            let offsets = [0, 0x18_0000, 0x30_0000, size - 4];
            for offset in offsets {
                mem.write_u32(base + offset, offset + 1);
            }
            for offset in offsets {
                assert_eq!(mem.read_u32(base + offset), offset + 1);
            }
            cpu.dispatch_nid(nid::NID_SCE_KERNEL_VOLATILE_MEM_UNLOCK, &mut mem);
            assert_eq!(cpu.gpr[2], 0);
            assert_eq!(cpu.heap_next, heap);
        }
    }

    #[test]
    fn sysmem_allocates_model_heap_and_writes_its_address() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        let out = 0x0880_0100;
        let mut addresses = Vec::new();
        // These are the arguments used by MHP3rd's character-model heap.
        for _ in 0..2 {
            cpu.gpr[4] = 0x0880_0200;
            cpu.gpr[5] = 0;
            cpu.gpr[6] = 0x60000;
            cpu.gpr[7] = 0;
            cpu.dispatch_nid(nid::NID_SYSMEM_FE707FDF, &mut mem);
            let uid = cpu.gpr[2];
            assert!(uid > 0 && uid < 0x8000_0000);
            cpu.gpr[4] = uid;
            cpu.gpr[5] = out;
            mem.write_u32(out, 0);
            cpu.dispatch_nid(nid::NID_SYSMEM_DB83A952, &mut mem);
            assert_eq!(cpu.gpr[2], 0);
            let address = mem.read_u32(out);
            assert!(address >= crate::cpu::HEAP_START);
            assert!(address + 0x60000 <= crate::cpu::HEAP_END);
            mem.write_u32(address + 0x5fffc, uid);
            addresses.push((address, uid));
        }
        assert!(addresses[0].0 + 0x60000 <= addresses[1].0);
        for (address, uid) in addresses {
            assert_eq!(mem.read_u32(address + 0x5fffc), uid);
        }
    }

    #[test]
    fn sysmem_rejects_exhausted_and_overflowing_allocations() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        let initial_heap = cpu.heap_next;
        for size in [0, u32::MAX, crate::cpu::HEAP_END - initial_heap + 1] {
            cpu.gpr[6] = size;
            cpu.dispatch_nid(nid::NID_SYSMEM_FE707FDF, &mut mem);
            assert_eq!(cpu.gpr[2], 0x8002_00D9);
            assert_eq!(cpu.heap_next, initial_heap);
            assert!(cpu.mem_blocks.is_empty());
        }
    }

    #[test]
    fn sysmem_address_lookup_does_not_succeed_for_freed_blocks() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        cpu.gpr[6] = 0x60000;
        cpu.dispatch_nid(nid::NID_SYSMEM_FE707FDF, &mut mem);
        let uid = cpu.gpr[2];
        cpu.gpr[4] = uid;
        cpu.dispatch_nid(nid::NID_SCE_KERNEL_FREE_MEMORY_BLOCK, &mut mem);
        assert_eq!(cpu.gpr[2], 0);
        cpu.gpr[4] = uid;
        cpu.gpr[5] = 0x0880_0100;
        mem.write_u32(cpu.gpr[5], 0xdead_beef);
        cpu.dispatch_nid(nid::NID_SYSMEM_DB83A952, &mut mem);
        assert_eq!(cpu.gpr[2], 0x8002_00CB);
        assert_eq!(mem.read_u32(cpu.gpr[5]), 0xdead_beef);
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
