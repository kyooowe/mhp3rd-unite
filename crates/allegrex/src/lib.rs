pub mod decode;
pub mod lifter;

#[cfg(test)]
mod tests {
    use crate::decode::{decode, Insn};
    use crate::lifter::lift_function;

    #[test]
    fn decodes_addiu_and_jr_ra() {
        // addiu $sp, $sp, -16 -> 0x27BDFFF0
        assert_eq!(
            decode(0x27BD_FFF0, 0x0880_0000),
            Insn::Addiu {
                rt: 29,
                rs: 29,
                imm: -16
            }
        );
        // jr $ra -> 0x03E00008
        assert_eq!(decode(0x03E0_0008, 0x0880_0004), Insn::Jr { rs: 31 });
    }

    #[test]
    fn lifts_simple_function_with_delay_slot() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0x2402_002Au32.to_le_bytes()); // addiu $v0, $zero, 42
        bytes.extend_from_slice(&0x03E0_0008u32.to_le_bytes()); // jr $ra
        bytes.extend_from_slice(&0x0000_0000u32.to_le_bytes()); // nop

        let rust_src = lift_function("test_fn", 0x0880_0000, &bytes);
        assert!(rust_src.contains("cpu.gpr[2] = cpu.gpr[0].wrapping_add"));
        assert!(rust_src.contains("return;"));
    }

    #[test]
    fn decodes_vfpu_load_store_and_op() {
        // lv.q C000, 0($sp) -> op=0x36, rs=29 (sp)
        let lvq = (0x36u32 << 26) | (29u32 << 21);
        assert_eq!(
            decode(lvq, 0x0880_0000),
            Insn::VfpuLoad {
                vt: 0,
                rs: 29,
                off: 0,
                quad: true
            }
        );

        // vadd.q R000, R000, R000 -> op=0x18
        let vadd = (0x18u32 << 26) | (1 << 15) | (1 << 7);
        assert!(matches!(
            decode(vadd, 0x0880_0000),
            Insn::VfpuOp { opcode: 0x18, size: 3, .. }
        ));
    }

    #[test]
    fn decodes_mfvc_and_mtvc_control_registers() {
        let mfvc = (0x12u32 << 26) | (0x03u32 << 21) | (2u32 << 16) | 131;
        assert_eq!(decode(mfvc, 0), Insn::Mfv { rt: 2, vd: 131 });
        let mtvc = (0x12u32 << 26) | (0x07u32 << 21) | (2u32 << 16) | 255;
        assert_eq!(decode(mtvc, 0), Insn::Mtv { rt: 2, vd: 255 });
    }
}
