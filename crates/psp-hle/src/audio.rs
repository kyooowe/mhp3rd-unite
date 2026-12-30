//! PSP hardware audio channels (`sceAudio`), real-time mixing, and host output.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use crate::memory::PspMemory;

pub const PSP_AUDIO_SAMPLE_RATE: u32 = 44_100;
pub const PSP_AUDIO_CHANNELS: usize = 8;
pub const PSP_AUDIO_FORMAT_STEREO: u32 = 0x00;
pub const PSP_AUDIO_FORMAT_MONO: u32 = 0x10;
pub const PSP_AUDIO_VOLUME_MAX: i32 = 0x8000;
pub const SCE_AUDIO_ERROR_NOT_INITIALIZED: u32 = 0x8026_0001;
pub const SCE_AUDIO_ERROR_INVALID_CHANNEL: u32 = 0x8026_0002;
pub const SCE_AUDIO_ERROR_NO_AVAIL_CHANNEL: u32 = 0x8026_0003;
pub const SCE_AUDIO_ERROR_INVALID_FORMAT: u32 = 0x8026_0005;
pub const SCE_AUDIO_ERROR_INVALID_SIZE: u32 = 0x8026_0008;

/// Maximum queued frames per PSP channel (~180 ms @ 44.1 kHz) so headless or
/// fast-forward runs never build unbounded latency.
const MAX_CHANNEL_QUEUE_FRAMES: usize = 8_192;
const RECOVERY_FRAMES: usize = 64; // ~1.45 ms at 44.1 kHz

/// Keep normal playback at unity gain. SAS already limits layered voices,
/// so reserve the final soft knee for peaks near full scale.
pub(crate) const SOFT_LIMIT_THRESHOLD: i64 = 30_000;
const SOFT_LIMIT_HEADROOM: i64 = 32_767 - SOFT_LIMIT_THRESHOLD;

#[inline]
fn soft_limit_i16(sample: i64) -> i16 {
    let abs = sample.saturating_abs();
    if abs <= SOFT_LIMIT_THRESHOLD {
        return sample as i16;
    }
    let over = abs - SOFT_LIMIT_THRESHOLD;
    let compressed =
        SOFT_LIMIT_THRESHOLD + (over * SOFT_LIMIT_HEADROOM) / (over + SOFT_LIMIT_HEADROOM);
    let limited = compressed.min(32_767);
    if sample < 0 {
        -(limited as i16)
    } else {
        limited as i16
    }
}

fn blend(old: [i32; 2], new: [i32; 2], remaining: usize) -> [i32; 2] {
    std::array::from_fn(|i| {
        new[i] + (old[i] - new[i]) * remaining as i32 / RECOVERY_FRAMES as i32
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelRole {
    General,
    Bgm,
    Sfx,
}

#[derive(Debug)]
struct PspAudioChannel {
    reserved: bool,
    sample_count: usize,
    stereo: bool,
    left_vol: i32,
    right_vol: i32,
    role: ChannelRole,
    next_free_tick: u64,
    last_sample: [i32; 2],
    fade_from: [i32; 2],
    recovery: usize,
    started: bool,
    // PSP gain can approach 2x. Keep that headroom until after host gain
    // and summation, and retain the source role even if the channel is reused.
    queue: VecDeque<([i32; 2], ChannelRole)>,
}

impl Default for PspAudioChannel {
    fn default() -> Self {
        Self {
            reserved: false,
            sample_count: 1024,
            stereo: true,
            left_vol: PSP_AUDIO_VOLUME_MAX,
            right_vol: PSP_AUDIO_VOLUME_MAX,
            role: ChannelRole::General,
            next_free_tick: 0,
            last_sample: [0; 2],
            fade_from: [0; 2],
            recovery: 0,
            started: false,
            queue: VecDeque::with_capacity(2048),
        }
    }
}

#[derive(Default)]
struct MixerInner {
    channels: [PspAudioChannel; PSP_AUDIO_CHANNELS],
    sas_buf_addrs: [u32; 4],
    sas_buf_cursor: usize,
    atrac_buf_addrs: [u32; 4],
    atrac_buf_cursor: usize,
}

/// Shared audio mixer bridging PSP `sceAudio` channels to the host audio stream.
pub struct AudioMixer {
    inner: Mutex<MixerInner>,
    master_vol: AtomicU32,
    bgm_vol: AtomicU32,
    sfx_vol: AtomicU32,
    muted: AtomicBool,
    host_attached: AtomicBool,
}

impl Default for AudioMixer {
    fn default() -> Self {
        Self {
            inner: Mutex::new(MixerInner::default()),
            master_vol: AtomicU32::new(1.0_f32.to_bits()),
            bgm_vol: AtomicU32::new(0.85_f32.to_bits()),
            sfx_vol: AtomicU32::new(1.0_f32.to_bits()),
            muted: AtomicBool::new(false),
            host_attached: AtomicBool::new(false),
        }
    }
}

impl std::fmt::Debug for AudioMixer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioMixer").finish_non_exhaustive()
    }
}

impl AudioMixer {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn set_volumes(&self, master: f32, bgm: f32, sfx: f32) {
        self.master_vol
            .store(master.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
        self.bgm_vol
            .store(bgm.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
        self.sfx_vol
            .store(sfx.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
    }

    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
    }

    /// Marks guest buffer addresses written by `__sceSasCore` so output channels
    /// submitting them inherit `ChannelRole::Sfx`.
    pub fn record_sas_buffer(&self, addr: u32) {
        if addr == 0 {
            return;
        }
        let mut inner = self.inner.lock().unwrap();
        let p = addr & 0x1FFF_FFFF;
        for old in &mut inner.atrac_buf_addrs {
            if *old == p {
                *old = 0;
            }
        }
        if !inner.sas_buf_addrs.contains(&p) {
            let idx = inner.sas_buf_cursor % inner.sas_buf_addrs.len();
            inner.sas_buf_addrs[idx] = p;
            inner.sas_buf_cursor = inner.sas_buf_cursor.wrapping_add(1);
        }
    }

    /// Marks guest buffer addresses written by ATRAC/MPEG decoders so output channels
    /// submitting them inherit `ChannelRole::Bgm`.
    pub fn record_atrac_buffer(&self, addr: u32) {
        if addr == 0 {
            return;
        }
        let mut inner = self.inner.lock().unwrap();
        let p = addr & 0x1FFF_FFFF;
        for old in &mut inner.sas_buf_addrs {
            if *old == p {
                *old = 0;
            }
        }
        if !inner.atrac_buf_addrs.contains(&p) {
            let idx = inner.atrac_buf_cursor % inner.atrac_buf_addrs.len();
            inner.atrac_buf_addrs[idx] = p;
            inner.atrac_buf_cursor = inner.atrac_buf_cursor.wrapping_add(1);
        }
    }

    pub fn reserve(&self, channel: i32, sample_count: i32, format: i32) -> u32 {
        if sample_count <= 0 || sample_count > 4111 || (sample_count & 63) != 0 {
            return SCE_AUDIO_ERROR_INVALID_SIZE;
        }
        let stereo = match format as u32 {
            PSP_AUDIO_FORMAT_STEREO => true,
            PSP_AUDIO_FORMAT_MONO => false,
            _ => return SCE_AUDIO_ERROR_INVALID_FORMAT,
        };
        let mut inner = self.inner.lock().unwrap();
        let idx = if channel < 0 {
            match inner.channels.iter().position(|c| !c.reserved) {
                Some(i) => i,
                None => return SCE_AUDIO_ERROR_NO_AVAIL_CHANNEL,
            }
        } else if (channel as usize) < PSP_AUDIO_CHANNELS {
            let i = channel as usize;
            if inner.channels[i].reserved {
                return SCE_AUDIO_ERROR_NO_AVAIL_CHANNEL;
            }
            i
        } else {
            return SCE_AUDIO_ERROR_INVALID_CHANNEL;
        };

        let ch = &mut inner.channels[idx];
        ch.reserved = true;
        ch.sample_count = sample_count as usize;
        ch.stereo = stereo;
        ch.left_vol = PSP_AUDIO_VOLUME_MAX;
        ch.right_vol = PSP_AUDIO_VOLUME_MAX;
        ch.role = ChannelRole::General;
        ch.next_free_tick = 0;
        ch.last_sample = [0; 2];
        ch.recovery = 0;
        ch.started = false;
        ch.queue.clear();
        idx as u32
    }

    pub fn release(&self, channel: u32) -> u32 {
        let mut inner = self.inner.lock().unwrap();
        let Some(ch) = inner.channels.get_mut(channel as usize) else {
            return SCE_AUDIO_ERROR_INVALID_CHANNEL;
        };
        if !ch.reserved {
            return SCE_AUDIO_ERROR_NOT_INITIALIZED;
        }
        ch.reserved = false;
        ch.last_sample = [0; 2];
        ch.recovery = 0;
        ch.started = false;
        ch.queue.clear();
        0
    }

    pub fn set_data_len(&self, channel: u32, sample_count: i32) -> u32 {
        if sample_count <= 0 || sample_count > 4111 || (sample_count & 63) != 0 {
            return SCE_AUDIO_ERROR_INVALID_SIZE;
        }
        let mut inner = self.inner.lock().unwrap();
        let Some(ch) = inner.channels.get_mut(channel as usize) else {
            return SCE_AUDIO_ERROR_INVALID_CHANNEL;
        };
        if !ch.reserved {
            return SCE_AUDIO_ERROR_NOT_INITIALIZED;
        }
        ch.sample_count = sample_count as usize;
        0
    }

    pub fn change_volume(&self, channel: u32, left_vol: i32, right_vol: i32) -> u32 {
        let mut inner = self.inner.lock().unwrap();
        let Some(ch) = inner.channels.get_mut(channel as usize) else {
            return SCE_AUDIO_ERROR_INVALID_CHANNEL;
        };
        if !ch.reserved {
            return SCE_AUDIO_ERROR_NOT_INITIALIZED;
        }
        if left_vol >= 0 {
            ch.left_vol = left_vol.min(0xFFFF);
        }
        if right_vol >= 0 {
            ch.right_vol = right_vol.min(0xFFFF);
        }
        0
    }

    pub fn change_config(&self, channel: u32, format: i32) -> u32 {
        let stereo = match format as u32 {
            PSP_AUDIO_FORMAT_STEREO => true,
            PSP_AUDIO_FORMAT_MONO => false,
            _ => return SCE_AUDIO_ERROR_INVALID_FORMAT,
        };
        let mut inner = self.inner.lock().unwrap();
        let Some(ch) = inner.channels.get_mut(channel as usize) else {
            return SCE_AUDIO_ERROR_INVALID_CHANNEL;
        };
        if !ch.reserved {
            return SCE_AUDIO_ERROR_NOT_INITIALIZED;
        }
        ch.stereo = stereo;
        0
    }

    pub fn get_rest_len(&self, channel: u32, now_tick: u64, ticks_per_us: u64) -> u32 {
        let inner = self.inner.lock().unwrap();
        let Some(ch) = inner.channels.get(channel as usize) else {
            return SCE_AUDIO_ERROR_INVALID_CHANNEL;
        };
        if !ch.reserved {
            return SCE_AUDIO_ERROR_NOT_INITIALIZED;
        }
        let rem_ticks = ch.next_free_tick.saturating_sub(now_tick);
        ((rem_ticks * u64::from(PSP_AUDIO_SAMPLE_RATE)) / (1_000_000 * ticks_per_us.max(1))) as u32
    }

    /// Submits PCM samples from guest RAM and returns `(status_code, wait_us)`.
    pub fn output_panned(
        &self,
        mem: &PspMemory,
        channel: u32,
        left_vol: i32,
        right_vol: i32,
        buf_ptr: u32,
        now_tick: u64,
        ticks_per_us: u64,
    ) -> (u32, u32) {
        let mut inner = self.inner.lock().unwrap();
        let paddr = buf_ptr & 0x1FFF_FFFF;
        let detected_role = if paddr == 0 {
            None
        } else if inner.sas_buf_addrs.contains(&paddr) {
            Some(ChannelRole::Sfx)
        } else if inner.atrac_buf_addrs.contains(&paddr) {
            Some(ChannelRole::Bgm)
        } else {
            None
        };

        let Some(ch) = inner.channels.get_mut(channel as usize) else {
            return (SCE_AUDIO_ERROR_INVALID_CHANNEL, 0);
        };
        if !ch.reserved {
            return (SCE_AUDIO_ERROR_NOT_INITIALIZED, 0);
        }
        if let Some(role) = detected_role {
            ch.role = role;
        }

        let lv = if left_vol >= 0 {
            left_vol.min(0xFFFF)
        } else {
            ch.left_vol
        };
        let rv = if right_vol >= 0 {
            right_vol.min(0xFFFF)
        } else {
            ch.right_vol
        };
        let samples = ch.sample_count;
        let stereo = ch.stereo;

        if buf_ptr != 0 {
            let needed = samples * if stereo { 4 } else { 2 };
            if let Some(raw) = mem.read_slice(buf_ptr, needed) {
                let excess = ch
                    .queue
                    .len()
                    .saturating_add(samples)
                    .saturating_sub(MAX_CHANNEL_QUEUE_FRAMES);
                if excess > 0 {
                    // Bound latency. Crossfade from the last audible frame
                    // after applying each source's own volume.
                    if ch.started {
                        ch.recovery = RECOVERY_FRAMES;
                    }
                    ch.queue.drain(..excess);
                }
                for chunk in raw.chunks_exact(if stereo { 4 } else { 2 }) {
                    let left = i32::from(i16::from_le_bytes([chunk[0], chunk[1]]));
                    let right = if stereo {
                        i32::from(i16::from_le_bytes([chunk[2], chunk[3]]))
                    } else {
                        left
                    };
                    let frame = [(left * lv) >> 15, (right * rv) >> 15];
                    ch.queue.push_back((frame, ch.role));
                }
            }
        }

        // Virtual PSP hardware pacing: allow double-buffering (1 queued chunk ahead),
        // then delay caller until the previous chunk finishes draining at 44.1 kHz.
        let ticks_per_sec = 1_000_000 * ticks_per_us.max(1);
        let sample_ticks = (samples as u64 * ticks_per_sec) / u64::from(PSP_AUDIO_SAMPLE_RATE);
        let wait_ticks = ch.next_free_tick.saturating_sub(now_tick);
        let mut wait_us = (wait_ticks / ticks_per_us.max(1)) as u32;
        // If the real device falls behind the virtual clock, allow enough
        // drain time for the next block. Limit extra delay to one callback
        // (~10 ms) so a stalled device cannot block the guest indefinitely.
        if buf_ptr != 0 && self.is_host_attached() {
            let needed = (ch.queue.len() + samples).saturating_sub(MAX_CHANNEL_QUEUE_FRAMES);
            let drain_us = (needed as u64 * 1_000_000).div_ceil(u64::from(PSP_AUDIO_SAMPLE_RATE));
            wait_us = wait_us.max((drain_us as u32).min(wait_us.saturating_add(10_000)));
        }
        ch.next_free_tick = ch.next_free_tick.max(now_tick) + sample_ticks;
        (samples as u32, wait_us)
    }

    /// Mixes queued audio from all reserved PSP channels into interleaved 44.1 kHz stereo `i16`.
    pub fn mix_interleaved_i16(&self, out: &mut [i16]) {
        if self.muted.load(Ordering::Relaxed) {
            let mut inner = self.inner.lock().unwrap();
            let frames = out.len() / 2;
            for ch in &mut inner.channels {
                let n = frames.min(ch.queue.len());
                ch.queue.drain(..n);
                ch.last_sample = [0; 2];
                ch.recovery = RECOVERY_FRAMES;
            }
            out.fill(0);
            return;
        }

        let master = f32::from_bits(self.master_vol.load(Ordering::Relaxed));
        let bgm = f32::from_bits(self.bgm_vol.load(Ordering::Relaxed));
        let sfx = f32::from_bits(self.sfx_vol.load(Ordering::Relaxed));
        let g_general = (master * 65536.0) as i64;
        let g_bgm = (master * bgm * 65536.0) as i64;
        let g_sfx = (master * sfx * 65536.0) as i64;

        let mut inner = self.inner.lock().unwrap();
        for pair in out.chunks_exact_mut(2) {
            let mut acc_l: i64 = 0;
            let mut acc_r: i64 = 0;
            for ch in &mut inner.channels {
                if !ch.reserved {
                    continue;
                }
                let sample = if let Some((s, role)) = ch.queue.pop_front() {
                    ch.started = true;
                    let gain = match role {
                        ChannelRole::General => g_general,
                        ChannelRole::Bgm => g_bgm,
                        ChannelRole::Sfx => g_sfx,
                    };
                    let s = s.map(|v| ((i64::from(v) * gain) >> 16) as i32);
                    let s = if ch.recovery > 0 {
                        if ch.recovery == RECOVERY_FRAMES {
                            ch.fade_from = ch.last_sample;
                        }
                        let mixed = blend(ch.fade_from, s, ch.recovery);
                        ch.recovery -= 1;
                        mixed
                    } else {
                        s
                    };
                    ch.last_sample = s;
                    s
                } else if ch.started {
                    ch.recovery = RECOVERY_FRAMES;
                    if ch.last_sample == [0; 2] {
                        continue;
                    }
                    // Exponentially decay held sample on brief underrun to avoid hard click/pop steps.
                    let decay = |v: i32| v * 31 / 32;
                    let s = [decay(ch.last_sample[0]), decay(ch.last_sample[1])];
                    ch.last_sample = s;
                    s
                } else {
                    continue;
                };
                acc_l += i64::from(sample[0]);
                acc_r += i64::from(sample[1]);
            }
            pair[0] = soft_limit_i16(acc_l);
            pair[1] = soft_limit_i16(acc_r);
        }
    }

    pub fn is_host_attached(&self) -> bool {
        self.host_attached.load(Ordering::Relaxed)
    }
}

/// Active OS audio output handle. Audio playback stops cleanly when dropped.
pub struct AudioOutput {
    mixer: Arc<AudioMixer>,
    #[cfg(windows)]
    stop: Arc<AtomicBool>,
    #[cfg(windows)]
    thread: Option<std::thread::JoinHandle<()>>,
    #[cfg(target_os = "android")]
    _stream: ndk::audio::AudioStream,
    #[cfg(target_os = "android")]
    needs_restart: Arc<AtomicBool>,
}

impl AudioOutput {
    /// Opens the platform host audio stream at 44.1 kHz stereo 16-bit PCM.
    pub fn start(mixer: Arc<AudioMixer>) -> Option<Self> {
        #[cfg(windows)]
        {
            Self::start_windows(mixer)
        }
        #[cfg(target_os = "android")]
        {
            Self::start_android(mixer)
        }
        #[cfg(not(any(windows, target_os = "android")))]
        {
            let _ = mixer;
            None
        }
    }

    /// Reopens the output stream if initial startup failed or the backend reported a disconnect.
    pub fn ensure_running(slot: &mut Option<Self>, mixer: &Arc<AudioMixer>) {
        #[cfg(target_os = "android")]
        {
            let restart = slot
                .as_ref()
                .is_none_or(|out| out.needs_restart.load(Ordering::Acquire));
            if restart {
                *slot = None;
                *slot = Self::start_android(Arc::clone(mixer));
            }
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (slot, mixer);
        }
    }

    #[cfg(windows)]
    fn start_windows(mixer: Arc<AudioMixer>) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let thread_mixer = Arc::clone(&mixer);
        let thread_stop = Arc::clone(&stop);

        let handle = std::thread::Builder::new()
            .name("mhp3rd-audio".into())
            .spawn(move || {
                win_audio::run_waveout(thread_mixer, thread_stop, tx);
            })
            .ok()?;

        if rx.recv().unwrap_or(false) {
            mixer.host_attached.store(true, Ordering::Relaxed);
            Some(Self {
                mixer,
                stop,
                thread: Some(handle),
            })
        } else {
            stop.store(true, Ordering::Relaxed);
            let _ = handle.join();
            None
        }
    }

    #[cfg(target_os = "android")]
    fn start_android(mixer: Arc<AudioMixer>) -> Option<Self> {
        use ndk::audio::{
            AudioCallbackResult, AudioDirection, AudioFormat, AudioPerformanceMode,
            AudioSharingMode, AudioStreamBuilder,
        };
        // Retry briefly on first boot while Android's audio HAL/focus finishes settling.
        for attempt in 0..3 {
            let needs_restart = Arc::new(AtomicBool::new(false));
            let err_flag = Arc::clone(&needs_restart);
            let cb_mixer = Arc::clone(&mixer);
            let opened = AudioStreamBuilder::new().ok().and_then(|builder| {
                builder
                    .direction(AudioDirection::Output)
                    .sharing_mode(AudioSharingMode::Shared)
                    .format(AudioFormat::PCM_I16)
                    .channel_count(2)
                    .sample_rate(PSP_AUDIO_SAMPLE_RATE as i32)
                    .buffer_capacity_in_frames(8192)
                    // Use standard AudioFlinger-buffered mode instead of LowLatency so 44.1 kHz
                    // opens reliably on 48 kHz OEM HALs and avoids burst underrun crackling.
                    .performance_mode(AudioPerformanceMode::None)
                    .data_callback(Box::new(move |_stream, data, num_frames| {
                        if !data.is_null() && num_frames > 0 {
                            let samples = (num_frames as usize) * 2;
                            let slice = unsafe {
                                std::slice::from_raw_parts_mut(data as *mut i16, samples)
                            };
                            cb_mixer.mix_interleaved_i16(slice);
                        }
                        AudioCallbackResult::Continue
                    }))
                    .error_callback(Box::new(move |_stream, _err| {
                        err_flag.store(true, Ordering::Release);
                    }))
                    .open_stream()
                    .ok()
            });
            if let Some(stream) = opened {
                let cap = stream.buffer_capacity_in_frames().max(2048);
                let burst = stream.frames_per_burst().max(512);
                let target_buf = (burst * 4).clamp(2048, cap);
                let _ = stream.set_buffer_size_in_frames(target_buf);
                if stream.request_start().is_ok() {
                    eprintln!("AAudio started (attempt={attempt}, cap={cap}, burst={burst}, target_buf={target_buf})");
                    mixer.host_attached.store(true, Ordering::Relaxed);
                    return Some(Self {
                        mixer,
                        _stream: stream,
                        needs_restart,
                    });
                }
            }
            eprintln!("AAudio open/start attempt {attempt} failed");
            if attempt < 2 {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        None
    }
}

impl Drop for AudioOutput {
    fn drop(&mut self) {
        self.mixer.host_attached.store(false, Ordering::Relaxed);
        #[cfg(windows)]
        {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(handle) = self.thread.take() {
                let _ = handle.join();
            }
        }
    }
}

#[cfg(windows)]
mod win_audio {
    use super::*;
    use std::mem::size_of;
    use std::sync::mpsc::SyncSender;
    use std::time::Duration;
    use windows::core::PSTR;
    use windows::Win32::Media::Audio::{
        waveOutClose, waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader,
        waveOutWrite, CALLBACK_NULL, HWAVEOUT, WAVEFORMATEX, WAVEHDR, WAVE_MAPPER, WHDR_DONE,
    };

    const BUFFER_COUNT: usize = 4;
    const FRAMES_PER_BUF: usize = 441; // 10 ms @ 44.1 kHz
    const SAMPLES_PER_BUF: usize = FRAMES_PER_BUF * 2;

    pub fn run_waveout(mixer: Arc<AudioMixer>, stop: Arc<AtomicBool>, ready: SyncSender<bool>) {
        let wfx = WAVEFORMATEX {
            wFormatTag: 1, // WAVE_FORMAT_PCM
            nChannels: 2,
            nSamplesPerSec: PSP_AUDIO_SAMPLE_RATE,
            nAvgBytesPerSec: PSP_AUDIO_SAMPLE_RATE * 4,
            nBlockAlign: 4,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut hwo = HWAVEOUT::default();
        let res = unsafe { waveOutOpen(Some(&mut hwo), WAVE_MAPPER, &wfx, 0, 0, CALLBACK_NULL) };
        if res != 0 {
            let _ = ready.send(false);
            return;
        }
        let _ = ready.send(true);

        let mut pcm_bufs: Vec<Vec<i16>> = (0..BUFFER_COUNT)
            .map(|_| vec![0i16; SAMPLES_PER_BUF])
            .collect();
        let mut hdrs: Vec<WAVEHDR> = pcm_bufs
            .iter_mut()
            .map(|buf| WAVEHDR {
                lpData: PSTR(buf.as_mut_ptr() as *mut u8),
                dwBufferLength: (buf.len() * size_of::<i16>()) as u32,
                ..Default::default()
            })
            .collect();

        for hdr in &mut hdrs {
            unsafe {
                waveOutPrepareHeader(hwo, hdr, size_of::<WAVEHDR>() as u32);
            }
        }

        // `waveOutPrepareHeader` clears `WHDR_DONE` and sets `WHDR_PREPARED`, so track
        // initial submission explicitly before relying on `WHDR_DONE` completions.
        let mut primed = [false; BUFFER_COUNT];
        while !stop.load(Ordering::Relaxed) {
            let mut submitted = false;
            for i in 0..BUFFER_COUNT {
                if !primed[i] || (hdrs[i].dwFlags & WHDR_DONE) != 0 {
                    mixer.mix_interleaved_i16(&mut pcm_bufs[i]);
                    let rc = unsafe {
                        waveOutWrite(hwo, &mut hdrs[i], size_of::<WAVEHDR>() as u32)
                    };
                    if rc == 0 {
                        primed[i] = true;
                        submitted = true;
                    }
                }
            }
            if !submitted {
                std::thread::sleep(Duration::from_millis(3));
            }
        }

        unsafe {
            waveOutReset(hwo);
            for hdr in &mut hdrs {
                waveOutUnprepareHeader(hwo, hdr, size_of::<WAVEHDR>() as u32);
            }
            waveOutClose(hwo);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::RAM_BASE;

    #[test]
    fn reserves_releases_and_mixes_panned_channels() {
        let mixer = AudioMixer::new();
        let ch0 = mixer.reserve(-1, 256, PSP_AUDIO_FORMAT_STEREO as i32);
        let ch1 = mixer.reserve(-1, 256, PSP_AUDIO_FORMAT_MONO as i32);
        assert_eq!(ch0, 0);
        assert_eq!(ch1, 1);

        let mut mem = PspMemory::new();
        let buf0 = RAM_BASE;
        let buf1 = RAM_BASE + 0x1000;
        for i in 0..256u32 {
            mem.write_u16(buf0 + i * 4, 1000u16);
            mem.write_u16(buf0 + i * 4 + 2, 2000u16);
            mem.write_u16(buf1 + i * 2, 500u16);
        }
        mixer.record_atrac_buffer(buf0);
        mixer.record_sas_buffer(buf1);
        mixer.set_volumes(1.0, 0.5, 1.0);

        let (n0, _) = mixer.output_panned(&mem, ch0, 0x8000, 0x8000, buf0, 0, 1);
        let (n1, _) = mixer.output_panned(&mem, ch1, 0x8000, 0x4000, buf1, 0, 1);
        assert_eq!(n0, 256);
        assert_eq!(n1, 256);

        let mut out = vec![0i16; 8];
        mixer.mix_interleaved_i16(&mut out);
        assert_eq!((out[0], out[1]), (1000, 1250));
        assert_eq!(mixer.release(ch0), 0);
        assert_eq!(mixer.release(ch1), 0);
    }

    #[test]
    fn boosted_pcm_keeps_headroom_until_master_volume_is_applied() {
        let mixer = AudioMixer::new();
        let ch = mixer.reserve(-1, 64, PSP_AUDIO_FORMAT_STEREO as i32);
        let mut mem = PspMemory::new();
        mem.write_u16(RAM_BASE, 28_000);
        mem.write_u16(RAM_BASE + 2, (-28_000i16) as u16);
        mixer.set_volumes(0.5, 1.0, 1.0);
        mixer.output_panned(&mem, ch, 0xc000, 0xc000, RAM_BASE, 0, 1);
        let mut out = [0; 2];
        mixer.mix_interleaved_i16(&mut out);
        assert_eq!(out, [21_000, -21_000]);
    }

    #[test]
    fn reused_buffer_keeps_each_queued_blocks_original_volume_group() {
        let mixer = AudioMixer::new();
        let ch = mixer.reserve(-1, 64, PSP_AUDIO_FORMAT_MONO as i32);
        let mut mem = PspMemory::new();
        for i in 0..64 {
            mem.write_u16(RAM_BASE + 2 * i, 12_000);
        }
        mixer.set_volumes(1.0, 0.25, 1.0);
        mixer.record_sas_buffer(RAM_BASE);
        mixer.output_panned(&mem, ch, -1, -1, RAM_BASE, 0, 1);
        mixer.record_atrac_buffer(RAM_BASE);
        mixer.output_panned(&mem, ch, -1, -1, RAM_BASE, 0, 1);
        let mut out = [0; 256];
        mixer.mix_interleaved_i16(&mut out);
        assert_eq!(out[..128], [12_000; 128]);
        assert_eq!(out[128..], [3_000; 128]);
    }

    #[test]
    fn channel_underrun_decays_smoothly_instead_of_clicking() {
        let mixer = AudioMixer::new();
        let ch = mixer.reserve(-1, 64, PSP_AUDIO_FORMAT_STEREO as i32);
        let mut mem = PspMemory::new();
        for i in 0..64u32 {
            mem.write_u16(RAM_BASE + i * 4, 16_000u16);
            mem.write_u16(RAM_BASE + i * 4 + 2, 16_000u16);
        }
        mixer.output_panned(&mem, ch, 0x8000, 0x8000, RAM_BASE, 0, 1);
        let mut out = vec![0i16; 68 * 2];
        mixer.mix_interleaved_i16(&mut out);
        let last_real = out[63 * 2];
        let first_dry = out[64 * 2];
        assert_eq!(last_real, 16_000);
        // Must decay gently instead of jumping straight to 0.
        assert!(first_dry > last_real / 2 && first_dry < last_real);
        assert_eq!(mixer.release(ch), 0);
    }

    #[test]
    fn full_device_queue_requests_bounded_drain_time_only_when_attached() {
        let mem = PspMemory::new();
        for attached in [false, true] {
            let mixer = AudioMixer::new();
            mixer.host_attached.store(attached, Ordering::Relaxed);
            let ch = mixer.reserve(-1, 4096, PSP_AUDIO_FORMAT_MONO as i32);
            let submit = |tick| mixer.output_panned(&mem, ch, -1, -1, RAM_BASE, tick, 1).1;
            assert_eq!(submit(0), 0);
            assert_eq!(submit(100_000), if attached { 10_000 } else { 0 });
            mixer.mix_interleaved_i16(&mut [0; 16_384]);
            assert_eq!(submit(200_000), 0);
        }
    }

    #[test]
    fn underrun_and_overflow_rejoin_without_a_full_scale_step() {
        for overflow in [false, true] {
            let mixer = AudioMixer::new();
            let ch = mixer.reserve(-1, 64, PSP_AUDIO_FORMAT_MONO as i32);
            let mut mem = PspMemory::new();
            let submit = |mem: &mut PspMemory, value: i16| {
                for i in 0..64 {
                    mem.write_u16(RAM_BASE + i * 2, value as u16);
                }
                mixer.output_panned(mem, ch, -1, -1, RAM_BASE, 0, 1);
            };
            submit(&mut mem, 20_000);
            mixer.mix_interleaved_i16(&mut [0; 128]);
            let mut previous = 20_000;
            if overflow {
                submit(&mut mem, 20_000);
                for _ in 0..MAX_CHANNEL_QUEUE_FRAMES / 64 {
                    submit(&mut mem, -20_000);
                }
                let inner = mixer.inner.lock().unwrap();
                assert_eq!(inner.channels[0].queue.len(), MAX_CHANNEL_QUEUE_FRAMES);
            } else {
                let mut gap = [0; 16];
                mixer.mix_interleaved_i16(&mut gap);
                previous = gap[14];
                submit(&mut mem, -20_000);
                submit(&mut mem, -20_000);
            }
            let mut out = [0; 130];
            mixer.mix_interleaved_i16(&mut out[..12]);
            mixer.mix_interleaved_i16(&mut out[12..]);
            assert_eq!(out[0], previous);
            assert_eq!(out[128], -20_000);
            assert!(out.windows(2).all(|p| p[0].abs_diff(p[1]) <= 625));
        }
    }

    #[test]
    fn soft_limiter_prevents_hard_clipping_and_overflow() {
        assert_eq!(soft_limit_i16(10_000), 10_000);
        assert_eq!(soft_limit_i16(-22_528), -22_528);
        let compressed = soft_limit_i16(40_000);
        assert!(compressed > 30_000 && compressed < 32_767);
        let extreme = soft_limit_i16(1_000_000);
        assert!(extreme > compressed);
        assert_eq!(soft_limit_i16(-1_000_000), -extreme);
    }

    #[cfg(windows)]
    #[test]
    fn windows_waveout_drains_queued_audio() {
        let mixer = AudioMixer::new();
        let Some(_out) = AudioOutput::start(Arc::clone(&mixer)) else {
            return;
        };
        let ch = mixer.reserve(-1, 2048, PSP_AUDIO_FORMAT_STEREO as i32);
        assert_eq!(ch, 0);
        let mut mem = PspMemory::new();
        let buf = RAM_BASE;
        for i in 0..2048u32 {
            mem.write_u16(buf + i * 4, 0u16);
            mem.write_u16(buf + i * 4 + 2, 0u16);
        }
        mixer.output_panned(&mem, ch, 0x8000, 0x8000, buf, 0, 1);
        mixer.output_panned(&mem, ch, 0x8000, 0x8000, buf, 0, 1);
        std::thread::sleep(std::time::Duration::from_millis(80));
        let remaining = mixer.inner.lock().unwrap().channels[ch as usize].queue.len();
        assert!(
            remaining < 4096,
            "Expected waveOut loop to submit and drain audio frames, remaining={remaining}"
        );
    }
}
