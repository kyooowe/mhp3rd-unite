//! Fast Rust xBRZ pixel-art / painted-texture upscaler (2x, 3x, 4x).
//!
//! Uses perceptual YCbCr + alpha color distance and 2:1 / 1:1 edge detection
//! with clamped borders, flat-region early outs, and rayon row banding for
//! large atlases.

use rayon::prelude::*;

const LUMINANCE_WEIGHT: f32 = 1.0;
const EQ_COLOR_TOLERANCE: f32 = 30.0;
const EQ_COLOR_TOLERANCE_SQ: f32 = EQ_COLOR_TOLERANCE * EQ_COLOR_TOLERANCE;
const DOMINANT_DIRECTION_THRESHOLD: f32 = 3.6;
const STEEP_DIRECTION_THRESHOLD: f32 = 2.2;

#[inline(always)]
fn color_dist(a: u32, b: u32) -> f32 {
    if a == b {
        return 0.0;
    }
    let aa = ((a >> 24) & 0xFF) as f32;
    let ab = ((b >> 24) & 0xFF) as f32;
    if aa == 0.0 && ab == 0.0 {
        return 0.0;
    }
    let ar = (a & 0xFF) as f32;
    let ag = ((a >> 8) & 0xFF) as f32;
    let ablu = ((a >> 16) & 0xFF) as f32;
    let br = (b & 0xFF) as f32;
    let bg = ((b >> 8) & 0xFF) as f32;
    let bblu = ((b >> 16) & 0xFF) as f32;

    let r = ar - br;
    let g = ag - bg;
    let bl = ablu - bblu;

    // Rec. 601 Y'CbCr difference approximation (matching xBRZ perceptual metric).
    let y = 0.299 * r + 0.587 * g + 0.114 * bl;
    let cb = -0.168736 * r - 0.331264 * g + 0.5 * bl;
    let cr = 0.5 * r - 0.418688 * g - 0.081312 * bl;

    let rgb_sq = (LUMINANCE_WEIGHT * y) * (LUMINANCE_WEIGHT * y) + cb * cb + cr * cr;
    // Weight alpha differences strongly so cutout silhouettes stay crisp.
    let da = aa - ab;
    let alpha_weight = (aa.max(ab) / 255.0).max(0.5);
    (alpha_weight * rgb_sq + da * da).sqrt()
}

#[inline(always)]
fn colors_similar(a: u32, b: u32) -> bool {
    if a == b {
        return true;
    }
    let aa = ((a >> 24) & 0xFF) as f32;
    let ab = ((b >> 24) & 0xFF) as f32;
    if aa == 0.0 && ab == 0.0 {
        return true;
    }
    let da = aa - ab;
    let r = (a & 0xFF) as f32 - (b & 0xFF) as f32;
    let g = ((a >> 8) & 0xFF) as f32 - ((b >> 8) & 0xFF) as f32;
    let bl = ((a >> 16) & 0xFF) as f32 - ((b >> 16) & 0xFF) as f32;
    let y = 0.299 * r + 0.587 * g + 0.114 * bl;
    let cb = -0.168736 * r - 0.331264 * g + 0.5 * bl;
    let cr = 0.5 * r - 0.418688 * g - 0.081312 * bl;
    let d_sq = y * y + cb * cb + cr * cr + da * da;
    d_sq < EQ_COLOR_TOLERANCE_SQ
}

/// Alpha-weighted blend of `fg` over `bg` with weight `num / den` (`fg` share).
#[inline(always)]
fn blend(bg: u32, fg: u32, num: u32, den: u32) -> u32 {
    let fg_a = (fg >> 24) & 0xFF;
    let bg_a = (bg >> 24) & 0xFF;
    let w_fg = fg_a * num;
    let w_bg = bg_a * (den - num);
    let total_w = w_fg + w_bg;
    let a = (bg_a * (den - num) + fg_a * num + den / 2) / den;
    if total_w == 0 {
        return (a << 24)
            | ((((bg >> 16) & 0xFF) * (den - num) + ((fg >> 16) & 0xFF) * num + den / 2) / den)
                << 16
            | ((((bg >> 8) & 0xFF) * (den - num) + ((fg >> 8) & 0xFF) * num + den / 2) / den) << 8
            | (((bg & 0xFF) * (den - num) + (fg & 0xFF) * num + den / 2) / den);
    }
    let mix = |shift: u32| {
        let bc = (bg >> shift) & 0xFF;
        let fc = (fg >> shift) & 0xFF;
        (bc * w_bg + fc * w_fg + total_w / 2) / total_w
    };
    (a << 24) | (mix(16) << 16) | (mix(8) << 8) | mix(0)
}

/// 5x5 neighborhood around pixel `e` (row 2, col 2), rotated cleanly for each
/// of the 4 quadrants so all corner blending uses one unified routine.
#[derive(Clone, Copy)]
struct Ker4x4 {
    // Upper-left 4x4 subset shifted for corner (f, h, i):
    //   b  c
    // d e  f f4
    // g h  i i4
    //   h5 i5
    b: u32,
    c: u32,
    d: u32,
    e: u32,
    f: u32,
    g: u32,
    h: u32,
    i: u32,
    f4: u32,
    i4: u32,
    h5: u32,
    i5: u32,
}

#[derive(Clone, Copy)]
enum Corner {
    None,
    Soft,
    Full,
}

#[inline(always)]
fn detect_corner_blend(k: Ker4x4) -> (Corner, bool, bool) {
    // Compare diagonals (e-i vs f-h) across the 4x4 cell to prevent false blending.
    if (k.e == k.f && k.h == k.i) || (k.e == k.h && k.f == k.i) {
        return (Corner::None, false, false);
    }
    let dist_f_g = color_dist(k.f, k.g);
    let dist_f_c = color_dist(k.f, k.c);
    let dist_h_g = color_dist(k.h, k.g);
    let dist_h_c = color_dist(k.h, k.c);
    let dist_e_i = color_dist(k.e, k.i);
    let dist_i_i4 = color_dist(k.i, k.i4);
    let dist_i_i5 = color_dist(k.i, k.i5);
    let dist_h_h5 = color_dist(k.h, k.h5);
    let dist_f_f4 = color_dist(k.f, k.f4);
    let dist_h_i5 = color_dist(k.h, k.i5);
    let dist_f_i4 = color_dist(k.f, k.i4);

    // Classic xBR/xBRZ corner-dominance metric for smoothing the F-H diagonal:
    // - `e_score` is small when F matches H, E continues into C/G, and I
    //   separates from the outer neighborhood (I4/I5).
    // - `fh_score` is large when F/H separate from C/G/I4/I5 and E differs from I.
    let e_score = color_dist(k.e, k.c)
        + color_dist(k.e, k.g)
        + dist_i_i4
        + dist_i_i5
        + 4.0 * color_dist(k.f, k.h);
    let fh_score = dist_h_g + dist_h_i5 + dist_f_c + dist_f_i4 + 4.0 * dist_e_i;

    if e_score >= fh_score {
        return (Corner::None, false, false);
    }
    let diff = fh_score - e_score;
    let dominant = diff > DOMINANT_DIRECTION_THRESHOLD * 30.0;
    let shallow_dist = dist_f_g;
    let steep_dist = dist_h_c;

    let do_line_blend = if !colors_similar(k.e, k.g)
        && !colors_similar(k.e, k.c)
        && !colors_similar(k.f, k.i4)
        && !colors_similar(k.h, k.i5)
    {
        dominant || diff > 30.0
    } else if colors_similar(k.f, k.h) && !colors_similar(k.e, k.f) {
        true
    } else if colors_similar(k.e, k.i) {
        false
    } else {
        dominant || (dist_f_f4 > 0.0 && dist_h_h5 > 0.0)
    };

    let have_shallow = STEEP_DIRECTION_THRESHOLD * shallow_dist <= steep_dist
        && k.e != k.g
        && k.d != k.g;
    let have_steep = STEEP_DIRECTION_THRESHOLD * steep_dist <= shallow_dist
        && k.e != k.c
        && k.b != k.c;

    let kind = if do_line_blend {
        Corner::Full
    } else {
        Corner::Soft
    };
    (kind, have_shallow, have_steep)
}

#[inline(always)]
fn pick_blend_color(k: Ker4x4) -> u32 {
    if color_dist(k.e, k.f) <= color_dist(k.e, k.h) {
        k.f
    } else {
        k.h
    }
}

#[inline(always)]
fn sample(src: &[u32], w: usize, h: usize, x: isize, y: isize) -> u32 {
    let cx = x.clamp(0, w as isize - 1) as usize;
    let cy = y.clamp(0, h as isize - 1) as usize;
    src[cy * w + cx]
}

#[inline(always)]
fn process_pixel<const N: usize>(
    src: &[u32],
    w: usize,
    h: usize,
    x: usize,
    y: usize,
    out: &mut [u32],
    out_stride: usize,
) {
    let xi = x as isize;
    let yi = y as isize;
    let e = src[y * w + x];
    let b = sample(src, w, h, xi, yi - 1);
    let d = sample(src, w, h, xi - 1, yi);
    let f = sample(src, w, h, xi + 1, yi);
    let hp = sample(src, w, h, xi, yi + 1);

    // Fast path: flat pixels (UI fills, skies, solid armor plates).
    if e == b && e == d && e == f && e == hp {
        for sy in 0..N {
            let row = sy * out_stride;
            out[row..row + N].fill(e);
        }
        return;
    }

    // Initialize output block to center pixel.
    for sy in 0..N {
        let row = sy * out_stride;
        out[row..row + N].fill(e);
    }

    let a = sample(src, w, h, xi - 1, yi - 1);
    let c = sample(src, w, h, xi + 1, yi - 1);
    let g = sample(src, w, h, xi - 1, yi + 1);
    let i = sample(src, w, h, xi + 1, yi + 1);

    let a1 = sample(src, w, h, xi - 1, yi - 2);
    let b1 = sample(src, w, h, xi, yi - 2);
    let c1 = sample(src, w, h, xi + 1, yi - 2);
    let a0 = sample(src, w, h, xi - 2, yi - 1);
    let d0 = sample(src, w, h, xi - 2, yi);
    let g0 = sample(src, w, h, xi - 2, yi + 1);
    let c4 = sample(src, w, h, xi + 2, yi - 1);
    let f4 = sample(src, w, h, xi + 2, yi);
    let i4 = sample(src, w, h, xi + 2, yi + 1);
    let g5 = sample(src, w, h, xi - 1, yi + 2);
    let h5 = sample(src, w, h, xi, yi + 2);
    let i5 = sample(src, w, h, xi + 1, yi + 2);

    // 4 rotated quadrants targeting BR, TR, TL, BL corners of the NxN block.
    let corners = [
        // Bottom-right (0 deg)
        Ker4x4 { b, c, d, e, f, g, h: hp, i, f4, i4, h5, i5 },
        // Top-right (90 deg CCW)
        Ker4x4 { b: d, c: a, d: hp, e, f: b, g: i, h: f, i: c, f4: b1, i4: c1, h5: f4, i5: c4 },
        // Top-left (180 deg)
        Ker4x4 { b: hp, c: g, d: f, e, f: d, g: c, h: b, i: a, f4: d0, i4: a0, h5: b1, i5: a1 },
        // Bottom-left (270 deg CCW)
        Ker4x4 { b: f, c: i, d: b, e, f: hp, g: a, h: d, i: g, f4: h5, i4: g5, h5: d0, i5: g0 },
    ];

    for (rot, k) in corners.into_iter().enumerate() {
        let (kind, shallow, steep) = detect_corner_blend(k);
        if matches!(kind, Corner::None) {
            continue;
        }
        let col = pick_blend_color(k);
        let write = |out: &mut [u32], lx: usize, ly: usize, c: u32| {
            let (ox, oy) = match rot {
                0 => (lx, ly),
                1 => (ly, N - 1 - lx),
                2 => (N - 1 - lx, N - 1 - ly),
                _ => (N - 1 - ly, lx),
            };
            out[oy * out_stride + ox] = c;
        };
        match (N, kind) {
            (2, Corner::Soft) => {
                write(out, 1, 1, blend(out[rot_idx(rot, 1, 1, 2, out_stride)], col, 1, 2));
            }
            (2, Corner::Full) => {
                let c7 = blend(k.e, col, 3, 4);
                let c1 = blend(k.e, col, 1, 4);
                write(out, 1, 1, c7);
                if shallow {
                    write(out, 0, 1, c1);
                }
                if steep {
                    write(out, 1, 0, c1);
                }
            }
            (3, Corner::Soft) => {
                write(out, 2, 2, blend(k.e, col, 1, 2));
            }
            (3, Corner::Full) => {
                write(out, 2, 2, col);
                if shallow && steep {
                    write(out, 1, 2, blend(k.e, col, 3, 4));
                    write(out, 2, 1, blend(k.e, col, 3, 4));
                    write(out, 0, 2, blend(k.e, col, 1, 4));
                    write(out, 2, 0, blend(k.e, col, 1, 4));
                } else if shallow {
                    write(out, 1, 2, col);
                    write(out, 0, 2, blend(k.e, col, 3, 4));
                    write(out, 2, 1, blend(k.e, col, 3, 4));
                    write(out, 1, 1, blend(k.e, col, 1, 4));
                } else if steep {
                    write(out, 2, 1, col);
                    write(out, 2, 0, blend(k.e, col, 3, 4));
                    write(out, 1, 2, blend(k.e, col, 3, 4));
                    write(out, 1, 1, blend(k.e, col, 1, 4));
                } else {
                    write(out, 1, 2, blend(k.e, col, 1, 4));
                    write(out, 2, 1, blend(k.e, col, 1, 4));
                }
            }
            (4, Corner::Soft) => {
                write(out, 3, 3, blend(k.e, col, 1, 2));
                write(out, 2, 3, blend(k.e, col, 1, 8));
                write(out, 3, 2, blend(k.e, col, 1, 8));
            }
            (4, Corner::Full) => {
                write(out, 3, 3, col);
                if shallow && steep {
                    write(out, 2, 3, col);
                    write(out, 3, 2, col);
                    write(out, 1, 3, blend(k.e, col, 3, 4));
                    write(out, 3, 1, blend(k.e, col, 3, 4));
                    write(out, 2, 2, blend(k.e, col, 3, 4));
                    write(out, 0, 3, blend(k.e, col, 1, 4));
                    write(out, 3, 0, blend(k.e, col, 1, 4));
                } else if shallow {
                    write(out, 2, 3, col);
                    write(out, 1, 3, col);
                    write(out, 0, 3, blend(k.e, col, 3, 4));
                    write(out, 3, 2, col);
                    write(out, 2, 2, blend(k.e, col, 3, 4));
                    write(out, 1, 2, blend(k.e, col, 1, 4));
                    write(out, 3, 1, blend(k.e, col, 1, 4));
                } else if steep {
                    write(out, 3, 2, col);
                    write(out, 3, 1, col);
                    write(out, 3, 0, blend(k.e, col, 3, 4));
                    write(out, 2, 3, col);
                    write(out, 2, 2, blend(k.e, col, 3, 4));
                    write(out, 2, 1, blend(k.e, col, 1, 4));
                    write(out, 1, 3, blend(k.e, col, 1, 4));
                } else {
                    write(out, 2, 3, blend(k.e, col, 3, 4));
                    write(out, 3, 2, blend(k.e, col, 3, 4));
                    write(out, 1, 3, blend(k.e, col, 1, 4));
                    write(out, 3, 1, blend(k.e, col, 1, 4));
                    write(out, 2, 2, blend(k.e, col, 1, 4));
                }
            }
            _ => {}
        }
    }
}

#[inline(always)]
fn rot_idx(rot: usize, lx: usize, ly: usize, n: usize, out_stride: usize) -> usize {
    let (ox, oy) = match rot {
        0 => (lx, ly),
        1 => (ly, n - 1 - lx),
        2 => (n - 1 - lx, n - 1 - ly),
        _ => (n - 1 - ly, lx),
    };
    oy * out_stride + ox
}

fn scale_const<const N: usize>(src: &[u32], w: usize, h: usize) -> Vec<u32> {
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let out_w = w * N;
    let out_h = h * N;
    let mut dst = vec![0u32; out_w * out_h];
    let band_rows = N * out_w;
    if w * h >= 128 * 128 {
        dst.par_chunks_mut(band_rows)
            .enumerate()
            .for_each(|(y, band)| {
                for x in 0..w {
                    process_pixel::<N>(src, w, h, x, y, &mut band[x * N..], out_w);
                }
            });
    } else {
        for (y, band) in dst.chunks_exact_mut(band_rows).enumerate() {
            for x in 0..w {
                process_pixel::<N>(src, w, h, x, y, &mut band[x * N..], out_w);
            }
        }
    }
    dst
}

/// Upscale a packed RGBA `u32` texture (`0xAABBGGRR`) by `scale` (2, 3, or 4).
pub(super) fn scale_rgba(src: &[u32], w: usize, h: usize, scale: u32) -> (usize, usize, Vec<u32>) {
    match scale {
        2 => (w * 2, h * 2, scale_const::<2>(src, w, h)),
        3 => (w * 3, h * 3, scale_const::<3>(src, w, h)),
        4 => (w * 4, h * 4, scale_const::<4>(src, w, h)),
        _ => (w, h, src.to_vec()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xbrz_preserves_solid_and_transparent_textures() {
        for scale in [2, 3, 4] {
            let src = vec![0xFF33_6699u32; 8 * 8];
            let (ow, oh, out) = scale_rgba(&src, 8, 8, scale);
            assert_eq!((ow, oh), (8 * scale as usize, 8 * scale as usize));
            assert!(out.iter().all(|&p| p == 0xFF33_6699));
        }
    }

    #[test]
    fn xbrz_smooths_diagonal_edges_without_breaking_alpha() {
        let mut src = vec![0x0000_0000u32; 6 * 6];
        for y in 0..6 {
            for x in 0..=y {
                src[y * 6 + x] = 0xFFFF_FFFF;
            }
        }
        for scale in [2, 3, 4] {
            let (ow, oh, out) = scale_rgba(&src, 6, 6, scale);
            assert_eq!(out.len(), ow * oh);
            // Smooth diagonal corner should introduce blended intermediate values.
            assert!(out.iter().any(|&p| {
                let a = (p >> 24) & 0xFF;
                a > 0 && a < 255
            }), "xBRZ {scale}x should smooth diagonal alpha edge");
        }
    }
}
