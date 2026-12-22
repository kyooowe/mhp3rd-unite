use super::*;
use rustc_hash::FxHashMap;
use std::sync::atomic::AtomicU64;

const WORDS_PER_VERTEX: usize = 9;
const WORDS_PER_TRIANGLE: usize = 3 * WORDS_PER_VERTEX;
const MAX_FRAME_WORDS: usize = 4_000_000;
const MAX_MULTI_INSTANCES: usize = 32;

struct ReplayDraw {
    pipeline: PipelineKey,
    texture: Arc<gpu::BindGroup>,
    scissor: [u32; 4],
    end: u32,
}

struct ReplayPass {
    color_clear: Option<gpu::Color>,
    depth_clear: Option<f32>,
    vertices_end: u32,
    draws: Vec<ReplayDraw>,
}

/// One displayed guest frame with its GPU resources retained for presentation.
pub struct GeometryFrame {
    size: gpu::Extent3d,
    depth_key: ZKey,
    passes: Vec<ReplayPass>,
    vertices: Vec<u32>,
    keys: Vec<Option<MotionKey>>,
    resident: Option<Arc<gpu::Buffer>>,
    destinations: Vec<MotionVertex>,
    pair_id: u64,
    known_depth: bool,
}

// A presenter matches one pair at a time. Only indices and projected numbers
// survive between calls, never references to frames or GPU resources.
#[derive(Default)]
struct MatchScratch {
    matched_world: Vec<bool>,
    seams: FxHashMap<[u32; 4], usize>,
    indices: FxHashMap<MotionKey, usize>,
    previous: Vec<usize>,
    old_links: Vec<usize>,
    new_links: Vec<usize>,
    instances: Vec<usize>,
    targets: Vec<Option<ProjectedTriangle>>,
    pairs: Vec<(f32, usize, usize)>,
}

const END: usize = usize::MAX;

fn instances(head: usize, links: &[usize]) -> impl Iterator<Item = usize> + '_ {
    std::iter::successors(Some(head), |&i| (links[i] != END).then_some(links[i]))
        .take(MAX_MULTI_INSTANCES + 1)
}

impl GeometryFrame {
    pub(super) fn new(size: gpu::Extent3d, depth_key: ZKey) -> Self {
        Self {
            size,
            depth_key,
            passes: Vec::new(),
            vertices: Vec::new(),
            keys: Vec::new(),
            resident: None,
            destinations: Vec::new(),
            pair_id: 0,
            known_depth: false,
        }
    }

    pub(super) fn record(
        &mut self,
        depth_key: ZKey,
        color_load: gpu::LoadOp<gpu::Color>,
        depth_load: gpu::LoadOp<f32>,
        source: &VulkanRaster,
        triangles: &[QueuedTriangle],
        resident: Option<Arc<gpu::Buffer>>,
    ) -> bool {
        if self.depth_key != depth_key
            || self.vertices.len() + source.vertices.len() > MAX_FRAME_WORDS
        {
            return false;
        }
        self.known_depth |= matches!(depth_load, gpu::LoadOp::Clear(_));
        if !self.known_depth
            && source
                .draws
                .iter()
                .any(|(draw, _)| draw.pipeline.depth_func != 1)
        {
            return false;
        }
        let start_vertex = (self.vertices.len() / WORDS_PER_VERTEX) as u32;
        // Multiple guest batches have separate GPU buffers. Replay those
        // frames from the combined CPU copy used for geometry matching.
        self.resident = if start_vertex == 0 { resident } else { None };
        self.vertices.extend_from_slice(&source.vertices);
        self.keys.extend(triangles.iter().map(|tri| tri.motion_key));
        let color_clear = match color_load {
            gpu::LoadOp::Clear(value) => Some(value),
            gpu::LoadOp::Load => None,
        };
        let depth_clear = match depth_load {
            gpu::LoadOp::Clear(value) => Some(value),
            gpu::LoadOp::Load => None,
        };
        // Replay uses the same color and depth attachments throughout the frame.
        // A guest flush that loads both attachments can continue the previous pass.
        if self.passes.is_empty() || color_clear.is_some() || depth_clear.is_some() {
            self.passes.push(ReplayPass {
                color_clear,
                depth_clear,
                vertices_end: start_vertex,
                draws: Vec::new(),
            });
        }
        let pass = self.passes.last_mut().unwrap();
        pass.vertices_end = (self.vertices.len() / WORDS_PER_VERTEX) as u32;
        pass.draws.extend(source.draws.iter().map(|(draw, end)| ReplayDraw {
            pipeline: draw.pipeline,
            texture: source.images[&draw.texture].bindings[draw.sampler]
                .as_ref()
                .expect("recorded draw sampler binding was prepared")
                .clone(),
            scissor: draw.scissor,
            end: start_vertex + end,
        }));
        true
    }

    fn has_world(&self) -> bool {
        self.keys
            .iter()
            .flatten()
            .any(|key| matches!(key, MotionKey::World(_)))
    }

    pub(super) fn is_loading_frame(&self) -> bool {
        let mut upper = 0;
        let mut lower = 0;
        for key in self.keys.iter().flatten() {
            match key {
                MotionKey::World(_) => return false,
                MotionKey::Screen(_) => {}
                MotionKey::LoadingGlyph {
                    title_row: true, ..
                } => upper += 1,
                MotionKey::LoadingGlyph {
                    title_row: false, ..
                } => lower += 1,
            }
        }
        // Both rows of the loading message must be present.
        upper >= 4 && lower >= 12
    }

    pub(super) fn supports_interpolation(&self) -> bool {
        self.keys
            .iter()
            .flatten()
            .any(|key| matches!(key, MotionKey::World(_) | MotionKey::Screen(_)))
            || self.is_loading_frame()
    }

    pub fn size(&self) -> [usize; 2] {
        [self.size.width as usize, self.size.height as usize]
    }

    /// Match triangles by their guest geometry provenance. Unmatched draws are
    /// replayed as recorded, including sprites and the game's HUD.
    pub fn match_next(&mut self, next: &Self) -> bool {
        self.match_with(next, &mut MatchScratch::default())
    }

    fn match_with(&mut self, next: &Self, scratch: &mut MatchScratch) -> bool {
        static NEXT_PAIR: AtomicU64 = AtomicU64::new(1);
        self.destinations.clear();
        if self.size != next.size || self.passes.is_empty() || next.passes.is_empty() {
            return false;
        }
        let world = self.has_world();
        let loading = self.is_loading_frame();
        if world != next.has_world() || loading != next.is_loading_frame() {
            return false;
        }
        // Advance the 2D artwork independently in menus, and hold UI quads in 3D scenes.
        let relevant = |key| match key {
            MotionKey::World(_) => world,
            MotionKey::LoadingGlyph { .. } => loading,
            MotionKey::Screen(_) => !world && !loading,
        };
        // Build chains backwards so equal-distance ties still follow draw order.
        // The first new index owns both chains. The common one-to-one case
        // needs no separate group or per-key heap allocation.
        let MatchScratch {
            matched_world,
            seams,
            indices,
            previous,
            old_links,
            new_links,
            instances: prev,
            targets,
            pairs,
        } = scratch;
        indices.clear();
        indices.reserve(next.keys.len());
        previous.clear();
        previous.resize(next.keys.len(), END);
        new_links.resize(next.keys.len(), END);
        old_links.resize(self.keys.len(), END);
        for (index, key) in next.keys.iter().enumerate().rev() {
            if let Some(key) = key.filter(|key| relevant(*key)) {
                new_links[index] = indices.insert(key, index).unwrap_or(END);
            }
        }
        let mut candidates = 0usize;
        let mut shared = 0usize;
        for (index, key) in self.keys.iter().enumerate().rev() {
            let Some(key) = key.filter(|key| relevant(*key)) else {
                continue;
            };
            candidates += 1;
            if let Some(&first) = indices.get(&key) {
                shared += 1;
                old_links[index] = std::mem::replace(&mut previous[first], index);
            }
        }
        // Even a perfect match cannot pass the coverage check on a scene cut.
        if shared == 0 || shared * 2 < candidates {
            return false;
        }

        // The motion buffer is dense. Start with unmoved vertices for the HUD
        // and unmatched geometry, then replace only accepted triangles.
        self.destinations
            .extend(self.vertices.chunks_exact(WORDS_PER_VERTEX).map(projected));
        if world {
            matched_world.clear();
            matched_world.resize(self.keys.len(), false);
        }
        let mut matched = 0usize;
        let mut moving = false;
        for (new, &old) in previous.iter().enumerate() {
            if old == END {
                continue;
            }
            if old_links[old] == END && new_links[new] == END {
                let Some(target) = project_triangle(&next.vertices, new) else {
                    continue;
                };
                let start = &mut self.destinations[old * 3..old * 3 + 3];
                if motion_score(start, &target, 0.45, 0.15).is_some() {
                    matched += 1;
                    if world {
                        matched_world[old] = true;
                    }
                    moving |= apply_motion(start, target);
                }
                continue;
            }

            prev.clear();
            prev.extend(instances(old, old_links));
            if prev.len() > MAX_MULTI_INSTANCES {
                continue;
            }
            targets.clear();
            targets.extend(instances(new, new_links).map(|i| project_triangle(&next.vertices, i)));
            if targets.len() > MAX_MULTI_INSTANCES {
                continue;
            }
            pairs.clear();
            for (pi, &old) in prev.iter().enumerate() {
                let start = &self.destinations[old * 3..old * 3 + 3];
                for (ni, target) in targets.iter().enumerate() {
                    let Some(target) = target else { continue };
                    if let Some(score) = motion_score(start, target, 0.25, 0.08) {
                        pairs.push((score, pi, ni));
                    }
                }
            }
            // Explicit tie breaks avoid the temporary buffer of a stable sort.
            pairs.sort_unstable_by(|a, b| {
                a.0.total_cmp(&b.0)
                    .then_with(|| a.1.cmp(&b.1))
                    .then_with(|| a.2.cmp(&b.2))
            });
            let mut used_prev = [false; MAX_MULTI_INSTANCES];
            let mut used_next = [false; MAX_MULTI_INSTANCES];
            for &(_, pi, ni) in pairs.iter() {
                if !used_prev[pi] && !used_next[ni] {
                    let old = prev[pi];
                    used_prev[pi] = true;
                    used_next[ni] = true;
                    matched += 1;
                    if world {
                        matched_world[old] = true;
                    }
                    let start = &mut self.destinations[old * 3..old * 3 + 3];
                    moving |= apply_motion(start, targets[ni].expect("scored triangle"));
                }
            }
        }
        if !moving || matched * 2 < candidates {
            self.destinations.clear();
            return false;
        }
        if world {
            self.join_world_seams(matched_world, seams);
        }
        self.pair_id = NEXT_PAIR.fetch_add(1, Ordering::Relaxed);
        true
    }

    // Culling can drop one side of an edge. Repeated geometry can also
    // match neighboring triangles to different instances during a fast pan.
    // Assign one destination per exact clip-space position, including depth
    // and W. Only positions are shared, never UVs, colors or HUD vertices.
    fn join_world_seams(&mut self, matched: &[bool], seams: &mut FxHashMap<[u32; 4], usize>) {
        let position = |i: usize| {
            let base = i * WORDS_PER_VERTEX;
            std::array::from_fn(|j| self.vertices[base + j])
        };
        seams.clear();
        for (tri, &accepted) in matched.iter().enumerate() {
            if !accepted {
                continue;
            }
            for i in tri * 3..tri * 3 + 3 {
                let first = *seams.entry(position(i)).or_insert(i);
                self.destinations[i].position = self.destinations[first].position;
            }
        }
        // An unmatched corner can inherit motion but must never anchor it.
        for (tri, key) in self.keys.iter().enumerate() {
            if matched[tri] || !matches!(key, Some(MotionKey::World(_))) {
                continue;
            }
            for i in tri * 3..tri * 3 + 3 {
                if let Some(&first) = seams.get(&position(i)) {
                    self.destinations[i].position = self.destinations[first].position;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_interpolation_requires_both_rows_and_no_world_draws() {
        let mut frame = GeometryFrame::new(extent(480, 272), (0, 512));
        let glyph = |key, title_row| Some(MotionKey::LoadingGlyph { key, title_row });
        frame.keys.extend((0..16).map(|key| glyph(key, false)));
        assert!(!frame.supports_interpolation());
        frame.keys.extend((0..6).map(|key| glyph(key, true)));
        assert!(frame.is_loading_frame());
        frame.keys.push(Some(MotionKey::World(0)));
        assert!(!frame.is_loading_frame());
        assert!(frame.supports_interpolation());
    }

    #[test]
    fn duplicate_world_keys_match_nearest_instances() {
        let push_tri = |frame: &mut GeometryFrame, key: u64, x: f32, y: f32| {
            frame.keys.push(Some(MotionKey::World(key)));
            for (dx, dy) in [(0.0f32, 0.0f32), (0.05, 0.0), (0.0, 0.05)] {
                frame.vertices.extend([
                    (x + dx).to_bits(),
                    (y + dy).to_bits(),
                    0.5f32.to_bits(),
                    1.0f32.to_bits(),
                    0.0f32.to_bits(),
                    0.0f32.to_bits(),
                    0xffff_ffff,
                    0,
                    0,
                ]);
            }
        };
        let mut prev = GeometryFrame::new(extent(480, 272), (0, 512));
        prev.passes.push(ReplayPass {
            color_clear: None,
            depth_clear: None,
            vertices_end: 6,
            draws: Vec::new(),
        });
        push_tri(&mut prev, 7, -0.5, 0.0);
        push_tri(&mut prev, 7, 0.4, 0.0);

        // Next frame moves both instances slightly and flips their draw order.
        let mut next = GeometryFrame::new(extent(480, 272), (0, 512));
        next.passes.push(ReplayPass {
            color_clear: None,
            depth_clear: None,
            vertices_end: 6,
            draws: Vec::new(),
        });
        push_tri(&mut next, 7, 0.42, 0.0);
        push_tri(&mut next, 7, -0.48, 0.0);

        let mut scratch = MatchScratch::default();
        assert!(prev.match_with(&next, &mut scratch));
        assert_eq!(prev.destinations.len(), 6);
        let first = prev.destinations[0].position[0];
        let second = prev.destinations[3].position[0];
        assert!((first - (-0.48)).abs() < 1e-6);
        assert!((second - 0.42).abs() < 1e-6);

        // When one instance disappears, keep its original position. The
        // remaining instance must still choose the nearest previous triangle.
        next.keys.pop();
        next.vertices.truncate(WORDS_PER_TRIANGLE);
        next.passes[0].vertices_end = 3;
        assert!(prev.match_with(&next, &mut scratch));
        assert_eq!(prev.destinations[0].position[0], -0.5);
        assert_eq!(prev.destinations[3].position[0], 0.42);

        // The reverse direction has one old instance and two new ones.
        assert!(next.match_with(&prev, &mut scratch));
        assert_eq!(next.destinations[0].position[0], 0.4);

        // Reusing the same slots for a single instance must restore the
        // wider single-instance threshold and forget both duplicate chains.
        prev.keys.truncate(1);
        prev.vertices.truncate(WORDS_PER_TRIANGLE);
        prev.passes[0].vertices_end = 3;
        for vertex in prev.vertices.chunks_exact_mut(WORDS_PER_VERTEX) {
            vertex[0] = 0.1f32.to_bits();
        }
        assert!(prev.match_with(&next, &mut scratch));
        assert_eq!(prev.destinations[0].position[0], 0.42);
    }

    #[test]
    fn motion_buffer_preserves_unmatched_vertices_and_resets_after_rejection() {
        let make_frame = |x: f32| {
            let mut frame = GeometryFrame::new(extent(480, 272), (0, 512));
            frame.passes.push(ReplayPass {
                color_clear: None,
                depth_clear: None,
                vertices_end: 6,
                draws: Vec::new(),
            });
            frame.keys.extend([None, Some(MotionKey::World(1))]);
            for pos in [x + 0.5, x] {
                for _ in 0..3 {
                    frame.vertices.extend([
                        pos.to_bits(),
                        0,
                        0,
                        1.0f32.to_bits(),
                        0,
                        0,
                        0xffffffff,
                        0,
                        0,
                    ]);
                }
            }
            frame
        };
        let mut frame = make_frame(0.0);
        assert!(frame.match_next(&make_frame(0.1)));
        assert_eq!(frame.destinations.len(), 6);
        assert_eq!(frame.destinations[0].position[0], 0.5);
        assert_eq!(frame.destinations[3].position[0], 0.1);
        assert!(!frame.match_next(&make_frame(0.9)));
        assert!(frame.destinations.is_empty());

        let mut cut = make_frame(0.1);
        cut.keys[1] = Some(MotionKey::World(2));
        assert!(!frame.match_next(&cut));
        assert!(frame.destinations.is_empty());
    }

    #[test]
    fn world_seams_share_motion_without_moving_hud_or_other_depths() {
        let make_frame = |shift: f32| {
            let mut frame = GeometryFrame::new(extent(480, 272), (0, 512));
            frame.passes.push(ReplayPass {
                color_clear: None,
                depth_clear: None,
                vertices_end: 9,
                draws: Vec::new(),
            });
            frame.keys.extend([
                Some(MotionKey::World(1)),
                Some(MotionKey::World(if shift == 0.0 { 2 } else { 3 })),
                Some(MotionKey::Screen(1)),
            ]);
            for tri in 0..3 {
                for (v, (x, y)) in [(0.0f32, 0.0f32), (0.1, 0.0), (0.0, 0.1)]
                    .into_iter()
                    .enumerate()
                {
                    let offset = if tri == 0 { shift } else { 0.0 };
                    let depth = if tri == 1 && v == 2 { 0.7f32 } else { 0.5 };
                    frame.vertices.extend([
                        (x + offset).to_bits(),
                        (y - offset).to_bits(),
                        depth.to_bits(),
                        1.0f32.to_bits(),
                        (tri as f32).to_bits(),
                        0,
                        0xffff_ffff - tri,
                        0,
                        0,
                    ]);
                }
            }
            frame
        };
        let mut frame = make_frame(0.0);
        assert!(frame.match_next(&make_frame(0.2)));
        let dst = &frame.destinations;
        for i in 0..2 {
            assert_eq!(dst[i + 3].position, dst[i].position);
            assert_eq!(dst[i + 3].uv, [1.0, 0.0]);
            assert_eq!(dst[i + 3].color, 0xffff_fffe);
        }
        assert_eq!(dst[5].position, [0.0, 0.1, 0.7, 1.0]);
        assert_eq!(dst[6].position, [0.0, 0.0, 0.5, 1.0]);

        // Both triangles match, but only the first has moved in the new pose.
        let mut next = make_frame(0.2);
        next.keys[1] = frame.keys[1];
        assert!(frame.match_next(&next));
        let dst = &frame.destinations;
        assert_eq!(dst[0].position, [0.2, -0.2, 0.5, 1.0]);
        assert_eq!(dst[3].position, dst[0].position);
        assert_eq!(dst[4].position, dst[1].position);
    }

    #[test]
    fn repeated_targets_keep_per_instance_uvs_and_reject_invalid_vertices() {
        let mut words = [0; WORDS_PER_TRIANGLE];
        for vertex in words.chunks_exact_mut(WORDS_PER_VERTEX) {
            vertex[3] = 1.0f32.to_bits();
            vertex[4] = 0.5f32.to_bits();
        }
        let target = project_triangle(&words, 0).unwrap();
        let mut first = target;
        first[0].uv[0] = 0.1;
        assert!(!apply_motion(&mut first, target));
        assert_eq!(first[0].uv[0], 0.1);
        let mut second = target;
        second[0].uv[0] = 0.45;
        assert!(apply_motion(&mut second, target));
        assert_eq!(second[0].uv[0], 0.5);

        words[2 * WORDS_PER_VERTEX + 3] = 0;
        assert!(project_triangle(&words, 0).is_none());
    }
}

// Match the guest vertex color format exactly. All 32 bits are color data,
// including bit patterns that would be NaNs if treated as a float.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct MotionVertex {
    position: [f32; 4],
    uv: [f32; 2],
    color: u32,
}

type ProjectedTriangle = [MotionVertex; 3];

fn project_triangle(vertices: &[u32], index: usize) -> Option<ProjectedTriangle> {
    let offset = index * WORDS_PER_TRIANGLE;
    let points: ProjectedTriangle = std::array::from_fn(|i| {
        let start = offset + i * WORDS_PER_VERTEX;
        projected(&vertices[start..start + 7])
    });
    points
        .iter()
        .all(|v| v.position.iter().chain(&v.uv).all(|x| x.is_finite()))
        .then_some(points)
}

fn motion_score(
    start: &[MotionVertex],
    target: &ProjectedTriangle,
    max_xy: f32,
    max_z: f32,
) -> Option<f32> {
    let mut score = 0.0;
    for (a, b) in start.iter().zip(target) {
        let dx = (b.position[0] - a.position[0]).abs();
        let dy = (b.position[1] - a.position[1]).abs();
        let dz = (b.position[2] - a.position[2]).abs();
        if dx > max_xy || dy > max_xy || dz > max_z {
            return None;
        }
        score += dx + dy + dz * 4.0;
    }
    Some(score)
}

fn apply_motion(start: &mut [MotionVertex], target: ProjectedTriangle) -> bool {
    let mut moves = false;
    for (a, mut b) in start.iter_mut().zip(target) {
        // A jump within an atlas should change on a guest frame boundary.
        if (b.uv[0] - a.uv[0]).abs() >= 0.10 || (b.uv[1] - a.uv[1]).abs() >= 0.10 {
            b.uv = a.uv;
        }
        moves |= b != *a;
        *a = b;
    }
    moves
}

fn projected(words: &[u32]) -> MotionVertex {
    let w = f32::from_bits(words[3]);
    MotionVertex {
        position: [
            f32::from_bits(words[0]) / w,
            f32::from_bits(words[1]) / w,
            f32::from_bits(words[2]) / w,
            w.recip(),
        ],
        uv: [f32::from_bits(words[4]), f32::from_bits(words[5])],
        color: words[6],
    }
}

struct PresentationTarget {
    coverage: gpu::TextureView,
    size: gpu::Extent3d,
    texture: gpu::Texture,
    color: gpu::TextureView,
    depth: gpu::TextureView,
}

/// Draws an intermediate pose on a separate framebuffer and display clock.
pub struct GeometryPresenter {
    pipeline_cache: Option<gpu::PipelineCache>,
    scratch: MatchScratch,
    device: gpu::Device,
    queue: gpu::Queue,
    failed: Arc<AtomicBool>,
    vertex_buffer: gpu::Buffer,
    motion_buffer: gpu::Buffer,
    uniform: gpu::Buffer,
    uniform_binding: gpu::BindGroup,
    layout: gpu::PipelineLayout,
    shader: gpu::ShaderModule,
    pipelines: HashMap<PipelineKey, gpu::RenderPipeline>,
    uploaded_pair: u64,
    timer: Option<super::GpuTimer>,
    readback: Option<ReadbackBuffer>,
    target: Option<PresentationTarget>,
    presentation: Option<PresentationBlitter>,
}

impl GeometryPresenter {
    pub(super) fn new(source: &VulkanRaster) -> Self {
        let device = &source.device;
        let uniform_layout = device.create_bind_group_layout(&gpu::BindGroupLayoutDescriptor {
            label: Some("Interpolation fraction layout"),
            entries: &[gpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: gpu::ShaderStages::VERTEX,
                ty: gpu::BindingType::Buffer {
                    ty: gpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let uniform = device.create_buffer(&gpu::BufferDescriptor {
            label: Some("Interpolation fraction"),
            size: 16,
            usage: gpu::BufferUsages::UNIFORM | gpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_binding = device.create_bind_group(&gpu::BindGroupDescriptor {
            label: None,
            layout: &uniform_layout,
            entries: &[gpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let layout = device.create_pipeline_layout(&gpu::PipelineLayoutDescriptor {
            label: Some("Interpolated PSP geometry layout"),
            bind_group_layouts: &[&source.image_layout, &uniform_layout],
            push_constant_ranges: &[],
        });
        Self {
            scratch: MatchScratch::default(),
            pipeline_cache: source.pipeline_cache.clone(),
            device: device.clone(),
            queue: source.queue.clone(),
            failed: source.failed.clone(),
            vertex_buffer: make_vertex_buffer(device, 64 * 1024),
            motion_buffer: make_vertex_buffer(device, 64 * 1024),
            uniform,
            uniform_binding,
            layout,
            shader: source.shader.clone(),
            pipelines: HashMap::default(),
            uploaded_pair: 0,
            timer: None,
            readback: None,
            target: None,
            presentation: None,
        }
    }

    /// Match a new pair, taking the CPU motion buffer from the retired pair.
    /// Each accepted pair still gets a fresh ID for the GPU upload.
    pub fn match_frames(
        &mut self,
        previous: &mut GeometryFrame,
        next: &GeometryFrame,
        retired: Option<GeometryFrame>,
    ) -> bool {
        if let Some(frame) = retired {
            previous.destinations = frame.destinations;
        }
        previous.match_with(next, &mut self.scratch)
    }

    fn upload_pair(&mut self, frame: &GeometryFrame) {
        if frame.resident.is_none() {
            let vertices = bytemuck::cast_slice(&frame.vertices);
            if vertices.len() as u64 > self.vertex_buffer.size() {
                self.vertex_buffer =
                    make_vertex_buffer(&self.device, vertices.len().next_power_of_two() as u64);
            }
            self.queue.write_buffer(&self.vertex_buffer, 0, vertices);
        }

        let endpoints = bytemuck::cast_slice(&frame.destinations);
        if endpoints.len() as u64 > self.motion_buffer.size() {
            self.motion_buffer =
                make_vertex_buffer(&self.device, endpoints.len().next_power_of_two() as u64);
        }
        self.queue.write_buffer(&self.motion_buffer, 0, endpoints);
        for draw in frame.passes.iter().flat_map(|pass| &pass.draws) {
            self.pipelines.entry(draw.pipeline).or_insert_with(|| {
                make_pipeline(
                    &self.device,
                    &self.layout,
                    &self.shader,
                    draw.pipeline,
                    true,
                    self.pipeline_cache.as_ref(),
                )
            });
        }
        self.uploaded_pair = frame.pair_id;
    }

    fn encode(
        &mut self,
        frame: &GeometryFrame,
        fraction: f32,
        scale: u32,
    ) -> Option<gpu::CommandEncoder> {
        if !(1..=frame.size.width / 480).contains(&scale) {
            return None;
        }
        let size = extent(480 * scale, 272 * scale);
        if self.failed.load(Ordering::Relaxed)
            || frame.destinations.is_empty()
            || !fraction.is_finite()
        {
            return None;
        }
        if self.uploaded_pair != frame.pair_id {
            self.upload_pair(frame);
        }
        let blend = [fraction.clamp(0.0, 1.0), 0.0, 0.0, 0.0];
        self.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&blend));
        if self
            .target
            .as_ref()
            .is_none_or(|target| target.size != size)
        {
            let texture = make_texture(
                &self.device,
                size,
                COLOR,
                gpu::TextureUsages::COPY_SRC
                    | gpu::TextureUsages::RENDER_ATTACHMENT
                    | gpu::TextureUsages::TEXTURE_BINDING,
            );
            let depth = make_texture(
                &self.device,
                size,
                DEPTH,
                gpu::TextureUsages::RENDER_ATTACHMENT,
            );
            let coverage = make_texture(
                &self.device,
                size,
                COVERAGE,
                gpu::TextureUsages::RENDER_ATTACHMENT | gpu::TextureUsages::TEXTURE_BINDING,
            );
            self.target = Some(PresentationTarget {
                coverage: coverage.create_view(&Default::default()),
                size,
                color: texture.create_view(&Default::default()),
                depth: depth.create_view(&Default::default()),
                texture,
            });
        }
        let target = self.target.as_ref().unwrap();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut start = 0;
        for recorded in &frame.passes {
            let mut pass = encoder.begin_render_pass(&gpu::RenderPassDescriptor {
                timestamp_writes: self.timer.as_mut().and_then(super::GpuTimer::writes),
                color_attachments: &[
                    Some(gpu::RenderPassColorAttachment {
                        view: &target.color,
                        resolve_target: None,
                        ops: gpu::Operations {
                            load: recorded
                                .color_clear
                                .map_or(gpu::LoadOp::Load, gpu::LoadOp::Clear),
                            store: gpu::StoreOp::Store,
                        },
                    }),
                    Some(gpu::RenderPassColorAttachment {
                        view: &target.coverage,
                        resolve_target: None,
                        ops: gpu::Operations {
                            load: recorded.color_clear.map_or(gpu::LoadOp::Load, |clear| {
                                // Keep deliberate background fills. Only an untouched
                                // black clear can be a hole in the interpolated scene.
                                let black = clear.r == 0.0 && clear.g == 0.0 && clear.b == 0.0;
                                gpu::LoadOp::Clear(if black {
                                    gpu::Color::BLACK
                                } else {
                                    gpu::Color::WHITE
                                })
                            }),
                            store: gpu::StoreOp::Store,
                        },
                    }),
                ],
                depth_stencil_attachment: Some(gpu::RenderPassDepthStencilAttachment {
                    view: &target.depth,
                    depth_ops: Some(gpu::Operations {
                        load: recorded
                            .depth_clear
                            .map_or(gpu::LoadOp::Load, gpu::LoadOp::Clear),
                        store: gpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            let vertices = frame.resident.as_deref().unwrap_or(&self.vertex_buffer);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_vertex_buffer(1, self.motion_buffer.slice(..));
            pass.set_bind_group(1, &self.uniform_binding, &[]);
            let mut previous: Option<&ReplayDraw> = None;
            for draw in &recorded.draws {
                if previous.is_none_or(|last| last.pipeline != draw.pipeline) {
                    pass.set_pipeline(&self.pipelines[&draw.pipeline]);
                }
                if previous.is_none_or(|last| last.texture != draw.texture) {
                    pass.set_bind_group(0, draw.texture.as_ref(), &[]);
                }
                if previous.is_none_or(|last| last.scissor != draw.scissor) {
                    let [x, y, w, h] = draw.scissor;
                    pass.set_scissor_rect(x * scale, y * scale, w * scale, h * scale);
                }
                pass.draw(start..draw.end, 0..1);
                start = draw.end;
                previous = Some(draw);
            }
            drop(pass);
            if let Some(timer) = &self.timer { timer.resolve_pass(&mut encoder); }
            debug_assert_eq!(start, recorded.vertices_end);
        }
        Some(encoder)
    }

    pub fn profile_gpu_frame(&mut self) -> Option<f32> {
        super::GpuTimer::sample(&mut self.timer, &self.device, &self.queue)
    }

    pub fn render_frame(
        &mut self,
        frame: &GeometryFrame,
        fraction: f32,
        scale: u32,
        fallback: Option<&VulkanFrame>,
    ) -> Option<Arc<VulkanFrame>> {
        let _gpu = lock_gpu();
        let mut encoder = self.encode(frame, fraction, scale)?;
        let target = self.target.as_ref().unwrap();
        let presentation = self
            .presentation
            .get_or_insert_with(|| PresentationBlitter::new(&self.device));
        let result = presentation.encode(
            &self.device,
            &mut encoder,
            &target.color,
            target.size,
            fallback.map(|original| (original, &target.coverage)),
        );
        self.queue.submit([encoder.finish()]);
        Some(result)
    }

    pub fn render(
        &mut self,
        frame: &GeometryFrame,
        fraction: f32,
        scale: u32,
        output: &mut [u32],
    ) -> bool {
        if !(1..=frame.size.width / 480).contains(&scale)
            || output.len() != 480 * 272 * (scale as usize).pow(2)
        {
            return false;
        }
        let guard = lock_gpu();
        let Some(mut encoder) = self.encode(frame, fraction, scale) else {
            return false;
        };
        let target = self.target.as_ref().unwrap();
        let size = target.size;
        let pitch = padded_pitch(size.width * 4);
        let byte_len = u64::from(pitch) * u64::from(size.height);
        ensure_readback(&self.device, &mut self.readback, byte_len);
        let readback = &self.readback.as_ref().unwrap().buffer;
        encoder.copy_texture_to_buffer(
            copy_texture(&target.texture, gpu::TextureAspect::All),
            gpu::TexelCopyBufferInfo {
                buffer: readback,
                layout: layout(pitch, 0),
            },
            size,
        );
        submit_and_read(
            guard,
            &self.device,
            &self.queue,
            &self.failed,
            readback,
            encoder,
            byte_len,
            |mapped| {
                copy_rows(
                    mapped,
                    pitch,
                    bytemuck::cast_slice_mut(output),
                    size.width * 4,
                );
            },
        )
    }
}
