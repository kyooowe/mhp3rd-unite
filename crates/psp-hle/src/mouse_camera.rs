use crate::memory::{PspMemory, RAM_BASE, RAM_SIZE};

// MHP3rd HD follow camera, just before the game rotates its offset and resolves collisions.
pub(crate) const ROTATION_HELPER: u32 = 0x0887_8b70;
const RETURN: u32 = 0x088e_626c;

fn ram(ptr: u32, len: u32) -> bool {
    ptr & 3 == 0 && (RAM_BASE..=RAM_BASE + RAM_SIZE as u32 - len).contains(&ptr)
}

pub fn gameplay(mem: &PspMemory) -> bool {
    let matches = |addr, name: &[u8]| mem.read_slice(addr, name.len()) == Some(name);
    if matches(0x0a05_e620, b"game_task.ovl\0") {
        let menu = mem.read_u32(0x09ff_53b0);
        ram(menu, 0xb96)
            && [4, 0x18, 0xb95]
                .into_iter()
                .all(|off| mem.read_u8(menu + off) == 0)
            && !matches(0x0a1b_b020, b"result.ovl\0")
    } else if matches(0x0a05_e620, b"lobby_task.ovl\0") {
        let hub = mem.read_u32(0x0a25_dd28);
        ram(hub, 4) && mem.read_u32(hub) == 0
    } else {
        false
    }
}

// Advance on actual guest follow-camera updates (normally 30 Hz), independent
// of input polling and the launcher's interpolated display frame rate.
#[derive(Default)]
struct Recenter {
    step: u8,
    duration: u8,
}

impl Recenter {
    fn advance(&mut self, yaw: f32, pitch: f32) -> f32 {
        if self.duration == 0 {
            self.duration = (6. + yaw.abs() / 20.).max(pitch.abs() / 4.).ceil() as u8;
        }
        // Smoothstep expressed as a share of the remaining angle. Recompute
        // that angle against the moving monster, never the original bearing.
        let ease = |step: u8| {
            let t = f32::from(step) / f32::from(self.duration);
            t * t * (3. - 2. * t)
        };
        let previous = ease(self.step);
        self.step += 1;
        (ease(self.step) - previous) / (1. - previous)
    }
}

#[derive(Default)]
pub struct MouseCamera {
    pending: Option<[f32; 2]>,
    pitch: Option<f32>,
    age: u8,
    target: Option<[f32; 3]>,
    recenter: Option<Recenter>,
    follow_speed: [f32; 2],
}

impl MouseCamera {
    /// An absent target also signals a manual override from the input layer.
    pub fn update_target(
        &mut self,
        motion: Option<[f32; 2]>,
        target: Option<[f32; 3]>,
        recenter: bool,
        follow: bool,
    ) {
        self.update(motion.or(target.map(|_| [0.; 2])));
        if recenter || target.is_none() {
            self.recenter = target.map(|_| Recenter::default());
        }
        if !follow || target.is_none() || recenter {
            self.follow_speed = [0.; 2];
        }
        self.target = target.filter(|_| follow || self.recenter.is_some());
    }

    // Guest camera ticks can be less frequent than input polls.
    pub fn update(&mut self, degrees: Option<[f32; 2]>) {
        let Some([x, y]) = degrees.filter(|v| v.iter().all(|d| d.is_finite())) else {
            *self = Self::default();
            return;
        };
        if self.age >= 4 {
            *self = Self::default();
        }
        self.age += 1;
        let delta = self.pending.get_or_insert([0.; 2]);
        delta[0] += x;
        delta[1] += y;
    }

    pub(crate) fn apply(&mut self, mem: &mut PspMemory, r: &[u32; 32]) {
        if r[31] != RETURN {
            return;
        }
        let Some([mut dx, mut dy]) = self.pending.take() else {
            return;
        };
        self.age = 0;
        let (cam, sp) = (r[17], r[29]);
        if !ram(cam, 0x92)
            || !ram(sp, 0x58)
            || r[5] != sp + 0x50
            || mem.read_u32(ROTATION_HELPER) != 0x27bd_ffe0
            || mem.read_u32(RETURN - 8) != 0x0e21_e2dc
            || mem.read_u32(0x088e_6254) != 0x27a5_0050
            || mem.read_u8(cam + 0x76) != 0
            || mem.read_u8(cam + 0x91) < 128
            || mem.read_u8(cam + 0x8e) != 0
            || mem.read_u16(cam + 0x84) & 0x150 != 0
        {
            self.pitch = None;
            return;
        }
        let preset = mem.read_u32(cam + 0x70);
        if !ram(preset, 0x14) {
            self.pitch = None;
            return;
        }
        let read = |a| f32::from_bits(mem.read_u32(a));
        let (y, z, h, eye) = (
            read(sp + 0x34),
            read(sp + 0x38),
            read(preset + 0x10),
            read(cam + 4),
        );
        let radius = (y - h).hypot(z);
        if !(1.0..10000.).contains(&radius) || !eye.is_finite() {
            self.pitch = None;
            return;
        }
        if let Some([tx, ty, tz]) = self.target.take() {
            // The eye orbits the game's follow point, looking down -Z at yaw zero.
            let x = read(cam + 0x10) - tx;
            let depth = read(cam + 0x18) - tz;
            let height = read(cam + 0x14) - ty - 120.;
            let distance = x.hypot(depth);
            if (50.0..100_000.).contains(&distance) && height.is_finite() {
                let yaw = mem.read_u16(cam + 0x82);
                let goal =
                    (x.atan2(depth) * (65536. / std::f32::consts::TAU)).round() as i32 as u16;
                let delta = yaw.wrapping_sub(goal) as i16 as f32 * (360. / 65536.);
                let pitch = self.pitch.unwrap_or_else(|| (y - h).atan2(z.abs()));
                // Compensate for the follow camera's vertical offset, while
                // keeping the hunter visible when a monster passes overhead.
                let tilt = (height.atan2(distance).to_degrees() * 1.15 + 1.).clamp(-30., 42.);
                let vertical = tilt - pitch.to_degrees();
                if let Some(turn) = &mut self.recenter {
                    let weight = turn.advance(delta, vertical);
                    // Limit late corrections if a monster dashes past the hunter.
                    dx = (delta * weight).clamp(-18., 18.);
                    dy = (vertical * weight).clamp(-6., 6.);
                    if turn.step == turn.duration {
                        self.recenter = None;
                    }
                } else {
                    // Ease back into continuous tracking after a swipe or stick turn.
                    let steer = |speed: f32, error: f32, limit: f32| {
                        let next = (speed * 0.36 + error * 0.16).clamp(-limit, limit);
                        next.clamp(speed - limit * 0.25, speed + limit * 0.25)
                            .clamp(error.min(0.), error.max(0.))
                    };
                    dx = steer(self.follow_speed[0], delta, 12.);
                    dy = steer(self.follow_speed[1], vertical, 3.);
                    self.follow_speed = [dx, dy];
                }
            }
        }
        if dx != 0. {
            let turn = (dx * 65536. / 360.).round() as i32;
            let yaw = mem.read_u16(cam + 0x82).wrapping_sub(turn as u16);
            mem.write_u16(cam + 0x80, yaw);
            mem.write_u16(cam + 0x82, yaw);
            mem.write_u32(sp + 0x54, yaw as i16 as i32 as u32);
        }
        if dy != 0. || self.pitch.is_some() {
            let old = self.pitch.unwrap_or_else(|| (y - h).atan2(z.abs()));
            let pitch = (old + dy.to_radians()).clamp(-60f32.to_radians(), 70f32.to_radians());
            self.pitch = Some(pitch);
            let (sin, cos) = pitch.sin_cos();
            mem.write_u32(sp + 0x34, (h + radius * sin).to_bits());
            mem.write_u32(sp + 0x38, (radius * cos).copysign(z).to_bits());
            if dy != 0. {
                mem.write_u32(cam + 4, (eye + radius * (sin - old.sin())).to_bits());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn follow_camera(mem: &mut PspMemory) -> [u32; 32] {
        let (cam, sp, preset) = (0x09f4_e320, 0x083d_f940, 0x0900_0000);
        let mut r = [0; 32];
        r[31] = RETURN;
        r[17] = cam;
        r[29] = sp;
        r[5] = sp + 0x50;
        mem.write_u32(ROTATION_HELPER, 0x27bd_ffe0);
        mem.write_u32(RETURN - 8, 0x0e21_e2dc);
        mem.write_u32(0x088e_6254, 0x27a5_0050);
        mem.write_u32(cam + 0x70, preset);
        mem.write_u32(sp + 0x38, 100f32.to_bits());
        mem.write_u8(cam + 0x91, 255);
        r
    }

    #[test]
    fn recenter_eases_both_axes_once_and_then_leaves_the_camera_alone() {
        let mut mem = PspMemory::new();
        let mut camera = MouseCamera::default();
        let r = follow_camera(&mut mem);
        let cam = r[17];
        let right = Some([1000., 300., 0.]);
        camera.update_target(None, right, true, false);
        let mut turns = Vec::new();
        let mut previous = 0u16;
        for _ in 0..11 {
            let pitch = camera.pitch.unwrap_or_default();
            camera.update_target(None, right, false, false);
            camera.apply(&mut mem, &r);
            let yaw = mem.read_u16(cam + 0x82);
            let step = previous.wrapping_sub(yaw);
            assert!((1..=3277).contains(&step));
            turns.push(step);
            previous = yaw;
            let tilt = (pitch - camera.pitch.unwrap()).to_degrees();
            assert!(tilt > 0. && tilt <= 6.01);
        }
        assert!(turns[0] < turns[5] && turns[10] < turns[5]);
        assert!(camera.recenter.is_none());
        assert_eq!(mem.read_u16(cam + 0x82), 0xc000);
        let ahead = Some([0., 0., -1000.]);
        camera.update_target(None, ahead, false, false);
        camera.apply(&mut mem, &r);
        assert_eq!(mem.read_u16(cam + 0x82), 0xc000);
        camera.update_target(None, ahead, false, true);
        camera.apply(&mut mem, &r);
        assert!((0xc001..0xd000).contains(&mem.read_u16(cam + 0x82)));
    }

    #[test]
    fn manual_motion_cancels_a_turn_and_follow_resumes_gradually() {
        let mut mem = PspMemory::new();
        let mut camera = MouseCamera::default();
        let r = follow_camera(&mut mem);
        let yaw = r[17] + 0x82;
        let right = Some([1000., 0., 0.]);
        camera.update_target(None, right, true, true);
        camera.apply(&mut mem, &r);
        let before = mem.read_u16(yaw);
        camera.update_target(Some([-45., 0.]), None, false, false);
        camera.apply(&mut mem, &r);
        let manual = before.wrapping_add(8192);
        assert_eq!(mem.read_u16(yaw), manual);
        camera.update_target(None, right, false, false);
        camera.apply(&mut mem, &r);
        assert_eq!(mem.read_u16(yaw), manual);
        camera.update_target(None, right, false, true);
        camera.apply(&mut mem, &r);
        assert!((1..=547).contains(&manual.wrapping_sub(mem.read_u16(yaw))));
    }

    #[test]
    fn recenter_uses_short_path_across_zero_and_tracks_a_moving_target() {
        let mut mem = PspMemory::new();
        let mut camera = MouseCamera::default();
        let r = follow_camera(&mut mem);
        let yaw = r[17] + 0x82;
        mem.write_u16(yaw, 0x1000);
        for tick in 0..12 {
            let x = if tick < 3 { 300. } else { 1000. };
            let before = mem.read_u16(yaw);
            camera.update_target(None, Some([x, 0., -1000.]), tick == 0, false);
            camera.apply(&mut mem, &r);
            assert!(before.wrapping_sub(mem.read_u16(yaw)) <= 3277);
        }
        assert_eq!(mem.read_u16(yaw), 0xe000);
    }

    #[test]
    fn follow_camera_consumes_accumulated_turn_once_and_preserves_pitch() {
        let mut mem = PspMemory::default();
        let mut mouse = MouseCamera::default();
        let r = follow_camera(&mut mem);
        let (cam, sp) = (r[17], r[29]);
        mouse.update(Some([45., 15.]));
        mouse.update(Some([45., 15.]));
        mouse.apply(&mut mem, &r);
        assert_eq!(mem.read_u16(cam + 0x82), 0xc000);
        assert_eq!(mem.read_u32(sp + 0x54), 0xffff_c000);
        assert!((f32::from_bits(mem.read_u32(sp + 0x34)) - 50.).abs() < 0.001);
        mem.write_u32(sp + 0x34, 0);
        mem.write_u32(sp + 0x38, 100f32.to_bits());
        mouse.update(Some([0., 0.]));
        mouse.apply(&mut mem, &r);
        assert_eq!(mem.read_u16(cam + 0x82), 0xc000);
        assert!((f32::from_bits(mem.read_u32(sp + 0x34)) - 50.).abs() < 0.001);
        for (addr, value) in [
            (cam + 0x91, 0),
            (cam + 0x76, 1),
            (cam + 0x8e, 1),
            (cam + 0x84, 16),
            (RETURN - 8, 0),
        ] {
            let old = mem.read_u8(addr);
            mem.write_u8(addr, value);
            mouse.update(Some([90., 30.]));
            mouse.apply(&mut mem, &r);
            assert_eq!(mem.read_u16(cam + 0x82), 0xc000);
            assert!(mouse.pitch.is_none());
            mem.write_u8(addr, old);
        }
        mouse.update(Some([90., 30.]));
        mouse.update(None);
        mouse.apply(&mut mem, &r);
        assert_eq!(mem.read_u16(cam + 0x82), 0xc000);
    }
}
