use std::collections::VecDeque;

use crate::memory::PspMemory;

pub const SCE_MPEG_ERROR_NO_DATA: u32 = 0x8061_8001;
const PACKET_SIZE: usize = 2048;
pub(crate) const ATRAC_ES_SIZE: usize = 2112;
pub(crate) const ATRAC_PCM_SIZE: usize = 2048 * 2 * 2;

#[derive(Clone)]
pub struct Yuv420Frame {
    pub width: u32,
    pub height: u32,
    /// Tightly packed planar Y (w*h), U ((w/2)*(h/2)), V ((w/2)*(h/2)).
    pub yuv: Vec<u8>,
}

struct AvcAccessUnit {
    pts: u32,
    data: Vec<u8>,
}

struct AtracAccessUnit {
    pts: u32,
    data: Vec<u8>,
}

#[derive(Default)]
struct PsDemuxer {
    expected_stream_bytes: u64,
    fed_bytes: u64,
    avc_es: Vec<u8>,
    avc_pes_pts: Vec<(usize, u32)>,
    avc_queue: VecDeque<AvcAccessUnit>,
    atrac_es: Vec<u8>,
    atrac_pes_pts: Vec<(usize, u32)>,
    atrac_stream_id: Option<u8>,
    atrac_queue: VecDeque<AtracAccessUnit>,
    last_avc_pts: u32,
    last_atrac_pts: u32,
    saw_atrac: bool,
    finalized: bool,
}

impl PsDemuxer {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn is_eof(&self) -> bool {
        self.expected_stream_bytes > 0 && self.fed_bytes >= self.expected_stream_bytes
    }

    fn feed_packets(&mut self, bytes: &[u8]) {
        self.fed_bytes += bytes.len() as u64;
        for pack in bytes.chunks_exact(PACKET_SIZE) {
            self.parse_pack(pack);
        }
        self.extract_avc_aus(self.is_eof());
    }

    fn parse_pack(&mut self, pack: &[u8]) {
        if pack.len() < 14 || &pack[0..4] != b"\x00\x00\x01\xBA" {
            return;
        }
        let stuffing = (pack[13] & 0x07) as usize;
        let mut p = 14 + stuffing;
        while p + 6 <= pack.len() {
            if &pack[p..p + 3] != b"\x00\x00\x01" {
                break;
            }
            let stream_id = pack[p + 3];
            let pes_len = u16::from_be_bytes([pack[p + 4], pack[p + 5]]) as usize;
            let pes_end = (p + 6 + pes_len).min(pack.len());
            match stream_id {
                0xBB => {
                    // System header
                }
                0xE0..=0xEF => {
                    if p + 9 <= pes_end {
                        let flags = pack[p + 7];
                        let hdr_len = pack[p + 8] as usize;
                        let mut pts = None;
                        if (flags & 0x80) != 0 && p + 14 <= pes_end {
                            pts = Some(parse_pes_timestamp(&pack[p + 9..p + 14]));
                        }
                        let payload_start = p + 9 + hdr_len;
                        if payload_start < pes_end {
                            if let Some(pts_val) = pts {
                                self.avc_pes_pts.push((self.avc_es.len(), pts_val));
                            }
                            self.avc_es.extend_from_slice(&pack[payload_start..pes_end]);
                        }
                    }
                }
                0xBD => {
                    // Private stream 1 (ATRAC3+ audio)
                    if p + 9 <= pes_end {
                        let flags = pack[p + 7];
                        let hdr_len = pack[p + 8] as usize;
                        let mut pts = None;
                        if (flags & 0x80) != 0 && p + 14 <= pes_end {
                            pts = Some(parse_pes_timestamp(&pack[p + 9..p + 14]));
                        }
                        let payload_start = p + 9 + hdr_len;
                        if payload_start < pes_end {
                            self.feed_atrac(&pack[payload_start..pes_end], pts);
                        }
                    }
                }
                _ => {}
            }
            p = pes_end;
        }
    }

    fn feed_atrac(&mut self, packet: &[u8], pts: Option<u32>) {
        // The private-stream header gives the offset of its first complete
        // ATRAC header. Audio payloads can continue a frame from an earlier PES.
        let [stream_id, _, offset_hi, offset_lo, payload @ ..] = packet else {
            return;
        };
        if *stream_id >= 0x10 || *self.atrac_stream_id.get_or_insert(*stream_id) != *stream_id {
            return;
        }
        self.saw_atrac = true;
        if let Some(pts) = pts {
            let offset = usize::from(u16::from_be_bytes([*offset_hi, *offset_lo]));
            if offset < payload.len() {
                self.atrac_pes_pts.push((self.atrac_es.len() + offset, pts));
            }
        }
        self.atrac_es.extend_from_slice(payload);
        let mut consumed = 0;
        while let Some(header) = self.atrac_es.get(consumed..consumed + 8) {
            if header[..2] != [0x0f, 0xd0] {
                consumed += 1;
                continue;
            }
            let code = usize::from(u16::from_be_bytes([header[2], header[3]]));
            let frame_len = (code & 0x3ff) * 8 + 16;
            if consumed + frame_len > self.atrac_es.len() {
                break;
            }
            let pts = self
                .atrac_pes_pts
                .iter()
                .find(|(offset, _)| *offset == consumed)
                .map_or_else(|| self.last_atrac_pts.wrapping_add(4180), |(_, pts)| *pts);
            // Strip the eight-byte PSMF header after reassembling the whole frame.
            self.atrac_queue.push_back(AtracAccessUnit {
                pts,
                data: self.atrac_es[consumed + 8..consumed + frame_len].to_vec(),
            });
            self.last_atrac_pts = pts;
            consumed += frame_len;
        }
        self.atrac_es.drain(..consumed);
        self.atrac_pes_pts.retain_mut(|(offset, _)| {
            if let Some(next) = offset.checked_sub(consumed) {
                *offset = next;
                true
            } else {
                false
            }
        });
    }

    fn extract_avc_aus(&mut self, flush_final: bool) {
        // PSP PSMF H.264 frames are delimited by NAL type 9 (Access Unit Delimiter).
        let mut aud_positions = Vec::new();
        let mut i = 0;
        while i + 4 < self.avc_es.len() {
            if self.avc_es[i] == 0 && self.avc_es[i + 1] == 0 && self.avc_es[i + 2] == 1 {
                if (self.avc_es[i + 3] & 0x1F) == 9 {
                    let start = if i > 0 && self.avc_es[i - 1] == 0 {
                        i - 1
                    } else {
                        i
                    };
                    if aud_positions.last().copied() != Some(start) {
                        aud_positions.push(start);
                    }
                }
                i += 4;
            } else {
                i += 1;
            }
        }

        if aud_positions.len() >= 2 {
            let mut emitted_end = 0;
            for win in aud_positions.windows(2) {
                let start = win[0];
                let end = win[1];
                let pts = self.pts_for_range(start, end);
                self.avc_queue.push_back(AvcAccessUnit {
                    pts,
                    data: self.avc_es[start..end].to_vec(),
                });
                emitted_end = end;
            }
            if emitted_end > 0 {
                self.avc_es.drain(..emitted_end);
                self.avc_pes_pts.retain_mut(|(off, _)| {
                    if *off >= emitted_end {
                        *off -= emitted_end;
                        true
                    } else {
                        false
                    }
                });
            }
        }

        if flush_final && !self.finalized {
            self.finalized = true;
            if let Some(&start) = aud_positions.last() {
                // After draining earlier AUs, remaining bytes start at 0 (or aud_positions.last() - emitted_end).
                let rem_start = if aud_positions.len() >= 2 { 0 } else { start };
                if rem_start < self.avc_es.len() {
                    let pts = self.pts_for_range(rem_start, self.avc_es.len());
                    self.avc_queue.push_back(AvcAccessUnit {
                        pts,
                        data: self.avc_es[rem_start..].to_vec(),
                    });
                }
                self.avc_es.clear();
                self.avc_pes_pts.clear();
            }
        }
    }

    fn pts_for_range(&mut self, start: usize, end: usize) -> u32 {
        if let Some(&(_, pts)) = self
            .avc_pes_pts
            .iter()
            .find(|&&(off, _)| off >= start && off < end)
        {
            self.last_avc_pts = pts;
            pts
        } else {
            let pts = self.last_avc_pts.wrapping_add(3003);
            self.last_avc_pts = pts;
            pts
        }
    }
}

fn parse_pes_timestamp(b: &[u8]) -> u32 {
    let p32 = ((b[0] as u64 & 0x0E) << 29)
        | ((b[1] as u64) << 22)
        | (((b[2] as u64) & 0xFE) << 14)
        | ((b[3] as u64) << 7)
        | ((b[4] as u64) >> 1);
    p32 as u32
}

pub struct MpegState {
    pub initialized: bool,
    pub active: bool,
    pub mpeg_addr: u32,
    pub ringbuffer_addr: u32,
    pub ringbuffer_packets: u32,
    pub ringbuffer_data: u32,
    pub ringbuffer_cb: u32,
    pub ringbuffer_cb_param: u32,
    pub width: u32,
    pub height: u32,
    pub next_stream_id: u32,
    pub next_es_buf: u32,
    demuxer: PsDemuxer,
    atrac_decoder: Option<libatrac::Atrac3PlusDecoder>,
    decoder: H264Decoder,
    decoded_frames: VecDeque<Yuv420Frame>,
    last_frame: Option<Yuv420Frame>,
    drain_sent: bool,
    audio_vblank_accum: u32,
    skip_button_down: bool,
    skip_requested: bool,
}

impl Default for MpegState {
    fn default() -> Self {
        Self {
            initialized: false,
            active: false,
            mpeg_addr: 0,
            ringbuffer_addr: 0,
            ringbuffer_packets: 0,
            ringbuffer_data: 0,
            ringbuffer_cb: 0,
            ringbuffer_cb_param: 0,
            width: 480,
            height: 272,
            next_stream_id: 1,
            next_es_buf: 0x09F0_0000,
            demuxer: PsDemuxer::default(),
            atrac_decoder: None,
            decoder: H264Decoder::new(),
            decoded_frames: VecDeque::new(),
            last_frame: None,
            drain_sent: false,
            audio_vblank_accum: 0,
            skip_button_down: false,
            skip_requested: false,
        }
    }
}

impl MpegState {
    pub fn reset_stream(&mut self) {
        self.demuxer.reset();
        self.atrac_decoder = None;
        self.decoder.reset();
        self.decoded_frames.clear();
        self.last_frame = None;
        self.drain_sent = false;
        self.audio_vblank_accum = 0;
        self.skip_requested = false;
    }

    pub(crate) fn observe_skip_button(&mut self, pressed: bool) {
        if pressed && !self.skip_button_down {
            self.request_skip();
        }
        self.skip_button_down = pressed;
    }

    pub fn request_skip(&mut self) {
        if self.active {
            // Let the guest drain and close the stream through its normal EOF
            // path while the runtime omits decode and wall-clock delays.
            self.skip_requested = true;
            self.decoded_frames.clear();
        }
    }

    pub fn skip_requested(&self) -> bool {
        self.skip_requested
    }

    pub fn is_playing(&self) -> bool {
        self.active
    }

    pub fn next_audio_wait_vblanks(&mut self) -> u8 {
        self.audio_vblank_accum += 4180;
        let frames = (self.audio_vblank_accum / 1500) as u8;
        self.audio_vblank_accum %= 1500;
        frames.max(1)
    }

    pub fn set_stream_size(&mut self, size_bytes: u32) {
        self.demuxer.expected_stream_bytes = size_bytes as u64;
    }

    pub fn ringbuffer_construct(
        &mut self,
        rb_addr: u32,
        packets: u32,
        data: u32,
        cb: u32,
        cb_param: u32,
    ) {
        self.ringbuffer_addr = rb_addr;
        self.ringbuffer_packets = packets;
        self.ringbuffer_data = data;
        self.ringbuffer_cb = cb;
        self.ringbuffer_cb_param = cb_param;
    }

    pub fn available_packets(&self) -> u32 {
        // Keep backpressure when plenty of AUs are already buffered so the feeder
        // thread does not spin ahead of playback or starve.
        let queued_aus = self.demuxer.avc_queue.len() as u32;
        if queued_aus >= 48 {
            0
        } else {
            self.ringbuffer_packets.min(64)
        }
    }

    pub fn push_ringbuffer_bytes(&mut self, bytes: &[u8]) {
        self.demuxer.feed_packets(bytes);
    }

    pub fn pop_avc_au(&mut self, mem: &mut PspMemory, au_addr: u32) -> bool {
        if let Some(au) = self.demuxer.avc_queue.pop_front() {
            if au_addr != 0 {
                mem.write_u32(au_addr, 0);
                mem.write_u32(au_addr + 4, au.pts);
                mem.write_u32(au_addr + 8, 0);
                mem.write_u32(au_addr + 12, au.pts);
                mem.write_u32(au_addr + 20, au.data.len() as u32);
            }
            if !self.skip_requested {
                let new_frames = self.decoder.decode_au(&au.data);
                self.decoded_frames.extend(new_frames);
            }
            true
        } else {
            false
        }
    }

    pub fn pop_atrac_au(&mut self, mem: &mut PspMemory, au_addr: u32) -> bool {
        if let Some(au) = self.demuxer.atrac_queue.pop_front() {
            if au_addr != 0 {
                let es = mem.read_u32(au_addr + 16);
                let len = au.data.len();
                if len <= ATRAC_ES_SIZE && mem.is_valid_range(es, len) {
                    mem.write_bytes(es, &au.data);
                    mem.write_u32(au_addr + 20, len as u32);
                } else {
                    mem.write_u32(au_addr + 20, 0);
                }
                mem.write_u32(au_addr, 0);
                mem.write_u32(au_addr + 4, au.pts);
                mem.write_u32(au_addr + 8, 0);
                mem.write_u32(au_addr + 12, au.pts);
            }
            true
        } else if !self.demuxer.saw_atrac && !self.demuxer.is_eof() && !self.demuxer.avc_queue.is_empty() {
            // Silent video stream: keep audio PTS synced to video PTS so A/V sync does not stall.
            let pts = self.demuxer.last_atrac_pts.wrapping_add(4180);
            self.demuxer.last_atrac_pts = pts;
            if au_addr != 0 {
                mem.write_u32(au_addr + 20, 0);
                mem.write_u32(au_addr, 0);
                mem.write_u32(au_addr + 4, pts);
                mem.write_u32(au_addr + 8, 0);
                mem.write_u32(au_addr + 12, pts);
            }
            true
        } else {
            false
        }
    }

    pub fn decode_atrac(&mut self, mem: &mut PspMemory, au: u32, out: u32, init: bool) {
        if init {
            self.atrac_decoder = None;
        }
        if !mem.is_valid_range(out, ATRAC_PCM_SIZE) {
            return;
        }
        let mut pcm = [0i16; ATRAC_PCM_SIZE / 2];
        if !self.skip_requested && self.decode_atrac_frame(mem, au, &mut pcm).is_some() {
            mem.write_bytes(out, bytemuck::cast_slice(&pcm));
        } else {
            self.atrac_decoder = None;
            mem.fill_bytes(out, 0, ATRAC_PCM_SIZE);
        }
    }

    fn decode_atrac_frame(&mut self, mem: &PspMemory, au: u32, pcm: &mut [i16]) -> Option<()> {
        if !mem.is_valid_range(au, 24) {
            return None;
        }
        let es = mem.read_u32(au + 16);
        let len = mem.read_u32(au + 20) as usize;
        if !(8..=ATRAC_ES_SIZE).contains(&len) || len % 8 != 0 {
            return None;
        }
        let frame = mem.read_slice(es, len)?;
        // Keep synthesis history across consecutive stereo frames.
        if self.atrac_decoder.as_ref().map(|d| d.frame_bytes()) != Some(len) {
            self.atrac_decoder = libatrac::Atrac3PlusDecoder::new(2, len).ok();
        }
        self.atrac_decoder.as_mut()?.decode_i16(frame, pcm).ok()?;
        Some(())
    }

    pub fn take_decoded_frame(&mut self) -> Option<Yuv420Frame> {
        if let Some(frame) = self.decoded_frames.pop_front() {
            self.width = frame.width;
            self.height = frame.height;
            self.last_frame = Some(frame.clone());
            Some(frame)
        } else {
            None
        }
    }

    pub fn drain_decoded_frame(&mut self) -> Option<Yuv420Frame> {
        if self.skip_requested {
            return None;
        }
        if !self.drain_sent {
            self.drain_sent = true;
            let drained = self.decoder.drain();
            self.decoded_frames.extend(drained);
        }
        self.take_decoded_frame()
    }

    pub fn write_last_yuv420(&self, mem: &mut PspMemory, dst: u32) {
        if let Some(frame) = &self.last_frame {
            if dst != 0 {
                mem.write_bytes(dst, &frame.yuv);
            }
        }
    }
}

/// Converts planar YUV420 (`yuv_addr`) into RGBA8888 (`rgba_addr`) with pixel stride `stride`.
pub fn csc_yuv420_to_rgba(
    mem: &mut PspMemory,
    rgba_addr: u32,
    yuv_addr: u32,
    width: u32,
    height: u32,
    stride: u32,
) {
    if rgba_addr == 0 || yuv_addr == 0 || width == 0 || height == 0 {
        return;
    }
    let w = width as usize;
    let h = height as usize;
    let cw = w / 2;
    let ch = h / 2;
    let y_size = w * h;
    let uv_size = cw * ch;
    let total_yuv = y_size + uv_size * 2;
    let Some(yuv) = mem.read_slice(yuv_addr, total_yuv).map(|s| s.to_vec()) else {
        return;
    };
    let y_plane = &yuv[..y_size];
    let u_plane = &yuv[y_size..y_size + uv_size];
    let v_plane = &yuv[y_size + uv_size..];

    let mut row_bytes = vec![0u8; w * 4];
    for row in 0..h {
        let y_row = &y_plane[row * w..(row + 1) * w];
        let uv_row = (row / 2) * cw;
        for col in 0..w {
            let y = y_row[col] as i32 - 16;
            let u = u_plane[uv_row + (col / 2)] as i32 - 128;
            let v = v_plane[uv_row + (col / 2)] as i32 - 128;

            let c = y.max(0) * 298;
            let r = ((c + 409 * v + 128) >> 8).clamp(0, 255) as u8;
            let g = ((c - 100 * u - 208 * v + 128) >> 8).clamp(0, 255) as u8;
            let b = ((c + 516 * u + 128) >> 8).clamp(0, 255) as u8;

            let dst_off = col * 4;
            row_bytes[dst_off] = r;
            row_bytes[dst_off + 1] = g;
            row_bytes[dst_off + 2] = b;
            row_bytes[dst_off + 3] = 0xFF;
        }
        let dst = rgba_addr.wrapping_add((row as u32) * stride * 4);
        mem.write_bytes(dst, &row_bytes);
    }
}

#[cfg(windows)]
mod decoder {
    use super::Yuv420Frame;
    use windows::Win32::Media::MediaFoundation::{
        IMFMediaBuffer, IMFSample, IMFTransform, MFCreateMediaType, MFCreateMemoryBuffer,
        MFCreateSample, MFStartup, MFVideoFormat_H264, MFVideoFormat_IYUV, MFVideoFormat_NV12,
        MFT_MESSAGE_COMMAND_DRAIN, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
        MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER, MF_E_TRANSFORM_NEED_MORE_INPUT,
        MF_E_TRANSFORM_STREAM_CHANGE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE,
        MF_MT_SUBTYPE, MF_VERSION, MFMediaType_Video, MFSTARTUP_NOSOCKET,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    };
    use windows::core::GUID;

    const CLSID_MS_H264_DECODER_MFT: GUID =
        GUID::from_u128(0x62ce7e72_4c71_4d20_b15d_452831a87d9d);

    pub(super) struct H264Decoder {
        mft: Option<IMFTransform>,
        width: u32,
        height: u32,
        stride: u32,
        is_nv12: bool,
        init_failed: bool,
    }

    // SAFETY: CpuState owns H264Decoder exclusively and moves it to a single
    // emulation worker thread; COM is initialized with COINIT_MULTITHREADED.
    unsafe impl Send for H264Decoder {}

    impl H264Decoder {
        pub fn new() -> Self {
            Self {
                mft: None,
                width: 480,
                height: 272,
                stride: 480,
                is_nv12: false,
                init_failed: false,
            }
        }

        pub fn reset(&mut self) {
            self.mft = None;
            self.width = 480;
            self.height = 272;
            self.stride = 480;
            self.is_nv12 = false;
            self.init_failed = false;
        }

        fn ensure_init(&mut self) -> bool {
            if self.mft.is_some() {
                return true;
            }
            if self.init_failed {
                return false;
            }
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                if MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_err() {
                    self.init_failed = true;
                    return false;
                }
                let Ok(mft): windows::core::Result<IMFTransform> =
                    CoCreateInstance(&CLSID_MS_H264_DECODER_MFT, None, CLSCTX_INPROC_SERVER)
                else {
                    self.init_failed = true;
                    return false;
                };
                let Ok(in_type) = MFCreateMediaType() else {
                    self.init_failed = true;
                    return false;
                };
                let _ = in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
                let _ = in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264);
                let _ = in_type.SetUINT64(&MF_MT_FRAME_SIZE, (480u64 << 32) | 272u64);
                if mft.SetInputType(0, &in_type, 0).is_err() {
                    self.init_failed = true;
                    return false;
                }
                if !self.configure_output_type(&mft) {
                    self.init_failed = true;
                    return false;
                }
                let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
                let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
                self.mft = Some(mft);
                true
            }
        }

        unsafe fn configure_output_type(&mut self, mft: &IMFTransform) -> bool {
            let mut fallback_nv12 = None;
            for idx in 0..32 {
                let Ok(mt) = mft.GetOutputAvailableType(0, idx) else {
                    break;
                };
                let Ok(subtype) = mt.GetGUID(&MF_MT_SUBTYPE) else {
                    continue;
                };
                if subtype == MFVideoFormat_IYUV {
                    if mft.SetOutputType(0, &mt, 0).is_ok() {
                        self.is_nv12 = false;
                        self.read_output_dimensions(mft);
                        return true;
                    }
                } else if subtype == MFVideoFormat_NV12 && fallback_nv12.is_none() {
                    fallback_nv12 = Some(mt);
                }
            }
            if let Some(mt) = fallback_nv12 {
                if mft.SetOutputType(0, &mt, 0).is_ok() {
                    self.is_nv12 = true;
                    self.read_output_dimensions(mft);
                    return true;
                }
            }
            false
        }

        unsafe fn read_output_dimensions(&mut self, mft: &IMFTransform) {
            if let Ok(mt) = mft.GetOutputCurrentType(0) {
                if let Ok(fs) = mt.GetUINT64(&MF_MT_FRAME_SIZE) {
                    let w = (fs >> 32) as u32;
                    let h = fs as u32;
                    if w > 0 && h > 0 {
                        self.width = w;
                        self.height = h;
                    }
                }
                self.stride = mt
                    .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                    .map(|s| (s as i32).unsigned_abs())
                    .unwrap_or(self.width)
                    .max(self.width);
            }
        }

        pub fn decode_au(&mut self, au: &[u8]) -> Vec<Yuv420Frame> {
            let mut frames = Vec::new();
            if au.is_empty() || !self.ensure_init() {
                return frames;
            }
            unsafe {
                let Some(sample) = make_sample(au) else {
                    return frames;
                };
                let mft = self.mft.as_ref().unwrap().clone();
                if mft.ProcessInput(0, &sample, 0).is_err() {
                    self.collect_outputs(&mft, &mut frames);
                    let _ = mft.ProcessInput(0, &sample, 0);
                }
                self.collect_outputs(&mft, &mut frames);
            }
            frames
        }

        pub fn drain(&mut self) -> Vec<Yuv420Frame> {
            let mut frames = Vec::new();
            let Some(mft) = self.mft.clone() else {
                return frames;
            };
            unsafe {
                let _ = mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0);
                self.collect_outputs(&mft, &mut frames);
            }
            frames
        }

        unsafe fn collect_outputs(&mut self, mft: &IMFTransform, out: &mut Vec<Yuv420Frame>) {
            for _ in 0..8 {
                let Ok(info) = mft.GetOutputStreamInfo(0) else {
                    break;
                };
                let provides_samples = (info.dwFlags & 0x100) != 0; // MFT_OUTPUT_STREAM_PROVIDES_SAMPLES
                let mut sample_opt: Option<IMFSample> = None;
                if !provides_samples {
                    let buf_size = info.cbSize.max(self.stride * self.height * 2);
                    let Ok(s) = MFCreateSample() else { break };
                    let Ok(b) = MFCreateMemoryBuffer(buf_size) else { break };
                    if s.AddBuffer(&b).is_err() {
                        break;
                    }
                    sample_opt = Some(s);
                }
                let mut out_buf = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: std::mem::ManuallyDrop::new(sample_opt),
                    dwStatus: 0,
                    pEvents: std::mem::ManuallyDrop::new(None),
                }];
                let mut status = 0u32;
                let res = mft.ProcessOutput(0, &mut out_buf, &mut status);
                let sample = std::mem::ManuallyDrop::take(&mut out_buf[0].pSample);
                let _ = std::mem::ManuallyDrop::take(&mut out_buf[0].pEvents);
                match res {
                    Ok(()) => {
                        if let Some(s) = sample {
                            if let Some(frame) = self.extract_frame(&s) {
                                out.push(frame);
                            }
                        }
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        if !self.configure_output_type(mft) {
                            break;
                        }
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => {
                        break;
                    }
                    Err(_) => {
                        break;
                    }
                }
            }
        }

        unsafe fn extract_frame(&self, sample: &IMFSample) -> Option<Yuv420Frame> {
            let buf: IMFMediaBuffer = sample.ConvertToContiguousBuffer().ok()?;
            let mut ptr = std::ptr::null_mut();
            let mut cur_len = 0u32;
            buf.Lock(&mut ptr, None, Some(&mut cur_len)).ok()?;
            let slice = std::slice::from_raw_parts(ptr, cur_len as usize);

            // PSP MHP3rd expects 480x272 output.
            let target_w = 480u32.min(self.width);
            let target_h = 272u32.min(self.height);
            let w = target_w as usize;
            let h = target_h as usize;
            let cw = w / 2;
            let ch = h / 2;
            let src_stride = self.stride as usize;
            let src_h = self.height as usize;

            let mut yuv = Vec::with_capacity(w * h + cw * ch * 2);
            for r in 0..h {
                let off = r * src_stride;
                if off + w <= slice.len() {
                    yuv.extend_from_slice(&slice[off..off + w]);
                } else {
                    yuv.resize(yuv.len() + w, 16);
                }
            }
            if self.is_nv12 {
                let uv_base = src_stride * src_h;
                let mut u_buf = Vec::with_capacity(cw * ch);
                let mut v_buf = Vec::with_capacity(cw * ch);
                for r in 0..ch {
                    let off = uv_base + r * src_stride;
                    for c in 0..cw {
                        let p = off + c * 2;
                        if p + 1 < slice.len() {
                            u_buf.push(slice[p]);
                            v_buf.push(slice[p + 1]);
                        } else {
                            u_buf.push(128);
                            v_buf.push(128);
                        }
                    }
                }
                yuv.extend_from_slice(&u_buf);
                yuv.extend_from_slice(&v_buf);
            } else {
                let u_base = src_stride * src_h;
                let c_stride = src_stride / 2;
                let v_base = u_base + c_stride * (src_h / 2);
                for r in 0..ch {
                    let off = u_base + r * c_stride;
                    if off + cw <= slice.len() {
                        yuv.extend_from_slice(&slice[off..off + cw]);
                    } else {
                        yuv.resize(yuv.len() + cw, 128);
                    }
                }
                for r in 0..ch {
                    let off = v_base + r * c_stride;
                    if off + cw <= slice.len() {
                        yuv.extend_from_slice(&slice[off..off + cw]);
                    } else {
                        yuv.resize(yuv.len() + cw, 128);
                    }
                }
            }
            let _ = buf.Unlock();
            Some(Yuv420Frame {
                width: target_w,
                height: target_h,
                yuv,
            })
        }
    }

    unsafe fn make_sample(data: &[u8]) -> Option<IMFSample> {
        let sample = MFCreateSample().ok()?;
        let buf = MFCreateMemoryBuffer(data.len() as u32).ok()?;
        let mut ptr = std::ptr::null_mut();
        buf.Lock(&mut ptr, None, None).ok()?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
        let _ = buf.Unlock();
        buf.SetCurrentLength(data.len() as u32).ok()?;
        sample.AddBuffer(&buf).ok()?;
        Some(sample)
    }
}

#[cfg(target_os = "android")]
#[path = "android_movie.rs"]
mod decoder;

#[cfg(not(any(windows, target_os = "android")))]
mod decoder {
    use super::Yuv420Frame;
    pub(super) struct H264Decoder;
    impl H264Decoder {
        pub fn new() -> Self {
            Self
        }
        pub fn reset(&mut self) {}
        pub fn decode_au(&mut self, _au: &[u8]) -> Vec<Yuv420Frame> {
            Vec::new()
        }
        pub fn drain(&mut self) -> Vec<Yuv420Frame> {
            Vec::new()
        }
    }
}

use decoder::H264Decoder;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::CpuState;
    use crate::memory::RAM_BASE;
    use crate::nid;

    #[test]
    fn demuxer_splits_aud_access_units_and_flushes_final_frame() {
        let mut pack = vec![0u8; PACKET_SIZE];
        pack[0..4].copy_from_slice(&[0x00, 0x00, 0x01, 0xBA]);
        pack[13] = 0x00; // 0 stuffing bytes
        // Video PES packet (0xE0) with PTS = 90000
        let payload: &[u8] = &[
            0x00, 0x00, 0x00, 0x01, 0x09, 0x10, 0xAA, 0xBB,
            0x00, 0x00, 0x00, 0x01, 0x09, 0x30, 0xCC,
        ];
        let pes_len = 3 + 5 + payload.len();
        pack[14..18].copy_from_slice(&[0x00, 0x00, 0x01, 0xE0]);
        pack[18..20].copy_from_slice(&(pes_len as u16).to_be_bytes());
        pack[20] = 0x80;
        pack[21] = 0x80; // PTS only
        pack[22] = 5;
        // Encode PTS = 90000 (0x15F90): (0x15F90 << 1) in 33-bit PES format
        pack[23..28].copy_from_slice(&[0x21, 0x00, 0x0B, 0xBF, 0x21]);
        pack[28..28 + payload.len()].copy_from_slice(payload);

        let mut demuxer = PsDemuxer::default();
        demuxer.expected_stream_bytes = PACKET_SIZE as u64;
        demuxer.feed_packets(&pack);

        assert_eq!(demuxer.avc_queue.len(), 2);
        assert_eq!(
            demuxer.avc_queue[0].data,
            vec![0x00, 0x00, 0x00, 0x01, 0x09, 0x10, 0xAA, 0xBB]
        );
        assert_eq!(
            demuxer.avc_queue[1].data,
            vec![0x00, 0x00, 0x00, 0x01, 0x09, 0x30, 0xCC]
        );
    }

    #[test]
    fn csc_converts_yuv420_and_respects_stride() {
        let mut mem = PspMemory::new();
        mem.set_scaled_tracking(true);
        let yuv_addr = RAM_BASE + 0x1000;
        let rgba_addr = RAM_BASE + 0x4000;
        // 2x2 white-ish Y=235, U=128, V=128
        mem.write_bytes(yuv_addr, &[235, 235, 235, 235, 128, 128]);
        csc_yuv420_to_rgba(&mut mem, rgba_addr, yuv_addr, 2, 2, 4);

        let p0 = mem.read_u32(rgba_addr);
        let p1 = mem.read_u32(rgba_addr + 4);
        let row2 = mem.read_u32(rgba_addr + 16);
        assert_eq!(p0, 0xFFFF_FFFF);
        assert_eq!(p1, 0xFFFF_FFFF);
        assert_eq!(row2, 0xFFFF_FFFF);
        assert!(mem.page_generation(rgba_addr) > 0);
    }

    #[test]
    fn sce_mpeg_stream_queries_read_big_endian_psmf_header() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        let hdr = RAM_BASE + 0x100;
        let out = RAM_BASE + 0x200;
        mem.write_bytes(hdr, b"PSMF0014");
        mem.write_bytes(hdr + 8, &0x0000_0800u32.to_be_bytes());
        mem.write_bytes(hdr + 12, &0x0123_4000u32.to_be_bytes());

        cpu.gpr[5] = hdr;
        cpu.gpr[6] = out;
        cpu.dispatch_nid(nid::NID_SCE_MPEG_QUERY_STREAM_OFFSET, &mut mem);
        assert_eq!(cpu.gpr[2], 0);
        assert_eq!(mem.read_u32(out), 0x800);

        cpu.gpr[4] = hdr;
        cpu.gpr[5] = out + 4;
        cpu.dispatch_nid(nid::NID_SCE_MPEG_QUERY_STREAM_SIZE, &mut mem);
        assert_eq!(cpu.gpr[2], 0);
        assert_eq!(mem.read_u32(out + 4), 0x0123_4000);
    }

    #[test]
    fn mpeg_atrac_decodes_stereo_and_clears_invalid_output() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        let au = RAM_BASE + 0x100;
        let es = RAM_BASE + 0x200;
        let out = RAM_BASE + 0x1000;
        // Synthetic stereo frame with a single active quantization unit on the right.
        let mut packet = vec![0, 0, 0, 0, 0x0f, 0xd0, 0x28, 0x5c, 0, 0, 0, 0];
        packet.extend_from_slice(&[0x20, 0, 0x20, 4, 0xd6, 2, 0x22, 0x20, 3]);
        packet.resize(12 + 744, 0);
        cpu.mpeg.demuxer.feed_atrac(&packet, Some(90_000));
        cpu.gpr[5] = es;
        cpu.gpr[6] = au;
        cpu.dispatch_nid(nid::NID_SCE_MPEG_INIT_AU, &mut mem);
        cpu.dispatch_nid(nid::NID_SCE_MPEG_GET_ATRAC_AU, &mut mem);
        assert_eq!(mem.read_u32(au + 20), 744);
        assert_eq!(mem.read_u8(es), 0x20);
        cpu.gpr[5] = au;
        cpu.gpr[6] = out;
        cpu.gpr[7] = 1;
        cpu.dispatch_nid(nid::NID_SCE_MPEG_ATRAC_DECODE, &mut mem);
        cpu.gpr[7] = 0;
        cpu.dispatch_nid(nid::NID_SCE_MPEG_ATRAC_DECODE, &mut mem);
        assert_eq!(cpu.mpeg.atrac_decoder.as_ref().unwrap().frame_index(), 2);
        let pcm = mem.read_slice(out, ATRAC_PCM_SIZE).unwrap();
        assert!(pcm.chunks_exact(4).all(|lr| lr[..2] == [0, 0]));
        assert!(pcm.chunks_exact(4).any(|lr| lr[2..] != [0, 0]));
        mem.write_u32(au + 20, 0);
        cpu.dispatch_nid(nid::NID_SCE_MPEG_ATRAC_DECODE, &mut mem);
        assert!(mem.read_slice(out, ATRAC_PCM_SIZE).unwrap().iter().all(|&b| b == 0));
        assert!(cpu.mpeg.atrac_decoder.is_none());
    }

    #[test]
    fn atrac_frames_can_span_packets() {
        let mut demuxer = PsDemuxer::default();
        let mut frame = vec![0; 752];
        frame[..4].copy_from_slice(&[0x0f, 0xd0, 0x28, 0x5c]);
        let mut first = vec![0, 0, 0, 0];
        first.extend_from_slice(&frame[..508]);
        demuxer.feed_atrac(&first, Some(90_000));
        assert!(demuxer.atrac_queue.is_empty());

        let mut second = vec![0, 0, 0, 244];
        second.extend_from_slice(&frame[508..]);
        second.extend_from_slice(&frame);
        demuxer.feed_atrac(&second, Some(94_180));
        assert_eq!(demuxer.atrac_queue.pop_front().unwrap().pts, 90_000);
        assert_eq!(demuxer.atrac_queue.pop_front().unwrap().pts, 94_180);
        assert!(demuxer.atrac_queue.is_empty());
    }

    #[test]
    fn movie_skip_requires_a_new_press_during_playback() {
        let mut state = MpegState::default();
        state.observe_skip_button(true);
        state.active = true;
        state.observe_skip_button(true);
        assert!(!state.skip_requested());
        state.observe_skip_button(false);
        state.observe_skip_button(true);
        assert!(state.skip_requested());
        state.reset_stream();
        assert!(!state.skip_requested());
    }

    #[test]
    fn movie_state_tracks_active_playback_and_audio_vblank_pacing() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        assert!(!cpu.is_playing_movie());

        cpu.dispatch_nid(nid::NID_SCE_MPEG_INIT, &mut mem);
        cpu.dispatch_nid(nid::NID_SCE_MPEG_CREATE, &mut mem);
        assert!(cpu.is_playing_movie());

        // 4180 ticks per audio block / 1500 ticks per 60Hz VBlank averages ~2.79 VBlanks.
        let waits: Vec<u8> = (0..6).map(|_| cpu.mpeg.next_audio_wait_vblanks()).collect();
        assert_eq!(waits, vec![2, 3, 3, 3, 2, 3]);

        cpu.dispatch_nid(nid::NID_SCE_MPEG_DELETE, &mut mem);
        assert!(!cpu.is_playing_movie());
    }
}
