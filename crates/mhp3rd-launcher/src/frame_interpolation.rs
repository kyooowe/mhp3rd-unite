use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, Vec2};
use eframe::egui_wgpu;
use psp_hle::ge::{GeometryFrame, GeometryPresenter, VulkanFrame};

const SAMPLE_WIDTH: usize = 120;
const SAMPLE_HEIGHT: usize = 68;
const CELL: usize = 4;
const COLS: usize = SAMPLE_WIDTH / CELL + 1;
const ROWS: usize = SAMPLE_HEIGHT / CELL + 1;

#[derive(Default)]
pub struct FrameInterpolation {
    current: Option<DisplayTexture>,
    previous: Option<DisplayTexture>,
    source: Option<Source>,
    pair: Option<Pair>,
    cadence: Option<(Instant, Duration)>,
    last_presented_at: Option<Instant>,
    renderer: Option<GeometryPresenter>,
    display: Option<egui_wgpu::RenderState>,
    intermediate: Option<DisplayTexture>,
    pixels: Vec<u32>,
    last_sample: Option<(Instant, Instant, u32)>,
    captured: Option<Instant>,
    previous_capture: Option<Instant>,
    pub painted: Option<Instant>,
    pub generated: bool,
    pub interpolation_divisor: u32,
}

pub enum FrameImage {
    Cpu(ColorImage),
    Vulkan {
        size: [usize; 2],
        frame: Arc<VulkanFrame>,
    },
}

impl FrameImage {
    fn size(&self) -> [usize; 2] {
        match self {
            Self::Cpu(image) => image.size,
            Self::Vulkan { size, .. } => *size,
        }
    }
}

enum DisplayTexture {
    Cpu(TextureHandle),
    Vulkan(NativeTexture),
}

impl DisplayTexture {
    fn id(&self) -> egui::TextureId {
        match self {
            Self::Cpu(texture) => texture.id(),
            Self::Vulkan(texture) => texture.id,
        }
    }
}

struct NativeTexture {
    id: egui::TextureId,
    display: egui_wgpu::RenderState,
    frame: Arc<VulkanFrame>,
}

impl Drop for NativeTexture {
    fn drop(&mut self) {
        self.display.renderer.write().free_texture(&self.id);
    }
}

fn set_texture(
    slot: &mut Option<DisplayTexture>,
    display: Option<&egui_wgpu::RenderState>,
    ctx: &egui::Context,
    image: FrameImage,
) {
    match image {
        FrameImage::Cpu(image) => {
            if let Some(DisplayTexture::Cpu(texture)) = slot {
                texture.set(image, TextureOptions::LINEAR);
            } else {
                *slot = Some(DisplayTexture::Cpu(ctx.load_texture(
                    "psp_frame",
                    image,
                    TextureOptions::LINEAR,
                )));
            }
        }
        FrameImage::Vulkan { frame, .. } => {
            let display = display.expect("Vulkan frame requires the shared window renderer");
            if let Some(DisplayTexture::Vulkan(texture)) = slot {
                display
                    .renderer
                    .write()
                    .update_egui_texture_from_wgpu_texture(
                        &display.device,
                        frame.view(),
                        egui_wgpu::wgpu::FilterMode::Linear,
                        texture.id,
                    );
                texture.frame = frame;
            } else {
                let id = display.renderer.write().register_native_texture(
                    &display.device,
                    frame.view(),
                    egui_wgpu::wgpu::FilterMode::Linear,
                );
                *slot = Some(DisplayTexture::Vulkan(NativeTexture {
                    id,
                    display: display.clone(),
                    frame,
                }));
            }
        }
    }
}

struct Source {
    captured: Instant,
    size: [usize; 2],
    picture: SourcePicture,
}

enum SourcePicture {
    Image(Vec<u8>),
    Geometry(Box<GeometryFrame>),
}

enum Motion {
    Image(Vec<Vec2>),
    Geometry(Box<GeometryFrame>),
    Cut {
        delay: Duration,
        switch: Option<Instant>,
    },
}

// Finish a moving sequence on its real endpoint before switching scenes.
// Never hold the old image on startup, repeated failures or long stalls.
fn cut_delay(was_moving: bool, duration: Duration) -> Option<Duration> {
    (was_moving && (Duration::from_millis(25)..=Duration::from_millis(40)).contains(&duration))
        .then_some(duration / 2)
}

fn cut_switch(start: Instant, delay: Duration, slot: Instant, interval: Duration) -> Instant {
    // At 120 Hz, split a normal four-slot source frame evenly. A fractional
    // millisecond of capture jitter must not turn a 2/2 split into 3/1.
    // Keep the original deadline if the first paint already missed a slot.
    if (Duration::from_millis(8)..=Duration::from_millis(9)).contains(&interval)
        && slot.saturating_duration_since(start) < interval
    {
        slot + interval * 2
    } else {
        start + delay
    }
}

struct Pair {
    start: Instant,
    duration: Duration,
    motion: Motion,
}

impl FrameInterpolation {
    pub fn new(
        renderer: Option<GeometryPresenter>,
        display: Option<egui_wgpu::RenderState>,
    ) -> Self {
        Self {
            renderer,
            display,
            ..Self::default()
        }
    }

    pub fn profile_gpu_frame(&mut self) -> Option<f32> {
        self.renderer.as_mut()?.profile_gpu_frame()
    }

    pub fn has_image(&self) -> bool {
        self.current.is_some()
    }

    pub fn can_take_source(&self, interval: Option<Duration>, now: Instant) -> bool {
        match (interval, self.cadence) {
            (Some(interval), Some((origin, active))) if interval == active => {
                self.last_presented_at != Some(presentation_slot(origin, now, interval).0)
            }
            _ => true,
        }
    }

    pub fn upload(
        &mut self,
        ctx: &egui::Context,
        image: FrameImage,
        captured: Instant,
        interpolate: bool,
        geometry: Option<GeometryFrame>,
    ) {
        let picture = if !interpolate {
            None
        } else if self.renderer.is_some() {
            geometry.map(|frame| SourcePicture::Geometry(Box::new(frame)))
        } else if let FrameImage::Cpu(image) = &image {
            Some(SourcePicture::Image(sample_luma(image)))
        } else {
            None
        };
        let source = picture.map(|picture| Source {
            captured,
            size: image.size(),
            picture,
        });
        let retired = self.pair.take();
        self.pair = self
            .source
            .take()
            .zip(source.as_ref())
            .and_then(|(old, new)| {
                let duration = new.captured.saturating_duration_since(old.captured);
                if old.size != new.size
                    || !(Duration::from_millis(10)..=Duration::from_millis(120)).contains(&duration)
                {
                    return None;
                }
                let motion = match (old.picture, &new.picture) {
                    (SourcePicture::Geometry(mut previous), SourcePicture::Geometry(next)) => {
                        let recycled = match retired.map(|pair| pair.motion) {
                            Some(Motion::Geometry(frame)) => Some(*frame),
                            _ => None,
                        };
                        let was_moving = recycled.is_some();
                        if self
                            .renderer
                            .as_mut()?
                            .match_frames(&mut previous, next, recycled)
                        {
                            Some(Motion::Geometry(previous))
                        } else {
                            cut_delay(was_moving, duration).map(|delay| Motion::Cut {
                                delay,
                                switch: None,
                            })
                        }
                    }
                    (SourcePicture::Image(old), SourcePicture::Image(new)) => {
                        estimate_motion(&old, new).map(Motion::Image)
                    }
                    _ => None,
                };
                motion.map(|motion| Pair {
                    start: new.captured,
                    duration,
                    motion,
                })
            });
        self.previous_capture = self.captured.replace(captured);
        self.source = source;
        self.last_sample = None;

        // Rotate the texture handles so the previous source stays on the GPU.
        if self.source.is_some() {
            std::mem::swap(&mut self.previous, &mut self.current);
        } else {
            self.previous = None;
        }
        set_texture(&mut self.current, self.display.as_ref(), ctx, image);
    }

    pub fn paint(
        &mut self,
        painter: &egui::Painter,
        rect: Rect,
        interval: Option<Duration>,
        adaptive_resolution: bool,
        now: Instant,
    ) -> Option<Duration> {
        self.painted = self.captured;
        self.generated = false;
        let current = self.current.as_ref()?;
        let fullscreen_uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let Some((pair, previous, interval)) = self
            .pair
            .as_mut()
            .zip(self.previous.as_ref())
            .zip(interval)
            .map(|((pair, previous), interval)| (pair, previous, interval))
        else {
            if interval.is_none() {
                self.cadence = None;
                self.last_presented_at = None;
            } else if let Some((origin, active)) = self.cadence {
                self.last_presented_at = Some(presentation_slot(origin, now, active).0);
            }
            painter.image(current.id(), rect, fullscreen_uv, Color32::WHITE);
            return None;
        };
        let (origin, _) = *self.cadence.get_or_insert((now, interval));
        let origin = if self.cadence.is_some_and(|(_, active)| active != interval) {
            self.cadence = Some((now, interval));
            now
        } else {
            origin
        };
        let (sample, next) = presentation_slot(origin, now, interval);
        self.last_presented_at = Some(sample);
        if let Motion::Cut { delay, switch } = &mut pair.motion {
            let deadline =
                *switch.get_or_insert_with(|| cut_switch(pair.start, *delay, sample, interval));
            if now < deadline {
                self.painted = self.previous_capture;
                painter.image(previous.id(), rect, fullscreen_uv, Color32::WHITE);
                return Some(next);
            }
            painter.image(current.id(), rect, fullscreen_uv, Color32::WHITE);
            return None;
        }
        // Evaluate motion at the actual presentation instant so VSync jitter
        // or a higher display refresh rate never snaps time backwards.
        let fraction = pair.fraction_at(now);
        if fraction >= 1.0 {
            painter.image(current.id(), rect, fullscreen_uv, Color32::WHITE);
        } else if fraction <= 0.0 {
            self.painted = self.previous_capture;
            painter.image(previous.id(), rect, fullscreen_uv, Color32::WHITE);
        } else if let Motion::Image(motion) = &pair.motion {
            self.painted = Some(now);
            self.generated = true;
            let older = warped_mesh(previous.id(), rect, motion, -fraction, Color32::WHITE);
            let weight = (fraction * 255.0).round() as u8;
            let newer = warped_mesh(
                current.id(),
                rect,
                motion,
                1.0 - fraction,
                Color32::from_white_alpha(weight),
            );
            painter.add(egui::Shape::mesh(older));
            painter.add(egui::Shape::mesh(newer));
        } else if let Motion::Geometry(frame) = &pair.motion {
            // A synthetic frame only needs enough pixels for the game viewport.
            let density = painter.ctx().pixels_per_point();
            let display_scale =
                ((rect.width() * density / 480.0).max(rect.height() * density / 272.0) - 0.01)
                    .ceil() as u32;
            let guest_scale = (frame.size()[0] / 480) as u32;
            let scale = if adaptive_resolution {
                display_scale.clamp(1, guest_scale)
            } else {
                guest_scale
            };
            let scale = scale.div_ceil(self.interpolation_divisor.max(1));
            let min_gap = if interval <= Duration::from_millis(9) {
                Duration::from_millis(2)
            } else {
                interval.mul_f32(0.75)
            };
            let reuse = self.last_sample.is_some_and(|(s, t, sc)| {
                s == pair.start && sc == scale && now.saturating_duration_since(t) < min_gap
            });
            if !reuse {
                let size = [480 * scale as usize, 272 * scale as usize];
                let image = if self.display.is_some() {
                    let fallback = match current {
                        DisplayTexture::Vulkan(texture) => Some(texture.frame.as_ref()),
                        DisplayTexture::Cpu(_) => None,
                    };
                    self.renderer
                        .as_mut()
                        .and_then(|renderer| {
                            renderer.render_frame(frame, fraction, scale, fallback)
                        })
                        .map(|frame| FrameImage::Vulkan { size, frame })
                } else {
                    self.pixels.resize(size[0] * size[1], 0);
                    self.renderer.as_mut().and_then(|renderer| {
                        renderer
                            .render(frame, fraction, scale, &mut self.pixels)
                            .then(|| {
                                FrameImage::Cpu(ColorImage {
                                    size,
                                    pixels: self
                                        .pixels
                                        .iter()
                                        .map(|&p| {
                                            Color32::from_rgb(
                                                p as u8,
                                                (p >> 8) as u8,
                                                (p >> 16) as u8,
                                            )
                                        })
                                        .collect(),
                                })
                            })
                    })
                };
                if let Some(image) = image {
                    set_texture(
                        &mut self.intermediate,
                        self.display.as_ref(),
                        painter.ctx(),
                        image,
                    );
                    self.generated = true;
                    self.last_sample = Some((pair.start, now, scale));
                }
            }
            let texture = if self
                .last_sample
                .is_some_and(|(s, _, sc)| s == pair.start && sc == scale)
            {
                self.painted = self.last_sample.map(|(_, time, _)| time);
                self.intermediate.as_ref().unwrap_or(current)
            } else {
                current
            };
            painter.image(texture.id(), rect, fullscreen_uv, Color32::WHITE);
        }
        (now < pair.start + pair.duration).then_some(next)
    }
}

fn presentation_slot(origin: Instant, now: Instant, interval: Duration) -> (Instant, Duration) {
    let elapsed = now.saturating_duration_since(origin);
    let remainder = Duration::from_nanos((elapsed.as_nanos() % interval.as_nanos()) as u64);
    (now - remainder, interval - remainder)
}

impl Pair {
    fn fraction_at(&self, time: Instant) -> f32 {
        (time.saturating_duration_since(self.start).as_secs_f32() / self.duration.as_secs_f32())
            .min(1.0)
    }
}

fn sample_luma(image: &ColorImage) -> Vec<u8> {
    let [width, height] = image.size;
    let mut result = Vec::with_capacity(SAMPLE_WIDTH * SAMPLE_HEIGHT);
    for y in 0..SAMPLE_HEIGHT {
        for x in 0..SAMPLE_WIDTH {
            let mut sum = 0;
            for sy in [1, 3] {
                let row = ((4 * y + sy) * height / (4 * SAMPLE_HEIGHT)) * width;
                for sx in [1, 3] {
                    let pixel = image.pixels[row + ((4 * x + sx) * width / (4 * SAMPLE_WIDTH))];
                    sum +=
                        2 * u32::from(pixel.r()) + 5 * u32::from(pixel.g()) + u32::from(pixel.b());
                }
            }
            result.push((sum / 32) as u8);
        }
    }
    result
}

fn estimate_motion(old: &[u8], new: &[u8]) -> Option<Vec<Vec2>> {
    let mut field = Vec::with_capacity(COLS * ROWS);
    let mut unmatched = 0;
    for row in 0..ROWS {
        for col in 0..COLS {
            let x = (col * CELL) as i32;
            let y = (row * CELL) as i32;
            let (dx, dy, error) = block_motion(old, new, x, y);
            unmatched += usize::from(error >= 9 * 25);
            field.push(Vec2::new(
                dx as f32 / SAMPLE_WIDTH as f32,
                dy as f32 / SAMPLE_HEIGHT as f32,
            ));
        }
    }
    // A cut or large discontinuity has too little content shared between frames.
    (unmatched * 3 < field.len()).then_some(field)
}

fn block_motion(old: &[u8], new: &[u8], x: i32, y: i32) -> (i32, i32, u32) {
    let pixel = |picture: &[u8], x: i32, y: i32| {
        let xx = x.clamp(0, SAMPLE_WIDTH as i32 - 1) as usize;
        let yy = y.clamp(0, SAMPLE_HEIGHT as i32 - 1) as usize;
        picture[yy * SAMPLE_WIDTH + xx]
    };
    let difference = |dx: i32, dy: i32| {
        let ax = x - dx / 2;
        let ay = y - dy / 2;
        let mut sad = 0;
        for j in [-2, 0, 2] {
            for i in [-2, 0, 2] {
                sad += u32::from(pixel(old, ax + i, ay + j).abs_diff(pixel(
                    new,
                    ax + i + dx,
                    ay + j + dy,
                )));
            }
        }
        // Prefer small changes in regions without a clear match.
        sad + 2 * (dx.unsigned_abs() + dy.unsigned_abs())
    };
    let still = difference(0, 0);
    if still < 12 {
        return (0, 0, still);
    }
    let mut best = (0, 0, still);
    for dx in [-8, -4, 0, 4, 8] {
        for dy in [-8, -4, 0, 4, 8] {
            let error = difference(dx, dy);
            if error < best.2 {
                best = (dx, dy, error);
            }
        }
    }
    for step in [2, 1] {
        let (cx, cy, _) = best;
        for dx in [cx - step, cx, cx + step] {
            for dy in [cy - step, cy, cy + step] {
                let error = difference(dx, dy);
                if error < best.2 {
                    best = (dx, dy, error);
                }
            }
        }
    }
    best
}

fn warped_mesh(
    texture: egui::TextureId,
    rect: Rect,
    motion: &[Vec2],
    displacement: f32,
    color: Color32,
) -> egui::Mesh {
    let mut mesh = egui::Mesh::with_texture(texture);
    mesh.vertices.reserve(motion.len());
    mesh.indices.reserve((ROWS - 1) * (COLS - 1) * 6);
    for (index, &velocity) in motion.iter().enumerate() {
        let x = (index % COLS) as f32 / (COLS - 1) as f32;
        let y = (index / COLS) as f32 / (ROWS - 1) as f32;
        let uv = Pos2::new(x, y) + velocity * displacement;
        mesh.vertices.push(egui::epaint::Vertex {
            pos: rect.min + Vec2::new(rect.width() * x, rect.height() * y),
            uv: Pos2::new(uv.x.clamp(0.0, 1.0), uv.y.clamp(0.0, 1.0)),
            color,
        });
        if index % COLS > 0 && index >= COLS {
            let br = index as u32;
            let bl = br - 1;
            let tr = br - COLS as u32;
            let tl = tr - 1;
            mesh.indices.extend([tl, bl, br, tl, br, tr]);
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_delay_requires_recent_motion_and_a_regular_source_interval() {
        let frame = Duration::from_micros(33_334);
        assert_eq!(cut_delay(true, frame), Some(frame / 2));
        assert_eq!(cut_delay(false, frame), None);
        assert_eq!(cut_delay(true, Duration::from_millis(16)), None);
        assert_eq!(cut_delay(true, Duration::from_millis(67)), None);
    }

    #[test]
    fn cut_stays_on_cadence_without_delaying_late_frames() {
        let start = Instant::now();
        let tick = Duration::from_micros(8_333);
        let delay = Duration::from_micros(16_950);
        let slot = start + Duration::from_millis(1);
        assert_eq!(cut_switch(start, delay, slot, tick), slot + tick * 2);
        assert_eq!(cut_switch(start, delay, slot + tick, tick), start + delay);
        assert_eq!(cut_switch(start, delay, slot, tick * 2), start + delay);
    }

    #[test]
    fn cut_paints_only_the_two_real_endpoints() {
        let ctx = egui::Context::default();
        let mut presentation = FrameInterpolation::default();
        let start = Instant::now();
        let tick = Duration::from_micros(8_333);
        for color in [Color32::BLACK, Color32::WHITE] {
            presentation.upload(
                &ctx,
                FrameImage::Cpu(ColorImage::new([SAMPLE_WIDTH, SAMPLE_HEIGHT], color)),
                start,
                true,
                None,
            );
        }
        let old = presentation.previous.as_ref().unwrap().id();
        let new = presentation.current.as_ref().unwrap().id();
        assert_ne!(old, new);
        presentation.pair = Some(Pair {
            start,
            duration: tick * 4,
            motion: Motion::Cut {
                delay: tick * 2 + Duration::from_micros(300),
                switch: None,
            },
        });
        for (i, expected) in [old, old, new, new].into_iter().enumerate() {
            let output = ctx.run(Default::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                let next = presentation.paint(
                    &painter,
                    Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0)),
                    Some(tick),
                    false,
                    start + tick * i as u32,
                );
                assert_eq!(next, (i < 2).then_some(tick));
            });
            let ids: Vec<_> = output.shapes.iter().filter_map(|shape| {
                if let egui::Shape::Mesh(mesh) = &shape.shape {
                    Some(mesh.texture_id)
                } else {
                    None
                }
            }).collect();
            assert_eq!(ids, [expected]);
        }
    }

    #[test]
    fn new_guest_source_waits_for_the_next_presentation_slot() {
        let start = Instant::now();
        let interval = Duration::from_micros(8_333);
        let presentation = FrameInterpolation {
            cadence: Some((start, interval)),
            last_presented_at: Some(start),
            ..Default::default()
        };
        assert!(!presentation.can_take_source(Some(interval), start + Duration::from_millis(3)));
        assert!(presentation.can_take_source(Some(interval), start + interval));
        assert!(presentation.can_take_source(None, start));
    }

    #[test]
    fn detects_motion_in_between_source_frames() {
        let sample = |x: usize, y: usize| ((x * 129 + y * 67 + x * y * 11) % 251) as u8;
        let old: Vec<_> = (0..SAMPLE_HEIGHT)
            .flat_map(|y| (0..SAMPLE_WIDTH).map(move |x| sample(x, y)))
            .collect();
        let new: Vec<_> = (0..SAMPLE_HEIGHT)
            .flat_map(|y| (0..SAMPLE_WIDTH).map(move |x| sample(x.saturating_sub(4), y)))
            .collect();
        let motion = estimate_motion(&old, &new).unwrap();
        let middle = motion[ROWS / 2 * COLS + COLS / 2];
        assert_eq!(middle, Vec2::new(4.0 / SAMPLE_WIDTH as f32, 0.0));
        let mesh = warped_mesh(
            egui::TextureId::default(),
            Rect::EVERYTHING,
            &motion,
            -0.5,
            Color32::WHITE,
        );
        let uv = mesh.vertices[ROWS / 2 * COLS + COLS / 2].uv;
        assert!(uv.x < 0.5);
    }

    #[test]
    fn rejects_a_cut() {
        let dark = vec![0; SAMPLE_WIDTH * SAMPLE_HEIGHT];
        let bright = vec![255; dark.len()];
        assert!(estimate_motion(&dark, &bright).is_none());
    }

    #[test]
    fn non_gameplay_picture_clears_the_motion_history() {
        let ctx = egui::Context::default();
        let mut presentation = FrameInterpolation::default();
        let captured = Instant::now();
        let frame = || {
            FrameImage::Cpu(ColorImage::new(
                [SAMPLE_WIDTH, SAMPLE_HEIGHT],
                Color32::BLACK,
            ))
        };
        presentation.upload(&ctx, frame(), captured, true, None);
        presentation.upload(
            &ctx,
            frame(),
            captured + Duration::from_millis(33),
            true,
            None,
        );
        assert!(presentation.pair.is_some());

        let before = presentation.current.as_ref().unwrap().id();
        presentation.upload(
            &ctx,
            frame(),
            captured + Duration::from_millis(66),
            false,
            None,
        );
        assert_eq!(presentation.current.as_ref().unwrap().id(), before);
        assert!(presentation.pair.is_none());
        assert!(presentation.previous.is_none());
    }

    #[test]
    fn presentation_samples_distinct_fractions_at_high_rates() {
        let start = Instant::now();
        let pair = Pair {
            start,
            duration: Duration::from_millis(33),
            motion: Motion::Image(Vec::new()),
        };
        for frames in [2, 3, 4] {
            let mut last = -1.0;
            for i in 0..frames {
                let sample = pair.fraction_at(start + pair.duration * i / frames);
                assert!(sample > last && sample < 1.0);
                last = sample;
            }
        }
    }

    #[test]
    fn actual_presentation_time_advances_fraction_under_vsync_jitter() {
        let start = Instant::now();
        let interval = Duration::from_micros(8_333);
        let pair = Pair {
            start,
            duration: Duration::from_millis(33),
            motion: Motion::Image(Vec::new()),
        };
        // A slightly early refresh (8.3ms instead of 8.333ms) still advances motion.
        let slot1_early = start + Duration::from_micros(8_300);
        let slot2 = start + Duration::from_micros(16_667);
        assert!(pair.fraction_at(slot1_early) > pair.fraction_at(start));
        assert!(pair.fraction_at(slot2) > pair.fraction_at(slot1_early));
        assert_eq!(presentation_slot(start, slot1_early, interval).0, start);
    }
}
