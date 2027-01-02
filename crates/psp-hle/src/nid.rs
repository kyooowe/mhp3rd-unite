use ab_glyph::{Font, PxScale, point};

use crate::cpu::{CpuState, OpenFile, OpeningMovieSkip, HEAP_END};
use crate::memory::PspMemory;

/// Well-known PSP NIDs used by Monster Hunter Portable 3rd and standard PSP games.
pub const NID_SCE_KERNEL_EXIT_GAME: u32 = 0x0557_CEA9;
pub const NID_SCE_KERNEL_CREATE_THREAD: u32 = 0x446D_8DE6;
pub const NID_SCE_KERNEL_START_THREAD: u32 = 0xF475_845D;
pub const NID_SCE_KERNEL_DELAY_THREAD: u32 = 0xCEAD_E647;
pub const NID_SCE_KERNEL_DELAY_THREAD_CB: u32 = 0x68DA_9E36;
pub const NID_SCE_UMD_ACTIVATE: u32 = 0xC618_3D47;
pub const NID_SCE_UMD_GET_DRIVE_STAT: u32 = 0x6B4A_146C;
pub const NID_SCE_UMD_WAIT_DRIVE_STAT_CB: u32 = 0x2062_8E6F;
pub const NID_SCE_UMD_CHECK_MEDIUM: u32 = 0x46EB_B729;
pub const NID_SCE_KERNEL_GET_THREAD_ID: u32 = 0x293B_45B8;
pub const NID_SCE_KERNEL_CREATE_SEMA: u32 = 0xD6DA_4BA1;
pub const NID_SCE_KERNEL_CREATE_MUTEX: u32 = 0xB7D0_98C6;
pub const NID_SCE_KERNEL_LOCK_MUTEX: u32 = 0xB011_B11F;
pub const NID_SCE_KERNEL_UNLOCK_MUTEX: u32 = 0x6B30_100F;
pub const NID_SCE_KERNEL_WAIT_SEMA: u32 = 0x4E3A_1105;
pub const NID_SCE_KERNEL_WAIT_SEMA_CB: u32 = 0x6D21_2BAC;
pub const NID_SCE_KERNEL_CLEAR_EF: u32 = 0x8123_46E4;
pub const NID_SCE_KERNEL_SIGNAL_SEMA: u32 = 0x3F53_E640;
pub const NID_SCE_KERNEL_DELETE_SEMA: u32 = 0x28B6_489C;
pub const NID_SCE_KERNEL_CREATE_EF: u32 = 0x55C2_0A00;
pub const NID_SCE_KERNEL_SET_EF: u32 = 0x1FB1_5A32;
pub const NID_SCE_KERNEL_WAIT_EF: u32 = 0x402F_CF22;
pub const NID_SCE_KERNEL_ALLOC_PART_MEM: u32 = 0x237D_BD4F;
pub const NID_SCE_KERNEL_VOLATILE_MEM_LOCK: u32 = 0x3E02_71D3;
pub const NID_SCE_KERNEL_VOLATILE_MEM_UNLOCK: u32 = 0xA569_E425;
pub const NID_SCE_KERNEL_GET_BLOCK_HEAD_ADDR: u32 = 0x9D9A_5BA1;
pub const NID_SCE_KERNEL_FREE_PART_MEM: u32 = 0xB6D6_1D02;
pub const NID_SCE_KERNEL_MAX_FREE_MEM_SIZE: u32 = 0xA291_F107;
pub const NID_SCE_KERNEL_TOTAL_FREE_MEM_SIZE: u32 = 0xF919_F628;
pub const NID_SCE_DISPLAY_WAIT_VBLANK_START: u32 = 0x984C_27E7;
pub const NID_SCE_DISPLAY_WAIT_VBLANK_START_CB: u32 = 0x9ACE_131E;
pub const NID_SCE_DISPLAY_SET_FRAME_BUF: u32 = 0x289D_82FE;
pub const NID_SCE_CTRL_READ_BUFFER_POSITIVE: u32 = 0x1F80_3938;
pub const NID_SCE_CTRL_PEEK_BUFFER_POSITIVE: u32 = 0x3A62_2550;
pub const NID_SCE_IO_OPEN: u32 = 0x109F_50BC;
pub const NID_SCE_IO_READ: u32 = 0x6A63_8D83;
pub const NID_SCE_IO_LSEEK: u32 = 0x27EB_27B8;
pub const NID_SCE_IO_LSEEK32: u32 = 0x6896_3324;
pub const NID_SCE_IO_CLOSE: u32 = 0x810C_4BC3;
pub const NID_SCE_IO_IOCTL: u32 = 0x54F5_FB11;
pub const NID_SCE_IO_GET_LBA: u32 = 0xBFA9_8062;
pub const NID_SCE_IO_GETSTAT: u32 = 0xACE9_46E8;
pub const NID_SCE_AUDIO_CH_RESERVE: u32 = 0x5EC8_1C55;
pub const NID_SCE_AUDIO_OUTPUT_PANNED_BLOCKING: u32 = 0x13F5_92BC;
pub const NID_SCE_AUDIO_CH_RELEASE: u32 = 0x6FC4_6853;
pub const NID_SCE_AUDIO_SET_CH_DATA_LEN: u32 = 0xCB2E_439E;
pub const NID_SCE_ATRAC_SET_DATA_GET_ID: u32 = 0x7A20_E7AF;
pub const NID_SCE_ATRAC_DECODE_DATA: u32 = 0x6A8C_3CD5;
pub const NID_SCE_ATRAC_GET_REMAIN_FRAME: u32 = 0x9AE8_49A7;
pub const NID_SCE_ATRAC_RELEASE_ID: u32 = 0x61EB_33F5;
pub const NID_SCE_UTILITY_SAVEDATA_INIT: u32 = 0x50C4_CD57;
pub const NID_SCE_UTILITY_SAVEDATA_GET_STATUS: u32 = 0x8874_DBE0;
pub const NID_SCE_UTILITY_SAVEDATA_UPDATE: u32 = 0xD4B9_5FFB;
pub const NID_SCE_UTILITY_SAVEDATA_SHUTDOWN: u32 = 0x9790_B33C;
pub const NID_SCE_UTILITY_OSK_INIT: u32 = 0xF626_9B82;
pub const NID_SCE_UTILITY_OSK_GET_STATUS: u32 = 0xF3F7_6017;
pub const NID_SCE_UTILITY_OSK_UPDATE: u32 = 0x4B85_C861;
pub const NID_SCE_UTILITY_OSK_SHUTDOWN: u32 = 0x3DFA_EBA9;
pub const NID_SCE_GE_LIST_ENQUEUE: u32 = 0xAB49_E76A;
pub const NID_SCE_GE_LIST_SYNC: u32 = 0x0344_4EB4;
pub const NID_SCE_GE_DRAW_SYNC: u32 = 0xB287_BD61;
pub const NID_SCE_GE_SET_CALLBACK: u32 = 0xA4FC_06A4;
pub const NID_SCE_GE_EDRAM_SET_ADDR_TRANS: u32 = 0xB779_05EA;
pub const NID_SCE_GE_EDRAM_GET_ADDR: u32 = 0xE47E_40E4;
pub const NID_SCE_GE_EDRAM_GET_SIZE: u32 = 0x1F67_52AD;
pub const NID_SCE_KERNEL_LIBC_CLOCK: u32 = 0x6AD3_45D7;
pub const NID_SCE_DISPLAY_SET_MODE: u32 = 0x0E20_F177;
pub const NID_SCE_CTRL_SET_SAMPLING_CYCLE: u32 = 0x6A27_74F3;
pub const NID_SCE_CTRL_SET_SAMPLING_MODE: u32 = 0x1F40_11E6;
pub const NID_SCE_KERNEL_CREATE_CALLBACK: u32 = 0xE81C_AF8F;
pub const NID_SCE_KERNEL_SLEEP_THREAD_CB: u32 = 0x8282_6F70;
pub const NID_SCE_KERNEL_REGISTER_EXIT_CB: u32 = 0x4AC5_7943;
pub const NID_SCE_KERNEL_DCACHE_WRITEBACK_ALL: u32 = 0x79D1_C3FA;
pub const NID_SCE_KERNEL_DCACHE_WRITEBACK_INVALIDATE_ALL: u32 = 0xB435_DEC5;
pub const NID_SCE_DMAC_MEMCPY: u32 = 0x617F_3FE6;
pub const NID_SCE_UTILITY_GET_SYS_PARAM_INT: u32 = 0xA5DA_2406;
pub const NID_SCE_POWER_REGISTER_CB: u32 = 0x04B7_766E;
pub const NID_SCE_OPENPSID_GET: u32 = 0xC69B_EBCE;
pub const NID_SCE_INTR_ENABLE_SUB: u32 = 0xFB8E_22EC;
pub const NID_SCE_INTR_REGISTER_SUB: u32 = 0xCA04_A2B9;
pub const NID_SCE_INTR_RELEASE_SUB: u32 = 0xD61E_6961;
pub const NID_SCE_IO_READ_ASYNC: u32 = 0xA0B5_A7C2;
pub const NID_SCE_IO_WAIT_ASYNC: u32 = 0xE23E_EC33;
pub const NID_SCE_IO_POLL_ASYNC: u32 = 0x3251_EA56;
pub const NID_SCE_IO_CLOSE_ASYNC: u32 = 0xFF59_40B6;
pub const NID_SCE_UTILITY_LOAD_MODULE: u32 = 0x2A2B_3DE0;
pub const NID_SCE_KERNEL_LOAD_MODULE: u32 = 0xB7F4_6618;
pub const NID_SCE_KERNEL_START_MODULE: u32 = 0x50F0_C1EC;
pub const NID_SCE_UTILS_MT19937_INIT: u32 = 0x3EE3_0821;
pub const NID_SCE_FONT_NEW_LIB: u32 = 0x67F1_7ED7;
pub const NID_SCE_FONT_GET_NUM_FONT_LIST: u32 = 0x27F6_E642;
pub const NID_SCE_FONT_GET_FONT_LIST: u32 = 0x099E_F33C;
pub const NID_SCE_FONT_OPEN: u32 = 0xA834_319D;
pub const NID_SCE_FONT_GET_FONT_INFO: u32 = 0x0DA7_535E;
pub const NID_SCE_FONT_CLOSE: u32 = 0x3AEA_8CB6;
pub const NID_SCE_FONT_GET_CHAR_INFO: u32 = 0xDCC8_0C2F;
pub const NID_SCE_FONT_GET_CHAR_GLYPH_IMAGE: u32 = 0x980F_4895;
pub const NID_SCE_FONT_DONE_LIB: u32 = 0x574B_6FBC;
pub const NID_SCE_RTC_GET_CURRENT_CLOCK_LOCAL_TIME: u32 = 0xE7C2_7D1B;
pub const NID_SCE_IMPOSE_SET_LANGUAGE_MODE: u32 = 0x36AA_6E91;
pub const NID_SCE_KERNEL_CPU_SUSPEND_INTR: u32 = 0x0929_68F4;
pub const NID_SCE_KERNEL_CPU_RESUME_INTR: u32 = 0x5F10_D406;
pub const NID_SCE_KERNEL_PRINTF: u32 = 0x13A5_ABEF;
pub const NID_SCE_KERNEL_CHANGE_THREAD_PRIORITY: u32 = 0x71BC_9871;
pub const NID_SCE_KERNEL_CREATE_VTIMER: u32 = 0x20FF_F560;
pub const NID_SCE_KERNEL_GET_MODULE_ID_BY_ADDR: u32 = 0xD8B7_3127;
pub const NID_SCE_KERNEL_CHANGE_CURRENT_THREAD_ATTR: u32 = 0xEA74_8E31;
pub const NID_SYSMEM_FE707FDF: u32 = 0xFE70_7FDF;
pub const NID_SYSMEM_DB83A952: u32 = 0xDB83_A952;
pub const NID_SCE_KERNEL_FREE_MEMORY_BLOCK: u32 = 0x50F6_1D8A;
pub const NID_SCE_KERNEL_SET_COMPILED_SDK_VER: u32 = 0x1B42_17BC;
pub const NID_SCE_KERNEL_SET_COMPILER_VER: u32 = 0xF77D_77CB;
pub const NID_SCE_KERNEL_SUSPEND_DISPATCH_THREAD: u32 = 0x3AD5_8B8C;
pub const NID_SCE_KERNEL_RESUME_DISPATCH_THREAD: u32 = 0x27E2_2EC2;
pub const NID_SCE_KERNEL_WAKEUP_THREAD: u32 = 0xD59E_AD2F;
pub const NID_SCE_KERNEL_ICACHE_INVALIDATE_RANGE: u32 = 0xC2DF_770E;
pub const NID_SCE_KERNEL_ICACHE_INVALIDATE_ALL: u32 = 0x920F_104A;
pub const NID_SCE_KERNEL_EXIT_DELETE_THREAD: u32 = 0x809C_E29B;
pub const NID_SCE_KERNEL_SET_VTIMER_HANDLER_WIDE: u32 = 0x53B0_0E9A;
pub const NID_SCE_KERNEL_MEMSET: u32 = 0xA089_ECA4;
pub const NID_SCE_AUDIO_CHANGE_CH_VOL: u32 = 0xB7E1_D8E7;
pub const NID_SCE_AUDIO_CHANGE_CH_CFG: u32 = 0x95FD_0C2D;
pub const NID_SCE_SAS_INIT: u32 = 0x4277_8A9F;
pub const NID_SCE_SAS_SET_PITCH: u32 = 0xAD84_D37F;
pub const NID_SCE_SAS_SET_VOLUME: u32 = 0x440C_A7D8;
pub const NID_SCE_SAS_SET_SIMPLE_ADSR: u32 = 0xCBCD_4F79;
pub const NID_SCE_SAS_SET_KEY_OFF: u32 = 0xA0CF_2FA4;
pub const NID_SCE_SAS_CORE: u32 = 0xA358_9D81;
pub const NID_SCE_SAS_GET_END_FLAG: u32 = 0x68A4_6B95;
pub const NID_SCE_SAS_REV_PARAM: u32 = 0x267A_6DD2;
pub const NID_SCE_SAS_REV_TYPE: u32 = 0x33D4_AB37;
pub const NID_SCE_SAS_SET_KEY_ON: u32 = 0x76F0_1ACA;
pub const NID_SCE_SAS_SET_VOICE: u32 = 0x9994_4089;
pub const NID_SCE_SAS_REV_EVOL: u32 = 0xD5A2_29C9;
pub const NID_SCE_SAS_GET_OUTPUT_MODE: u32 = 0xE175_EF66;
pub const NID_SCE_SAS_REV_VON: u32 = 0xF983_B186;
pub const NID_SCE_ATRAC_GET_BUFFER_INFO_FOR_RESETTING: u32 = 0x2DD3_E298;
pub const NID_SCE_ATRAC_GET_STREAM_DATA_INFO: u32 = 0x5D26_8707;
pub const NID_SCE_ATRAC_RESET_PLAY_POSITION: u32 = 0x644E_5607;
pub const NID_SCE_ATRAC_SET_LOOP_NUM: u32 = 0x8681_20B5;
pub const NID_SCE_ATRAC_GET_SOUND_SAMPLE: u32 = 0xA2BB_A8BE;
pub const NID_SCE_ATRAC_GET_BITRATE: u32 = 0xA554_A158;
pub const NID_SCE_ATRAC_GET_NEXT_DECODE_POSITION: u32 = 0xE23E_3A35;
pub const NID_SCE_ATRAC_GET_LOOP_STATUS: u32 = 0xFAA4_F89B;
pub const NID_SCE_KERNEL_POLL_SEMA: u32 = 0x58B1_F937;
pub const NID_SCE_KERNEL_POLL_EF: u32 = 0x30FD_48F0;
pub const NID_SCE_KERNEL_EXIT_THREAD: u32 = 0xAA73_C935;
pub const NID_SCE_KERNEL_DELAY_THREAD_US: u32 = 0xCEAD_EB47;
pub const NID_SCE_KERNEL_START_VTIMER: u32 = 0xC68D_9437;
pub const NID_SCE_MPEG_GET_ATRAC_AU: u32 = 0xE1CE_83A7;
pub const NID_SCE_MPEG_GET_AVC_AU: u32 = 0xFE24_6728;
pub const NID_SCE_MPEG_DELETE: u32 = 0x606A_4649;
pub const NID_SCE_MPEG_ATRAC_DECODE: u32 = 0x800C_44DF;
pub const NID_SCE_MPEG_INIT: u32 = 0x682A_619B;
pub const NID_SCE_MPEG_FINISH: u32 = 0x8746_24D6;
pub const NID_SCE_MPEG_QUERY_MEM_SIZE: u32 = 0xC132_E22F;
pub const NID_SCE_MPEG_CREATE: u32 = 0xD8C5_F121;
pub const NID_SCE_MPEG_RINGBUFFER_QUERY_MEM_SIZE: u32 = 0xD7A2_9F46;
pub const NID_SCE_MPEG_RINGBUFFER_CONSTRUCT: u32 = 0x3729_5ED8;
pub const NID_SCE_MPEG_RINGBUFFER_DESTRUCT: u32 = 0x1340_7F13;
pub const NID_SCE_MPEG_RINGBUFFER_AVAILABLE_SIZE: u32 = 0xB5F6_DC87;
pub const NID_SCE_MPEG_RINGBUFFER_PUT: u32 = 0xB240_A59E;
pub const NID_SCE_MPEG_QUERY_STREAM_OFFSET: u32 = 0x21FF_80E4;
pub const NID_SCE_MPEG_QUERY_STREAM_SIZE: u32 = 0x611E_9E11;
pub const NID_SCE_MPEG_REGIST_STREAM: u32 = 0x4256_0F23;
pub const NID_SCE_MPEG_UNREGIST_STREAM: u32 = 0x591A_4AA2;
pub const NID_SCE_MPEG_FLUSH_ALL_STREAM: u32 = 0x707B_7629;
pub const NID_SCE_MPEG_MALLOC_AVC_ES_BUF: u32 = 0xA780_CF7E;
pub const NID_SCE_MPEG_FREE_AVC_ES_BUF: u32 = 0xCEB8_70B1;
pub const NID_SCE_MPEG_INIT_AU: u32 = 0x167A_FD9E;
pub const NID_SCE_MPEG_QUERY_ATRAC_ES_SIZE: u32 = 0xF8DC_B679;
pub const NID_SCE_MPEG_AVC_QUERY_YCBCR_SIZE: u32 = 0x211A_057C;
pub const NID_SCE_MPEG_AVC_INIT_YCBCR: u32 = 0x6717_9B1B;
pub const NID_SCE_MPEG_AVC_DECODE_YCBCR: u32 = 0xF0EB_1125;
pub const NID_SCE_MPEG_AVC_DECODE_STOP_YCBCR: u32 = 0xF293_0C9C;
pub const NID_SCE_MPEG_AVC_DECODE_DETAIL: u32 = 0x0F6C_18D7;
pub const NID_SCE_MPEG_AVC_CONVERT_TO_YUV420: u32 = 0xF5E7_EA31;
pub const NID_SCE_JPEG_CSC: u32 = 0x67F0_ED84;
pub const NID_SCE_KERNEL_GET_THREAD_CURRENT_PRIORITY: u32 = 0x94AA_61EE;
pub const NID_SCE_KERNEL_TERMINATE_DELETE_THREAD: u32 = 0x383F_7BCC;
pub const NID_SCE_KERNEL_DELETE_EF: u32 = 0xEF9E_4C70;
pub const NID_SCE_KERNEL_POWER_TICK: u32 = 0x090C_CB3F;
pub const NID_SCE_POWER_TICK: u32 = 0xA858_80D0;
pub const NID_SCE_UTILITY_UNLOAD_AV_MODULE: u32 = 0xE49B_FE92;
pub const NID_SCE_AUDIO_GET_CH_REST_LEN: u32 = 0xB011_922F;

pub fn nid_name(nid: u32) -> &'static str {
    match nid {
        NID_SCE_KERNEL_CREATE_MUTEX => "sceKernelCreateMutex",
        NID_SCE_KERNEL_LOCK_MUTEX => "sceKernelLockMutex",
        NID_SCE_KERNEL_UNLOCK_MUTEX => "sceKernelUnlockMutex",
        NID_SCE_UTILITY_OSK_INIT => "sceUtilityOskInitStart",
        NID_SCE_UTILITY_OSK_GET_STATUS => "sceUtilityOskGetStatus",
        NID_SCE_UTILITY_OSK_UPDATE => "sceUtilityOskUpdate",
        NID_SCE_UTILITY_OSK_SHUTDOWN => "sceUtilityOskShutdownStart",
        NID_SCE_KERNEL_EXIT_GAME => "sceKernelExitGame",
        NID_SCE_KERNEL_CREATE_THREAD => "sceKernelCreateThread",
        NID_SCE_KERNEL_START_THREAD => "sceKernelStartThread",
        NID_SCE_KERNEL_DELAY_THREAD => "sceKernelDelayThread",
        NID_SCE_KERNEL_DELAY_THREAD_CB => "sceKernelDelayThreadCB",
        NID_SCE_UMD_ACTIVATE => "sceUmdActivate",
        NID_SCE_UMD_GET_DRIVE_STAT => "sceUmdGetDriveStat",
        NID_SCE_UMD_WAIT_DRIVE_STAT_CB => "sceUmdWaitDriveStatCB",
        NID_SCE_UMD_CHECK_MEDIUM => "sceUmdCheckMedium",
        NID_SCE_KERNEL_GET_THREAD_ID => "sceKernelGetThreadId",
        NID_SCE_KERNEL_CREATE_SEMA => "sceKernelCreateSema",
        NID_SCE_KERNEL_WAIT_SEMA => "sceKernelWaitSema",
        NID_SCE_KERNEL_WAIT_SEMA_CB => "sceKernelWaitSemaCB",
        NID_SCE_KERNEL_CLEAR_EF => "sceKernelClearEventFlag",
        NID_SCE_KERNEL_SIGNAL_SEMA => "sceKernelSignalSema",
        NID_SCE_KERNEL_DELETE_SEMA => "sceKernelDeleteSema",
        NID_SCE_KERNEL_CREATE_EF => "sceKernelCreateEventFlag",
        NID_SCE_KERNEL_SET_EF => "sceKernelSetEventFlag",
        NID_SCE_KERNEL_WAIT_EF => "sceKernelWaitEventFlag",
        NID_SCE_KERNEL_ALLOC_PART_MEM => "sceKernelAllocPartitionMemory",
        NID_SCE_KERNEL_VOLATILE_MEM_LOCK => "sceKernelVolatileMemLock",
        NID_SCE_KERNEL_VOLATILE_MEM_UNLOCK => "sceKernelVolatileMemUnlock",
        NID_SCE_KERNEL_GET_BLOCK_HEAD_ADDR => "sceKernelGetBlockHeadAddr",
        NID_SCE_KERNEL_FREE_PART_MEM => "sceKernelFreePartitionMemory",
        NID_SCE_KERNEL_MAX_FREE_MEM_SIZE => "sceKernelMaxFreeMemSize",
        NID_SCE_KERNEL_TOTAL_FREE_MEM_SIZE => "sceKernelTotalFreeMemSize",
        NID_SCE_DISPLAY_WAIT_VBLANK_START => "sceDisplayWaitVblankStart",
        NID_SCE_DISPLAY_WAIT_VBLANK_START_CB => "sceDisplayWaitVblankStartCB",
        NID_SCE_DISPLAY_SET_FRAME_BUF => "sceDisplaySetFrameBuf",
        NID_SCE_CTRL_READ_BUFFER_POSITIVE => "sceCtrlReadBufferPositive",
        NID_SCE_CTRL_PEEK_BUFFER_POSITIVE => "sceCtrlPeekBufferPositive",
        NID_SCE_IO_OPEN => "sceIoOpen",
        NID_SCE_IO_READ => "sceIoRead",
        NID_SCE_IO_LSEEK => "sceIoLseek",
        NID_SCE_IO_LSEEK32 => "sceIoLseek32",
        NID_SCE_IO_CLOSE => "sceIoClose",
        NID_SCE_IO_IOCTL => "sceIoDevctl",
        NID_SCE_IO_GET_LBA => "sceKernelDcacheInvalidateRange",
        NID_SCE_IO_GETSTAT => "sceIoGetstat",
        NID_SCE_AUDIO_CH_RESERVE => "sceAudioChReserve",
        NID_SCE_AUDIO_OUTPUT_PANNED_BLOCKING => "sceAudioOutputPannedBlocking",
        NID_SCE_AUDIO_CH_RELEASE => "sceAudioChRelease",
        NID_SCE_AUDIO_SET_CH_DATA_LEN => "sceAudioSetChannelDataLen",
        NID_SCE_ATRAC_SET_DATA_GET_ID => "sceAtracSetDataAndGetID",
        NID_SCE_ATRAC_DECODE_DATA => "sceAtracDecodeData",
        NID_SCE_ATRAC_GET_REMAIN_FRAME => "sceAtracGetRemainFrame",
        NID_SCE_ATRAC_RELEASE_ID => "sceAtracReleaseAtracID",
        NID_SCE_UTILITY_SAVEDATA_INIT => "sceUtilitySavedataInitStart",
        NID_SCE_UTILITY_SAVEDATA_GET_STATUS => "sceUtilitySavedataGetStatus",
        NID_SCE_UTILITY_SAVEDATA_UPDATE => "sceUtilitySavedataUpdate",
        NID_SCE_UTILITY_SAVEDATA_SHUTDOWN => "sceUtilitySavedataShutdownStart",
        NID_SCE_GE_LIST_ENQUEUE => "sceGeListEnQueue",
        NID_SCE_GE_LIST_SYNC => "sceGeListSync",
        NID_SCE_GE_DRAW_SYNC => "sceGeDrawSync",
        NID_SCE_GE_SET_CALLBACK => "sceGeSetCallback",
        NID_SCE_GE_EDRAM_SET_ADDR_TRANS => "sceGeEdramSetAddrTranslation",
        NID_SCE_GE_EDRAM_GET_ADDR => "sceGeEdramGetAddr",
        NID_SCE_GE_EDRAM_GET_SIZE => "sceGeEdramGetSize",
        NID_SCE_KERNEL_LIBC_CLOCK => "sceKernelLibcClock",
        NID_SCE_DISPLAY_SET_MODE => "sceDisplaySetMode",
        NID_SCE_CTRL_SET_SAMPLING_CYCLE => "sceCtrlSetSamplingCycle",
        NID_SCE_CTRL_SET_SAMPLING_MODE => "sceCtrlSetSamplingMode",
        NID_SCE_KERNEL_CREATE_CALLBACK => "sceKernelCreateCallback",
        NID_SCE_KERNEL_SLEEP_THREAD_CB => "sceKernelSleepThreadCB",
        NID_SCE_KERNEL_REGISTER_EXIT_CB => "sceKernelRegisterExitCallback",
        NID_SCE_KERNEL_DCACHE_WRITEBACK_ALL => "sceKernelDcacheWritebackAll",
        NID_SCE_KERNEL_DCACHE_WRITEBACK_INVALIDATE_ALL => "sceKernelDcacheWritebackInvalidateAll",
        NID_SCE_DMAC_MEMCPY => "sceDmacMemcpy",
        NID_SCE_UTILITY_GET_SYS_PARAM_INT => "sceUtilityGetSystemParamInt",
        NID_SCE_POWER_REGISTER_CB => "scePowerRegisterCallback",
        NID_SCE_OPENPSID_GET => "sceOpenPSIDGetOpenPSID",
        NID_SCE_INTR_REGISTER_SUB => "sceKernelRegisterSubIntrHandler",
        NID_SCE_INTR_ENABLE_SUB => "sceKernelEnableSubIntr",
        NID_SCE_INTR_RELEASE_SUB => "sceKernelReleaseSubIntrHandler",
        NID_SCE_IO_READ_ASYNC => "sceIoReadAsync",
        NID_SCE_IO_WAIT_ASYNC => "sceIoWaitAsync",
        NID_SCE_IO_POLL_ASYNC => "sceIoPollAsync",
        NID_SCE_IO_CLOSE_ASYNC => "sceIoCloseAsync",
        NID_SCE_UTILITY_LOAD_MODULE => "sceUtilityLoadModule",
        NID_SCE_KERNEL_LOAD_MODULE => "sceKernelLoadModule",
        NID_SCE_KERNEL_START_MODULE => "sceKernelStartModule",
        NID_SCE_UTILS_MT19937_INIT => "sceKernelUtilsMt19937Init",
        NID_SCE_FONT_NEW_LIB => "sceFontNewLib",
        NID_SCE_FONT_GET_NUM_FONT_LIST => "sceFontGetNumFontList",
        NID_SCE_FONT_GET_FONT_LIST => "sceFontGetFontList",
        NID_SCE_FONT_OPEN => "sceFontOpen",
        NID_SCE_FONT_GET_FONT_INFO => "sceFontGetFontInfo",
        NID_SCE_FONT_CLOSE => "sceFontClose",
        NID_SCE_FONT_GET_CHAR_INFO => "sceFontGetCharInfo",
        NID_SCE_FONT_GET_CHAR_GLYPH_IMAGE => "sceFontGetCharGlyphImage",
        NID_SCE_FONT_DONE_LIB => "sceFontDoneLib",
        NID_SCE_RTC_GET_CURRENT_CLOCK_LOCAL_TIME => "sceRtcGetCurrentClockLocalTime",
        NID_SCE_IMPOSE_SET_LANGUAGE_MODE => "sceImposeSetLanguageMode",
        NID_SCE_KERNEL_CPU_SUSPEND_INTR => "sceKernelCpuSuspendIntr",
        NID_SCE_KERNEL_CPU_RESUME_INTR => "sceKernelCpuResumeIntr",
        NID_SCE_KERNEL_PRINTF => "sceKernelPrintf",
        NID_SCE_KERNEL_CHANGE_THREAD_PRIORITY => "sceKernelChangeThreadPriority",
        NID_SCE_KERNEL_CREATE_VTIMER => "sceKernelCreateVTimer",
        NID_SCE_KERNEL_GET_MODULE_ID_BY_ADDR => "sceKernelGetModuleIdByAddress",
        NID_SCE_KERNEL_CHANGE_CURRENT_THREAD_ATTR => "sceKernelChangeCurrentThreadAttr",
        NID_SYSMEM_FE707FDF => "sceKernelAllocMemoryBlock",
        NID_SYSMEM_DB83A952 => "sceKernelGetMemoryBlockAddr",
        NID_SCE_KERNEL_FREE_MEMORY_BLOCK => "sceKernelFreeMemoryBlock",
        NID_SCE_KERNEL_SET_COMPILED_SDK_VER => "sceKernelSetCompiledSdkVersion603_605",
        NID_SCE_KERNEL_SET_COMPILER_VER => "sceKernelSetCompilerVersion",
        NID_SCE_KERNEL_SUSPEND_DISPATCH_THREAD => "sceKernelSuspendDispatchThread",
        NID_SCE_KERNEL_RESUME_DISPATCH_THREAD => "sceKernelResumeDispatchThread",
        NID_SCE_KERNEL_WAKEUP_THREAD => "sceKernelWakeupThread",
        NID_SCE_KERNEL_ICACHE_INVALIDATE_RANGE => "sceKernelIcacheInvalidateRange",
        NID_SCE_KERNEL_ICACHE_INVALIDATE_ALL => "sceKernelIcacheInvalidateAll",
        NID_SCE_KERNEL_EXIT_DELETE_THREAD => "sceKernelExitDeleteThread",
        NID_SCE_KERNEL_SET_VTIMER_HANDLER_WIDE => "sceKernelSetVTimerHandlerWide",
        NID_SCE_KERNEL_MEMSET => "sceKernelMemset",
        NID_SCE_AUDIO_CHANGE_CH_VOL => "sceAudioChangeChannelVolume",
        NID_SCE_AUDIO_CHANGE_CH_CFG => "sceAudioChangeChannelConfig",
        NID_SCE_SAS_INIT => "__sceSasInit",
        NID_SCE_SAS_SET_PITCH => "__sceSasSetPitch",
        NID_SCE_SAS_SET_VOLUME => "__sceSasSetVolume",
        NID_SCE_SAS_SET_SIMPLE_ADSR => "__sceSasSetSimpleADSR",
        NID_SCE_SAS_SET_KEY_OFF => "__sceSasSetKeyOff",
        NID_SCE_SAS_CORE => "__sceSasCore",
        NID_SCE_SAS_GET_END_FLAG => "__sceSasGetEndFlag",
        NID_SCE_SAS_REV_PARAM => "__sceSasRevParam",
        NID_SCE_SAS_REV_TYPE => "__sceSasRevType",
        NID_SCE_SAS_SET_KEY_ON => "__sceSasSetKeyOn",
        NID_SCE_SAS_SET_VOICE => "__sceSasSetVoice",
        NID_SCE_SAS_REV_EVOL => "__sceSasRevEVOL",
        NID_SCE_SAS_GET_OUTPUT_MODE => "__sceSasGetOutputmode",
        NID_SCE_SAS_REV_VON => "__sceSasRevVON",
        NID_SCE_ATRAC_GET_BUFFER_INFO_FOR_RESETTING => "sceAtracGetBufferInfoForResetting",
        NID_SCE_ATRAC_GET_STREAM_DATA_INFO => "sceAtracGetStreamDataInfo",
        NID_SCE_ATRAC_RESET_PLAY_POSITION => "sceAtracResetPlayPosition",
        NID_SCE_ATRAC_SET_LOOP_NUM => "sceAtracSetLoopNum",
        NID_SCE_ATRAC_GET_SOUND_SAMPLE => "sceAtracGetSoundSample",
        NID_SCE_ATRAC_GET_BITRATE => "sceAtracGetBitrate",
        NID_SCE_ATRAC_GET_NEXT_DECODE_POSITION => "sceAtracGetNextDecodePosition",
        NID_SCE_ATRAC_GET_LOOP_STATUS => "sceAtracGetLoopStatus",
        NID_SCE_KERNEL_POLL_SEMA => "sceKernelPollSema",
        NID_SCE_KERNEL_POLL_EF => "sceKernelPollEventFlag",
        NID_SCE_KERNEL_EXIT_THREAD => "sceKernelExitThread",
        NID_SCE_KERNEL_DELAY_THREAD_US => "sceKernelDelayThread",
        NID_SCE_KERNEL_START_VTIMER => "sceKernelStartVTimer",
        NID_SCE_MPEG_GET_ATRAC_AU => "sceMpegGetAtracAu",
        NID_SCE_MPEG_GET_AVC_AU => "sceMpegGetAvcAu",
        NID_SCE_MPEG_DELETE => "sceMpegDelete",
        NID_SCE_MPEG_ATRAC_DECODE => "sceMpegAtracDecode",
        NID_SCE_MPEG_INIT => "sceMpegInit",
        NID_SCE_MPEG_FINISH => "sceMpegFinish",
        NID_SCE_MPEG_QUERY_MEM_SIZE => "sceMpegQueryMemSize",
        NID_SCE_MPEG_CREATE => "sceMpegCreate",
        NID_SCE_MPEG_RINGBUFFER_QUERY_MEM_SIZE => "sceMpegRingbufferQueryMemSize",
        NID_SCE_MPEG_RINGBUFFER_CONSTRUCT => "sceMpegRingbufferConstruct",
        NID_SCE_MPEG_RINGBUFFER_DESTRUCT => "sceMpegRingbufferDestruct",
        NID_SCE_MPEG_RINGBUFFER_AVAILABLE_SIZE => "sceMpegRingbufferAvailableSize",
        NID_SCE_MPEG_RINGBUFFER_PUT => "sceMpegRingbufferPut",
        NID_SCE_MPEG_QUERY_STREAM_OFFSET => "sceMpegQueryStreamOffset",
        NID_SCE_MPEG_QUERY_STREAM_SIZE => "sceMpegQueryStreamSize",
        NID_SCE_MPEG_REGIST_STREAM => "sceMpegRegistStream",
        NID_SCE_MPEG_UNREGIST_STREAM => "sceMpegUnRegistStream",
        NID_SCE_MPEG_FLUSH_ALL_STREAM => "sceMpegFlushAllStream",
        NID_SCE_MPEG_MALLOC_AVC_ES_BUF => "sceMpegMallocAvcEsBuf",
        NID_SCE_MPEG_FREE_AVC_ES_BUF => "sceMpegFreeAvcEsBuf",
        NID_SCE_MPEG_INIT_AU => "sceMpegInitAu",
        NID_SCE_MPEG_QUERY_ATRAC_ES_SIZE => "sceMpegQueryAtracEsSize",
        NID_SCE_MPEG_AVC_QUERY_YCBCR_SIZE => "sceMpegAvcQueryYCbCrSize",
        NID_SCE_MPEG_AVC_INIT_YCBCR => "sceMpegAvcInitYCbCr",
        NID_SCE_MPEG_AVC_DECODE_YCBCR => "sceMpegAvcDecodeYCbCr",
        NID_SCE_MPEG_AVC_DECODE_STOP_YCBCR => "sceMpegAvcDecodeStopYCbCr",
        NID_SCE_MPEG_AVC_DECODE_DETAIL => "sceMpegAvcDecodeDetail",
        NID_SCE_MPEG_AVC_CONVERT_TO_YUV420 => "sceMpegAvcConvertToYuv420",
        NID_SCE_JPEG_CSC => "sceJpegCsc",
        NID_SCE_KERNEL_GET_THREAD_CURRENT_PRIORITY => "sceKernelGetThreadCurrentPriority",
        NID_SCE_KERNEL_TERMINATE_DELETE_THREAD => "sceKernelTerminateDeleteThread",
        NID_SCE_KERNEL_DELETE_EF => "sceKernelDeleteEventFlag",
        NID_SCE_KERNEL_POWER_TICK => "sceKernelPowerTick",
        NID_SCE_POWER_TICK => "scePowerTick",
        NID_SCE_UTILITY_UNLOAD_AV_MODULE => "sceUtilityUnloadAvModule",
        NID_SCE_AUDIO_GET_CH_REST_LEN => "sceAudioGetChannelRestLength",
        _ => "unknown_nid",
    }
}

pub fn dispatch(nid: u32, cpu: &mut CpuState, mem: &mut PspMemory) {
    match nid {
        NID_SCE_KERNEL_CREATE_MUTEX => {
            let id = cpu.next_block_id;
            cpu.next_block_id += 1;
            let count = cpu.gpr[6];
            cpu.mutexes.insert(id, crate::cpu::PspMutex {
                owner: if count != 0 { cpu.current_thread_idx } else { None },
                count,
                recursive: cpu.gpr[5] & 0x200 != 0,
            });
            cpu.gpr[2] = id;
        }
        NID_SCE_KERNEL_LOCK_MUTEX => {
            let id = cpu.gpr[4];
            let count = cpu.gpr[5];
            let Some(mutex) = cpu.mutexes.get_mut(&id) else { cpu.gpr[2] = 0x8002_01C3; return; };
            if count == 0 || (!mutex.recursive && count != 1) { cpu.gpr[2] = 0x8002_00D2; return; }
            if mutex.count == 0 {
                mutex.owner = cpu.current_thread_idx;
                mutex.count = count;
                cpu.gpr[2] = 0;
            } else if mutex.owner == cpu.current_thread_idx {
                if !mutex.recursive { cpu.gpr[2] = 0x8002_01C8; }
                else if let Some(total) = mutex.count.checked_add(count) { mutex.count = total; cpu.gpr[2] = 0; }
                else { cpu.gpr[2] = 0x8002_01C6; }
            } else if let Some(cur) = cpu.current_thread_idx {
                cpu.threads[cur].waiting_mutex = Some((id, count));
                cpu.gpr[2] = 0;
                cpu.yield_thread_from_stub();
            } else { cpu.gpr[2] = 0x8002_01C4; }
        }
        NID_SCE_KERNEL_UNLOCK_MUTEX => {
            let id = cpu.gpr[4];
            let count = cpu.gpr[5];
            let Some(mutex) = cpu.mutexes.get_mut(&id) else { cpu.gpr[2] = 0x8002_01C3; return; };
            if mutex.count == 0 || mutex.owner != cpu.current_thread_idx { cpu.gpr[2] = 0x8002_01C5; return; }
            if count == 0 || count > mutex.count { cpu.gpr[2] = 0x8002_01C7; return; }
            mutex.count -= count;
            if mutex.count == 0 {
                mutex.owner = None;
                if let Some((index, thread)) = cpu.threads.iter_mut().enumerate().find(|(_, t)| t.waiting_mutex.is_some_and(|(wid, _)| wid == id)) {
                    let (_, need) = thread.waiting_mutex.take().unwrap();
                    mutex.owner = Some(index);
                    mutex.count = need;
                    thread.gpr[2] = 0;
                }
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_UTILITY_OSK_INIT => cpu.gpr[2] = cpu.osk.init(mem, cpu.gpr[4]),
        NID_SCE_UTILITY_OSK_GET_STATUS => cpu.gpr[2] = cpu.osk.status(mem),
        NID_SCE_UTILITY_OSK_UPDATE => cpu.gpr[2] = 0,
        NID_SCE_UTILITY_OSK_SHUTDOWN => cpu.gpr[2] = cpu.osk.shutdown(mem),
        NID_SCE_KERNEL_EXIT_GAME => {
            cpu.running = false;
            cpu.gpr[2] = 0;
            cpu.hle_logs.push("[HLE] sceKernelExitGame()".into());
        }
        NID_SCE_KERNEL_CREATE_THREAD => {
            let entry = cpu.gpr[5];
            let priority = cpu.gpr[6] as i32;
            let thid = cpu.next_thread_id;
            cpu.next_thread_id += 1;
            let mut gpr = [0u32; 32];
            gpr[28] = cpu.gpr[28]; // preserve $gp
            gpr[29] = 0x083F_0000u32.saturating_sub(thid * 0x0001_0000);
            gpr[31] = crate::cpu::RETURN_SENTINEL;
            cpu.threads.push(crate::cpu::PspThread {
                id: thid,
                entry,
                gpr,
                fpr: [0.0; 32],
                vfpu: [0.0; 128],
                vfpu_prefix: [0xe4, 0xe4, 0],
                vfpu_cc: 0,
                fcr31_cc: false,
                fcr31: 0,
                lo: 0,
                hi: 0,
                pc: entry,
                started: false,
                priority,
                waiting_sema: None,
                waiting_ef: None,
                waiting_mutex: None,
                waiting_frame: false,
                waiting_vblank: false,
                wait_vblanks: 0,
                delay_until: None,
                sleeping: false,
                wakeup_count: 0,
            });
            cpu.hle_logs.push(format!(
                "[HLE] sceKernelCreateThread(entry=0x{entry:08X}) -> thid={thid}"
            ));
            cpu.gpr[2] = thid;
        }
        NID_SCE_KERNEL_START_THREAD => {
            let thid = cpu.gpr[4];
            let arglen = cpu.gpr[5];
            let argp = cpu.gpr[6];
            if let Some(t) = cpu.threads.iter_mut().find(|t| t.id == thid) {
                let mut child_argp = argp;
                if arglen > 0 && argp != 0 && arglen <= 4096 {
                    let aligned = (arglen + 15) & !15;
                    t.gpr[29] = t.gpr[29].saturating_sub(aligned);
                    let dst = t.gpr[29];
                    for i in 0..arglen {
                        mem.write_u8(dst.wrapping_add(i), mem.read_u8(argp.wrapping_add(i)));
                    }
                    child_argp = dst;
                }
                t.gpr[4] = arglen;
                t.gpr[5] = child_argp;
                t.pc = t.entry;
                t.delay_until = None;
                t.started = true;
                cpu.hle_logs.push(format!(
                    "[HLE] sceKernelStartThread(thid={thid}, entry=0x{:08X})",
                    t.entry
                ));
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_KERNEL_VOLATILE_MEM_LOCK => {
            // MHP3rd loads large monster motion data into the PSP's volatile
            // partition between the kernel stacks and user RAM. The game
            // expects both outputs even though the call itself returns zero.
            if cpu.gpr[5] != 0 {
                mem.write_u32(cpu.gpr[5], 0x0840_0000);
            }
            if cpu.gpr[6] != 0 {
                mem.write_u32(cpu.gpr[6], 0x0040_0000);
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_KERNEL_VOLATILE_MEM_UNLOCK => cpu.gpr[2] = 0,
        NID_SCE_KERNEL_ALLOC_PART_MEM | NID_SYSMEM_FE707FDF => {
            // The newer SysMem API takes size in a2, whereas the partition
            // API takes it in a3. Both must return a real block UID.
            let size = if nid == NID_SYSMEM_FE707FDF {
                cpu.gpr[6]
            } else {
                cpu.gpr[7].max(16)
            };
            let end = size.checked_add(15)
                .map(|n| n & !15)
                .and_then(|aligned| cpu.heap_next.checked_add(aligned));
            if let Some(end) = end.filter(|&end| size != 0 && end <= HEAP_END) {
                let addr = cpu.heap_next;
                cpu.heap_next = end;
                let id = cpu.next_block_id;
                cpu.next_block_id += 1;
                cpu.mem_blocks.insert(id, addr);
                cpu.gpr[2] = id;
            } else {
                cpu.gpr[2] = 0x8002_00D9u32; // SCE_KERNEL_ERROR_MEMBLOCK_ALLOC_FAILED
            }
        }
        NID_SCE_KERNEL_GET_BLOCK_HEAD_ADDR => {
            let id = cpu.gpr[4];
            cpu.gpr[2] = cpu.mem_blocks.get(&id).copied().unwrap_or(0);
        }
        NID_SYSMEM_DB83A952 => {
            // sceKernelGetMemoryBlockAddr(uid, &address) returns a status,
            // not the address itself. Leaving this output untouched made
            // MHP3rd initialize its character-model heap at address zero.
            let id = cpu.gpr[4];
            let out = cpu.gpr[5];
            if let Some(&addr) = cpu.mem_blocks.get(&id) {
                mem.write_u32(out, addr);
                cpu.gpr[2] = 0;
            } else {
                cpu.gpr[2] = 0x8002_00CB; // SCE_KERNEL_ERROR_UNKNOWN_UID
            }
        }
        NID_SCE_KERNEL_FREE_PART_MEM | NID_SCE_KERNEL_FREE_MEMORY_BLOCK => {
            let id = cpu.gpr[4];
            cpu.mem_blocks.remove(&id);
            cpu.gpr[2] = 0;
        }
        NID_SCE_KERNEL_MAX_FREE_MEM_SIZE | NID_SCE_KERNEL_TOTAL_FREE_MEM_SIZE => {
            cpu.gpr[2] = HEAP_END.saturating_sub(cpu.heap_next);
        }
        NID_SCE_DISPLAY_WAIT_VBLANK_START | NID_SCE_DISPLAY_WAIT_VBLANK_START_CB => {
            // Do not let a polling display thread terminate thread 0's VBlank early
            // after an instruction-quantum preemption while thread 0 is still mid-frame.
            let t0_busy = cpu.current_thread_idx == Some(1)
                && cpu.threads.first().is_some_and(CpuState::is_runnable);
            if matches!(cpu.current_thread_idx, Some(0) | Some(1))
                && !t0_busy
                && !cpu.delay_due_before_vblank()
            {
                cpu.vblank_wait = true;
            }
            if let Some(cur) = cpu.current_thread_idx {
                if cur < cpu.threads.len() {
                    cpu.threads[cur].waiting_frame = true;
                    cpu.threads[cur].waiting_vblank = true;
                }
            }
            cpu.gpr[2] = 0;
            cpu.yield_thread_from_stub();
        }
        NID_SCE_DISPLAY_SET_FRAME_BUF => {
            let addr = cpu.gpr[4];
            let buf_width = cpu.gpr[5];
            let pixel_fmt = cpu.gpr[6];
            if addr != 0 {
                cpu.ge.resolve_victory_frame(mem, addr, buf_width, pixel_fmt);
                cpu.display_fb_addr = addr;
                cpu.display_flip_count = cpu.display_flip_count.wrapping_add(1);
            }
            if buf_width > 0 {
                cpu.display_buf_width = buf_width;
            }
            cpu.display_pixel_format = pixel_fmt;
            cpu.gpr[2] = 0;
        }
        NID_SCE_CTRL_READ_BUFFER_POSITIVE | NID_SCE_CTRL_PEEK_BUFFER_POSITIVE => {
            let pad_ptr = cpu.gpr[4];
            let count = cpu.gpr[5].min(64);
            let mut buttons = cpu.ctrl_buttons;
            if buttons == 0 {
                buttons = cpu.character_save_flow.buttons();
            }
            if matches!(cpu.opening_movie_skip, OpeningMovieSkip::Pressing(_)) {
                buttons |= 0x2000; // PSP_CTRL_CIRCLE
            }
            for i in 0..count {
                let p = pad_ptr.wrapping_add(i * 16);
                if p != 0 {
                    mem.write_u32(p, (cpu.insn_count / 10) as u32); // TimeStamp
                    mem.write_u32(p + 4, buttons); // Buttons
                    mem.write_u8(p + 8, cpu.ctrl_lx); // Lx
                    mem.write_u8(p + 9, cpu.ctrl_ly); // Ly
                }
            }
            cpu.gpr[2] = count;
        }
        NID_SCE_KERNEL_DELAY_THREAD | NID_SCE_KERNEL_DELAY_THREAD_CB | NID_SCE_KERNEL_DELAY_THREAD_US => {
            cpu.delay_current_thread(cpu.gpr[4]);
            cpu.gpr[2] = 0;
            cpu.yield_thread_from_stub();
        }
        NID_SCE_UMD_ACTIVATE | NID_SCE_UMD_WAIT_DRIVE_STAT_CB => {
            cpu.gpr[2] = 0;
        }
        NID_SCE_UMD_GET_DRIVE_STAT => {
            // PSP_UMD_PRESENT (0x01) | PSP_UMD_READY (0x20) | PSP_UMD_READABLE (0x10)
            cpu.gpr[2] = 0x32;
        }
        NID_SCE_UMD_CHECK_MEDIUM => {
            cpu.gpr[2] = 1;
        }
        NID_SCE_KERNEL_CREATE_CALLBACK => {
            let id = cpu.next_block_id;
            cpu.next_block_id += 1;
            cpu.callbacks.insert(id, (cpu.gpr[5], cpu.gpr[6]));
            cpu.gpr[2] = id;
        }
        NID_SCE_KERNEL_SLEEP_THREAD_CB => {
            if let Some(cur) = cpu.current_thread_idx {
                if cur < cpu.threads.len() {
                    if cpu.threads[cur].wakeup_count > 0 {
                        cpu.threads[cur].wakeup_count -= 1;
                    } else {
                        cpu.threads[cur].sleeping = true;
                    }
                }
            }
            cpu.gpr[2] = 0;
            cpu.yield_thread_from_stub();
        }
        NID_SCE_KERNEL_REGISTER_EXIT_CB
        | NID_SCE_KERNEL_DCACHE_WRITEBACK_ALL
        | NID_SCE_KERNEL_DCACHE_WRITEBACK_INVALIDATE_ALL
        | NID_SCE_POWER_REGISTER_CB => {
            cpu.gpr[2] = 0;
        }
        NID_SCE_INTR_REGISTER_SUB => {
            let intno = cpu.gpr[4];
            let subno = cpu.gpr[5];
            let handler = cpu.gpr[6];
            let arg = cpu.gpr[7];
            let enabled = cpu.sub_intrs.get(&(intno, subno)).is_some_and(|h| h.enabled);
            cpu.sub_intrs.insert(
                (intno, subno),
                crate::cpu::SubIntrHandler {
                    handler,
                    arg,
                    enabled,
                },
            );
            cpu.hle_logs.push(format!(
                "[HLE] sceKernelRegisterSubIntrHandler(int={intno}, sub={subno}, fn=0x{handler:08X})"
            ));
            cpu.gpr[2] = 0;
        }
        NID_SCE_INTR_ENABLE_SUB => {
            let intno = cpu.gpr[4];
            let subno = cpu.gpr[5];
            if let Some(h) = cpu.sub_intrs.get_mut(&(intno, subno)) {
                h.enabled = true;
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_INTR_RELEASE_SUB => {
            let intno = cpu.gpr[4];
            let subno = cpu.gpr[5];
            cpu.sub_intrs.remove(&(intno, subno));
            cpu.gpr[2] = 0;
        }
        NID_SCE_UTILITY_GET_SYS_PARAM_INT => {
            let param_id = cpu.gpr[4];
            let out_ptr = cpu.gpr[5];
            let val = match param_id {
                8 => 1, // Language: English
                9 => 1, // Button assignment: Cross = confirm
                _ => 0,
            };
            if out_ptr != 0 {
                mem.write_u32(out_ptr, val);
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_OPENPSID_GET => {
            let out_ptr = cpu.gpr[4];
            if out_ptr != 0 {
                mem.write_bytes(out_ptr, &[0x11; 16]);
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_KERNEL_GET_THREAD_ID => {
            cpu.gpr[2] = cpu
                .current_thread_idx
                .and_then(|i| cpu.threads.get(i))
                .map(|t| t.id)
                .unwrap_or(1);
        }
        NID_SCE_KERNEL_CREATE_SEMA => {
            let init_val = cpu.gpr[6] as i32;
            let id = cpu.next_block_id;
            cpu.next_block_id += 1;
            cpu.semas.insert(id, init_val);
            cpu.gpr[2] = id;
        }
        NID_SCE_KERNEL_CREATE_EF => {
            let init_pattern = cpu.gpr[5];
            let id = cpu.next_block_id;
            cpu.next_block_id += 1;
            cpu.event_flags.insert(id, init_pattern);
            cpu.gpr[2] = id;
        }
        NID_SCE_KERNEL_WAIT_SEMA | NID_SCE_KERNEL_WAIT_SEMA_CB => {
            let id = cpu.gpr[4];
            let need = (cpu.gpr[5] as i32).max(1);
            let Some(&cur_val) = cpu.semas.get(&id) else {
                cpu.gpr[2] = 0x8002_01B6; // SCE_KERNEL_ERROR_UNKNOWN_SEMID
                return;
            };
            if cur_val >= need {
                cpu.semas.insert(id, cur_val - need);
                cpu.gpr[2] = 0;
            } else {
                // Block current thread until signaled (if another runnable thread exists)
                let has_other = cpu.threads.iter().enumerate().any(|(i, t)| {
                    Some(i) != cpu.current_thread_idx
                        && t.started
                        && !t.sleeping
                        && t.waiting_sema.is_none()
                        && t.waiting_ef.is_none()
                        && t.waiting_mutex.is_none()
                });
                if has_other {
                    if let Some(cur_idx) = cpu.current_thread_idx {
                        cpu.threads[cur_idx].waiting_sema = Some((id, need));
                    }
                    cpu.gpr[2] = 0;
                    cpu.yield_thread_from_stub();
                } else {
                    cpu.gpr[2] = 0;
                }
            }
        }
        NID_SCE_KERNEL_SIGNAL_SEMA => {
            let id = cpu.gpr[4];
            let add = cpu.gpr[5] as i32;
            let Some(&prev) = cpu.semas.get(&id) else {
                cpu.gpr[2] = 0x8002_01B6; // SCE_KERNEL_ERROR_UNKNOWN_SEMID
                return;
            };
            let val = prev + add;
            cpu.semas.insert(id, val);
            // Wake first thread waiting on this semaphore if enough count
            if let Some(t) = cpu
                .threads
                .iter_mut()
                .find(|t| matches!(t.waiting_sema, Some((wid, need)) if wid == id && val >= need))
            {
                if let Some((_, need)) = t.waiting_sema.take() {
                    cpu.semas.insert(id, val - need);
                }
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_KERNEL_WAIT_EF => {
            let id = cpu.gpr[4];
            let bits = cpu.gpr[5];
            let mode = cpu.gpr[6];
            let out_ptr = cpu.gpr[7];
            let Some(&cur) = cpu.event_flags.get(&id) else {
                cpu.gpr[2] = 0x8002_01B5; // SCE_KERNEL_ERROR_UNKNOWN_EVFID
                return;
            };
            let matched = if (mode & 0x01) != 0 {
                (cur & bits) != 0
            } else {
                (cur & bits) == bits
            };
            if matched {
                if out_ptr != 0 {
                    mem.write_u32(out_ptr, cur);
                }
                if (mode & 0x20) != 0 {
                    cpu.event_flags.insert(id, 0);
                } else if (mode & 0x10) != 0 {
                    cpu.event_flags.insert(id, cur & !bits);
                }
                cpu.gpr[2] = 0;
            } else {
                let has_other = cpu.threads.iter().enumerate().any(|(i, t)| {
                    Some(i) != cpu.current_thread_idx
                        && t.started
                        && !t.sleeping
                        && t.waiting_sema.is_none()
                        && t.waiting_ef.is_none()
                        && t.waiting_mutex.is_none()
                });
                if has_other {
                    if let Some(cur_idx) = cpu.current_thread_idx {
                        cpu.threads[cur_idx].waiting_ef = Some((id, bits, mode, out_ptr));
                    }
                    cpu.gpr[2] = 0;
                    cpu.yield_thread_from_stub();
                } else {
                    if out_ptr != 0 {
                        mem.write_u32(out_ptr, cur);
                    }
                    cpu.gpr[2] = 0;
                }
            }
        }
        NID_SCE_KERNEL_SET_EF => {
            let id = cpu.gpr[4];
            let bits = cpu.gpr[5];
            if let Some(cur_ref) = cpu.event_flags.get_mut(&id) {
                *cur_ref |= bits;
                let mut cur = *cur_ref;
                for t in &mut cpu.threads {
                    if let Some((wid, wbits, wmode, wout)) = t.waiting_ef {
                        if wid == id {
                            let matched = if (wmode & 0x01) != 0 {
                                (cur & wbits) != 0
                            } else {
                                (cur & wbits) == wbits
                            };
                            if matched {
                                if wout != 0 {
                                    mem.write_u32(wout, cur);
                                }
                                if (wmode & 0x20) != 0 {
                                    cur = 0;
                                } else if (wmode & 0x10) != 0 {
                                    cur &= !wbits;
                                }
                                t.waiting_ef = None;
                                t.gpr[2] = 0;
                            }
                        }
                    }
                }
                cpu.event_flags.insert(id, cur);
                cpu.gpr[2] = 0;
            } else {
                cpu.gpr[2] = 0x8002_01B5;
            }
        }
        NID_SCE_KERNEL_CLEAR_EF => {
            let id = cpu.gpr[4];
            let bits = cpu.gpr[5];
            if let Some(cur) = cpu.event_flags.get_mut(&id) {
                *cur &= bits;
                cpu.gpr[2] = 0;
            } else {
                cpu.gpr[2] = 0x8002_01B5;
            }
        }
        NID_SCE_KERNEL_DELETE_SEMA => {
            cpu.gpr[2] = 0;
        }
        NID_SCE_GE_LIST_ENQUEUE => {
            let list_addr = cpu.gpr[4];
            let stall_addr = cpu.gpr[5];
            let cbid = cpu.gpr[6];
            if cpu.logging_enabled {
                if let Some(msg) = cpu.ge.execute_list(mem, list_addr, stall_addr) {
                    cpu.hle_logs.push(msg);
                }
            } else {
                cpu.ge.execute_list_quiet(mem, list_addr, stall_addr);
            }
            let list_id = cpu.ge.list_count as u32;
            if let Some(&(finish_fn, finish_arg)) = cpu.ge.callbacks.get(&cbid) {
                if finish_fn != 0 {
                    crate::interp::call_guest_fn(cpu, mem, finish_fn, list_id, finish_arg);
                }
            }
            cpu.gpr[2] = list_id;
        }
        NID_SCE_GE_SET_CALLBACK => {
            let cb_ptr = cpu.gpr[4];
            let finish_fn = if cb_ptr != 0 { mem.read_u32(cb_ptr + 8) } else { 0 };
            let finish_arg = if cb_ptr != 0 { mem.read_u32(cb_ptr + 12) } else { 0 };
            let cbid = cpu.ge.next_cbid;
            cpu.ge.next_cbid += 1;
            cpu.ge.callbacks.insert(cbid, (finish_fn, finish_arg));
            cpu.hle_logs.push(format!(
                "[HLE] sceGeSetCallback(finish=0x{finish_fn:08X}) -> cbid={cbid}"
            ));
            cpu.gpr[2] = cbid;
        }
        NID_SCE_GE_LIST_SYNC | NID_SCE_GE_DRAW_SYNC
        | NID_SCE_GE_EDRAM_SET_ADDR_TRANS | NID_SCE_DISPLAY_SET_MODE
        | NID_SCE_CTRL_SET_SAMPLING_CYCLE | NID_SCE_CTRL_SET_SAMPLING_MODE => {
            cpu.gpr[2] = 0;
        }
        NID_SCE_KERNEL_LIBC_CLOCK => {
            // Advance clock ticks so timing/init loops don't spin forever
            cpu.gpr[2] = (cpu.insn_count.saturating_mul(10)) as u32;
        }
        NID_SCE_GE_EDRAM_GET_ADDR => {
            cpu.gpr[2] = crate::memory::VRAM_BASE;
        }
        NID_SCE_GE_EDRAM_GET_SIZE => {
            cpu.gpr[2] = crate::memory::VRAM_SIZE as u32;
        }
        NID_SCE_IO_OPEN => {
            let path = read_cstr(mem, cpu.gpr[4]);
            let norm = path.strip_prefix("disc0:/").unwrap_or(&path).to_string();
            if let Some((lba, size)) = parse_sce_lbn(&norm) {
                let fd = cpu.next_fd;
                cpu.next_fd += 1;
                cpu.hle_logs.push(format!(
                    "[HLE] sceIoOpen(\"{path}\") -> fd={fd} (lba=0x{lba:X}, {size} bytes)"
                ));
                cpu.open_files.insert(
                    fd,
                    OpenFile {
                        iso_path: norm,
                        lba: Some(lba),
                        size,
                        pos: 0,
                        last_async_res: 0,
                    },
                );
                cpu.gpr[2] = fd;
            } else {
                let entry_opt = cpu
                    .iso
                    .as_ref()
                    .and_then(|iso| iso.get(&norm))
                    .filter(|e| !e.is_dir)
                    .map(|e| (e.lba, e.size as u64));
                if let Some((lba, size)) = entry_opt {
                    let fd = cpu.next_fd;
                    cpu.next_fd += 1;
                    cpu.hle_logs
                        .push(format!("[HLE] sceIoOpen(\"{path}\") -> fd={fd} ({size} bytes)"));
                    cpu.open_files.insert(
                        fd,
                        OpenFile {
                            iso_path: norm,
                            lba: Some(lba),
                            size,
                            pos: 0,
                            last_async_res: 0,
                        },
                    );
                    cpu.gpr[2] = fd;
                } else {
                    cpu.hle_logs
                        .push(format!("[HLE] sceIoOpen(\"{path}\") -> NOT FOUND"));
                    cpu.gpr[2] = 0x8001_0002u32; // ENOENT
                }
            }
        }
        NID_SCE_DMAC_MEMCPY => {
            let dst = cpu.gpr[4];
            let src = cpu.gpr[5];
            let len = cpu.gpr[6] as usize;
            cpu.gpr[2] = if len == 0 {
                0x8000_0104 // SCE_KERNEL_ERROR_INVALID_SIZE
            } else if mem.copy_guest_bytes(dst, src, len) {
                0
            } else {
                0x8000_0103 // SCE_KERNEL_ERROR_INVALID_POINTER
            };
        }
        NID_SCE_IO_READ => {
            let fd = cpu.gpr[4];
            let dst = cpu.gpr[5];
            let len = cpu.gpr[6] as usize;
            let req = cpu
                .open_files
                .get(&fd)
                .map(|f| (f.iso_path.clone(), f.lba, f.size, f.pos));
            if let Some((iso_path, lba_opt, size, pos)) = req {
                let to_read = (size.saturating_sub(pos)).min(len as u64) as usize;
                let bytes = match lba_opt {
                    Some(lba) => cpu
                        .iso
                        .as_mut()
                        .and_then(|iso| iso.read_lba_range(lba, pos, to_read).ok())
                        .unwrap_or_default(),
                    None => cpu
                        .iso
                        .as_mut()
                        .and_then(|iso| iso.read_range(&iso_path, pos, to_read).ok())
                        .unwrap_or_default(),
                };
                let n = bytes.len();
                mem.write_bytes(dst, &bytes);
                if let Some(f) = cpu.open_files.get_mut(&fd) {
                    f.pos += n as u64;
                }
                cpu.gpr[2] = n as u32;
            } else {
                cpu.gpr[2] = 0x8001_0009u32; // EBADF
            }
        }
        NID_SCE_IO_IOCTL => {
            let cmd = cpu.gpr[5];
            let in_ptr = cpu.gpr[6];
            if cmd == 0x0241_5821 && in_ptr != 0 {
                // MScmRegisterMSInsertEjectCallback: notify Memory Stick inserted (arg1=1, arg2=1)
                let cbid = mem.read_u32(in_ptr);
                if let Some(&(cb_fn, cb_arg)) = cpu.callbacks.get(&cbid) {
                    if cb_fn != 0 {
                        crate::interp::call_guest_fn3(cpu, mem, cb_fn, 1, 1, cb_arg);
                    }
                }
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_IO_GET_LBA => {
            cpu.gpr[2] = 0;
        }
        NID_SCE_IO_GETSTAT => {
            let path = read_cstr(mem, cpu.gpr[4]);
            let stat_ptr = cpu.gpr[5];
            let norm = path.strip_prefix("disc0:/").unwrap_or(&path);
            let entry_opt = cpu
                .iso
                .as_ref()
                .and_then(|iso| iso.get(norm))
                .map(|e| (e.is_dir, e.size as u64, e.lba));
            if let Some((is_dir, size, lba)) = entry_opt {
                if stat_ptr != 0 {
                    // SceIoStat: mode(0x00), attr(0x04), size(0x08), private[0]=lba(0x40)
                    mem.write_u32(stat_ptr, if is_dir { 0x11FF } else { 0x21FF });
                    mem.write_u32(stat_ptr + 4, 0);
                    mem.write_u32(stat_ptr + 8, size as u32);
                    mem.write_u32(stat_ptr + 12, (size >> 32) as u32);
                    mem.write_u32(stat_ptr + 0x40, lba);
                }
                cpu.gpr[2] = 0;
            } else {
                cpu.gpr[2] = 0x8001_0002u32; // ENOENT
            }
        }
        NID_SCE_AUDIO_CH_RESERVE => {
            cpu.gpr[2] = cpu.audio_mixer.reserve(
                cpu.gpr[4] as i32,
                cpu.gpr[5] as i32,
                cpu.gpr[6] as i32,
            );
        }
        NID_SCE_ATRAC_SET_DATA_GET_ID => {
            cpu.gpr[2] = cpu.atrac.set_data_and_get_id(mem, cpu.gpr[4], cpu.gpr[5]);
        }
        NID_SCE_AUDIO_OUTPUT_PANNED_BLOCKING => {
            let ch = cpu.gpr[4];
            let left_vol = cpu.gpr[5] as i32;
            let right_vol = cpu.gpr[6] as i32;
            let buf_ptr = cpu.gpr[7];
            let now = cpu.scheduler_tick();
            let (res, wait_us) = cpu.audio_mixer.output_panned(
                mem,
                ch,
                left_vol,
                right_vol,
                buf_ptr,
                now,
                crate::cpu::SCHEDULER_TICKS_PER_US,
            );
            cpu.gpr[2] = res;
            if cpu.is_playing_movie() && !cpu.mpeg.skip_requested() {
                if let Some(cur) = cpu.current_thread_idx {
                    if cur < cpu.threads.len() {
                        cpu.threads[cur].wait_vblanks = cpu.mpeg.next_audio_wait_vblanks();
                    }
                }
                cpu.yield_thread_from_stub();
            } else if wait_us > 0 {
                cpu.delay_current_thread(wait_us);
                cpu.yield_thread_from_stub();
            } else if let Some(cur) = cpu.current_thread_idx {
                if cur < cpu.threads.len() {
                    cpu.threads[cur].waiting_frame = false;
                }
            }
        }
        NID_SCE_ATRAC_DECODE_DATA => {
            let id = cpu.gpr[4];
            let out_ptr = cpu.gpr[5];
            cpu.gpr[2] = cpu.atrac.decode_data(
                mem,
                id,
                out_ptr,
                cpu.gpr[6],
                cpu.gpr[7],
                cpu.gpr[8],
            );
            cpu.audio_mixer.record_atrac_buffer(out_ptr);
        }
        NID_SCE_ATRAC_GET_REMAIN_FRAME => {
            cpu.gpr[2] = cpu.atrac.get_remain_frame(mem, cpu.gpr[4], cpu.gpr[5]);
        }
        NID_SCE_ATRAC_RELEASE_ID => {
            cpu.gpr[2] = cpu.atrac.release_id(cpu.gpr[4]);
        }
        NID_SCE_ATRAC_GET_STREAM_DATA_INFO => {
            cpu.gpr[2] = cpu.atrac.get_stream_data_info(
                mem,
                cpu.gpr[4],
                cpu.gpr[5],
                cpu.gpr[6],
                cpu.gpr[7],
            );
        }
        NID_SCE_ATRAC_RESET_PLAY_POSITION => {
            cpu.gpr[2] = cpu.atrac.reset_play_position(cpu.gpr[4], cpu.gpr[5]);
        }
        NID_SCE_ATRAC_GET_BUFFER_INFO_FOR_RESETTING => {
            cpu.gpr[2] = 0;
        }
        NID_SCE_ATRAC_SET_LOOP_NUM => {
            cpu.gpr[2] = cpu.atrac.set_loop_num(cpu.gpr[4], cpu.gpr[5] as i32);
        }
        NID_SCE_ATRAC_GET_SOUND_SAMPLE => {
            cpu.gpr[2] = cpu.atrac.get_sound_sample(
                mem,
                cpu.gpr[4],
                cpu.gpr[5],
                cpu.gpr[6],
                cpu.gpr[7],
            );
        }
        NID_SCE_ATRAC_GET_BITRATE => {
            cpu.gpr[2] = cpu.atrac.get_bitrate(mem, cpu.gpr[4], cpu.gpr[5]);
        }
        NID_SCE_ATRAC_GET_NEXT_DECODE_POSITION => {
            cpu.gpr[2] = cpu.atrac.get_next_decode_position(mem, cpu.gpr[4], cpu.gpr[5]);
        }
        NID_SCE_ATRAC_GET_LOOP_STATUS => {
            cpu.gpr[2] = cpu.atrac.get_loop_status(mem, cpu.gpr[4], cpu.gpr[5], cpu.gpr[6]);
        }
        NID_SCE_AUDIO_CH_RELEASE => {
            cpu.gpr[2] = cpu.audio_mixer.release(cpu.gpr[4]);
        }
        NID_SCE_AUDIO_SET_CH_DATA_LEN => {
            cpu.gpr[2] = cpu.audio_mixer.set_data_len(cpu.gpr[4], cpu.gpr[5] as i32);
        }
        NID_SCE_AUDIO_GET_CH_REST_LEN => {
            let now = cpu.scheduler_tick();
            cpu.gpr[2] = cpu.audio_mixer.get_rest_len(
                cpu.gpr[4],
                now,
                crate::cpu::SCHEDULER_TICKS_PER_US,
            );
        }
        NID_SCE_MPEG_ATRAC_DECODE => {
            cpu.mpeg.decode_atrac(mem, cpu.gpr[5], cpu.gpr[6], cpu.gpr[7] != 0);
            cpu.audio_mixer.record_atrac_buffer(cpu.gpr[6]);
            cpu.gpr[2] = 0;
        }
        NID_SCE_KERNEL_POWER_TICK
        | NID_SCE_POWER_TICK
        | NID_SCE_UTILITY_UNLOAD_AV_MODULE => {
            cpu.gpr[2] = 0;
        }
        NID_SCE_KERNEL_GET_THREAD_CURRENT_PRIORITY => {
            cpu.gpr[2] = cpu
                .current_thread_idx
                .map_or(32, |idx| cpu.threads[idx].priority as u32);
        }
        NID_SCE_KERNEL_DELETE_EF => {
            cpu.event_flags.remove(&cpu.gpr[4]);
            cpu.gpr[2] = 0;
        }
        NID_SCE_KERNEL_TERMINATE_DELETE_THREAD => {
            let thid = cpu.gpr[4];
            if thid == 0 {
                if let Some(cur) = cpu.current_thread_idx {
                    cpu.threads[cur].started = false;
                }
                cpu.gpr[2] = 0;
                cpu.yield_thread_from_stub();
            } else {
                for t in &mut cpu.threads {
                    if t.id == thid {
                        t.started = false;
                        t.waiting_sema = None;
                        t.waiting_ef = None;
                        t.waiting_mutex = None;
                    }
                }
                cpu.gpr[2] = 0;
            }
        }
        NID_SCE_MPEG_INIT => {
            cpu.mpeg.initialized = true;
            cpu.mpeg.reset_stream();
            cpu.gpr[2] = 0;
        }
        NID_SCE_MPEG_FINISH => {
            cpu.mpeg.initialized = false;
            cpu.mpeg.active = false;
            cpu.mpeg.reset_stream();
            cpu.gpr[2] = 0;
        }
        NID_SCE_MPEG_QUERY_MEM_SIZE => {
            cpu.gpr[2] = 0x10000;
        }
        NID_SCE_MPEG_RINGBUFFER_QUERY_MEM_SIZE => {
            let packets = cpu.gpr[4];
            cpu.gpr[2] = packets.saturating_mul(2048);
        }
        NID_SCE_MPEG_RINGBUFFER_CONSTRUCT => {
            let rb = cpu.gpr[4];
            let packets = cpu.gpr[5];
            let data = cpu.gpr[6];
            let cb = cpu.gpr[8];
            let cb_param = cpu.gpr[9];
            cpu.mpeg.ringbuffer_construct(rb, packets, data, cb, cb_param);
            cpu.gpr[2] = 0;
        }
        NID_SCE_MPEG_RINGBUFFER_DESTRUCT => {
            cpu.mpeg.ringbuffer_packets = 0;
            cpu.gpr[2] = 0;
        }
        NID_SCE_MPEG_RINGBUFFER_AVAILABLE_SIZE => {
            cpu.gpr[2] = cpu.mpeg.available_packets();
        }
        NID_SCE_MPEG_RINGBUFFER_PUT => {
            let num_packets = cpu.gpr[5];
            let available = cpu.gpr[6];
            let want = num_packets
                .min(available)
                .min(cpu.mpeg.ringbuffer_packets);
            let cb = cpu.mpeg.ringbuffer_cb;
            let data_ptr = cpu.mpeg.ringbuffer_data;
            let cb_param = cpu.mpeg.ringbuffer_cb_param;
            let put = if want > 0 && cb != 0 && data_ptr != 0 {
                let actual = crate::interp::call_guest_fn3_ret(
                    cpu, mem, cb, data_ptr, want, cb_param,
                );
                let byte_len = (actual as usize).saturating_mul(2048);
                if byte_len > 0 {
                    if let Some(bytes) = mem.read_slice(data_ptr, byte_len).map(|s| s.to_vec()) {
                        cpu.mpeg.push_ringbuffer_bytes(&bytes);
                    }
                }
                actual
            } else {
                0
            };
            cpu.gpr[2] = put;
        }
        NID_SCE_MPEG_CREATE => {
            cpu.mpeg.mpeg_addr = cpu.gpr[4];
            cpu.mpeg.active = true;
            cpu.mpeg.reset_stream();
            cpu.gpr[2] = 0;
        }
        NID_SCE_MPEG_QUERY_STREAM_OFFSET => {
            let buf = cpu.gpr[5];
            let out_ptr = cpu.gpr[6];
            if buf != 0 && out_ptr != 0 && mem.is_valid_range(buf, 16) {
                let offset = u32::from_be_bytes([
                    mem.read_u8(buf + 8),
                    mem.read_u8(buf + 9),
                    mem.read_u8(buf + 10),
                    mem.read_u8(buf + 11),
                ]);
                mem.write_u32(out_ptr, offset);
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_MPEG_QUERY_STREAM_SIZE => {
            let buf = cpu.gpr[4];
            let out_ptr = cpu.gpr[5];
            if buf != 0 && out_ptr != 0 && mem.is_valid_range(buf, 16) {
                let size = u32::from_be_bytes([
                    mem.read_u8(buf + 12),
                    mem.read_u8(buf + 13),
                    mem.read_u8(buf + 14),
                    mem.read_u8(buf + 15),
                ]);
                mem.write_u32(out_ptr, size);
                cpu.mpeg.set_stream_size(size);
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_MPEG_REGIST_STREAM => {
            let id = cpu.mpeg.next_stream_id;
            cpu.mpeg.next_stream_id += 1;
            cpu.gpr[2] = id;
        }
        NID_SCE_MPEG_UNREGIST_STREAM | NID_SCE_MPEG_FREE_AVC_ES_BUF => {
            cpu.gpr[2] = 0;
        }
        NID_SCE_MPEG_FLUSH_ALL_STREAM => {
            cpu.mpeg.reset_stream();
            cpu.gpr[2] = 0;
        }
        NID_SCE_MPEG_MALLOC_AVC_ES_BUF => {
            let buf = cpu.mpeg.next_es_buf;
            cpu.mpeg.next_es_buf = cpu.mpeg.next_es_buf.wrapping_add(0x1000);
            cpu.gpr[2] = buf;
        }
        NID_SCE_MPEG_INIT_AU => {
            let es_buf = cpu.gpr[5];
            let au_ptr = cpu.gpr[6];
            if au_ptr != 0 {
                mem.write_u32(au_ptr, 0xFFFF_FFFF);
                mem.write_u32(au_ptr + 4, 0xFFFF_FFFF);
                mem.write_u32(au_ptr + 8, 0xFFFF_FFFF);
                mem.write_u32(au_ptr + 12, 0xFFFF_FFFF);
                mem.write_u32(au_ptr + 16, es_buf);
                mem.write_u32(au_ptr + 20, 0);
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_MPEG_QUERY_ATRAC_ES_SIZE => {
            let es_ptr = cpu.gpr[5];
            let out_ptr = cpu.gpr[6];
            if es_ptr != 0 {
                mem.write_u32(es_ptr, crate::mpeg::ATRAC_ES_SIZE as u32);
            }
            if out_ptr != 0 {
                mem.write_u32(out_ptr, crate::mpeg::ATRAC_PCM_SIZE as u32);
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_MPEG_AVC_QUERY_YCBCR_SIZE => {
            let width = cpu.gpr[6];
            let height = cpu.gpr[7];
            let size_ptr = cpu.gpr[8];
            if size_ptr != 0 {
                let w = if width == 0 { 480 } else { width };
                let h = if height == 0 { 272 } else { height };
                mem.write_u32(size_ptr, (w * h * 3) / 2 + 128);
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_MPEG_AVC_INIT_YCBCR => {
            let width = cpu.gpr[6];
            let height = cpu.gpr[7];
            if width > 0 && height > 0 {
                cpu.mpeg.width = width;
                cpu.mpeg.height = height;
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_MPEG_GET_ATRAC_AU => {
            let au_ptr = cpu.gpr[6];
            if cpu.mpeg.pop_atrac_au(mem, au_ptr) {
                cpu.gpr[2] = 0;
            } else {
                cpu.gpr[2] = crate::mpeg::SCE_MPEG_ERROR_NO_DATA;
            }
        }
        NID_SCE_MPEG_GET_AVC_AU => {
            if matches!(cpu.opening_movie_skip, OpeningMovieSkip::Armed) {
                // Give the guest's opening movie loop time to start polling the controller.
                cpu.opening_movie_skip = OpeningMovieSkip::Waiting(6);
            }
            let au_ptr = cpu.gpr[6];
            if cpu.mpeg.pop_avc_au(mem, au_ptr) {
                cpu.gpr[2] = 0;
            } else {
                cpu.gpr[2] = crate::mpeg::SCE_MPEG_ERROR_NO_DATA;
            }
        }
        NID_SCE_MPEG_AVC_DECODE_YCBCR => {
            let init_ptr = cpu.gpr[7];
            let ready = cpu.mpeg.skip_requested() || cpu.mpeg.take_decoded_frame().is_some();
            if init_ptr != 0 {
                mem.write_u32(init_ptr, u32::from(ready));
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_MPEG_AVC_DECODE_STOP_YCBCR => {
            let status_ptr = cpu.gpr[6];
            let ready = cpu.mpeg.drain_decoded_frame().is_some();
            if status_ptr != 0 {
                mem.write_u32(status_ptr, u32::from(ready));
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_MPEG_AVC_DECODE_DETAIL => {
            let detail_ptr = cpu.gpr[5];
            if detail_ptr != 0 {
                mem.write_u32(detail_ptr, 0);
                mem.write_u32(detail_ptr + 4, 1);
                mem.write_u32(detail_ptr + 8, cpu.mpeg.width);
                mem.write_u32(detail_ptr + 12, cpu.mpeg.height);
                mem.write_u32(detail_ptr + 16, 0);
                mem.write_u32(detail_ptr + 20, 0);
                mem.write_u32(detail_ptr + 24, 0);
                mem.write_u32(detail_ptr + 28, 0);
                mem.write_u32(detail_ptr + 32, 0);
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_MPEG_AVC_CONVERT_TO_YUV420 => {
            let yuv_dst = cpu.gpr[5];
            if !cpu.mpeg.skip_requested() {
                cpu.mpeg.write_last_yuv420(mem, yuv_dst);
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_JPEG_CSC => {
            let rgba_dst = cpu.gpr[4];
            let yuv_src = cpu.gpr[5];
            let width_height = cpu.gpr[6];
            let stride = cpu.gpr[7];
            let w = (width_height >> 16) & 0xFFFF;
            let h = width_height & 0xFFFF;
            if !cpu.mpeg.skip_requested() {
                crate::mpeg::csc_yuv420_to_rgba(mem, rgba_dst, yuv_src, w, h, stride);
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_MPEG_DELETE => {
            if matches!(
                cpu.opening_movie_skip,
                OpeningMovieSkip::Waiting(_) | OpeningMovieSkip::Pressing(_)
            ) {
                cpu.opening_movie_skip = OpeningMovieSkip::Disabled;
            }
            cpu.mpeg.active = false;
            cpu.mpeg.reset_stream();
            cpu.gpr[2] = 0;
        }
        NID_SCE_UTILITY_SAVEDATA_INIT => {
            let params = cpu.gpr[4];
            if cpu.savedata_status != 0 {
                cpu.gpr[2] = 0x8011_0001; // Utility dialog is already active.
            } else if !mem.is_valid_range(params, 0x80) || mem.read_u32(params) < 0x80 {
                cpu.gpr[2] = 0x8002_00D3; // Invalid parameter buffer.
            } else {
                let character_save = crate::savedata::is_portable_3rd_character_save(mem, params);
                let result = crate::savedata::run(
                    mem, params, cpu.savedata_directory.as_deref(),
                    character_save && cpu.character_save_flow.create_only(),
                );
                if character_save {
                    if let Some(root) = cpu.savedata_directory.as_deref() {
                        cpu.character_save_flow.observe_savedata(mem.read_u32(params + 0x30), result, root);
                    }
                }
                mem.write_u32(params + 0x1C, result);
                cpu.savedata_status = 3; // PSP_UTILITY_DIALOG_QUIT
                cpu.gpr[2] = 0;
            }
        }
        NID_SCE_UTILITY_SAVEDATA_UPDATE => {
            cpu.gpr[2] = 0;
        }
        NID_SCE_UTILITY_SAVEDATA_SHUTDOWN => {
            cpu.savedata_status = 4; // PSP_UTILITY_DIALOG_FINISHED
            cpu.gpr[2] = 0;
        }
        NID_SCE_UTILITY_SAVEDATA_GET_STATUS => {
            let st = cpu.savedata_status;
            if st == 4 {
                cpu.savedata_status = 0; // PSP_UTILITY_DIALOG_NONE next
            }
            cpu.gpr[2] = st;
        }
        NID_SCE_IO_READ_ASYNC => {
            let fd = cpu.gpr[4];
            let dst = cpu.gpr[5];
            let len = cpu.gpr[6] as usize;
            let req = cpu
                .open_files
                .get(&fd)
                .map(|f| (f.iso_path.clone(), f.lba, f.size, f.pos));
            if let Some((iso_path, lba_opt, size, pos)) = req {
                let to_read = (size.saturating_sub(pos)).min(len as u64) as usize;
                let bytes = match lba_opt {
                    Some(lba) => cpu
                        .iso
                        .as_mut()
                        .and_then(|iso| iso.read_lba_range(lba, pos, to_read).ok())
                        .unwrap_or_default(),
                    None => cpu
                        .iso
                        .as_mut()
                        .and_then(|iso| iso.read_range(&iso_path, pos, to_read).ok())
                        .unwrap_or_default(),
                };
                let n = bytes.len();
                mem.write_bytes(dst, &bytes);
                if let Some(f) = cpu.open_files.get_mut(&fd) {
                    f.pos += n as u64;
                    f.last_async_res = n as i64;
                }
                cpu.gpr[2] = 0;
            } else {
                cpu.gpr[2] = 0x8001_0009u32;
            }
        }
        NID_SCE_IO_WAIT_ASYNC | NID_SCE_IO_POLL_ASYNC => {
            let fd = cpu.gpr[4];
            let res_ptr = cpu.gpr[5];
            let res = cpu.open_files.get(&fd).map(|f| f.last_async_res).unwrap_or(0);
            if res_ptr != 0 {
                mem.write_u32(res_ptr, res as u32);
                mem.write_u32(res_ptr + 4, (res >> 32) as u32);
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_IO_CLOSE_ASYNC => {
            let fd = cpu.gpr[4];
            cpu.open_files.remove(&fd);
            cpu.gpr[2] = 0;
        }
        NID_SCE_UTILITY_LOAD_MODULE
        | NID_SCE_KERNEL_START_MODULE
        | NID_SCE_UTILS_MT19937_INIT
        | NID_SCE_FONT_CLOSE
        | NID_SCE_FONT_DONE_LIB => {
            cpu.gpr[2] = 0;
        }
        NID_SCE_FONT_GET_FONT_LIST => {
            // 0x099E_F33C is sceFontFindOptimumFont(fontLibHandle, fontStylePtr, errorCodePtr)
            let err_ptr = cpu.gpr[6];
            if err_ptr != 0 {
                mem.write_u32(err_ptr, 0);
            }
            cpu.gpr[2] = 0; // font index 0
        }
        NID_SCE_FONT_GET_FONT_INFO => {
            let info_ptr = cpu.gpr[5];
            if info_ptr != 0 {
                // PSP SceFontInfo: 10 x u32 integer metrics (26.6 fixed-point)
                mem.write_u32(info_ptr, 16 << 6);      // maxGlyphWidthI
                mem.write_u32(info_ptr + 4, 16 << 6);  // maxGlyphHeightI
                mem.write_u32(info_ptr + 8, 14 << 6);  // maxGlyphAscenderI
                mem.write_u32(info_ptr + 12, 2 << 6);  // maxGlyphDescenderI
                mem.write_u32(info_ptr + 16, 1 << 6);  // maxGlyphLeftXI
                mem.write_u32(info_ptr + 20, 14 << 6); // maxGlyphBaseYI
                mem.write_u32(info_ptr + 24, 0);       // minGlyphCenterXI
                mem.write_u32(info_ptr + 28, 14 << 6); // maxGlyphTopYI
                mem.write_u32(info_ptr + 32, 16 << 6); // maxGlyphAdvanceXI
                mem.write_u32(info_ptr + 36, 16 << 6); // maxGlyphAdvanceYI
                // 10 x f32 float metrics (+0x28..+0x4C)
                mem.write_u32(info_ptr + 40, 16.0f32.to_bits()); // maxGlyphWidthF
                mem.write_u32(info_ptr + 44, 16.0f32.to_bits()); // maxGlyphHeightF
                mem.write_u32(info_ptr + 48, 14.0f32.to_bits()); // maxGlyphAscenderF
                mem.write_u32(info_ptr + 52, 2.0f32.to_bits());  // maxGlyphDescenderF
                mem.write_u32(info_ptr + 56, 1.0f32.to_bits());  // maxGlyphLeftXF
                mem.write_u32(info_ptr + 60, 14.0f32.to_bits()); // maxGlyphBaseYF
                mem.write_u32(info_ptr + 64, 0.0f32.to_bits());  // minGlyphCenterXF
                mem.write_u32(info_ptr + 68, 14.0f32.to_bits()); // maxGlyphTopYF
                mem.write_u32(info_ptr + 72, 16.0f32.to_bits()); // maxGlyphAdvanceXF
                mem.write_u32(info_ptr + 76, 16.0f32.to_bits()); // maxGlyphAdvanceYF
                // +0x50..+0x5B
                mem.write_u16(info_ptr + 80, 16);      // maxGlyphWidth
                mem.write_u16(info_ptr + 82, 16);      // maxGlyphHeight
                mem.write_u32(info_ptr + 84, 4096);    // charMapLength
                mem.write_u32(info_ptr + 88, 0);       // shadowMapLength
                // +0x5C: SceFontStyle (168 bytes) + BPP
                write_font_style(mem, info_ptr + 92);
                mem.write_u8(info_ptr + 92 + 168, 4);  // BPP
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_FONT_GET_CHAR_INFO => {
            let char_code = cpu.gpr[5];
            let info_ptr = cpu.gpr[6];
            if info_ptr != 0 {
                let w = if char_code < 0x80 { 8u32 } else { 14u32 };
                let h = 14u32;
                mem.write_u32(info_ptr, w);            // bitmapWidth
                mem.write_u32(info_ptr + 4, h);        // bitmapHeight
                mem.write_u32(info_ptr + 8, 1);        // bitmapLeft
                mem.write_u32(info_ptr + 12, 12);      // bitmapTop
                mem.write_u32(info_ptr + 16, w << 6);  // sfp26Width
                mem.write_u32(info_ptr + 20, h << 6);  // sfp26Height
                mem.write_u32(info_ptr + 24, 1 << 6);  // sfp26Ascender
                mem.write_u32(info_ptr + 28, 2 << 6);  // sfp26Descender
                mem.write_u32(info_ptr + 32, 1 << 6);  // sfp26BearingHX
                mem.write_u32(info_ptr + 36, 12 << 6); // sfp26BearingHY
                mem.write_u32(info_ptr + 40, 0);       // sfp26BearingVX
                mem.write_u32(info_ptr + 44, 0);       // sfp26BearingVY
                mem.write_u32(info_ptr + 48, (w + 1) << 6); // sfp26AdvanceH
                mem.write_u32(info_ptr + 52, 16 << 6); // sfp26AdvanceV
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_FONT_GET_CHAR_GLYPH_IMAGE => {
            let char_code = cpu.gpr[5];
            let img_ptr = cpu.gpr[6];
            if img_ptr != 0 {
                let pixel_fmt = mem.read_u32(img_ptr);
                let raw_x = mem.read_u32(img_ptr + 4) as i32 >> 6;
                let raw_y = mem.read_u32(img_ptr + 8) as i32 >> 6;
                let buf_w = mem.read_u16(img_ptr + 12) as u32;
                let buf_h = mem.read_u16(img_ptr + 14) as u32;
                let bytes_per_line = mem.read_u16(img_ptr + 16) as u32;
                let buf_ptr = mem.read_u32(img_ptr + 20);
                let x_pos = raw_x;
                let y_pos = raw_y;
                if buf_ptr != 0 {
                    if let Some((font, ch, scale_px)) = crate::game_font::resolve(char_code) {
                        let glyph = font.glyph_id(ch).with_scale_and_position(PxScale::from(scale_px), point(0.0, 12.5));
                        if let Some(outline) = font.outline_glyph(glyph) {
                            let bounds = outline.px_bounds();
                            outline.draw(|x, y, coverage| {
                                let px = x_pos + bounds.min.x as i32 + x as i32;
                                let py = y_pos + bounds.min.y as i32 + y as i32;
                                if px < 0 || py < 0 || px as u32 >= buf_w || py as u32 >= buf_h {
                                    return;
                                }
                                let px = px as u32;
                                let py = py as u32;
                                let val = (coverage * 255.0).round() as u8;
                                if val == 0 {
                                    return;
                                }
                                match pixel_fmt {
                                    0 | 1 => {
                                        let addr = buf_ptr.wrapping_add(py * bytes_per_line + px / 2);
                                        let prev = mem.read_u8(addr);
                                        let low = (px & 1 == 0) == (pixel_fmt == 0);
                                        let old = if low { prev & 0x0F } else { prev >> 4 };
                                        let nib = (val >> 4).max(old);
                                        mem.write_u8(addr, if low { (prev & 0xF0) | nib } else { (prev & 0x0F) | (nib << 4) });
                                    }
                                    2 => {
                                        let addr = buf_ptr.wrapping_add(py * bytes_per_line + px);
                                        mem.write_u8(addr, mem.read_u8(addr).max(val));
                                    },
                                    3 | 4 => {
                                        let bytes_per_pixel = pixel_fmt;
                                        let addr = buf_ptr.wrapping_add(py * bytes_per_line + px * bytes_per_pixel);
                                        for channel in 0..bytes_per_pixel {
                                            let channel_addr = addr.wrapping_add(channel);
                                            mem.write_u8(channel_addr, mem.read_u8(channel_addr).max(val));
                                        }
                                    }
                                    _ => {}
                                }
                            });
                        }
                    }
                }
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_KERNEL_LOAD_MODULE => {
            cpu.gpr[2] = 1;
        }
        NID_SCE_FONT_NEW_LIB | NID_SCE_FONT_GET_NUM_FONT_LIST => {
            let err_ptr = cpu.gpr[5];
            if err_ptr != 0 {
                mem.write_u32(err_ptr, 0);
            }
            cpu.gpr[2] = 1;
        }
        NID_SCE_FONT_OPEN => {
            let err_ptr = cpu.gpr[7];
            if err_ptr != 0 {
                mem.write_u32(err_ptr, 0);
            }
            cpu.gpr[2] = 1;
        }
        NID_SCE_IO_LSEEK => {
            let fd = cpu.gpr[4];
            let off = ((cpu.gpr[7] as i64) << 32) | (cpu.gpr[6] as u32 as i64);
            let whence = cpu.gpr[8];
            cpu.gpr[2] = seek_file(cpu, fd, off, whence);
        }
        NID_SCE_IO_LSEEK32 => {
            let fd = cpu.gpr[4];
            let off = cpu.gpr[5] as i32 as i64;
            let whence = cpu.gpr[6];
            cpu.gpr[2] = seek_file(cpu, fd, off, whence);
        }
        NID_SCE_IO_CLOSE => {
            let fd = cpu.gpr[4];
            cpu.open_files.remove(&fd);
            cpu.gpr[2] = 0;
        }
        NID_SCE_RTC_GET_CURRENT_CLOCK_LOCAL_TIME => {
            let ptr = cpu.gpr[4];
            if ptr != 0 {
                let (sec_of_day, usec) = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| ((d.as_secs() % 86_400) as u32, d.subsec_micros()))
                    .unwrap_or((43_200, 0));
                let hour = (sec_of_day / 3600) as u16;
                let min = ((sec_of_day % 3600) / 60) as u16;
                let sec = (sec_of_day % 60) as u16;
                mem.write_u16(ptr, 2026);
                mem.write_u16(ptr + 2, 11);
                mem.write_u16(ptr + 4, 30);
                mem.write_u16(ptr + 6, hour);
                mem.write_u16(ptr + 8, min);
                mem.write_u16(ptr + 10, sec);
                mem.write_u32(ptr + 12, usec);
            }
            cpu.gpr[2] = 0;
        }
        NID_SCE_IMPOSE_SET_LANGUAGE_MODE
        | NID_SCE_KERNEL_CPU_RESUME_INTR
        | NID_SCE_KERNEL_PRINTF => {
            cpu.gpr[2] = 0;
        }
        NID_SCE_KERNEL_CHANGE_THREAD_PRIORITY => {
            let thid = cpu.gpr[4];
            let prio = cpu.gpr[5] as i32;
            let target = if thid == 0 {
                cpu.current_thread_idx
            } else {
                cpu.threads.iter().position(|t| t.id == thid)
            };
            if let Some(idx) = target {
                if prio > 0 {
                    cpu.threads[idx].priority = prio;
                }
                cpu.gpr[2] = 0;
            } else {
                cpu.gpr[2] = 0x8002_0198;
            }
        }
        NID_SCE_KERNEL_CPU_SUSPEND_INTR | NID_SCE_KERNEL_GET_MODULE_ID_BY_ADDR => {
            cpu.gpr[2] = 1;
        }
        NID_SCE_KERNEL_CREATE_VTIMER => {
            let id = cpu.next_block_id;
            cpu.next_block_id += 1;
            cpu.vtimers.insert(id, crate::cpu::PspVTimer::default());
            cpu.gpr[2] = id;
        }
        NID_SCE_KERNEL_WAKEUP_THREAD => {
            let thid = cpu.gpr[4];
            let mut found = false;
            for t in &mut cpu.threads {
                if t.id == thid && t.started {
                    found = true;
                    if t.sleeping {
                        t.sleeping = false;
                    } else {
                        t.wakeup_count = t.wakeup_count.saturating_add(1);
                    }
                    break;
                }
            }
            cpu.gpr[2] = if found { 0 } else { 0x8002_0198 };
        }
        NID_SCE_KERNEL_CHANGE_CURRENT_THREAD_ATTR
        | NID_SCE_KERNEL_SET_COMPILED_SDK_VER
        | NID_SCE_KERNEL_SET_COMPILER_VER
        | NID_SCE_KERNEL_ICACHE_INVALIDATE_RANGE
        | NID_SCE_KERNEL_ICACHE_INVALIDATE_ALL => {
            cpu.gpr[2] = 0;
        }
        NID_SCE_KERNEL_SUSPEND_DISPATCH_THREAD => {
            let prev = cpu.dispatch_suspended;
            cpu.dispatch_suspended = true;
            cpu.gpr[2] = u32::from(prev);
        }
        NID_SCE_KERNEL_RESUME_DISPATCH_THREAD => {
            let prev = cpu.dispatch_suspended;
            cpu.dispatch_suspended = cpu.gpr[4] != 0;
            cpu.gpr[2] = u32::from(prev);
        }
        NID_SCE_KERNEL_SET_VTIMER_HANDLER_WIDE => {
            let id = cpu.gpr[4];
            let time_us = u64::from(cpu.gpr[6]) | (u64::from(cpu.gpr[7]) << 32);
            let handler = cpu.gpr[8];
            let common = cpu.gpr[9];
            let now = cpu.scheduler_tick();
            if let Some(vt) = cpu.vtimers.get_mut(&id) {
                vt.handler = handler;
                vt.common = common;
                vt.next_tick =
                    now.saturating_add(time_us.saturating_mul(crate::cpu::SCHEDULER_TICKS_PER_US));
                cpu.refresh_next_vtimer_tick();
                cpu.gpr[2] = 0;
            } else {
                cpu.gpr[2] = 0x8002_0195;
            }
        }
        NID_SCE_KERNEL_START_VTIMER => {
            let id = cpu.gpr[4];
            let now = cpu.scheduler_tick();
            if let Some(vt) = cpu.vtimers.get_mut(&id) {
                vt.active = true;
                if vt.next_tick < now {
                    vt.next_tick = now;
                }
                cpu.refresh_next_vtimer_tick();
                cpu.gpr[2] = 0;
            } else {
                cpu.gpr[2] = 0x8002_0195;
            }
        }
        NID_SCE_AUDIO_CHANGE_CH_VOL => {
            cpu.gpr[2] = cpu.audio_mixer.change_volume(
                cpu.gpr[4],
                cpu.gpr[5] as i32,
                cpu.gpr[6] as i32,
            );
        }
        NID_SCE_AUDIO_CHANGE_CH_CFG => {
            cpu.gpr[2] = cpu.audio_mixer.change_config(cpu.gpr[4], cpu.gpr[5] as i32);
        }
        NID_SCE_SAS_INIT => {
            cpu.gpr[2] = cpu.sas.init(cpu.gpr[5], cpu.gpr[6], cpu.gpr[7]);
        }
        NID_SCE_SAS_GET_OUTPUT_MODE => {
            cpu.gpr[2] = cpu.sas.output_mode();
        }
        NID_SCE_SAS_SET_VOICE => {
            cpu.gpr[2] = cpu.sas.set_voice(cpu.gpr[5], cpu.gpr[6], cpu.gpr[7], cpu.gpr[8]);
        }
        NID_SCE_SAS_SET_PITCH => {
            cpu.gpr[2] = cpu.sas.set_pitch(cpu.gpr[5], cpu.gpr[6]);
        }
        NID_SCE_SAS_SET_VOLUME => {
            cpu.gpr[2] = cpu.sas.set_volume(
                cpu.gpr[5],
                cpu.gpr[6] as i32,
                cpu.gpr[7] as i32,
                cpu.gpr[8] as i32,
                cpu.gpr[9] as i32,
            );
        }
        NID_SCE_SAS_SET_SIMPLE_ADSR => {
            cpu.gpr[2] = cpu.sas.set_simple_adsr(cpu.gpr[5], cpu.gpr[6], cpu.gpr[7]);
        }
        NID_SCE_SAS_SET_KEY_ON => {
            cpu.gpr[2] = cpu.sas.set_key_on(cpu.gpr[5]);
        }
        NID_SCE_SAS_SET_KEY_OFF => {
            cpu.gpr[2] = cpu.sas.set_key_off(cpu.gpr[5]);
        }
        NID_SCE_SAS_REV_TYPE => {
            cpu.gpr[2] = cpu.sas.set_rev_type(cpu.gpr[5] as i32);
        }
        NID_SCE_SAS_REV_PARAM => {
            cpu.gpr[2] = cpu.sas.set_rev_param(cpu.gpr[5] as i32, cpu.gpr[6] as i32);
        }
        NID_SCE_SAS_REV_VON => {
            cpu.gpr[2] = cpu.sas.set_rev_von(cpu.gpr[5], cpu.gpr[6]);
        }
        NID_SCE_SAS_REV_EVOL => {
            cpu.gpr[2] = cpu.sas.set_rev_evol(cpu.gpr[5] as i32, cpu.gpr[6] as i32);
        }
        NID_SCE_SAS_CORE => {
            let out_ptr = cpu.gpr[5];
            cpu.gpr[2] = cpu.sas.core(mem, out_ptr);
            cpu.audio_mixer.record_sas_buffer(out_ptr);
        }
        NID_SCE_KERNEL_POLL_SEMA => {
            let id = cpu.gpr[4];
            let need = (cpu.gpr[5] as i32).max(1);
            let Some(&cur_val) = cpu.semas.get(&id) else {
                cpu.gpr[2] = 0x8002_01B6;
                return;
            };
            if cur_val >= need {
                cpu.semas.insert(id, cur_val - need);
                cpu.gpr[2] = 0;
            } else {
                cpu.gpr[2] = 0x8002_01B7; // SCE_KERNEL_ERROR_SEMA_ZERO
            }
        }
        NID_SCE_SAS_GET_END_FLAG => {
            cpu.gpr[2] = cpu.sas.get_end_flag();
        }
        NID_SCE_KERNEL_POLL_EF => {
            let id = cpu.gpr[4];
            let bits = cpu.gpr[5];
            let mode = cpu.gpr[6];
            let out_ptr = cpu.gpr[7];
            let Some(&cur) = cpu.event_flags.get(&id) else {
                cpu.gpr[2] = 0x8002_01B5; // SCE_KERNEL_ERROR_UNKNOWN_EVFID
                return;
            };
            let matched = if (mode & 0x01) != 0 {
                (cur & bits) != 0
            } else {
                (cur & bits) == bits
            };
            if matched {
                if out_ptr != 0 {
                    mem.write_u32(out_ptr, cur);
                }
                if (mode & 0x20) != 0 {
                    cpu.event_flags.insert(id, 0);
                } else if (mode & 0x10) != 0 {
                    cpu.event_flags.insert(id, cur & !bits);
                }
                cpu.gpr[2] = 0;
            } else {
                cpu.gpr[2] = 0x8002_01AF; // SCE_KERNEL_ERROR_WAIT_TIMEOUT / poll unmet
            }
        }
        NID_SCE_KERNEL_EXIT_THREAD | NID_SCE_KERNEL_EXIT_DELETE_THREAD => {
            if let Some(cur_idx) = cpu.current_thread_idx {
                cpu.threads[cur_idx].started = false;
            }
            cpu.gpr[2] = 0;
            cpu.yield_thread_from_stub();
        }
        NID_SCE_KERNEL_MEMSET => {
            let dst = cpu.gpr[4];
            let val = cpu.gpr[5] as u8;
            let len = cpu.gpr[6].min(16 * 1024 * 1024);
            mem.fill_bytes(dst, val, len as usize);
            cpu.gpr[2] = dst;
        }
        _ => {
            if cpu.logging_enabled {
                cpu.hle_logs.push(format!(
                    "[HLE] Stubbed NID 0x{nid:08X} ({})",
                    nid_name(nid)
                ));
            }
            cpu.gpr[2] = 0;
        }
    }
}

fn write_font_style(mem: &mut PspMemory, addr: u32) {
    mem.write_u32(addr, 14.0f32.to_bits());       // fontH
    mem.write_u32(addr + 4, 14.0f32.to_bits());   // fontV
    mem.write_u32(addr + 8, 128.0f32.to_bits());  // fontHRes
    mem.write_u32(addr + 12, 128.0f32.to_bits()); // fontVRes
    mem.write_u32(addr + 16, 1.0f32.to_bits());   // fontWeight
    mem.write_u16(addr + 20, 1);                  // fontFamily (sans-serif)
    mem.write_u16(addr + 22, 1);                  // fontStyle
    mem.write_u16(addr + 24, 0);                  // fontStyleSub
    mem.write_u16(addr + 26, 1);                  // fontLanguage (Japanese)
    mem.write_u16(addr + 28, 1);                  // fontRegion
    mem.write_u16(addr + 30, 1);                  // fontCountry
    mem.write_bytes(addr + 32, b"jpn0.pgf\0");
}

fn parse_sce_lbn(s: &str) -> Option<(u32, u64)> {
    let rest = s.strip_prefix("sce_lbn")?;
    let (lba_str, size_str) = rest.split_once("_size")?;
    let parse_num = |t: &str| -> Option<u64> {
        let t = t.trim();
        if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
            if hex.is_empty() {
                Some(0)
            } else {
                u64::from_str_radix(hex, 16).ok()
            }
        } else {
            t.parse::<u64>().ok()
        }
    };
    let lba = parse_num(lba_str)? as u32;
    let size = parse_num(size_str)?;
    Some((lba, size))
}

fn seek_file(cpu: &mut CpuState, fd: u32, off: i64, whence: u32) -> u32 {
    let Some(f) = cpu.open_files.get_mut(&fd) else {
        return 0x8001_0009u32;
    };
    let base = match whence {
        0 => 0i64,
        1 => f.pos as i64,
        2 => f.size as i64,
        _ => return 0x8001_0016u32,
    };
    let next = (base + off).clamp(0, f.size as i64) as u64;
    f.pos = next;
    next as u32
}

fn read_cstr(mem: &PspMemory, mut addr: u32) -> String {
    let mut bytes = Vec::new();
    for _ in 0..512 {
        let b = mem.read_u8(addr);
        if b == 0 {
            break;
        }
        bytes.push(b);
        addr = addr.wrapping_add(1);
    }
    String::from_utf8_lossy(&bytes).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::PspThread;
    use crate::memory::RAM_BASE;

    #[test]
    fn silent_atrac_reports_end_of_stream() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        let samples = crate::memory::RAM_BASE;
        let finished = samples + 4;
        let remaining = samples + 8;
        mem.write_u32(samples, 2048);
        mem.write_u32(finished, 0);
        mem.write_u32(remaining, 3);
        cpu.gpr[6] = samples;
        cpu.gpr[7] = finished;
        cpu.gpr[8] = remaining;

        dispatch(NID_SCE_ATRAC_DECODE_DATA, &mut cpu, &mut mem);

        assert_eq!(cpu.gpr[2], 0x8063_0024);
        assert_eq!(mem.read_u32(samples), 0);
        assert_eq!(mem.read_u32(finished), 1);
        assert_eq!(mem.read_u32(remaining), 0);
    }

    fn make_started_thread(id: u32, entry: u32) -> PspThread {
        PspThread {
            id,
            entry,
            gpr: [0; 32],
            fpr: [0.0; 32],
            vfpu: [0.0; 128],
            vfpu_prefix: [0xe4, 0xe4, 0],
            vfpu_cc: 0,
            fcr31_cc: false,
            fcr31: 0,
            lo: 0,
            hi: 0,
            pc: entry,
            started: true,
            priority: 32,
            waiting_sema: None,
            waiting_ef: None,
            waiting_mutex: None,
            waiting_frame: false,
            waiting_vblank: false,
            wait_vblanks: 0,
            delay_until: None,
            sleeping: false,
            wakeup_count: 0,
        }
    }

    #[test]
    fn one_millisecond_delay_expires_before_vblank() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        cpu.threads = vec![
            make_started_thread(1, 0x0880_0100),
            make_started_thread(2, 0x0880_0200),
        ];
        cpu.current_thread_idx = Some(0);
        cpu.begin_scheduler_frame();
        cpu.gpr[4] = 1_000;
        cpu.gpr[31] = 0x0880_0108;

        dispatch(NID_SCE_KERNEL_DELAY_THREAD, &mut cpu, &mut mem);
        assert_eq!(cpu.current_thread_idx, Some(1));
        assert_eq!(cpu.steps_until_scheduler_event(), 90_000);
        cpu.insn_count = 89_999;
        cpu.yield_thread();
        assert_eq!(cpu.current_thread_idx, Some(1));
        cpu.insn_count += 1;
        cpu.yield_thread();
        assert_eq!(cpu.current_thread_idx, Some(0));
        assert_eq!(cpu.pc, 0x0880_0108);
        assert!(!cpu.vblank_wait);
    }

    #[test]
    fn delay_crosses_vblank_without_waking_early() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        cpu.threads.push(make_started_thread(1, 0x0880_0100));
        cpu.current_thread_idx = Some(0);
        cpu.begin_scheduler_frame();
        cpu.gpr[4] = 20_000;
        dispatch(NID_SCE_KERNEL_DELAY_THREAD_CB, &mut cpu, &mut mem);
        assert!(cpu.vblank_wait);
        assert_eq!(cpu.threads[0].delay_until, Some(1_800_000));

        cpu.begin_scheduler_frame();
        assert!(!cpu.vblank_wait);
        assert_eq!(cpu.threads[0].delay_until, None);
    }

    #[test]
    fn instruction_slice_does_not_start_a_new_vblank() {
        let mut cpu = CpuState::new();
        cpu.begin_scheduler_frame();
        cpu.insn_count = 300_000;
        cpu.begin_scheduler_frame();
        assert_eq!(cpu.steps_until_scheduler_event(), 1_200_000);

        cpu.insn_count = 1_500_000;
        cpu.yield_thread();
        assert!(cpu.vblank_wait);
        cpu.begin_scheduler_frame();
        assert_eq!(cpu.steps_until_scheduler_event(), 1_500_000);
    }

    #[test]
    fn display_wait_lets_a_short_timer_finish_first() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        cpu.threads = vec![
            make_started_thread(1, 0x0880_0100),
            make_started_thread(2, 0x0880_0200),
        ];
        cpu.current_thread_idx = Some(0);
        cpu.begin_scheduler_frame();
        cpu.gpr[4] = 1_000;
        dispatch(NID_SCE_KERNEL_DELAY_THREAD, &mut cpu, &mut mem);
        assert_eq!(cpu.current_thread_idx, Some(1));

        dispatch(NID_SCE_DISPLAY_WAIT_VBLANK_START, &mut cpu, &mut mem);
        assert!(!cpu.vblank_wait);
        assert_eq!(cpu.current_thread_idx, Some(0));
        assert!(cpu.threads[1].waiting_vblank);
        assert_eq!(cpu.steps_until_scheduler_event(), 1_410_000);
    }

    #[test]
    fn secondary_vblank_wait_does_not_abort_runnable_main_thread_early() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        cpu.threads = vec![
            make_started_thread(1, 0x0880_0100),
            make_started_thread(2, 0x0880_0200),
        ];
        // Preemption switched to thread 1 while thread 0 is still mid-frame.
        cpu.current_thread_idx = Some(1);
        cpu.gpr[31] = 0x0880_0208;

        dispatch(NID_SCE_DISPLAY_WAIT_VBLANK_START_CB, &mut cpu, &mut mem);
        assert!(!cpu.vblank_wait, "thread 1 must not cut thread 0 short");
        assert_eq!(cpu.current_thread_idx, Some(0));
        assert!(cpu.threads[1].waiting_frame);
        assert!(cpu.threads[1].waiting_vblank);

        // Once thread 0 finishes and sleeps, all runnable threads are waiting and VBlank triggers.
        cpu.gpr[31] = 0x0880_0108;
        dispatch(NID_SCE_KERNEL_SLEEP_THREAD_CB, &mut cpu, &mut mem);
        assert!(cpu.vblank_wait);
        assert!(cpu.threads[0].sleeping);

        // Thread 0 stays asleep across VBlank #1 until sceKernelWakeupThread(1) is called.
        cpu.gpr[4] = 1;
        dispatch(NID_SCE_KERNEL_WAKEUP_THREAD, &mut cpu, &mut mem);
        assert!(!cpu.threads[0].sleeping);
    }

    #[test]
    fn vtimer_fires_handler_with_common_arg_and_reschedules() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        let common = RAM_BASE + 0x200;
        let handler = RAM_BASE + 0x100;
        let idle_fn = RAM_BASE + 0x180;
        mem.write_u32(common, 0);

        // Handler increments *(common) by 1 and returns 0 on the second firing to stop.
        // lw $t0, 0($a3); addiu $t0, $t0, 1; sw $t0, 0($a3);
        // slti $t1, $t0, 2; addiu $v0, $zero, 5000; movz $v0, $zero, $t1; jr $ra; nop
        let handler_insns = [
            0x8CE8_0000u32, // lw $t0, 0($a3)
            0x2508_0001,    // addiu $t0, $t0, 1
            0xACE8_0000,    // sw $t0, 0($a3)
            0x2909_0002,    // slti $t1, $t0, 2
            0x2402_1388,    // addiu $v0, $zero, 5000
            0x0009_100A,    // movz $v0, $zero, $t1
            0x03E0_0008,    // jr $ra
            0x0000_0000,    // nop
        ];
        for (i, w) in handler_insns.iter().enumerate() {
            mem.write_u32(handler + (i as u32) * 4, *w);
        }
        // Simple idle loop: j idle_fn; nop
        mem.write_u32(idle_fn, 0x0800_0000 | ((idle_fn >> 2) & 0x03FF_FFFF));
        mem.write_u32(idle_fn + 4, 0);

        let mut th = make_started_thread(1, idle_fn);
        th.gpr[29] = RAM_BASE + 0x4000;
        cpu.threads = vec![th];
        cpu.current_thread_idx = Some(0);
        cpu.gpr[29] = RAM_BASE + 0x4000;
        cpu.pc = idle_fn;
        cpu.running = true;

        dispatch(NID_SCE_KERNEL_CREATE_VTIMER, &mut cpu, &mut mem);
        let vid = cpu.gpr[2];
        cpu.gpr[4] = vid;
        cpu.gpr[6] = 0;
        cpu.gpr[7] = 0;
        cpu.gpr[8] = handler;
        cpu.gpr[9] = common;
        dispatch(NID_SCE_KERNEL_SET_VTIMER_HANDLER_WIDE, &mut cpu, &mut mem);
        assert_eq!(cpu.gpr[2], 0);

        cpu.gpr[4] = vid;
        dispatch(NID_SCE_KERNEL_START_VTIMER, &mut cpu, &mut mem);
        assert_eq!(cpu.gpr[2], 0);

        // One 16.6 ms frame runs VTimer at t=0 (count->1, +5ms), t=5ms (count->2, return 0 -> stop).
        crate::interp::run_frame(&mut cpu, &mut mem, 1_500_000);
        assert_eq!(mem.read_u32(common), 2);
        assert_eq!(cpu.vtimers[&vid].handler, 0);
    }

    #[test]
    fn priority_and_dispatch_suspend_prevent_lower_priority_preemption() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        let mut hi = make_started_thread(1, 0x0880_0100);
        hi.priority = 17;
        let mut lo = make_started_thread(2, 0x0880_0200);
        lo.priority = 18;
        cpu.threads = vec![hi, lo];
        cpu.current_thread_idx = Some(0);
        cpu.pc = 0x0880_0100;

        // Higher-priority runnable thread must not be preempted by lower-priority thread.
        cpu.yield_thread();
        assert_eq!(cpu.current_thread_idx, Some(0));

        // Blocking lets lower-priority thread run; SuspendDispatchThread locks out preemption.
        cpu.semas.insert(10, 0);
        cpu.gpr[4] = 10;
        cpu.gpr[5] = 1;
        cpu.gpr[31] = 0x0880_0104;
        dispatch(NID_SCE_KERNEL_WAIT_SEMA, &mut cpu, &mut mem);
        assert_eq!(cpu.current_thread_idx, Some(1));

        dispatch(NID_SCE_KERNEL_SUSPEND_DISPATCH_THREAD, &mut cpu, &mut mem);
        assert_eq!(cpu.gpr[2], 0);
        cpu.gpr[4] = 10;
        cpu.gpr[5] = 1;
        dispatch(NID_SCE_KERNEL_SIGNAL_SEMA, &mut cpu, &mut mem);
        cpu.yield_thread();
        assert_eq!(cpu.current_thread_idx, Some(1));

        cpu.gpr[4] = 0;
        dispatch(NID_SCE_KERNEL_RESUME_DISPATCH_THREAD, &mut cpu, &mut mem);
        assert_eq!(cpu.gpr[2], 1);
        cpu.yield_thread();
        assert_eq!(cpu.current_thread_idx, Some(0));
    }
}
