use allegrex::decode::{decode, Insn};

use crate::cpu::{CpuState, RETURN_SENTINEL};
use crate::memory::{PspMemory, RAM_BASE, RAM_SIZE};

/// Executes up to `max_steps` instructions, stopping early on VBlank or halt.
pub fn run_frame(cpu: &mut CpuState, mem: &mut PspMemory, max_steps: usize) -> usize {
    cpu.vblank_wait = false;
    let mut steps = 0usize;
    while cpu.running && !cpu.vblank_wait && steps < max_steps {
        let chunk = (max_steps - steps).min(300_000);
        let start_steps = steps;
        for _ in 0..chunk {
            if !cpu.running || cpu.vblank_wait {
                break;
            }
            step(cpu, mem);
            steps += 1;
        }
        if cpu.running && !cpu.vblank_wait && (steps - start_steps) == 300_000 {
            cpu.yield_thread();
        }
    }
    steps
}

/// Executes a guest function `fn_addr(a0, a1)` synchronously until it returns.
pub fn call_guest_fn(cpu: &mut CpuState, mem: &mut PspMemory, fn_addr: u32, a0: u32, a1: u32) {
    call_guest_fn3(cpu, mem, fn_addr, a0, a1, 0);
}

/// Executes a guest function `fn_addr(a0, a1, a2)` synchronously until it returns.
pub fn call_guest_fn3(
    cpu: &mut CpuState,
    mem: &mut PspMemory,
    fn_addr: u32,
    a0: u32,
    a1: u32,
    a2: u32,
) {
    let saved_pc = cpu.pc;
    let saved_ra = cpu.gpr[31];
    let saved_a0 = cpu.gpr[4];
    let saved_a1 = cpu.gpr[5];
    let saved_a2 = cpu.gpr[6];
    let saved_running = cpu.running;

    cpu.pc = fn_addr;
    cpu.gpr[31] = RETURN_SENTINEL;
    cpu.gpr[4] = a0;
    cpu.gpr[5] = a1;
    cpu.gpr[6] = a2;
    cpu.running = true;

    for _ in 0..2_000 {
        if !cpu.running || cpu.pc == RETURN_SENTINEL {
            break;
        }
        step(cpu, mem);
    }

    cpu.pc = saved_pc;
    cpu.gpr[31] = saved_ra;
    cpu.gpr[4] = saved_a0;
    cpu.gpr[5] = saved_a1;
    cpu.gpr[6] = saved_a2;
    cpu.running = saved_running;
}

#[inline]
fn decode_cached(cpu: &mut CpuState, pc: u32, word: u32) -> Insn {
    let slot = ((pc >> 2) & 0xFFFF) as usize;
    let cached = cpu.insn_cache[slot];
    if cached.0 == pc && cached.1 == word {
        cached.2
    } else {
        let d = decode(word, pc);
        cpu.insn_cache[slot] = (pc, word, d);
        d
    }
}

pub fn step(cpu: &mut CpuState, mem: &mut PspMemory) {
    let pc = cpu.pc;

    // Handle return from module_start / thread entry
    if pc == RETURN_SENTINEL {
        if let Some(cur) = cpu.current_thread_idx {
            if cur < cpu.threads.len() {
                cpu.threads[cur].started = false;
            }
        }
        if let Some(idx) = cpu.threads.iter().position(|t| t.started) {
            cpu.current_thread_idx = Some(idx);
            cpu.gpr = cpu.threads[idx].gpr;
            cpu.fpr = cpu.threads[idx].fpr;
            cpu.lo = cpu.threads[idx].lo;
            cpu.hi = cpu.threads[idx].hi;
            cpu.pc = cpu.threads[idx].pc;
            cpu.hle_logs.push(format!(
                "[HLE] Switching to thread {} @ 0x{:08X}",
                cpu.threads[idx].id, cpu.pc
            ));
            return;
        }
        cpu.hle_logs.push("[CPU] Entry/thread returned cleanly".into());
        cpu.running = false;
        return;
    }

    // Check if PC is an imported PSP stub address
    if let Some(nid) = cpu.lookup_nid(pc) {
        cpu.switched_thread = false;
        cpu.dispatch_nid(nid, mem);
        if !cpu.switched_thread {
            cpu.pc = cpu.gpr[31];
        }
        cpu.insn_count += 1;
        return;
    }

    // Guard against jumping into unmapped memory
    let paddr = pc & 0x1FFF_FFFF;
    let ram_off = paddr.wrapping_sub(RAM_BASE) as usize;
    if ram_off > RAM_SIZE - 4 {
        cpu.hle_logs.push(format!(
            "[CPU] Halted: PC out of RAM bounds @ 0x{pc:08X} (th={:?}, ra=0x{:08X}, sp=0x{:08X}, s1=0x{:08X}, s6=0x{:08X}, s7=0x{:08X})",
            cpu.current_thread_idx, cpu.gpr[31], cpu.gpr[29], cpu.gpr[17], cpu.gpr[22], cpu.gpr[23]
        ));
        cpu.running = false;
        return;
    }

    let word = u32::from_le_bytes(mem.ram[ram_off..ram_off + 4].try_into().unwrap());
    let insn = decode_cached(cpu, pc, word);
    cpu.insn_count += 1;

    if insn.has_delay_slot() {
        let next_pc = pc.wrapping_add(4);
        let delay_word = if ram_off + 8 <= RAM_SIZE {
            u32::from_le_bytes(mem.ram[ram_off + 4..ram_off + 8].try_into().unwrap())
        } else {
            mem.read_u32(next_pc)
        };
        let delay_insn = decode_cached(cpu, next_pc, delay_word);

        let (taken, target) = eval_branch_target(cpu, pc, insn);
        let is_likely = matches!(
            insn,
            Insn::Beql { .. }
                | Insn::Bnel { .. }
                | Insn::VfpuBranch { likely: true, .. }
        );
        if !is_likely || taken {
            exec_simple(cpu, mem, next_pc, delay_insn);
        }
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

fn eval_branch_target(cpu: &mut CpuState, pc: u32, insn: Insn) -> (bool, u32) {
    let fallthrough = pc.wrapping_add(8);
    let branch_target = |off: i16| pc.wrapping_add(4).wrapping_add(((off as i32) << 2) as u32);
    match insn {
        Insn::J { target } => (true, target),
        Insn::Jal { target } => {
            cpu.gpr[31] = fallthrough;
            (true, target)
        }
        Insn::Jr { rs } => (true, cpu.gpr[rs as usize]),
        Insn::Jalr { rd, rs } => {
            let t = cpu.gpr[rs as usize];
            if rd != 0 {
                cpu.gpr[rd as usize] = fallthrough;
            }
            (true, t)
        }
        Insn::Beq { rs, rt, off } | Insn::Beql { rs, rt, off } => {
            if cpu.gpr[rs as usize] == cpu.gpr[rt as usize] {
                (true, branch_target(off))
            } else {
                (false, fallthrough)
            }
        }
        Insn::Bne { rs, rt, off } | Insn::Bnel { rs, rt, off } => {
            if cpu.gpr[rs as usize] != cpu.gpr[rt as usize] {
                (true, branch_target(off))
            } else {
                (false, fallthrough)
            }
        }
        Insn::Blez { rs, off } => {
            if (cpu.gpr[rs as usize] as i32) <= 0 {
                (true, branch_target(off))
            } else {
                (false, fallthrough)
            }
        }
        Insn::Bgtz { rs, off } => {
            if (cpu.gpr[rs as usize] as i32) > 0 {
                (true, branch_target(off))
            } else {
                (false, fallthrough)
            }
        }
        Insn::Bltz { rs, off } => {
            if (cpu.gpr[rs as usize] as i32) < 0 {
                (true, branch_target(off))
            } else {
                (false, fallthrough)
            }
        }
        Insn::Bgez { rs, off } => {
            if (cpu.gpr[rs as usize] as i32) >= 0 {
                (true, branch_target(off))
            } else {
                (false, fallthrough)
            }
        }
        Insn::Bc1f { off } => {
            if !cpu.fcr31_cc {
                (true, branch_target(off))
            } else {
                (false, fallthrough)
            }
        }
        Insn::Bc1t { off } => {
            if cpu.fcr31_cc {
                (true, branch_target(off))
            } else {
                (false, fallthrough)
            }
        }
        Insn::VfpuBranch { cc, cond, off, .. } => {
            let bit = ((cpu.vfpu_cc >> (cc & 7)) & 1) != 0;
            if bit == cond {
                (true, branch_target(off))
            } else {
                (false, fallthrough)
            }
        }
        _ => (false, fallthrough),
    }
}

fn exec_simple(cpu: &mut CpuState, mem: &mut PspMemory, pc: u32, insn: Insn) {
    match insn {
        Insn::Nop => {}
        Insn::Addiu { rt, rs, imm } => {
            cpu.gpr[rt as usize] = cpu.gpr[rs as usize].wrapping_add(imm as i32 as u32);
        }
        Insn::Addu { rd, rs, rt } => {
            let ptr = cpu.gpr[rs as usize];
            // MHP3rd's menu skips a leading marker. Some translated labels begin
            // with a full-width Latin letter instead, which must remain visible.
            let translated_menu_label = matches!(pc, 0x0a003070 | 0x0a0031c8)
                && cpu.gpr[rt as usize] == 3
                && mem.read_u8(ptr) == 0xef
                && mem.read_u8(ptr.wrapping_add(1)) == 0xbc
                && (0xa1..=0xba).contains(&mem.read_u8(ptr.wrapping_add(2)));
            cpu.gpr[rd as usize] = if translated_menu_label {
                ptr
            } else {
                ptr.wrapping_add(cpu.gpr[rt as usize])
            };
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
        Insn::Msub { rs, rt } => {
            let cur = ((cpu.hi as u64) << 32 | (cpu.lo as u64)) as i64;
            let p = (cpu.gpr[rs as usize] as i32 as i64) * (cpu.gpr[rt as usize] as i32 as i64);
            let res = cur.wrapping_sub(p) as u64;
            cpu.lo = res as u32;
            cpu.hi = (res >> 32) as u32;
        }
        Insn::Msubu { rs, rt } => {
            let cur = ((cpu.hi as u64) << 32) | (cpu.lo as u64);
            let p = (cpu.gpr[rs as usize] as u64) * (cpu.gpr[rt as usize] as u64);
            let res = cur.wrapping_sub(p);
            cpu.lo = res as u32;
            cpu.hi = (res >> 32) as u32;
        }
        Insn::Mfv { rt, vd } => {
            cpu.gpr[rt as usize] = vfpu_get_s(cpu, vd).to_bits();
        }
        Insn::Mtv { rt, vd } => {
            vfpu_set_s(cpu, vd, f32::from_bits(cpu.gpr[rt as usize]));
        }
        Insn::VfpuLoad { vt, rs, off, quad } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            if quad {
                let idxs = vfpu_vec_indices(vt, 4);
                for (i, idx) in idxs.into_iter().enumerate() {
                    cpu.vfpu[idx] = f32::from_bits(mem.read_u32(addr.wrapping_add((i * 4) as u32)));
                }
            } else {
                vfpu_set_s(cpu, vt, f32::from_bits(mem.read_u32(addr)));
            }
        }
        Insn::VfpuStore { vt, rs, off, quad } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            if quad {
                let idxs = vfpu_vec_indices(vt, 4);
                for (i, idx) in idxs.into_iter().enumerate() {
                    mem.write_u32(addr.wrapping_add((i * 4) as u32), cpu.vfpu[idx].to_bits());
                }
            } else {
                mem.write_u32(addr, vfpu_get_s(cpu, vt).to_bits());
            }
        }
        Insn::VfpuOp { opcode, vs, vt, vd, size } => {
            let lanes = (size as usize) + 1;
            let dst_idx = vfpu_vec_indices(vd, lanes);
            let s_idx = vfpu_vec_indices(vs, lanes);
            let t_idx = vfpu_vec_indices(vt, lanes);
            let sub = (vt >> 3) & 0x7; // rough sub-op selector for 0x18/0x19/0x1B
            match opcode {
                0x18 => {
                    // vadd / vsub
                    let is_sub = (mem.read_u32(pc) >> 23) & 0x7 == 1;
                    for i in 0..lanes {
                        let a = cpu.vfpu[s_idx[i]];
                        let b = cpu.vfpu[t_idx[i]];
                        cpu.vfpu[dst_idx[i]] = if is_sub { a - b } else { a + b };
                    }
                }
                0x19 => {
                    // vmul / vdot / vscl
                    let sub_op = (mem.read_u32(pc) >> 23) & 0x7;
                    match sub_op {
                        0 => {
                            for i in 0..lanes {
                                cpu.vfpu[dst_idx[i]] = cpu.vfpu[s_idx[i]] * cpu.vfpu[t_idx[i]];
                            }
                        }
                        1 => {
                            let mut sum = 0.0f32;
                            for i in 0..lanes {
                                sum += cpu.vfpu[s_idx[i]] * cpu.vfpu[t_idx[i]];
                            }
                            cpu.vfpu[dst_idx[0]] = sum;
                        }
                        2 => {
                            let scale = vfpu_get_s(cpu, vt);
                            for i in 0..lanes {
                                cpu.vfpu[dst_idx[i]] = cpu.vfpu[s_idx[i]] * scale;
                            }
                        }
                        _ => {}
                    }
                }
                0x1B => {
                    let _ = sub;
                    let sub2 = (mem.read_u32(pc) >> 16) & 0x1F;
                    match sub2 {
                        0x00 => {
                            for i in 0..lanes {
                                cpu.vfpu[dst_idx[i]] = cpu.vfpu[s_idx[i]];
                            }
                        }
                        0x06 => {
                            for i in 0..lanes {
                                cpu.vfpu[dst_idx[i]] = 0.0;
                            }
                        }
                        0x07 => {
                            for i in 0..lanes {
                                cpu.vfpu[dst_idx[i]] = 1.0;
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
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
        Insn::Lwl { rt, rs, off } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            let word = mem.read_u32(addr & !3);
            let s = (3 - (addr & 3)) * 8;
            let mask = (1u32 << s).wrapping_sub(1);
            cpu.gpr[rt as usize] = (cpu.gpr[rt as usize] & mask) | (word << s);
        }
        Insn::Lwr { rt, rs, off } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            let word = mem.read_u32(addr & !3);
            let s = (addr & 3) * 8;
            let mask = if s == 0 { 0 } else { !0u32 << (32 - s) };
            cpu.gpr[rt as usize] = (cpu.gpr[rt as usize] & mask) | (word >> s);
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
        Insn::Swl { rt, rs, off } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            let aligned = addr & !3;
            let word = mem.read_u32(aligned);
            let s = (3 - (addr & 3)) * 8;
            let mask = if s == 0 { 0 } else { !0u32 << (32 - s) };
            mem.write_u32(aligned, (word & mask) | (cpu.gpr[rt as usize] >> s));
        }
        Insn::Swr { rt, rs, off } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            let aligned = addr & !3;
            let word = mem.read_u32(aligned);
            let s = (addr & 3) * 8;
            let mask = (1u32 << s).wrapping_sub(1);
            mem.write_u32(aligned, (word & mask) | (cpu.gpr[rt as usize] << s));
        }
        Insn::Lwc1 { ft, rs, off } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            cpu.fpr[ft as usize] = f32::from_bits(mem.read_u32(addr));
        }
        Insn::Swc1 { ft, rs, off } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            mem.write_u32(addr, cpu.fpr[ft as usize].to_bits());
        }
        Insn::Cfc1 { rt, .. } => {
            cpu.gpr[rt as usize] = 0;
        }
        Insn::Ctc1 { .. } => {}
        Insn::Mfc1 { rt, fs } => {
            cpu.gpr[rt as usize] = cpu.fpr[fs as usize].to_bits();
        }
        Insn::Mtc1 { rt, fs } => {
            cpu.fpr[fs as usize] = f32::from_bits(cpu.gpr[rt as usize]);
        }
        Insn::FpuS { funct, ft, fs, fd } => {
            let a = cpu.fpr[fs as usize];
            let b = cpu.fpr[ft as usize];
            match funct {
                0x00 => cpu.fpr[fd as usize] = a + b, // add.s
                0x01 => cpu.fpr[fd as usize] = a - b, // sub.s
                0x02 => cpu.fpr[fd as usize] = a * b, // mul.s
                0x03 => cpu.fpr[fd as usize] = a / b, // div.s
                0x04 => cpu.fpr[fd as usize] = a.sqrt(), // sqrt.s
                0x05 => cpu.fpr[fd as usize] = a.abs(), // abs.s
                0x06 => cpu.fpr[fd as usize] = a, // mov.s
                0x07 => cpu.fpr[fd as usize] = -a, // neg.s
                0x24 => cpu.fpr[fd as usize] = f32::from_bits((a as i32) as u32), // cvt.w.s
                0x20 => {} // cvt.s.d
                0x32 => cpu.fcr31_cc = a == b, // c.eq.s
                0x3C => cpu.fcr31_cc = a < b,  // c.lt.s
                0x3E => cpu.fcr31_cc = a <= b, // c.le.s
                _ => {}
            }
        }
        Insn::FpuW { funct, fs, fd } => {
            if funct == 0x20 {
                // cvt.s.w
                let int_val = cpu.fpr[fs as usize].to_bits() as i32;
                cpu.fpr[fd as usize] = int_val as f32;
            }
        }
        Insn::VfpuRaw { op, word } => {
            exec_vfpu_raw(cpu, op, word);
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

fn vfpu_s_index(reg: u8) -> usize {
    let mtx = ((reg >> 2) & 0x7) as usize;
    let col = (reg & 0x3) as usize;
    let row = ((reg >> 5) & 0x3) as usize;
    mtx * 16 + col * 4 + row
}

fn vfpu_get_s(cpu: &CpuState, reg: u8) -> f32 {
    cpu.vfpu[vfpu_s_index(reg)]
}

fn vfpu_set_s(cpu: &mut CpuState, reg: u8, val: f32) {
    cpu.vfpu[vfpu_s_index(reg)] = val;
}

fn vfpu_vec_indices(reg: u8, lanes: usize) -> Vec<usize> {
    let mtx = ((reg >> 2) & 0x7) as usize;
    let idx = (reg & 0x3) as usize;
    let offset = ((reg >> 5) & 0x3) as usize;
    let transposed = (reg & 0x20) != 0;
    (0..lanes)
        .map(|i| {
            let (col, row) = if transposed {
                ((offset + i) & 3, idx)
            } else {
                (idx, (offset + i) & 3)
            };
            mtx * 16 + col * 4 + row
        })
        .collect()
}

fn exec_vfpu_raw(cpu: &mut CpuState, op: u8, word: u32) {
    let size = ((((word >> 15) & 1) << 1) | ((word >> 7) & 1)) as usize + 1;
    let vd = (word & 0x7F) as u8;
    let vs = ((word >> 8) & 0x7F) as u8;
    let rs = ((word >> 21) & 0x1F) as u8;
    match op {
        0x34 => {
            let dst = vfpu_vec_indices(vd, size);
            let src = vfpu_vec_indices(vs, size);
            let sub = (word >> 16) & 0x1F;
            if rs == 0x00 {
                match sub {
                    0x00 => {
                        for i in 0..size { cpu.vfpu[dst[i]] = cpu.vfpu[src[i]]; }
                    }
                    0x01 => {
                        for i in 0..size { cpu.vfpu[dst[i]] = cpu.vfpu[src[i]].abs(); }
                    }
                    0x02 => {
                        for i in 0..size { cpu.vfpu[dst[i]] = -cpu.vfpu[src[i]]; }
                    }
                    0x06 => {
                        for i in 0..size { cpu.vfpu[dst[i]] = 0.0; }
                    }
                    0x07 => {
                        for i in 0..size { cpu.vfpu[dst[i]] = 1.0; }
                    }
                    0x10 => {
                        for i in 0..size { cpu.vfpu[dst[i]] = 1.0 / cpu.vfpu[src[i]]; }
                    }
                    0x11 => {
                        for i in 0..size { cpu.vfpu[dst[i]] = 1.0 / cpu.vfpu[src[i]].sqrt(); }
                    }
                    0x16 => {
                        for i in 0..size { cpu.vfpu[dst[i]] = cpu.vfpu[src[i]].sqrt(); }
                    }
                    _ => {}
                }
            }
        }
        0x37 => {
            // viim.s (rs == 0x1C) / vfim.s (rs == 0x1F)
            let vt = ((word >> 16) & 0x7F) as u8;
            let imm = (word & 0xFFFF) as i16;
            if rs == 0x1C {
                vfpu_set_s(cpu, vt, imm as f32);
            } else if rs == 0x1F {
                // half-float 16-bit immediate
                vfpu_set_s(cpu, vt, imm as f32);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod menu_text_tests {
    use super::*;

    #[test]
    fn translated_menu_labels_keep_their_first_letter() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        let ptr = RAM_BASE + 0x100;
        let instruction = Insn::Addu { rd: 16, rs: 16, rt: 2 };
        mem.write_bytes(ptr, &[0xef, 0xbc, 0xae]);
        cpu.gpr[2] = 3;
        for pc in [0x0a003070, 0x0a0031c8] {
            cpu.gpr[16] = ptr;
            exec_simple(&mut cpu, &mut mem, pc, instruction);
            assert_eq!(cpu.gpr[16], ptr);
        }
        cpu.gpr[16] = ptr;
        exec_simple(&mut cpu, &mut mem, 0x0a003074, instruction);
        assert_eq!(cpu.gpr[16], ptr + 3);
        mem.write_bytes(ptr, &[0xe3, 0x80, 0x80]);
        cpu.gpr[16] = ptr;
        exec_simple(&mut cpu, &mut mem, 0x0a003070, instruction);
        assert_eq!(cpu.gpr[16], ptr + 3);
    }
}
