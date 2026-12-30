//! Sony PSP `sceSasCore` 32-voice VAG ADPCM hardware synthesizer HLE.

use crate::memory::PspMemory;

pub const PSP_SAS_VOICES_MAX: usize = 32;
pub const PSP_SAS_PITCH_BASE: u32 = 0x1000;
pub const PSP_SAS_VOL_MAX: i32 = 0x1000;
pub const PSP_SAS_ERROR_INVALID_VOICE: u32 = 0x8042_0010;
pub const PSP_SAS_ERROR_INVALID_ADSR: u32 = 0x8042_0013;
pub const PSP_SAS_ERROR_INVALID_PITCH: u32 = 0x8042_0014;
pub const PSP_SAS_ERROR_INVALID_VOLUME: u32 = 0x8042_0015;
pub const PSP_SAS_ERROR_INVALID_SIZE: u32 = 0x8042_0018;

const VAG_SAMPLES_PER_BLOCK: usize = 28;
const VAG_BLOCK_BYTES: usize = 16;
const ENV_MAX: i32 = 0x4000_0000;

/// Sony SPU / PSP VAG ADPCM filter coefficients (fixed point 1/64).
const VAG_F: [[i32; 2]; 5] = [
    [0, 0],
    [60, 0],
    [115, -52],
    [98, -55],
    [122, -60],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EnvPhase {
    Off,
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Clone, Debug)]
struct SasVoice {
    playing: bool,
    paused: bool,
    vag_addr: u32,
    vag_size: u32,
    loop_flag: u32,
    pitch: u32,
    vol_left: i32,
    vol_right: i32,
    effect_left: i32,
    effect_right: i32,
    adsr1: u16,
    adsr2: u16,
    env_phase: EnvPhase,
    env_height: i32,
    /// Current VAG block byte offset relative to `vag_addr`.
    cur_block_off: u32,
    loop_block_off: u32,
    /// Decoded 28 samples of the current VAG block plus 1 history sample from previous block.
    decoded: [i16; VAG_SAMPLES_PER_BLOCK + 1],
    /// Position within `decoded[1..=28]` in 12-bit fixed point (`1 << 12` = 1 sample).
    sample_frac: u32,
    prev1: i32,
    prev2: i32,
    have_block: bool,
}

impl Default for SasVoice {
    fn default() -> Self {
        Self {
            playing: false,
            paused: false,
            vag_addr: 0,
            vag_size: 0,
            loop_flag: 0,
            pitch: PSP_SAS_PITCH_BASE,
            vol_left: PSP_SAS_VOL_MAX,
            vol_right: PSP_SAS_VOL_MAX,
            effect_left: 0,
            effect_right: 0,
            adsr1: 0x00FF,
            adsr2: 0x1FC0,
            env_phase: EnvPhase::Off,
            env_height: 0,
            cur_block_off: 0,
            loop_block_off: 0,
            decoded: [0; VAG_SAMPLES_PER_BLOCK + 1],
            sample_frac: 0,
            prev1: 0,
            prev2: 0,
            have_block: false,
        }
    }
}

impl SasVoice {
    fn stop(&mut self) {
        self.playing = false;
        self.env_phase = EnvPhase::Off;
        self.env_height = 0;
        self.have_block = false;
    }

    fn key_on(&mut self) {
        if self.vag_addr == 0 || self.vag_size < VAG_BLOCK_BYTES as u32 {
            self.stop();
            return;
        }
        self.playing = true;
        self.paused = false;
        self.cur_block_off = 0;
        self.loop_block_off = 0;
        self.sample_frac = 0;
        self.prev1 = 0;
        self.prev2 = 0;
        self.decoded = [0; VAG_SAMPLES_PER_BLOCK + 1];
        self.have_block = false;
        let ar = (self.adsr1 >> 8) & 0x7F;
        if ar == 0 {
            self.env_height = ENV_MAX;
            self.env_phase = EnvPhase::Decay;
        } else {
            self.env_height = 0;
            self.env_phase = EnvPhase::Attack;
        }
    }

    fn key_off(&mut self) {
        if self.playing && self.env_phase != EnvPhase::Off {
            self.env_phase = EnvPhase::Release;
        }
    }

    fn decode_next_block(&mut self, mem: &PspMemory) -> bool {
        if self.cur_block_off + (VAG_BLOCK_BYTES as u32) > self.vag_size {
            self.stop();
            return false;
        }
        let Some(block) = mem.read_slice(self.vag_addr + self.cur_block_off, VAG_BLOCK_BYTES) else {
            self.stop();
            return false;
        };

        let shift_filter = block[0];
        let mut predict = ((shift_filter >> 4) & 0x0F) as usize;
        if predict >= VAG_F.len() {
            predict = 0;
        }
        let shift = match shift_filter & 0x0F {
            s if s > 12 => 9, // Sony SPU/PSP hardware treats invalid shifts 13..=15 as 9.
            s => s,
        };
        let flags = block[1];

        // Flag 4 marks the loop start block; flag 2 signals a looping block; flag 1 marks end.
        if (flags & 4) != 0 {
            self.loop_block_off = self.cur_block_off;
        }
        if (flags & 7) == 7 {
            // End + silent block on PSP VAG terminator
            self.stop();
            return false;
        }

        self.decoded[0] = self.prev1.clamp(-32768, 32767) as i16;
        let [k0, k1] = VAG_F[predict];
        for i in 0..14usize {
            let byte = block[2 + i];
            for nib in 0..2usize {
                let raw = if nib == 0 { byte & 0x0F } else { byte >> 4 };
                let mut sample = ((raw as i16) << 12) as i32;
                sample >>= shift;
                let val = (sample + ((self.prev1 * k0 + self.prev2 * k1 + 32) >> 6))
                    .clamp(-32768, 32767);
                self.prev2 = self.prev1;
                self.prev1 = val;
                self.decoded[1 + i * 2 + nib] = val as i16;
            }
        }

        self.have_block = true;
        if (flags & 1) != 0 {
            if (flags & 2) != 0 && self.loop_flag != 0 {
                self.cur_block_off = self.loop_block_off;
            } else {
                // Force stop after this final block plays out.
                self.cur_block_off = self.vag_size;
            }
        } else {
            self.cur_block_off += VAG_BLOCK_BYTES as u32;
        }
        true
    }

    fn step_adsr(&mut self) -> i32 {
        match self.env_phase {
            EnvPhase::Off => {
                self.playing = false;
                0
            }
            EnvPhase::Attack => {
                let ar = ((self.adsr1 >> 8) & 0x7F) as i32;
                let exp = (self.adsr1 & 0x8000) != 0;
                let step = adsr_step(ar, exp && self.env_height > ((ENV_MAX / 4) * 3));
                self.env_height = self.env_height.saturating_add(step).min(ENV_MAX);
                if self.env_height >= ENV_MAX {
                    self.env_phase = EnvPhase::Decay;
                }
                self.env_height >> 15
            }
            EnvPhase::Decay => {
                let dr = (((self.adsr1 >> 4) & 0x0F) as i32) * 4;
                let sl = (((self.adsr1 & 0x0F) as i32) + 1) << 26;
                let step = adsr_exp_dec_step(dr, self.env_height);
                self.env_height = self.env_height.saturating_sub(step).max(0);
                if self.env_height <= sl {
                    self.env_height = sl;
                    self.env_phase = EnvPhase::Sustain;
                }
                self.env_height >> 15
            }
            EnvPhase::Sustain => {
                let sr = ((self.adsr2 >> 6) & 0x7F) as i32;
                if sr < 0x7F {
                    let dec = (self.adsr2 & 0x4000) != 0;
                    let exp = (self.adsr2 & 0x8000) != 0;
                    if dec {
                        let step = if exp {
                            adsr_exp_dec_step(sr, self.env_height)
                        } else {
                            adsr_step(sr, false)
                        };
                        self.env_height = self.env_height.saturating_sub(step).max(0);
                    } else {
                        let step = adsr_step(sr, exp && self.env_height > ((ENV_MAX / 4) * 3));
                        self.env_height = self.env_height.saturating_add(step).min(ENV_MAX);
                    }
                }
                self.env_height >> 15
            }
            EnvPhase::Release => {
                let rr = ((self.adsr2 & 0x1F) as i32) * 4;
                let exp = (self.adsr2 & 0x20) != 0;
                let step = if exp {
                    adsr_exp_dec_step(rr, self.env_height).max(0x400)
                } else {
                    adsr_step(rr, false).max(0x4000)
                };
                self.env_height = self.env_height.saturating_sub(step);
                if self.env_height <= 0 {
                    self.stop();
                    0
                } else {
                    self.env_height >> 15
                }
            }
        }
    }

    fn next_sample(&mut self, mem: &PspMemory) -> Option<i32> {
        if !self.playing || self.paused {
            return None;
        }
        while !self.have_block || (self.sample_frac >> 12) as usize >= VAG_SAMPLES_PER_BLOCK {
            if !self.have_block {
                if !self.decode_next_block(mem) {
                    return None;
                }
            } else {
                self.sample_frac -= (VAG_SAMPLES_PER_BLOCK as u32) << 12;
                if !self.decode_next_block(mem) {
                    return None;
                }
            }
        }

        let idx = (self.sample_frac >> 12) as usize;
        let frac = (self.sample_frac & 0x0FFF) as i32;
        let s0 = i32::from(self.decoded[idx]);
        let s1 = i32::from(self.decoded[idx + 1]);
        let interp = s0 + (((s1 - s0) * frac) >> 12);

        self.sample_frac += self.pitch.max(1);
        let env = self.step_adsr();
        if !self.playing {
            return None;
        }
        Some((interp * env) >> 15)
    }
}

#[inline]
fn adsr_step(rate: i32, slow_quarter: bool) -> i32 {
    if rate >= 127 {
        return 0;
    }
    if rate <= 4 {
        return ENV_MAX;
    }
    let group = (rate >> 2) as u32;
    let mant = 7 - (rate & 3);
    let base = if group <= 28 {
        mant << (28 - group)
    } else {
        (mant >> (group - 28)).max(1)
    };
    if slow_quarter {
        (base >> 2).max(1)
    } else {
        base.max(1)
    }
}

#[inline]
fn adsr_exp_dec_step(rate: i32, cur: i32) -> i32 {
    let base = adsr_step(rate, false);
    (((base as i64) * (cur as i64)) / (ENV_MAX as i64)).max(1) as i32
}

/// Hardware state for Sony PSP `__sceSasCore`.
pub struct SasState {
    initialized: bool,
    grain_samples: usize,
    max_voices: usize,
    output_mode: u32,
    voices: [SasVoice; PSP_SAS_VOICES_MAX],
    rev_type: i32,
    rev_delay: i32,
    rev_feedback: i32,
    rev_dry: bool,
    rev_wet: bool,
    rev_vol_left: i32,
    rev_vol_right: i32,
    delay_buf: Vec<[i32; 2]>,
    delay_pos: usize,
}

impl Default for SasState {
    fn default() -> Self {
        Self {
            initialized: false,
            grain_samples: 256,
            max_voices: PSP_SAS_VOICES_MAX,
            output_mode: 0,
            voices: std::array::from_fn(|_| SasVoice::default()),
            rev_type: 0,
            rev_delay: 0,
            rev_feedback: 0,
            rev_dry: true,
            rev_wet: false,
            rev_vol_left: 0,
            rev_vol_right: 0,
            delay_buf: vec![[0, 0]; 8192],
            delay_pos: 0,
        }
    }
}

impl std::fmt::Debug for SasState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SasState")
            .field("initialized", &self.initialized)
            .field("grain_samples", &self.grain_samples)
            .finish()
    }
}

impl SasState {
    pub fn init(&mut self, grain_samples: u32, max_voices: u32, output_mode: u32) -> u32 {
        if grain_samples == 0 || grain_samples > 2048 || (grain_samples & 63) != 0 {
            return PSP_SAS_ERROR_INVALID_SIZE;
        }
        self.initialized = true;
        self.grain_samples = grain_samples as usize;
        self.max_voices = (max_voices as usize).clamp(1, PSP_SAS_VOICES_MAX);
        self.output_mode = output_mode;
        for v in &mut self.voices {
            *v = SasVoice::default();
        }
        self.clear_reverb();
        0
    }

    pub fn output_mode(&self) -> u32 {
        self.output_mode
    }

    pub fn set_voice(&mut self, voice: u32, vag_addr: u32, size: u32, loop_flag: u32) -> u32 {
        let Some(v) = self.voices.get_mut(voice as usize) else {
            return PSP_SAS_ERROR_INVALID_VOICE;
        };
        v.vag_addr = vag_addr;
        v.vag_size = size;
        v.loop_flag = loop_flag;
        v.cur_block_off = 0;
        v.loop_block_off = 0;
        v.have_block = false;
        0
    }

    pub fn set_pitch(&mut self, voice: u32, pitch: u32) -> u32 {
        let Some(v) = self.voices.get_mut(voice as usize) else {
            return PSP_SAS_ERROR_INVALID_VOICE;
        };
        if pitch == 0 || pitch > 0x4000 {
            return PSP_SAS_ERROR_INVALID_PITCH;
        }
        v.pitch = pitch;
        0
    }

    pub fn set_volume(
        &mut self,
        voice: u32,
        left: i32,
        right: i32,
        effect_left: i32,
        effect_right: i32,
    ) -> u32 {
        let Some(v) = self.voices.get_mut(voice as usize) else {
            return PSP_SAS_ERROR_INVALID_VOICE;
        };
        if left.abs() > PSP_SAS_VOL_MAX || right.abs() > PSP_SAS_VOL_MAX {
            return PSP_SAS_ERROR_INVALID_VOLUME;
        }
        v.vol_left = left;
        v.vol_right = right;
        v.effect_left = effect_left.clamp(-PSP_SAS_VOL_MAX, PSP_SAS_VOL_MAX);
        v.effect_right = effect_right.clamp(-PSP_SAS_VOL_MAX, PSP_SAS_VOL_MAX);
        0
    }

    pub fn set_simple_adsr(&mut self, voice: u32, adsr1: u32, adsr2: u32) -> u32 {
        let Some(v) = self.voices.get_mut(voice as usize) else {
            return PSP_SAS_ERROR_INVALID_VOICE;
        };
        if adsr1 > 0xFFFF || adsr2 > 0xFFFF {
            return PSP_SAS_ERROR_INVALID_ADSR;
        }
        v.adsr1 = adsr1 as u16;
        v.adsr2 = adsr2 as u16;
        0
    }

    pub fn set_key_on(&mut self, voice: u32) -> u32 {
        let Some(v) = self.voices.get_mut(voice as usize) else {
            return PSP_SAS_ERROR_INVALID_VOICE;
        };
        v.key_on();
        0
    }

    pub fn set_key_off(&mut self, voice: u32) -> u32 {
        let Some(v) = self.voices.get_mut(voice as usize) else {
            return PSP_SAS_ERROR_INVALID_VOICE;
        };
        v.key_off();
        0
    }

    fn clear_reverb(&mut self) {
        self.delay_buf.fill([0, 0]);
        self.delay_pos = 0;
    }

    pub fn set_rev_type(&mut self, rev_type: i32) -> u32 {
        if self.rev_type != rev_type {
            self.clear_reverb();
        }
        self.rev_type = rev_type;
        0
    }

    pub fn set_rev_param(&mut self, delay: i32, feedback: i32) -> u32 {
        self.rev_delay = delay.clamp(0, 127);
        self.rev_feedback = feedback.clamp(0, 127);
        0
    }

    pub fn set_rev_von(&mut self, dry: u32, wet: u32) -> u32 {
        self.rev_dry = dry != 0;
        if self.rev_wet && wet == 0 {
            self.clear_reverb();
        }
        self.rev_wet = wet != 0;
        0
    }

    pub fn set_rev_evol(&mut self, left: i32, right: i32) -> u32 {
        self.rev_vol_left = left.clamp(-PSP_SAS_VOL_MAX, PSP_SAS_VOL_MAX);
        self.rev_vol_right = right.clamp(-PSP_SAS_VOL_MAX, PSP_SAS_VOL_MAX);
        0
    }

    pub fn get_end_flag(&self) -> u32 {
        let mut mask = 0u32;
        for (i, v) in self.voices.iter().enumerate() {
            if !v.playing {
                mask |= 1u32 << i;
            }
        }
        mask
    }

    /// Mixes `grain_samples` stereo `i16` samples into `out_ptr` in guest RAM.
    pub fn core(&mut self, mem: &mut PspMemory, out_ptr: u32) -> u32 {
        if out_ptr == 0 {
            return 0;
        }
        let grain = self.grain_samples;
        let max_v = self.max_voices;
        let mut bytes = vec![0u8; grain * 4];
        let delay_len = self.delay_buf.len();
        let delay_tap = ((self.rev_delay.max(8) as usize) * 48).min(delay_len - 1);
        let wet_enabled = self.rev_wet && self.rev_type > 0;

        for s_idx in 0..grain {
            let mut dry_l = 0i64;
            let mut dry_r = 0i64;
            let mut wet_in_l = 0i64;
            let mut wet_in_r = 0i64;

            for v in &mut self.voices[..max_v] {
                if let Some(sample) = v.next_sample(mem) {
                    let s = i64::from(sample);
                    dry_l += (s * i64::from(v.vol_left)) >> 12;
                    dry_r += (s * i64::from(v.vol_right)) >> 12;
                    if wet_enabled {
                        wet_in_l += (s * i64::from(v.effect_left)) >> 12;
                        wet_in_r += (s * i64::from(v.effect_right)) >> 12;
                    }
                }
            }

            let mut out_l = if self.rev_dry { dry_l } else { 0 };
            let mut out_r = if self.rev_dry { dry_r } else { 0 };
            if wet_enabled {
                let read_pos = (self.delay_pos + delay_len - delay_tap) % delay_len;
                let [tap_l, tap_r] = self.delay_buf[read_pos];
                let fb = i64::from(self.rev_feedback.min(84));
                // Keep the total input and feedback weights at unity. Divide
                // toward zero so negative echoes eventually decay to silence.
                let echo = |input: i64, tap: i32| {
                    soft_limit_sas((input * (128 - fb) + i64::from(tap) * fb) / 128)
                };
                let next_l = echo(wet_in_l, tap_r);
                let next_r = echo(wet_in_r, tap_l);
                self.delay_buf[self.delay_pos] = [i32::from(next_l), i32::from(next_r)];
                self.delay_pos = (self.delay_pos + 1) % delay_len;
                out_l += (i64::from(tap_l) * i64::from(self.rev_vol_left)) >> 12;
                out_r += (i64::from(tap_r) * i64::from(self.rev_vol_right)) >> 12;
            }

            // Soft-limit layered voices (e.g. multi-voice monster roars + reverb)
            // instead of hard-clamping into square-wave crackling.
            let l16 = soft_limit_sas(out_l);
            let r16 = soft_limit_sas(out_r);
            let off = s_idx * 4;
            bytes[off..off + 2].copy_from_slice(&l16.to_le_bytes());
            bytes[off + 2..off + 4].copy_from_slice(&r16.to_le_bytes());
        }

        mem.write_bytes(out_ptr, &bytes);
        0
    }
}

/// C1-continuous soft-knee limiter for summed SAS voices and reverb feedback.
#[inline]
fn soft_limit_sas(sample: i64) -> i16 {
    const THRESHOLD: i64 = 24_576;
    // Stay in the host mixer's linear range at unity gain. The host
    // only needs to limit when other channels or boosts add more energy.
    const HEADROOM: i64 = crate::audio::SOFT_LIMIT_THRESHOLD - THRESHOLD;
    let abs = sample.saturating_abs();
    if abs <= THRESHOLD {
        return sample as i16;
    }
    let over = abs - THRESHOLD;
    let compressed = THRESHOLD + (over * HEADROOM) / (over + HEADROOM);
    let limited = compressed.min(32_767);
    if sample < 0 {
        -(limited as i16)
    } else {
        limited as i16
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::RAM_BASE;

    #[test]
    fn synthesizes_vag_block_and_updates_end_flag() {
        let mut sas = SasState::default();
        assert_eq!(sas.init(256, 32, 0), 0);
        assert_eq!(sas.get_end_flag(), 0xFFFF_FFFF);

        let mut mem = PspMemory::new();
        let vag_addr = RAM_BASE;
        let out_addr = RAM_BASE + 0x1000;
        // Single VAG block with predict=0, shift=0, flags=1 (end, no loop), non-zero nibbles
        let mut block = [0u8; 16];
        block[0] = 0x00;
        block[1] = 0x01;
        for i in 2..16 {
            block[i] = 0x44;
        }
        mem.write_bytes(vag_addr, &block);

        assert_eq!(sas.set_voice(0, vag_addr, 16, 0), 0);
        assert_eq!(sas.set_pitch(0, PSP_SAS_PITCH_BASE), 0);
        assert_eq!(sas.set_volume(0, PSP_SAS_VOL_MAX, PSP_SAS_VOL_MAX, 0, 0), 0);
        assert_eq!(sas.set_simple_adsr(0, 0x00FF, 0x1FC0), 0);
        assert_eq!(sas.set_key_on(0), 0);
        assert_eq!(sas.get_end_flag(), 0xFFFF_FFFE);

        assert_eq!(sas.core(&mut mem, out_addr), 0);
        let non_zero = (0..28)
            .map(|i| mem.read_u16(out_addr + i * 4) as i16)
            .any(|s| s != 0);
        assert!(non_zero, "Expected non-zero synthesized VAG samples");
        // After 256 samples > 28-sample VAG block, voice 0 should finish cleanly.
        assert_eq!(sas.get_end_flag(), 0xFFFF_FFFF);
    }

    #[test]
    fn non_zero_adsr_attack_rate_ramps_audible_within_one_grain() {
        let mut sas = SasState::default();
        assert_eq!(sas.init(256, 32, 0), 0);

        let mut mem = PspMemory::new();
        let vag_addr = RAM_BASE;
        let out_addr = RAM_BASE + 0x1000;
        let mut vag = Vec::new();
        for b in 0..12u8 {
            let mut block = [0u8; 16];
            block[0] = 0x00;
            block[1] = if b == 11 { 0x01 } else { 0x00 };
            for i in 2..16 {
                block[i] = 0x55;
            }
            vag.extend_from_slice(&block);
        }
        mem.write_bytes(vag_addr, &vag);

        assert_eq!(sas.set_voice(0, vag_addr, vag.len() as u32, 0), 0);
        assert_eq!(sas.set_pitch(0, PSP_SAS_PITCH_BASE), 0);
        assert_eq!(sas.set_volume(0, PSP_SAS_VOL_MAX, PSP_SAS_VOL_MAX, 0, 0), 0);
        // Typical game SFX attack rate (ar = 32 -> ~3 ms attack, NOT stuck near zero).
        assert_eq!(sas.set_simple_adsr(0, 0x20FF, 0x1FC0), 0);
        assert_eq!(sas.set_key_on(0), 0);
        assert_eq!(sas.core(&mut mem, out_addr), 0);

        let peak = (0..256u32)
            .map(|i| (mem.read_u16(out_addr + i * 4) as i16).saturating_abs())
            .max()
            .unwrap_or(0);
        assert!(peak > 500, "Expected rapid SFX attack, got peak={peak}");
    }

    #[test]
    fn one_shot_vag_with_loop_flag_enabled_stops_at_end_block() {
        let mut sas = SasState::default();
        assert_eq!(sas.init(256, 32, 0), 0);

        let mut mem = PspMemory::new();
        let vag_addr = RAM_BASE;
        let out_addr = RAM_BASE + 0x1000;
        let mut vag = Vec::new();
        // 2-block one-shot VAG (flags 0x01 then 0x07), no loop bit (0x02).
        for flag in [0x01u8, 0x07] {
            let mut block = [0u8; 16];
            block[0] = 0x00;
            block[1] = flag;
            for b in &mut block[2..] {
                *b = 0x33;
            }
            vag.extend_from_slice(&block);
        }
        mem.write_bytes(vag_addr, &vag);

        // Even with loop_mode = 1, a VAG without loop flag 0x02 must stop at the end block.
        assert_eq!(sas.set_voice(0, vag_addr, vag.len() as u32, 1), 0);
        assert_eq!(sas.set_pitch(0, PSP_SAS_PITCH_BASE), 0);
        assert_eq!(sas.set_volume(0, PSP_SAS_VOL_MAX, PSP_SAS_VOL_MAX, 0, 0), 0);
        assert_eq!(sas.set_simple_adsr(0, 0x00FF, 0x1FC0), 0);
        assert_eq!(sas.set_key_on(0), 0);
        assert_eq!(sas.get_end_flag(), 0xFFFF_FFFE);

        assert_eq!(sas.core(&mut mem, out_addr), 0);
        assert_eq!(sas.get_end_flag(), 0xFFFF_FFFF);
    }

    #[test]
    fn vag_decoder_clamps_predictor_state_and_handles_reserved_shifts() {
        let mut mem = PspMemory::new();
        let vag_addr = RAM_BASE;
        // High-resonance filter 4 with large positive deltas should stay clamped
        // without runaway predictor overflow or rail lockup.
        let mut block = [0u8; 16];
        block[0] = 0x40; // predict=4 ([122,-60]), shift=0
        block[1] = 0x01;
        for b in &mut block[2..] {
            *b = 0x77;
        }
        mem.write_bytes(vag_addr, &block);

        let mut voice = SasVoice {
            vag_addr,
            vag_size: 16,
            ..Default::default()
        };
        assert!(voice.decode_next_block(&mem));
        assert!((-32768..=32767).contains(&voice.prev1));
        assert!((-32768..=32767).contains(&voice.prev2));

        // Reserved shift (>12) must behave identically to shift=9 on PSP hardware.
        let mut b_reserved = [0u8; 16];
        b_reserved[0] = 0x0D; // predict=0, shift=13 -> 9
        b_reserved[1] = 0x01;
        b_reserved[2] = 0x77;
        let mut b_nine = b_reserved;
        b_nine[0] = 0x09;
        mem.write_bytes(RAM_BASE + 0x100, &b_reserved);
        mem.write_bytes(RAM_BASE + 0x200, &b_nine);
        let mut v_res = SasVoice { vag_addr: RAM_BASE + 0x100, vag_size: 16, ..Default::default() };
        let mut v_nine = SasVoice { vag_addr: RAM_BASE + 0x200, vag_size: 16, ..Default::default() };
        assert!(v_res.decode_next_block(&mem));
        assert!(v_nine.decode_next_block(&mem));
        assert_eq!(v_res.decoded, v_nine.decoded);
    }

    #[test]
    fn reverb_decays_symmetrically_and_cannot_resume_a_stale_tail() {
        let mut sas = SasState::default();
        let mut mem = PspMemory::new();
        sas.init(64, 1, 0);
        sas.set_rev_type(2);
        sas.set_rev_param(8, 127);
        sas.set_rev_von(0, 1);
        sas.set_rev_evol(4096, 4096);
        let tap = sas.delay_buf.len() - 8 * 48;
        sas.delay_buf[tap] = [1, -1];
        sas.delay_buf[tap + 1] = [12_800, -12_800];
        sas.core(&mut mem, RAM_BASE);
        assert_eq!(sas.delay_buf[0], [0, 0]);
        assert_eq!(sas.delay_buf[1], [-8400, 8400]);
        sas.set_rev_von(1, 0);
        assert!(sas.delay_buf.iter().all(|&v| v == [0, 0]));
        sas.delay_buf[0] = [10, 10];
        sas.set_rev_type(1);
        assert_eq!(sas.delay_buf[0], [0, 0]);
    }

    #[test]
    fn layered_roar_voices_soft_limit_instead_of_hard_clipping() {
        let mut sas = SasState::default();
        assert_eq!(sas.init(256, 32, 0), 0);
        let mut mem = PspMemory::new();
        let out_addr = RAM_BASE + 0x2000;

        // Build two loud VAG blocks with different amplitudes so we can verify
        // summed roar peaks preserve dynamic range instead of flat-topping at 32767.
        let mut loud = [0u8; 16];
        loud[0] = 0x00;
        loud[1] = 0x01;
        for b in &mut loud[2..] {
            *b = 0x77; // +28672 each
        }
        mem.write_bytes(RAM_BASE, &loud);

        for v in 0..4u32 {
            assert_eq!(sas.set_voice(v, RAM_BASE, 16, 0), 0);
            assert_eq!(sas.set_pitch(v, PSP_SAS_PITCH_BASE), 0);
            assert_eq!(sas.set_volume(v, PSP_SAS_VOL_MAX, PSP_SAS_VOL_MAX, PSP_SAS_VOL_MAX, PSP_SAS_VOL_MAX), 0);
            assert_eq!(sas.set_simple_adsr(v, 0x00FF, 0x1FC0), 0);
            assert_eq!(sas.set_key_on(v), 0);
        }
        assert_eq!(sas.set_rev_type(2), 0);
        assert_eq!(sas.set_rev_param(16, 127), 0);
        assert_eq!(sas.set_rev_von(1, 1), 0);
        assert_eq!(sas.set_rev_evol(PSP_SAS_VOL_MAX, PSP_SAS_VOL_MAX), 0);

        assert_eq!(sas.core(&mut mem, out_addr), 0);
        let peak = (0..28u32)
            .map(|i| (mem.read_u16(out_addr + i * 4) as i16).saturating_abs())
            .max()
            .unwrap_or(0);
        assert!(peak > 24_576 && i64::from(peak) <= crate::audio::SOFT_LIMIT_THRESHOLD, "expected soft-limited peak, got {peak}");
        assert!(sas.delay_buf.iter().all(|&[l, r]| l.abs() <= 32_767 && r.abs() <= 32_767));
    }
}
