use super::FpsTarget::{self, *};
use std::time::{Duration, Instant};

fn preset(tier: u32, hz: u32) -> (u32, FpsTarget) {
    match tier {
        1 => (1, Fps60),
        3 => (
            3,
            if hz >= 119 {
                Fps120
            } else if hz >= 89 {
                Fps90
            } else {
                Fps60
            },
        ),
        _ => (2, if hz >= 89 { Fps90 } else { Fps60 }),
    }
}

#[cfg(target_os = "android")]
pub fn apply_preset(c: &mut super::LauncherConfig) {
    use super::platform::*;
    use std::sync::atomic::Ordering::Relaxed;
    (c.resolution_scale, c.fps_target) = preset(TIER.load(Relaxed), MAX_HZ.load(Relaxed));
    c.adaptive_resolution = true;
    c.thermal_scaling = true;
    c.lightweight_interpolation = true;
}

#[derive(Default)]
pub struct Policy {
    heat: u32,
    cool_since: Option<Instant>,
    request: Option<(u32, Instant)>,
    window: Option<(Instant, FpsTarget)>,
    last_image: Option<Instant>,
    images: u32,
    generated: u32,
    pressure: u32,
    stable: u32,
    reduction: u32,
}
impl Policy {
    // Count distinct presentations, excluding idle UI repaints. A window
    // without enough interpolated samples cannot tell us about GPU pressure.
    pub fn observe(
        &mut self,
        now: Instant,
        image: Option<Instant>,
        generated: bool,
        fps: FpsTarget,
        adaptive: bool,
    ) {
        if !adaptive || !fps.interpolates() {
            self.window = None;
            self.reduction = 0;
            self.pressure = 0;
            self.stable = 0;
            return;
        }
        let (start, goal) = *self.window.get_or_insert((now, fps));
        let elapsed = now.duration_since(start);
        if goal != fps || elapsed >= Duration::from_secs(1) {
            if goal == fps && elapsed < Duration::from_secs(2) && self.generated >= 6 {
                let ratio = self.images as f64 * fps.frame_interval_us() as f64
                    / elapsed.as_micros() as f64;
                self.pressure = if ratio < 0.85 { self.pressure + 1 } else { 0 };
                self.stable = if ratio >= 0.96 { self.stable + 1 } else { 0 };
                if self.pressure >= 2 {
                    self.reduction = (self.reduction + 1).min(3);
                    self.pressure = 0;
                } else if self.stable >= 6 {
                    self.reduction = self.reduction.saturating_sub(1);
                    self.stable = 0;
                }
            } else {
                self.pressure = 0;
                self.stable = 0;
            }
            self.window = Some((now, fps));
            self.images = 0;
            self.generated = 0;
        }
        if image.is_some() && image != self.last_image {
            self.images += 1;
            self.generated += u32::from(generated);
        }
        self.last_image = image;
    }

    fn limits(
        &mut self,
        now: Instant,
        heat: u32,
        scale: u32,
        fps: FpsTarget,
        max: u32,
        active: u32,
    ) -> (u32, FpsTarget, u32) {
        if heat >= self.heat {
            self.heat = heat;
            self.cool_since = None;
        } else if now.duration_since(*self.cool_since.get_or_insert(now)) >= Duration::from_secs(10)
        {
            self.heat = heat;
            self.cool_since = None;
        }
        let (cap, hz) = match self.heat {
            4..=u32::MAX => (1, 30),
            3 => (2, 60),
            2 => (3, 90),
            _ => (8, 180),
        };
        if !fps.interpolates() && fps != Fps30 {
            return (scale.min(cap), fps, 0);
        }
        let target = ((1_000_000.0 / fps.frame_interval_us() as f64).round() as u32)
            .min(hz)
            .min(max);
        let (last, since) = *self.request.get_or_insert((target, now));
        if last != target {
            self.request = Some((target, now));
        }
        // Leave the rate request in place even when the OS declines it.
        let actual = if last == target && now.duration_since(since) >= Duration::from_secs(2) {
            target.min(active)
        } else {
            target
        };
        (
            scale.min(cap),
            match actual {
                119.. => Fps120,
                89.. => Fps90,
                59.. => Fps60,
                _ => Fps30,
            },
            target,
        )
    }
    #[cfg(target_os = "android")]
    pub fn effective(&mut self, c: &super::LauncherConfig, scale: u32) -> (u32, FpsTarget, u32) {
        use super::platform::*;
        use std::sync::atomic::Ordering::Relaxed;
        let heat = if c.thermal_scaling {
            HEAT.load(Relaxed)
        } else {
            self.heat = 0;
            0
        };
        let (scale, fps, hz) = self.limits(
            Instant::now(),
            heat,
            scale,
            c.fps_target,
            MAX_HZ.load(Relaxed),
            ACTIVE_HZ.load(Relaxed),
        );
        REQUEST_HZ.store(hz, Relaxed);
        let divisor = if self.heat >= 2 {
            8
        } else if c.lightweight_interpolation {
            2
        } else {
            1
        };
        (scale, fps, (divisor << self.reduction).min(8))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slow_interpolation_degrades_and_recovers() {
        let mut p = Policy::default();
        let t = Instant::now();
        for i in 0..=80 {
            let now = t + Duration::from_millis(i * 25);
            p.observe(now, Some(now), true, Fps60, true);
        }
        assert_eq!(p.reduction, 1);
        for i in 1..=370 {
            let now = t + Duration::from_millis(2000 + i * 17);
            p.observe(now, Some(now), true, Fps60, true);
        }
        assert_eq!(p.reduction, 0);
    }
    #[test]
    fn presets_and_limits() {
        assert_eq!(preset(1, 120), (1, Fps60));
        assert_eq!(preset(3, 90), (3, Fps90));
        let mut p = Policy::default();
        let t = Instant::now();
        assert_eq!(p.limits(t, 0, 4, Fps120, 120, 60), (4, Fps120, 120));
        assert_eq!(
            p.limits(t + Duration::from_secs(3), 0, 4, Fps120, 120, 60),
            (4, Fps60, 120)
        );
        assert_eq!(
            p.limits(t + Duration::from_secs(4), 4, 4, Fps120, 120, 120),
            (1, Fps30, 30)
        );
        assert_eq!(
            p.limits(t + Duration::from_secs(5), 0, 4, Fps120, 120, 120),
            (1, Fps30, 30)
        );
        assert_eq!(
            p.limits(t + Duration::from_secs(16), 0, 4, Fps120, 120, 120),
            (4, Fps120, 120)
        );
    }
}
