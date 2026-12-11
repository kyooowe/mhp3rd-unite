//! Allegrex vector math. Registers are stored as eight column-major 4x4 matrices.
use crate::cpu::CpuState;

#[inline(always)]
pub(crate) fn scalar_index(reg: u8) -> usize {
    ((reg >> 2) & 7) as usize * 16 + (reg & 3) as usize * 4 + (reg >> 5) as usize
}

#[inline(always)]
pub(crate) fn indices(reg: u8, n: usize) -> [usize; 4] {
    if n == 1 {
        return [scalar_index(reg), 0, 0, 0];
    }
    let base = ((reg >> 2) & 7) as usize * 16;
    let start = if n == 3 {
        (reg >> 6) & 1
    } else {
        (reg >> 5) & 2
    } as usize;
    let fixed = (reg & 3) as usize;
    let mut out = [0usize; 4];
    for i in 0..n {
        let moving = (start + i) & 3;
        out[i] = base
            + if reg & 32 == 0 {
                fixed * 4 + moving
            } else {
                moving * 4 + fixed
            };
    }
    out
}

fn matrix_index(reg: u8, n: usize, col: usize, row: usize) -> usize {
    let base = ((reg >> 2) & 7) as usize * 16;
    let start = if n == 3 {
        (reg >> 6) & 1
    } else {
        (reg >> 5) & 2
    } as usize;
    let x = ((reg & 3) as usize + col) & 3;
    let y = (start + row) & 3;
    base + if reg & 32 == 0 { x * 4 + y } else { y * 4 + x }
}

#[inline(always)]
fn read(cpu: &CpuState, reg: u8, n: usize) -> [f32; 4] {
    let mut result = [0.0; 4];
    let idxs = indices(reg, n);
    for lane in 0..n {
        result[lane] = cpu.vfpu[idxs[lane]];
    }
    result
}

fn prefix(values: [f32; 4], bits: u32) -> [f32; 4] {
    std::array::from_fn(|i| {
        let swizzle = ((bits >> (i * 2)) & 3) as usize;
        let absolute = bits & (1 << (8 + i)) != 0;
        let mut x = if bits & (1 << (12 + i)) != 0 {
            if absolute {
                [3.0, 1.0 / 3.0, 0.25, 1.0 / 6.0][swizzle]
            } else {
                [0.0, 1.0, 2.0, 0.5][swizzle]
            }
        } else if absolute {
            values[swizzle].abs()
        } else {
            values[swizzle]
        };
        if bits & (1 << (16 + i)) != 0 {
            x = -x;
        }
        x
    })
}

#[inline(always)]
fn write(cpu: &mut CpuState, reg: u8, n: usize, values: [f32; 4]) {
    let bits = cpu.vfpu_prefix[2];
    let idxs = indices(reg, n);
    for lane in 0..n {
        if bits & (1 << (8 + lane)) != 0 {
            continue;
        }
        let x = values[lane];
        cpu.vfpu[idxs[lane]] = match (bits >> (lane * 2)) & 3 {
            1 => x.clamp(0.0, 1.0),
            3 => x.clamp(-1.0, 1.0),
            _ => x,
        };
    }
}

fn matrix(cpu: &CpuState, reg: u8, n: usize) -> [[f32; 4]; 4] {
    std::array::from_fn(|c| {
        std::array::from_fn(|r| {
            if c < n && r < n {
                cpu.vfpu[matrix_index(reg, n, c, r)]
            } else {
                0.0
            }
        })
    })
}

fn write_matrix(cpu: &mut CpuState, reg: u8, n: usize, value: [[f32; 4]; 4]) {
    for c in 0..n {
        for r in 0..n {
            cpu.vfpu[matrix_index(reg, n, c, r)] = value[c][r];
        }
    }
}

fn half(bits: u16) -> f32 {
    let sign = ((bits as u32) & 0x8000) << 16;
    let exp = (bits >> 10) & 31;
    let fraction = bits & 1023;
    match exp {
        0 => {
            let x = fraction as f32 * 2.0f32.powi(-24);
            if sign != 0 {
                -x
            } else {
                x
            }
        }
        31 => f32::from_bits(sign | 0x7f80_0000 | ((fraction as u32) << 13)),
        _ => f32::from_bits(sign | (((exp as u32) + 112) << 23) | ((fraction as u32) << 13)),
    }
}

pub(crate) fn execute(cpu: &mut CpuState, word: u32) {
    let op = word >> 26;
    let group = (word >> 23) & 7;
    let n = ((((word >> 15) & 1) << 1) | ((word >> 7) & 1)) as usize + 1;
    let vd = (word & 127) as u8;
    let vs = ((word >> 8) & 127) as u8;
    let vt = ((word >> 16) & 127) as u8;
    if op == 0x37 && group < 6 {
        cpu.vfpu_prefix[(group / 2) as usize] = word & 0xfffff;
        return;
    }
    let s = prefix(read(cpu, vs, n), cpu.vfpu_prefix[0]);
    let t = prefix(read(cpu, vt, n), cpu.vfpu_prefix[1]);
    let mut out = [0.0; 4];
    let mut handled = true;
    match op {
        0x18 => {
            for i in 0..n {
                out[i] = match group {
                    0 => s[i] + t[i],
                    1 => s[i] - t[i],
                    7 => s[i] / t[i],
                    _ => {
                        handled = false;
                        0.0
                    }
                };
            }
            if handled {
                write(cpu, vd, n, out);
            }
        }
        0x19 => match group {
            0 => {
                for i in 0..n {
                    out[i] = s[i] * t[i];
                }
                write(cpu, vd, n, out);
            }
            1 | 4 => {
                out[0] = (0..n)
                    .map(|i| {
                        if group == 4 && i == n - 1 {
                            t[i]
                        } else {
                            s[i] * t[i]
                        }
                    })
                    .sum();
                write(cpu, vd, 1, out);
            }
            2 => {
                let scale = prefix(read(cpu, vt, 1), cpu.vfpu_prefix[1])[0];
                for i in 0..n {
                    out[i] = s[i] * scale;
                }
                write(cpu, vd, n, out);
            }
            5 => {
                out = [s[1] * t[2], s[2] * t[0], s[0] * t[1], 0.0];
                write(cpu, vd, n, out);
            }
            6 => {
                out[0] = s[0] * t[1] - s[1] * t[0];
                write(cpu, vd, 1, out);
            }
            _ => handled = false,
        },
        0x1b => {
            if group == 0 {
                let condition = word & 15;
                let mut cc = 0u8;
                for i in 0..n {
                    let yes = match condition {
                        0 => false,
                        1 => s[i] == t[i],
                        2 => s[i] < t[i],
                        3 => s[i] <= t[i],
                        4 => true,
                        5 => s[i] != t[i],
                        6 => s[i] >= t[i],
                        7 => s[i] > t[i],
                        8 => s[i] == 0.0,
                        9 => s[i].is_nan(),
                        10 => s[i].is_infinite(),
                        11 => !s[i].is_finite(),
                        12 => s[i] != 0.0,
                        13 => !s[i].is_nan(),
                        14 => !s[i].is_infinite(),
                        _ => s[i].is_finite(),
                    };
                    cc |= (yes as u8) << i;
                }
                let mask = (1u8 << n) - 1;
                cpu.vfpu_cc = (cpu.vfpu_cc & !(mask | 0x30))
                    | cc
                    | ((cc != 0) as u8) << 4
                    | ((cc == mask) as u8) << 5;
            } else {
                for i in 0..n {
                    out[i] = match group {
                        2 => s[i].min(t[i]),
                        3 => s[i].max(t[i]),
                        6 => (s[i] >= t[i]) as u8 as f32,
                        7 => (s[i] < t[i]) as u8 as f32,
                        _ => {
                            handled = false;
                            0.0
                        }
                    };
                }
                if handled {
                    write(cpu, vd, n, out);
                }
            }
        }
        0x34 => {
            let category = (word >> 21) & 31;
            let sub = (word >> 16) & 31;
            match category {
                0 => {
                    for i in 0..n {
                        out[i] = match sub {
                            0 => s[i],
                            1 => s[i].abs(),
                            2 => -s[i],
                            3 => (i == (vd as usize & 3)) as u8 as f32,
                            4 => s[i].clamp(0.0, 1.0),
                            5 => s[i].clamp(-1.0, 1.0),
                            6 => 0.0,
                            7 => 1.0,
                            16 => 1.0 / s[i],
                            17 => 1.0 / s[i].sqrt(),
                            18 => (s[i] * std::f32::consts::FRAC_PI_2).sin(),
                            19 => (s[i] * std::f32::consts::FRAC_PI_2).cos(),
                            20 => s[i].exp2(),
                            21 => s[i].log2(),
                            22 => s[i].sqrt(),
                            23 => s[i].asin() / std::f32::consts::FRAC_PI_2,
                            24 => -1.0 / s[i],
                            26 => -(s[i] * std::f32::consts::FRAC_PI_2).sin(),
                            28 => (-s[i]).exp2(),
                            _ => {
                                handled = false;
                                0.0
                            }
                        };
                    }
                    if handled {
                        write(cpu, vd, n, out);
                    }
                }
                3 => {
                    let pi = std::f32::consts::PI;
                    let constants = [
                        0.0,
                        f32::MAX,
                        2.0f32.sqrt(),
                        0.5f32.sqrt(),
                        2.0 / pi.sqrt(),
                        2.0 / pi,
                        1.0 / pi,
                        pi / 4.0,
                        pi / 2.0,
                        pi,
                        std::f32::consts::E,
                        std::f32::consts::LOG2_E,
                        std::f32::consts::LOG10_E,
                        std::f32::consts::LN_2,
                        std::f32::consts::LN_10,
                        2.0 * pi,
                        pi / 6.0,
                        std::f32::consts::LOG10_2,
                        std::f32::consts::LOG2_10,
                        3.0f32.sqrt() / 2.0,
                    ];
                    write(
                        cpu,
                        vd,
                        n,
                        [constants.get(sub as usize).copied().unwrap_or(0.0); 4],
                    );
                }
                2 => {
                    match sub {
                        2 => {
                            out = [s[0] + s[1], s[0] - s[1], s[2] + s[3], s[2] - s[3]];
                        }
                        3 => {
                            out = [s[0] + s[2], s[1] + s[3], s[0] - s[2], s[1] - s[3]];
                        }
                        4 => {
                            for i in 0..n {
                                out[i] = 1.0 - s[i];
                            }
                        }
                        5 => {
                            for i in 0..n.min(2) {
                                out[i * 2] = (1.0 - s[i]).clamp(0.0, 1.0);
                                out[i * 2 + 1] = s[i].clamp(0.0, 1.0);
                            }
                        }
                        6 | 7 => {
                            out[0] =
                                s[..n].iter().sum::<f32>() / if sub == 7 { n as f32 } else { 1.0 };
                        }
                        10 => {
                            for i in 0..n {
                                out[i] = if s[i] == 0.0 { 0.0 } else { s[i].signum() };
                            }
                        }
                        _ => handled = false,
                    }
                    if handled {
                        write(
                            cpu,
                            vd,
                            if matches!(sub, 6 | 7) {
                                1
                            } else if sub == 5 {
                                n.min(2) * 2
                            } else {
                                n
                            },
                            out,
                        );
                    }
                }
                16..=19 => {
                    let scale = 2.0f32.powi(sub as i32);
                    for i in 0..n {
                        let value = s[i] * scale;
                        let rounded = match category {
                            16 => value.round_ties_even(),
                            17 => value.trunc(),
                            18 => value.ceil(),
                            _ => value.floor(),
                        };
                        out[i] = f32::from_bits(
                            (if rounded.is_nan() {
                                i32::MAX
                            } else {
                                rounded as i32
                            }) as u32,
                        );
                    }
                    write(cpu, vd, n, out);
                }
                20 => {
                    for i in 0..n {
                        out[i] = (s[i].to_bits() as i32) as f32 * 2.0f32.powi(-(sub as i32));
                    }
                    write(cpu, vd, n, out);
                }
                21 => {
                    let cc = (word >> 16) & 7;
                    let expected = word & (1 << 19) == 0;
                    let mut result = read(cpu, vd, n);
                    for i in 0..n {
                        let bit = if cc == 6 { i as u32 } else { cc };
                        if bit < 6 && ((cpu.vfpu_cc >> bit) & 1 != 0) == expected {
                            result[i] = s[i];
                        }
                    }
                    write(cpu, vd, n, result);
                }
                _ => handled = false,
            }
        }
        0x37 => {
            let value = if group == 6 {
                word as i16 as f32
            } else {
                half(word as u16)
            };
            write(cpu, vt, 1, [value; 4]);
        }
        0x3c => {
            let category = (word >> 21) & 31;
            let a = matrix(cpu, vs, n);
            let b = matrix(cpu, vt, n);
            let mut result = [[0.0; 4]; 4];
            match category {
                0..=3 => {
                    for c in 0..n {
                        for r in 0..n {
                            result[c][r] = (0..n).map(|k| a[r][k] * b[c][k]).sum();
                        }
                    }
                    write_matrix(cpu, vd, n, result);
                }
                4..=15 => {
                    let side = ((word >> 23) & 3) as usize + 1;
                    let a = matrix(cpu, vs, side);
                    let mut vector = read(cpu, vt, side);
                    if n < side {
                        vector[n..side - 1].fill(0.0);
                        vector[side - 1] = 1.0;
                    }
                    for r in 0..side {
                        out[r] = (0..side).map(|c| a[r][c] * vector[c]).sum();
                    }
                    write(cpu, vd, side, out);
                }
                16..=19 => {
                    let scale = read(cpu, vt, 1)[0];
                    for c in 0..n {
                        for r in 0..n {
                            result[c][r] = a[c][r] * scale;
                        }
                    }
                    write_matrix(cpu, vd, n, result);
                }
                20..=23 => {
                    if n == 3 {
                        out = [
                            s[1] * t[2] - s[2] * t[1],
                            s[2] * t[0] - s[0] * t[2],
                            s[0] * t[1] - s[1] * t[0],
                            0.0,
                        ];
                    } else if n == 4 {
                        out = [
                            s[3] * t[0] + s[0] * t[3] + s[1] * t[2] - s[2] * t[1],
                            s[3] * t[1] - s[0] * t[2] + s[1] * t[3] + s[2] * t[0],
                            s[3] * t[2] + s[0] * t[1] - s[1] * t[0] + s[2] * t[3],
                            s[3] * t[3] - s[0] * t[0] - s[1] * t[1] - s[2] * t[2],
                        ];
                    }
                    write(cpu, vd, n, out);
                }
                28 => {
                    let sub = (word >> 16) & 15;
                    for c in 0..n {
                        for r in 0..n {
                            result[c][r] = match sub {
                                0 => a[c][r],
                                3 => (c == r) as u8 as f32,
                                6 => 0.0,
                                7 => 1.0,
                                _ => {
                                    handled = false;
                                    0.0
                                }
                            };
                        }
                    }
                    if handled {
                        write_matrix(cpu, vd, n, result);
                    }
                }
                29 => {
                    let imm = (word >> 16) & 31;
                    let angle = read(cpu, vs, 1)[0] * std::f32::consts::FRAC_PI_2;
                    let sine = angle.sin() * if imm & 16 != 0 { -1.0 } else { 1.0 };
                    let sin_lane = ((imm >> 2) & 3) as usize;
                    let cos_lane = (imm & 3) as usize;
                    if sin_lane == cos_lane {
                        out.fill(sine);
                    } else {
                        out[sin_lane] = sine;
                    }
                    out[cos_lane] = angle.cos();
                    write(cpu, vd, n, out);
                }
                _ => handled = false,
            }
        }
        _ => handled = false,
    }
    if !handled && cpu.logging_enabled && cpu.hle_logs.len() < 200 {
        cpu.hle_logs.push(format!(
            "[CPU] Unsupported VFPU {word:08x} @ {:08x}",
            cpu.pc
        ));
    }
    cpu.vfpu_prefix = [0xe4, 0xe4, 0];
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn row_vectors_do_not_skip_the_first_column() {
        assert_eq!(indices(32, 4), [0, 4, 8, 12]);
        assert_eq!(&indices(64, 2)[..2], [2, 3]);
        assert_eq!(&indices(64, 3)[..3], [1, 2, 3]);
    }
    #[test]
    fn half_immediates_and_rotation_build_finite_camera_values() {
        let mut cpu = CpuState::new();
        execute(&mut cpu, 0xdf80_3c00); // vfim.s S000, 1.0
        assert_eq!(cpu.vfpu[0], 1.0);
        execute(&mut cpu, 0xf3a4_8084); // vrot.q C010, S000, [c,s,0,0]
        let value = read(&cpu, 4, 4);
        assert!(value[0].abs() < 0.000001);
        assert!((value[1] - 1.0).abs() < 0.000001);
    }
    #[test]
    fn prefix_swizzles_constants_and_masks_are_one_shot() {
        let mut cpu = CpuState::new();
        cpu.vfpu[0..4].copy_from_slice(&[1.0, 2.0, 3.0, 4.0]);
        execute(&mut cpu, 0xdc00_001b); // reverse source lanes
        execute(&mut cpu, 0xde00_0200); // mask lane 1
        execute(&mut cpu, 0xd000_8084); // vmov.q C010, C000
        assert_eq!(read(&cpu, 4, 4), [4.0, 0.0, 2.0, 1.0]);
        assert_eq!(cpu.vfpu_prefix, [0xe4, 0xe4, 0]);
    }
    #[test]
    fn matrix_identity_survives_transposed_destination() {
        let mut cpu = CpuState::new();
        cpu.vfpu.fill(42.0);
        execute(&mut cpu, 0xf383_80a0); // vmidt.q E000
        assert_eq!(
            matrix(&cpu, 0, 4),
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0]
            ]
        );
        assert_eq!(cpu.vfpu[16], 42.0);
    }
    #[test]
    fn matrix_multiply_preserves_scaled_translation() {
        let mut cpu = CpuState::new();
        write_matrix(
            &mut cpu,
            0,
            4,
            [
                [2.0, 0.0, 0.0, 0.0],
                [0.0, 3.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        );
        write_matrix(
            &mut cpu,
            4,
            4,
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [5.0, 7.0, 0.0, 1.0],
            ],
        );
        execute(&mut cpu, 0xf000_8080 | (32 << 8) | (4 << 16) | 8);
        let result = matrix(&cpu, 8, 4);
        assert_eq!(result[3], [10.0, 21.0, 0.0, 1.0]);
        assert_eq!(result[0][0], 2.0);
        assert_eq!(result[1][1], 3.0);
    }
    #[test]
    fn cross_product_builds_an_orthogonal_camera_axis() {
        let mut cpu = CpuState::new();
        write(&mut cpu, 0, 3, [1.0, 0.0, 0.0, 0.0]);
        write(&mut cpu, 4, 3, [0.0, 1.0, 0.0, 0.0]);
        execute(&mut cpu, 0xf280_8000 | (4 << 16) | 8);
        assert_eq!(read(&cpu, 8, 3), [0.0, 0.0, 1.0, 0.0]);
        write(&mut cpu, 0, 3, [2.0, 3.0, 4.0, 0.0]);
        execute(&mut cpu, 0xd046_800c); // vfad.t S030, C000
        assert_eq!(read(&cpu, 12, 1)[0], 9.0);
    }
    #[test]
    fn vcst_indices_match_hardware_constants_and_vcos() {
        let mut cpu = CpuState::new();
        execute(&mut cpu, 0xd061_0000); // vcst.s S000, VFPU_HUGE (1)
        assert_eq!(cpu.vfpu[0], f32::MAX);
        execute(&mut cpu, 0xd065_0020); // vcst.s S100, VFPU_2_PI (5)
        assert!((read(&cpu, 32, 1)[0] - std::f32::consts::FRAC_2_PI).abs() < 1e-6);
        execute(&mut cpu, 0xd066_0001); // vcst.s S001, VFPU_1_PI (6)
        assert!((read(&cpu, 1, 1)[0] - std::f32::consts::FRAC_1_PI).abs() < 1e-6);
        // cot(0.9594445 / 2) used by MHP3rd's perspective builder.
        cpu.vfpu[0] = 0.9594445 * 0.5;
        execute(&mut cpu, 0x6420_0000); // vmul.s S000, S000, S100
        execute(&mut cpu, 0xd013_0001); // vcos.s S001, S000
        execute(&mut cpu, 0xd012_0002); // vsin.s S002, S000
        let cot = read(&cpu, 1, 1)[0] / read(&cpu, 2, 1)[0];
        assert!((cot - 1.9228).abs() < 0.001, "unexpected cot={cot}");
    }
}
