//! Decode PSP Annex B access units with Android MediaCodec. The codec and
//! its buffers stay on their owner thread across all operations.
use super::Yuv420Frame;
use ndk::media::{
    media_codec::{
        DequeuedInputBufferResult as Input, DequeuedOutputBufferInfoResult as Output, MediaCodec,
        MediaCodecDirection,
    },
    media_format::MediaFormat,
};
use std::{
    sync::mpsc::{self, Receiver, Sender},
    time::Duration,
};

struct Worker {
    input: Sender<Vec<u8>>,
    output: Receiver<Vec<Yuv420Frame>>,
}
pub(super) struct H264Decoder(Option<Worker>);

impl H264Decoder {
    pub fn new() -> Self {
        Self(None)
    }
    pub fn reset(&mut self) {
        self.0 = None;
    }
    pub fn decode_au(&mut self, bytes: &[u8]) -> Vec<Yuv420Frame> {
        if bytes.is_empty() {
            return vec![];
        }
        let worker = self.0.get_or_insert_with(Worker::start);
        worker.submit(bytes)
    }
    pub fn drain(&mut self) -> Vec<Yuv420Frame> {
        self.0.take().map_or_else(Vec::new, |w| w.submit(&[]))
    }
}
impl Worker {
    fn start() -> Self {
        let (input, packets) = mpsc::channel::<Vec<u8>>();
        let (frames, output) = mpsc::channel();
        std::thread::spawn(move || {
            let Some(codec) = open() else { return };
            for (i, bytes) in packets.iter().enumerate() {
                let eos = bytes.is_empty();
                let mut decoded = Vec::new();
                let Ok(Input::Buffer(mut buf)) =
                    codec.dequeue_input_buffer(Duration::from_millis(40))
                else {
                    break;
                };
                let Some(dest) = buf.buffer_mut().get_mut(..bytes.len()) else {
                    break;
                };
                for (dst, &src) in dest.iter_mut().zip(&bytes) {
                    dst.write(src);
                }
                if codec
                    .queue_input_buffer(
                        buf,
                        0,
                        bytes.len(),
                        i as u64 * 33333,
                        if eos { 4 } else { 0 },
                    )
                    .is_err()
                {
                    break;
                }
                let mut wait = Duration::from_millis(if eos { 80 } else { 4 });
                loop {
                    match codec.dequeue_output_buffer(wait) {
                        Ok(Output::Buffer(buffer)) => {
                            let end = buffer.info().flags() & 4 != 0;
                            if buffer.info().size() > 0 {
                                if let Some(frame) = convert(
                                    &codec.output_format(),
                                    buffer.buffer(),
                                    buffer.info().offset(),
                                ) {
                                    decoded.push(frame);
                                }
                            }
                            if codec.release_output_buffer(buffer, false).is_err() || end {
                                break;
                            }
                            if !eos {
                                wait = Duration::ZERO;
                            }
                        }
                        Ok(Output::OutputBuffersChanged | Output::OutputFormatChanged) => continue,
                        _ => break,
                    }
                }
                if frames.send(decoded).is_err() || eos {
                    break;
                }
            }
            let _ = codec.stop();
        });
        Self { input, output }
    }
    fn submit(&self, bytes: &[u8]) -> Vec<Yuv420Frame> {
        if self.input.send(bytes.to_vec()).is_err() {
            return vec![];
        }
        self.output.recv().unwrap_or_default()
    }
}

fn open() -> Option<MediaCodec> {
    let mut format = MediaFormat::new();
    format.set_str("mime", "video/avc");
    format.set_i32("width", 480);
    format.set_i32("height", 272);
    format.set_i32("color-format", 19);
    let codec = MediaCodec::from_decoder_type("video/avc")?;
    codec
        .configure(&format, None, MediaCodecDirection::Decoder)
        .ok()?;
    codec.start().ok()?;
    Some(codec)
}

fn convert(format: &MediaFormat, bytes: &[u8], offset: i32) -> Option<Yuv420Frame> {
    let bytes = bytes.get(usize::try_from(offset).ok()?..)?;
    let width = format.i32("width")?;
    let height = format.i32("height")?;
    let stride = format.i32("stride").unwrap_or(width).max(width);
    let rows = format.i32("slice-height").unwrap_or(height).max(height);
    if width <= 0
        || height <= 0
        || stride > 4096
        || rows > 4096
        || (width | height | stride | rows) & 1 != 0
    {
        return None;
    }
    let (w, h, s, r) = (
        width as usize,
        height as usize,
        stride as usize,
        rows as usize,
    );
    let mut yuv = Vec::with_capacity(w * h * 3 / 2);
    for row in 0..h {
        yuv.extend_from_slice(bytes.get(row * s..row * s + w)?);
    }
    let chroma = bytes.get(s * r..)?;
    let color = format.i32("color-format")?;
    for plane in 0..2 {
        for row in 0..h / 2 {
            match color {
                19 => {
                    let start = plane * s * r / 4 + row * s / 2;
                    yuv.extend_from_slice(chroma.get(start..start + w / 2)?);
                }
                21 => yuv.extend(
                    chroma
                        .get(row * s..row * s + w)?
                        .iter()
                        .skip(plane)
                        .step_by(2),
                ),
                _ => return None,
            }
        }
    }
    Some(Yuv420Frame {
        width: width as u32,
        height: height as u32,
        yuv,
    })
}
