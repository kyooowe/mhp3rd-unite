//! Charge Blade with an optional local model and embedded Wavefront fallback in
//! the launcher and rendered in the depth-tested scene on desktop and Android.
use crate::{
    charge_blade::{Mode, Move, PhialType, VisualSnapshot},
    ge::SceneCamera,
};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialPalette {
    pub steel: [u8; 3],
    pub dark_iron: [u8; 3],
    pub trim: [u8; 3],
    pub grip: [u8; 3],
    pub energy: [u8; 3],
    pub burst: [u8; 3],
    pub outline: [u8; 3],
}

pub fn palette(phial_type: PhialType) -> MaterialPalette {
    match phial_type {
        // Proto Impact CB: forged gunmetal steel, warm brass trim, amber-gold KO energy.
        PhialType::Impact => MaterialPalette {
            steel: [155, 161, 167],
            dark_iron: [58, 62, 70],
            trim: [202, 139, 64],
            grip: [78, 52, 38],
            energy: [255, 119, 34],
            burst: [255, 220, 118],
            outline: [28, 24, 22],
        },
        // Proto Element CB: tempered slate-blue, brushed silver edges, electric cyan energy.
        PhialType::Element => MaterialPalette {
            steel: [134, 164, 192],
            dark_iron: [38, 54, 72],
            trim: [198, 220, 232],
            grip: [42, 48, 64],
            energy: [76, 228, 255],
            burst: [148, 244, 255],
            outline: [18, 28, 38],
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Edge,
    Steel,
    DarkIron,
    Trim,
    Grip,
    Energy,
}

#[derive(Clone, Copy, Debug)]
pub struct Tri {
    pub v: [[f32; 3]; 3],
    pub part: Part,
    pub emissive: bool,
    mapped: Option<([[f32; 2]; 3], [[f32; 2]; 3])>,
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub tris: Vec<Tri>,
}

/// World-space shaded triangle ready for GE 3D projection & depth-buffered rasterization.
/// Color is packed as PSP ABGR (`u32::from_le_bytes([r, g, b, a])`).
#[derive(Clone, Copy, Debug)]
pub struct WorldTri {
    pub v: [[f32; 3]; 3],
    pub col: u32,
    pub uv: [[f32; 2]; 3],
}

#[cfg(local_charge_blade)]
const LOCAL: &[u8] = include_bytes!("../../../extracted/charge_blade.bin");
#[cfg(not(local_charge_blade))]
const LOCAL: &[u8] = &[];

struct Imported {
    hunter: [Vec<[Joint; 20]>; 23],
    texture: &'static [u8],
    parts: [Mesh; 4],
    motion: [Vec<[f32; 4]>; 4],
}

static IMPORTED: std::sync::LazyLock<Option<Imported>> =
    std::sync::LazyLock::new(|| Imported::parse(LOCAL));

pub(crate) fn imported_texture() -> Option<&'static [u8]> {
    IMPORTED.as_ref().map(|model| model.texture)
}

impl Imported {
    fn sample(&self, clip: usize, progress: f32) -> [f32; 4] {
        let frames = &self.motion[clip];
        let frame = progress.clamp(0., 1.) * (frames.len() - 1) as f32;
        let a = frames[frame.floor() as usize];
        let b = frames[frame.ceil() as usize];
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * frame.fract())
    }

    // Retiming is local to the weapon. The PSP actor and hit windows keep
    // their own clock. Coordinates are axial travel, depth, half-width and
    // panel slide, in source-model units.
    fn mechanism(&self, v: VisualSnapshot, lock: f32) -> [f32; 4] {
        let t = v.move_progress;
        let axe = self.sample(0, 1.);
        let (clip, phase) = match v.current_move {
            Move::DrawAxe | Move::MorphToAxe => (0, t / 0.39),
            Move::MorphToSword | Move::ElementalRoundslash => (1, t / 0.42),
            Move::ElementDischarge2 => (2, t),
            Move::ShieldThrust => (3, t),
            _ => return [axe[0], axe[1], axe[2] * lock, 0.],
        };
        let mut state = self.sample(clip, phase);
        // Blend the small quantization differences at shared endpoints.
        let weight = match clip {
            1 => 1. - ease(phase / 0.08),
            2 => 1. - ease(phase.min(1. - phase) / 0.08),
            _ => 0.,
        };
        for i in 0..4 {
            state[i] += (axe[i] - state[i]) * weight;
        }
        state
    }

    fn parse(bytes: &'static [u8]) -> Option<Self> {
        let (texture, mut rest) = bytes
            .strip_prefix(b"CB06")?
            .split_at_checked(128 * 256 * 4)?;
        let mut parts = std::array::from_fn(|_| Mesh::default());
        for mesh in &mut parts {
            let (size, data) = rest.split_at_checked(4)?;
            let count = u32::from_le_bytes(size.try_into().ok()?) as usize;
            if !(1..=4096).contains(&count) {
                return None;
            }
            let (records, tail) = data.split_at_checked(count * 75)?;
            rest = tail;
            for record in records.chunks_exact(75) {
                let mut v = [[0.; 3]; 3];
                let mut uv = [[0.; 2]; 3];
                let mut delta = [[0.; 2]; 3];
                for (i, corner) in record.chunks_exact(25).enumerate() {
                    for (dest, bytes) in v[i]
                        .iter_mut()
                        .chain(&mut uv[i])
                        .zip(corner.chunks_exact(4))
                    {
                        *dest = f32::from_le_bytes(bytes.try_into().ok()?);
                        if !dest.is_finite() || dest.abs() > 1024. {
                            return None;
                        }
                    }
                    let shift = f32::from_le_bytes(corner[21..25].try_into().ok()?);
                    if !shift.is_finite() || shift.abs() > 40. {
                        return None;
                    }
                    delta[i][1] = shift;
                    delta[i][0] = match corner[20] {
                        0 => 0.,
                        1 => -1.,
                        2 => 1.,
                        _ => return None,
                    };
                }
                mesh.tris.push(Tri {
                    v,
                    mapped: Some((uv, delta)),
                    part: Part::Steel,
                    emissive: false,
                });
            }
        }
        let mut motion = std::array::from_fn(|_| Vec::new());
        for clip in &mut motion {
            let (size, data) = rest.split_at_checked(2)?;
            let count = u16::from_le_bytes(size.try_into().ok()?) as usize;
            if !(2..=256).contains(&count) {
                return None;
            }
            let (records, tail) = data.split_at_checked(count * 16)?;
            rest = tail;
            for record in records.chunks_exact(16) {
                let mut frame = [0.; 4];
                for (value, bytes) in frame.iter_mut().zip(record.chunks_exact(4)) {
                    *value = f32::from_le_bytes(bytes.try_into().ok()?);
                    if !value.is_finite() || value.abs() > 256. {
                        return None;
                    }
                }
                clip.push(frame);
            }
        }
        let mut hunter = std::array::from_fn(|_| Vec::new());
        for clip in &mut hunter {
            let (size, data) = rest.split_at_checked(2)?;
            let count = u16::from_le_bytes(size.try_into().ok()?) as usize;
            if !(2..=256).contains(&count) {
                return None;
            }
            let (records, tail) = data.split_at_checked(count * 960)?;
            rest = tail;
            for frame in records.chunks_exact(960) {
                let mut joints = [[0.; 12]; 20];
                for (value, bytes) in joints.iter_mut().flatten().zip(frame.chunks_exact(4)) {
                    *value = f32::from_le_bytes(bytes.try_into().ok()?);
                    if !value.is_finite() || value.abs() > 512. {
                        return None;
                    }
                }
                clip.push(joints);
            }
        }
        rest.is_empty().then_some(Self {
            texture,
            parts,
            motion,
            hunter,
        })
    }
}

impl Mesh {
    // Embedded Wavefront assets contain indexed triangles and named materials.
    // Parse once at first use. Coordinates are in the hunter's local units.
    fn from_obj(source: &str) -> Self {
        let mut positions = Vec::<[f32; 3]>::new();
        let mut mesh = Self::default();
        let mut part = Part::DarkIron;
        for line in source.lines() {
            let mut fields = line.split_whitespace();
            match fields.next() {
                Some("v") => positions.push(std::array::from_fn(|_| {
                    fields.next().unwrap().parse().unwrap()
                })),
                Some("usemtl") => {
                    part = match fields.next().unwrap() {
                        "steel" => Part::Steel,
                        "edge" => Part::Edge,
                        "iron" => Part::DarkIron,
                        "energy" => Part::Energy,
                        "brass" => Part::Trim,
                        "grip" => Part::Grip,
                        other => panic!("unknown Charge Blade material {other}"),
                    }
                }
                Some("f") => {
                    let v = std::array::from_fn(|_| {
                        positions[fields.next().unwrap().parse::<usize>().unwrap() - 1]
                    });
                    assert!(
                        fields.next().is_none(),
                        "triangulate the Charge Blade mesh before export"
                    );
                    mesh.tris.push(Tri {
                        v,
                        part,
                        emissive: part == Part::Energy,
                        mapped: None,
                    });
                }
                _ => {}
            }
        }
        mesh
    }

    /// Exports the original Charge Blade mesh as Wavefront `.obj` text for Blender inspection.
    #[allow(dead_code)]
    pub fn to_obj(&self, label: &str) -> String {
        let mut out = format!("# MHP3rd Unite asset: {label}\no {label}\n");
        let mut idx = 1usize;
        for tri in &self.tris {
            for v in tri.v {
                out.push_str(&format!("v {:.4} {:.4} {:.4}\n", v[0], v[1], v[2]));
            }
            out.push_str(&format!("f {} {} {}\n", idx, idx + 1, idx + 2));
            idx += 3;
        }
        out
    }
}

pub fn sword_mesh() -> Mesh {
    Mesh::from_obj(include_str!("../../../assets/charge_blade/sword.obj"))
}
pub fn shield_mesh() -> Mesh {
    Mesh::from_obj(include_str!("../../../assets/charge_blade/shield.obj"))
}
pub fn axe_mesh() -> Mesh {
    Mesh::from_obj(include_str!("../../../assets/charge_blade/axe.obj"))
}

/// Generates a Wavefront `.obj` string for the requested Charge Blade variant and mode.
#[allow(dead_code)]
pub fn export_obj(phial_type: PhialType, mode: Mode) -> String {
    let prefix = match phial_type {
        PhialType::Impact => "proto_impact_cb",
        PhialType::Element => "proto_element_cb",
    };
    match mode {
        Mode::Sword => {
            let mut combined = sword_mesh();
            combined.tris.extend(shield_mesh().tris);
            combined.to_obj(&format!("{prefix}_sword_shield"))
        }
        Mode::Axe => axe_mesh().to_obj(&format!("{prefix}_axe")),
    }
}

fn rotate_xyz(p: [f32; 3], [rx, ry, rz]: [f32; 3]) -> [f32; 3] {
    let (sx, cx) = rx.sin_cos();
    let (sy, cy) = ry.sin_cos();
    let (sz, cz) = rz.sin_cos();
    let x1 = p[0] * cz - p[1] * sz;
    let y1 = p[0] * sz + p[1] * cz;
    let z1 = p[2];
    let x2 = x1;
    let y2 = y1 * cx - z1 * sx;
    let z2 = y1 * sx + z1 * cx;
    [x2 * cy + z2 * sy, y2, -x2 * sy + z2 * cy]
}

#[inline]
fn add3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn mul3(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

#[inline]
fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm3(a: [f32; 3]) -> [f32; 3] {
    let len = dot3(a, a).sqrt();
    if len > 1e-6 {
        [a[0] / len, a[1] / len, a[2] / len]
    } else {
        [0.0, 1.0, 0.0]
    }
}

fn energy_color(base: [u8; 3], energy: u8, time: f32) -> [u8; 3] {
    match energy {
        0..=24 => [base[0] / 3 + 40, base[1] / 3 + 40, base[2] / 3 + 44],
        25..=49 => [255, 206, 72], // Yellow charge
        50..=99 => [255, 92, 54],  // Red charge
        _ => {
            let pulse = 0.5 + 0.5 * (time * 12.0).sin();
            [
                255,
                (72.0 + 130.0 * pulse) as u8,
                (54.0 + 120.0 * pulse) as u8,
            ]
        }
    }
}

fn shade_abgr(base: [u8; 3], light: f32, red_tint: f32, alpha: u8) -> u32 {
    let r = (base[0] as f32 * light + 255.0 * red_tint * 0.28).clamp(0.0, 255.0) as u8;
    let g = (base[1] as f32 * light * (1.0 - red_tint * 0.18)).clamp(0.0, 255.0) as u8;
    let b = (base[2] as f32 * light * (1.0 - red_tint * 0.22)).clamp(0.0, 255.0) as u8;
    u32::from_le_bytes([r, g, b, alpha])
}

#[derive(Clone, Copy)]
struct Pose {
    offset: [f32; 3],
    rot: [f32; 3],
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Pose {
    fn blend(self, to: Self, t: f32) -> Self {
        let mix = |a, b| add3(a, mul3(sub3(b, a), ease(t)));
        Self {
            offset: mix(self.offset, to.offset),
            rot: mix(self.rot, to.rot),
        }
    }
    fn point(self, local: [f32; 3]) -> [f32; 3] {
        add3(self.offset, rotate_xyz(local, self.rot))
    }
}

fn sword_poses(v: VisualSnapshot) -> (Pose, Pose) {
    let t = v.move_progress;
    let swing = if v.current_move == Move::ChargedDoubleSlash {
        // Two separate arcs crest at the two contact frames.
        let arc = |center: f32| ease(1. - (t - center).abs() / 0.17);
        arc(0.436) + arc(0.618)
    } else {
        ease(t / 0.37) * (1. - ease((t - 0.37) / 0.57))
    };
    if !v.drawn {
        return (
            Pose {
                offset: [-7.0, 103.0, -22.0],
                rot: [-0.08, 0.0, -0.64],
            },
            Pose {
                offset: [0.0, 110.0, -32.0],
                rot: [0.07, PI, 0.0],
            },
        );
    }
    match v.current_move {
        Move::Guard => (
            Pose {
                offset: [32.0, 88.0, 12.0],
                rot: [0.15, 0.1, -0.8],
            },
            Pose {
                offset: [-10.0, 104.0, 38.0],
                rot: [0.0, 0.0, 0.0],
            },
        ),
        Move::WeakSlash | Move::DrawSword | Move::ReturnStroke | Move::AdvancingSlash => (
            Pose {
                offset: [
                    34.0 - swing * 20.0,
                    96.0 + swing * 12.0,
                    18.0 + swing * 40.0,
                ],
                rot: [
                    0.6 + swing * 1.15,
                    if v.current_move == Move::ReturnStroke {
                        0.85 * swing
                    } else {
                        -0.55 * swing
                    },
                    -0.35 + swing * 0.8,
                ],
            },
            Pose {
                offset: [-32.0, 98.0, 14.0],
                rot: [0.1, 0.45, 0.15],
            },
        ),
        Move::ChargedDoubleSlash | Move::SpinningSlash | Move::ElementalRoundslash => (
            Pose {
                offset: [
                    38.0 - swing * 30.0,
                    98.0 + swing * 18.0,
                    18.0 + swing * 52.0,
                ],
                rot: [
                    0.5 + swing * 1.45,
                    swing * (t - 0.52) * 6.,
                    -0.25 + swing * 1.1,
                ],
            },
            Pose {
                offset: [-30.0, 100.0, 22.0],
                rot: [0.05, 0.25, 0.05],
            },
        ),
        Move::ShieldThrust | Move::ChargePhials => (
            Pose {
                offset: [24.0, 90.0 + swing * 8.0, 16.0],
                rot: [0.4, 0.0, -0.1],
            },
            Pose {
                offset: [-8.0, 104.0, 28.0 + swing * 32.0],
                rot: [0.25, 0.0, 0.0],
            },
        ),
        _ => (
            Pose {
                offset: [32.0, 96.0, 16.0],
                rot: [0.35, 0.15, -0.3],
            },
            Pose {
                offset: [-30.0, 98.0, 16.0],
                rot: [0.1, 0.4, 0.12],
            },
        ),
    }
}

fn axe_pose(v: VisualSnapshot) -> Pose {
    let t = v.move_progress;
    let swing = ease((t - 0.09) / 0.36) * (1. - ease((t - 0.51) / 0.46));
    match v.current_move {
        Move::MorphToAxe | Move::DrawAxe => Pose {
            offset: [
                10.0 - swing * 10.0,
                104.0 + swing * 20.0,
                18.0 + swing * 26.0,
            ],
            rot: [0.2 + swing * 1.1, 0.0, -0.3 + swing * 0.3],
        },
        Move::RisingSlash => Pose {
            offset: [6.0, 74.0 + swing * 58.0, 26.0 + swing * 34.0],
            rot: [1.5 - swing * 1.35, 0.0, 0.0],
        },
        Move::OverheadSlash | Move::AmpedElementDischarge => Pose {
            offset: [0.0, 134.0 - swing * 32.0, 22.0 + swing * 56.0],
            rot: [-0.35 + swing * 1.9, 0.0, 0.0],
        },
        Move::SuperAmpedElementDischarge => Pose {
            offset: [0.0, 148.0 - swing * 48.0, 18.0 + swing * 66.0],
            rot: [-0.55 + swing * 2.25, 0.0, 0.0],
        },
        Move::ElementDischarge2 => {
            let sweep = ease((t - 0.24) / 0.22) - ease((t - 0.50) / 0.22);
            Pose {
                offset: [26. - 52. * sweep, 100. + 12. * swing, 32. + 28. * swing],
                rot: [1.3, 0.9 - 1.8 * sweep, 0.68 - 1.36 * sweep],
            }
        }
        Move::ElementDischarge1 => Pose {
            offset: [26.0 - swing * 52.0, 102.0, 34.0 + swing * 26.0],
            rot: [1.15, -0.5 + swing * 1.0, 1.2 - swing * 2.4],
        },
        _ => Pose {
            offset: [12.0, 98.0, 14.0],
            rot: [0.42, 0.16, -0.42],
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_mesh(
    out: &mut Vec<WorldTri>,
    mesh: &Mesh,
    pose: &Pose,
    scale: f32,
    mechanism: [f32; 3],
    origin: [f32; 3],
    yaw: f32,
    view: [f32; 3],
    pal: MaterialPalette,
    e_col: [u8; 3],
    red_tint: f32,
) {
    if scale <= 0.001 {
        return;
    }
    // Build the rigid transform once per part instead of evaluating Euler
    // rotations for every corner of every triangle.
    let rotate = |v| rotate_xyz(rotate_xyz(v, pose.rot), [0., yaw, 0.]);
    let axis = [
        rotate([scale, 0., 0.]),
        rotate([0., scale, 0.]),
        rotate([0., 0., scale]),
    ];
    let center = add3(origin, rotate_xyz(pose.offset, [0., yaw, 0.]));
    let sun = norm3([0.45, 0.78, 0.42]);
    let half = norm3(add3(sun, view));
    for tri in &mesh.tris {
        let mut world = [[0.0_f32; 3]; 3];
        for i in 0..3 {
            let [mut x, mut y, z] = tri.v[i];
            if let Some((_, delta)) = tri.mapped {
                x += delta[i][0] * mechanism[0];
                y += delta[i][1] * mechanism[1] + delta[i][0].abs() * mechanism[2];
            }
            world[i] = add3(
                center,
                add3(mul3(axis[0], x), add3(mul3(axis[1], y), mul3(axis[2], z))),
            );
        }
        let n = norm3(cross3(sub3(world[1], world[0]), sub3(world[2], world[0])));
        let ndotl = dot3(n, sun).abs();
        let light = if tri.emissive {
            1.0
        } else {
            let spec = dot3(n, half).abs().powi(18);
            let rim = (1. - dot3(n, view).abs()).powi(3);
            0.39 + 0.75 * ndotl + 0.74 * spec + 0.18 * rim
        };
        if let Some((uv, _)) = tri.mapped {
            let col = shade_abgr([255; 3], 0.72 + 0.34 * light, red_tint, 255);
            out.push(WorldTri { v: world, col, uv });
            continue;
        }
        let base = match tri.part {
            Part::Edge => [244, 238, 220],
            Part::Steel => pal.steel,
            Part::DarkIron => pal.dark_iron,
            Part::Trim => pal.trim,
            Part::Grip => pal.grip,
            Part::Energy => e_col,
        };
        let col = if tri.emissive {
            shade_abgr(base, 1.0, red_tint * 0.5, 255)
        } else {
            shade_abgr(base, light, red_tint, 255)
        };
        // Dominant-axis projection in rest space keeps the brushed finish
        // anchored to each piece through the morph.
        let [x, y, z] =
            norm3(cross3(sub3(tri.v[1], tri.v[0]), sub3(tri.v[2], tri.v[0]))).map(f32::abs);
        let uv = tri.v.map(|[a, b, c]| {
            let [u, v] = if x > y && x > z {
                [c, b]
            } else if y > z {
                [a, c]
            } else {
                [a, b]
            };
            [128. + u * 2., 128. + v * 2.]
        });
        out.push(WorldTri { v: world, col, uv });
    }
}

fn emit_billboard_ring(
    out: &mut Vec<WorldTri>,
    center: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
    radius: f32,
    thickness: f32,
    segments: usize,
    col: u32,
) {
    let r_in = (radius - thickness * 0.5).max(0.5);
    let r_out = radius + thickness * 0.5;
    for i in 0..segments {
        let a0 = (i as f32 / segments as f32) * TAU;
        let a1 = ((i + 1) as f32 / segments as f32) * TAU;
        let d0 = add3(mul3(right, a0.cos()), mul3(up, a0.sin()));
        let d1 = add3(mul3(right, a1.cos()), mul3(up, a1.sin()));
        let i0 = add3(center, mul3(d0, r_in));
        let o0 = add3(center, mul3(d0, r_out));
        let i1 = add3(center, mul3(d1, r_in));
        let o1 = add3(center, mul3(d1, r_out));
        out.push(WorldTri {
            uv: [[0.; 2]; 3],
            v: [i0, o0, o1],
            col,
        });
        out.push(WorldTri {
            uv: [[0.; 2]; 3],
            v: [i0, o1, i1],
            col,
        });
    }
}

fn emit_billboard_ray(
    out: &mut Vec<WorldTri>,
    center: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
    angle: f32,
    inner: f32,
    outer: f32,
    half_width: f32,
    col: u32,
) {
    let dir = add3(mul3(right, angle.cos()), mul3(up, angle.sin()));
    let perp = add3(mul3(right, -angle.sin()), mul3(up, angle.cos()));
    let p0 = add3(center, mul3(dir, inner));
    let p1 = add3(center, mul3(dir, outer));
    let w = mul3(perp, half_width);
    out.push(WorldTri {
        uv: [[0.; 2]; 3],
        v: [sub3(p0, w), add3(p0, w), add3(p1, w)],
        col,
    });
    out.push(WorldTri {
        uv: [[0.; 2]; 3],
        v: [sub3(p0, w), add3(p1, w), sub3(p1, w)],
        col,
    });
}

const MODEL_SCALE: f32 = 0.49;

type Joint = [f32; 12];

struct HunterPose {
    joints: [Joint; 20],
    blend: f32,
}

impl HunterPose {
    fn sample(v: VisualSnapshot) -> Option<Self> {
        if !v.drawn {
            return None;
        }
        let model = IMPORTED.as_ref()?;
        let t = v.move_progress.clamp(0., 1.);
        let stance = match v.current_move {
            Move::MorphToAxe if t < 0.5 => Mode::Sword,
            Move::MorphToAxe | Move::DrawAxe => Mode::Axe,
            Move::MorphToSword | Move::ElementalRoundslash if t < 0.5 => Mode::Axe,
            Move::MorphToSword | Move::ElementalRoundslash => Mode::Sword,
            _ => v.mode,
        };
        let idle = match (stance, v.walking) {
            (Mode::Sword, false) => 8,
            (Mode::Axe, false) => 9,
            (Mode::Sword, true) => 10,
            (Mode::Axe, true) => 11,
        };
        let clip = match v.current_move {
            Move::Idle => idle,
            Move::Guard => 12,
            Move::ChargePhials => 13,
            Move::SpinningSlash => 14,
            Move::AdvancingSlash => 15,
            Move::ChargedDoubleSlash => 16,
            Move::ElementDischarge1 => 17,
            Move::AmpedElementDischarge => 18,
            Move::SuperAmpedElementDischarge => 19,
            Move::DrawSword => 20,
            Move::DrawAxe => 21,
            Move::ElementalRoundslash => 22,
            Move::MorphToAxe => 0,
            Move::MorphToSword => 1,
            Move::ElementDischarge2 => 2,
            Move::ShieldThrust => 3,
            Move::WeakSlash => 4,
            Move::ReturnStroke => 5,
            Move::RisingSlash => 6,
            Move::OverheadSlash => 7,
            Move::Evade => return None, // Keep the guest roll aligned with its displacement.
        };
        let sample = |index: usize, phase: f32| {
            let frames = &model.hunter[index];
            let f = phase * (frames.len() - 1) as f32;
            let a = &frames[f.floor() as usize];
            let b = &frames[f.ceil() as usize];
            std::array::from_fn::<_, 20, _>(|i| {
                std::array::from_fn::<_, 12, _>(|k| a[i][k] + (b[i][k] - a[i][k]) * f.fract())
            })
        };
        let rest = sample(idle, v.stance_phase.clamp(0., 1.));
        let mut joints = if clip == idle { rest } else { sample(clip, t) };
        let weight = match v.current_move {
            Move::Guard | Move::Idle => 1.,
            Move::DrawSword | Move::DrawAxe => ease((1. - t) / 0.16),
            _ => ease(t.min(1. - t) / 0.16),
        };
        for (joint, neutral) in joints.iter_mut().zip(rest) {
            for (x, base) in joint.iter_mut().zip(neutral) {
                *x = base + (*x - base) * weight;
            }
        }
        Some(Self { blend: 1., joints })
    }

    fn grip(&self, side: f32) -> [f32; 3] {
        let m = self.joints[if side > 0. { 8 } else { 12 }];
        std::array::from_fn(|k| m[k] * 78. * side + m[3 + k] * 37. - m[6 + k] * 3. + m[9 + k])
    }
}

// The local equipment record contains both the PMO in RAM and the address
// of its uploaded vertex block. Non-indexed strips advance within a group.
pub(crate) fn equipment_group(
    mem: &crate::memory::PspMemory,
    actor: u32,
    slot: u32,
    addr: u32,
    format: u32,
    stride: u32,
) -> Option<(u32, usize)> {
    let equipment = actor + 0xe04 + slot * 48;
    let base = mem.read_u32(equipment + 4);
    let offset = addr.checked_sub(base)?;
    if base == 0 || offset > 0xffff {
        return None;
    }
    let p = mem.read_u32(equipment);
    if !(0x08800000..0x09fe0000).contains(&p) || mem.read_u32(p) != 0x006f6d70 {
        return None;
    }
    let table = mem.read_u32(p + 36);
    let palette = mem.read_u32(p + 44);
    let data = mem.read_u32(p + 52);
    if [table, palette, data].iter().any(|&o| o > 0x8000) {
        return None;
    }
    let groups = (palette.checked_sub(table)? / 16).min(128);
    for i in 0..groups {
        let g = p + table + 16 * i;
        let first = mem.read_u32(g + 8);
        let start = mem.read_u32(g + 4);
        let index = mem.read_u32(g + 12);
        if start > 0xffff || offset < first {
            continue;
        }
        if index != 0 {
            if offset != first {
                continue;
            }
        } else if offset != first {
            let end = if i + 1 < groups {
                mem.read_u32(g + 20)
            } else {
                // Last strip has no following descriptor. Bound it by its
                // actual primitive stream, not the next equipment block.
                let mut n = 0u32;
                for pc in (start..first).step_by(4) {
                    let cmd = mem.read_u32(p + data + pc);
                    if cmd >> 24 == 4 {
                        n += cmd & 65535;
                    }
                }
                first.saturating_add(n.saturating_mul(stride))
            };
            if offset >= end {
                continue;
            }
        }
        let cmd = p + data + start + if index == 0 { 12 } else { 16 };
        if mem.read_u32(cmd) != (0x12000000 | (format & 0xffffff)) {
            continue;
        }
        let info = mem.read_u32(g);
        return Some((p + palette + 2 * (info >> 16), ((info >> 8) & 255) as usize));
    }
    None
}

pub(crate) fn chest_matrix(
    mem: &crate::memory::PspMemory,
    actor: u32,
    addr: u32,
    format: u32,
    bones: &[[f32; 16]; 8],
) -> Option<[f32; 16]> {
    let (palette, count) = equipment_group(mem, actor, 0, addr, format, 0)?;
    for i in 0..count.min(8) {
        let entry = palette + 2 * i as u32;
        if mem.read_u8(entry + 1) != 3 {
            continue;
        }
        let mut chest = *bones.get(mem.read_u8(entry) as usize)?;
        // The game folds the armor's quantization scale into the axes.
        // Keep its rotation and translation, with weapon lengths in world units.
        for col in [0, 4, 8] {
            let axis = &mut chest[col..col + 3];
            let length = axis.iter().map(|x| x * x).sum::<f32>().sqrt();
            if !length.is_finite() || length < 0.001 {
                return None;
            }
            for x in axis {
                *x /= length;
            }
        }
        return Some(chest);
    }
    None
}

// Armor PMOs use different local palette numbers for the same joints.
// Resolve the draw by its exact vertex address in the armor VRAM upload,
// material vertex format, scale and the local actor's world translation.
pub(crate) fn hunter_palette(
    mem: &crate::memory::PspMemory,
    v: VisualSnapshot,
    world: &[f32; 16],
    addr: u32,
    format: u32,
    count: usize,
    stride: u32,
    original: &[[f32; 16]; 8],
) -> Option<[[f32; 16]; 8]> {
    if count == 0
        || count > 8
        || !world[12..15]
            .iter()
            .zip(v.hunter_pos)
            .all(|(a, b)| (a - b).abs() < 0.5)
    {
        return None;
    }
    let actor = crate::weapon::hunter(mem)?;
    let scale = original[0][..3].iter().map(|v| v * v).sum::<f32>().sqrt();
    const BODY: &[usize] = &[0, 0, 1, 2, 5, 6, 7, 8, 9, 10, 11, 12, 3, 4, 0];
    const ARMS: &[usize] = &[2, 5, 6, 7, 8, 9, 10, 11, 12];
    const LEGS: &[usize] = &[0, 14, 15, 16, 17, 18, 19];
    const HEAD: &[usize] = &[2, 3, 4];
    for (slot, map) in [
        (0, BODY),
        (1, ARMS),
        (2, &[0, 0, 14, 15, 17, 18][..]),
        (3, LEGS),
        (4, HEAD),
        (5, HEAD),
        (6, &[4usize][..]),
    ] {
        let Some((palette, slots)) = equipment_group(mem, actor, slot, addr, format, stride) else {
            continue;
        };
        if slots != count {
            continue;
        }
        let p = mem.read_u32(actor + 0xe04 + slot * 48);
        let unit = f32::from_bits(mem.read_u32(p + 12));
        if !unit.is_finite() || (unit - scale).abs() >= 0.02 {
            continue;
        }
        let pose = HunterPose::sample(v)?;
        let mut output = *original;
        for (k, m) in output.iter_mut().take(count).enumerate() {
            let entry = palette + 2 * k as u32;
            if mem.read_u8(entry) as usize != k {
                return None;
            }
            let index = *map.get(mem.read_u8(entry + 1) as usize)?;
            if v.walking && v.current_move == Move::Idle && index >= 14 {
                continue;
            }
            let joint = pose.joints[index];
            for j in 0..12 {
                let x = j / 3 * 4 + j % 3;
                let target = joint[j] * if j < 9 { unit } else { 1. };
                m[x] += (target - m[x]) * pose.blend;
            }
        }
        return Some(output);
    }
    None
}

struct Assembly {
    blade: Pose,
    shield: Pose,
    axe: Pose,
    socket: Pose,
    lock: f32,
    opening: f32,
    slide: f32,
}

fn assembly(v: VisualSnapshot) -> Assembly {
    let t = v.move_progress;
    let idle = VisualSnapshot {
        current_move: Move::Idle,
        ..v
    };
    let (rest, brace) = sword_poses(idle);
    let (mut blade, mut shield) = sword_poses(v);
    let mut axe = axe_pose(v);
    let mut lock = if v.mode == Mode::Axe { 1. } else { 0. };
    // In sustained axe mode both components stay on the axe sockets.
    let mut travel = lock;
    match v.current_move {
        Move::MorphToAxe | Move::DrawAxe => {
            travel = ease(t / 0.39);
            lock = ease((t - 0.18) / 0.21);
            if v.current_move == Move::DrawAxe {
                (blade, shield) = sword_poses(VisualSnapshot { drawn: false, ..v });
            }
        }
        Move::MorphToSword | Move::ElementalRoundslash => {
            travel = 1. - ease(t / 0.42);
            lock = 1. - ease((t - 0.06) / 0.22);
        }
        Move::AmpedElementDischarge | Move::SuperAmpedElementDischarge => {
            travel = 1. - ease((t - 0.56) / 0.19);
            lock = 1. - ease((t - 0.56) / 0.15);
        }
        Move::DrawSword => {
            let (s, h) = sword_poses(VisualSnapshot { drawn: false, ..v });
            blade = s.blend(blade, t / 0.28);
            shield = h.blend(shield, t / 0.32);
        }
        _ => {}
    }
    if v.drawn && v.current_move != Move::Guard {
        if !matches!(v.current_move, Move::DrawSword | Move::DrawAxe) {
            blade = rest.blend(blade, t / 0.16);
            shield = brace.blend(shield, t / 0.16);
            axe = axe_pose(idle).blend(axe, t / 0.16);
        }
        let recover = (t - 0.66) / 0.34;
        blade = blade.blend(rest, recover);
        shield = shield.blend(brace, recover);
        axe = axe.blend(axe_pose(idle), recover);
    }
    if let Some(body) = HunterPose::sample(v) {
        let rear = body.grip(1.);
        let front = body.grip(-1.);
        let anchor = |old| add3(old, mul3(sub3(rear, old), body.blend));
        blade.offset = anchor(blade.offset);
        shield.offset = add3(shield.offset, mul3(sub3(front, shield.offset), body.blend));
        let dir = norm3(sub3(front, rear));
        let shaft = Pose {
            offset: rear,
            rot: [dir[2].atan2(dir[1]), 0., -dir[0].clamp(-1., 1.).asin()],
        };
        axe = shaft;
    }
    let [axial, depth, opening, slide] = IMPORTED
        .as_ref()
        .map(|model| model.mechanism(v, lock))
        .unwrap_or([86. / MODEL_SCALE, 0., 0., 0.]);
    let socket = Pose {
        offset: axe.point([0., axial * MODEL_SCALE, depth * MODEL_SCALE]),
        rot: axe.rot,
    };
    blade = blade.blend(axe, travel);
    if IMPORTED.is_some() && v.current_move == Move::ShieldThrust {
        shield.offset = shield.point([0., axial * MODEL_SCALE, depth * MODEL_SCALE]);
    }
    shield = shield.blend(socket, travel);
    Assembly {
        blade,
        shield,
        axe,
        socket,
        lock,
        opening,
        slide,
    }
}

/// Builds opaque Charge Blade mesh triangles and translucent world-space VFX triangles
/// ready for direct insertion into the PSP GE depth-buffered 3D scene pass.
pub fn build_scene_triangles(
    v: VisualSnapshot,
    cam: &SceneCamera,
    time: f32,
) -> (Vec<WorldTri>, Vec<WorldTri>) {
    let pal = palette(v.phial_type);
    let red_active = v.shield_timer > 0.0;
    let red_tint = if red_active {
        0.55 + 0.25 * (time * 6.0).sin()
    } else {
        0.0
    };
    let e_col = if v.phial_energy >= 25 {
        energy_color(pal.energy, v.phial_energy, time)
    } else if red_active {
        [255, 78, 62]
    } else {
        pal.energy
    };
    // Before the hunter has moved, align weapon facing naturally with the camera forward vector.
    let yaw = v
        .hunter_yaw
        .unwrap_or_else(|| (-cam.view_mtx[2]).atan2(-cam.view_mtx[10]));

    // Construct geometry only once, even on high refresh rate displays.
    use std::sync::LazyLock;
    static SWORD: LazyLock<Mesh> = LazyLock::new(sword_mesh);
    static SHIELD: LazyLock<Mesh> = LazyLock::new(shield_mesh);
    static AXE: LazyLock<Mesh> = LazyLock::new(axe_mesh);
    let t = v.move_progress;
    let Assembly {
        blade,
        shield,
        axe,
        socket,
        lock,
        opening,
        slide,
    } = assembly(v);
    let view = norm3([cam.view_mtx[2], cam.view_mtx[6], cam.view_mtx[10]]);
    let mut opaque = Vec::with_capacity(if let Some(model) = IMPORTED.as_ref() {
        model.parts.iter().map(|mesh| mesh.tris.len()).sum()
    } else if lock > 0. && lock < 1. {
        3800
    } else if lock == 1. {
        1102
    } else {
        2692
    });
    if let Some(model) = IMPORTED.as_ref() {
        let [hilt, slider, center, panels] = &model.parts;
        for (mesh, pose) in [
            (hilt, blade),
            (slider, blade),
            (center, shield),
            (panels, shield),
        ] {
            emit_mesh(
                &mut opaque,
                mesh,
                &pose,
                MODEL_SCALE,
                [opening, lock, slide],
                v.hunter_pos,
                yaw,
                view,
                pal,
                e_col,
                red_tint,
            );
        }
    } else {
        emit_mesh(
            &mut opaque,
            &SWORD,
            &blade,
            1. - lock,
            [0.; 3],
            v.hunter_pos,
            yaw,
            view,
            pal,
            e_col,
            red_tint,
        );
        emit_mesh(
            &mut opaque,
            &SHIELD,
            &shield,
            1. - lock,
            [0.; 3],
            v.hunter_pos,
            yaw,
            view,
            pal,
            e_col,
            red_tint,
        );
        // Extend the shaft from its socket instead of sliding the head off the shield.
        let hub = socket.offset;
        let extending = Pose {
            offset: add3(hub, mul3(sub3(axe.offset, hub), lock)),
            ..axe
        };
        emit_mesh(
            &mut opaque,
            &AXE,
            &extending,
            lock,
            [0.; 3],
            v.hunter_pos,
            yaw,
            view,
            pal,
            e_col,
            red_tint,
        );
    }
    let mut translucent = Vec::new();
    // Sample the actual weapon path to make a short, tapering edge trail.
    let cut = match v.current_move {
        Move::ChargedDoubleSlash | Move::ElementDischarge2 => (0.26..0.76).contains(&t),
        Move::SpinningSlash
        | Move::RisingSlash
        | Move::OverheadSlash
        | Move::AmpedElementDischarge
        | Move::SuperAmpedElementDischarge => (0.22..0.55).contains(&t),
        _ => false,
    };
    if cut && v.drawn {
        let edge = |progress| {
            let sample = VisualSnapshot {
                move_progress: progress,
                ..v
            };
            let pose = assembly(sample);
            // The shield center forms the axe tip. Use its moving socket
            // during a discharge, including the retraction between swings.
            let (pose, tip) = match (v.mode, IMPORTED.is_some()) {
                (Mode::Axe, true) => (pose.shield, 77.31 * MODEL_SCALE),
                (Mode::Sword, true) => (pose.blade, 198. * MODEL_SCALE),
                (Mode::Axe, false) => (pose.axe, 128.),
                (Mode::Sword, false) => (pose.blade, 94.),
            };
            [tip - 14., tip].map(|y| {
                add3(
                    v.hunter_pos,
                    rotate_xyz(pose.point([0., y, 0.]), [0., yaw, 0.]),
                )
            })
        };
        let mut prev = edge(t);
        for i in 1..=5 {
            let next = edge(t - i as f32 * 0.014);
            let col = u32::from_le_bytes([e_col[0], e_col[1], e_col[2], (6 - i) * 18]);
            for verts in [[prev[0], prev[1], next[0]], [next[0], prev[1], next[1]]] {
                translucent.push(WorldTri {
                    v: verts,
                    col,
                    uv: [[0.; 2]; 3],
                });
            }
            prev = next;
        }
    }
    if red_active || v.guard_point || v.burst_pulse > 0.0 {
        let anchor_local = if IMPORTED.is_some() {
            shield.offset
        } else {
            shield.blend(socket, lock).offset
        };
        let center = add3(rotate_xyz(anchor_local, [0.0, yaw, 0.0]), v.hunter_pos);
        // Camera-space right and up axes in world space (rows 0 and 1 of view_mtx).
        let right = norm3([cam.view_mtx[0], cam.view_mtx[4], cam.view_mtx[8]]);
        let up = norm3([cam.view_mtx[1], cam.view_mtx[5], cam.view_mtx[9]]);

        if red_active {
            let pulse = 0.85 + 0.15 * (time * 7.5).sin();
            let col = u32::from_le_bytes([255, 76, 56, 170]);
            emit_billboard_ring(
                &mut translucent,
                center,
                right,
                up,
                32.0 * pulse,
                3.8,
                20,
                col,
            );
        }
        if v.guard_point {
            let col = u32::from_le_bytes([255, 240, 180, 220]);
            emit_billboard_ring(&mut translucent, center, right, up, 42.0, 5.2, 20, col);
        }
        if v.burst_pulse > 0.0 {
            let expand = 1.0 - v.burst_pulse;
            let alpha = (v.burst_pulse * 235.0) as u8;
            let col = u32::from_le_bytes([pal.burst[0], pal.burst[1], pal.burst[2], alpha]);
            let rings = v.burst_count.clamp(1, 5);
            for r in 0..rings {
                let radius = 26.0 + expand * (68.0 + r as f32 * 24.0);
                emit_billboard_ring(
                    &mut translucent,
                    center,
                    right,
                    up,
                    radius,
                    4.6 * v.burst_pulse,
                    20,
                    col,
                );
            }
            let rays = 6 + rings as usize * 2;
            for i in 0..rays {
                let ang = (i as f32 / rays as f32) * TAU + expand * 0.4;
                emit_billboard_ray(
                    &mut translucent,
                    center,
                    right,
                    up,
                    ang,
                    16.0 + expand * 22.0,
                    38.0 + expand * 92.0,
                    2.6 * v.burst_pulse,
                    col,
                );
            }
        }
    }
    (opaque, translucent)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_camera() -> SceneCamera {
        let mut view = [0.0_f32; 16];
        view[0] = 1.0;
        view[5] = 1.0;
        view[10] = 1.0;
        view[12] = 0.0;
        view[13] = -110.0;
        view[14] = -320.0;
        view[15] = 1.0;
        let mut proj = [0.0_f32; 16];
        proj[0] = 1.4;
        proj[5] = 2.4;
        proj[10] = -1.0;
        proj[11] = -1.0;
        proj[15] = 0.0;
        SceneCamera {
            view_mtx: view,
            proj_mtx: proj,
            vp_xscale: 240.0,
            vp_yscale: -136.0,
            vp_xoffset: 240.0,
            vp_yoffset: 136.0,
        }
    }

    #[test]
    fn procedural_meshes_have_clean_non_degenerate_geometry_and_obj_export() {
        for (name, mesh) in [
            ("sword", sword_mesh()),
            ("shield", shield_mesh()),
            ("axe", axe_mesh()),
        ] {
            assert!(
                mesh.tris.len() >= 20,
                "{name} too simple: {}",
                mesh.tris.len()
            );
            for tri in &mesh.tris {
                let c = cross3(sub3(tri.v[1], tri.v[0]), sub3(tri.v[2], tri.v[0]));
                let area = dot3(c, c).sqrt();
                assert!(area > 1e-3, "{name} has degenerate triangle");
                for v in tri.v {
                    assert!(
                        v.iter().all(|x| x.is_finite()),
                        "{name} has non-finite vertex"
                    );
                }
            }
        }
        let obj_impact = export_obj(PhialType::Impact, Mode::Sword);
        let obj_axe = export_obj(PhialType::Element, Mode::Axe);
        assert!(obj_impact.contains("o proto_impact_cb_sword_shield"));
        assert!(obj_axe.contains("o proto_element_cb_axe"));
        assert!(obj_impact.contains("\nf 1 2 3\n"));
        assert_ne!(
            palette(PhialType::Impact).energy,
            palette(PhialType::Element).energy
        );
    }

    #[cfg(local_charge_blade)]
    #[test]
    fn local_blade_keeps_its_texture_and_geometry_through_morph() {
        let model = IMPORTED.as_ref().unwrap();
        assert_eq!(model.texture.len(), 128 * 256 * 4);
        assert_eq!(model.motion.each_ref().map(Vec::len), [39, 25, 41, 45]);
        assert_eq!(model.sample(3, 0.5), [0., 0., 12., -20.]);
        assert!((model.sample(0, 1.)[0] - 180.).abs() < 0.01);
        assert!(model.sample(2, 0.5)[2].abs() < 0.01);
        assert!(Imported::parse(&LOCAL[..LOCAL.len() - 1]).is_none());
        let cam = test_camera();
        let mut first = None;
        let mut locked = Vec::new();
        for step in 0..=21 {
            let idle = step == 21;
            let (tris, _) = build_scene_triangles(
                VisualSnapshot {
                    phial_type: PhialType::Impact,
                    mode: if idle { Mode::Axe } else { Mode::Sword },
                    current_move: if idle { Move::Idle } else { Move::MorphToAxe },
                    move_progress: if idle { 0. } else { step as f32 / 20. },
                    drawn: true,
                    phial_energy: 0,
                    phials: 0,
                    shield_timer: 0.,
                    guard_point: false,
                    burst_pulse: 0.,
                    burst_count: 0,
                    hunter_pos: [0.; 3],
                    walking: false,
                    stance_phase: 0.,
                    hunter_yaw: Some(0.),
                },
                &cam,
                0.,
            );
            assert_eq!(tris.len(), 906);
            if step == 20 {
                locked.extend(tris.iter().map(|tri| tri.v));
            } else if idle {
                for (tri, last) in tris.iter().zip(&locked) {
                    for (point, previous) in tri.v.iter().zip(last) {
                        assert!(dot3(sub3(*point, *previous), sub3(*point, *previous)) < 0.001);
                    }
                }
            }
            let uvs: Vec<_> = tris.iter().map(|tri| tri.uv).collect();
            assert_eq!(first.get_or_insert_with(|| uvs.clone()), &uvs);
            assert!(tris
                .iter()
                .all(|tri| tri.v.iter().flatten().all(|x| x.is_finite())));
        }
    }

    #[test]
    fn spine_and_weapon_use_distinct_equipment_uploads() {
        let mut mem = crate::memory::PspMemory::new();
        let actor = 0x09eb22c0;
        let p = 0x09ea12e0;
        for (addr, value) in [
            (actor + 0xe04, p),
            (actor + 0xe08, 0x040cc000),
            (actor + 0xf54, p),
            (actor + 0xf58, 0x040e3400),
            (p, 0x006f6d70),
            (p + 36, 0x70),
            (p + 44, 0x80),
            (p + 52, 0x100),
            (p + 0x70, 0x200),
            (p + 0x78, 0x40),
            (p + 0x7c, 0x120),
            (p + 0x80, 0x03010500),
            (p + 0x110, 0x12004b22),
        ] {
            mem.write_u32(addr, value);
        }
        let mut bones = [[0.; 16]; 8];
        bones[1] = [
            0., 0., -72., 0., 0., 72., 0., 0., 72., 0., 0., 0., 4., 103., -2., 1.,
        ];
        let chest = chest_matrix(&mem, actor, 0x040cc040, 0x4b22, &bones).unwrap();
        assert_eq!(
            chest,
            [0., 0., -1., 0., 0., 1., 0., 0., 1., 0., 0., 0., 4., 103., -2., 1.]
        );
        assert!(equipment_group(&mem, actor, 7, 0x040cc040, 0x4b22, 16).is_none());
        assert!(equipment_group(&mem, actor, 7, 0x040e3440, 0x4b22, 16).is_some());
        assert!(chest_matrix(&mem, actor, 0x040e3440, 0x4b22, &bones).is_none());
    }

    #[cfg(local_charge_blade)]
    #[test]
    fn retarget_only_the_local_equipped_mesh() {
        let mut mem = crate::memory::PspMemory::new();
        let actor = 0x09eb22c0;
        let p = 0x09ea12e0;
        let base = 0x040cc000;
        for (addr, value) in [
            (0x09fbe794, 0x09000000),
            (0x09000008, actor),
            (actor, 0x0896fbc8),
            (0x0896fc70, 0x088a58dc),
            (0x088b6b68, 0x8c420008),
            (0x088e49c8, 0x30420008),
            (actor + 0xe04, p),
            (actor + 0xe08, base),
            (p, 0x006f6d70),
            (p + 12, 72f32.to_bits()),
            (p + 36, 0x70),
            (p + 44, 0x80),
            (p + 52, 0x100),
            (p + 0x70, 0x100),
            (p + 0x78, 0x40),
            (p + 0x80, 0x500),
        ] {
            mem.write_u32(addr, value);
        }
        let mut orig = [[0.; 16]; 8];
        orig[0][0] = 72.;
        let v = VisualSnapshot {
            phial_type: PhialType::Impact,
            mode: Mode::Axe,
            current_move: Move::MorphToAxe,
            move_progress: 0.5,
            drawn: true,
            phial_energy: 0,
            phials: 0,
            shield_timer: 0.,
            guard_point: false,
            burst_pulse: 0.,
            burst_count: 0,
            hunter_pos: [0.; 3],
            walking: false,
            stance_phase: 0.,
            hunter_yaw: Some(0.),
        };
        let thrust = VisualSnapshot {
            current_move: Move::ShieldThrust,
            mode: Mode::Sword,
            move_progress: 1. / 3.,
            ..v
        };
        let grip = HunterPose::sample(thrust).unwrap().grip(-1.);
        assert!(grip[2] > 70. && (70.0..110.).contains(&grip[1]));
        for (index, cmd) in [(0, 12), (0x200, 16)] {
            mem.write_u32(p + 0x7c, index);
            mem.write_u32(p + 0x100 + cmd, 0x12000b22);
            let apply = |v, addr| hunter_palette(&mem, v, &[0.; 16], addr, 0xb22, 1, 16, &orig);
            assert!(apply(v, base + 0x140).is_none());
            assert!(apply(
                VisualSnapshot {
                    hunter_pos: [10.; 3],
                    ..v
                },
                base + 0x40
            )
            .is_none());
            assert!(apply(
                VisualSnapshot {
                    current_move: Move::Evade,
                    ..v
                },
                base + 0x40
            )
            .is_none());
            for current_move in [
                Move::Idle,
                Move::Guard,
                Move::ChargePhials,
                Move::DrawSword,
                Move::DrawAxe,
                Move::AmpedElementDischarge,
                Move::SuperAmpedElementDischarge,
                Move::SpinningSlash,
                Move::AdvancingSlash,
                Move::ChargedDoubleSlash,
                Move::ElementDischarge1,
                Move::ElementalRoundslash,
                Move::MorphToAxe,
                Move::MorphToSword,
                Move::ShieldThrust,
                Move::ElementDischarge2,
                Move::WeakSlash,
                Move::ReturnStroke,
                Move::RisingSlash,
                Move::OverheadSlash,
            ] {
                let state = VisualSnapshot { current_move, ..v };
                let palette = apply(state, base + 0x40).unwrap();
                assert_ne!(palette[0], orig[0]);
                assert_eq!(&palette[1..], &orig[1..]);
                let pose = HunterPose::sample(state).unwrap();
                let expected = pose.joints[6];
                assert!((palette[0][12] - expected[9]).abs() < 0.001);
            }
        }
    }

    #[test]
    fn builds_opaque_and_translucent_world_triangles() {
        let cam = test_camera();
        let (op_sheathed, tr_sheathed) = build_scene_triangles(
            VisualSnapshot {
                phial_type: PhialType::Impact,
                mode: Mode::Sword,
                current_move: Move::Idle,
                move_progress: 0.0,
                drawn: false,
                phial_energy: 0,
                phials: 0,
                shield_timer: 0.0,
                guard_point: false,
                burst_pulse: 0.0,
                burst_count: 0,
                hunter_pos: [0.0, 0.0, 0.0],
                walking: false,
                stance_phase: 0.,
                hunter_yaw: None,
            },
            &cam,
            1.0,
        );
        assert!(!op_sheathed.is_empty());
        assert!(tr_sheathed.is_empty());

        let (op_saed, tr_saed) = build_scene_triangles(
            VisualSnapshot {
                phial_type: PhialType::Element,
                mode: Mode::Axe,
                current_move: Move::SuperAmpedElementDischarge,
                move_progress: 0.5,
                drawn: true,
                phial_energy: 60,
                phials: 5,
                shield_timer: 90.0,
                guard_point: true,
                burst_pulse: 0.85,
                burst_count: 5,
                hunter_pos: [0.0, 0.0, 0.0],
                walking: false,
                stance_phase: 0.,
                hunter_yaw: Some(0.35),
            },
            &cam,
            1.2,
        );
        assert!(!op_saed.is_empty());
        assert!(!tr_saed.is_empty());
    }
}
