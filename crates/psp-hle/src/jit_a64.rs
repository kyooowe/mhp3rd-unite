#![allow(clippy::too_many_arguments)]

//! Native ARM64 (AArch64) JIT compiler for Allegrex guest code on Android/Linux ARM64.
//!
//! Includes:
//! - Full AArch64 + ARM NEON instruction encoder (`enc`, compiled on all targets for verification).
//! - Direct-mapped 65,536-entry block cache with `code_epoch` invalidation and register-pinned dispatch chaining.
//! - Direct guest RAM load/store fast paths with page-cross, code-page, and write-tracking guards.
//! - ARM NEON fast paths for common VFPU vector and matrix operations (`vadd`/`vsub`/`vmul`/`vdiv`/`vscl`/`vdot`/`vhdp`/`vmin`/`vmax`/`vabs`/`vneg`/`vsqrt`/`vmov`/`vzero`/`vone`/`vsat0`/`vsat1`/`vmmul`/`vtfm`/`vmidt`/`lv.q`/`sv.q`).
//! - Exact interpreter fallback for rare/unsupported instructions, syscalls, breaks, VFPU branches, and non-default prefixes.

#[allow(dead_code)]
pub(crate) mod enc {
    pub const WZR: u8 = 31;
    pub const XZR: u8 = 31;
    pub const SP: u8 = 31;
    pub const LR: u8 = 30;
    pub const FP: u8 = 29;

    pub const EQ: u8 = 0;
    pub const NE: u8 = 1;
    pub const CS: u8 = 2;
    pub const HS: u8 = 2;
    pub const CC: u8 = 3;
    pub const LO: u8 = 3;
    pub const MI: u8 = 4;
    pub const PL: u8 = 5;
    pub const VS: u8 = 6;
    pub const VC: u8 = 7;
    pub const HI: u8 = 8;
    pub const LS: u8 = 9;
    pub const GE: u8 = 10;
    pub const LT: u8 = 11;
    pub const GT: u8 = 12;
    pub const LE: u8 = 13;

    #[derive(Default)]
    pub struct Label {
        pos: Option<usize>,
        fixups: Vec<(usize, FixupKind)>,
    }

    #[derive(Clone, Copy)]
    enum FixupKind {
        B26,
        BCond19,
        Cbz19,
    }

    impl Label {
        pub fn new() -> Self {
            Self::default()
        }
    }

    pub struct Asm {
        pub code: Vec<u8>,
    }

    impl Asm {
        pub fn new() -> Self {
            Self {
                code: Vec::with_capacity(512),
            }
        }

        #[inline]
        pub fn len(&self) -> usize {
            self.code.len()
        }

        #[inline]
        pub fn emit32(&mut self, insn: u32) {
            self.code.extend_from_slice(&insn.to_le_bytes());
        }

        fn patch(&mut self, off: usize, target: usize, kind: FixupKind) {
            let delta = (target as isize - off as isize) / 4;
            let mut word = u32::from_le_bytes(self.code[off..off + 4].try_into().unwrap());
            match kind {
                FixupKind::B26 => {
                    debug_assert!((-(1 << 25)..(1 << 25)).contains(&delta));
                    word = (word & !0x03FF_FFFF) | ((delta as u32) & 0x03FF_FFFF);
                }
                FixupKind::BCond19 | FixupKind::Cbz19 => {
                    debug_assert!((-(1 << 18)..(1 << 18)).contains(&delta));
                    word = (word & !(0x7_FFFF << 5)) | (((delta as u32) & 0x7_FFFF) << 5);
                }
            }
            self.code[off..off + 4].copy_from_slice(&word.to_le_bytes());
        }

        pub fn bind(&mut self, label: &mut Label) {
            let target = self.code.len();
            label.pos = Some(target);
            let fixups = std::mem::take(&mut label.fixups);
            for (off, kind) in fixups {
                self.patch(off, target, kind);
            }
        }

        fn emit_branch_label(&mut self, base: u32, kind: FixupKind, label: &mut Label) {
            let off = self.code.len();
            self.emit32(base);
            if let Some(target) = label.pos {
                self.patch(off, target, kind);
            } else {
                label.fixups.push((off, kind));
            }
        }

        // ---- Branches ----

        pub fn b(&mut self, label: &mut Label) {
            self.emit_branch_label(0x1400_0000, FixupKind::B26, label);
        }

        pub fn b_cond(&mut self, cond: u8, label: &mut Label) {
            self.emit_branch_label(0x5400_0000 | u32::from(cond & 15), FixupKind::BCond19, label);
        }

        pub fn cbz32(&mut self, rt: u8, label: &mut Label) {
            self.emit_branch_label(0x3400_0000 | u32::from(rt & 31), FixupKind::Cbz19, label);
        }

        pub fn cbnz32(&mut self, rt: u8, label: &mut Label) {
            self.emit_branch_label(0x3500_0000 | u32::from(rt & 31), FixupKind::Cbz19, label);
        }

        pub fn cbz64(&mut self, rt: u8, label: &mut Label) {
            self.emit_branch_label(0xB400_0000 | u32::from(rt & 31), FixupKind::Cbz19, label);
        }

        pub fn cbnz64(&mut self, rt: u8, label: &mut Label) {
            self.emit_branch_label(0xB500_0000 | u32::from(rt & 31), FixupKind::Cbz19, label);
        }

        pub fn br(&mut self, rn: u8) {
            self.emit32(0xD61F_0000 | (u32::from(rn & 31) << 5));
        }

        pub fn blr(&mut self, rn: u8) {
            self.emit32(0xD63F_0000 | (u32::from(rn & 31) << 5));
        }

        pub fn ret(&mut self) {
            self.emit32(0xD65F_03C0);
        }

        // ---- Move & immediates ----

        pub fn mov32(&mut self, rd: u8, rm: u8) {
            // ORR Wd, WZR, Wm
            self.orr32(rd, WZR, rm);
        }

        pub fn mov64(&mut self, rd: u8, rm: u8) {
            // ORR Xd, XZR, Xm
            self.emit32(0xAA00_03E0 | (u32::from(rm & 31) << 16) | u32::from(rd & 31));
        }

        pub fn movz32(&mut self, rd: u8, imm16: u16, hw: u8) {
            self.emit32(
                0x5280_0000
                    | (u32::from(hw & 1) << 21)
                    | (u32::from(imm16) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn movk32(&mut self, rd: u8, imm16: u16, hw: u8) {
            self.emit32(
                0x7280_0000
                    | (u32::from(hw & 1) << 21)
                    | (u32::from(imm16) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn mov_imm32(&mut self, rd: u8, val: u32) {
            let lo = val as u16;
            let hi = (val >> 16) as u16;
            if hi == 0 {
                self.movz32(rd, lo, 0);
            } else if lo == 0 {
                self.movz32(rd, hi, 1);
            } else {
                self.movz32(rd, lo, 0);
                self.movk32(rd, hi, 1);
            }
        }

        pub fn movz64(&mut self, rd: u8, imm16: u16, hw: u8) {
            self.emit32(
                0xD280_0000
                    | (u32::from(hw & 3) << 21)
                    | (u32::from(imm16) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn movk64(&mut self, rd: u8, imm16: u16, hw: u8) {
            self.emit32(
                0xF280_0000
                    | (u32::from(hw & 3) << 21)
                    | (u32::from(imm16) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn mov_imm64(&mut self, rd: u8, val: u64) {
            let mut emitted = false;
            for hw in 0..4u8 {
                let chunk = (val >> (hw * 16)) as u16;
                if chunk != 0 {
                    if !emitted {
                        self.movz64(rd, chunk, hw);
                        emitted = true;
                    } else {
                        self.movk64(rd, chunk, hw);
                    }
                }
            }
            if !emitted {
                self.movz64(rd, 0, 0);
            }
        }

        // ---- Integer ALU ----

        pub fn add32(&mut self, rd: u8, rn: u8, rm: u8) {
            self.emit32(
                0x0B00_0000
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn sub32(&mut self, rd: u8, rn: u8, rm: u8) {
            self.emit32(
                0x4B00_0000
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn subs32(&mut self, rd: u8, rn: u8, rm: u8) {
            self.emit32(
                0x6B00_0000
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn cmp32(&mut self, rn: u8, rm: u8) {
            self.subs32(WZR, rn, rm);
        }

        pub fn add64(&mut self, rd: u8, rn: u8, rm: u8) {
            self.emit32(
                0x8B00_0000
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn add64_lsl(&mut self, rd: u8, rn: u8, rm: u8, shift: u8) {
            debug_assert!(shift <= 63);
            self.emit32(
                0x8B00_0000
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(shift & 63) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn subs64(&mut self, rd: u8, rn: u8, rm: u8) {
            self.emit32(
                0xEB00_0000
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn cmp64(&mut self, rn: u8, rm: u8) {
            self.subs64(XZR, rn, rm);
        }

        pub fn add32_imm12(&mut self, rd: u8, rn: u8, imm12: u16) {
            debug_assert!(imm12 < 4096);
            self.emit32(
                0x1100_0000
                    | (u32::from(imm12) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn sub32_imm12(&mut self, rd: u8, rn: u8, imm12: u16) {
            debug_assert!(imm12 < 4096);
            self.emit32(
                0x5100_0000
                    | (u32::from(imm12) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn subs32_imm12(&mut self, rd: u8, rn: u8, imm12: u16) {
            debug_assert!(imm12 < 4096);
            self.emit32(
                0x7100_0000
                    | (u32::from(imm12) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn cmp32_imm12(&mut self, rn: u8, imm12: u16) {
            self.subs32_imm12(WZR, rn, imm12);
        }

        pub fn add64_imm12(&mut self, rd: u8, rn: u8, imm12: u16) {
            debug_assert!(imm12 < 4096);
            self.emit32(
                0x9100_0000
                    | (u32::from(imm12) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn add64_imm(&mut self, rd: u8, rn: u8, imm: u32, scratch: u8) {
            if imm == 0 {
                if rd != rn {
                    self.mov64(rd, rn);
                }
            } else if imm < 4096 {
                self.add64_imm12(rd, rn, imm as u16);
            } else if (imm & 0xFFF) == 0 && (imm >> 12) < 4096 {
                self.emit32(
                    0x9140_0000
                        | ((imm >> 12) << 10)
                        | (u32::from(rn & 31) << 5)
                        | u32::from(rd & 31),
                );
            } else {
                self.mov_imm32(scratch, imm);
                self.add64(rd, rn, scratch);
            }
        }

        pub fn ldrb_off(&mut self, rt: u8, rn: u8, off: i32, scratch: u8) {
            if (0..4096).contains(&off) {
                self.ldrb_imm(rt, rn, off);
            } else {
                self.add64_imm(scratch, rn, off as u32, scratch);
                self.ldrb_imm(rt, scratch, 0);
            }
        }

        pub fn strb_off(&mut self, rt: u8, rn: u8, off: i32, scratch: u8) {
            if (0..4096).contains(&off) {
                self.strb_imm(rt, rn, off);
            } else {
                self.add64_imm(scratch, rn, off as u32, scratch);
                self.strb_imm(rt, scratch, 0);
            }
        }

        pub fn ldrq_off(&mut self, qt: u8, rn: u8, off: i32, scratch: u8) {
            if off >= 0 && off % 16 == 0 && (off / 16) < 4096 {
                self.ldrq_imm(qt, rn, off);
            } else {
                self.add64_imm(scratch, rn, off as u32, scratch);
                self.ldrq_imm(qt, scratch, 0);
            }
        }

        pub fn strq_off(&mut self, qt: u8, rn: u8, off: i32, scratch: u8) {
            if off >= 0 && off % 16 == 0 && (off / 16) < 4096 {
                self.strq_imm(qt, rn, off);
            } else {
                self.add64_imm(scratch, rn, off as u32, scratch);
                self.strq_imm(qt, scratch, 0);
            }
        }

        pub fn add32_imm(&mut self, rd: u8, rn: u8, imm: i32, scratch: u8) {
            if imm == 0 {
                if rd != rn {
                    self.mov32(rd, rn);
                }
            } else if (0..4096).contains(&imm) {
                self.add32_imm12(rd, rn, imm as u16);
            } else if (-4095..0).contains(&imm) {
                self.sub32_imm12(rd, rn, (-imm) as u16);
            } else {
                self.mov_imm32(scratch, imm as u32);
                self.add32(rd, rn, scratch);
            }
        }

        pub fn cmp32_imm(&mut self, rn: u8, imm: i32, scratch: u8) {
            if (0..4096).contains(&imm) {
                self.cmp32_imm12(rn, imm as u16);
            } else if (-4095..0).contains(&imm) {
                // CMN Wn, #(-imm) = ADDS WZR, Wn, #(-imm)
                self.emit32(0x3100_0000 | (u32::from((-imm) as u16) << 10) | (u32::from(rn & 31) << 5) | u32::from(WZR));
            } else {
                self.mov_imm32(scratch, imm as u32);
                self.cmp32(rn, scratch);
            }
        }

        pub fn and32(&mut self, rd: u8, rn: u8, rm: u8) {
            self.emit32(
                0x0A00_0000
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn orr32(&mut self, rd: u8, rn: u8, rm: u8) {
            self.emit32(
                0x2A00_0000
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn eor32(&mut self, rd: u8, rn: u8, rm: u8) {
            self.emit32(
                0x4A00_0000
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn mvn32(&mut self, rd: u8, rm: u8) {
            // ORN Wd, WZR, Wm
            self.emit32(0x2A20_03E0 | (u32::from(rm & 31) << 16) | u32::from(rd & 31));
        }

        /// `AND Wd, Wn, #0x1FFF_FFFF` (N=0, immr=0, imms=28).
        pub fn and32_psp_mask(&mut self, rd: u8, rn: u8) {
            self.emit32(0x1200_7000 | (u32::from(rn & 31) << 5) | u32::from(rd & 31));
        }

        /// `AND Wd, Wn, #0x0FFF` (N=0, immr=0, imms=11).
        pub fn and32_page_off(&mut self, rd: u8, rn: u8) {
            self.emit32(0x1200_2C00 | (u32::from(rn & 31) << 5) | u32::from(rd & 31));
        }

        /// `AND Wd, Wn, #0x7FFF_FFFF` (N=0, immr=0, imms=30).
        pub fn and32_abs_f32(&mut self, rd: u8, rn: u8) {
            self.emit32(0x1200_7800 | (u32::from(rn & 31) << 5) | u32::from(rd & 31));
        }

        /// `EOR Wd, Wn, #0x8000_0000` (N=0, immr=1, imms=0).
        pub fn eor32_sign_bit(&mut self, rd: u8, rn: u8) {
            self.emit32(0x5201_0000 | (u32::from(rn & 31) << 5) | u32::from(rd & 31));
        }

        // ---- Conditional select ----

        pub fn csel32(&mut self, rd: u8, rn: u8, rm: u8, cond: u8) {
            self.emit32(
                0x1A80_0000
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(cond & 15) << 12)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn cset32(&mut self, rd: u8, cond: u8) {
            self.emit32(0x1A9F_07E0 | (u32::from((cond ^ 1) & 15) << 12) | u32::from(rd & 31));
        }

        pub fn csinc64(&mut self, rd: u8, rn: u8, rm: u8, cond: u8) {
            self.emit32(
                0x9A80_0400
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(cond & 15) << 12)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        // ---- Shifts & bitfield ----

        pub fn lsl32_imm(&mut self, rd: u8, rn: u8, sh: u8) {
            let sh = sh & 31;
            if sh == 0 {
                if rd != rn {
                    self.mov32(rd, rn);
                }
                return;
            }
            let immr = (32 - sh) & 31;
            let imms = 31 - sh;
            self.emit32(
                0x5300_0000
                    | (u32::from(immr) << 16)
                    | (u32::from(imms) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn lsr32_imm(&mut self, rd: u8, rn: u8, sh: u8) {
            let sh = sh & 31;
            self.emit32(
                0x5300_7C00
                    | (u32::from(sh) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn asr32_imm(&mut self, rd: u8, rn: u8, sh: u8) {
            let sh = sh & 31;
            self.emit32(
                0x1300_7C00
                    | (u32::from(sh) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn ror32_imm(&mut self, rd: u8, rn: u8, sh: u8) {
            let sh = sh & 31;
            if sh == 0 {
                if rd != rn {
                    self.mov32(rd, rn);
                }
                return;
            }
            self.emit32(
                0x1380_0000
                    | (u32::from(rn & 31) << 16)
                    | (u32::from(sh) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn lslv32(&mut self, rd: u8, rn: u8, rm: u8) {
            self.emit32(
                0x1AC0_2000
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn lsrv32(&mut self, rd: u8, rn: u8, rm: u8) {
            self.emit32(
                0x1AC0_2400
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn asrv32(&mut self, rd: u8, rn: u8, rm: u8) {
            self.emit32(
                0x1AC0_2800
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn lsr64_imm(&mut self, rd: u8, rn: u8, sh: u8) {
            let sh = sh & 63;
            self.emit32(
                0xD340_FC00
                    | (u32::from(sh) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn sxtb32(&mut self, rd: u8, rn: u8) {
            self.emit32(0x1300_1C00 | (u32::from(rn & 31) << 5) | u32::from(rd & 31));
        }

        pub fn sxth32(&mut self, rd: u8, rn: u8) {
            self.emit32(0x1300_3C00 | (u32::from(rn & 31) << 5) | u32::from(rd & 31));
        }

        pub fn rev32(&mut self, rd: u8, rn: u8) {
            self.emit32(0x5AC0_0800 | (u32::from(rn & 31) << 5) | u32::from(rd & 31));
        }

        pub fn rev16_32(&mut self, rd: u8, rn: u8) {
            self.emit32(0x5AC0_0400 | (u32::from(rn & 31) << 5) | u32::from(rd & 31));
        }

        pub fn rbit32(&mut self, rd: u8, rn: u8) {
            self.emit32(0x5AC0_0000 | (u32::from(rn & 31) << 5) | u32::from(rd & 31));
        }

        pub fn clz32(&mut self, rd: u8, rn: u8) {
            self.emit32(0x5AC0_1000 | (u32::from(rn & 31) << 5) | u32::from(rd & 31));
        }

        pub fn ubfx32(&mut self, rd: u8, rn: u8, lsb: u8, width: u8) {
            let lsb = lsb & 31;
            let imms = (lsb + width - 1) & 31;
            self.emit32(
                0x5300_0000
                    | (u32::from(lsb) << 16)
                    | (u32::from(imms) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn bfi32(&mut self, rd: u8, rn: u8, lsb: u8, width: u8) {
            let lsb = lsb & 31;
            let immr = (32 - lsb) & 31;
            let imms = (width - 1) & 31;
            self.emit32(
                0x3300_0000
                    | (u32::from(immr) << 16)
                    | (u32::from(imms) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        // ---- Multiply & divide ----

        pub fn smull(&mut self, rd: u8, rn: u8, rm: u8) {
            self.emit32(
                0x9B20_7C00
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn umull(&mut self, rd: u8, rn: u8, rm: u8) {
            self.emit32(
                0x9BA0_7C00
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn smaddl(&mut self, rd: u8, rn: u8, rm: u8, ra: u8) {
            self.emit32(
                0x9B20_0000
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(ra & 31) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn smsubl(&mut self, rd: u8, rn: u8, rm: u8, ra: u8) {
            self.emit32(
                0x9B20_8000
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(ra & 31) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn umaddl(&mut self, rd: u8, rn: u8, rm: u8, ra: u8) {
            self.emit32(
                0x9BA0_0000
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(ra & 31) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn umsubl(&mut self, rd: u8, rn: u8, rm: u8, ra: u8) {
            self.emit32(
                0x9BA0_8000
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(ra & 31) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn sdiv32(&mut self, rd: u8, rn: u8, rm: u8) {
            self.emit32(
                0x1AC0_0C00
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn udiv32(&mut self, rd: u8, rn: u8, rm: u8) {
            self.emit32(
                0x1AC0_0800
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn msub32(&mut self, rd: u8, rn: u8, rm: u8, ra: u8) {
            self.emit32(
                0x1B00_8000
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(ra & 31) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        // ---- Load / Store ----

        fn ld_st_uimm(&mut self, base_op: u32, rt: u8, rn: u8, off: i32, scale: u32) {
            let align = 1i32 << scale;
            debug_assert!(off >= 0 && off % align == 0 && (off >> scale) < 4096);
            let imm12 = (off >> scale) as u32;
            self.emit32(base_op | (imm12 << 10) | (u32::from(rn & 31) << 5) | u32::from(rt & 31));
        }

        pub fn ldr32_imm(&mut self, rt: u8, rn: u8, off: i32) {
            self.ld_st_uimm(0xB940_0000, rt, rn, off, 2);
        }

        pub fn str32_imm(&mut self, rt: u8, rn: u8, off: i32) {
            self.ld_st_uimm(0xB900_0000, rt, rn, off, 2);
        }

        pub fn ldr64_imm(&mut self, rt: u8, rn: u8, off: i32) {
            self.ld_st_uimm(0xF940_0000, rt, rn, off, 3);
        }

        pub fn str64_imm(&mut self, rt: u8, rn: u8, off: i32) {
            self.ld_st_uimm(0xF900_0000, rt, rn, off, 3);
        }

        pub fn ldrb_imm(&mut self, rt: u8, rn: u8, off: i32) {
            self.ld_st_uimm(0x3940_0000, rt, rn, off, 0);
        }

        pub fn strb_imm(&mut self, rt: u8, rn: u8, off: i32) {
            self.ld_st_uimm(0x3900_0000, rt, rn, off, 0);
        }

        pub fn ldrs_imm(&mut self, st: u8, rn: u8, off: i32) {
            self.ld_st_uimm(0xBD40_0000, st, rn, off, 2);
        }

        pub fn strs_imm(&mut self, st: u8, rn: u8, off: i32) {
            self.ld_st_uimm(0xBD00_0000, st, rn, off, 2);
        }

        pub fn ldrq_imm(&mut self, qt: u8, rn: u8, off: i32) {
            self.ld_st_uimm(0x3DC0_0000, qt, rn, off, 4);
        }

        pub fn strq_imm(&mut self, qt: u8, rn: u8, off: i32) {
            self.ld_st_uimm(0x3D80_0000, qt, rn, off, 4);
        }

        pub fn ldrb_reg(&mut self, rt: u8, rn: u8, rm: u8) {
            self.emit32(
                0x3860_6800
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rt & 31),
            );
        }

        pub fn ldrsb32_reg(&mut self, rt: u8, rn: u8, rm: u8) {
            self.emit32(
                0x38E0_6800
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rt & 31),
            );
        }

        pub fn ldrh_reg(&mut self, rt: u8, rn: u8, rm: u8) {
            self.emit32(
                0x7860_6800
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rt & 31),
            );
        }

        pub fn ldrsh32_reg(&mut self, rt: u8, rn: u8, rm: u8) {
            self.emit32(
                0x78E0_6800
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rt & 31),
            );
        }

        pub fn ldr32_reg(&mut self, rt: u8, rn: u8, rm: u8) {
            self.emit32(
                0xB860_6800
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rt & 31),
            );
        }

        pub fn ldrq_reg(&mut self, qt: u8, rn: u8, rm: u8) {
            self.emit32(
                0x3CE0_6800
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(qt & 31),
            );
        }

        pub fn strb_reg(&mut self, rt: u8, rn: u8, rm: u8) {
            self.emit32(
                0x3820_6800
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rt & 31),
            );
        }

        pub fn strh_reg(&mut self, rt: u8, rn: u8, rm: u8) {
            self.emit32(
                0x7820_6800
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rt & 31),
            );
        }

        pub fn str32_reg(&mut self, rt: u8, rn: u8, rm: u8) {
            self.emit32(
                0xB820_6800
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rt & 31),
            );
        }

        pub fn strq_reg(&mut self, qt: u8, rn: u8, rm: u8) {
            self.emit32(
                0x3CA0_6800
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(qt & 31),
            );
        }

        pub fn str64_reg_lsl3(&mut self, rt: u8, rn: u8, rm: u8) {
            self.emit32(
                0xF820_7800
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rt & 31),
            );
        }

        pub fn stp64_pre(&mut self, rt1: u8, rt2: u8, rn: u8, off: i32) {
            debug_assert!(off % 8 == 0 && (-512..=504).contains(&off));
            let imm7 = ((off / 8) as u32) & 0x7F;
            self.emit32(
                0xA980_0000
                    | (imm7 << 15)
                    | (u32::from(rt2 & 31) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rt1 & 31),
            );
        }

        pub fn stp64_off(&mut self, rt1: u8, rt2: u8, rn: u8, off: i32) {
            debug_assert!(off % 8 == 0 && (-512..=504).contains(&off));
            let imm7 = ((off / 8) as u32) & 0x7F;
            self.emit32(
                0xA900_0000
                    | (imm7 << 15)
                    | (u32::from(rt2 & 31) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rt1 & 31),
            );
        }

        pub fn ldp64_off(&mut self, rt1: u8, rt2: u8, rn: u8, off: i32) {
            debug_assert!(off % 8 == 0 && (-512..=504).contains(&off));
            let imm7 = ((off / 8) as u32) & 0x7F;
            self.emit32(
                0xA940_0000
                    | (imm7 << 15)
                    | (u32::from(rt2 & 31) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rt1 & 31),
            );
        }

        pub fn ldp64_post(&mut self, rt1: u8, rt2: u8, rn: u8, off: i32) {
            debug_assert!(off % 8 == 0 && (-512..=504).contains(&off));
            let imm7 = ((off / 8) as u32) & 0x7F;
            self.emit32(
                0xA8C0_0000
                    | (imm7 << 15)
                    | (u32::from(rt2 & 31) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rt1 & 31),
            );
        }

        // ---- Scalar FP (f32) ----

        pub fn fadd_s(&mut self, sd: u8, sn: u8, sm: u8) {
            self.emit32(
                0x1E20_2800
                    | (u32::from(sm & 31) << 16)
                    | (u32::from(sn & 31) << 5)
                    | u32::from(sd & 31),
            );
        }

        pub fn fsub_s(&mut self, sd: u8, sn: u8, sm: u8) {
            self.emit32(
                0x1E20_3800
                    | (u32::from(sm & 31) << 16)
                    | (u32::from(sn & 31) << 5)
                    | u32::from(sd & 31),
            );
        }

        pub fn fmul_s(&mut self, sd: u8, sn: u8, sm: u8) {
            self.emit32(
                0x1E20_0800
                    | (u32::from(sm & 31) << 16)
                    | (u32::from(sn & 31) << 5)
                    | u32::from(sd & 31),
            );
        }

        pub fn fdiv_s(&mut self, sd: u8, sn: u8, sm: u8) {
            self.emit32(
                0x1E20_1800
                    | (u32::from(sm & 31) << 16)
                    | (u32::from(sn & 31) << 5)
                    | u32::from(sd & 31),
            );
        }

        pub fn fsqrt_s(&mut self, sd: u8, sn: u8) {
            self.emit32(0x1E21_C000 | (u32::from(sn & 31) << 5) | u32::from(sd & 31));
        }

        pub fn fcmp_s(&mut self, sn: u8, sm: u8) {
            self.emit32(0x1E20_2000 | (u32::from(sm & 31) << 16) | (u32::from(sn & 31) << 5));
        }

        pub fn scvtf_s_w(&mut self, sd: u8, wn: u8) {
            self.emit32(0x1E22_0000 | (u32::from(wn & 31) << 5) | u32::from(sd & 31));
        }

        pub fn fcvtns_w_s(&mut self, wd: u8, sn: u8) {
            self.emit32(0x1E20_0000 | (u32::from(sn & 31) << 5) | u32::from(wd & 31));
        }

        pub fn fcvtzs_w_s(&mut self, wd: u8, sn: u8) {
            self.emit32(0x1E38_0000 | (u32::from(sn & 31) << 5) | u32::from(wd & 31));
        }

        pub fn fcvtps_w_s(&mut self, wd: u8, sn: u8) {
            self.emit32(0x1E28_0000 | (u32::from(sn & 31) << 5) | u32::from(wd & 31));
        }

        pub fn fcvtms_w_s(&mut self, wd: u8, sn: u8) {
            self.emit32(0x1E30_0000 | (u32::from(sn & 31) << 5) | u32::from(wd & 31));
        }

        // ---- ARM NEON (4x f32, .4S) ----

        pub fn fadd_4s(&mut self, vd: u8, vn: u8, vm: u8) {
            self.emit32(
                0x4E20_D400
                    | (u32::from(vm & 31) << 16)
                    | (u32::from(vn & 31) << 5)
                    | u32::from(vd & 31),
            );
        }

        pub fn fsub_4s(&mut self, vd: u8, vn: u8, vm: u8) {
            self.emit32(
                0x4EA0_D400
                    | (u32::from(vm & 31) << 16)
                    | (u32::from(vn & 31) << 5)
                    | u32::from(vd & 31),
            );
        }

        pub fn fmul_4s(&mut self, vd: u8, vn: u8, vm: u8) {
            self.emit32(
                0x6E20_DC00
                    | (u32::from(vm & 31) << 16)
                    | (u32::from(vn & 31) << 5)
                    | u32::from(vd & 31),
            );
        }

        pub fn fdiv_4s(&mut self, vd: u8, vn: u8, vm: u8) {
            self.emit32(
                0x6E20_FC00
                    | (u32::from(vm & 31) << 16)
                    | (u32::from(vn & 31) << 5)
                    | u32::from(vd & 31),
            );
        }

        pub fn fmla_4s(&mut self, vd: u8, vn: u8, vm: u8) {
            self.emit32(
                0x4E20_CC00
                    | (u32::from(vm & 31) << 16)
                    | (u32::from(vn & 31) << 5)
                    | u32::from(vd & 31),
            );
        }

        pub fn faddp_4s(&mut self, vd: u8, vn: u8, vm: u8) {
            self.emit32(
                0x6E20_D400
                    | (u32::from(vm & 31) << 16)
                    | (u32::from(vn & 31) << 5)
                    | u32::from(vd & 31),
            );
        }

        /// `FMAXNM Vd.4S, Vn.4S, Vm.4S` (returns non-NaN operand, matching Rust `f32::max`).
        pub fn fmaxnm_4s(&mut self, vd: u8, vn: u8, vm: u8) {
            self.emit32(
                0x4E20_C400
                    | (u32::from(vm & 31) << 16)
                    | (u32::from(vn & 31) << 5)
                    | u32::from(vd & 31),
            );
        }

        /// `FMINNM Vd.4S, Vn.4S, Vm.4S` (returns non-NaN operand, matching Rust `f32::min`).
        pub fn fminnm_4s(&mut self, vd: u8, vn: u8, vm: u8) {
            self.emit32(
                0x4EA0_C400
                    | (u32::from(vm & 31) << 16)
                    | (u32::from(vn & 31) << 5)
                    | u32::from(vd & 31),
            );
        }

        pub fn fabs_4s(&mut self, vd: u8, vn: u8) {
            self.emit32(0x4EA0_F800 | (u32::from(vn & 31) << 5) | u32::from(vd & 31));
        }

        pub fn fneg_4s(&mut self, vd: u8, vn: u8) {
            self.emit32(0x6EA0_F800 | (u32::from(vn & 31) << 5) | u32::from(vd & 31));
        }

        pub fn fsqrt_4s(&mut self, vd: u8, vn: u8) {
            self.emit32(0x6EA1_F800 | (u32::from(vn & 31) << 5) | u32::from(vd & 31));
        }

        pub fn fmul_4s_lane(&mut self, vd: u8, vn: u8, vm: u8, lane: u8) {
            debug_assert!(vm < 16 && lane < 4);
            let h = u32::from((lane >> 1) & 1);
            let l = u32::from(lane & 1);
            self.emit32(
                0x4F80_9000
                    | (l << 21)
                    | (u32::from(vm & 15) << 16)
                    | (h << 11)
                    | (u32::from(vn & 31) << 5)
                    | u32::from(vd & 31),
            );
        }

        pub fn fmla_4s_lane(&mut self, vd: u8, vn: u8, vm: u8, lane: u8) {
            debug_assert!(vm < 16 && lane < 4);
            let h = u32::from((lane >> 1) & 1);
            let l = u32::from(lane & 1);
            self.emit32(
                0x4F80_1000
                    | (l << 21)
                    | (u32::from(vm & 15) << 16)
                    | (h << 11)
                    | (u32::from(vn & 31) << 5)
                    | u32::from(vd & 31),
            );
        }

        pub fn movi_4s_zero(&mut self, vd: u8) {
            self.emit32(0x4F00_0400 | u32::from(vd & 31));
        }

        /// `FMOV Vd.4S, #1.0` (imm8 = 0x70: a=0, b=1, c=1, defgh=10000).
        pub fn fmov_4s_one(&mut self, vd: u8) {
            self.emit32(0x4F03_F600 | u32::from(vd & 31));
        }

        pub fn dup_4s_gpr(&mut self, vd: u8, wn: u8) {
            self.emit32(0x4E04_0C00 | (u32::from(wn & 31) << 5) | u32::from(vd & 31));
        }

        pub fn orr64_lsl(&mut self, rd: u8, rn: u8, rm: u8, shift: u8) {
            debug_assert!(shift <= 63);
            self.emit32(
                0xAA00_0000
                    | (u32::from(rm & 31) << 16)
                    | (u32::from(shift & 63) << 10)
                    | (u32::from(rn & 31) << 5)
                    | u32::from(rd & 31),
            );
        }

        pub fn ins_s_gpr(&mut self, vd: u8, lane: u8, wn: u8) {
            debug_assert!(lane < 4);
            let imm5 = (u32::from(lane) << 3) | 0b0100;
            self.emit32(0x4E00_1C00 | (imm5 << 16) | (u32::from(wn & 31) << 5) | u32::from(vd & 31));
        }

        /// `INS Vd.S[dst_lane], Vn.S[src_lane]`
        pub fn ins_s_elem(&mut self, vd: u8, dst_lane: u8, vn: u8, src_lane: u8) {
            debug_assert!(dst_lane < 4 && src_lane < 4);
            let imm5 = (u32::from(dst_lane) << 3) | 0b0100;
            let imm4 = u32::from(src_lane) << 2;
            self.emit32(
                0x6E00_0400
                    | (imm5 << 16)
                    | (imm4 << 11)
                    | (u32::from(vn & 31) << 5)
                    | u32::from(vd & 31),
            );
        }

        pub fn ld1_s_lane(&mut self, vt: u8, lane: u8, rn: u8) {
            debug_assert!(lane < 4);
            let q = u32::from((lane >> 1) & 1);
            let s = u32::from(lane & 1);
            self.emit32(
                0x0D40_8000 | (q << 30) | (s << 12) | (u32::from(rn & 31) << 5) | u32::from(vt & 31),
            );
        }

        pub fn st1_s_lane(&mut self, vt: u8, lane: u8, rn: u8) {
            debug_assert!(lane < 4);
            let q = u32::from((lane >> 1) & 1);
            let s = u32::from(lane & 1);
            self.emit32(
                0x0D00_8000 | (q << 30) | (s << 12) | (u32::from(rn & 31) << 5) | u32::from(vt & 31),
            );
        }
    }
}

#[allow(dead_code)]
#[cfg(any(
    test,
    all(target_arch = "aarch64", any(target_os = "android", target_os = "linux"))
))]
mod compiler {
    use allegrex::decode::Insn;
    use std::mem::offset_of;

    use super::enc::*;
    use crate::cpu::CpuState;
    use crate::memory::{RAM_BASE, RAM_SIZE};

    // Pinned AAPCS64 callee-saved VM registers (NEVER touch X18 - Android ShadowCallStack).
    pub const R_ENV: u8 = 19;
    pub const R_CPU: u8 = 20;
    pub const R_RAM: u8 = 21;
    pub const R_FAST_TABLE: u8 = 22;
    pub const R_STEPS_LEFT: u8 = 23;
    pub const R_EXECUTED: u8 = 24;
    pub const R_NEXT_PC: u8 = 25;
    pub const R_TAKEN: u8 = 26;
    pub const R_CODE_PAGES: u8 = 27;
    pub const R_DISPATCH: u8 = 28;

    // Caller-saved scratch registers.
    pub const R0: u8 = 0;
    pub const R1: u8 = 1;
    pub const R2: u8 = 2;
    pub const R9: u8 = 9;
    pub const R10: u8 = 10;
    pub const R11: u8 = 11;
    pub const R12: u8 = 12;
    pub const R13: u8 = 13;
    pub const R14: u8 = 14;
    pub const R15: u8 = 15;
    pub const R16: u8 = 16;

    /// Write-back basic-block guest GPR cache mapped onto caller-saved `W3..W8`.
    /// Dirty values are flushed lazily on slot eviction, slow paths, helper calls, and block exits.
    pub struct GprCache {
        slots: [Option<u8>; 6],
        dirty: [bool; 6],
        next: usize,
    }

    impl GprCache {
        const REGS: [u8; 6] = [3, 4, 5, 6, 7, 8];

        pub fn new() -> Self {
            Self {
                slots: [None; 6],
                dirty: [false; 6],
                next: 0,
            }
        }

        #[inline]
        pub fn invalidate(&mut self) {
            self.slots = [None; 6];
            self.dirty = [false; 6];
        }

        // Only the slow branch calls C. Keep W3..W8 live across ordinary RAM
        // accesses and restore them after the helper without changing dirty
        // flags, since the fast branch skips this writeback entirely.
        fn call_memory_helper(&self, a: &mut Asm, helper: u64) {
            for (i, &slot) in self.slots.iter().enumerate() {
                if let Some(reg) = slot {
                    if self.dirty[i] {
                        a.str32_imm(Self::REGS[i], R_CPU, gpr_off(reg));
                    }
                }
            }
            emit_call_helper(a, helper);
            for (i, &slot) in self.slots.iter().enumerate() {
                if let Some(reg) = slot {
                    a.ldr32_imm(Self::REGS[i], R_CPU, gpr_off(reg));
                }
            }
        }

        /// Write back all dirty cached registers to `cpu.gpr` while keeping slots valid.
        pub fn flush(&mut self, a: &mut Asm) {
            for i in 0..6 {
                if self.dirty[i] {
                    if let Some(reg) = self.slots[i] {
                        a.str32_imm(Self::REGS[i], R_CPU, gpr_off(reg));
                    }
                    self.dirty[i] = false;
                }
            }
        }

        #[inline]
        pub fn flush_and_invalidate(&mut self, a: &mut Asm) {
            self.flush(a);
            self.invalidate();
        }

        fn find(&self, reg: u8) -> Option<usize> {
            self.slots.iter().position(|&s| s == Some(reg))
        }

        fn alloc_slot(&mut self, a: &mut Asm, avoid: Option<usize>) -> usize {
            if let Some(i) = self
                .slots
                .iter()
                .position(|s| s.is_none())
                .filter(|&i| Some(i) != avoid)
            {
                return i;
            }
            let mut idx = self.next;
            if Some(idx) == avoid {
                idx = (idx + 1) % self.slots.len();
            }
            if self.dirty[idx] {
                if let Some(old_reg) = self.slots[idx] {
                    a.str32_imm(Self::REGS[idx], R_CPU, gpr_off(old_reg));
                }
                self.dirty[idx] = false;
            }
            self.next = (idx + 1) % self.slots.len();
            idx
        }

        pub fn read(&mut self, a: &mut Asm, reg: u8) -> u8 {
            if reg == 0 {
                return WZR;
            }
            if let Some(idx) = self.find(reg) {
                return Self::REGS[idx];
            }
            let idx = self.alloc_slot(a, None);
            self.slots[idx] = Some(reg);
            self.dirty[idx] = false;
            let dst = Self::REGS[idx];
            a.ldr32_imm(dst, R_CPU, gpr_off(reg));
            dst
        }

        pub fn read_pair(&mut self, a: &mut Asm, r1: u8, r2: u8) -> (u8, u8) {
            if r1 == 0 {
                return (WZR, self.read(a, r2));
            }
            if r2 == 0 {
                return (self.read(a, r1), WZR);
            }
            if r1 == r2 {
                let w = self.read(a, r1);
                return (w, w);
            }
            let i1 = match self.find(r1) {
                Some(i) => i,
                None => {
                    let i = self.alloc_slot(a, None);
                    self.slots[i] = Some(r1);
                    self.dirty[i] = false;
                    a.ldr32_imm(Self::REGS[i], R_CPU, gpr_off(r1));
                    i
                }
            };
            let i2 = match self.find(r2) {
                Some(i) => i,
                None => {
                    let i = self.alloc_slot(a, Some(i1));
                    self.slots[i] = Some(r2);
                    self.dirty[i] = false;
                    a.ldr32_imm(Self::REGS[i], R_CPU, gpr_off(r2));
                    i
                }
            };
            (Self::REGS[i1], Self::REGS[i2])
        }

        pub fn write(&mut self, a: &mut Asm, reg: u8, val_w: u8) {
            if reg == 0 {
                return;
            }
            if let Some(idx) = self.find(reg) {
                let dst = Self::REGS[idx];
                if dst != val_w {
                    a.mov32(dst, val_w);
                }
                self.dirty[idx] = true;
            } else {
                let idx = self.alloc_slot(a, None);
                self.slots[idx] = Some(reg);
                let dst = Self::REGS[idx];
                if dst != val_w {
                    a.mov32(dst, val_w);
                }
                self.dirty[idx] = true;
            }
        }
    }

    pub const CACHE_SIZE: usize = 65_536;
    pub const MAX_BLOCK_INSNS: usize = 64;

    pub const GPR_OFF: i32 = offset_of!(CpuState, gpr) as i32;
    pub const FPR_OFF: i32 = offset_of!(CpuState, fpr) as i32;
    pub const VFPU_OFF: i32 = offset_of!(CpuState, vfpu) as i32;
    pub const VFPU_PREFIX_OFF: i32 = offset_of!(CpuState, vfpu_prefix) as i32;
    pub const LO_OFF: i32 = offset_of!(CpuState, lo) as i32;
    pub const HI_OFF: i32 = offset_of!(CpuState, hi) as i32;
    pub const PC_OFF: i32 = offset_of!(CpuState, pc) as i32;
    pub const FCC_OFF: i32 = offset_of!(CpuState, fcr31_cc) as i32;
    pub const INSN_OFF: i32 = offset_of!(CpuState, insn_count) as i32;
    const _: () = assert!((GPR_OFF as usize) + 128 < 16380 && (GPR_OFF as usize) % 4 == 0);
    const _: () = assert!((FPR_OFF as usize) + 128 < 16380 && (FPR_OFF as usize) % 4 == 0);
    const _: () = assert!((VFPU_OFF as usize) + 512 <= 4095 && (VFPU_OFF as usize) % 16 == 0);
    const _: () = assert!((VFPU_PREFIX_OFF as usize) + 12 <= 4095 && (VFPU_PREFIX_OFF as usize) % 4 == 0);
    const _: () = assert!((FCC_OFF as usize) < 4096);
    const _: () = assert!((INSN_OFF as usize) < 32760 && (INSN_OFF as usize) % 8 == 0);
    const _: () = assert!((PC_OFF as usize) < 16380 && (PC_OFF as usize) % 4 == 0);
    const _: () = assert!((LO_OFF as usize) < 16380 && (LO_OFF as usize) % 4 == 0);
    const _: () = assert!((HI_OFF as usize) < 16380 && (HI_OFF as usize) % 4 == 0);

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct FastEntry {
        pub pc: u32,
        pub steps: u8,
        pub _pad: [u8; 3],
        pub ptr: *const u8,
    }

    const _: () = assert!(std::mem::size_of::<FastEntry>() == 16);

    impl Default for FastEntry {
        fn default() -> Self {
            Self {
                pc: u32::MAX,
                steps: 0,
                _pad: [0; 3],
                ptr: std::ptr::null(),
            }
        }
    }

    #[repr(C)]
    pub struct JitEnv {
        pub cpu: *mut CpuState,
        pub mem: *mut crate::memory::PspMemory,
        pub ram: *mut u8,
        pub ram_page_gen: *mut u64,
        pub ram_code_pages: *const u8,
        pub write_gen_ptr: *mut u64,
        pub code_epoch_ptr: *const u64,
        pub fast_table: *const FastEntry,
        pub dispatch_stub: *const u8,
        pub expected_epoch: u64,
        pub steps_left: i32,
        pub track_writes: u8,
    }

    pub const ENV_CPU_OFF: i32 = offset_of!(JitEnv, cpu) as i32;
    pub const ENV_RAM_OFF: i32 = offset_of!(JitEnv, ram) as i32;
    pub const ENV_PAGE_GEN_OFF: i32 = offset_of!(JitEnv, ram_page_gen) as i32;
    pub const ENV_CODE_PAGES_OFF: i32 = offset_of!(JitEnv, ram_code_pages) as i32;
    pub const ENV_WRITE_GEN_OFF: i32 = offset_of!(JitEnv, write_gen_ptr) as i32;
    pub const ENV_CODE_EPOCH_OFF: i32 = offset_of!(JitEnv, code_epoch_ptr) as i32;
    pub const ENV_FAST_TABLE_OFF: i32 = offset_of!(JitEnv, fast_table) as i32;
    pub const ENV_DISPATCH_STUB_OFF: i32 = offset_of!(JitEnv, dispatch_stub) as i32;
    pub const ENV_EXPECTED_EPOCH_OFF: i32 = offset_of!(JitEnv, expected_epoch) as i32;
    pub const ENV_STEPS_LEFT_OFF: i32 = offset_of!(JitEnv, steps_left) as i32;
    pub const ENV_TRACK_OFF: i32 = offset_of!(JitEnv, track_writes) as i32;

    pub struct Helpers {
        pub exec: u64,
        pub vfpu: u64,
        pub read_u8: u64,
        pub read_i8: u64,
        pub read_u16: u64,
        pub read_i16: u64,
        pub read_u32: u64,
        pub write_u8: u64,
        pub write_u16: u64,
        pub write_u32: u64,
    }

    #[inline]
    pub fn gpr_off(reg: u8) -> i32 {
        GPR_OFF + i32::from(reg) * 4
    }

    #[inline]
    pub fn fpr_off(reg: u8) -> i32 {
        FPR_OFF + i32::from(reg) * 4
    }

    #[inline]
    fn vfpu_off(idx: usize) -> i32 {
        VFPU_OFF + (idx as i32) * 4
    }

    pub fn is_block_stopper(pc: u32, insn: Insn) -> bool {
        matches!(
            insn,
            Insn::Syscall { .. } | Insn::Break { .. } | Insn::VfpuBranch { .. }
        ) || (matches!(insn, Insn::Addu { .. }) && matches!(pc, 0x0a00_3070 | 0x0a00_31c8))
    }

    pub fn emit_enter_stub(a: &mut Asm) {
        // extern "C" fn(env: *mut JitEnv, first_block: *const u8) -> u32
        a.stp64_pre(FP, LR, SP, -96);
        a.stp64_off(19, 20, SP, 16);
        a.stp64_off(21, 22, SP, 32);
        a.stp64_off(23, 24, SP, 48);
        a.stp64_off(25, 26, SP, 64);
        a.stp64_off(27, 28, SP, 80);

        a.mov64(R_ENV, R0);
        a.ldr64_imm(R_CPU, R_ENV, ENV_CPU_OFF);
        a.ldr64_imm(R_RAM, R_ENV, ENV_RAM_OFF);
        a.ldr64_imm(R_FAST_TABLE, R_ENV, ENV_FAST_TABLE_OFF);
        a.ldr32_imm(R_STEPS_LEFT, R_ENV, ENV_STEPS_LEFT_OFF);
        a.mov32(R_EXECUTED, WZR);
        a.ldr64_imm(R_CODE_PAGES, R_ENV, ENV_CODE_PAGES_OFF);
        a.ldr64_imm(R_DISPATCH, R_ENV, ENV_DISPATCH_STUB_OFF);
        a.br(R1);
    }

    pub fn emit_dispatch_stub(a: &mut Asm) {
        let mut exit = Label::new();
        a.cmp32_imm12(R_STEPS_LEFT, 0);
        a.b_cond(LE, &mut exit);

        a.ldr64_imm(R9, R_ENV, ENV_CODE_EPOCH_OFF);
        a.ldr64_imm(R10, R_ENV, ENV_EXPECTED_EPOCH_OFF);
        a.ldr64_imm(R9, R9, 0);
        a.cmp64(R9, R10);
        a.b_cond(NE, &mut exit);

        // slot = (next_pc >> 2) & (CACHE_SIZE - 1) -> 16 bits
        a.ubfx32(R9, R_NEXT_PC, 2, 16);
        a.add64_lsl(R9, R_FAST_TABLE, R9, 4);
        a.ldr32_imm(R10, R9, 0);
        a.cmp32(R10, R_NEXT_PC);
        a.b_cond(NE, &mut exit);
        a.ldrb_imm(R10, R9, 4);
        a.cbz32(R10, &mut exit);
        a.cmp32(R_STEPS_LEFT, R10);
        a.b_cond(LT, &mut exit);
        a.ldr64_imm(R9, R9, 8);
        a.br(R9);

        a.bind(&mut exit);
        a.str32_imm(R_NEXT_PC, R_CPU, PC_OFF);
        a.ldr64_imm(R9, R_CPU, INSN_OFF);
        a.add64(R9, R9, R_EXECUTED);
        a.str64_imm(R9, R_CPU, INSN_OFF);
        a.mov32(R0, R_EXECUTED);

        a.ldp64_off(27, 28, SP, 80);
        a.ldp64_off(25, 26, SP, 64);
        a.ldp64_off(23, 24, SP, 48);
        a.ldp64_off(21, 22, SP, 32);
        a.ldp64_off(19, 20, SP, 16);
        a.ldp64_post(FP, LR, SP, 96);
        a.ret();
    }

    fn emit_call_helper(a: &mut Asm, addr: u64) {
        a.mov_imm64(R16, addr);
        a.blr(R16);
    }

    fn emit_exec_fallback(
        a: &mut Asm,
        pc: u32,
        word: u32,
        h: &Helpers,
        cache: &mut GprCache,
        prefix_default: &mut bool,
    ) {
        cache.flush(a);
        a.mov64(R0, R_ENV);
        a.mov_imm32(R1, pc);
        a.mov_imm32(R2, word);
        emit_call_helper(a, h.exec);
        cache.invalidate();
        *prefix_default = false;
    }

    fn emit_calc_addr(a: &mut Asm, rs: u8, off: i16, dst_vaddr: u8, dst_ram_off: u8, cache: &mut GprCache) {
        if rs == 0 {
            a.mov_imm32(dst_vaddr, off as i32 as u32);
        } else {
            let rs_w = cache.read(a, rs);
            if off != 0 {
                a.add32_imm(dst_vaddr, rs_w, off as i32, R15);
            } else {
                a.mov32(dst_vaddr, rs_w);
            }
        }
        a.and32_psp_mask(dst_ram_off, dst_vaddr);
        a.mov_imm32(R15, RAM_BASE);
        a.sub32(dst_ram_off, dst_ram_off, R15);
    }

    fn emit_load_mem(a: &mut Asm, rs: u8, off: i16, size: u8, signed: bool, helper: u64, cache: &mut GprCache) {
        // Returns value in W0; preserves R_CPU..R_DISPATCH.
        emit_calc_addr(a, rs, off, R1, R9, cache);
        a.cmp32_imm(R9, (RAM_SIZE - size as usize) as i32, R15);
        let mut slow = Label::new();
        let mut done = Label::new();
        a.b_cond(HS, &mut slow);
        match (size, signed) {
            (1, false) => a.ldrb_reg(R0, R_RAM, R9),
            (1, true) => a.ldrsb32_reg(R0, R_RAM, R9),
            (2, false) => a.ldrh_reg(R0, R_RAM, R9),
            (2, true) => a.ldrsh32_reg(R0, R_RAM, R9),
            _ => a.ldr32_reg(R0, R_RAM, R9),
        }
        a.b(&mut done);
        a.bind(&mut slow);
        a.mov64(R0, R_ENV);
        // W1 already holds vaddr.
        cache.call_memory_helper(a, helper);
        a.bind(&mut done);
    }

    fn emit_store_mem_guard(
        a: &mut Asm,
        ram_off: u8,
        size: u8,
        slow: &mut Label,
    ) {
        a.cmp32_imm(ram_off, (RAM_SIZE - size as usize) as i32, R15);
        a.b_cond(HS, slow);
        if size > 1 {
            a.and32_page_off(R11, ram_off);
            a.cmp32_imm12(R11, 4096 - u16::from(size));
            a.b_cond(HI, slow);
        }
        a.lsr32_imm(R11, ram_off, 12);
        a.ldrb_reg(R12, R_CODE_PAGES, R11);
        a.cbnz32(R12, slow);

        let mut do_write = Label::new();
        a.ldrb_imm(R12, R_ENV, ENV_TRACK_OFF);
        a.cbz32(R12, &mut do_write);

        a.ldr64_imm(R12, R_ENV, ENV_WRITE_GEN_OFF);
        a.ldr64_imm(R13, R12, 0);
        a.add64_imm12(R13, R13, 1);
        // Clamp wrapping 0 -> 1.
        a.cmp64(R13, XZR);
        a.csinc64(R13, R13, XZR, NE);
        a.str64_imm(R13, R12, 0);
        a.ldr64_imm(R12, R_ENV, ENV_PAGE_GEN_OFF);
        a.str64_reg_lsl3(R13, R12, R11);
        a.bind(&mut do_write);
    }

    fn emit_store_mem(a: &mut Asm, rs: u8, off: i16, val_reg: u8, size: u8, helper: u64, cache: &mut GprCache) {
        debug_assert_eq!(val_reg, R10);
        emit_calc_addr(a, rs, off, R1, R9, cache);
        let mut slow = Label::new();
        let mut done = Label::new();
        emit_store_mem_guard(a, R9, size, &mut slow);
        match size {
            1 => a.strb_reg(val_reg, R_RAM, R9),
            2 => a.strh_reg(val_reg, R_RAM, R9),
            _ => a.str32_reg(val_reg, R_RAM, R9),
        }
        a.b(&mut done);
        a.bind(&mut slow);
        a.mov64(R0, R_ENV);
        // W1 already holds vaddr.
        a.mov32(R2, val_reg);
        cache.call_memory_helper(a, helper);
        a.bind(&mut done);
    }

    // ---- ARM NEON VFPU acceleration ----

    fn load_vfpu_vec_neon(a: &mut Asm, vt: u8, reg: u8, n: usize) {
        let idxs = crate::vfpu::indices(reg, n);
        let contiguous = n == 4
            && idxs[0] % 4 == 0
            && idxs[1] == idxs[0] + 1
            && idxs[2] == idxs[0] + 2
            && idxs[3] == idxs[0] + 3;
        if contiguous {
            a.ldrq_imm(vt, R_CPU, vfpu_off(idxs[0]));
            return;
        }
        if n < 4 {
            a.movi_4s_zero(vt);
        }
        for (lane, &idx) in idxs.iter().enumerate().take(n) {
            a.add64_imm12(R15, R_CPU, vfpu_off(idx) as u16);
            a.ld1_s_lane(vt, lane as u8, R15);
        }
    }

    fn store_vfpu_vec_neon(a: &mut Asm, vs: u8, reg: u8, n: usize) {
        let idxs = crate::vfpu::indices(reg, n);
        let contiguous = n == 4
            && idxs[0] % 4 == 0
            && idxs[1] == idxs[0] + 1
            && idxs[2] == idxs[0] + 2
            && idxs[3] == idxs[0] + 3;
        if contiguous {
            a.strq_imm(vs, R_CPU, vfpu_off(idxs[0]));
            return;
        }
        for (lane, &idx) in idxs.iter().enumerate().take(n) {
            a.add64_imm12(R15, R_CPU, vfpu_off(idx) as u16);
            a.st1_s_lane(vs, lane as u8, R15);
        }
    }

    fn matrix_index(reg: u8, n: usize, col: usize, row: usize) -> usize {
        let base = usize::from((reg >> 2) & 7) * 16;
        let start = if n == 3 {
            usize::from((reg >> 6) & 1)
        } else {
            usize::from((reg >> 5) & 2)
        };
        let x = (usize::from(reg & 3) + col) & 3;
        let y = (start + row) & 3;
        base + if reg & 32 == 0 { x * 4 + y } else { y * 4 + x }
    }

    fn load_vfpu_mat_col_neon(a: &mut Asm, vt: u8, reg: u8, n: usize, col: usize) {
        let base_idx = matrix_index(reg, n, col, 0);
        let contiguous = n == 4
            && base_idx % 4 == 0
            && matrix_index(reg, 4, col, 1) == base_idx + 1
            && matrix_index(reg, 4, col, 2) == base_idx + 2
            && matrix_index(reg, 4, col, 3) == base_idx + 3;
        if contiguous {
            a.ldrq_imm(vt, R_CPU, vfpu_off(base_idx));
            return;
        }
        a.movi_4s_zero(vt);
        for row in 0..n {
            a.add64_imm12(R15, R_CPU, vfpu_off(matrix_index(reg, n, col, row)) as u16);
            a.ld1_s_lane(vt, row as u8, R15);
        }
    }

    fn store_vfpu_mat_col_neon(a: &mut Asm, vs: u8, reg: u8, n: usize, col: usize) {
        let base_idx = matrix_index(reg, n, col, 0);
        let contiguous = n == 4
            && base_idx % 4 == 0
            && matrix_index(reg, 4, col, 1) == base_idx + 1
            && matrix_index(reg, 4, col, 2) == base_idx + 2
            && matrix_index(reg, 4, col, 3) == base_idx + 3;
        if contiguous {
            a.strq_imm(vs, R_CPU, vfpu_off(base_idx));
            return;
        }
        for row in 0..n {
            a.add64_imm12(R15, R_CPU, vfpu_off(matrix_index(reg, n, col, row)) as u16);
            a.st1_s_lane(vs, row as u8, R15);
        }
    }

    fn emit_prefix_guard(a: &mut Asm, slow: &mut Label) {
        a.ldr32_imm(R9, R_CPU, VFPU_PREFIX_OFF);
        a.ldr32_imm(R10, R_CPU, VFPU_PREFIX_OFF + 4);
        a.ldr32_imm(R11, R_CPU, VFPU_PREFIX_OFF + 8);
        a.mov_imm32(R12, 0xE4);
        a.eor32(R9, R9, R12);
        a.eor32(R10, R10, R12);
        a.orr32(R9, R9, R10);
        a.orr32(R9, R9, R11);
        a.cbnz32(R9, slow);
    }

    fn emit_vfpu_op(
        a: &mut Asm,
        pc: u32,
        word: u32,
        h: &Helpers,
        cache: &mut GprCache,
        prefix_default: &mut bool,
    ) {
        let op = word >> 26;
        let group = (word >> 23) & 7;
        if op == 0x37 && group < 6 {
            let idx = (group / 2) as i32;
            a.mov_imm32(R9, word & 0xFFFFF);
            a.str32_imm(R9, R_CPU, VFPU_PREFIX_OFF + idx * 4);
            *prefix_default = false;
            return;
        }
        let n = ((((word >> 15) & 1) << 1) | ((word >> 7) & 1)) as usize + 1;
        let vd = (word & 127) as u8;
        let vs = ((word >> 8) & 127) as u8;
        let vt = ((word >> 16) & 127) as u8;

        let can_inline = match op {
            0x18 => matches!(group, 0 | 1 | 7),
            0x19 => matches!(group, 0 | 1 | 2 | 4),
            0x1B => matches!(group, 2 | 3),
            0x34 => {
                let category = (word >> 21) & 31;
                let sub = (word >> 16) & 31;
                category == 0 && matches!(sub, 0 | 1 | 2 | 4 | 5 | 6 | 7 | 22)
            }
            0x3C => {
                let category = (word >> 21) & 31;
                match category {
                    0..=3 => n >= 2,
                    4..=15 => {
                        let side = ((word >> 23) & 3) as usize + 1;
                        side >= 2 && n <= side
                    }
                    28 => matches!((word >> 16) & 15, 0 | 3 | 6 | 7),
                    _ => false,
                }
            }
            _ => false,
        };

        if !can_inline {
            cache.flush(a);
            a.mov64(R0, R_ENV);
            a.mov_imm32(R1, pc);
            a.mov_imm32(R2, word);
            emit_call_helper(a, h.vfpu);
            cache.invalidate();
            // vfpu::execute always resets cpu.vfpu_prefix to [0xe4, 0xe4, 0].
            *prefix_default = true;
            return;
        }

        let guarded = !*prefix_default;
        let mut slow = Label::new();
        let mut done = Label::new();
        if guarded {
            cache.flush(a);
            emit_prefix_guard(a, &mut slow);
        }

        match op {
            0x18 => {
                load_vfpu_vec_neon(a, 0, vs, n);
                load_vfpu_vec_neon(a, 1, vt, n);
                match group {
                    0 => a.fadd_4s(2, 0, 1),
                    1 => a.fsub_4s(2, 0, 1),
                    _ => a.fdiv_4s(2, 0, 1),
                }
                store_vfpu_vec_neon(a, 2, vd, n);
            }
            0x19 => match group {
                0 => {
                    load_vfpu_vec_neon(a, 0, vs, n);
                    load_vfpu_vec_neon(a, 1, vt, n);
                    a.fmul_4s(2, 0, 1);
                    store_vfpu_vec_neon(a, 2, vd, n);
                }
                2 => {
                    // vscl: multiply vector vs by scalar vt[0]
                    load_vfpu_vec_neon(a, 0, vs, n);
                    a.add64_imm12(R15, R_CPU, vfpu_off(crate::vfpu::scalar_index(vt)) as u16);
                    a.ld1_s_lane(1, 0, R15);
                    a.fmul_4s_lane(2, 0, 1, 0);
                    store_vfpu_vec_neon(a, 2, vd, n);
                }
                1 | 4 => {
                    // vdot / vhdp using NEON multiply + pairwise horizontal sum
                    load_vfpu_vec_neon(a, 0, vs, n);
                    load_vfpu_vec_neon(a, 1, vt, n);
                    if group == 4 {
                        a.mov_imm32(R9, 1.0f32.to_bits());
                        a.ins_s_gpr(0, (n - 1) as u8, R9);
                    }
                    a.fmul_4s(2, 0, 1);
                    a.faddp_4s(2, 2, 2);
                    a.faddp_4s(2, 2, 2);
                    store_vfpu_vec_neon(a, 2, vd, 1);
                }
                _ => unreachable!(),
            },
            0x1B => {
                load_vfpu_vec_neon(a, 0, vs, n);
                load_vfpu_vec_neon(a, 1, vt, n);
                if group == 2 {
                    a.fminnm_4s(2, 0, 1);
                } else {
                    a.fmaxnm_4s(2, 0, 1);
                }
                store_vfpu_vec_neon(a, 2, vd, n);
            }
            0x34 => {
                let sub = (word >> 16) & 31;
                match sub {
                    0 => {
                        load_vfpu_vec_neon(a, 0, vs, n);
                        store_vfpu_vec_neon(a, 0, vd, n);
                    }
                    1 => {
                        load_vfpu_vec_neon(a, 0, vs, n);
                        a.fabs_4s(0, 0);
                        store_vfpu_vec_neon(a, 0, vd, n);
                    }
                    2 => {
                        load_vfpu_vec_neon(a, 0, vs, n);
                        a.fneg_4s(0, 0);
                        store_vfpu_vec_neon(a, 0, vd, n);
                    }
                    4 => {
                        load_vfpu_vec_neon(a, 0, vs, n);
                        a.movi_4s_zero(1);
                        a.fmov_4s_one(2);
                        a.fmaxnm_4s(0, 0, 1);
                        a.fminnm_4s(0, 0, 2);
                        store_vfpu_vec_neon(a, 0, vd, n);
                    }
                    5 => {
                        load_vfpu_vec_neon(a, 0, vs, n);
                        a.fmov_4s_one(2);
                        a.fneg_4s(1, 2);
                        a.fmaxnm_4s(0, 0, 1);
                        a.fminnm_4s(0, 0, 2);
                        store_vfpu_vec_neon(a, 0, vd, n);
                    }
                    6 => {
                        a.movi_4s_zero(0);
                        store_vfpu_vec_neon(a, 0, vd, n);
                    }
                    7 => {
                        a.fmov_4s_one(0);
                        store_vfpu_vec_neon(a, 0, vd, n);
                    }
                    22 => {
                        load_vfpu_vec_neon(a, 0, vs, n);
                        a.fsqrt_4s(0, 0);
                        store_vfpu_vec_neon(a, 0, vd, n);
                    }
                    _ => unreachable!(),
                }
            }
            0x3C => {
                let category = (word >> 21) & 31;
                match category {
                    0..=3 => {
                        // vmmul: result[c][r] = sum_k a[r][k] * b[c][k]
                        // Buffer all result columns in v16..v19 for alias safety (vd may equal vs/vt).
                        for r in 0..n {
                            load_vfpu_mat_col_neon(a, r as u8, vs, n, r);
                        }
                        if n == 4 {
                            // Parallel 4-way dot product tree: 4 fmul + 3 faddp per column, zero ins.
                            for c in 0..4 {
                                load_vfpu_mat_col_neon(a, 4, vt, 4, c);
                                a.fmul_4s(5, 0, 4);
                                a.fmul_4s(6, 1, 4);
                                a.fmul_4s(7, 2, 4);
                                a.fmul_4s(20, 3, 4);
                                a.faddp_4s(5, 5, 6);
                                a.faddp_4s(7, 7, 20);
                                a.faddp_4s(16 + c as u8, 5, 7);
                            }
                        } else {
                            for c in 0..n {
                                load_vfpu_mat_col_neon(a, 4, vt, n, c);
                                for r in 0..n {
                                    a.fmul_4s(5, r as u8, 4);
                                    a.faddp_4s(5, 5, 5);
                                    a.faddp_4s(5, 5, 5);
                                    a.ins_s_elem(16 + c as u8, r as u8, 5, 0);
                                }
                            }
                        }
                        for c in 0..n {
                            store_vfpu_mat_col_neon(a, 16 + c as u8, vd, n, c);
                        }
                    }
                    4..=15 => {
                        // vtfm: result[r] = sum_c a[r][c] * v[c]
                        let side = ((word >> 23) & 3) as usize + 1;
                        for r in 0..side {
                            load_vfpu_mat_col_neon(a, r as u8, vs, side, r);
                        }
                        load_vfpu_vec_neon(a, 4, vt, n);
                        if n < side {
                            a.mov_imm32(R9, 1.0f32.to_bits());
                            a.ins_s_gpr(4, (side - 1) as u8, R9);
                        }
                        if side == 4 {
                            // 7-instruction 4x4 matrix-vector multiply with zero ins.
                            a.fmul_4s(5, 0, 4);
                            a.fmul_4s(6, 1, 4);
                            a.fmul_4s(7, 2, 4);
                            a.fmul_4s(20, 3, 4);
                            a.faddp_4s(5, 5, 6);
                            a.faddp_4s(7, 7, 20);
                            a.faddp_4s(16, 5, 7);
                        } else {
                            for r in 0..side {
                                a.fmul_4s(5, r as u8, 4);
                                a.faddp_4s(5, 5, 5);
                                a.faddp_4s(5, 5, 5);
                                a.ins_s_elem(16, r as u8, 5, 0);
                            }
                        }
                        store_vfpu_vec_neon(a, 16, vd, side);
                    }
                    28 => {
                        let sub = (word >> 16) & 15;
                        match sub {
                            0 => {
                                for c in 0..n {
                                    load_vfpu_mat_col_neon(a, 16 + c as u8, vs, n, c);
                                }
                                for c in 0..n {
                                    store_vfpu_mat_col_neon(a, 16 + c as u8, vd, n, c);
                                }
                            }
                            3 => {
                                a.mov_imm32(R9, 1.0f32.to_bits());
                                for c in 0..n {
                                    a.movi_4s_zero(5);
                                    a.ins_s_gpr(5, c as u8, R9);
                                    store_vfpu_mat_col_neon(a, 5, vd, n, c);
                                }
                            }
                            6 => {
                                a.movi_4s_zero(5);
                                for c in 0..n {
                                    store_vfpu_mat_col_neon(a, 5, vd, n, c);
                                }
                            }
                            7 => {
                                a.fmov_4s_one(5);
                                for c in 0..n {
                                    store_vfpu_mat_col_neon(a, 5, vd, n, c);
                                }
                            }
                            _ => unreachable!(),
                        }
                    }
                    _ => unreachable!(),
                }
            }
            _ => unreachable!(),
        }

        if guarded {
            a.b(&mut done);
            a.bind(&mut slow);
            a.mov64(R0, R_ENV);
            a.mov_imm32(R1, pc);
            a.mov_imm32(R2, word);
            emit_call_helper(a, h.vfpu);
            a.bind(&mut done);
            cache.invalidate();
            // Both fast path (default prefix) and slow path (reset by vfpu::execute) leave default.
            *prefix_default = true;
        }
    }

    pub fn emit_simple(
        a: &mut Asm,
        pc: u32,
        word: u32,
        insn: Insn,
        h: &Helpers,
        cache: &mut GprCache,
        prefix_default: &mut bool,
    ) {
        match insn {
            Insn::Nop => {}
            Insn::Addiu { rt, rs, imm } => {
                if rt != 0 {
                    if rs == 0 {
                        a.mov_imm32(R9, imm as i32 as u32);
                    } else {
                        let rs_w = cache.read(a, rs);
                        a.add32_imm(R9, rs_w, imm as i32, R15);
                    }
                    cache.write(a, rt, R9);
                }
            }
            Insn::Addu { rd, rs, rt } => {
                if rd != 0 {
                    let (r1, r2) = cache.read_pair(a, rs, rt);
                    if rt == 0 {
                        cache.write(a, rd, r1);
                    } else {
                        a.add32(R9, r1, r2);
                        cache.write(a, rd, R9);
                    }
                }
            }
            Insn::Subu { rd, rs, rt } => {
                if rd != 0 {
                    let (r1, r2) = cache.read_pair(a, rs, rt);
                    if rt == 0 {
                        cache.write(a, rd, r1);
                    } else {
                        a.sub32(R9, r1, r2);
                        cache.write(a, rd, R9);
                    }
                }
            }
            Insn::And { rd, rs, rt } => {
                if rd != 0 {
                    let (r1, r2) = cache.read_pair(a, rs, rt);
                    a.and32(R9, r1, r2);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Or { rd, rs, rt } => {
                if rd != 0 {
                    let (r1, r2) = cache.read_pair(a, rs, rt);
                    a.orr32(R9, r1, r2);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Xor { rd, rs, rt } => {
                if rd != 0 {
                    let (r1, r2) = cache.read_pair(a, rs, rt);
                    a.eor32(R9, r1, r2);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Nor { rd, rs, rt } => {
                if rd != 0 {
                    let (r1, r2) = cache.read_pair(a, rs, rt);
                    a.orr32(R9, r1, r2);
                    a.mvn32(R9, R9);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Andi { rt, rs, imm } => {
                if rt != 0 {
                    let r1 = cache.read(a, rs);
                    a.mov_imm32(R10, u32::from(imm));
                    a.and32(R9, r1, R10);
                    cache.write(a, rt, R9);
                }
            }
            Insn::Ori { rt, rs, imm } => {
                if rt != 0 {
                    if rs == 0 {
                        a.mov_imm32(R9, u32::from(imm));
                    } else {
                        let r1 = cache.read(a, rs);
                        a.mov_imm32(R10, u32::from(imm));
                        a.orr32(R9, r1, R10);
                    }
                    cache.write(a, rt, R9);
                }
            }
            Insn::Xori { rt, rs, imm } => {
                if rt != 0 {
                    let r1 = cache.read(a, rs);
                    a.mov_imm32(R10, u32::from(imm));
                    a.eor32(R9, r1, R10);
                    cache.write(a, rt, R9);
                }
            }
            Insn::Lui { rt, imm } => {
                if rt != 0 {
                    a.mov_imm32(R9, u32::from(imm) << 16);
                    cache.write(a, rt, R9);
                }
            }
            Insn::Slt { rd, rs, rt } => {
                if rd != 0 {
                    let (r1, r2) = cache.read_pair(a, rs, rt);
                    a.cmp32(r1, r2);
                    a.cset32(R9, LT);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Sltu { rd, rs, rt } => {
                if rd != 0 {
                    let (r1, r2) = cache.read_pair(a, rs, rt);
                    a.cmp32(r1, r2);
                    a.cset32(R9, LO);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Slti { rt, rs, imm } => {
                if rt != 0 {
                    let r1 = cache.read(a, rs);
                    a.cmp32_imm(r1, imm as i32, R15);
                    a.cset32(R9, LT);
                    cache.write(a, rt, R9);
                }
            }
            Insn::Sltiu { rt, rs, imm } => {
                if rt != 0 {
                    let r1 = cache.read(a, rs);
                    a.cmp32_imm(r1, imm as i32, R15);
                    a.cset32(R9, LO);
                    cache.write(a, rt, R9);
                }
            }
            Insn::Sll { rd, rt, sa } => {
                if rd != 0 {
                    let r1 = cache.read(a, rt);
                    a.lsl32_imm(R9, r1, sa);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Srl { rd, rt, sa } => {
                if rd != 0 {
                    let r1 = cache.read(a, rt);
                    a.lsr32_imm(R9, r1, sa);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Sra { rd, rt, sa } => {
                if rd != 0 {
                    let r1 = cache.read(a, rt);
                    a.asr32_imm(R9, r1, sa);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Rotr { rd, rt, sa } => {
                if rd != 0 {
                    let r1 = cache.read(a, rt);
                    a.ror32_imm(R9, r1, sa);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Sllv { rd, rt, rs } => {
                if rd != 0 {
                    let (r1, r2) = cache.read_pair(a, rt, rs);
                    a.lslv32(R9, r1, r2);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Srlv { rd, rt, rs } => {
                if rd != 0 {
                    let (r1, r2) = cache.read_pair(a, rt, rs);
                    a.lsrv32(R9, r1, r2);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Srav { rd, rt, rs } => {
                if rd != 0 {
                    let (r1, r2) = cache.read_pair(a, rt, rs);
                    a.asrv32(R9, r1, r2);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Movz { rd, rs, rt } => {
                if rd != 0 {
                    let (r_cond, r_src) = cache.read_pair(a, rt, rs);
                    cache.flush(a);
                    let mut skip = Label::new();
                    a.cbnz32(r_cond, &mut skip);
                    a.str32_imm(r_src, R_CPU, gpr_off(rd));
                    a.bind(&mut skip);
                    cache.invalidate();
                }
            }
            Insn::Movn { rd, rs, rt } => {
                if rd != 0 {
                    let (r_cond, r_src) = cache.read_pair(a, rt, rs);
                    cache.flush(a);
                    let mut skip = Label::new();
                    a.cbz32(r_cond, &mut skip);
                    a.str32_imm(r_src, R_CPU, gpr_off(rd));
                    a.bind(&mut skip);
                    cache.invalidate();
                }
            }
            Insn::Min { rd, rs, rt } => {
                if rd != 0 {
                    let (r1, r2) = cache.read_pair(a, rs, rt);
                    a.cmp32(r1, r2);
                    a.csel32(R9, r1, r2, LE);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Max { rd, rs, rt } => {
                if rd != 0 {
                    let (r1, r2) = cache.read_pair(a, rs, rt);
                    a.cmp32(r1, r2);
                    a.csel32(R9, r1, r2, GE);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Seb { rd, rt } => {
                if rd != 0 {
                    let r1 = cache.read(a, rt);
                    a.sxtb32(R9, r1);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Seh { rd, rt } => {
                if rd != 0 {
                    let r1 = cache.read(a, rt);
                    a.sxth32(R9, r1);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Wsbh { rd, rt } => {
                if rd != 0 {
                    let r1 = cache.read(a, rt);
                    a.rev16_32(R9, r1);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Wsbw { rd, rt } => {
                if rd != 0 {
                    let r1 = cache.read(a, rt);
                    a.rev32(R9, r1);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Bitrev { rd, rt } => {
                if rd != 0 {
                    let r1 = cache.read(a, rt);
                    a.rbit32(R9, r1);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Clz { rd, rs } => {
                if rd != 0 {
                    let r1 = cache.read(a, rs);
                    a.clz32(R9, r1);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Clo { rd, rs } => {
                if rd != 0 {
                    let r1 = cache.read(a, rs);
                    a.mvn32(R9, r1);
                    a.clz32(R9, R9);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Ext { rt, rs, pos, size } if size >= 1 && pos + size <= 32 => {
                if rt != 0 {
                    let r1 = cache.read(a, rs);
                    a.ubfx32(R9, r1, pos, size);
                    cache.write(a, rt, R9);
                }
            }
            Insn::Ins { rt, rs, pos, size } if size >= 1 && pos + size <= 32 => {
                if rt != 0 {
                    let (r_dst, r_src) = cache.read_pair(a, rt, rs);
                    if r_dst != R9 {
                        a.mov32(R9, r_dst);
                    }
                    a.bfi32(R9, r_src, pos, size);
                    cache.write(a, rt, R9);
                }
            }
            Insn::Mult { rs, rt } => {
                let (r1, r2) = cache.read_pair(a, rs, rt);
                a.smull(R9, r1, r2);
                a.str32_imm(R9, R_CPU, LO_OFF);
                a.lsr64_imm(R9, R9, 32);
                a.str32_imm(R9, R_CPU, HI_OFF);
            }
            Insn::Multu { rs, rt } => {
                let (r1, r2) = cache.read_pair(a, rs, rt);
                a.umull(R9, r1, r2);
                a.str32_imm(R9, R_CPU, LO_OFF);
                a.lsr64_imm(R9, R9, 32);
                a.str32_imm(R9, R_CPU, HI_OFF);
            }
            Insn::Div { rs, rt } => {
                let (r1, r2) = cache.read_pair(a, rs, rt);
                let mut done = Label::new();
                a.cbz32(r2, &mut done);
                a.sdiv32(R11, r1, r2);
                a.msub32(R12, R11, r2, r1);
                a.str32_imm(R11, R_CPU, LO_OFF);
                a.str32_imm(R12, R_CPU, HI_OFF);
                a.bind(&mut done);
            }
            Insn::Divu { rs, rt } => {
                let (r1, r2) = cache.read_pair(a, rs, rt);
                let mut done = Label::new();
                a.cbz32(r2, &mut done);
                a.udiv32(R11, r1, r2);
                a.msub32(R12, R11, r2, r1);
                a.str32_imm(R11, R_CPU, LO_OFF);
                a.str32_imm(R12, R_CPU, HI_OFF);
                a.bind(&mut done);
            }
            Insn::Madd { rs, rt } | Insn::Msub { rs, rt } => {
                let (r1, r2) = cache.read_pair(a, rs, rt);
                a.ldr32_imm(R11, R_CPU, LO_OFF);
                a.ldr32_imm(R12, R_CPU, HI_OFF);
                a.orr64_lsl(R11, R11, R12, 32);
                if matches!(insn, Insn::Msub { .. }) {
                    a.smsubl(R11, r1, r2, R11);
                } else {
                    a.smaddl(R11, r1, r2, R11);
                }
                a.str32_imm(R11, R_CPU, LO_OFF);
                a.lsr64_imm(R11, R11, 32);
                a.str32_imm(R11, R_CPU, HI_OFF);
            }
            Insn::Maddu { rs, rt } | Insn::Msubu { rs, rt } => {
                let (r1, r2) = cache.read_pair(a, rs, rt);
                a.ldr32_imm(R11, R_CPU, LO_OFF);
                a.ldr32_imm(R12, R_CPU, HI_OFF);
                a.orr64_lsl(R11, R11, R12, 32);
                if matches!(insn, Insn::Msubu { .. }) {
                    a.umsubl(R11, r1, r2, R11);
                } else {
                    a.umaddl(R11, r1, r2, R11);
                }
                a.str32_imm(R11, R_CPU, LO_OFF);
                a.lsr64_imm(R11, R11, 32);
                a.str32_imm(R11, R_CPU, HI_OFF);
            }
            Insn::Mfhi { rd } => {
                if rd != 0 {
                    a.ldr32_imm(R9, R_CPU, HI_OFF);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Mflo { rd } => {
                if rd != 0 {
                    a.ldr32_imm(R9, R_CPU, LO_OFF);
                    cache.write(a, rd, R9);
                }
            }
            Insn::Mthi { rs } => {
                let r1 = cache.read(a, rs);
                a.str32_imm(r1, R_CPU, HI_OFF);
            }
            Insn::Mtlo { rs } => {
                let r1 = cache.read(a, rs);
                a.str32_imm(r1, R_CPU, LO_OFF);
            }
            Insn::Lb { rt, rs, off } => {
                emit_load_mem(a, rs, off, 1, true, h.read_i8, cache);
                if rt != 0 {
                    cache.write(a, rt, R0);
                }
            }
            Insn::Lbu { rt, rs, off } => {
                emit_load_mem(a, rs, off, 1, false, h.read_u8, cache);
                if rt != 0 {
                    cache.write(a, rt, R0);
                }
            }
            Insn::Lh { rt, rs, off } => {
                emit_load_mem(a, rs, off, 2, true, h.read_i16, cache);
                if rt != 0 {
                    cache.write(a, rt, R0);
                }
            }
            Insn::Lhu { rt, rs, off } => {
                emit_load_mem(a, rs, off, 2, false, h.read_u16, cache);
                if rt != 0 {
                    cache.write(a, rt, R0);
                }
            }
            Insn::Lw { rt, rs, off } => {
                emit_load_mem(a, rs, off, 4, false, h.read_u32, cache);
                if rt != 0 {
                    cache.write(a, rt, R0);
                }
            }
            Insn::Sb { rt, rs, off } => {
                let val_w = cache.read(a, rt);
                a.mov32(R10, val_w);
                emit_store_mem(a, rs, off, R10, 1, h.write_u8, cache);
            }
            Insn::Sh { rt, rs, off } => {
                let val_w = cache.read(a, rt);
                a.mov32(R10, val_w);
                emit_store_mem(a, rs, off, R10, 2, h.write_u16, cache);
            }
            Insn::Sw { rt, rs, off } => {
                let val_w = cache.read(a, rt);
                a.mov32(R10, val_w);
                emit_store_mem(a, rs, off, R10, 4, h.write_u32, cache);
            }
            Insn::Lwc1 { ft, rs, off } => {
                emit_load_mem(a, rs, off, 4, false, h.read_u32, cache);
                a.str32_imm(R0, R_CPU, fpr_off(ft));
            }
            Insn::Swc1 { ft, rs, off } => {
                a.ldr32_imm(R10, R_CPU, fpr_off(ft));
                emit_store_mem(a, rs, off, R10, 4, h.write_u32, cache);
            }
            Insn::Mfc1 { rt, fs } => {
                if rt != 0 {
                    a.ldr32_imm(R9, R_CPU, fpr_off(fs));
                    cache.write(a, rt, R9);
                }
            }
            Insn::Mtc1 { rt, fs } => {
                let r1 = cache.read(a, rt);
                a.str32_imm(r1, R_CPU, fpr_off(fs));
            }
            Insn::FpuW {
                funct: 0x20,
                fs,
                fd,
            } => {
                a.ldr32_imm(R9, R_CPU, fpr_off(fs));
                a.scvtf_s_w(0, R9);
                a.strs_imm(0, R_CPU, fpr_off(fd));
            }
            Insn::FpuS {
                funct,
                ft,
                fs,
                fd,
            } => match funct {
                0x00..=0x03 => {
                    a.ldrs_imm(0, R_CPU, fpr_off(fs));
                    a.ldrs_imm(1, R_CPU, fpr_off(ft));
                    match funct {
                        0x00 => a.fadd_s(0, 0, 1),
                        0x01 => a.fsub_s(0, 0, 1),
                        0x02 => a.fmul_s(0, 0, 1),
                        _ => a.fdiv_s(0, 0, 1),
                    }
                    a.strs_imm(0, R_CPU, fpr_off(fd));
                }
                0x04 => {
                    a.ldrs_imm(0, R_CPU, fpr_off(fs));
                    a.fsqrt_s(0, 0);
                    a.strs_imm(0, R_CPU, fpr_off(fd));
                }
                0x05 => {
                    a.ldr32_imm(R9, R_CPU, fpr_off(fs));
                    a.and32_abs_f32(R9, R9);
                    a.str32_imm(R9, R_CPU, fpr_off(fd));
                }
                0x06 => {
                    a.ldr32_imm(R9, R_CPU, fpr_off(fs));
                    a.str32_imm(R9, R_CPU, fpr_off(fd));
                }
                0x07 => {
                    a.ldr32_imm(R9, R_CPU, fpr_off(fs));
                    a.eor32_sign_bit(R9, R9);
                    a.str32_imm(R9, R_CPU, fpr_off(fd));
                }
                0x0C..=0x0F => {
                    a.ldrs_imm(0, R_CPU, fpr_off(fs));
                    a.fcmp_s(0, 0);
                    let mut nan = Label::new();
                    let mut done = Label::new();
                    a.b_cond(VS, &mut nan);
                    match funct {
                        0x0C => a.fcvtns_w_s(R9, 0),
                        0x0D => a.fcvtzs_w_s(R9, 0),
                        0x0E => a.fcvtps_w_s(R9, 0),
                        _ => a.fcvtms_w_s(R9, 0),
                    }
                    a.str32_imm(R9, R_CPU, fpr_off(fd));
                    a.b(&mut done);
                    a.bind(&mut nan);
                    a.mov_imm32(R9, i32::MAX as u32);
                    a.str32_imm(R9, R_CPU, fpr_off(fd));
                    a.bind(&mut done);
                }
                0x30..=0x3F => {
                    a.ldrs_imm(0, R_CPU, fpr_off(fs));
                    a.ldrs_imm(1, R_CPU, fpr_off(ft));
                    a.fcmp_s(0, 1);
                    let mut unordered = Label::new();
                    let mut done = Label::new();
                    a.b_cond(VS, &mut unordered);
                    match funct & 6 {
                        0 => a.mov32(R9, WZR),
                        2 => a.cset32(R9, EQ),
                        4 => a.cset32(R9, MI),
                        _ => {
                            a.cset32(R9, EQ);
                            a.cset32(R10, MI);
                            a.orr32(R9, R9, R10);
                        }
                    }
                    a.strb_imm(R9, R_CPU, FCC_OFF);
                    a.b(&mut done);
                    a.bind(&mut unordered);
                    a.mov_imm32(R9, u32::from(funct & 1));
                    a.strb_imm(R9, R_CPU, FCC_OFF);
                    a.bind(&mut done);
                }
                _ => emit_exec_fallback(a, pc, word, h, cache, prefix_default),
            },
            Insn::VfpuLoad {
                vt,
                rs,
                off,
                quad: false,
            } => {
                let idx = crate::vfpu::scalar_index(vt);
                emit_load_mem(a, rs, off, 4, false, h.read_u32, cache);
                a.str32_imm(R0, R_CPU, vfpu_off(idx));
            }
            Insn::VfpuStore {
                vt,
                rs,
                off,
                quad: false,
            } => {
                let idx = crate::vfpu::scalar_index(vt);
                a.ldr32_imm(R10, R_CPU, vfpu_off(idx));
                emit_store_mem(a, rs, off, R10, 4, h.write_u32, cache);
            }
            Insn::VfpuLoad {
                vt,
                rs,
                off,
                quad: true,
            } => {
                emit_calc_addr(a, rs, off, R1, R9, cache);
                cache.flush(a);
                a.cmp32_imm(R9, (RAM_SIZE - 16) as i32, R15);
                let mut slow = Label::new();
                let mut done = Label::new();
                a.b_cond(HS, &mut slow);
                // Single 128-bit NEON load from guest RAM.
                a.ldrq_reg(0, R_RAM, R9);
                store_vfpu_vec_neon(a, 0, vt, 4);
                a.b(&mut done);
                a.bind(&mut slow);
                emit_exec_fallback(a, pc, word, h, cache, prefix_default);
                a.bind(&mut done);
                cache.invalidate();
            }
            Insn::VfpuStore {
                vt,
                rs,
                off,
                quad: true,
            } => {
                emit_calc_addr(a, rs, off, R1, R9, cache);
                cache.flush(a);
                let mut slow = Label::new();
                let mut done = Label::new();
                emit_store_mem_guard(a, R9, 16, &mut slow);
                // Single 128-bit NEON store to guest RAM.
                load_vfpu_vec_neon(a, 0, vt, 4);
                a.strq_reg(0, R_RAM, R9);
                a.b(&mut done);
                a.bind(&mut slow);
                emit_exec_fallback(a, pc, word, h, cache, prefix_default);
                a.bind(&mut done);
                cache.invalidate();
            }
            Insn::VfpuOp { .. } | Insn::VfpuRaw { .. } => {
                emit_vfpu_op(a, pc, word, h, cache, prefix_default);
            }
            _ => emit_exec_fallback(a, pc, word, h, cache, prefix_default),
        }
    }

    pub fn emit_eval_branch(a: &mut Asm, pc: u32, insn: Insn, cache: &mut GprCache) -> bool {
        // Leaves R_TAKEN (W26) = 0/1 and R_NEXT_PC (W25) = next_pc. Returns true if likely branch.
        let fallthrough = pc.wrapping_add(8);
        let branch_target = |off: i16| pc.wrapping_add(4).wrapping_add(((off as i32) << 2) as u32);
        match insn {
            Insn::J { target } => {
                a.mov_imm32(R_TAKEN, 1);
                a.mov_imm32(R_NEXT_PC, target);
                false
            }
            Insn::Jal { target } => {
                a.mov_imm32(R9, fallthrough);
                cache.write(a, 31, R9);
                a.mov_imm32(R_TAKEN, 1);
                a.mov_imm32(R_NEXT_PC, target);
                false
            }
            Insn::Jr { rs } => {
                a.mov_imm32(R_TAKEN, 1);
                let rs_w = cache.read(a, rs);
                a.mov32(R_NEXT_PC, rs_w);
                false
            }
            Insn::Jalr { rd, rs } => {
                let rs_w = cache.read(a, rs);
                a.mov32(R_NEXT_PC, rs_w);
                if rd != 0 {
                    a.mov_imm32(R9, fallthrough);
                    cache.write(a, rd, R9);
                }
                a.mov_imm32(R_TAKEN, 1);
                false
            }
            Insn::Beq { rs, rt, off } | Insn::Beql { rs, rt, off } => {
                let target = branch_target(off);
                let (r1, r2) = cache.read_pair(a, rs, rt);
                a.cmp32(r1, r2);
                a.cset32(R_TAKEN, EQ);
                a.mov_imm32(R9, target);
                a.mov_imm32(R10, fallthrough);
                a.csel32(R_NEXT_PC, R9, R10, EQ);
                matches!(insn, Insn::Beql { .. })
            }
            Insn::Bne { rs, rt, off } | Insn::Bnel { rs, rt, off } => {
                let target = branch_target(off);
                let (r1, r2) = cache.read_pair(a, rs, rt);
                a.cmp32(r1, r2);
                a.cset32(R_TAKEN, NE);
                a.mov_imm32(R9, target);
                a.mov_imm32(R10, fallthrough);
                a.csel32(R_NEXT_PC, R9, R10, NE);
                matches!(insn, Insn::Bnel { .. })
            }
            Insn::Blez { rs, off: _ }
            | Insn::Bgtz { rs, off: _ }
            | Insn::Bltz { rs, off: _ }
            | Insn::Bgez { rs, off: _ } => {
                let (cond, off) = match insn {
                    Insn::Blez { off, .. } => (LE, off),
                    Insn::Bgtz { off, .. } => (GT, off),
                    Insn::Bltz { off, .. } => (LT, off),
                    Insn::Bgez { off, .. } => (GE, off),
                    _ => unreachable!(),
                };
                let target = branch_target(off);
                let r1 = cache.read(a, rs);
                a.cmp32_imm12(r1, 0);
                a.cset32(R_TAKEN, cond);
                a.mov_imm32(R9, target);
                a.mov_imm32(R10, fallthrough);
                a.csel32(R_NEXT_PC, R9, R10, cond);
                false
            }
            Insn::Bc1f { off } | Insn::Bc1t { off } => {
                let cond = if matches!(insn, Insn::Bc1f { .. }) {
                    EQ
                } else {
                    NE
                };
                let target = branch_target(off);
                a.ldrb_imm(R9, R_CPU, FCC_OFF);
                a.cmp32_imm12(R9, 0);
                a.cset32(R_TAKEN, cond);
                a.mov_imm32(R9, target);
                a.mov_imm32(R10, fallthrough);
                a.csel32(R_NEXT_PC, R9, R10, cond);
                false
            }
            _ => unreachable!(),
        }
    }
}

#[cfg(all(target_arch = "aarch64", any(target_os = "android", target_os = "linux")))]
mod a64_impl {
    use allegrex::decode::{decode, Insn};

    use super::compiler::*;
    use super::enc::*;
    use crate::cpu::{CpuState, RETURN_SENTINEL};
    use crate::interp::{self, exec_simple};
    use crate::memory::{PspMemory, RAM_BASE, RAM_SIZE};

    const SLAB_BYTES: usize = 16 * 1024 * 1024;
    const PROT_READ: i32 = 0x1;
    const PROT_WRITE: i32 = 0x2;
    const PROT_EXEC: i32 = 0x4;
    const MAP_PRIVATE: i32 = 0x2;
    const MAP_ANONYMOUS: i32 = 0x20;
    const MAP_FAILED: *mut u8 = usize::MAX as *mut u8;

    extern "C" {
        fn mmap(
            addr: *mut u8,
            len: usize,
            prot: i32,
            flags: i32,
            fd: i32,
            offset: isize,
        ) -> *mut u8;
        fn munmap(addr: *mut u8, len: usize) -> i32;
        fn mprotect(addr: *mut u8, len: usize, prot: i32) -> i32;
        fn sysconf(name: i32) -> isize;
    }

    #[cfg(target_os = "android")]
    const SC_PAGESIZE: i32 = 0x0027;
    #[cfg(not(target_os = "android"))]
    const SC_PAGESIZE: i32 = 30;

    /// Architecturally safe AArch64 instruction cache invalidation (handles heterogeneous big.LITTLE).
    #[inline]
    unsafe fn flush_icache(start: *const u8, len: usize) {
        if len == 0 {
            return;
        }
        let end = (start as usize).wrapping_add(len);
        let ctr: u64;
        core::arch::asm!("mrs {}, ctr_el0", out(reg) ctr, options(nomem, nostack, preserves_flags));
        let dline = 4usize << ((ctr >> 16) & 0xf);
        let iline = 4usize << (ctr & 0xf);
        let idc = (ctr & (1 << 28)) != 0;
        let dic = (ctr & (1 << 29)) != 0;

        if !idc {
            let mut addr = (start as usize) & !(dline - 1);
            while addr < end {
                core::arch::asm!("dc cvau, {}", in(reg) addr, options(nostack, preserves_flags));
                addr += dline;
            }
        }
        core::arch::asm!("dsb ish", options(nostack, preserves_flags));
        if !dic {
            let mut addr = (start as usize) & !(iline - 1);
            while addr < end {
                core::arch::asm!("ic ivau, {}", in(reg) addr, options(nostack, preserves_flags));
                addr += iline;
            }
            core::arch::asm!("dsb ish", options(nostack, preserves_flags));
        }
        core::arch::asm!("isb", options(nostack, preserves_flags));
    }

    type JitEnterFn = unsafe extern "C" fn(*mut JitEnv, *const u8) -> u32;

    #[derive(Clone, Copy, Default)]
    struct BlockEntry {
        pc: u32,
        code_epoch: u64,
        /// Direct-chain entry (checks `R_STEPS_LEFT >= steps` before entering body).
        chain_ptr: Option<*const u8>,
        /// Normal entry used by `enter_stub`/`fast_table` (skips the budget check).
        ptr: Option<*const u8>,
        steps: u8,
        fallback: bool,
    }

    unsafe impl Send for BlockEntry {}

    struct CodeSlab {
        ptr: *mut u8,
        used: usize,
        cap: usize,
        page_size: usize,
        rwx: bool,
    }

    unsafe impl Send for CodeSlab {}

    impl CodeSlab {
        fn new(cap: usize) -> Option<Self> {
            let raw_page = unsafe { sysconf(SC_PAGESIZE) };
            let page_size = if raw_page > 0 && (raw_page as usize).is_power_of_two() {
                raw_page as usize
            } else {
                4096
            };
            let mut rwx = true;
            let mut ptr = unsafe {
                mmap(
                    std::ptr::null_mut(),
                    cap,
                    PROT_READ | PROT_WRITE | PROT_EXEC,
                    MAP_PRIVATE | MAP_ANONYMOUS,
                    -1,
                    0,
                )
            };
            if ptr == MAP_FAILED || ptr.is_null() {
                rwx = false;
                ptr = unsafe {
                    mmap(
                        std::ptr::null_mut(),
                        cap,
                        PROT_READ | PROT_WRITE,
                        MAP_PRIVATE | MAP_ANONYMOUS,
                        -1,
                        0,
                    )
                };
                if ptr == MAP_FAILED || ptr.is_null() {
                    eprintln!("ARM64 JIT mmap failed for {cap} bytes");
                    return None;
                }
            }
            eprintln!("ARM64 JIT slab ready: cap={cap}, rwx={rwx}, page_size={page_size}");
            Some(Self {
                ptr,
                used: 0,
                cap,
                page_size,
                rwx,
            })
        }

        #[inline]
        fn page_bounds(&self, off: usize, len: usize) -> (usize, usize) {
            let mask = self.page_size - 1;
            let start = off & !mask;
            let end = off
                .saturating_add(len)
                .saturating_add(mask)
                & !mask;
            (start.min(self.cap), end.min(self.cap))
        }

        #[inline]
        unsafe fn set_page_range_prot(&self, start: usize, end: usize, prot: i32) -> bool {
            if end <= start {
                return true;
            }
            let rc = mprotect(self.ptr.add(start), end - start, prot);
            if rc != 0 {
                eprintln!(
                    "ARM64 JIT mprotect failed: start={start:#x}, len={:#x}, prot={prot}",
                    end - start
                );
                return false;
            }
            true
        }

        fn alloc(&mut self, bytes: &[u8]) -> Option<(usize, *const u8)> {
            let aligned = (self.used + 15) & !15;
            if aligned + bytes.len() > self.cap {
                return None;
            }
            let (pstart, pend) = self.page_bounds(aligned, bytes.len());
            unsafe {
                if !self.rwx
                    && !self.set_page_range_prot(pstart, pend, PROT_READ | PROT_WRITE)
                {
                    return None;
                }
                let p = self.ptr.add(aligned);
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
                if !self.rwx
                    && !self.set_page_range_prot(pstart, pend, PROT_READ | PROT_EXEC)
                {
                    return None;
                }
                flush_icache(p, bytes.len());
                self.used = aligned + bytes.len();
                Some((aligned, p as *const u8))
            }
        }

        fn patch_branches(&mut self, patches: &[(usize, *const u8)]) {
            if patches.is_empty() {
                return;
            }
            // Coalesce touched pages into sorted contiguous runs to avoid full-slab
            // TLB shootdowns on W^X Android kernels where `rwx == false`.
            let mut runs: Vec<(usize, usize)> = Vec::new();
            if !self.rwx {
                let mut pages: Vec<usize> = patches
                    .iter()
                    .filter(|&&(site_off, _)| site_off + 4 <= self.used)
                    .map(|&(site_off, _)| site_off & !(self.page_size - 1))
                    .collect();
                if pages.is_empty() {
                    return;
                }
                pages.sort_unstable();
                pages.dedup();
                for page in pages {
                    let page_end = (page + self.page_size).min(self.cap);
                    if let Some(last) = runs.last_mut() {
                        if last.1 == page {
                            last.1 = page_end;
                            continue;
                        }
                    }
                    runs.push((page, page_end));
                }
            }
            unsafe {
                if !self.rwx {
                    for i in 0..runs.len() {
                        let (s, e) = runs[i];
                        if !self.set_page_range_prot(s, e, PROT_READ | PROT_WRITE) {
                            // Restore any earlier runs back to RX before aborting patching.
                            for &(rs, re) in &runs[..i] {
                                let _ = self.set_page_range_prot(rs, re, PROT_READ | PROT_EXEC);
                            }
                            return;
                        }
                    }
                }
                for &(site_off, target_ptr) in patches {
                    if site_off + 4 > self.used {
                        continue;
                    }
                    let site_ptr = self.ptr.add(site_off);
                    let diff = (target_ptr as isize).wrapping_sub(site_ptr as isize);
                    if (diff & 3) != 0 || !(-(1isize << 27)..(1isize << 27)).contains(&diff) {
                        continue;
                    }
                    let insn = 0x1400_0000u32 | (((diff >> 2) as u32) & 0x03FF_FFFF);
                    std::ptr::write_unaligned(site_ptr as *mut u32, insn);
                    if self.rwx {
                        flush_icache(site_ptr, 4);
                    }
                }
                if !self.rwx {
                    for &(s, e) in &runs {
                        let _ = self.set_page_range_prot(s, e, PROT_READ | PROT_EXEC);
                    }
                    for &(site_off, _) in patches {
                        if site_off + 4 <= self.used {
                            flush_icache(self.ptr.add(site_off), 4);
                        }
                    }
                }
            }
        }

        fn reset(&mut self) {
            self.used = 0;
        }
    }

    impl Drop for CodeSlab {
        fn drop(&mut self) {
            if !self.ptr.is_null() && self.ptr != MAP_FAILED {
                unsafe {
                    let _ = munmap(self.ptr, self.cap);
                }
            }
        }
    }

    extern "C" fn jit_exec_helper(env: *mut JitEnv, pc: u32, word: u32) {
        unsafe {
            let e = &mut *env;
            let insn = decode(word, pc);
            exec_simple(&mut *e.cpu, &mut *e.mem, pc, insn);
            (*e.cpu).gpr[0] = 0;
        }
    }

    extern "C" fn jit_vfpu_helper(env: *mut JitEnv, pc: u32, word: u32) {
        unsafe {
            let cpu = &mut *(*env).cpu;
            cpu.pc = pc;
            crate::vfpu::execute(cpu, word);
        }
    }

    extern "C" fn jit_mem_read_u8(env: *mut JitEnv, addr: u32) -> u32 {
        unsafe { u32::from((*(*env).mem).read_u8(addr)) }
    }

    extern "C" fn jit_mem_read_i8(env: *mut JitEnv, addr: u32) -> u32 {
        unsafe { (*(*env).mem).read_u8(addr) as i8 as i32 as u32 }
    }

    extern "C" fn jit_mem_read_u16(env: *mut JitEnv, addr: u32) -> u32 {
        unsafe { u32::from((*(*env).mem).read_u16(addr)) }
    }

    extern "C" fn jit_mem_read_i16(env: *mut JitEnv, addr: u32) -> u32 {
        unsafe { (*(*env).mem).read_u16(addr) as i16 as i32 as u32 }
    }

    extern "C" fn jit_mem_read_u32(env: *mut JitEnv, addr: u32) -> u32 {
        unsafe { (*(*env).mem).read_u32(addr) }
    }

    extern "C" fn jit_mem_write_u8(env: *mut JitEnv, addr: u32, val: u32) {
        unsafe { (*(*env).mem).write_u8(addr, val as u8) }
    }

    extern "C" fn jit_mem_write_u16(env: *mut JitEnv, addr: u32, val: u32) {
        unsafe { (*(*env).mem).write_u16(addr, val as u16) }
    }

    extern "C" fn jit_mem_write_u32(env: *mut JitEnv, addr: u32, val: u32) {
        unsafe { (*(*env).mem).write_u32(addr, val) }
    }

    fn helpers() -> Helpers {
        Helpers {
            exec: jit_exec_helper as *const () as u64,
            vfpu: jit_vfpu_helper as *const () as u64,
            read_u8: jit_mem_read_u8 as *const () as u64,
            read_i8: jit_mem_read_i8 as *const () as u64,
            read_u16: jit_mem_read_u16 as *const () as u64,
            read_i16: jit_mem_read_i16 as *const () as u64,
            read_u32: jit_mem_read_u32 as *const () as u64,
            write_u8: jit_mem_write_u8 as *const () as u64,
            write_u16: jit_mem_write_u16 as *const () as u64,
            write_u32: jit_mem_write_u32 as *const () as u64,
        }
    }

    pub struct JitCache {
        entries: Vec<BlockEntry>,
        fast_table: Vec<FastEntry>,
        pending_links: rustc_hash::FxHashMap<u32, Vec<usize>>,
        last_epoch: u64,
        slab: Option<CodeSlab>,
        enter_stub: Option<JitEnterFn>,
        dispatch_stub: Option<*const u8>,
        disabled: bool,
    }

    unsafe impl Send for JitCache {}

    impl Default for JitCache {
        fn default() -> Self {
            Self {
                entries: vec![BlockEntry::default(); CACHE_SIZE],
                fast_table: vec![FastEntry::default(); CACHE_SIZE],
                pending_links: rustc_hash::FxHashMap::default(),
                last_epoch: 0,
                slab: None,
                enter_stub: None,
                dispatch_stub: None,
                disabled: false,
            }
        }
    }

    impl JitCache {
        fn reset_all(&mut self) {
            self.entries.fill(BlockEntry::default());
            self.fast_table.fill(FastEntry::default());
            self.pending_links.clear();
            self.enter_stub = None;
            self.dispatch_stub = None;
            if let Some(slab) = &mut self.slab {
                slab.reset();
            }
            self.install_stubs();
        }

        fn ensure_slab(&mut self) -> bool {
            if self.disabled {
                return false;
            }
            if self.slab.is_none() {
                self.slab = CodeSlab::new(SLAB_BYTES);
                if self.slab.is_none() {
                    self.disabled = true;
                    return false;
                }
            }
            if self.enter_stub.is_none() || self.dispatch_stub.is_none() {
                self.install_stubs();
            }
            self.enter_stub.is_some() && self.dispatch_stub.is_some()
        }

        fn install_stubs(&mut self) {
            let Some(slab) = &mut self.slab else {
                return;
            };
            let mut enter_asm = Asm::new();
            emit_enter_stub(&mut enter_asm);
            let mut disp_asm = Asm::new();
            emit_dispatch_stub(&mut disp_asm);

            let enter_ptr = slab.alloc(&enter_asm.code).map(|(_, p)| p);
            let disp_ptr = slab.alloc(&disp_asm.code).map(|(_, p)| p);
            self.enter_stub = enter_ptr.map(|p| unsafe { std::mem::transmute(p) });
            self.dispatch_stub = disp_ptr;
            if self.enter_stub.is_none() || self.dispatch_stub.is_none() {
                self.disabled = true;
            }
        }
    }

    fn compile_block(
        cpu: &CpuState,
        mem: &mut PspMemory,
        cache: &mut JitCache,
        entry_pc: u32,
    ) -> BlockEntry {
        let epoch = mem.code_epoch();
        let read_ram_word = |ram: &[u8], addr: u32| -> Option<u32> {
            let paddr = addr & 0x1FFF_FFFF;
            let off = paddr.wrapping_sub(RAM_BASE) as usize;
            if off <= RAM_SIZE - 4 {
                Some(u32::from_le_bytes(ram[off..off + 4].try_into().unwrap()))
            } else {
                None
            }
        };

        let Some(first_word) = read_ram_word(&mem.ram, entry_pc) else {
            return BlockEntry {
                pc: entry_pc,
                code_epoch: epoch,
                chain_ptr: None,
                ptr: None,
                steps: 0,
                fallback: true,
            };
        };
        let first_insn = decode(first_word, entry_pc);
        if entry_pc == crate::mouse_camera::ROTATION_HELPER || is_block_stopper(entry_pc, first_insn)
        {
            return BlockEntry {
                pc: entry_pc,
                code_epoch: epoch,
                chain_ptr: None,
                ptr: None,
                steps: 0,
                fallback: true,
            };
        }

        if !cache.ensure_slab() {
            return BlockEntry {
                pc: entry_pc,
                code_epoch: epoch,
                chain_ptr: None,
                ptr: None,
                steps: 0,
                fallback: true,
            };
        }

        let h = helpers();
        let mut a = Asm::new();
        // Reserve 8 bytes at offset 0 for chain_entry (`cmp w23, #count; b.lt .bail_dispatch`).
        a.emit32(0xD503_201F);
        a.emit32(0xD503_201F);
        let mut gpr_cache = GprCache::new();
        let mut prefix_default = false;
        let mut cur_pc = entry_pc;
        let mut count = 0usize;
        let mut may_modify_code = false;
        // Static exits: (target_pc, is_conditional_taken_vs_fallthrough).
        let mut single_target: Option<u32> = None;
        let mut cond_targets: Option<(u32, u32)> = None;
        let mut ended_by_branch = false;

        let insn_may_modify = |i: Insn| -> bool {
            !matches!(
                i,
                Insn::Nop
                    | Insn::Addu { .. }
                    | Insn::Addiu { .. }
                    | Insn::Subu { .. }
                    | Insn::And { .. }
                    | Insn::Andi { .. }
                    | Insn::Or { .. }
                    | Insn::Ori { .. }
                    | Insn::Xor { .. }
                    | Insn::Xori { .. }
                    | Insn::Nor { .. }
                    | Insn::Slt { .. }
                    | Insn::Sltu { .. }
                    | Insn::Slti { .. }
                    | Insn::Sltiu { .. }
                    | Insn::Sll { .. }
                    | Insn::Srl { .. }
                    | Insn::Sra { .. }
                    | Insn::Sllv { .. }
                    | Insn::Srlv { .. }
                    | Insn::Srav { .. }
                    | Insn::Lui { .. }
                    | Insn::Mult { .. }
                    | Insn::Multu { .. }
                    | Insn::Madd { .. }
                    | Insn::Maddu { .. }
                    | Insn::Msub { .. }
                    | Insn::Msubu { .. }
                    | Insn::Div { .. }
                    | Insn::Divu { .. }
                    | Insn::Mfhi { .. }
                    | Insn::Mflo { .. }
                    | Insn::Mthi { .. }
                    | Insn::Mtlo { .. }
                    | Insn::Movz { .. }
                    | Insn::Movn { .. }
                    | Insn::Min { .. }
                    | Insn::Max { .. }
                    | Insn::Seb { .. }
                    | Insn::Seh { .. }
                    | Insn::Wsbh { .. }
                    | Insn::Wsbw { .. }
                    | Insn::Bitrev { .. }
                    | Insn::Clz { .. }
                    | Insn::Clo { .. }
                    | Insn::Ext { .. }
                    | Insn::Ins { .. }
                    | Insn::Rotr { .. }
                    | Insn::Lb { .. }
                    | Insn::Lbu { .. }
                    | Insn::Lh { .. }
                    | Insn::Lhu { .. }
                    | Insn::Lw { .. }
                    | Insn::Lwc1 { .. }
                    | Insn::VfpuLoad { .. }
                    | Insn::VfpuOp { .. }
                    | Insn::VfpuRaw { .. }
                    | Insn::FpuS { .. }
                    | Insn::J { .. }
                    | Insn::Jal { .. }
                    | Insn::Jr { .. }
                    | Insn::Jalr { .. }
                    | Insn::Beq { .. }
                    | Insn::Beql { .. }
                    | Insn::Bne { .. }
                    | Insn::Bnel { .. }
                    | Insn::Blez { .. }
                    | Insn::Bgtz { .. }
                    | Insn::Bltz { .. }
                    | Insn::Bgez { .. }
                    | Insn::Bc1f { .. }
                    | Insn::Bc1t { .. }
            )
        };

        while count < MAX_BLOCK_INSNS {
            if count > 0 && cpu.lookup_nid(cur_pc).is_some() {
                break;
            }
            let Some(word) = read_ram_word(&mem.ram, cur_pc) else {
                break;
            };
            let insn = decode(word, cur_pc);
            if is_block_stopper(cur_pc, insn) {
                break;
            }
            let off = ((cur_pc & 0x1FFF_FFFF) - RAM_BASE) as usize;
            mem.mark_code_page(off);

            if insn.has_delay_slot() {
                let delay_pc = cur_pc.wrapping_add(4);
                let Some(delay_word) = read_ram_word(&mem.ram, delay_pc) else {
                    break;
                };
                let delay_insn = decode(delay_word, delay_pc);
                if delay_insn.has_delay_slot() || is_block_stopper(delay_pc, delay_insn) {
                    if count == 0 {
                        return BlockEntry {
                            pc: entry_pc,
                            code_epoch: epoch,
                            chain_ptr: None,
                            ptr: None,
                            steps: 0,
                            fallback: true,
                        };
                    }
                    break;
                }
                let d_off = ((delay_pc & 0x1FFF_FFFF) - RAM_BASE) as usize;
                mem.mark_code_page(d_off);
                if insn_may_modify(delay_insn) {
                    may_modify_code = true;
                }

                let branch_target =
                    |boff: i16| cur_pc.wrapping_add(4).wrapping_add(((boff as i32) << 2) as u32);
                let fallthrough = cur_pc.wrapping_add(8);
                match insn {
                    Insn::J { target } | Insn::Jal { target } => single_target = Some(target),
                    Insn::Beq { off: boff, .. }
                    | Insn::Beql { off: boff, .. }
                    | Insn::Bne { off: boff, .. }
                    | Insn::Bnel { off: boff, .. }
                    | Insn::Blez { off: boff, .. }
                    | Insn::Bgtz { off: boff, .. }
                    | Insn::Bltz { off: boff, .. }
                    | Insn::Bgez { off: boff, .. }
                    | Insn::Bc1f { off: boff }
                    | Insn::Bc1t { off: boff } => {
                        cond_targets = Some((branch_target(boff), fallthrough));
                    }
                    _ => {}
                }

                let is_likely = emit_eval_branch(&mut a, cur_pc, insn, &mut gpr_cache);
                if is_likely {
                    gpr_cache.flush_and_invalidate(&mut a);
                    prefix_default = false;
                    let mut skip_delay = Label::new();
                    a.cbz32(R_TAKEN, &mut skip_delay);
                    emit_simple(
                        &mut a,
                        delay_pc,
                        delay_word,
                        delay_insn,
                        &h,
                        &mut gpr_cache,
                        &mut prefix_default,
                    );
                    gpr_cache.flush_and_invalidate(&mut a);
                    a.bind(&mut skip_delay);
                } else {
                    emit_simple(
                        &mut a,
                        delay_pc,
                        delay_word,
                        delay_insn,
                        &h,
                        &mut gpr_cache,
                        &mut prefix_default,
                    );
                    gpr_cache.flush_and_invalidate(&mut a);
                }
                count += 1;
                ended_by_branch = true;
                break;
            } else {
                if insn_may_modify(insn) {
                    may_modify_code = true;
                }
                emit_simple(
                    &mut a,
                    cur_pc,
                    word,
                    insn,
                    &h,
                    &mut gpr_cache,
                    &mut prefix_default,
                );
                count += 1;
                cur_pc = cur_pc.wrapping_add(4);
            }
        }

        if count == 0 {
            return BlockEntry {
                pc: entry_pc,
                code_epoch: epoch,
                chain_ptr: None,
                ptr: None,
                steps: 0,
                fallback: true,
            };
        }

        gpr_cache.flush_and_invalidate(&mut a);
        if !ended_by_branch {
            a.mov_imm32(R_NEXT_PC, cur_pc);
            single_target = Some(cur_pc);
        }
        a.sub32_imm12(R_STEPS_LEFT, R_STEPS_LEFT, count as u16);
        a.add32_imm12(R_EXECUTED, R_EXECUTED, count as u16);

        let mut bail = Label::new();
        let mut exit_sites: Vec<(u32, usize)> = Vec::new();
        if single_target.is_some() || cond_targets.is_some() {
            if may_modify_code {
                a.ldr64_imm(R9, R_ENV, ENV_CODE_EPOCH_OFF);
                a.ldr64_imm(R10, R_ENV, ENV_EXPECTED_EPOCH_OFF);
                a.ldr64_imm(R9, R9, 0);
                a.cmp64(R9, R10);
                a.b_cond(NE, &mut bail);
            }
            if let Some(target_pc) = single_target {
                let patch_local = a.code.len();
                a.b(&mut bail);
                exit_sites.push((target_pc, patch_local));
            } else if let Some((taken_pc, fall_pc)) = cond_targets {
                let mut not_taken = Label::new();
                a.cbz32(R_TAKEN, &mut not_taken);
                let taken_local = a.code.len();
                a.b(&mut bail);
                exit_sites.push((taken_pc, taken_local));
                a.bind(&mut not_taken);
                let fall_local = a.code.len();
                a.b(&mut bail);
                exit_sites.push((fall_pc, fall_local));
            }
        }
        let bail_off = a.code.len();
        a.bind(&mut bail);
        a.br(R_DISPATCH);

        // Fill the 8-byte chain_entry header (`cmp w23, #count; b.lt .bail_dispatch`).
        let mut hdr = Asm::new();
        hdr.cmp32_imm12(R_STEPS_LEFT, count as u16);
        let blt_diff = (bail_off as isize) - 4;
        if (blt_diff & 3) != 0 || !(-0x10_0000..0x10_0000).contains(&blt_diff) {
            return BlockEntry {
                pc: entry_pc,
                code_epoch: epoch,
                chain_ptr: None,
                ptr: None,
                steps: 0,
                fallback: true,
            };
        }
        let blt_insn = 0x5400_0000u32
            | (((((blt_diff >> 2) as u32) & 0x7_FFFF) << 5) | u32::from(LT));
        hdr.emit32(blt_insn);
        a.code[0..8].copy_from_slice(&hdr.code[0..8]);

        let alloc = if let Some(slab) = &mut cache.slab {
            if let Some(res) = slab.alloc(&a.code) {
                Some(res)
            } else {
                cache.reset_all();
                cache.slab.as_mut().and_then(|s| s.alloc(&a.code))
            }
        } else {
            None
        };
        let Some((base_off, base_ptr)) = alloc else {
            return BlockEntry {
                pc: entry_pc,
                code_epoch: epoch,
                chain_ptr: None,
                ptr: None,
                steps: 0,
                fallback: true,
            };
        };
        let chain_ptr = base_ptr;
        let entry_ptr = unsafe { base_ptr.add(8) };

        // Patch any existing blocks waiting on `entry_pc`, and patch/register this block's exits.
        let mut patches: Vec<(usize, *const u8)> = Vec::new();
        if let Some(waiters) = cache.pending_links.remove(&entry_pc) {
            for site_off in waiters {
                patches.push((site_off, chain_ptr));
            }
        }
        for (target_pc, local_off) in exit_sites {
            let site_off = base_off + local_off;
            if target_pc == entry_pc {
                patches.push((site_off, chain_ptr));
            } else {
                let tslot = ((target_pc >> 2) as usize) & (CACHE_SIZE - 1);
                let te = cache.entries[tslot];
                if te.pc == target_pc
                    && te.code_epoch == epoch
                    && !te.fallback
                    && te.chain_ptr.is_some()
                {
                    patches.push((site_off, te.chain_ptr.unwrap()));
                } else {
                    cache
                        .pending_links
                        .entry(target_pc)
                        .or_default()
                        .push(site_off);
                }
            }
        }
        if !patches.is_empty() {
            if let Some(slab) = &mut cache.slab {
                slab.patch_branches(&patches);
            }
        }

        BlockEntry {
            pc: entry_pc,
            code_epoch: epoch,
            chain_ptr: Some(chain_ptr),
            ptr: Some(entry_ptr),
            steps: count as u8,
            fallback: false,
        }
    }

    pub fn run_chunk(cpu: &mut CpuState, mem: &mut PspMemory, max_steps: usize) -> usize {
        if max_steps == 0 || !cpu.running || cpu.vblank_wait {
            return 0;
        }
        let mut cache = cpu
            .jit
            .take()
            .unwrap_or_else(|| Box::new(JitCache::default()));
        if cache.disabled {
            cpu.jit = Some(cache);
            let mut steps = 0;
            while cpu.running
                && !cpu.vblank_wait
                && steps < max_steps
                && cpu.steps_until_scheduler_event() > 0
            {
                interp::step(cpu, mem);
                steps += 1;
            }
            return steps;
        }

        let (ram, ram_page_gen, ram_code_pages, write_gen_ptr, code_epoch_ptr, track_writes) =
            mem.jit_pointers();
        let mut env = JitEnv {
            cpu: cpu as *mut CpuState,
            mem: mem as *mut PspMemory,
            ram,
            ram_page_gen,
            ram_code_pages,
            write_gen_ptr,
            code_epoch_ptr,
            fast_table: cache.fast_table.as_ptr(),
            dispatch_stub: cache.dispatch_stub.unwrap_or(std::ptr::null()),
            expected_epoch: 0,
            steps_left: 0,
            track_writes,
        };

        let mut steps = 0usize;
        while cpu.running && !cpu.vblank_wait && steps < max_steps {
            let remaining = (max_steps - steps).min(cpu.steps_until_scheduler_event());
            if remaining == 0 {
                break;
            }
            let pc = cpu.pc;
            if pc == RETURN_SENTINEL || cpu.lookup_nid(pc).is_some() {
                interp::step(cpu, mem);
                steps += 1;
                env.track_writes = u8::from(mem.tracks_guest_writes());
                continue;
            }
            let paddr = pc & 0x1FFF_FFFF;
            let ram_off = paddr.wrapping_sub(RAM_BASE) as usize;
            if ram_off > RAM_SIZE - 4 {
                interp::step(cpu, mem);
                steps += 1;
                continue;
            }
            let epoch = mem.code_epoch();
            if cache.last_epoch != epoch {
                cache.reset_all();
                mem.clear_code_pages();
                cache.last_epoch = epoch;
            }
            let slot = ((pc >> 2) as usize) & (CACHE_SIZE - 1);
            let mut entry = cache.entries[slot];
            if entry.pc != pc || entry.code_epoch != epoch {
                entry = compile_block(cpu, mem, &mut cache, pc);
                cache.entries[slot] = entry;
                cache.fast_table[slot] = if !entry.fallback {
                    FastEntry {
                        pc,
                        steps: entry.steps,
                        _pad: [0; 3],
                        ptr: entry.ptr.unwrap(),
                    }
                } else {
                    FastEntry::default()
                };
            }
            if entry.fallback || remaining < entry.steps as usize {
                interp::step(cpu, mem);
                steps += 1;
                env.track_writes = u8::from(mem.tracks_guest_writes());
                continue;
            }
            let Some(enter_fn) = cache.enter_stub else {
                interp::step(cpu, mem);
                steps += 1;
                continue;
            };
            env.fast_table = cache.fast_table.as_ptr();
            env.dispatch_stub = cache.dispatch_stub.unwrap();
            env.expected_epoch = epoch;
            env.steps_left = remaining.min(i32::MAX as usize) as i32;
            let ran = unsafe { enter_fn(&mut env as *mut JitEnv, entry.ptr.unwrap()) } as usize;
            steps += ran;
        }

        cpu.jit = Some(cache);
        steps
    }
}

#[cfg(all(target_arch = "aarch64", any(target_os = "android", target_os = "linux")))]
pub use a64_impl::{run_chunk, JitCache};

#[cfg(test)]
mod tests {
    use super::compiler::*;
    use super::enc::*;
    use allegrex::decode::decode;

    fn dummy_helpers() -> Helpers {
        Helpers {
            exec: 0x0000_0055_1122_3344,
            vfpu: 0x0000_0055_1122_3355,
            read_u8: 0x0000_0055_1122_3366,
            read_i8: 0x0000_0055_1122_3377,
            read_u16: 0x0000_0055_1122_3388,
            read_i16: 0x0000_0055_1122_3399,
            read_u32: 0x0000_0055_1122_33AA,
            write_u8: 0x0000_0055_1122_33BB,
            write_u16: 0x0000_0055_1122_33CC,
            write_u32: 0x0000_0055_1122_33DD,
        }
    }

    #[test]
    fn memory_fast_paths_keep_guest_registers_live() {
        let mut body = Asm::new();
        let mut cache = GprCache::new();
        let mut prefix = false;
        let h = dummy_helpers();
        for word in [0x2404_0007, 0x8c85_0000, 0xac85_0004] {
            emit_simple(&mut body, 0x0880_1000, word, decode(word, 0x0880_1000), &h, &mut cache, &mut prefix);
        }
        let before = body.len();
        cache.read(&mut body, 4);
        cache.read(&mut body, 5);
        assert_eq!(before, body.len());
        cache.flush(&mut body);
        assert_eq!(body.len(), before + 8);
    }

    #[test]
    fn arm64_stub_and_block_emitter_produces_aligned_instructions() {
        let h = dummy_helpers();
        let mut enter = Asm::new();
        emit_enter_stub(&mut enter);
        assert_eq!(enter.len() % 4, 0);
        assert!(!enter.code.is_empty());

        let mut disp = Asm::new();
        emit_dispatch_stub(&mut disp);
        assert_eq!(disp.len() % 4, 0);
        assert!(!disp.code.is_empty());

        // Cover ALU, shifts, bitops, multiply/divide/MAC, loads/stores, FPU, branches, VFPU NEON.
        let words: &[u32] = &[
            0x2404_000A, // addiu $a0, $0, 10
            0x0044_1021, // addu $v0, $v0, $a0
            0x0044_1023, // subu $v0, $v0, $a0
            0x0085_3024, // and
            0x0085_3025, // or
            0x0085_3026, // xor
            0x0085_3027, // nor
            0x3085_00FF, // andi
            0x3485_00FF, // ori
            0x3885_00FF, // xori
            0x3C06_4060, // lui
            0x0085_302A, // slt
            0x0085_302B, // sltu
            0x2885_FFFC, // slti
            0x2C85_0008, // sltiu
            0x0005_3100, // sll
            0x0005_3102, // srl
            0x0005_3103, // sra
            0x0025_3102, // rotr
            0x0085_3004, // sllv
            0x0085_3006, // srlv
            0x0085_3007, // srav
            0x0085_300A, // movz
            0x0085_300B, // movn
            0x0085_302D, // min
            0x0085_302C, // max
            0x7C05_3420, // seb
            0x7C05_3620, // seh
            0x7C05_30A0, // wsbh
            0x7C05_30E0, // wsbw
            0x7C05_3520, // bitrev
            0x0080_3016, // clz
            0x0080_3017, // clo
            0x7C85_1900, // ext
            0x7C85_1904, // ins
            0x0085_0018, // mult
            0x0085_0019, // multu
            0x0085_001A, // div
            0x0085_001B, // divu
            0x0085_001C, // madd
            0x0085_001D, // maddu
            0x0085_002E, // msub
            0x0085_002F, // msubu
            0x0000_3010, // mfhi
            0x0000_3012, // mflo
            0x0080_0011, // mthi
            0x0080_0013, // mtlo
            0x8085_0004, // lb
            0x9085_0004, // lbu
            0x8485_0004, // lh
            0x9485_0004, // lhu
            0x8C85_0004, // lw
            0xA085_0004, // sb
            0xA485_0004, // sh
            0xAC85_0004, // sw
            0xC480_0004, // lwc1
            0xE480_0004, // swc1
            0x4404_0000, // mfc1
            0x4484_0000, // mtc1
            0x4680_0020, // cvt.s.w
            0x4601_0080, // add.s
            0x4601_0081, // sub.s
            0x4601_0082, // mul.s
            0x4601_0083, // div.s
            0x4600_0084, // sqrt.s
            0x4600_0085, // abs.s
            0x4600_0086, // mov.s
            0x4600_0087, // neg.s
            0x4600_008C, // round.w.s
            0x4600_008D, // trunc.w.s
            0x4600_008E, // ceil.w.s
            0x4600_008F, // floor.w.s
            0x4601_003C, // c.lt.s
            0xD880_0000, // lv.q C000, 0($a0)
            0xF880_0000, // sv.q C000, 0($a0)
            0x6004_8080, // vadd.q C200, C000, C100
            0x6084_8080, // vsub.q C200, C000, C100
            0x6384_8080, // vdiv.q C200, C000, C100
            0x6404_8080, // vmul.q C200, C000, C100
            0x6484_8080, // vdot.q S200, C000, C100
            0x6504_8080, // vscl.q C200, C000, S100
            0x6604_8080, // vhdp.q S200, C000, C100
            0x6D04_8080, // vmin.q C200, C000, C100
            0x6D84_8080, // vmax.q C200, C000, C100
            0xD000_8080, // vmov.q C200, C000
            0xD001_8080, // vabs.q C200, C000
            0xD002_8080, // vneg.q C200, C000
            0xD004_8080, // vsat0.q C200, C000
            0xD005_8080, // vsat1.q C200, C000
            0xD006_8080, // vzero.q C200
            0xD007_8080, // vone.q C200
            0xD016_8080, // vsqrt.q C200, C000
            0xF004_8080, // vmmul.q M200, M000, M100
            0xF184_8080, // vtfm4.q C200, M000, C100
            0xF383_8080, // vmidt.q M200
            0xF386_8080, // vmzero.q M200
            0xF387_8080, // vmone.q M200
            0xF380_8080, // vmmov.q M200, M000
        ];

        let mut body = Asm::new();
        let mut gpr_cache = GprCache::new();
        let mut prefix_default = false;
        for (i, &w) in words.iter().enumerate() {
            let pc = 0x0880_1000 + (i as u32) * 4;
            let insn = decode(w, pc);
            emit_simple(&mut body, pc, w, insn, &h, &mut gpr_cache, &mut prefix_default);
        }
        gpr_cache.flush_and_invalidate(&mut body);
        // Branches
        let branches: &[u32] = &[
            0x0800_1234, // j
            0x0C00_1234, // jal
            0x03E0_0008, // jr $ra
            0x0080_F809, // jalr $ra, $a0
            0x1085_0004, // beq
            0x5085_0004, // beql
            0x1485_0004, // bne
            0x5485_0004, // bnel
            0x1880_0004, // blez
            0x1C80_0004, // bgtz
            0x0480_0004, // bltz
            0x0481_0004, // bgez
            0x4500_0004, // bc1f
            0x4501_0004, // bc1t
        ];
        for (i, &w) in branches.iter().enumerate() {
            let pc = 0x0880_2000 + (i as u32) * 4;
            let insn = decode(w, pc);
            let _ = emit_eval_branch(&mut body, pc, insn, &mut gpr_cache);
        }
        assert_eq!(body.len() % 4, 0);
        // Optional dump for llvm-objdump verification during development.
        if let Ok(path) = std::env::var("A64_DUMP_BIN") {
            let mut all = Vec::new();
            all.extend_from_slice(&enter.code);
            all.extend_from_slice(&disp.code);
            all.extend_from_slice(&body.code);
            std::fs::write(path, &all).unwrap();
        }
    }

    #[test]
    fn arm64_key_encodings_match_spec() {
        let mut a = Asm::new();
        a.and32_psp_mask(9, 1); // and w9, w1, #0x1fffffff
        a.and32_page_off(11, 9); // and w11, w9, #0xfff
        a.and32_abs_f32(9, 9); // and w9, w9, #0x7fffffff
        a.eor32_sign_bit(9, 9); // eor w9, w9, #0x80000000
        a.orr64_lsl(11, 11, 12, 32); // orr x11, x11, x12, lsl #32
        a.smaddl(11, 9, 10, 11);
        a.smsubl(11, 9, 10, 11);
        a.umaddl(11, 9, 10, 11);
        a.umsubl(11, 9, 10, 11);
        a.mov_imm64(16, 0x0000_0055_1122_3344);
        assert_eq!(u32::from_le_bytes(a.code[0..4].try_into().unwrap()), 0x1200_7029);
        assert_eq!(u32::from_le_bytes(a.code[4..8].try_into().unwrap()), 0x1200_2D2B);
        assert_eq!(u32::from_le_bytes(a.code[8..12].try_into().unwrap()), 0x1200_7929);
        assert_eq!(u32::from_le_bytes(a.code[12..16].try_into().unwrap()), 0x5201_0129);
        assert_eq!(u32::from_le_bytes(a.code[16..20].try_into().unwrap()), 0xAA0C_816B);
        assert_eq!(u32::from_le_bytes(a.code[20..24].try_into().unwrap()), 0x9B2A_2D2B);
        assert_eq!(u32::from_le_bytes(a.code[24..28].try_into().unwrap()), 0x9B2A_AD2B);
        assert_eq!(u32::from_le_bytes(a.code[28..32].try_into().unwrap()), 0x9BAA_2D2B);
        assert_eq!(u32::from_le_bytes(a.code[32..36].try_into().unwrap()), 0x9BAA_AD2B);
        assert_eq!(a.len(), 48); // 9 + 3 instructions
    }
}
