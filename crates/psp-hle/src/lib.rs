pub mod cpu;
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
}
