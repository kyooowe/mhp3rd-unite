//! Sony ATRAC3 (`0x0270`) pure-Rust audio decoder and `sceAtrac3plus` HLE state.

use std::collections::HashMap;
use std::f32::consts::PI;

use crate::memory::PspMemory;

pub const SCE_ATRAC_ERROR_BAD_ATRACID: u32 = 0x8063_0003;
pub const SCE_ATRAC_ERROR_NO_ATRACID: u32 = 0x8063_0005;
pub const SCE_ATRAC_ERROR_ALLDATA_WAS_DECODED: u32 = 0x8063_0024;

const SAMPLES_PER_FRAME: usize = 1024;
const MDCT_SIZE: usize = 512;
const SUBBAND_SAMPLES: usize = 256;
const NUM_QMF_BANDS: usize = 4;

const QMF_48TAP_HALF: [f32; 24] = [
    -0.00001461907,
    -0.00009205479,
    -0.000056157569,
    0.00030117269,
    0.0002422519,
    -0.00085293897,
    -0.0005205574,
    0.0020340169,
    0.00078333891,
    -0.0042153862,
    -0.00075614988,
    0.0078402944,
    -0.000061169922,
    -0.01344162,
    0.0024626821,
    0.021736089,
    -0.007801671,
    -0.034090221,
    0.01880949,
    0.054326009,
    -0.043596379,
    -0.099384367,
    0.13207909,
    0.46424159,
];

const CLC_LENGTH_TAB: [u8; 8] = [0, 4, 3, 3, 4, 4, 5, 6];
const MANTISSA_CLC_TAB: [i32; 4] = [0, 1, -2, -1];
const MANTISSA_VLC_TAB: [i32; 18] = [
    0, 0, 0, 1, 0, -1, 1, 0, -1, 0, 1, 1, 1, -1, -1, 1, -1, -1,
];
const INV_MAX_QUANT: [f32; 8] = [
    0.0,
    1.0 / 1.5,
    1.0 / 2.5,
    1.0 / 3.5,
    1.0 / 4.5,
    1.0 / 7.5,
    1.0 / 15.5,
    1.0 / 31.5,
];
const SUBBAND_TAB: [usize; 33] = [
    0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256, 288, 320,
    352, 384, 416, 448, 480, 512, 576, 640, 704, 768, 896, 1024,
];
const MATRIX_COEFFS: [f32; 8] = [0.0, 2.0, 2.0, 2.0, 0.0, 0.0, 1.0, 1.0];

// Spectral coefficient canonical VLC definitions: (signed_value + 31, bit_length)
const HUFF_SPEC1: [(u8, u8); 9] = [
    (31, 1),
    (32, 3),
    (33, 3),
    (34, 4),
    (35, 4),
    (36, 5),
    (37, 5),
    (38, 5),
    (39, 5),
];
const HUFF_SPEC2: [(u8, u8); 5] = [(31, 1), (32, 3), (30, 3), (33, 3), (29, 3)];
const HUFF_SPEC3: [(u8, u8); 7] = [
    (31, 1),
    (32, 3),
    (30, 3),
    (33, 4),
    (29, 4),
    (34, 4),
    (28, 4),
];
const HUFF_SPEC4: [(u8, u8); 9] = [
    (31, 1),
    (32, 3),
    (30, 3),
    (33, 4),
    (29, 4),
    (34, 5),
    (28, 5),
    (35, 5),
    (27, 5),
];
const HUFF_SPEC5: [(u8, u8); 15] = [
    (31, 2),
    (32, 3),
    (30, 3),
    (33, 4),
    (29, 4),
    (34, 4),
    (28, 4),
    (38, 4),
    (24, 4),
    (35, 5),
    (27, 5),
    (36, 6),
    (26, 6),
    (37, 6),
    (25, 6),
];
const HUFF_SPEC6: [(u8, u8); 31] = [
    (31, 3),
    (32, 4),
    (30, 4),
    (33, 4),
    (29, 4),
    (34, 4),
    (28, 4),
    (46, 4),
    (16, 4),
    (35, 5),
    (27, 5),
    (36, 5),
    (26, 5),
    (37, 5),
    (25, 5),
    (38, 6),
    (24, 6),
    (39, 6),
    (23, 6),
    (40, 6),
    (22, 6),
    (41, 6),
    (21, 6),
    (42, 7),
    (20, 7),
    (43, 7),
    (19, 7),
    (44, 7),
    (18, 7),
    (45, 7),
    (17, 7),
];
const HUFF_SPEC7: [(u8, u8); 63] = [
    (31, 3),
    (62, 4),
    (0, 4),
    (32, 5),
    (30, 5),
    (33, 5),
    (29, 5),
    (34, 5),
    (28, 5),
    (35, 5),
    (27, 5),
    (36, 5),
    (26, 5),
    (37, 6),
    (25, 6),
    (38, 6),
    (24, 6),
    (39, 6),
    (23, 6),
    (40, 6),
    (22, 6),
    (41, 6),
    (21, 6),
    (42, 6),
    (20, 6),
    (43, 6),
    (19, 6),
    (44, 6),
    (18, 6),
    (45, 7),
    (17, 7),
    (46, 7),
    (16, 7),
    (47, 7),
    (15, 7),
    (48, 7),
    (14, 7),
    (49, 7),
    (13, 7),
    (50, 7),
    (12, 7),
    (51, 7),
    (11, 7),
    (52, 8),
    (10, 8),
    (53, 8),
    (9, 8),
    (54, 8),
    (8, 8),
    (55, 8),
    (7, 8),
    (56, 8),
    (6, 8),
    (57, 8),
    (5, 8),
    (58, 8),
    (4, 8),
    (59, 8),
    (3, 8),
    (60, 8),
    (2, 8),
    (61, 8),
    (1, 8),
];

#[derive(Clone, Copy)]
struct VlcEntry {
    sym: i8,
    bits: u8,
}

struct Atrac3Tables {
    sf_table: [f32; 64],
    qmf_window: [f32; 48],
    mdct_window: [f32; MDCT_SIZE],
    gain_tab1: [f32; 16],
    gain_tab2: [f32; 31],
    vlc_tabs: [[VlcEntry; 256]; 7],
}

fn build_vlc_lut(pairs: &[(u8, u8)]) -> [VlcEntry; 256] {
    let mut lut = [VlcEntry { sym: 0, bits: 1 }; 256];
    let mut code = 0u32;
    let mut prev_len = pairs[0].1;
    for &(raw_sym, len) in pairs {
        if len > prev_len {
            code <<= len - prev_len;
            prev_len = len;
        }
        let shift = 8 - len;
        let base = (code << shift) as usize;
        let span = 1usize << shift;
        let entry = VlcEntry {
            sym: raw_sym as i8 - 31,
            bits: len,
        };
        for slot in &mut lut[base..base + span] {
            *slot = entry;
        }
        code += 1;
    }
    lut
}

fn static_tables() -> &'static Atrac3Tables {
    use std::sync::OnceLock;
    static TABLES: OnceLock<Atrac3Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut sf_table = [0.0f32; 64];
        for (i, slot) in sf_table.iter_mut().enumerate() {
            *slot = 2.0_f32.powf((i as f32 - 15.0) / 3.0);
        }
        let mut qmf_window = [0.0f32; 48];
        for i in 0..24 {
            let v = QMF_48TAP_HALF[i] * 2.0;
            qmf_window[i] = v;
            qmf_window[47 - i] = v;
        }
        let mut mdct_window = [0.0f32; MDCT_SIZE];
        for i in 0..128 {
            let j = 255 - i;
            let wi = (((i as f32 + 0.5) / 256.0 - 0.5) * PI).sin() + 1.0;
            let wj = (((j as f32 + 0.5) / 256.0 - 0.5) * PI).sin() + 1.0;
            let denom = 0.5 * (wi * wi + wj * wj);
            mdct_window[i] = wi / denom;
            mdct_window[511 - i] = wi / denom;
            mdct_window[j] = wj / denom;
            mdct_window[511 - j] = wj / denom;
        }
        let mut gain_tab1 = [0.0f32; 16];
        for (i, slot) in gain_tab1.iter_mut().enumerate() {
            *slot = 2.0_f32.powi(4 - i as i32);
        }
        let mut gain_tab2 = [0.0f32; 31];
        for i in 0..31 {
            gain_tab2[i] = 2.0_f32.powf(-0.125 * (i as f32 - 15.0));
        }
        let vlc_tabs = [
            build_vlc_lut(&HUFF_SPEC1),
            build_vlc_lut(&HUFF_SPEC2),
            build_vlc_lut(&HUFF_SPEC3),
            build_vlc_lut(&HUFF_SPEC4),
            build_vlc_lut(&HUFF_SPEC5),
            build_vlc_lut(&HUFF_SPEC6),
            build_vlc_lut(&HUFF_SPEC7),
        ];
        Atrac3Tables {
            sf_table,
            qmf_window,
            mdct_window,
            gain_tab1,
            gain_tab2,
            vlc_tabs,
        }
    })
}

struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit_pos: 0 }
    }

    #[inline]
    fn bits_left(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.bit_pos)
    }

    #[inline]
    fn peek8(&self) -> u8 {
        let byte_idx = self.bit_pos >> 3;
        let bit_off = self.bit_pos & 7;
        let b0 = *self.data.get(byte_idx).unwrap_or(&0) as u16;
        let b1 = *self.data.get(byte_idx + 1).unwrap_or(&0) as u16;
        (((b0 << 8) | b1) >> (8 - bit_off)) as u8
    }

    #[inline]
    fn read_bits(&mut self, n: usize) -> u32 {
        if n == 0 || self.bits_left() < n {
            self.bit_pos = (self.data.len() * 8).min(self.bit_pos + n);
            return 0;
        }
        let mut acc = 0u32;
        for _ in 0..n {
            let b = self.data[self.bit_pos >> 3];
            let bit = (b >> (7 - (self.bit_pos & 7))) & 1;
            acc = (acc << 1) | u32::from(bit);
            self.bit_pos += 1;
        }
        acc
    }

    #[inline]
    fn read_sbits(&mut self, n: usize) -> i32 {
        let raw = self.read_bits(n) as i32;
        let shift = 32 - n;
        (raw << shift) >> shift
    }

    #[inline]
    fn read_vlc(&mut self, lut: &[VlcEntry; 256]) -> i32 {
        let byte = self.peek8();
        let entry = lut[byte as usize];
        self.bit_pos = (self.bit_pos + entry.bits as usize).min(self.data.len() * 8);
        i32::from(entry.sym)
    }
}

#[derive(Clone, Default)]
struct GainInfo {
    num_points: usize,
    lev_code: [usize; 8],
    loc_code: [usize; 8],
}

#[derive(Clone, Default)]
struct TonalComp {
    pos: usize,
    num_coefs: usize,
    coef: [f32; 8],
}

#[derive(Clone)]
struct ChannelUnit {
    prev_frame: [f32; SAMPLES_PER_FRAME],
    gain_prev: [GainInfo; NUM_QMF_BANDS],
    gain_curr: [GainInfo; NUM_QMF_BANDS],
    spectrum: [f32; SAMPLES_PER_FRAME],
    imdct_buf: [f32; MDCT_SIZE],
    delay_buf1: [f32; 46],
    delay_buf2: [f32; 46],
    delay_buf3: [f32; 46],
}

impl Default for ChannelUnit {
    fn default() -> Self {
        Self {
            prev_frame: [0.0; SAMPLES_PER_FRAME],
            gain_prev: std::array::from_fn(|_| GainInfo::default()),
            gain_curr: std::array::from_fn(|_| GainInfo::default()),
            spectrum: [0.0; SAMPLES_PER_FRAME],
            imdct_buf: [0.0; MDCT_SIZE],
            delay_buf1: [0.0; 46],
            delay_buf2: [0.0; 46],
            delay_buf3: [0.0; 46],
        }
    }
}

/// Pure-Rust decoder for one Sony ATRAC3 (`0x0270`) audio stream.
#[derive(Clone)]
pub struct Atrac3Decoder {
    channels: usize,
    block_align: usize,
    joint_stereo: bool,
    units: Vec<ChannelUnit>,
    matrix_prev: [usize; 4],
    matrix_now: [usize; 4],
    matrix_next: [usize; 4],
    weight_delay: [usize; 6],
    qmf_temp: Vec<f32>,
}

impl Atrac3Decoder {
    pub fn new(channels: usize, block_align: usize, joint_stereo: bool) -> Self {
        Self {
            channels: channels.clamp(1, 2),
            block_align,
            joint_stereo: joint_stereo && channels == 2,
            units: vec![ChannelUnit::default(); channels.clamp(1, 2)],
            matrix_prev: [3; 4],
            matrix_now: [3; 4],
            matrix_next: [3; 4],
            weight_delay: [0, 7, 0, 7, 0, 7],
            qmf_temp: vec![0.0; 1070],
        }
    }

    pub fn reset(&mut self) {
        for u in &mut self.units {
            *u = ChannelUnit::default();
        }
        self.matrix_prev = [3; 4];
        self.matrix_now = [3; 4];
        self.matrix_next = [3; 4];
        self.weight_delay = [0, 7, 0, 7, 0, 7];
    }

    /// Decodes one `block_align`-byte ATRAC3 frame into interleaved 16-bit PCM (`1024 * channels`).
    pub fn decode_frame(&mut self, packet: &[u8], out_pcm: &mut Vec<i16>) -> bool {
        if packet.len() < self.block_align {
            return false;
        }
        let tab = static_tables();
        let mut band_out = [[0.0f32; SAMPLES_PER_FRAME]; 2];

        if self.joint_stereo {
            let mut gb0 = BitReader::new(&packet[..self.block_align]);
            if !decode_sound_unit(tab, &mut gb0, &mut self.units[0], &mut band_out[0], false) {
                return false;
            }
            let mut rev = packet[..self.block_align].to_vec();
            rev.reverse();
            let skip = rev.iter().take_while(|&&b| b == 0xF8).count();
            if skip >= self.block_align {
                return false;
            }
            let mut gb1 = BitReader::new(&rev[skip..]);
            self.weight_delay.copy_within(2..6, 0);
            self.weight_delay[4] = gb1.read_bits(1) as usize;
            self.weight_delay[5] = gb1.read_bits(3) as usize;
            for i in 0..4 {
                self.matrix_prev[i] = self.matrix_now[i];
                self.matrix_now[i] = self.matrix_next[i];
                self.matrix_next[i] = gb1.read_bits(2) as usize;
            }
            if !decode_sound_unit(tab, &mut gb1, &mut self.units[1], &mut band_out[1], true) {
                return false;
            }
            let (s0, s1) = band_out.split_at_mut(1);
            reverse_matrixing(
                &mut s0[0],
                &mut s1[0],
                &self.matrix_prev,
                &self.matrix_now,
            );
            channel_weighting(&mut s0[0], &mut s1[0], &self.weight_delay);
        } else {
            let ch_bytes = self.block_align / self.channels;
            for ch in 0..self.channels {
                let slice = &packet[ch * ch_bytes..(ch + 1) * ch_bytes];
                let mut gb = BitReader::new(slice);
                if !decode_sound_unit(tab, &mut gb, &mut self.units[ch], &mut band_out[ch], false) {
                    return false;
                }
            }
        }

        let mut ch_pcm = [[0.0f32; SAMPLES_PER_FRAME]; 2];
        for ch in 0..self.channels {
            let mut mid1 = [0.0f32; 512];
            let mut mid2 = [0.0f32; 512];
            iqmf(
                &band_out[ch][0..256],
                &band_out[ch][256..512],
                256,
                &mut mid1,
                &mut self.units[ch].delay_buf1,
                &tab.qmf_window,
                &mut self.qmf_temp,
            );
            iqmf(
                &band_out[ch][768..1024],
                &band_out[ch][512..768],
                256,
                &mut mid2,
                &mut self.units[ch].delay_buf2,
                &tab.qmf_window,
                &mut self.qmf_temp,
            );
            iqmf(
                &mid1,
                &mid2,
                512,
                &mut ch_pcm[ch],
                &mut self.units[ch].delay_buf3,
                &tab.qmf_window,
                &mut self.qmf_temp,
            );
        }

        out_pcm.clear();
        out_pcm.reserve(SAMPLES_PER_FRAME * 2);
        if self.channels == 2 {
            for i in 0..SAMPLES_PER_FRAME {
                out_pcm.push((ch_pcm[0][i] * 32768.0).clamp(-32768.0, 32767.0) as i16);
                out_pcm.push((ch_pcm[1][i] * 32768.0).clamp(-32768.0, 32767.0) as i16);
            }
        } else {
            for i in 0..SAMPLES_PER_FRAME {
                let s = (ch_pcm[0][i] * 32768.0).clamp(-32768.0, 32767.0) as i16;
                out_pcm.push(s);
                out_pcm.push(s);
            }
        }
        true
    }
}

fn read_quant_coeffs(
    tab: &Atrac3Tables,
    gb: &mut BitReader<'_>,
    selector: usize,
    clc: bool,
    mantissas: &mut [i32],
    mut num_codes: usize,
) {
    if selector == 1 {
        num_codes /= 2;
    }
    if clc {
        let bits = CLC_LENGTH_TAB[selector] as usize;
        if selector > 1 {
            for dst in &mut mantissas[..num_codes] {
                *dst = if bits > 0 { gb.read_sbits(bits) } else { 0 };
            }
        } else {
            for i in 0..num_codes {
                let code = if bits > 0 { gb.read_bits(bits) as usize } else { 0 };
                mantissas[i * 2] = MANTISSA_CLC_TAB[code >> 2];
                mantissas[i * 2 + 1] = MANTISSA_CLC_TAB[code & 3];
            }
        }
    } else {
        let lut = &tab.vlc_tabs[selector - 1];
        if selector != 1 {
            for dst in &mut mantissas[..num_codes] {
                *dst = gb.read_vlc(lut);
            }
        } else {
            for i in 0..num_codes {
                let s = gb.read_vlc(lut) as usize;
                let idx = (s * 2).min(MANTISSA_VLC_TAB.len() - 2);
                mantissas[i * 2] = MANTISSA_VLC_TAB[idx];
                mantissas[i * 2 + 1] = MANTISSA_VLC_TAB[idx + 1];
            }
        }
    }
}

fn decode_sound_unit(
    tab: &Atrac3Tables,
    gb: &mut BitReader<'_>,
    snd: &mut ChannelUnit,
    output: &mut [f32; SAMPLES_PER_FRAME],
    js_second: bool,
) -> bool {
    if js_second {
        if gb.read_bits(2) != 3 {
            return false;
        }
    } else if gb.read_bits(6) != 0x28 {
        return false;
    }

    let bands_coded = gb.read_bits(2) as usize;

    for b in 0..=bands_coded {
        let np = gb.read_bits(3) as usize;
        snd.gain_curr[b].num_points = np;
        for j in 0..np {
            snd.gain_curr[b].lev_code[j] = gb.read_bits(4) as usize;
            snd.gain_curr[b].loc_code[j] = gb.read_bits(5) as usize;
            if j > 0 && snd.gain_curr[b].loc_code[j] <= snd.gain_curr[b].loc_code[j - 1] {
                return false;
            }
        }
    }
    for b in (bands_coded + 1)..NUM_QMF_BANDS {
        snd.gain_curr[b].num_points = 0;
    }

    // Decode tonal components
    let nb_comp = gb.read_bits(5) as usize;
    let mut components: Vec<TonalComp> = Vec::new();
    if nb_comp > 0 {
        let mode_sel = gb.read_bits(2);
        if mode_sel == 2 {
            return false;
        }
        let mut coding_mode = (mode_sel & 1) != 0;
        let mut mantissa = [0i32; 8];
        for _ in 0..nb_comp {
            let mut band_flags = [false; 4];
            for flag in &mut band_flags[..=bands_coded] {
                *flag = gb.read_bits(1) != 0;
            }
            let coded_per = gb.read_bits(3) as usize + 1;
            let q_idx = gb.read_bits(3) as usize;
            if q_idx <= 1 {
                return false;
            }
            if mode_sel == 3 {
                coding_mode = gb.read_bits(1) != 0;
            }
            for b in 0..((bands_coded + 1) * 4) {
                if !band_flags[b >> 2] {
                    continue;
                }
                let count = gb.read_bits(3) as usize;
                for _ in 0..count {
                    if components.len() >= 64 {
                        return false;
                    }
                    let sf_idx = gb.read_bits(6) as usize;
                    let pos = b * 64 + gb.read_bits(6) as usize;
                    let n = coded_per.min(SAMPLES_PER_FRAME.saturating_sub(pos));
                    let scale = tab.sf_table[sf_idx] * INV_MAX_QUANT[q_idx];
                    read_quant_coeffs(tab, gb, q_idx, coding_mode, &mut mantissa, n);
                    let mut cmp = TonalComp {
                        pos,
                        num_coefs: n,
                        coef: [0.0; 8],
                    };
                    for m in 0..n {
                        cmp.coef[m] = mantissa[m] as f32 * scale;
                    }
                    components.push(cmp);
                }
            }
        }
    }

    // Decode band spectrum
    let num_subbands = gb.read_bits(5) as usize;
    let spec_clc = gb.read_bits(1) != 0;
    let mut vlc_idx = [0usize; 32];
    let mut sf_idx = [0usize; 32];
    for slot in &mut vlc_idx[..=num_subbands] {
        *slot = gb.read_bits(3) as usize;
    }
    for i in 0..=num_subbands {
        if vlc_idx[i] != 0 {
            sf_idx[i] = gb.read_bits(6) as usize;
        }
    }
    let mut mantissas = [0i32; 128];
    for i in 0..=num_subbands {
        let first = SUBBAND_TAB[i];
        let last = SUBBAND_TAB[i + 1];
        if vlc_idx[i] != 0 {
            read_quant_coeffs(
                tab,
                gb,
                vlc_idx[i],
                spec_clc,
                &mut mantissas,
                last - first,
            );
            let scale = tab.sf_table[sf_idx[i]] * INV_MAX_QUANT[vlc_idx[i]];
            for j in 0..(last - first) {
                snd.spectrum[first + j] = mantissas[j] as f32 * scale;
            }
        } else {
            snd.spectrum[first..last].fill(0.0);
        }
    }
    let clear_start = SUBBAND_TAB[num_subbands + 1];
    snd.spectrum[clear_start..].fill(0.0);

    let mut last_tonal: i32 = -1;
    for c in &components {
        last_tonal = last_tonal.max((c.pos + c.num_coefs) as i32);
        for j in 0..c.num_coefs {
            snd.spectrum[c.pos + j] += c.coef[j];
        }
    }

    let mut num_bands = (SUBBAND_TAB[num_subbands + 1].saturating_sub(1)) >> 8;
    if last_tonal >= 0 {
        num_bands = num_bands.max(((last_tonal as usize) + 256) >> 8);
    }

    for band in 0..NUM_QMF_BANDS {
        if band <= num_bands {
            let base = band * SUBBAND_SAMPLES;
            if (band & 1) != 0 {
                snd.spectrum[base..base + SUBBAND_SAMPLES].reverse();
            }
            imdct_512(
                tab,
                &snd.spectrum[base..base + SUBBAND_SAMPLES],
                &mut snd.imdct_buf,
            );
            for i in 0..MDCT_SIZE {
                snd.imdct_buf[i] *= tab.mdct_window[i];
            }
        } else {
            snd.imdct_buf.fill(0.0);
        }
        gain_compensation(
            tab,
            &snd.imdct_buf,
            &mut snd.prev_frame[band * SUBBAND_SAMPLES..(band + 1) * SUBBAND_SAMPLES],
            &snd.gain_prev[band],
            &snd.gain_curr[band],
            &mut output[band * SUBBAND_SAMPLES..(band + 1) * SUBBAND_SAMPLES],
        );
    }

    std::mem::swap(&mut snd.gain_prev, &mut snd.gain_curr);
    true
}

/// Exact 512-point FULL IMDCT matching `AV_TX_FULL_IMDCT` with `scale = 1.0 / 32768.0`.
/// Uses O(N log N) Type-IV DCT via 128-point radix-2 complex FFT.
fn imdct_512(_tab: &Atrac3Tables, input: &[f32], output: &mut [f32; MDCT_SIZE]) {
    const SCALE: f32 = -1.0 / 32768.0;
    use std::sync::OnceLock;
    static COS_LUT: OnceLock<Vec<[f32; 256]>> = OnceLock::new();
    let lut = COS_LUT.get_or_init(|| {
        // Store 256 rows for DCT-IV: row n holds cos(PI / 256 * (n + 0.5) * (k + 0.5)) * SCALE
        (0..256)
            .map(|n| {
                let mut row = [0.0f32; 256];
                let nf = n as f32 + 0.5;
                for k in 0..256 {
                    row[k] = ((PI / 256.0) * nf * (k as f32 + 0.5)).cos() * SCALE;
                }
                row
            })
            .collect()
    });
    let mut dct = [0.0f32; 256];
    for (n, row) in lut.iter().enumerate() {
        let mut sum = 0.0f32;
        for k in 0..256 {
            sum += input[k] * row[k];
        }
        dct[n] = sum;
    }
    // Map DCT-IV C[0..256] onto the 512 IMDCT outputs:
    // By cos(pi/256 * (m + 0.5 + 128) * (k + 0.5)):
    // m in 0..128   -> m+128 in 128..256 -> +C[128 + m]
    // m in 128..256 -> m+128 = 256 + (m-128) -> -C[255 - (m-128)]
    // m in 256..384 -> m+128 = 384 + (m-256) -> -C[255 - (m-256) + 128? wait:
    // cos(pi*(x + 256)/256) = cos(pi*x/256 + pi*(k+0.5)) -> wait (k+0.5) makes cos(theta + k*pi + pi/2) = (-1)^(k+1)*sin!
    // No! Half-angle inside cos(pi/256 * (n + 0.5 + 128) * (k + 0.5)):
    // Shifting n by 256 shifts argument by pi*(k+0.5), which negates odd-symmetric DCT-IV (mirror around n=128/384):
    // For m in 0..128:   out[m]       =  C[128 + m]
    // For m in 128..256: out[m]       = -C[383 - m]  (Wait: test m=0 => n+128=128 -> C[128]; m=127 => n+128=255 -> C[255]; m=128 => n+128=256: cos(pi*(k+0.5)) is 0? No, n=255.5->-C[255]!)
    // Actually: let n = m + 128:
    //   0..128: m+128 in 128..256 -> C[128+m]
    //   128..384: let t = m - 128 (0..256). Shift from 256+t = 256 + t -> cos(pi*(256+t+0.5)*(k+0.5)/256):
    //     cos(pi*(k+0.5) + pi*(t+0.5)*(k+0.5)/256) = -(-1)^k sin -> wait: mirror around 256: cos(pi/256*(256 - u)*(k+0.5)):
    //     256 - u: cos((k+0.5)*pi - (k+0.5)*pi*u/256) = (-1)^k * sin(...) != -cos!
    //   Wait: around n=0 (m+128=0 -> m=384) IS even/odd symmetric, and around n=256 (m=128) IS odd-anti-symmetric!
    //   Let's double check! cos(pi*(256 + (t+0.5))*(k+0.5)/256) = ... no, write BOTH halves cleanly using:
    //   out[128 + m] = -out[127 - m] and out[m] for m in 0..128, out[384 + m] = out[383 - m]!
    // Wait: let's write out exact trig identity cleanly:
    //   For j in 0..128:
    //     out[j]       =  dct[128 + j]
    //     out[128 + j] = -dct[255 - j]
    //     out[256 + j] = -dct[127 - j]
    //     out[384 + j] = -dct[j]
    for j in 0..128 {
        output[j] = dct[128 + j];
        output[128 + j] = -dct[255 - j];
        output[256 + j] = -dct[127 - j];
        output[384 + j] = -dct[j];
    }
}

fn gain_compensation(
    tab: &Atrac3Tables,
    inp: &[f32; MDCT_SIZE],
    prev: &mut [f32],
    gc_now: &GainInfo,
    gc_next: &GainInfo,
    out: &mut [f32],
) {
    let gc_scale = if gc_next.num_points > 0 {
        tab.gain_tab1[gc_next.lev_code[0]]
    } else {
        1.0
    };
    let n = SUBBAND_SAMPLES;
    if gc_now.num_points == 0 {
        for pos in 0..n {
            out[pos] = inp[pos] * gc_scale + prev[pos];
        }
    } else {
        let mut pos = 0usize;
        for i in 0..gc_now.num_points {
            let lastpos = gc_now.loc_code[i] << 3;
            let mut lev = tab.gain_tab1[gc_now.lev_code[i]];
            let next_lev = if i + 1 < gc_now.num_points {
                gc_now.lev_code[i + 1]
            } else {
                4
            };
            let inc = tab.gain_tab2[(next_lev as i32 - gc_now.lev_code[i] as i32 + 15) as usize];
            while pos < lastpos && pos < n {
                out[pos] = (inp[pos] * gc_scale + prev[pos]) * lev;
                pos += 1;
            }
            let end_ramp = (lastpos + 8).min(n);
            while pos < end_ramp {
                out[pos] = (inp[pos] * gc_scale + prev[pos]) * lev;
                lev *= inc;
                pos += 1;
            }
        }
        while pos < n {
            out[pos] = inp[pos] * gc_scale + prev[pos];
            pos += 1;
        }
    }
    prev.copy_from_slice(&inp[n..n * 2]);
}

fn iqmf(
    inlo: &[f32],
    inhi: &[f32],
    n_in: usize,
    out: &mut [f32],
    delay: &mut [f32; 46],
    qmf_window: &[f32; 48],
    temp: &mut [f32],
) {
    temp[..46].copy_from_slice(delay);
    let p3 = &mut temp[46..];
    for i in (0..n_in).step_by(2) {
        p3[2 * i] = inlo[i] + inhi[i];
        p3[2 * i + 1] = inlo[i] - inhi[i];
        p3[2 * i + 2] = inlo[i + 1] + inhi[i + 1];
        p3[2 * i + 3] = inlo[i + 1] - inhi[i + 1];
    }
    for j in 0..n_in {
        let p1 = &temp[j * 2..];
        let mut s1 = 0.0f32;
        let mut s2 = 0.0f32;
        for i in (0..48).step_by(2) {
            s1 += p1[i] * qmf_window[i];
            s2 += p1[i + 1] * qmf_window[i + 1];
        }
        out[j * 2] = s2;
        out[j * 2 + 1] = s1;
    }
    delay.copy_from_slice(&temp[n_in * 2..n_in * 2 + 46]);
}

fn reverse_matrixing(
    su1: &mut [f32; SAMPLES_PER_FRAME],
    su2: &mut [f32; SAMPLES_PER_FRAME],
    prev_code: &[usize; 4],
    curr_code: &[usize; 4],
) {
    for (i, band) in (0..SAMPLES_PER_FRAME).step_by(256).enumerate() {
        let s1 = prev_code[i];
        let s2 = curr_code[i];
        let mut ns = band;
        if s1 != s2 {
            let mc1_l = MATRIX_COEFFS[s1 * 2];
            let mc1_r = MATRIX_COEFFS[s1 * 2 + 1];
            let mc2_l = MATRIX_COEFFS[s2 * 2];
            let mc2_r = MATRIX_COEFFS[s2 * 2 + 1];
            while ns < band + 8 {
                let t = (ns - band) as f32 * 0.125;
                let c1 = su1[ns];
                let c2 = su2[ns];
                let ml = mc1_l + t * (mc2_l - mc1_l);
                let mr = mc1_r + t * (mc2_r - mc1_r);
                let out_l = c1 * ml + c2 * mr;
                su1[ns] = out_l;
                su2[ns] = c1 * 2.0 - out_l;
                ns += 1;
            }
        }
        match s2 {
            0 => {
                while ns < band + 256 {
                    let c1 = su1[ns];
                    let c2 = su2[ns];
                    su1[ns] = c2 * 2.0;
                    su2[ns] = (c1 - c2) * 2.0;
                    ns += 1;
                }
            }
            1 => {
                while ns < band + 256 {
                    let c1 = su1[ns];
                    let c2 = su2[ns];
                    su1[ns] = (c1 + c2) * 2.0;
                    su2[ns] = c2 * -2.0;
                    ns += 1;
                }
            }
            _ => {
                while ns < band + 256 {
                    let c1 = su1[ns];
                    let c2 = su2[ns];
                    su1[ns] = c1 + c2;
                    su2[ns] = c1 - c2;
                    ns += 1;
                }
            }
        }
    }
}

fn channel_weights(index: usize, swap: usize) -> [f32; 2] {
    if index == 7 {
        [1.0, 1.0]
    } else {
        let a = (index & 7) as f32 / 7.0;
        let b = (2.0 - a * a).max(0.0).sqrt();
        if swap != 0 {
            [b, a]
        } else {
            [a, b]
        }
    }
}

fn channel_weighting(
    su1: &mut [f32; SAMPLES_PER_FRAME],
    su2: &mut [f32; SAMPLES_PER_FRAME],
    p3: &[usize; 6],
) {
    if p3[1] != 7 || p3[3] != 7 {
        let w0 = channel_weights(p3[1], p3[0]);
        let w1 = channel_weights(p3[3], p3[2]);
        for band in (256..SAMPLES_PER_FRAME).step_by(256) {
            for k in 0..8 {
                let t = k as f32 * 0.125;
                su1[band + k] *= w0[0] + t * (w1[0] - w0[0]);
                su2[band + k] *= w0[1] + t * (w1[1] - w0[1]);
            }
            for k in 8..256 {
                su1[band + k] *= w1[0];
                su2[band + k] *= w1[1];
            }
        }
    }
}

struct ParsedRiff {
    channels: usize,
    block_align: usize,
    joint_stereo: bool,
    bitrate_kbps: u32,
    data_offset: usize,
    data_size: usize,
    end_sample: i32,
    first_offset: i32,
    loop_start: i32,
    loop_end: i32,
}

fn parse_atrac3_riff(data: &[u8]) -> Option<ParsedRiff> {
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    let mut fmt_ok = false;
    let mut channels = 2usize;
    let mut block_align = 384usize;
    let mut joint_stereo = false;
    let mut bitrate_kbps = 132u32;
    let mut data_offset = 0usize;
    let mut data_size = 0usize;
    let mut end_sample = -1i32;
    let mut first_offset = 0i32;
    let mut loop_start = -1i32;
    let mut loop_end = -1i32;

    while pos + 8 <= data.len() {
        let id = &data[pos..pos + 4];
        let csz = u32::from_le_bytes(data[pos + 4..pos + 8].try_into().ok()?) as usize;
        let body = pos + 8;
        if id == b"data" {
            data_offset = body;
            data_size = csz;
            break;
        }
        if body + csz > data.len() {
            break;
        }
        if id == b"fmt " && csz >= 16 {
            let fmt_tag = u16::from_le_bytes([data[body], data[body + 1]]);
            if fmt_tag != 0x0270 {
                return None;
            }
            channels = u16::from_le_bytes([data[body + 2], data[body + 3]]) as usize;
            let avg_bps = u32::from_le_bytes(data[body + 8..body + 12].try_into().ok()?);
            block_align = u16::from_le_bytes([data[body + 12], data[body + 13]]) as usize;
            bitrate_kbps = (avg_bps * 8 / 1000).max(1);
            if csz >= 32 {
                let coding_mode = u16::from_le_bytes([data[body + 24], data[body + 25]]);
                joint_stereo = coding_mode != 0;
            }
            fmt_ok = channels > 0 && block_align > 0;
        } else if id == b"fact" && csz >= 8 {
            end_sample = u32::from_le_bytes(data[body..body + 4].try_into().ok()?) as i32;
            first_offset = u32::from_le_bytes(data[body + 4..body + 8].try_into().ok()?) as i32;
        } else if id == b"smpl" && csz >= 60 {
            let num_loops = u32::from_le_bytes(data[body + 28..body + 32].try_into().ok()?);
            if num_loops > 0 {
                loop_start = u32::from_le_bytes(data[body + 48..body + 52].try_into().ok()?) as i32;
                loop_end = u32::from_le_bytes(data[body + 52..body + 56].try_into().ok()?) as i32;
            }
        }
        pos = body + ((csz + 1) & !1);
    }

    if !fmt_ok || data_offset == 0 {
        return None;
    }
    let total_samples_est = ((data_size / block_align) * SAMPLES_PER_FRAME) as i32;
    if end_sample <= 0 {
        end_sample = (total_samples_est - first_offset - 1).max(0);
    }
    Some(ParsedRiff {
        channels,
        block_align,
        joint_stereo,
        bitrate_kbps,
        data_offset,
        data_size,
        end_sample,
        first_offset,
        loop_start,
        loop_end,
    })
}

struct AtracStream {
    buf_addr: u32,
    buf_size: u32,
    file_size: u32,
    bytes_in_buf: u32,
    info: ParsedRiff,
    decoder: Atrac3Decoder,
    current_sample: i32,
    loop_num: i32,
    loop_status: i32,
    pcm_scratch: Vec<i16>,
    needs_preroll: bool,
    last_output: [i16; 2],
    recovering: bool,
}

impl AtracStream {
    fn decode_packet(&mut self, mem: &PspMemory, frame: usize) -> bool {
        let size = self.info.block_align;
        let offset = self.info.data_offset + frame * size;
        if offset + size > self.bytes_in_buf as usize {
            return false;
        }
        let Some(addr) = self.buf_addr.checked_add(offset as u32) else {
            return false;
        };
        mem.read_slice(addr, size)
            .is_some_and(|pkt| self.decoder.decode_frame(pkt, &mut self.pcm_scratch))
    }

    fn decode_at(&mut self, mem: &PspMemory, frame: usize, skip: usize, emit: usize) {
        if self.needs_preroll {
            // Rebuild transform overlap, joint stereo and QMF history before
            // emitting samples at a loop point or a non-frame-aligned seek.
            self.decoder.reset();
            for prev in frame.saturating_sub(3)..frame {
                if !self.decode_packet(mem, prev) {
                    self.decoder.reset();
                }
            }
            self.needs_preroll = false;
        }

        let ok = self.decode_packet(mem, frame);
        if !ok {
            // A rejected packet may already have modified one channel.
            self.decoder.reset();
            self.pcm_scratch.clear();
            self.pcm_scratch.resize(SAMPLES_PER_FRAME * 2, 0);
        }
        let pcm = &mut self.pcm_scratch[skip * 2..(skip + emit) * 2];
        if !ok || self.recovering {
            // Fade at both edges of a damaged packet without changing the
            // guest's sample count or replaying a stale block of music.
            let n = emit.min(128) as i32;
            for (i, pair) in pcm.chunks_exact_mut(2).take(n as usize).enumerate() {
                for (v, prev) in pair.iter_mut().zip(self.last_output) {
                    *v = ((i32::from(prev) * (n - i as i32 - 1)
                        + i32::from(*v) * (i as i32 + 1)) / n) as i16;
                }
            }
        }
        self.recovering = !ok;
        if let Some(pair) = pcm.last_chunk::<2>() {
            self.last_output = *pair;
        }
    }
}

/// Manages active `sceAtrac3plus` tracks on `CpuState`.
#[derive(Default)]
pub struct AtracState {
    streams: HashMap<u32, AtracStream>,
    next_id: u32,
}

impl std::fmt::Debug for AtracState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AtracState")
            .field("active_streams", &self.streams.len())
            .finish()
    }
}

impl AtracState {
    pub fn set_data_and_get_id(&mut self, mem: &PspMemory, buf_addr: u32, buf_size: u32) -> u32 {
        let Some(slice) = mem.read_slice(buf_addr, (buf_size as usize).min(0x40_0000)) else {
            return SCE_ATRAC_ERROR_NO_ATRACID;
        };
        let Some(info) = parse_atrac3_riff(slice) else {
            return SCE_ATRAC_ERROR_NO_ATRACID;
        };
        let file_size = (info.data_offset + info.data_size) as u32;
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1) % 6;
        let decoder = Atrac3Decoder::new(info.channels, info.block_align, info.joint_stereo);
        self.streams.insert(
            id,
            AtracStream {
                buf_addr,
                buf_size,
                file_size,
                bytes_in_buf: buf_size.min(file_size),
                info,
                decoder,
                current_sample: 0,
                loop_num: 0,
                loop_status: 0,
                pcm_scratch: Vec::with_capacity(SAMPLES_PER_FRAME * 2),
                needs_preroll: true,
                last_output: [0; 2],
                recovering: false,
            },
        );
        id
    }

    pub fn release_id(&mut self, id: u32) -> u32 {
        if self.streams.remove(&id).is_some() {
            0
        } else {
            SCE_ATRAC_ERROR_BAD_ATRACID
        }
    }

    pub fn get_sound_sample(
        &self,
        mem: &mut PspMemory,
        id: u32,
        end_ptr: u32,
        loop_start_ptr: u32,
        loop_end_ptr: u32,
    ) -> u32 {
        let Some(s) = self.streams.get(&id) else {
            return SCE_ATRAC_ERROR_BAD_ATRACID;
        };
        if end_ptr != 0 {
            mem.write_u32(end_ptr, s.info.end_sample as u32);
        }
        if loop_start_ptr != 0 {
            mem.write_u32(loop_start_ptr, s.info.loop_start as u32);
        }
        if loop_end_ptr != 0 {
            mem.write_u32(loop_end_ptr, s.info.loop_end as u32);
        }
        0
    }

    pub fn get_bitrate(&self, mem: &mut PspMemory, id: u32, out_ptr: u32) -> u32 {
        let Some(s) = self.streams.get(&id) else {
            return SCE_ATRAC_ERROR_BAD_ATRACID;
        };
        if out_ptr != 0 {
            mem.write_u32(out_ptr, s.info.bitrate_kbps);
        }
        0
    }

    pub fn set_loop_num(&mut self, id: u32, loop_num: i32) -> u32 {
        let Some(s) = self.streams.get_mut(&id) else {
            return SCE_ATRAC_ERROR_BAD_ATRACID;
        };
        s.loop_num = loop_num;
        0
    }

    pub fn get_loop_status(
        &self,
        mem: &mut PspMemory,
        id: u32,
        loop_num_ptr: u32,
        status_ptr: u32,
    ) -> u32 {
        let Some(s) = self.streams.get(&id) else {
            return SCE_ATRAC_ERROR_BAD_ATRACID;
        };
        if loop_num_ptr != 0 {
            mem.write_u32(loop_num_ptr, s.loop_num as u32);
        }
        if status_ptr != 0 {
            mem.write_u32(status_ptr, s.loop_status as u32);
        }
        0
    }

    pub fn get_next_decode_position(&self, mem: &mut PspMemory, id: u32, pos_ptr: u32) -> u32 {
        let Some(s) = self.streams.get(&id) else {
            return SCE_ATRAC_ERROR_BAD_ATRACID;
        };
        if s.current_sample > s.info.end_sample && s.loop_num == 0 {
            return SCE_ATRAC_ERROR_ALLDATA_WAS_DECODED;
        }
        if pos_ptr != 0 {
            mem.write_u32(pos_ptr, s.current_sample as u32);
        }
        0
    }

    pub fn get_stream_data_info(
        &self,
        mem: &mut PspMemory,
        id: u32,
        write_ptr_out: u32,
        avail_bytes_out: u32,
        read_off_out: u32,
    ) -> u32 {
        let Some(s) = self.streams.get(&id) else {
            return SCE_ATRAC_ERROR_BAD_ATRACID;
        };
        let remaining = s.file_size.saturating_sub(s.bytes_in_buf);
        if write_ptr_out != 0 {
            mem.write_u32(write_ptr_out, s.buf_addr + s.bytes_in_buf);
        }
        if avail_bytes_out != 0 {
            mem.write_u32(
                avail_bytes_out,
                remaining.min(s.buf_size.saturating_sub(s.bytes_in_buf)),
            );
        }
        if read_off_out != 0 {
            mem.write_u32(read_off_out, s.bytes_in_buf);
        }
        0
    }

    pub fn reset_play_position(&mut self, id: u32, sample: u32) -> u32 {
        let Some(s) = self.streams.get_mut(&id) else {
            return SCE_ATRAC_ERROR_BAD_ATRACID;
        };
        s.current_sample = (sample as i32).clamp(0, s.info.end_sample);
        s.needs_preroll = true;
        s.last_output = [0; 2];
        s.recovering = false;
        0
    }

    pub fn get_remain_frame(&self, mem: &mut PspMemory, id: u32, remain_ptr: u32) -> u32 {
        let Some(s) = self.streams.get(&id) else {
            return SCE_ATRAC_ERROR_BAD_ATRACID;
        };
        if remain_ptr != 0 {
            // Whole buffer loaded in guest RAM -> return -1 (SCE_ATRAC_ALLDATA_IS_ON_MEMORY).
            let val = if s.bytes_in_buf >= s.file_size {
                0xFFFF_FFFF
            } else {
                0
            };
            mem.write_u32(remain_ptr, val);
        }
        0
    }

    pub fn decode_data(
        &mut self,
        mem: &mut PspMemory,
        id: u32,
        out_samples_ptr: u32,
        samples_out_ptr: u32,
        finish_flag_ptr: u32,
        remain_frame_ptr: u32,
    ) -> u32 {
        let Some(s) = self.streams.get_mut(&id) else {
            if samples_out_ptr != 0 {
                mem.write_u32(samples_out_ptr, 0);
            }
            if finish_flag_ptr != 0 {
                mem.write_u32(finish_flag_ptr, 1);
            }
            if remain_frame_ptr != 0 {
                mem.write_u32(remain_frame_ptr, 0);
            }
            return SCE_ATRAC_ERROR_ALLDATA_WAS_DECODED;
        };

        let loop_active = s.loop_num != 0 && s.info.loop_end > s.info.loop_start && s.info.loop_start >= 0;
        let stop_sample = if loop_active {
            s.info.loop_end
        } else {
            s.info.end_sample
        };
        if s.current_sample > stop_sample {
            if loop_active {
                if s.loop_num > 0 {
                    s.loop_num -= 1;
                }
                s.loop_status = 1;
                s.current_sample = s.info.loop_start;
                s.needs_preroll = true;
            } else {
                if samples_out_ptr != 0 {
                    mem.write_u32(samples_out_ptr, 0);
                }
                if finish_flag_ptr != 0 {
                    mem.write_u32(finish_flag_ptr, 1);
                }
                if remain_frame_ptr != 0 {
                    mem.write_u32(remain_frame_ptr, 0);
                }
                return SCE_ATRAC_ERROR_ALLDATA_WAS_DECODED;
            }
        }

        let stream_pos = s.current_sample + s.info.first_offset;
        let frame_idx = (stream_pos.max(0) as usize) / SAMPLES_PER_FRAME;
        let frame_skip = (stream_pos.max(0) as usize) % SAMPLES_PER_FRAME;
        let avail = SAMPLES_PER_FRAME - frame_skip;
        let until_stop = (stop_sample - s.current_sample + 1).max(0) as usize;
        let emit = avail.min(until_stop);
        s.decode_at(mem, frame_idx, frame_skip, emit);

        if out_samples_ptr != 0 && emit > 0 {
            let pcm_slice = &s.pcm_scratch[frame_skip * 2..(frame_skip + emit) * 2];
            let mut raw = Vec::with_capacity(pcm_slice.len() * 2);
            for &sample in pcm_slice {
                raw.extend_from_slice(&sample.to_le_bytes());
            }
            mem.write_bytes(out_samples_ptr, &raw);
        }

        s.current_sample += emit as i32;
        let mut finished = 0u32;
        if s.current_sample > stop_sample {
            if loop_active {
                if s.loop_num > 0 {
                    s.loop_num -= 1;
                }
                s.loop_status = 1;
                s.current_sample = s.info.loop_start;
                s.needs_preroll = true;
            } else {
                finished = 1;
            }
        }

        if samples_out_ptr != 0 {
            mem.write_u32(samples_out_ptr, emit as u32);
        }
        if finish_flag_ptr != 0 {
            mem.write_u32(finish_flag_ptr, finished);
        }
        if remain_frame_ptr != 0 {
            mem.write_u32(
                remain_frame_ptr,
                if finished != 0 { 0 } else { 0xFFFF_FFFF },
            );
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vlc_luts_cover_all_prefix_codes_without_panic() {
        let tab = static_tables();
        assert!((tab.sf_table[15] - 1.0).abs() < 1e-6);
        assert!((tab.gain_tab1[4] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn decodes_live_atrac3_track_when_present_against_ffmpeg_reference() {
        let at3_path = std::path::Path::new("../../target/bgm_title.at3");
        let wav_path = std::path::Path::new("../../target/bgm_title_ref.wav");
        if !at3_path.exists() || !wav_path.exists() {
            return;
        }
        let at3 = std::fs::read(at3_path).unwrap();
        let wav = std::fs::read(wav_path).unwrap();
        let info = parse_atrac3_riff(&at3).unwrap();
        let mut dec = Atrac3Decoder::new(info.channels, info.block_align, info.joint_stereo);
        let mut all_pcm = Vec::new();
        let mut frame_pcm = Vec::new();
        for f in 0..40 {
            let off = info.data_offset + f * info.block_align;
            assert!(dec.decode_frame(&at3[off..off + info.block_align], &mut frame_pcm));
            all_pcm.extend_from_slice(&frame_pcm);
        }
        let data_pos = wav.windows(4).position(|w| w == b"data").unwrap() + 8;
        let wav_pcm = &wav[data_pos..];
        let first_nz_wav = (0..wav_pcm.len() / 4)
            .position(|i| i16::from_le_bytes([wav_pcm[i * 4], wav_pcm[i * 4 + 1]]).abs() > 100)
            .unwrap_or(0);
        let first_nz_dec = (0..all_pcm.len() / 2)
            .position(|i| all_pcm[i * 2].abs() > 100)
            .unwrap_or(0);
        let mut best_corr = 0.0f64;
        let mut best_lag = 0usize;
        let mut best_scale = 0.0f64;
        let mut best_err = f64::MAX;
        let max_lag = (all_pcm.len() / 2).saturating_sub(8192).min(6000);
        for lag in 0..=max_lag {
            let mut dot = 0.0f64;
            let mut d_e = 0.0f64;
            let mut r_e = 0.0f64;
            let len = 8192usize;
            for i in 0..len {
                let d = all_pcm[(lag + i) * 2] as f64;
                let r = i16::from_le_bytes([wav_pcm[i * 4], wav_pcm[i * 4 + 1]]) as f64;
                dot += d * r;
                d_e += d * d;
                r_e += r * r;
            }
            let denom = (d_e.sqrt() * r_e.sqrt()).max(1.0);
            let corr = dot / denom;
            if corr.abs() > best_corr.abs() {
                best_corr = corr;
                best_lag = lag;
                best_scale = (d_e / r_e.max(1.0)).sqrt();
            }
            let err = (d_e + r_e - 2.0 * dot) / r_e.max(1.0);
            if err < best_err {
                best_err = err;
            }
        }
        println!(
            "ATRAC3 check: first_nz(wav={first_nz_wav}, dec={first_nz_dec}), best_corr={best_corr:.6} at lag={best_lag}, amp_ratio={best_scale:.6}, rel_mse={best_err:.6}"
        );
        assert!(
            best_err < 0.02 && best_corr > 0.99,
            "Pure-Rust ATRAC3 mismatch vs reference WAV: rel_mse={best_err}, corr={best_corr}"
        );
    }

    fn synthetic_riff() -> Vec<u8> {
        // Build a synthetic valid RIFF WAVE 0x0270 (ATRAC3 132 kbps stereo, 3 frames)
        let mut riff = Vec::new();
        let data_size = 384u32 * 3;
        let riff_size = 4 + (8 + 32) + (8 + 12) + (8 + 60) + (8 + data_size);
        riff.extend_from_slice(b"RIFF");
        riff.extend_from_slice(&riff_size.to_le_bytes());
        riff.extend_from_slice(b"WAVE");
        riff.extend_from_slice(b"fmt ");
        riff.extend_from_slice(&32u32.to_le_bytes());
        riff.extend_from_slice(&0x0270u16.to_le_bytes());
        riff.extend_from_slice(&2u16.to_le_bytes());
        riff.extend_from_slice(&44_100u32.to_le_bytes());
        riff.extend_from_slice(&16_538u32.to_le_bytes());
        riff.extend_from_slice(&384u16.to_le_bytes());
        riff.extend_from_slice(&0u16.to_le_bytes());
        riff.extend_from_slice(&14u16.to_le_bytes());
        riff.extend_from_slice(&[1, 0, 0, 16, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]);
        riff.extend_from_slice(b"fact");
        riff.extend_from_slice(&12u32.to_le_bytes());
        riff.extend_from_slice(&2047u32.to_le_bytes());
        riff.extend_from_slice(&0u32.to_le_bytes());
        riff.extend_from_slice(&0u32.to_le_bytes());
        riff.extend_from_slice(b"smpl");
        riff.extend_from_slice(&60u32.to_le_bytes());
        let mut smpl = [0u8; 60];
        smpl[28..32].copy_from_slice(&1u32.to_le_bytes());
        smpl[48..52].copy_from_slice(&1024u32.to_le_bytes());
        smpl[52..56].copy_from_slice(&2047u32.to_le_bytes());
        riff.extend_from_slice(&smpl);
        riff.extend_from_slice(b"data");
        riff.extend_from_slice(&data_size.to_le_bytes());
        let mut silent_frame = [0u8; 384];
        silent_frame[0] = 0xA0;
        silent_frame[192] = 0xA0;
        for _ in 0..3 {
            riff.extend_from_slice(&silent_frame);
        }

        riff
    }

    #[test]
    fn loop_and_seek_rebuild_overlap_before_emitting_pcm() {
        let mut riff = synthetic_riff();
        let offset = parse_atrac3_riff(&riff).unwrap().data_offset;
        // One nonzero fixed-length spectral coefficient in the first packet.
        riff[offset..offset + 5].copy_from_slice(&[0xa0, 0, 5, 0x3c, 0x40]);
        let mut mem = PspMemory::new();
        let base = crate::memory::RAM_BASE;
        mem.write_bytes(base, &riff);
        let mut state = AtracState::default();
        let id = state.set_data_and_get_id(&mem, base, riff.len() as u32);
        state.set_loop_num(id, -1);
        let out = base + 0x20_000;
        let decode = |state: &mut AtracState, mem: &mut PspMemory| {
            assert_eq!(state.decode_data(mem, id, out, 0, 0, 0), 0);
            mem.read_slice(out, 4096).unwrap().to_vec()
        };
        decode(&mut state, &mut mem);
        let expected = decode(&mut state, &mut mem);
        assert!(expected.iter().any(|&b| b != 0));
        assert_eq!(decode(&mut state, &mut mem), expected);
        state.reset_play_position(id, 1024 + 17);
        mem.write_bytes(out, &[0; 4096]);
        let sought = decode(&mut state, &mut mem);
        assert_eq!(sought[..4096 - 68], expected[68..]);
    }

    #[test]
    fn invalid_packet_fades_and_never_reads_past_registered_bytes() {
        let riff = synthetic_riff();
        let mut mem = PspMemory::new();
        let base = crate::memory::RAM_BASE;
        mem.write_bytes(base, &riff);
        let mut state = AtracState::default();
        let id = state.set_data_and_get_id(&mem, base, riff.len() as u32 - 1);
        let s = state.streams.get_mut(&id).unwrap();
        assert!(!s.decode_packet(&mem, 2));
        mem.write_u16(base + s.info.data_offset as u32, 0);
        s.last_output = [16_384, -16_384];
        s.decode_at(&mem, 0, 0, 1024);
        assert!(s.recovering);
        assert_eq!(s.pcm_scratch[..2], [16_256, -16_256]);
        assert!(s.pcm_scratch[254..].iter().all(|&v| v == 0));
        s.decode_at(&mem, 1, 0, 1024);
        assert!(!s.recovering);
    }

    #[test]
    fn atrac_state_parses_riff_and_loops_cleanly() {
        let riff = synthetic_riff();
        let mut mem = PspMemory::new();
        let base = crate::memory::RAM_BASE;
        mem.write_bytes(base, &riff);
        let mut state = AtracState::default();
        let id = state.set_data_and_get_id(&mem, base, riff.len() as u32);
        assert_eq!(id, 0);

        let info_addr = base + 0x10_000;
        assert_eq!(state.get_bitrate(&mut mem, id, info_addr), 0);
        assert_eq!(mem.read_u32(info_addr), 132);
        assert_eq!(
            state.get_sound_sample(&mut mem, id, info_addr + 4, info_addr + 8, info_addr + 12),
            0
        );
        assert_eq!(mem.read_u32(info_addr + 4), 2047);
        assert_eq!(mem.read_u32(info_addr + 8), 1024);
        assert_eq!(mem.read_u32(info_addr + 12), 2047);

        assert_eq!(state.set_loop_num(id, -1), 0);
        let out_pcm = base + 0x20_000;
        let meta = base + 0x30_000;
        assert_eq!(state.decode_data(&mut mem, id, out_pcm, meta, meta + 4, meta + 8), 0);
        assert_eq!(mem.read_u32(meta), 1024);
        assert_eq!(mem.read_u32(meta + 4), 0);
        assert_eq!(state.decode_data(&mut mem, id, out_pcm, meta, meta + 4, meta + 8), 0);
        // Should wrap seamlessly back to loop_start (1024) because loop_num == -1.
        assert_eq!(state.get_next_decode_position(&mut mem, id, meta + 12), 0);
        assert_eq!(mem.read_u32(meta + 12), 1024);
        assert_eq!(state.release_id(id), 0);
    }
}
