use std::fmt::Write;

use crate::decode::{decode, Insn};

/// Lifts a slice of little-endian MIPS Allegrex instructions into a Rust function body.
pub fn lift_function(name: &str, base_pc: u32, code_bytes: &[u8]) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "pub fn {name}(cpu: &mut CpuState, mem: &mut PspMemory) {{"
    );
    let _ = writeln!(out, "    let mut pc: u32 = 0x{base_pc:08X};");
    let _ = writeln!(out, "    loop {{");
    let _ = writeln!(out, "        match pc {{");

    let count = code_bytes.len() / 4;
    let mut i = 0usize;
    while i < count {
        let pc = base_pc + (i as u32) * 4;
        let word = u32::from_le_bytes(code_bytes[i * 4..i * 4 + 4].try_into().unwrap());
        let insn = decode(word, pc);

        let _ = writeln!(out, "            0x{pc:08X} => {{");
        if insn.has_delay_slot() && i + 1 < count {
            let delay_pc = pc + 4;
            let delay_word =
                u32::from_le_bytes(code_bytes[(i + 1) * 4..(i + 1) * 4 + 4].try_into().unwrap());
            let delay_insn = decode(delay_word, delay_pc);
            emit_branch_with_delay(&mut out, pc, insn, delay_insn);
            i += 2;
        } else {
            emit_simple(&mut out, pc, insn);
            let _ = writeln!(out, "                pc = 0x{:08X};", pc + 4);
            i += 1;
        }
        let _ = writeln!(out, "            }}");
    }

    let _ = writeln!(out, "            _ => break,");
    let _ = writeln!(out, "        }}");
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "}}");
    out
}

fn emit_simple(out: &mut String, pc: u32, insn: Insn) {
    match insn {
        Insn::Nop => {}
        Insn::Addiu { rt, rs, imm } => {
            if rt != 0 {
                let _ = writeln!(
                    out,
                    "                cpu.gpr[{rt}] = cpu.gpr[{rs}].wrapping_add({}u32);",
                    imm as i32 as u32
                );
            }
        }
        Insn::Addu { rd, rs, rt } => {
            if rd != 0 {
                let _ = writeln!(
                    out,
                    "                cpu.gpr[{rd}] = cpu.gpr[{rs}].wrapping_add(cpu.gpr[{rt}]);"
                );
            }
        }
        Insn::Subu { rd, rs, rt } => {
            if rd != 0 {
                let _ = writeln!(
                    out,
                    "                cpu.gpr[{rd}] = cpu.gpr[{rs}].wrapping_sub(cpu.gpr[{rt}]);"
                );
            }
        }
        Insn::And { rd, rs, rt } => {
            if rd != 0 {
                let _ = writeln!(out, "                cpu.gpr[{rd}] = cpu.gpr[{rs}] & cpu.gpr[{rt}];");
            }
        }
        Insn::Or { rd, rs, rt } => {
            if rd != 0 {
                let _ = writeln!(out, "                cpu.gpr[{rd}] = cpu.gpr[{rs}] | cpu.gpr[{rt}];");
            }
        }
        Insn::Xor { rd, rs, rt } => {
            if rd != 0 {
                let _ = writeln!(out, "                cpu.gpr[{rd}] = cpu.gpr[{rs}] ^ cpu.gpr[{rt}];");
            }
        }
        Insn::Ori { rt, rs, imm } => {
            if rt != 0 {
                let _ = writeln!(out, "                cpu.gpr[{rt}] = cpu.gpr[{rs}] | 0x{imm:04X};");
            }
        }
        Insn::Lui { rt, imm } => {
            if rt != 0 {
                let _ = writeln!(out, "                cpu.gpr[{rt}] = 0x{imm:04X} << 16;");
            }
        }
        Insn::Sll { rd, rt, sa } => {
            if rd != 0 {
                let _ = writeln!(out, "                cpu.gpr[{rd}] = cpu.gpr[{rt}] << {sa};");
            }
        }
        Insn::Srl { rd, rt, sa } => {
            if rd != 0 {
                let _ = writeln!(out, "                cpu.gpr[{rd}] = cpu.gpr[{rt}] >> {sa};");
            }
        }
        Insn::Lw { rt, rs, off } => {
            if rt != 0 {
                let _ = writeln!(
                    out,
                    "                cpu.gpr[{rt}] = mem.read_u32(cpu.gpr[{rs}].wrapping_add({}u32));",
                    off as i32 as u32
                );
            }
        }
        Insn::Sw { rt, rs, off } => {
            let _ = writeln!(
                out,
                "                mem.write_u32(cpu.gpr[{rs}].wrapping_add({}u32), cpu.gpr[{rt}]);",
                off as i32 as u32
            );
        }
        Insn::Syscall { code } => {
            let _ = writeln!(out, "                cpu.syscall(0x{code:05X}, mem);");
        }
        other => {
            let _ = writeln!(out, "                // TODO @ 0x{pc:08X}: {other:?}");
        }
    }
}

fn emit_branch_with_delay(out: &mut String, pc: u32, branch: Insn, delay: Insn) {
    match branch {
        Insn::Jr { rs } => {
            let _ = writeln!(out, "                let target = cpu.gpr[{rs}];");
            emit_simple(out, pc + 4, delay);
            if rs == 31 {
                let _ = writeln!(out, "                let _ = target; return;");
            } else {
                let _ = writeln!(out, "                pc = target;");
            }
        }
        Insn::J { target } => {
            emit_simple(out, pc + 4, delay);
            let _ = writeln!(out, "                pc = 0x{target:08X};");
        }
        Insn::Jal { target } => {
            let _ = writeln!(out, "                cpu.gpr[31] = 0x{:08X};", pc + 8);
            emit_simple(out, pc + 4, delay);
            let _ = writeln!(out, "                cpu.call(0x{target:08X}, mem);");
            let _ = writeln!(out, "                pc = 0x{:08X};", pc + 8);
        }
        Insn::Beq { rs, rt, off } => {
            let taken = pc.wrapping_add(4).wrapping_add(((off as i32) << 2) as u32);
            let _ = writeln!(out, "                let cond = cpu.gpr[{rs}] == cpu.gpr[{rt}];");
            emit_simple(out, pc + 4, delay);
            let _ = writeln!(
                out,
                "                pc = if cond {{ 0x{taken:08X} }} else {{ 0x{:08X} }};",
                pc + 8
            );
        }
        Insn::Bne { rs, rt, off } => {
            let taken = pc.wrapping_add(4).wrapping_add(((off as i32) << 2) as u32);
            let _ = writeln!(out, "                let cond = cpu.gpr[{rs}] != cpu.gpr[{rt}];");
            emit_simple(out, pc + 4, delay);
            let _ = writeln!(
                out,
                "                pc = if cond {{ 0x{taken:08X} }} else {{ 0x{:08X} }};",
                pc + 8
            );
        }
        other => {
            emit_simple(out, pc, other);
            emit_simple(out, pc + 4, delay);
            let _ = writeln!(out, "                pc = 0x{:08X};", pc + 8);
        }
    }
}
