#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Insn {
    Nop,
    Addiu { rt: u8, rs: u8, imm: i16 },
    Addu { rd: u8, rs: u8, rt: u8 },
    Subu { rd: u8, rs: u8, rt: u8 },
    And { rd: u8, rs: u8, rt: u8 },
    Or { rd: u8, rs: u8, rt: u8 },
    Xor { rd: u8, rs: u8, rt: u8 },
    Nor { rd: u8, rs: u8, rt: u8 },
    Andi { rt: u8, rs: u8, imm: u16 },
    Ori { rt: u8, rs: u8, imm: u16 },
    Xori { rt: u8, rs: u8, imm: u16 },
    Lui { rt: u8, imm: u16 },
    Slt { rd: u8, rs: u8, rt: u8 },
    Sltu { rd: u8, rs: u8, rt: u8 },
    Slti { rt: u8, rs: u8, imm: i16 },
    Sltiu { rt: u8, rs: u8, imm: i16 },
    Sll { rd: u8, rt: u8, sa: u8 },
    Srl { rd: u8, rt: u8, sa: u8 },
    Sra { rd: u8, rt: u8, sa: u8 },
    Rotr { rd: u8, rt: u8, sa: u8 },
    Sllv { rd: u8, rt: u8, rs: u8 },
    Srlv { rd: u8, rt: u8, rs: u8 },
    Srav { rd: u8, rt: u8, rs: u8 },
    Movz { rd: u8, rs: u8, rt: u8 },
    Movn { rd: u8, rs: u8, rt: u8 },
    Clz { rd: u8, rs: u8 },
    Clo { rd: u8, rs: u8 },
    Min { rd: u8, rs: u8, rt: u8 },
    Max { rd: u8, rs: u8, rt: u8 },
    Ext { rt: u8, rs: u8, pos: u8, size: u8 },
    Ins { rt: u8, rs: u8, pos: u8, size: u8 },
    Seb { rd: u8, rt: u8 },
    Seh { rd: u8, rt: u8 },
    Wsbh { rd: u8, rt: u8 },
    Wsbw { rd: u8, rt: u8 },
    Bitrev { rd: u8, rt: u8 },
    Mult { rs: u8, rt: u8 },
    Multu { rs: u8, rt: u8 },
    Div { rs: u8, rt: u8 },
    Divu { rs: u8, rt: u8 },
    Madd { rs: u8, rt: u8 },
    Maddu { rs: u8, rt: u8 },
    Msub { rs: u8, rt: u8 },
    Msubu { rs: u8, rt: u8 },
    Mfhi { rd: u8 },
    Mflo { rd: u8 },
    Mthi { rs: u8 },
    Mtlo { rs: u8 },
    Lb { rt: u8, rs: u8, off: i16 },
    Lbu { rt: u8, rs: u8, off: i16 },
    Lh { rt: u8, rs: u8, off: i16 },
    Lhu { rt: u8, rs: u8, off: i16 },
    Lw { rt: u8, rs: u8, off: i16 },
    Lwl { rt: u8, rs: u8, off: i16 },
    Lwr { rt: u8, rs: u8, off: i16 },
    Sb { rt: u8, rs: u8, off: i16 },
    Sh { rt: u8, rs: u8, off: i16 },
    Sw { rt: u8, rs: u8, off: i16 },
    Swl { rt: u8, rs: u8, off: i16 },
    Swr { rt: u8, rs: u8, off: i16 },
    Lwc1 { ft: u8, rs: u8, off: i16 },
    Swc1 { ft: u8, rs: u8, off: i16 },
    J { target: u32 },
    Jal { target: u32 },
    Jr { rs: u8 },
    Jalr { rd: u8, rs: u8 },
    Beq { rs: u8, rt: u8, off: i16 },
    Bne { rs: u8, rt: u8, off: i16 },
    Beql { rs: u8, rt: u8, off: i16 },
    Bnel { rs: u8, rt: u8, off: i16 },
    Cfc1 { rt: u8, fs: u8 },
    Ctc1 { rt: u8, fs: u8 },
    Mfc1 { rt: u8, fs: u8 },
    Mtc1 { rt: u8, fs: u8 },
    Bc1f { off: i16 },
    Bc1t { off: i16 },
    FpuS { funct: u8, ft: u8, fs: u8, fd: u8 },
    FpuW { funct: u8, fs: u8, fd: u8 },
    Blez { rs: u8, off: i16 },
    Bgtz { rs: u8, off: i16 },
    Bltz { rs: u8, off: i16 },
    Bgez { rs: u8, off: i16 },
    Syscall { code: u32 },
    Break { code: u32 },
    VfpuLoad { vt: u8, rs: u8, off: i16, quad: bool },
    VfpuStore { vt: u8, rs: u8, off: i16, quad: bool },
    VfpuOp { opcode: u8, vs: u8, vt: u8, vd: u8, size: u8 },
    Mfv { rt: u8, vd: u8 },
    Mtv { rt: u8, vd: u8 },
    VfpuBranch { cc: u8, cond: bool, likely: bool, off: i16 },
    VfpuRaw { op: u8, word: u32 },
    Unknown(u32),
}

impl Insn {
    pub fn has_delay_slot(self) -> bool {
        matches!(
            self,
            Insn::J { .. }
                | Insn::Jal { .. }
                | Insn::Jr { .. }
                | Insn::Jalr { .. }
                | Insn::Beq { .. }
                | Insn::Bne { .. }
                | Insn::Beql { .. }
                | Insn::Bnel { .. }
                | Insn::Bc1f { .. }
                | Insn::Bc1t { .. }
                | Insn::VfpuBranch { .. }
                | Insn::Blez { .. }
                | Insn::Bgtz { .. }
                | Insn::Bltz { .. }
                | Insn::Bgez { .. }
        )
    }
}

pub fn decode(word: u32, pc: u32) -> Insn {
    if word == 0 {
        return Insn::Nop;
    }

    let op = (word >> 26) & 0x3F;
    let rs = ((word >> 21) & 0x1F) as u8;
    let rt = ((word >> 16) & 0x1F) as u8;
    let rd = ((word >> 11) & 0x1F) as u8;
    let sa = ((word >> 6) & 0x1F) as u8;
    let funct = word & 0x3F;
    let imm = word as u16;
    let simm = imm as i16;

    match op {
        0x00 => match funct {
            0x00 => Insn::Sll { rd, rt, sa },
            0x02 => {
                if rs == 1 {
                    Insn::Rotr { rd, rt, sa }
                } else {
                    Insn::Srl { rd, rt, sa }
                }
            }
            0x03 => Insn::Sra { rd, rt, sa },
            0x04 => Insn::Sllv { rd, rt, rs },
            0x06 => Insn::Srlv { rd, rt, rs },
            0x07 => Insn::Srav { rd, rt, rs },
            0x08 => Insn::Jr { rs },
            0x09 => Insn::Jalr { rd, rs },
            0x0A => Insn::Movz { rd, rs, rt },
            0x0B => Insn::Movn { rd, rs, rt },
            0x0C => Insn::Syscall {
                code: (word >> 6) & 0xFFFFF,
            },
            0x0F => Insn::Nop, // sync
            0x0D => Insn::Break {
                code: (word >> 6) & 0xFFFFF,
            },
            0x10 => Insn::Mfhi { rd },
            0x11 => Insn::Mthi { rs },
            0x12 => Insn::Mflo { rd },
            0x13 => Insn::Mtlo { rs },
            0x16 => Insn::Clz { rd, rs },
            0x17 => Insn::Clo { rd, rs },
            0x18 => Insn::Mult { rs, rt },
            0x19 => Insn::Multu { rs, rt },
            0x1A => Insn::Div { rs, rt },
            0x1B => Insn::Divu { rs, rt },
            0x1C => Insn::Madd { rs, rt },
            0x1D => Insn::Maddu { rs, rt },
            0x2E => Insn::Msub { rs, rt },
            0x2F => Insn::Msubu { rs, rt },
            0x21 => Insn::Addu { rd, rs, rt },
            0x23 => Insn::Subu { rd, rs, rt },
            0x24 => Insn::And { rd, rs, rt },
            0x25 => Insn::Or { rd, rs, rt },
            0x26 => Insn::Xor { rd, rs, rt },
            0x27 => Insn::Nor { rd, rs, rt },
            0x2A => Insn::Slt { rd, rs, rt },
            0x2B => Insn::Sltu { rd, rs, rt },
            0x2C => Insn::Max { rd, rs, rt },
            0x2D => Insn::Min { rd, rs, rt },
            0x34 | 0x37 | 0x3C => Insn::VfpuRaw {
            op: op as u8,
            word,
        },
        _ => Insn::Unknown(word),
        },
        0x01 => match rt {
            0x00 => Insn::Bltz { rs, off: simm },
            0x01 => Insn::Bgez { rs, off: simm },
            0x34 | 0x37 | 0x3C => Insn::VfpuRaw {
            op: op as u8,
            word,
        },
        _ => Insn::Unknown(word),
        },
        0x02 => {
            let target = ((pc + 4) & 0xF000_0000) | ((word & 0x03FF_FFFF) << 2);
            Insn::J { target }
        }
        0x03 => {
            let target = ((pc + 4) & 0xF000_0000) | ((word & 0x03FF_FFFF) << 2);
            Insn::Jal { target }
        }
        0x04 => Insn::Beq { rs, rt, off: simm },
        0x05 => Insn::Bne { rs, rt, off: simm },
        0x06 => Insn::Blez { rs, off: simm },
        0x07 => Insn::Bgtz { rs, off: simm },
        0x09 => Insn::Addiu { rt, rs, imm: simm },
        0x0A => Insn::Slti { rt, rs, imm: simm },
        0x0B => Insn::Sltiu { rt, rs, imm: simm },
        0x0C => Insn::Andi { rt, rs, imm },
        0x0D => Insn::Ori { rt, rs, imm },
        0x0E => Insn::Xori { rt, rs, imm },
        0x0F => Insn::Lui { rt, imm },
        0x11 => match rs {
            0x00 => Insn::Mfc1 { rt, fs: rd },
            0x02 => Insn::Cfc1 { rt, fs: rd },
            0x04 => Insn::Mtc1 { rt, fs: rd },
            0x06 => Insn::Ctc1 { rt, fs: rd },
            0x08 => match rt & 1 {
                0 => Insn::Bc1f { off: simm },
                _ => Insn::Bc1t { off: simm },
            },
            0x10 => Insn::FpuS {
                funct: funct as u8,
                ft: rt,
                fs: rd,
                fd: sa,
            },
            0x14 => Insn::FpuW {
                funct: funct as u8,
                fs: rd,
                fd: sa,
            },
            0x34 | 0x37 | 0x3C => Insn::VfpuRaw {
            op: op as u8,
            word,
        },
        _ => Insn::Unknown(word),
        },
        0x12 => match rs {
            0x03 => Insn::Mfv {
                rt,
                vd: (word & 0xFF) as u8,
            },
            0x07 => Insn::Mtv {
                rt,
                vd: (word & 0xFF) as u8,
            },
            0x08 => Insn::VfpuBranch {
                cc: ((word >> 18) & 7) as u8,
                likely: ((word >> 17) & 1) != 0,
                cond: ((word >> 16) & 1) != 0,
                off: simm,
            },
            0x34 | 0x37 | 0x3C => Insn::VfpuRaw {
            op: op as u8,
            word,
        },
        _ => Insn::Unknown(word),
        },
        0x14 => Insn::Beql { rs, rt, off: simm },
        0x15 => Insn::Bnel { rs, rt, off: simm },
        0x1F => match funct {
            0x00 => Insn::Ext {
                rt,
                rs,
                pos: sa,
                size: rd + 1,
            },
            0x04 => Insn::Ins {
                rt,
                rs,
                pos: sa,
                size: rd.saturating_sub(sa) + 1,
            },
            0x20 => match sa {
                0x02 => Insn::Wsbh { rd, rt },
                0x03 => Insn::Wsbw { rd, rt },
                0x10 => Insn::Seb { rd, rt },
                0x14 => Insn::Bitrev { rd, rt },
                0x18 => Insn::Seh { rd, rt },
                0x34 | 0x37 | 0x3C => Insn::VfpuRaw {
            op: op as u8,
            word,
        },
        _ => Insn::Unknown(word),
            },
            0x34 | 0x37 | 0x3C => Insn::VfpuRaw {
            op: op as u8,
            word,
        },
        _ => Insn::Unknown(word),
        },
        0x20 => Insn::Lb { rt, rs, off: simm },
        0x21 => Insn::Lh { rt, rs, off: simm },
        0x22 => Insn::Lwl { rt, rs, off: simm },
        0x23 => Insn::Lw { rt, rs, off: simm },
        0x24 => Insn::Lbu { rt, rs, off: simm },
        0x25 => Insn::Lhu { rt, rs, off: simm },
        0x26 => Insn::Lwr { rt, rs, off: simm },
        0x28 => Insn::Sb { rt, rs, off: simm },
        0x29 => Insn::Sh { rt, rs, off: simm },
        0x2A => Insn::Swl { rt, rs, off: simm },
        0x2B => Insn::Sw { rt, rs, off: simm },
        0x2E => Insn::Swr { rt, rs, off: simm },
        0x31 => Insn::Lwc1 { ft: rt, rs, off: simm },
        0x39 => Insn::Swc1 { ft: rt, rs, off: simm },
        0x18 | 0x19 | 0x1B => {
            let size = ((((word >> 15) & 1) << 1) | ((word >> 7) & 1)) as u8;
            let vd = (word & 0x7F) as u8;
            let vs = ((word >> 8) & 0x7F) as u8;
            let vt = ((word >> 16) & 0x7F) as u8;
            Insn::VfpuOp {
                opcode: op as u8,
                vs,
                vt,
                vd,
                size,
            }
        }
        0x32 => Insn::VfpuLoad {
            vt: (rt | (((word & 3) as u8) << 5)),
            rs,
            off: (simm & !3),
            quad: false,
        },
        0x36 => Insn::VfpuLoad {
            vt: (rt | (((word & 1) as u8) << 5)),
            rs,
            off: (simm & !3),
            quad: true,
        },
        0x3A => Insn::VfpuStore {
            vt: (rt | (((word & 3) as u8) << 5)),
            rs,
            off: (simm & !3),
            quad: false,
        },
        0x3E => Insn::VfpuStore {
            vt: (rt | (((word & 1) as u8) << 5)),
            rs,
            off: (simm & !3),
            quad: true,
        },
        0x34 | 0x37 | 0x3C => Insn::VfpuRaw {
            op: op as u8,
            word,
        },
        _ => Insn::Unknown(word),
    }
}
