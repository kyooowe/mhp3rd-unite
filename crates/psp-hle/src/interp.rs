use allegrex::decode::{decode, Insn};

use crate::cpu::{CpuState, OpeningMovieSkip, RETURN_SENTINEL};
use crate::memory::{PspMemory, RAM_BASE, RAM_SIZE};

/// Executes up to `max_steps` instructions, stopping early on VBlank or halt.
pub fn run_frame(cpu: &mut CpuState, mem: &mut PspMemory, max_steps: usize) -> usize {
    cpu.begin_scheduler_frame();
    cpu.mpeg.observe_skip_button(cpu.ctrl_buttons & 0x6008 != 0);
    let pixels_before = cpu.ge.pixels_written;
    let lists_before = cpu.ge.list_count;
    cpu.opening_movie_skip = match cpu.opening_movie_skip {
        OpeningMovieSkip::Waiting(1) => OpeningMovieSkip::Pressing(3),
        OpeningMovieSkip::Waiting(frames) => OpeningMovieSkip::Waiting(frames - 1),
        OpeningMovieSkip::Pressing(1) => OpeningMovieSkip::Disabled,
        OpeningMovieSkip::Pressing(frames) => OpeningMovieSkip::Pressing(frames - 1),
        state => state,
    };
    let mut steps = 0usize;
    while cpu.running && !cpu.vblank_wait && steps < max_steps {
        fire_due_vtimers(cpu, mem);
        let chunk = (max_steps - steps)
            .min(300_000)
            .min(cpu.steps_until_scheduler_event());
        if chunk == 0 {
            cpu.yield_thread();
            fire_due_vtimers(cpu, mem);
            continue;
        }
        let ran = crate::cpu::jit_backend::run_chunk(cpu, mem, chunk);
        steps += ran;
        fire_due_vtimers(cpu, mem);
        if cpu.running
            && !cpu.vblank_wait
            && (ran == 300_000 || cpu.steps_until_scheduler_event() == 0)
        {
            cpu.yield_thread();
        }
    }
    crate::skill_descriptions::maybe_patch_guest_memory(cpu, mem);
    if let Some(cues) = &mut cpu.ge.confirmation_cues {
        cpu.character_save_flow.advance(
            std::mem::take(cues),
            cpu.ctrl_buttons,
            cpu.savedata_directory.as_deref(),
            cpu.ge.pixels_written != pixels_before || cpu.ge.list_count != lists_before,
        );
    }
    if cpu.vblank_wait {
        let vblank_handlers: Vec<(u32, u32, u32)> = cpu
            .sub_intrs
            .iter()
            .filter(|(&(intno, _), h)| intno == 30 && h.enabled && h.handler != 0)
            .map(|(&(_, subno), h)| (subno, h.handler, h.arg))
            .collect();
        for (subno, handler, arg) in vblank_handlers {
            call_guest_fn(cpu, mem, handler, subno, arg);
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
    let _ = call_guest_fn3_ret(cpu, mem, fn_addr, a0, a1, a2);
}

fn fire_due_vtimers(cpu: &mut CpuState, mem: &mut PspMemory) {
    loop {
        let now = cpu.scheduler_tick();
        let due = cpu
            .vtimers
            .iter()
            .filter(|(_, vt)| vt.active && vt.handler != 0 && now >= vt.next_tick)
            .min_by_key(|(&id, vt)| (vt.next_tick, id))
            .map(|(&id, vt)| (id, vt.handler, vt.common, vt.next_tick));
        let Some((id, handler, common, scheduled)) = due else {
            break;
        };
        let next_us = call_guest_fn4_ret(cpu, mem, handler, id, 0, 0, common);
        let now_after = cpu.scheduler_tick();
        if let Some(vt) = cpu.vtimers.get_mut(&id) {
            if next_us == 0 {
                vt.handler = 0;
            } else {
                let period = u64::from(next_us).saturating_mul(crate::cpu::SCHEDULER_TICKS_PER_US);
                let next = scheduled.saturating_add(period);
                vt.next_tick = if next <= now_after {
                    now_after.saturating_add(period)
                } else {
                    next
                };
            }
        }
        cpu.refresh_next_vtimer_tick();
    }
}

/// Executes a guest function `fn_addr(a0, a1, a2)` synchronously and returns its `$v0`.
pub fn call_guest_fn3_ret(
    cpu: &mut CpuState,
    mem: &mut PspMemory,
    fn_addr: u32,
    a0: u32,
    a1: u32,
    a2: u32,
) -> u32 {
    call_guest_fn4_ret(cpu, mem, fn_addr, a0, a1, a2, 0)
}

/// Executes a guest function `fn_addr(a0, a1, a2, a3)` synchronously and returns its `$v0`.
pub fn call_guest_fn4_ret(
    cpu: &mut CpuState,
    mem: &mut PspMemory,
    fn_addr: u32,
    a0: u32,
    a1: u32,
    a2: u32,
    a3: u32,
) -> u32 {
    let saved_pc = cpu.pc;
    let saved_gpr = cpu.gpr;
    let saved_fpr = cpu.fpr;
    let saved_vfpu = cpu.vfpu;
    let saved_prefix = cpu.vfpu_prefix;
    let saved_cc = (cpu.fcr31_cc, cpu.vfpu_cc, cpu.fcr31);
    let saved_hilo = (cpu.hi, cpu.lo);
    let saved_thread = cpu.current_thread_idx.take();
    let saved_wait = cpu.vblank_wait;
    let saved_switched = cpu.switched_thread;
    let saved_running = cpu.running;

    cpu.pc = fn_addr;
    cpu.gpr[31] = RETURN_SENTINEL;
    cpu.gpr[4] = a0;
    cpu.gpr[5] = a1;
    cpu.gpr[6] = a2;
    cpu.gpr[7] = a3;
    cpu.running = true;

    for _ in 0..200_000 {
        if !cpu.running || cpu.pc == RETURN_SENTINEL {
            break;
        }
        step(cpu, mem);
    }

    let ret = cpu.gpr[2];
    let completed = cpu.running && cpu.pc == RETURN_SENTINEL;
    if !completed {
        cpu.hle_logs.push(format!("[CPU] Callback 0x{fn_addr:08X} failed to return (PC=0x{:08X})", cpu.pc));
    }
    cpu.pc = saved_pc;
    cpu.gpr = saved_gpr;
    cpu.fpr = saved_fpr;
    cpu.vfpu = saved_vfpu;
    cpu.vfpu_prefix = saved_prefix;
    (cpu.fcr31_cc, cpu.vfpu_cc, cpu.fcr31) = saved_cc;
    (cpu.hi, cpu.lo) = saved_hilo;
    cpu.current_thread_idx = saved_thread;
    cpu.vblank_wait = saved_wait;
    cpu.switched_thread = saved_switched;
    cpu.running = saved_running && completed;
    ret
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
            cpu.threads[cur].started = false;
            cpu.threads[cur].delay_until = None;
            if cpu.threads.iter().any(|thread| thread.started) {
                cpu.yield_thread();
                return;
            }
        }
        if let Some(idx) = cpu.threads.iter().position(|t| t.started) {
            cpu.current_thread_idx = Some(idx);
            cpu.gpr = cpu.threads[idx].gpr;
            cpu.fpr = cpu.threads[idx].fpr;
            cpu.vfpu = cpu.threads[idx].vfpu;
            cpu.vfpu_prefix = cpu.threads[idx].vfpu_prefix;
            cpu.vfpu_cc = cpu.threads[idx].vfpu_cc;
            cpu.fcr31_cc = cpu.threads[idx].fcr31_cc;
            cpu.fcr31 = cpu.threads[idx].fcr31;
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
    if pc == crate::mouse_camera::ROTATION_HELPER {
        cpu.mouse_camera.apply(mem, &cpu.gpr);
    }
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

pub(crate) fn exec_simple(cpu: &mut CpuState, mem: &mut PspMemory, pc: u32, insn: Insn) {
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
            if rt != 0 {
                if vd < 128 {
                    cpu.gpr[rt as usize] = vfpu_get_s(cpu, vd).to_bits();
                } else if (128..=130).contains(&vd) {
                    cpu.gpr[rt as usize] = cpu.vfpu_prefix[(vd - 128) as usize];
                } else if vd == 131 {
                    cpu.gpr[rt as usize] = cpu.vfpu_cc as u32;
                }
            }
        }
        Insn::Mtv { rt, vd } => {
            let val = cpu.gpr[rt as usize];
            if vd < 128 {
                vfpu_set_s(cpu, vd, f32::from_bits(val));
            } else if (128..=130).contains(&vd) {
                cpu.vfpu_prefix[(vd - 128) as usize] = val;
            } else if vd == 131 {
                cpu.vfpu_cc = (val & 0x3F) as u8;
            }
        }
        Insn::VfpuLoad { vt, rs, off, quad } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            if quad {
                let idxs = crate::vfpu::indices(vt, 4);
                for (i, &idx) in idxs.iter().enumerate() {
                    cpu.vfpu[idx] = f32::from_bits(mem.read_u32(addr.wrapping_add((i * 4) as u32)));
                }
            } else {
                vfpu_set_s(cpu, vt, f32::from_bits(mem.read_u32(addr)));
            }
        }
        Insn::VfpuStore { vt, rs, off, quad } => {
            let addr = cpu.gpr[rs as usize].wrapping_add(off as i32 as u32);
            if quad {
                let idxs = crate::vfpu::indices(vt, 4);
                for (i, &idx) in idxs.iter().enumerate() {
                    mem.write_u32(addr.wrapping_add((i * 4) as u32), cpu.vfpu[idx].to_bits());
                }
            } else {
                mem.write_u32(addr, vfpu_get_s(cpu, vt).to_bits());
            }
        }
        Insn::VfpuOp { .. } => crate::vfpu::execute(cpu, mem.read_u32(pc)),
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
        Insn::Cfc1 { rt, fs } => {
            cpu.gpr[rt as usize] = if fs == 31 { (cpu.fcr31 & !(1 << 23)) | ((cpu.fcr31_cc as u32) << 23) } else { 0 };
        }
        Insn::Ctc1 { rt, fs } => {
            if fs == 31 {
                cpu.fcr31 = cpu.gpr[rt as usize];
                cpu.fcr31_cc = cpu.fcr31 & (1 << 23) != 0;
            }
        }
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
                0x0C..=0x0F | 0x24 => {
                    let mode = if funct == 0x24 { cpu.fcr31 & 3 } else { funct as u32 - 0x0C };
                    let integer = match mode { 0 => a.round_ties_even(), 1 => a.trunc(), 2 => a.ceil(), _ => a.floor() };
                    let result = if integer.is_nan() { i32::MAX } else { integer as i32 };
                    cpu.fpr[fd as usize] = f32::from_bits(result as u32);
                }
                0x20 => {} // cvt.s.d
                0x30..=0x3F => {
                    cpu.fcr31_cc = (funct & 1 != 0 && (a.is_nan() || b.is_nan()))
                        || (funct & 2 != 0 && a == b) || (funct & 4 != 0 && a < b);
                }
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
        Insn::VfpuRaw { word, .. } => crate::vfpu::execute(cpu, word),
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

fn vfpu_get_s(cpu: &CpuState, reg: u8) -> f32 {
    cpu.vfpu[crate::vfpu::scalar_index(reg)]
}

fn vfpu_set_s(cpu: &mut CpuState, reg: u8, value: f32) {
    cpu.vfpu[crate::vfpu::scalar_index(reg)] = value;
}

#[cfg(test)]
mod menu_text_tests {
    use super::*;

    #[test]
    fn float_conversions_produce_integer_bits_for_ui_and_materials() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        for (value, function, expected) in [(127.9, 13, 127i32), (-4.5, 13, -4), (2.5, 12, 2), (3.5, 12, 4), (-4.5, 14, -4), (-4.5, 15, -5)] {
            cpu.fpr[0] = value;
            exec_simple(&mut cpu, &mut mem, 0, Insn::FpuS { funct: function, ft: 0, fs: 0, fd: 1 });
            assert_eq!(cpu.fpr[1].to_bits(), expected as u32);
        }
        cpu.gpr[2] = 2 | (1 << 23);
        exec_simple(&mut cpu, &mut mem, 0, Insn::Ctc1 { rt: 2, fs: 31 });
        exec_simple(&mut cpu, &mut mem, 0, Insn::Cfc1 { rt: 3, fs: 31 });
        assert_eq!(cpu.gpr[3], cpu.gpr[2]);
        cpu.fpr[0] = 2.25;
        exec_simple(&mut cpu, &mut mem, 0, Insn::FpuS { funct: 0x24, ft: 0, fs: 0, fd: 1 });
        assert_eq!(cpu.fpr[1].to_bits(), 3);
    }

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
