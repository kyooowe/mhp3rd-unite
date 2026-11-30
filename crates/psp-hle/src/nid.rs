use crate::cpu::CpuState;
use crate::memory::PspMemory;

/// Well-known PSP NIDs used by Monster Hunter Portable 3rd and standard PSP games.
pub const NID_SCE_KERNEL_EXIT_GAME: u32 = 0x0557_CEA9;
pub const NID_SCE_KERNEL_CREATE_THREAD: u32 = 0x446D_8DE6;
pub const NID_SCE_KERNEL_START_THREAD: u32 = 0xF475_845D;
pub const NID_SCE_KERNEL_DELAY_THREAD: u32 = 0xCEAD_E647;
pub const NID_SCE_DISPLAY_WAIT_VBLANK_START: u32 = 0x984C_27E7;
pub const NID_SCE_DISPLAY_SET_FRAME_BUF: u32 = 0x289D_82FE;
pub const NID_SCE_CTRL_READ_BUFFER_POSITIVE: u32 = 0x1F80_3938;
pub const NID_SCE_IO_OPEN: u32 = 0x109F_50BC;
pub const NID_SCE_IO_READ: u32 = 0x6A63_8D83;
pub const NID_SCE_IO_CLOSE: u32 = 0x810C_4BC3;
pub const NID_SCE_GE_LIST_ENQUEUE: u32 = 0xAB49_E76A;

pub fn nid_name(nid: u32) -> &'static str {
    match nid {
        NID_SCE_KERNEL_EXIT_GAME => "sceKernelExitGame",
        NID_SCE_KERNEL_CREATE_THREAD => "sceKernelCreateThread",
        NID_SCE_KERNEL_START_THREAD => "sceKernelStartThread",
        NID_SCE_KERNEL_DELAY_THREAD => "sceKernelDelayThread",
        NID_SCE_DISPLAY_WAIT_VBLANK_START => "sceDisplayWaitVblankStart",
        NID_SCE_DISPLAY_SET_FRAME_BUF => "sceDisplaySetFrameBuf",
        NID_SCE_CTRL_READ_BUFFER_POSITIVE => "sceCtrlReadBufferPositive",
        NID_SCE_IO_OPEN => "sceIoOpen",
        NID_SCE_IO_READ => "sceIoRead",
        NID_SCE_IO_CLOSE => "sceIoClose",
        NID_SCE_GE_LIST_ENQUEUE => "sceGeListEnQueue",
        _ => "unknown_nid",
    }
}

pub fn dispatch(nid: u32, cpu: &mut CpuState, _mem: &mut PspMemory) {
    match nid {
        NID_SCE_KERNEL_EXIT_GAME => {
            cpu.running = false;
            cpu.gpr[2] = 0;
            cpu.hle_logs.push("[HLE] sceKernelExitGame()".into());
        }
        NID_SCE_DISPLAY_WAIT_VBLANK_START => {
            cpu.vblank_wait = true;
            cpu.gpr[2] = 0;
        }
        NID_SCE_DISPLAY_SET_FRAME_BUF => {
            let addr = cpu.gpr[4];
            let buf_width = cpu.gpr[5];
            let pixel_fmt = cpu.gpr[6];
            if addr != 0 {
                cpu.display_fb_addr = addr;
            }
            if buf_width > 0 {
                cpu.display_buf_width = buf_width;
            }
            cpu.display_pixel_format = pixel_fmt;
            cpu.gpr[2] = 0;
        }
        NID_SCE_CTRL_READ_BUFFER_POSITIVE => {
            cpu.gpr[2] = 0;
        }
        NID_SCE_KERNEL_DELAY_THREAD => {
            cpu.gpr[2] = 0;
        }
        _ => {
            cpu.hle_logs.push(format!(
                "[HLE] Stubbed NID 0x{nid:08X} ({})",
                nid_name(nid)
            ));
            cpu.gpr[2] = 0;
        }
    }
}
