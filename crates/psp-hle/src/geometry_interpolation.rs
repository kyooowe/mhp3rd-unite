use super::*;
use std::sync::atomic::AtomicU64;

const WORDS_PER_VERTEX: usize = 9;
const WORDS_PER_TRIANGLE: usize = 3 * WORDS_PER_VERTEX;
const MAX_FRAME_WORDS: usize = 4_000_000;
const MAX_MULTI_INSTANCES: usize = 32;

struct ReplayDraw {
    pipeline: PipelineKey,
    texture: gpu::BindGroup,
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
    destinations: Vec<[f32; 10]>,
    pair_id: u64,
    known_depth: bool,
}

impl GeometryFrame {
    pub(super) fn new(size: gpu::Extent3d, depth_key: ZKey) -> Self {
        Self {
            size,
            depth_key,
            passes: Vec::new(),
            vertices: Vec::new(),
            keys: Vec::new(),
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
        // Keep the hash table small and visit matches in draw order. Most keys
        // occur once, so only repeated instances need two lists of indices.
        struct Instances {
            prev: Vec<usize>,
            next: Vec<usize>,
        }
        let mut indices = HashMap::with_capacity(next.keys.len());
        let mut previous = vec![None; next.keys.len()];
        let mut repeated = HashMap::<usize, Instances>::new();
        for (index, key) in next.keys.iter().enumerate() {
            let Some(key) = key.filter(|key| relevant(*key)) else {
                continue;
            };
            let first = *indices.entry(key).or_insert(index);
            if first != index {
                repeated
                    .entry(first)
                    .or_insert_with(|| Instances {
                        prev: Vec::new(),
                        next: vec![first],
                    })
                    .next
                    .push(index);
            }
        }
        let mut candidates = 0usize;
        for (index, key) in self.keys.iter().enumerate() {
            let Some(key) = key.filter(|key| relevant(*key)) else {
                continue;
            };
            candidates += 1;
            if let Some(&first) = indices.get(&key) {
                if previous[first].is_some() {
                    let group = repeated.entry(first).or_insert_with(|| Instances {
                        prev: Vec::new(),
                        next: vec![first],
                    });
                    group.prev.push(index);
                } else {
                    previous[first] = Some(index);
                }
            }
        }
        for (&first, group) in &mut repeated {
            // The first occurrence was stored inline even if only one frame
            // contains duplicates. Keep draw order for equal-distance ties.
            if let Some(old) = previous[first].take() {
                group.prev.insert(0, old);
            }
        }

        // The motion buffer is dense. Start with unmoved vertices for the HUD
        // and unmatched geometry, then replace only accepted triangles.
        self.destinations
            .extend(self.vertices.chunks_exact(WORDS_PER_VERTEX).map(projected));
        let mut matched = 0usize;
        let mut moving = false;
        for (new, old) in previous.into_iter().enumerate() {
            let Some(old) = old else { continue };
            let start = old * 3;
            if let Some((tri_moves, _, endpoints)) =
                match_triangle(&self.destinations, &next.vertices, old, new, 0.45, 0.15)
            {
                matched += 1;
                moving |= tri_moves;
                self.destinations[start..start + 3].copy_from_slice(&endpoints);
            }
        }
        // Sort small score/index tuples instead of moving three vertices per
        // candidate. Only winning pairs need their full endpoint data again.
        let mut pairs = Vec::new();
        for Instances {
            prev,
            next: next_list,
        } in repeated.into_values()
        {
            if prev.is_empty()
                || prev.len() > MAX_MULTI_INSTANCES
                || next_list.len() > MAX_MULTI_INSTANCES
            {
                continue;
            }
            pairs.clear();
            for (pi, &old) in prev.iter().enumerate() {
                for (ni, &new) in next_list.iter().enumerate() {
                    if let Some((_, score, _)) =
                        match_triangle(&self.destinations, &next.vertices, old, new, 0.25, 0.08)
                    {
                        pairs.push((score, pi, ni));
                    }
                }
            }
            pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut used_prev = [false; MAX_MULTI_INSTANCES];
            let mut used_next = [false; MAX_MULTI_INSTANCES];
            for &(_, pi, ni) in &pairs {
                if !used_prev[pi] && !used_next[ni] {
                    let old = prev[pi];
                    let (tri_moves, _, endpoints) = match_triangle(
                        &self.destinations,
                        &next.vertices,
                        old,
                        next_list[ni],
                        0.25,
                        0.08,
                    )
                    .expect("accepted instance has not been matched yet");
                    used_prev[pi] = true;
                    used_next[ni] = true;
                    matched += 1;
                    moving |= tri_moves;
                    self.destinations[old * 3..old * 3 + 3].copy_from_slice(&endpoints);
                }
            }
        }
        if !moving || matched * 2 < candidates {
            self.destinations.clear();
            return false;
        }
        self.pair_id = NEXT_PAIR.fetch_add(1, Ordering::Relaxed);
        true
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

        assert!(prev.match_next(&next));
        assert_eq!(prev.destinations.len(), 6);
        let first = prev.destinations[0][0];
        let second = prev.destinations[3][0];
        assert!((first - (-0.48)).abs() < 1e-6);
        assert!((second - 0.42).abs() < 1e-6);

        // When one instance disappears, keep its original position. The
        // remaining instance must still choose the nearest previous triangle.
        next.keys.pop();
        next.vertices.truncate(WORDS_PER_TRIANGLE);
        next.passes[0].vertices_end = 3;
        assert!(prev.match_next(&next));
        assert_eq!(prev.destinations[0][0], -0.5);
        assert_eq!(prev.destinations[3][0], 0.42);

        // The reverse direction has one old instance and two new ones.
        assert!(next.match_next(&prev));
        assert_eq!(next.destinations[0][0], 0.4);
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
        assert_eq!(frame.destinations[0][0], 0.5);
        assert_eq!(frame.destinations[3][0], 0.1);
        assert!(!frame.match_next(&make_frame(0.9)));
        assert!(frame.destinations.is_empty());
    }
}

fn match_triangle(
    prev_vertices: &[[f32; 10]],
    next_vertices: &[u32],
    old_index: usize,
    new_index: usize,
    max_xy: f32,
    max_z: f32,
) -> Option<(bool, f32, [[f32; 10]; 3])> {
    let old_offset = old_index * 3;
    let new_offset = new_index * WORDS_PER_TRIANGLE;
    let mut endpoints = [[0.0; 10]; 3];
    let mut moves = false;
    let mut score = 0.0f32;
    for (i, endpoint) in endpoints.iter_mut().enumerate() {
        let a = old_offset + i;
        let b = new_offset + i * WORDS_PER_VERTEX;
        *endpoint = projected(&next_vertices[b..b + 7]);
        let start = prev_vertices[a];
        let dx = (endpoint[0] - start[0]).abs();
        let dy = (endpoint[1] - start[1]).abs();
        let dz = (endpoint[2] - start[2]).abs();
        if !endpoint.iter().all(|v| v.is_finite()) || dx > max_xy || dy > max_xy || dz > max_z {
            return None;
        }
        // A jump within an atlas should change on a guest frame boundary.
        if (endpoint[4] - start[4]).abs() >= 0.10 || (endpoint[5] - start[5]).abs() >= 0.10 {
            endpoint[4..6].copy_from_slice(&start[4..6]);
        }
        moves |= *endpoint != start;
        score += dx + dy + dz * 4.0;
    }
    Some((moves, score, endpoints))
}

fn projected(words: &[u32]) -> [f32; 10] {
    let w = f32::from_bits(words[3]);
    let [r, g, b, a] = words[6].to_le_bytes().map(|value| f32::from(value) / 255.0);
    [
        f32::from_bits(words[0]) / w,
        f32::from_bits(words[1]) / w,
        f32::from_bits(words[2]) / w,
        w.recip(),
        f32::from_bits(words[4]),
        f32::from_bits(words[5]),
        r,
        g,
        b,
        a,
    ]
}

struct PresentationTarget {
    size: gpu::Extent3d,
    texture: gpu::Texture,
    color: gpu::TextureView,
    depth: gpu::TextureView,
}

/// Draws an intermediate pose on a separate framebuffer and display clock.
pub struct GeometryPresenter {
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
            device: device.clone(),
            queue: source.queue.clone(),
            failed: source.failed.clone(),
            vertex_buffer: make_vertex_buffer(device, 64 * 1024),
            motion_buffer: make_vertex_buffer(device, 64 * 1024),
            uniform,
            uniform_binding,
            layout,
            shader: source.shader.clone(),
            pipelines: HashMap::new(),
            uploaded_pair: 0,
            readback: None,
            target: None,
            presentation: None,
        }
    }

    fn upload_pair(&mut self, frame: &GeometryFrame) {
        let vertices = bytemuck::cast_slice(&frame.vertices);
        if vertices.len() as u64 > self.vertex_buffer.size() {
            self.vertex_buffer =
                make_vertex_buffer(&self.device, vertices.len().next_power_of_two() as u64);
        }
        self.queue.write_buffer(&self.vertex_buffer, 0, vertices);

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
            self.target = Some(PresentationTarget {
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
                color_attachments: &[Some(gpu::RenderPassColorAttachment {
                    view: &target.color,
                    resolve_target: None,
                    ops: gpu::Operations {
                        load: recorded
                            .color_clear
                            .map_or(gpu::LoadOp::Load, gpu::LoadOp::Clear),
                        store: gpu::StoreOp::Store,
                    },
                })],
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
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.set_vertex_buffer(1, self.motion_buffer.slice(..));
            pass.set_bind_group(1, &self.uniform_binding, &[]);
            let mut previous: Option<&ReplayDraw> = None;
            for draw in &recorded.draws {
                if previous.is_none_or(|last| last.pipeline != draw.pipeline) {
                    pass.set_pipeline(&self.pipelines[&draw.pipeline]);
                }
                if previous.is_none_or(|last| last.texture != draw.texture) {
                    pass.set_bind_group(0, &draw.texture, &[]);
                }
                if previous.is_none_or(|last| last.scissor != draw.scissor) {
                    let [x, y, w, h] = draw.scissor;
                    pass.set_scissor_rect(x * scale, y * scale, w * scale, h * scale);
                }
                pass.draw(start..draw.end, 0..1);
                start = draw.end;
                previous = Some(draw);
            }
            debug_assert_eq!(start, recorded.vertices_end);
        }
        Some(encoder)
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
            fallback,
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
