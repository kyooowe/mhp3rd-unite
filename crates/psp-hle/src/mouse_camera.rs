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

#[derive(Default)]
pub struct MouseCamera {
    pending: Option<[f32; 2]>,
    pitch: Option<f32>,
    age: u8,
}

impl MouseCamera {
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
        let Some([dx, dy]) = self.pending.take() else {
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

    #[test]
    fn follow_camera_consumes_accumulated_turn_once_and_preserves_pitch() {
        let mut mem = PspMemory::default();
        let mut mouse = MouseCamera::default();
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
