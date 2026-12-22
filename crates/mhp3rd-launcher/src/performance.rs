//! Opt-in, one-second windows. Output counts distinct painted samples, not
//! egui callbacks or physical scanouts. GPU samples exclude the compositor.
use eframe::egui;
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Average {
    total: f64,
    count: u32,
}
impl Average {
    fn push(&mut self, ms: f32) {
        self.total += f64::from(ms);
        self.count += 1;
    }
    fn label(&self) -> String {
        if self.count == 0 {
            return "--".to_owned();
        }
        format!("{:.1}", self.total / f64::from(self.count))
    }
}

#[derive(Default)]
pub struct Worker {
    work: Average,
    gpu: Average,
    published: u32,
    scale: usize,
    path: &'static str,
}
impl Worker {
    pub fn tick(
        &mut self,
        work: Duration,
        gpu: Option<f32>,
        scale: usize,
        published: bool,
        direct: bool,
        vulkan: bool,
    ) {
        self.work.push(work.as_secs_f32() * 1000.);
        if let Some(ms) = gpu {
            self.gpu.push(ms);
        }
        if published {
            self.published += 1;
            self.scale = scale;
            self.path = if direct {
                "VK direct"
            } else if vulkan {
                "VK copy"
            } else {
                "CPU"
            };
        }
    }
}

#[derive(Default)]
pub struct Overlay {
    start: Option<Instant>,
    last: Option<Instant>,
    last_id: Option<Instant>,
    samples: u32,
    gaps: Vec<f32>,
    preparation: Average,
    gpu: Average,
    text: String,
}

impl Overlay {
    fn observe(&mut self, now: Instant, id: Option<Instant>) {
        if id.is_none() || self.last_id == id {
            return;
        }
        self.last_id = id;
        self.samples += 1;
        if let Some(prev) = self.last.replace(now) {
            self.gaps
                .push(now.saturating_duration_since(prev).as_secs_f32() * 1000.);
        }
    }

    fn refresh(&mut self, worker: Worker, elapsed: Duration, interval: Option<Duration>) {
        let seconds = elapsed.as_secs_f32();
        self.gaps.sort_unstable_by(f32::total_cmp);
        let p95 = self
            .gaps
            .get((self.gaps.len() * 95).div_ceil(100).saturating_sub(1))
            .copied()
            .unwrap_or(0.);
        let budget = interval.map_or(0., |i| i.as_secs_f32() * 1000.);
        self.text = format!(
            "{:.0} out  {:.0} src FPS   {} {}x\nP95 {:.1} / {:.1} ms   CPU {} + {}\nGPU {} src  {} interp ms",
            self.samples as f32/seconds, worker.published as f32/seconds,
            worker.path, worker.scale, p95, budget, worker.work.label(),
            self.preparation.label(), worker.gpu.label(), self.gpu.label()
        );
        self.samples = 0;
        self.gaps.clear();
        self.preparation = Average::default();
        self.gpu = Average::default();
    }

    pub fn paint(
        &mut self,
        p: &egui::Painter,
        rect: egui::Rect,
        worker: &Mutex<Worker>,
        id: Option<Instant>,
        gpu: Option<f32>,
        now: Instant,
        interval: Option<Duration>,
    ) {
        let elapsed = now.saturating_duration_since(*self.start.get_or_insert(now));
        if elapsed >= Duration::from_secs(3) {
            // Discard paused/background time and the first interval after resume.
            *self = Self::default();
            self.start = Some(now);
            *worker.lock().unwrap() = Worker::default();
        } else if elapsed >= Duration::from_secs(1) {
            let window = std::mem::take(&mut *worker.lock().unwrap());
            self.refresh(window, elapsed, interval);
            self.start = Some(now);
        }
        self.observe(now, id);
        self.preparation.push(now.elapsed().as_secs_f32() * 1000.);
        if let Some(ms) = gpu {
            self.gpu.push(ms);
        }
        let font = egui::FontId::monospace((rect.height() * 0.022).clamp(9., 16.));
        let galley = p.layout_no_wrap(self.text.clone(), font, egui::Color32::WHITE);
        let at = egui::pos2(
            rect.center().x - galley.size().x / 2.,
            rect.bottom() - galley.size().y - 8.,
        );
        p.rect_filled(
            egui::Rect::from_min_size(at, galley.size()).expand(4.),
            3.,
            egui::Color32::from_black_alpha(195),
        );
        p.galley(at, galley, egui::Color32::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_paints_do_not_count_as_output_and_missing_gpu_is_explicit() {
        let start = Instant::now();
        let mut overlay = Overlay::default();
        let mut worker = Worker::default();
        for n in 0..90 {
            let t = start + Duration::from_micros(n * 11111);
            overlay.observe(t, Some(t));
            overlay.observe(t, Some(t));
            if n % 3 == 0 {
                worker.tick(Duration::from_millis(3), None, 2, true, true, true);
            }
        }
        overlay.refresh(
            worker,
            Duration::from_secs(1),
            Some(Duration::from_micros(11111)),
        );
        assert!(overlay.text.contains("90 out  30 src FPS"));
        assert!(overlay.text.contains("11.1 / 11.1"));
        assert!(overlay.text.contains("GPU --"));
        assert_eq!(overlay.samples, 0);
    }
}
