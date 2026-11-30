use allegrex::decode::{decode, Insn};

use crate::cpu::CpuState;
use crate::memory::PspMemory;

/// Executes up to `max_steps` instructions, stopping early on VBlank or halt.
pub fn run_frame(cpu: &mut CpuState, mem: &mut PspMemory, max_steps: usize) -> usize {
    cpu.vblank_wait = false;
    let mut steps = 0usize;
    while cpu.running && !cpu.vblank_wait && steps < max_steps {
        step(cpu, mem);
        steps += 1;
    }
    steps
}

pub fn step(cpu: &mut CpuState, mem: &mut PspMemory) {
    let pc = cpu.pc;
    // Check if PC is an imported PSP stub address
    if let Some(&nid) = cpu.nid_map.get(&pc) {
        cpu.dispatch_nid(nid, mem);
        cpu.pc = cpu.gpr[31];
        cpu.insn_count += 1;
        return;
    }

    let word = mem.read_u32(pc);
    let insn = decode(word, pc);
    cpu.insn_count += 1;

    if insn.has_delay_slot() {
        let next_pc = pc.wrapping_add(4);
        let delay_word = mem.read_u32(next_pc);
        let delay_insn = decode(delay_word, next_pc);

        let target = eval_branch_target(cpu, pc, insn);
        exec_simple(cpu, mem, next_pc, delay_insn);
        cpu.gpr[0] = 0;
        cpu.pc = target;
    } else {
        exec_simple(cpu, mem, pc, insn);
        cpu.gpr[0] = 0;
        if cpu.pc == pc {
            cpu.pc = pc.wrapping_add(4);
        }
    }
}

fn eval_branch_target(cpu: &mut CpuState, pc: u32, insn: Insn) -> u32 {
    let fallthrough = pc.wrapping_add(8);
    let branch_target = |off: i16| pc.wrapping_add(4).wrapping_add(((off as i32) << 2) as u32);
    match insn {
        Insn::J { target } => target,
        Insn::Jal { target } => {
            cpu.gpr[31] = fallthrough;
            target
        }
        Insn::Jr { rs } => cpu.gpr[rs as usize],
        Insn::Jalr { rd, rs } => {
            let t = cpu.gpr[rs as usize];
            if rd != 0 {
                cpu.gpr[rd as usize] = fallthrough;
            }
            t
        }
        Insn::Beq { rs, rt, off } => {
            if cpu.gpr[rs as usize] == cpu.gpr[rt as usize] {
                branch_target(off)
            } else {
                fallthrough
            }
        }
        Insn::Bne { rs, rt, off } => {
            if cpu.gpr[rs as usize] != cpu.gpr[rt as usize] {
                branch_target(off)
            } else {
                fallthrough
            }
        }
        Insn::Blez { rs, off } => {
            if (cpu.gpr[rs as usize] as i32) <= 0 {
                branch_target(off)
            } else {
                fallthrough
            }
        }
        Insn::Bgtz { rs, off } => {
            if (cpu.gpr[rs as usize] as i32) > 0 {
                branch_target(off)
            } else {
                fallthrough
            }
        }
        Insn::Bltz { rs, off } => {
            if (cpu.gpr[rs as usize] as i32) < 0 {
                branch_target(off)
            } else {
                fallthrough
            }
        }
        Insn::Bgez { rs, off } => {
            if (cpu.gpr[rs as usize] as i32) >= 0 {
                branch_target(off)
            } else {
                fallthrough
            }
        }
        _ => fallthrough,
    }
}

fn exec_simple(cpu: &mut CpuState, mem: &mut PspMemory, pc: u32, insn: Insn) {
    match insn {
        Insn::Nop => {}
        Insn::Addiu { rt, rs, imm } => {
            cpu.gpr[rt as usize] = cpu.gpr[rs as usize].wrapping_add(imm as i32 as u32);
        }
        Insn::Addu { rd, rs, rt } => {
            cpu.gpr[rd as usize] = cpu.gpr[rs as usize].wrapping_add(cpu.gpr[rt as usize]);
        }
        Insn::Subu { rd, rs, rt } => {
            cpu.gpr[rd as usize] = cpu.gpr[rs as usize].wrapping_sub(cpu.gpr[rt as usize]);
        }
        Insn::And { rd, rs, rt } => {
            cpu.gpr[rd as usize] = cpu.gpr[rs as usize] & cpu.gpr[rt as usize];
        }
        Insn::Or { rd, rs, rt } => {
            cpu.gpr[rd as usize] = cpu.gpr[rs as usize] | cpu.gpr[rt as usize];
        }
        Insn::Xor { rd, rs, rt } => {
            cpu.gpr[rd as usize] = cpu.gpr[rs as usize] ^ cpu.gpr[rt as usize];
        }
        Insn::Nor { rd, rs, rt } => {
            cpu.gpr[rd as usize] = !(cpu.gpr[rs as usize] | cpu.gpr[rt as usize]);
        }
        Insn::Andi { rt, rs, imm } => {
            cpu.gpr[rt as usize] = cpu.gpr[rs as usize] & (imm as u32);
        }
        Insn::Ori { rt, rs, imm } => {
            cpu.gpr[rt as usize] = cpu.gpr[rs as usize] | (imm as u32);
        }
        Insn::Xori { rt, rs, imm } => {
            cpu.gpr[rt as usize] = cpu.gpr[rs as usize] ^ (imm as u32);
        }
        Insn::Lui { rt, imm } => {
            cpu.gpr[rt as usize] = (imm as u32) << 16;
        }
        Insn::Slt { rd, rs, rt } => {
            cpu.gpr[rd as usize] =
                ((cpu.gpr[rs as usize] as i32) < (cpu.gpr[rt as usize] as i32)) as u32;
        }
        Insn::Sltu { rd, rs, rt } => {
            cpu.gpr[rd as usize] = (cpu.gpr[rs as usize] < cpu.gpr[rt as usize]) as u32;
        }
        Insn::Slti { rt, rs, imm } => {
            cpu.gpr[rt as usize] = ((cpu.gpr[rs as usize] as i32) < (imm as i32)) as u32;
        }
        Insn::Sltiu { rt, rs, imm } => {
            cpu.gpr[rt as usize] = (cpu.gpr[rs as usize] < (imm as i32 as u32)) as u32;
        }
        Insn::Sll { rd, rt, sa } => {
            cpu.gpr[rd as usize] = cpu.gpr[rt as usize] << sa;
        }
        Insn::Srl { rd, rt, sa } => {
            cpu.gpr[rd as usize] = cpu.gpr[rt as usize] >> sa;
        }
        Insn::Sra { rd, rt, sa } => {
            cpu.gpr[rd as usize] = ((cpu.gpr[rt as usize] as i32) >> sa) as u32;
        }
        Insn::Rotr { rd, rt, sa } => {
            cpu.gpr[rd as usize] = cpu.gpr[rt as usize].rotate_right(sa as u32);
        }
        Insn::Sllv { rd, rt, rs } => {
            cpu.gpr[rd as usize] = cpu.gpr[rt as usize] << (cpu.gpr[rs as usize] & 31);
        }
        Insn::Srlv { rd, rt, rs } => {
            cpu.gpr[rd as usize] = cpu.gpr[rt as usize] >> (cpu.gpr[rs as usize] & 31);
        }
        Insn::Srav { rd, rt, rs } => {
            cpu.gpr[rd as usize] =
                ((cpu.gpr[rt as usize] as i32) >> (cpu.gpr[rs as usize] & 31)) as u32;
        }
        Insn::Movz { rd, rs, rt } => {
            if cpu.gpr[rt as usize] == 0 {
                cpu.gpr[rd as usize] = cpu.gpr[rs as usize];
            }
        }
        Insn::Movn { rd, rs, rt } => {
            if cpu.gpr[rt as usize] != 0 {
                cpu.gpr[rd as usize] = cpu.gpr[rs as usize];
            }
        }
        Insn::Clz { rd, rs } => {
            cpu.gpr[rd as usize] = cpu.gpr[rs as usize].leading_zeros();
        }
        Insn::Clo { rd, rs } => {
            cpu.gpr[rd as usize] = cpu.gpr[rs as usize].leading_ones();
        }
        Insn::Min { rd, rs, rt } => {
            cpu.gpr[rd as usize] =
                (cpu.gpr[rs as usize] as i32).min(cpu.gpr[rt as usize] as i32) as u32;
        }
        Insn::Max { rd, rs, rt } => {
            cpu.gpr[rd as usize] =
                (cpu.gpr[rs as usize] as i32).max(cpu.gpr[rt as usize] as i32) as u32;
        }
        Insn::Ext { rt, rs, pos, size } => {
            let mask = if size >= 32 {
                u32::MAX
            } else {
                (1u32 << size) - 1
            };
            cpu.gpr[rt as usize] = (cpu.gpr[rs as usize] >> pos) & mask;
        }
        Insn::Ins { rt, rs, pos, size } => {
            let mask = if size >= 32 {
                u32::MAX
            } else {
                (1u32 << size) - 1
            };
            let cleared = cpu.gpr[rt as usize] & !(mask << pos);
            cpu.gpr[rt as usize] = cleared | ((cpu.gpr[rs as usize] & mask) << pos);
        }
        Insn::Seb { rd, rt } => {
            cpu.gpr[rd as usize] = cpu.gpr[rt as usize] as i8 as i32 as u32;
        }
        Insn::Seh { rd, rt } => {
            cpu.gpr[rd as usize] = cpu.gpr[rt as usize] as i16 as i32 as u32;
        }
        Insn::Wsbh { rd, rt } => {
            let v = cpu.gpr[rt as usize];
            let lo = ((v & 0x00FF) << 8) | ((v & 0xFF00) >> 8);
            let hi = ((v & 0x00FF_0000) << 8) | ((v & 0xFF00_0000) >> 8);
            cpu.gpr[rd as usize] = hi | lo;
        }
        Insn::Wsbw { rd, rt } => {
            cpu.gpr[rd as usize] = cpu.gpr[rt as usize].swap_bytes();
        }
        Insn::Bitrev { rd, rt } => {
            cpu.gpr[rd as usize] = cpu.gpr[rt as usize].reverse_bits();
        }
        Insn::Mult { rs, rt } => {
            let p = (cpu.gpr[rs as usize] as i32 as i64) * (cpu.gpr[rt as usize] as i32 as i64);
            cpu.lo = p as u32;
            cpu.hi = (p >> 32) as u32;
        }
        Insn::Multu { rs, rt } => {
            let p = (cpu.gpr[rs as usize] as u64) * (cpu.gpr[rt as usize] as u64);
            cpu.lo = p as u32;
            cpu.hi = (p >> 32) as u32;
        }
        Insn::Div { rs, rt } => {
            let b = cpu.gpr[rt as usize] as i32;
            if b != 0 {
                let a = cpu.gpr[rs as usize] as i32;
                cpu.lo = a.wrapping_div(b) as u32;
                cpu.hi = a.wrapping_rem(b) as u32;
            }
        }
        Insn::Divu { rs, rt } => {
            let b = cpu.gpr[rt as usize];
            if b != 0 {
                let a = cpu.gpr[rs as usize];
                cpu.lo = a / b;
                cpu.hi = a % b;
            }
        }
        Insn::Madd { rs, rt } => {
            let cur = ((cpu.hi as u64) << 32 | (cpu.lo as u64)) as i64;
            let p = (cpu.gpr[rs as usize] as i32 as i64) * (cpu.gpr[rt as usize] as i32 as i64);
            let res = cur.wrapping_add(p) as u64;
            cpu.lo = res as u32;
            cpu.hi = (res >> 32) as u32;
        }
        Insn::Maddu { rs, rt } => {
            let cur = ((cpu.hi as u64) << 32) | (cpu.lo as u64);
            let p = (cpu.gpr[rs as usize] as u64) * (cpu.gpr[rt as usize] as u64);
            let res = cur.wrapping_add(p);
            cpu.lo = res as u32;
            cpu.hi = (res >> 32) as u32;
        }
        Insn::Mfhi { rd } => cpu.gpr[rd as usize] = cpu.hi,
        Insn::Mflo { rd } => cpu.gpr[rd as usize] = cpu.lo,
        Insn::Mthi { rs } => cpu.hi = cpu.gpr[rs as usize],
        Insn::Mtlo { rs } => cpu.lo = cpu.gpr[rs as usize],
        Insn::Lb { rt, rs, off } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            cpu.gpr[rt as usize] = mem.read_u8(addr) as i8 as i32 as u32;
        }
        Insn::Lbu { rt, rs, off } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            cpu.gpr[rt as usize] = mem.read_u8(addr) as u32;
        }
        Insn::Lh { rt, rs, off } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            cpu.gpr[rt as usize] = mem.read_u16(addr) as i16 as i32 as u32;
        }
        Insn::Lhu { rt, rs, off } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            cpu.gpr[rt as usize] = mem.read_u16(addr) as u32;
        }
        Insn::Lw { rt, rs, off } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            cpu.gpr[rt as usize] = mem.read_u32(addr);
        }
        Insn::Sb { rt, rs, off } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            mem.write_u8(addr, cpu.gpr[rt as usize] as u8);
        }
        Insn::Sh { rt, rs, off } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            mem.write_u16(addr, cpu.gpr[rt as usize] as u16);
        }
        Insn::Sw { rt, rs, off } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            mem.write_u32(addr, cpu.gpr[rt as usize]);
        }
        Insn::Syscall { code } => cpu.syscall(code, mem),
        Insn::Break { code } => {
            cpu.hle_logs.push(format!("[CPU] BREAK 0x{code:05X} @ 0x{pc:08X}"));
            cpu.running = false;
        }
        other => {
            if cpu.hle_logs.len() < 200 {
                cpu.hle_logs
                    .push(format!("[CPU] Unimplemented @ 0x{pc:08X}: {other:?}"));
            }
        }
    }
}
