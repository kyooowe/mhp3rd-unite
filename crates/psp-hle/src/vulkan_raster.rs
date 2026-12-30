use rustc_hash::FxHashMap as HashMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use wgpu as gpu;

#[path = "async_vulkan.rs"]
mod async_vulkan;
pub(super) use async_vulkan::{AsyncVulkan, TexPacket};

#[path = "gpu_timer.rs"]
mod gpu_timer;
use gpu_timer::GpuTimer;

#[cfg(test)]
use super::UpscaledTexture;
use super::{use_linear_texture_filter, Draw3DState, MotionKey, QueuedTriangle};

#[path = "geometry_interpolation.rs"]
mod geometry_interpolation;
pub use geometry_interpolation::{GeometryFrame, GeometryPresenter};

#[path = "vulkan_presentation.rs"]
mod presentation;
use presentation::PresentationBlitter;
pub use presentation::VulkanFrame;

static GPU_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Serialize wgpu/Vulkan submissions between the emulation worker and the UI presenter.
pub(super) fn lock_gpu() -> std::sync::MutexGuard<'static, ()> {
    GPU_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

const COLOR: gpu::TextureFormat = gpu::TextureFormat::Rgba8Unorm;
const COVERAGE: gpu::TextureFormat = gpu::TextureFormat::R8Unorm;
const DEPTH: gpu::TextureFormat = gpu::TextureFormat::Depth16Unorm;
const VERTEX_ATTRIBUTES: [gpu::VertexAttribute; 5] = gpu::vertex_attr_array![0 => Float32x4, 1 => Float32x2, 2 => Unorm8x4, 3 => Uint32, 4 => Uint32];
const MOTION_ATTRIBUTES: [gpu::VertexAttribute; 3] =
    gpu::vertex_attr_array![5 => Float32x4, 6 => Float32x2, 7 => Unorm8x4];

pub(super) type FbKey = (u32, u32, u32);
pub(super) type ZKey = (u32, u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VulkanFrameStatus {
    Unavailable,
    Clearing,
    Ready(u64),
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct PipelineKey {
    color_write: bool,
    depth_func: u32,
    depth_write: bool,
    blend: Option<gpu::BlendComponent>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Draw {
    pipeline: PipelineKey,
    texture: u64,
    texture_slot: Option<usize>,
    sampler: usize,
    scissor: [u32; 4],
}

struct Image {
    texture: gpu::Texture,
    view: gpu::TextureView,
    bindings: [Option<Arc<gpu::BindGroup>>; 8],
}

impl Image {
    fn bytes(&self) -> u32 {
        let (w, h) = (self.texture.width(), self.texture.height());
        (0..self.texture.mip_level_count())
            .map(|level| (w >> level).max(1) * (h >> level).max(1) * 4)
            .sum()
    }
}

#[derive(Default)]
struct ImagePool {
    free: Vec<Image>,
    bytes: u32,
}

impl ImagePool {
    fn recycle(&mut self, image: Image) {
        const LIMIT: u32 = 16 * 1024 * 1024;
        if image.bytes() > LIMIT {
            return;
        }
        while self.free.len() >= 64 || image.bytes() > LIMIT - self.bytes {
            self.bytes -= self.free.remove(0).bytes();
        }
        self.bytes += image.bytes();
        self.free.push(image);
    }

    fn take(&mut self, size: gpu::Extent3d) -> Option<Image> {
        // A replay can retain any sampler. Once all references are gone,
        // queue ordering protects draws that have already been submitted.
        let index = self.free.iter().rposition(|i| {
            i.texture.size() == size
                && i.bindings.iter().flatten().all(|b| Arc::strong_count(b) == 1)
        })?;
        let image = self.free.swap_remove(index);
        self.bytes -= image.bytes();
        Some(image)
    }
}

struct ColorTarget {
    texture: gpu::Texture,
    view: gpu::TextureView,
    size: gpu::Extent3d,
    gpu_valid: bool,
    pending_clear: Option<u32>,
    revision: u64,
}

struct DepthTarget {
    texture: gpu::Texture,
    view: gpu::TextureView,
    size: gpu::Extent3d,
    gpu_valid: bool,
    pending_clear: Option<u16>,
}

struct ReadbackBuffer {
    buffer: gpu::Buffer,
    size_bytes: u64,
}

pub(super) struct VulkanRaster {
    pipeline_cache: Option<gpu::PipelineCache>,
    device: gpu::Device,
    queue: gpu::Queue,
    shader: gpu::ShaderModule,
    layout: gpu::PipelineLayout,
    image_layout: gpu::BindGroupLayout,
    samplers: [gpu::Sampler; 8],
    pipelines: HashMap<PipelineKey, gpu::RenderPipeline>,
    images: HashMap<u64, Image>,
    image_pool: ImagePool,
    mip_scratch: Vec<u32>,
    vertices: Vec<u32>,
    pipeline_keys: Vec<PipelineKey>,
    vertex_buffers: Vec<Arc<gpu::Buffer>>,
    draws: Vec<(Draw, u32)>,
    color_targets: HashMap<FbKey, ColorTarget>,
    depth_targets: HashMap<ZKey, DepthTarget>,
    timer: Option<GpuTimer>,
    readback: Option<ReadbackBuffer>,
    failed: Arc<AtomicBool>,
    capture: bool,
    recorded: HashMap<FbKey, GeometryFrame>,
    presentation: Option<PresentationBlitter>,
    color_revision: u64,
}

/// Vulkan objects that can be shared with a host window on the same adapter.
pub struct VulkanDevice {
    pub instance: gpu::Instance,
    pub adapter: gpu::Adapter,
    pub device: gpu::Device,
    pub queue: gpu::Queue,
}

impl VulkanDevice {
    pub fn new() -> Result<Self, String> {
        let instance = gpu::Instance::new(&gpu::InstanceDescriptor {
            backends: gpu::Backends::VULKAN,
            ..Default::default()
        });
        let adapter = pollster::block_on(instance.request_adapter(&gpu::RequestAdapterOptions {
            power_preference: gpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .ok_or("No Vulkan adapter found")?;
        let info = adapter.get_info();
        if info.device_type == gpu::DeviceType::Cpu {
            return Err("No hardware Vulkan adapter found".into());
        }
        let target_usage = gpu::TextureUsages::RENDER_ATTACHMENT
            | gpu::TextureUsages::COPY_SRC
            | gpu::TextureUsages::COPY_DST;
        if !adapter
            .get_texture_format_features(DEPTH)
            .allowed_usages
            .contains(target_usage)
        {
            return Err("Vulkan adapter lacks transferable 16-bit depth attachments".into());
        }
        let (device, queue) = pollster::block_on(adapter.request_device(
            &gpu::DeviceDescriptor {
                label: Some("PSP Vulkan renderer"),
                required_features: adapter.features() & (gpu::Features::TIMESTAMP_QUERY | if cfg!(any(test, target_os = "android")) { gpu::Features::PIPELINE_CACHE } else { gpu::Features::empty() }),
                ..Default::default()
            },
            None,
        ))
        .map_err(|error| error.to_string())?;
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
        })
    }
}

fn open_pipeline_cache(device: &gpu::Device) -> Option<gpu::PipelineCache> {
    if !device.features().contains(gpu::Features::PIPELINE_CACHE) {
        return None;
    }
    #[cfg(target_os = "android")]
    let bytes = std::fs::metadata("unite-vk.cache").ok()
        .filter(|m| m.len() <= 16 * 1024 * 1024)
        .and_then(|_| std::fs::read("unite-vk.cache").ok());
    #[cfg(not(target_os = "android"))]
    let bytes: Option<Vec<u8>> = None;
    // SAFETY: Android starts in private internal storage. Only get_data() output
    // is published here, via atomic rename. wgpu checks adapter compatibility.
    Some(unsafe { device.create_pipeline_cache(&gpu::PipelineCacheDescriptor {
        label: Some("Unite Vulkan pipelines"),
        data: bytes.as_deref(),
        fallback: true,
    }) })
}

impl VulkanRaster {
    #[cfg(target_os = "android")]
    pub(super) fn save_cache(&self) {
        if self.pipelines.is_empty() { return; }
        if let Some(data) = self.pipeline_cache.as_ref().and_then(|cache| cache.get_data()) {
            if data.len() <= 16 * 1024 * 1024 && std::fs::write("unite-vk.tmp", data).is_ok() {
                let _ = std::fs::rename("unite-vk.tmp", "unite-vk.cache");
            }
        }
    }

    pub(super) fn new() -> Result<(Self, String), String> {
        let shared = VulkanDevice::new()?;
        let name = shared.adapter.get_info().name;
        Ok((Self::on_device(shared.device, shared.queue)?, name))
    }

    pub(super) fn on_device(device: gpu::Device, queue: gpu::Queue) -> Result<Self, String> {
        device.push_error_scope(gpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(gpu::ShaderModuleDescriptor {
            label: Some("PSP triangle shaders"),
            source: gpu::ShaderSource::Wgsl(include_str!("vulkan_raster.wgsl").into()),
        });
        let image_layout = device.create_bind_group_layout(&gpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                gpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: gpu::ShaderStages::FRAGMENT,
                    ty: gpu::BindingType::Texture {
                        sample_type: gpu::TextureSampleType::Float { filterable: true },
                        view_dimension: gpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                gpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: gpu::ShaderStages::FRAGMENT,
                    ty: gpu::BindingType::Sampler(gpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&gpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&image_layout],
            push_constant_ranges: &[],
        });
        let samplers = std::array::from_fn(|i| {
            let address = |bit| {
                if i & bit != 0 {
                    gpu::AddressMode::ClampToEdge
                } else {
                    gpu::AddressMode::Repeat
                }
            };
            let filter = if i & 4 != 0 {
                gpu::FilterMode::Linear
            } else {
                gpu::FilterMode::Nearest
            };
            let linear = i & 4 != 0;
            device.create_sampler(&gpu::SamplerDescriptor {
                address_mode_u: address(1),
                address_mode_v: address(2),
                mag_filter: filter,
                min_filter: filter,
                mipmap_filter: filter,
                lod_max_clamp: if linear { 32.0 } else { 0.0 },
                anisotropy_clamp: if linear { 16 } else { 1 },
                ..Default::default()
            })
        });
        if let Some(error) = pollster::block_on(device.pop_error_scope()) {
            return Err(error.to_string());
        }
        let failed = Arc::new(AtomicBool::new(false));
        let flag = failed.clone();
        device.on_uncaptured_error(Box::new(move |error| {
            eprintln!("Vulkan rendering failed: {error}");
            flag.store(true, Ordering::Relaxed);
        }));
        let mut raster = Self {
            pipeline_cache: open_pipeline_cache(&device),
            device,
            queue,
            shader,
            layout,
            image_layout,
            samplers,
            vertex_buffers: Vec::new(),
            failed,
            pipelines: HashMap::default(),
            images: HashMap::default(),
            image_pool: ImagePool::default(),
            mip_scratch: Vec::new(),
            vertices: Vec::new(),
            pipeline_keys: Vec::new(),
            draws: Vec::new(),
            color_targets: HashMap::default(),
            depth_targets: HashMap::default(),
            timer: None,
            readback: None,
            capture: false,
            recorded: HashMap::default(),
            presentation: None,
            color_revision: 0,
        };
        raster.upload_image(0, 1, 1, &[u32::MAX]);
        Ok(raster)
    }

    pub(super) fn supports_state(state: &Draw3DState) -> bool {
        pipeline_key(state).is_some()
    }

    pub(super) fn clear_targets(&mut self) {
        self.color_targets.clear();
        self.depth_targets.clear();
        self.recorded.clear();
    }

    pub(super) fn clear_color_targets(&mut self) {
        self.color_targets.clear();
        self.recorded.clear();
    }

    pub(super) fn retain_color_targets<F: FnMut(&FbKey) -> bool>(&mut self, mut keep: F) {
        self.color_targets.retain(|key, _| keep(key));
        self.recorded
            .retain(|key, _| self.color_targets.contains_key(key));
    }

    pub(super) fn geometry_presenter(&self) -> GeometryPresenter {
        GeometryPresenter::new(self)
    }

    pub(super) fn failed_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.failed)
    }

    pub(super) fn capture_geometry(&mut self, enabled: bool) {
        self.capture = enabled;
        if !enabled {
            self.recorded.clear();
        }
    }

    pub(super) fn capturing(&self) -> bool {
        self.capture
    }

    pub(super) fn take_geometry_frame(&mut self, key: FbKey) -> Option<GeometryFrame> {
        self.recorded
            .remove(&key)
            .filter(GeometryFrame::supports_interpolation)
    }

    pub(super) fn has_loading_frame(&self, key: FbKey) -> bool {
        self.recorded
            .get(&key)
            .is_some_and(GeometryFrame::is_loading_frame)
    }

    pub(super) fn present_color(&mut self, key: FbKey) -> Option<Arc<VulkanFrame>> {
        let target = self.color_targets.get(&key)?;
        if !target.gpu_valid
            || target.pending_clear.is_some()
            || self.failed.load(Ordering::Relaxed)
        {
            return None;
        }
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let presentation = self
            .presentation
            .get_or_insert_with(|| PresentationBlitter::new(&self.device));
        let frame =
            presentation.encode(&self.device, &mut encoder, &target.view, target.size, None);
        let commands = encoder.finish();
        let _gpu = lock_gpu();
        self.queue.submit([commands]);
        Some(frame)
    }

    pub(super) fn frame_status(&self, key: FbKey) -> VulkanFrameStatus {
        match self.color_targets.get(&key) {
            Some(target) if target.pending_clear.is_some() => VulkanFrameStatus::Clearing,
            Some(target) if target.gpu_valid && target.revision != 0 => {
                VulkanFrameStatus::Ready(target.revision)
            }
            _ => VulkanFrameStatus::Unavailable,
        }
    }

    pub(super) fn set_color_clear(&mut self, fb_key: FbKey, scale: usize, color: u32) {
        self.recorded.remove(&fb_key);
        let size = extent(480 * scale as u32, 272 * scale as u32);
        let target = ensure_color_target(&self.device, &mut self.color_targets, fb_key, size);
        target.gpu_valid = true;
        target.pending_clear = Some(color);
        target.revision = 0;
    }

    pub(super) fn set_depth_clear(&mut self, z_key: ZKey, scale: usize, depth: u16) {
        let size = extent(480 * scale as u32, 272 * scale as u32);
        let target = ensure_depth_target(&self.device, &mut self.depth_targets, z_key, size);
        target.gpu_valid = true;
        target.pending_clear = Some(depth);
    }

    pub(super) fn profile_tick(&mut self) -> Option<f32> {
        GpuTimer::sample(&mut self.timer, &self.device, &self.queue)
    }

    pub(super) fn readback_color(
        &mut self,
        fb_key: FbKey,
        pixels: &mut [u32],
        keep_gpu_valid: bool,
    ) -> bool {
        if !keep_gpu_valid {
            self.recorded.remove(&fb_key);
        }
        let Some(target) = self.color_targets.get_mut(&fb_key) else {
            return true;
        };
        if !target.gpu_valid {
            return true;
        }
        if let Some(color) = target.pending_clear {
            pixels.fill(color);
            if !keep_gpu_valid {
                target.gpu_valid = false;
                target.pending_clear = None;
            }
            return true;
        }
        let size = target.size;
        let pitch = padded_pitch(size.width * 4);
        let byte_len = u64::from(pitch) * u64::from(size.height);
        ensure_readback(&self.device, &mut self.readback, byte_len);
        let readback = self.readback.as_ref().unwrap();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            copy_texture(&target.texture, gpu::TextureAspect::All),
            gpu::TexelCopyBufferInfo {
                buffer: &readback.buffer,
                layout: layout(pitch, 0),
            },
            size,
        );
        let ok = self.submit_and_read(encoder, byte_len, |mapped| {
            copy_rows(
                mapped,
                pitch,
                bytemuck::cast_slice_mut(pixels),
                size.width * 4,
            );
        });
        if !keep_gpu_valid || !ok {
            if let Some(target) = self.color_targets.get_mut(&fb_key) {
                target.gpu_valid = false;
                target.pending_clear = None;
            }
        }
        ok
    }

    pub(super) fn readback_depth(
        &mut self,
        z_key: ZKey,
        depth: &mut [u16],
        keep_gpu_valid: bool,
    ) -> bool {
        let Some(target) = self.depth_targets.get_mut(&z_key) else {
            return true;
        };
        if !target.gpu_valid {
            return true;
        }
        if let Some(z) = target.pending_clear {
            depth.fill(z);
            if !keep_gpu_valid {
                target.gpu_valid = false;
                target.pending_clear = None;
            }
            return true;
        }
        let size = target.size;
        let pitch = padded_pitch(size.width * 2);
        let byte_len = u64::from(pitch) * u64::from(size.height);
        ensure_readback(&self.device, &mut self.readback, byte_len);
        let readback = self.readback.as_ref().unwrap();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            copy_texture(&target.texture, gpu::TextureAspect::DepthOnly),
            gpu::TexelCopyBufferInfo {
                buffer: &readback.buffer,
                layout: layout(pitch, 0),
            },
            size,
        );
        let ok = self.submit_and_read(encoder, byte_len, |mapped| {
            copy_rows(
                mapped,
                pitch,
                bytemuck::cast_slice_mut(depth),
                size.width * 2,
            );
        });
        if !keep_gpu_valid || !ok {
            if let Some(target) = self.depth_targets.get_mut(&z_key) {
                target.gpu_valid = false;
                target.pending_clear = None;
            }
        }
        ok
    }

    fn submit_and_read<F: FnOnce(&[u8])>(
        &self,
        encoder: gpu::CommandEncoder,
        byte_len: u64,
        copy: F,
    ) -> bool {
        submit_and_read(
            lock_gpu(),
            &self.device,
            &self.queue,
            &self.failed,
            &self.readback.as_ref().unwrap().buffer,
            encoder,
            byte_len,
            copy,
        )
    }

    pub(super) fn retire_image(&mut self, id: u64) {
        if let Some(image) = self.images.remove(&id) {
            self.image_pool.recycle(image);
        }
    }

    fn upload_image(&mut self, id: u64, width: u32, height: u32, pixels: &[u32]) {
        let size = extent(width, height);
        let mip_levels = mip_levels_for(width, height);
        let image = self.image_pool.take(size).unwrap_or_else(|| {
            let texture = make_texture_mips(
                &self.device,
                size,
                mip_levels,
                COLOR,
                gpu::TextureUsages::TEXTURE_BINDING | gpu::TextureUsages::COPY_DST,
            );
            Image {
                view: texture.create_view(&Default::default()),
                texture,
                bindings: std::array::from_fn(|_| None),
            }
        });
        self.queue.write_texture(
            copy_texture(&image.texture, gpu::TextureAspect::All),
            bytemuck::cast_slice(pixels),
            layout(width * 4, 0),
            size,
        );
        if mip_levels > 1 {
            let mut prev_w = width as usize;
            let mut prev_h = height as usize;
            let mut prev_start = 0usize;
            self.mip_scratch.clear();
            for level in 1..mip_levels {
                let mw = (prev_w / 2).max(1);
                let mh = (prev_h / 2).max(1);
                let dst_start = self.mip_scratch.len();
                let dst_len = mw * mh;
                self.mip_scratch.resize(dst_start + dst_len, 0);
                let (prev_buf, dst_all) = self.mip_scratch.split_at_mut(dst_start);
                let src_slice = if level == 1 {
                    pixels
                } else {
                    &prev_buf[prev_start..prev_start + prev_w * prev_h]
                };
                let dst_slice = &mut dst_all[..dst_len];
                for y in 0..mh {
                    let y0 = (y * 2).min(prev_h - 1);
                    let y1 = (y * 2 + 1).min(prev_h - 1);
                    let dst_row = &mut dst_slice[y * mw..(y + 1) * mw];
                    for (x, out) in dst_row.iter_mut().enumerate() {
                        let x0 = (x * 2).min(prev_w - 1);
                        let x1 = (x * 2 + 1).min(prev_w - 1);
                        let p00 = src_slice[y0 * prev_w + x0];
                        let p10 = src_slice[y0 * prev_w + x1];
                        let p01 = src_slice[y1 * prev_w + x0];
                        let p11 = src_slice[y1 * prev_w + x1];
                        *out = downsample_2x2_premul(p00, p10, p01, p11);
                    }
                }
                self.queue.write_texture(
                    gpu::TexelCopyTextureInfo {
                        texture: &image.texture,
                        mip_level: level,
                        origin: gpu::Origin3d::ZERO,
                        aspect: gpu::TextureAspect::All,
                    },
                    bytemuck::cast_slice(dst_slice),
                    layout((mw as u32) * 4, 0),
                    extent(mw as u32, mh as u32),
                );
                prev_start = dst_start;
                prev_w = mw;
                prev_h = mh;
            }
        }
        self.images.insert(id, image);
    }

    #[cfg(test)]
    fn ensure_image_binding(&mut self, draw: Draw, textures: &[UpscaledTexture]) {
        let image = match self.images.get_mut(&draw.texture) {
            Some(image) => image,
            None => {
                let tex = &textures[draw.texture_slot.expect("default image is always resident")];
                self.upload_image(tex.id, tex.width, tex.height, &tex.pixels);
                self.images.get_mut(&draw.texture).unwrap()
            }
        };
        let sampler = draw.sampler;
        if image.bindings[sampler].is_none() {
            let binding = self.device.create_bind_group(&gpu::BindGroupDescriptor {
                label: None,
                layout: &self.image_layout,
                entries: &[
                    gpu::BindGroupEntry {
                        binding: 0,
                        resource: gpu::BindingResource::TextureView(&image.view),
                    },
                    gpu::BindGroupEntry {
                        binding: 1,
                        resource: gpu::BindingResource::Sampler(&self.samplers[sampler]),
                    },
                ],
            });
            image.bindings[sampler] = Some(Arc::new(binding));
        }
    }

    fn ensure_image_binding_packet(&mut self, draw: Draw, textures: &[TexPacket]) {
        let image = match self.images.get_mut(&draw.texture) {
            Some(image) => image,
            None => {
                let tex = &textures[draw.texture_slot.expect("default image is always resident")];
                self.upload_image(tex.id, tex.width, tex.height, &tex.pixels);
                self.images.get_mut(&draw.texture).unwrap()
            }
        };
        let sampler = draw.sampler;
        if image.bindings[sampler].is_none() {
            let binding = self.device.create_bind_group(&gpu::BindGroupDescriptor {
                label: None,
                layout: &self.image_layout,
                entries: &[
                    gpu::BindGroupEntry {
                        binding: 0,
                        resource: gpu::BindingResource::TextureView(&image.view),
                    },
                    gpu::BindGroupEntry {
                        binding: 1,
                        resource: gpu::BindingResource::Sampler(&self.samplers[sampler]),
                    },
                ],
            });
            image.bindings[sampler] = Some(Arc::new(binding));
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_packets(
        &mut self,
        scale: usize,
        fb_key: FbKey,
        z_key: ZKey,
        triangles: &[QueuedTriangle],
        states: &[Draw3DState],
        textures: &[TexPacket],
    ) -> bool {
        self.draw_packets_with_fallback(scale, fb_key, z_key, triangles, states, textures, &[], &[])
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_packets_with_fallback(
        &mut self,
        scale: usize,
        fb_key: FbKey,
        z_key: ZKey,
        triangles: &[QueuedTriangle],
        states: &[Draw3DState],
        textures: &[TexPacket],
        pixels: &[u32],
        depth: &[u16],
    ) -> bool {
        if self.failed.load(Ordering::Relaxed) {
            return false;
        }
        self.pipeline_keys.clear();
        self.pipeline_keys.reserve(states.len());
        for state in states {
            let Some(key) = pipeline_key(state) else {
                return false;
            };
            self.pipeline_keys.push(key);
        }
        let size = extent(480 * scale as u32, 272 * scale as u32);
        if size.width.max(size.height) > self.device.limits().max_texture_dimension_2d {
            return false;
        }
        self.vertices.clear();
        self.vertices.reserve(triangles.len() * 27);
        self.draws.clear();

        const INV_240: f32 = 1.0 / 240.0;
        const INV_136: f32 = 1.0 / 136.0;
        const INV_65535: f32 = 1.0 / 65535.0;
        let inv_scale = 1.0 / scale as f32;

        let mut prev_batch_idx = usize::MAX;
        let mut batch_flags = 0u32;
        let mut batch_alpha = 1u32;
        let mut batch_u_scale = 1.0f32;
        let mut batch_v_scale = 1.0f32;
        let mut batch_tex_id = 0u64;
        let mut batch_tex_slot = None;
        let mut batch_clamp_bits = 0usize;
        let mut batch_scissor = [0u32; 4];
        let mut batch_tex_filter = 0u32;
        let mut batch_pipeline = self.pipeline_keys.first().copied();

        for tri in triangles {
            if tri.batch_idx != prev_batch_idx {
                prev_batch_idx = tri.batch_idx;
                let state = &states[tri.batch_idx];
                let texture = state.upscaled_idx.map(|i| &textures[i]);
                batch_pipeline = Some(self.pipeline_keys[tri.batch_idx]);
                batch_tex_id = texture.map_or(0, |tex| tex.id);
                batch_tex_slot = state.upscaled_idx;
                batch_clamp_bits = usize::from(state.clamp_u) | usize::from(state.clamp_v) << 1;
                batch_scissor = state.scissor;
                batch_tex_filter = state.tex_filter;
                let double_src = state.a_blend && state.blend_mode & 15 == 6;
                batch_flags = u32::from(state.use_tex)
                    | (u32::from(state.tex_func & 7 == 3) << 1)
                    | (u32::from(state.tex_func & 0x100 != 0) << 2)
                    | (u32::from(double_src) << 3)
                    | (u32::from(state.world) << 4);
                batch_alpha = if state.a_test {
                    state.a_test_func | state.a_test_ref << 8 | state.a_test_mask << 16
                } else {
                    1
                };
                (batch_u_scale, batch_v_scale) = texture.map_or((1.0, 1.0), |t| {
                    (t.uv_scale[0], t.uv_scale[1])
                });
            }
            let linear = batch_flags & 16 != 0 || use_linear_texture_filter(
                batch_tex_filter,
                [tri.v0, tri.v1, tri.v2],
                tri.inv_area * inv_scale,
            );
            let draw = Draw {
                pipeline: batch_pipeline.unwrap(),
                texture: batch_tex_id,
                texture_slot: batch_tex_slot,
                sampler: batch_clamp_bits | usize::from(linear) << 2,
                scissor: batch_scissor,
            };
            for vertex in [tri.v0, tri.v1, tri.v2] {
                let w = 1.0 / vertex.inv_w;
                let words = [
                    ((vertex.sx * INV_240 - 1.0) * w).to_bits(),
                    ((1.0 - vertex.sy * INV_136) * w).to_bits(),
                    (vertex.sz * INV_65535 * w).to_bits(),
                    w.to_bits(),
                    (vertex.u * batch_u_scale).to_bits(),
                    (vertex.v * batch_v_scale).to_bits(),
                    vertex.col,
                    batch_flags,
                    batch_alpha,
                ];
                self.vertices.extend_from_slice(&words);
            }
            let end = (self.vertices.len() / 9) as u32;
            if let Some((_, last_end)) = self.draws.last_mut().filter(|(last, _)| *last == draw) {
                *last_end = end;
            } else {
                self.draws.push((draw, end));
            }
        }

        let mut prev_img = (u64::MAX, usize::MAX);
        for i in 0..self.draws.len() {
            let draw = self.draws[i].0;
            let key = (draw.texture, draw.sampler);
            if key != prev_img {
                self.ensure_image_binding_packet(draw, textures);
                prev_img = key;
            }
        }
        for &key in &self.pipeline_keys {
            self.pipelines.entry(key).or_insert_with(|| {
                make_pipeline(&self.device, &self.layout, &self.shader, key, false, self.pipeline_cache.as_ref())
            });
        }

        let vertex_data: &[u8] = bytemuck::cast_slice(&self.vertices);
        const MAX_LEASED: usize = 4;
        let slot = self
            .vertex_buffers
            .iter()
            .position(|buffer| Arc::strong_count(buffer) == 1)
            .unwrap_or(self.vertex_buffers.len());
        let bytes = vertex_data.len() as u64;
        if slot == self.vertex_buffers.len() {
            let size = bytes.next_power_of_two().max(64 * 1024);
            self.vertex_buffers
                .push(Arc::new(make_vertex_buffer(&self.device, size)));
        } else if self.vertex_buffers[slot].size() < bytes {
            self.vertex_buffers[slot] =
                Arc::new(make_vertex_buffer(&self.device, bytes.next_power_of_two()));
        }
        let vertex_buffer = &self.vertex_buffers[slot];
        let guard = lock_gpu();
        if self.failed.load(Ordering::Relaxed) {
            return false;
        }
        self.queue.write_buffer(vertex_buffer, 0, vertex_data);

        let color_target = ensure_color_target(&self.device, &mut self.color_targets, fb_key, size);
        let color_load = if let Some(color) = color_target.pending_clear.take() {
            gpu::LoadOp::Clear(rgba_color(color))
        } else if color_target.gpu_valid {
            gpu::LoadOp::Load
        } else if !pixels.is_empty() {
            match uniform_value(pixels) {
                Some(color) => gpu::LoadOp::Clear(rgba_color(color)),
                None => {
                    self.queue.write_texture(
                        copy_texture(&color_target.texture, gpu::TextureAspect::All),
                        bytemuck::cast_slice(pixels),
                        layout(size.width * 4, 0),
                        size,
                    );
                    gpu::LoadOp::Load
                }
            }
        } else {
            gpu::LoadOp::Load
        };

        let depth_target = ensure_depth_target(&self.device, &mut self.depth_targets, z_key, size);
        let depth_load = if let Some(z) = depth_target.pending_clear.take() {
            gpu::LoadOp::Clear(f32::from(z) / 65535.0)
        } else if depth_target.gpu_valid {
            gpu::LoadOp::Load
        } else if !depth.is_empty() {
            match uniform_value(depth) {
                Some(z) => gpu::LoadOp::Clear(f32::from(z) / 65535.0),
                None => {
                    self.queue.write_texture(
                        copy_texture(&depth_target.texture, gpu::TextureAspect::DepthOnly),
                        bytemuck::cast_slice(depth),
                        layout(size.width * 2, 0),
                        size,
                    );
                    gpu::LoadOp::Load
                }
            }
        } else {
            gpu::LoadOp::Load
        };

        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&gpu::RenderPassDescriptor {
                timestamp_writes: self.timer.as_mut().and_then(GpuTimer::writes),
                color_attachments: &[Some(gpu::RenderPassColorAttachment {
                    view: &color_target.view,
                    resolve_target: None,
                    ops: gpu::Operations {
                        load: color_load,
                        store: gpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(gpu::RenderPassDepthStencilAttachment {
                    view: &depth_target.view,
                    depth_ops: Some(gpu::Operations {
                        load: depth_load,
                        store: gpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_vertex_buffer(0, vertex_buffer.slice(..bytes));
            let mut previous: Option<Draw> = None;
            let mut start = 0;
            for &(draw, end) in &self.draws {
                if previous.is_none_or(|p| p.pipeline != draw.pipeline) {
                    pass.set_pipeline(&self.pipelines[&draw.pipeline]);
                }
                if previous.is_none_or(|p| p.texture != draw.texture || p.sampler != draw.sampler) {
                    let binding = self.images[&draw.texture].bindings[draw.sampler]
                        .as_ref()
                        .unwrap();
                    pass.set_bind_group(0, &**binding, &[]);
                }
                if previous.is_none_or(|p| p.scissor != draw.scissor) {
                    let [x, y, width, height] = draw.scissor;
                    pass.set_scissor_rect(
                        x * scale as u32,
                        y * scale as u32,
                        width * scale as u32,
                        height * scale as u32,
                    );
                }
                pass.draw(start..end, 0..1);
                start = end;
                previous = Some(draw);
            }
        }
        if let Some(timer) = &self.timer {
            timer.resolve_pass(&mut encoder);
        }
        self.queue.submit([encoder.finish()]);
        drop(guard);
        color_target.gpu_valid = true;
        depth_target.gpu_valid = true;
        self.color_revision += 1;
        color_target.revision = self.color_revision;
        if self.capture {
            let recorded = if matches!(color_load, gpu::LoadOp::Clear(_)) {
                Some(GeometryFrame::new(size, z_key))
            } else {
                self.recorded.remove(&fb_key)
            };
            if let Some(mut frame) = recorded {
                let resident = (slot < MAX_LEASED).then(|| Arc::clone(vertex_buffer));
                if frame.record(z_key, color_load, depth_load, self, triangles, resident) {
                    self.recorded.insert(fb_key, frame);
                }
            }
        }
        !self.failed.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &mut self,
        scale: usize,
        fb_key: FbKey,
        z_key: ZKey,
        triangles: &[QueuedTriangle],
        states: &[Draw3DState],
        textures: &[UpscaledTexture],
        pixels: &[u32],
        depth: &[u16],
    ) -> bool {
        if self.failed.load(Ordering::Relaxed) {
            return false;
        }
        // Check the entire batch before submitting. The caller can replay it on the CPU.
        self.pipeline_keys.clear();
        self.pipeline_keys.reserve(states.len());
        for state in states {
            let Some(key) = pipeline_key(state) else {
                return false;
            };
            self.pipeline_keys.push(key);
        }
        let size = extent(480 * scale as u32, 272 * scale as u32);
        if size.width.max(size.height) > self.device.limits().max_texture_dimension_2d {
            return false;
        }
        self.vertices.clear();
        self.vertices.reserve(triangles.len() * 27);
        self.draws.clear();

        const INV_240: f32 = 1.0 / 240.0;
        const INV_136: f32 = 1.0 / 136.0;
        const INV_65535: f32 = 1.0 / 65535.0;
        let inv_scale = 1.0 / scale as f32;

        let mut prev_batch_idx = usize::MAX;
        let mut batch_flags = 0u32;
        let mut batch_alpha = 1u32;
        let mut batch_u_scale = 1.0f32;
        let mut batch_v_scale = 1.0f32;
        let mut batch_tex_id = 0u64;
        let mut batch_tex_slot = None;
        let mut batch_clamp_bits = 0usize;
        let mut batch_scissor = [0u32; 4];
        let mut batch_tex_filter = 0u32;
        let mut batch_pipeline = self.pipeline_keys.first().copied();

        for tri in triangles {
            if tri.batch_idx != prev_batch_idx {
                prev_batch_idx = tri.batch_idx;
                let state = &states[tri.batch_idx];
                let texture = state.upscaled_idx.map(|i| &textures[i]);
                batch_pipeline = Some(self.pipeline_keys[tri.batch_idx]);
                batch_tex_id = texture.map_or(0, |tex| tex.id);
                batch_tex_slot = state.upscaled_idx;
                batch_clamp_bits = usize::from(state.clamp_u) | usize::from(state.clamp_v) << 1;
                batch_scissor = state.scissor;
                batch_tex_filter = state.tex_filter;
                // Apply doubled source alpha in the shader before fixed-function blending.
                let double_src = state.a_blend && state.blend_mode & 15 == 6;
                batch_flags = u32::from(state.use_tex)
                    | (u32::from(state.tex_func & 7 == 3) << 1)
                    | (u32::from(state.tex_func & 0x100 != 0) << 2)
                    | (u32::from(double_src) << 3)
                    | (u32::from(state.world) << 4);
                batch_alpha = if state.a_test {
                    state.a_test_func | state.a_test_ref << 8 | state.a_test_mask << 16
                } else {
                    1
                };
                (batch_u_scale, batch_v_scale) = texture.map_or((1.0, 1.0), |t| {
                    (t.uv_scale[0], t.uv_scale[1])
                });
            }
            let linear = batch_flags & 16 != 0 || use_linear_texture_filter(
                batch_tex_filter,
                [tri.v0, tri.v1, tri.v2],
                tri.inv_area * inv_scale,
            );
            let draw = Draw {
                pipeline: batch_pipeline.unwrap(),
                texture: batch_tex_id,
                texture_slot: batch_tex_slot,
                sampler: batch_clamp_bits | usize::from(linear) << 2,
                scissor: batch_scissor,
            };
            for vertex in [tri.v0, tri.v1, tri.v2] {
                let w = 1.0 / vertex.inv_w;
                let words = [
                    ((vertex.sx * INV_240 - 1.0) * w).to_bits(),
                    ((1.0 - vertex.sy * INV_136) * w).to_bits(),
                    (vertex.sz * INV_65535 * w).to_bits(),
                    w.to_bits(),
                    (vertex.u * batch_u_scale).to_bits(),
                    (vertex.v * batch_v_scale).to_bits(),
                    vertex.col,
                    batch_flags,
                    batch_alpha,
                ];
                self.vertices.extend_from_slice(&words);
            }
            let end = (self.vertices.len() / 9) as u32;
            if let Some((_, last_end)) = self.draws.last_mut().filter(|(last, _)| *last == draw) {
                *last_end = end;
            } else {
                self.draws.push((draw, end));
            }
        }

        // These images are worker-owned until the frame is recorded. Prepare
        // them without blocking presentation of the previous frame.
        let mut prev_img = (u64::MAX, usize::MAX);
        for i in 0..self.draws.len() {
            let draw = self.draws[i].0;
            let key = (draw.texture, draw.sampler);
            if key != prev_img {
                self.ensure_image_binding(draw, textures);
                prev_img = key;
            }
        }
        for &key in &self.pipeline_keys {
            self.pipelines.entry(key).or_insert_with(|| {
                make_pipeline(&self.device, &self.layout, &self.shader, key, false, self.pipeline_cache.as_ref())
            });
        }

        let vertex_data: &[u8] = bytemuck::cast_slice(&self.vertices);
        // Only the worker can issue new leases. Once it is the sole owner,
        // queue ordering puts this write after all earlier uses of the slot.
        // Keep one extra unleased slot for bursts of retained guest frames.
        const MAX_LEASED: usize = 4;
        let slot = self
            .vertex_buffers
            .iter()
            .position(|buffer| Arc::strong_count(buffer) == 1)
            .unwrap_or(self.vertex_buffers.len());
        let bytes = vertex_data.len() as u64;
        if slot == self.vertex_buffers.len() {
            let size = bytes.next_power_of_two().max(64 * 1024);
            self.vertex_buffers
                .push(Arc::new(make_vertex_buffer(&self.device, size)));
        } else if self.vertex_buffers[slot].size() < bytes {
            self.vertex_buffers[slot] =
                Arc::new(make_vertex_buffer(&self.device, bytes.next_power_of_two()));
        }
        let vertex_buffer = &self.vertex_buffers[slot];
        let guard = lock_gpu();
        if self.failed.load(Ordering::Relaxed) {
            return false;
        }
        self.queue.write_buffer(vertex_buffer, 0, vertex_data);

        let color_target = ensure_color_target(&self.device, &mut self.color_targets, fb_key, size);
        let color_load = if let Some(color) = color_target.pending_clear.take() {
            gpu::LoadOp::Clear(rgba_color(color))
        } else if color_target.gpu_valid {
            gpu::LoadOp::Load
        } else {
            match uniform_value(pixels) {
                Some(color) => gpu::LoadOp::Clear(rgba_color(color)),
                None => {
                    self.queue.write_texture(
                        copy_texture(&color_target.texture, gpu::TextureAspect::All),
                        bytemuck::cast_slice(pixels),
                        layout(size.width * 4, 0),
                        size,
                    );
                    gpu::LoadOp::Load
                }
            }
        };

        let depth_target = ensure_depth_target(&self.device, &mut self.depth_targets, z_key, size);
        let depth_load = if let Some(z) = depth_target.pending_clear.take() {
            gpu::LoadOp::Clear(f32::from(z) / 65535.0)
        } else if depth_target.gpu_valid {
            gpu::LoadOp::Load
        } else {
            match uniform_value(depth) {
                Some(z) => gpu::LoadOp::Clear(f32::from(z) / 65535.0),
                None => {
                    self.queue.write_texture(
                        copy_texture(&depth_target.texture, gpu::TextureAspect::DepthOnly),
                        bytemuck::cast_slice(depth),
                        layout(size.width * 2, 0),
                        size,
                    );
                    gpu::LoadOp::Load
                }
            }
        };

        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&gpu::RenderPassDescriptor {
                timestamp_writes: self.timer.as_mut().and_then(GpuTimer::writes),
                color_attachments: &[Some(gpu::RenderPassColorAttachment {
                    view: &color_target.view,
                    resolve_target: None,
                    ops: gpu::Operations {
                        load: color_load,
                        store: gpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(gpu::RenderPassDepthStencilAttachment {
                    view: &depth_target.view,
                    depth_ops: Some(gpu::Operations {
                        load: depth_load,
                        store: gpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_vertex_buffer(0, vertex_buffer.slice(..));
            let mut first = 0;
            let mut previous: Option<Draw> = None;
            for &(draw, end) in &self.draws {
                if previous.is_none_or(|last| last.pipeline != draw.pipeline) {
                    pass.set_pipeline(&self.pipelines[&draw.pipeline]);
                }
                if previous
                    .is_none_or(|last| last.texture != draw.texture || last.sampler != draw.sampler)
                {
                    pass.set_bind_group(
                        0,
                        self.images[&draw.texture].bindings[draw.sampler]
                            .as_deref()
                            .expect("draw sampler binding was prepared"),
                        &[],
                    );
                }
                if previous.is_none_or(|last| last.scissor != draw.scissor) {
                    let [x, y, w, h] = draw.scissor;
                    pass.set_scissor_rect(
                        x * scale as u32,
                        y * scale as u32,
                        w * scale as u32,
                        h * scale as u32,
                    );
                }
                pass.draw(first..end, 0..1);
                first = end;
                previous = Some(draw);
            }
        }
        if let Some(timer) = &self.timer { timer.resolve_pass(&mut encoder); }
        self.queue.submit([encoder.finish()]);
        // Recording geometry only reads worker-owned state. Let the presenter
        // submit the previous frame while we prepare the next one.
        drop(guard);
        color_target.gpu_valid = true;
        if self.draws.iter().any(|(draw, _)| draw.pipeline.color_write) {
            self.color_revision = self.color_revision.wrapping_add(1);
            color_target.revision = self.color_revision;
        }
        depth_target.gpu_valid = true;
        if self.capture {
            let recorded = if matches!(color_load, gpu::LoadOp::Clear(_)) {
                self.recorded.remove(&fb_key);
                Some(GeometryFrame::new(size, z_key))
            } else {
                self.recorded.remove(&fb_key)
            };
            if let Some(mut frame) = recorded {
                let resident = (slot < MAX_LEASED).then(|| Arc::clone(vertex_buffer));
                if frame.record(z_key, color_load, depth_load, self, triangles, resident) {
                    self.recorded.insert(fb_key, frame);
                }
            }
        }
        !self.failed.load(Ordering::Relaxed)
    }
}

fn submit_and_read(
    guard: std::sync::MutexGuard<'_, ()>,
    device: &gpu::Device,
    queue: &gpu::Queue,
    failed: &AtomicBool,
    readback: &gpu::Buffer,
    encoder: gpu::CommandEncoder,
    byte_len: u64,
    copy: impl FnOnce(&[u8]),
) -> bool {
    if failed.load(Ordering::Relaxed) {
        return false;
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let submission = queue.submit([encoder.finish()]);
    readback
        .slice(..byte_len)
        .map_async(gpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
    drop(guard);
    // The caller exclusively owns this readback buffer. Presentation can
    // submit its own work while the guest waits for the map to complete.
    let _ = device.poll(gpu::Maintain::WaitForSubmissionIndex(submission));
    if !matches!(rx.recv(), Ok(Ok(()))) {
        failed.store(true, Ordering::Relaxed);
        return false;
    }
    {
        let mapped = readback.slice(..byte_len).get_mapped_range();
        if !failed.load(Ordering::Relaxed) {
            copy(&mapped);
        }
    }
    readback.unmap();
    !failed.load(Ordering::Relaxed)
}

fn ensure_color_target<'a>(
    device: &gpu::Device,
    targets: &'a mut HashMap<FbKey, ColorTarget>,
    key: FbKey,
    size: gpu::Extent3d,
) -> &'a mut ColorTarget {
    if targets.get(&key).is_some_and(|t| t.size != size) {
        targets.remove(&key);
    }
    if !targets.contains_key(&key) && targets.len() >= 8 {
        targets.clear();
    }
    targets.entry(key).or_insert_with(|| {
        let usage = gpu::TextureUsages::RENDER_ATTACHMENT
            | gpu::TextureUsages::COPY_DST
            | gpu::TextureUsages::COPY_SRC
            | gpu::TextureUsages::TEXTURE_BINDING;
        let texture = make_texture(device, size, COLOR, usage);
        let view = texture.create_view(&Default::default());
        ColorTarget {
            texture,
            view,
            size,
            gpu_valid: false,
            pending_clear: None,
            revision: 0,
        }
    })
}

fn ensure_depth_target<'a>(
    device: &gpu::Device,
    targets: &'a mut HashMap<ZKey, DepthTarget>,
    key: ZKey,
    size: gpu::Extent3d,
) -> &'a mut DepthTarget {
    if targets.get(&key).is_some_and(|t| t.size != size) {
        targets.remove(&key);
    }
    if !targets.contains_key(&key) && targets.len() >= 8 {
        targets.clear();
    }
    targets.entry(key).or_insert_with(|| {
        let usage = gpu::TextureUsages::RENDER_ATTACHMENT
            | gpu::TextureUsages::COPY_DST
            | gpu::TextureUsages::COPY_SRC;
        let texture = make_texture(device, size, DEPTH, usage);
        let view = texture.create_view(&Default::default());
        DepthTarget {
            texture,
            view,
            size,
            gpu_valid: false,
            pending_clear: None,
        }
    })
}

fn ensure_readback(device: &gpu::Device, slot: &mut Option<ReadbackBuffer>, size_bytes: u64) {
    if slot.as_ref().is_none_or(|b| b.size_bytes < size_bytes) {
        let alloc = size_bytes.max(480 * 272 * 4);
        let buffer = device.create_buffer(&gpu::BufferDescriptor {
            label: None,
            size: alloc,
            usage: gpu::BufferUsages::MAP_READ | gpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        *slot = Some(ReadbackBuffer {
            buffer,
            size_bytes: alloc,
        });
    }
}

fn padded_pitch(pitch: u32) -> u32 {
    pitch.next_multiple_of(gpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

fn rgba_color(color: u32) -> gpu::Color {
    let channel = |shift: u32| f64::from((color >> shift) & 255) / 255.0;
    gpu::Color {
        r: channel(0),
        g: channel(8),
        b: channel(16),
        a: channel(24),
    }
}

fn pipeline_key(state: &Draw3DState) -> Option<PipelineKey> {
    use gpu::BlendFactor as F;
    use gpu::BlendOperation as O;
    let blend = if state.a_blend {
        let factor = |value, fixed, other, inverse| match value {
            0 => Some(other),
            1 => Some(inverse),
            2 => Some(F::SrcAlpha),
            3 => Some(F::OneMinusSrcAlpha),
            4 => Some(F::DstAlpha),
            5 => Some(F::OneMinusDstAlpha),
            10 if fixed == 0 => Some(F::Zero),
            10 if fixed == 0x00ff_ffff => Some(F::One),
            _ => None,
        };
        Some(gpu::BlendComponent {
            src_factor: match state.blend_mode & 15 {
                6 => F::One,
                value => factor(value, state.blend_sfix, F::Dst, F::OneMinusDst)?,
            },
            dst_factor: factor(
                (state.blend_mode >> 4) & 15,
                state.blend_dfix,
                F::Src,
                F::OneMinusSrc,
            )?,
            operation: match (state.blend_mode >> 8) & 7 {
                1 => O::Subtract,
                2 => O::ReverseSubtract,
                _ => O::Add,
            },
        })
    } else {
        None
    };
    Some(PipelineKey {
        color_write: state.color_write,
        depth_func: if state.z_en { state.z_func } else { 1 },
        depth_write: state.z_en && state.z_write,
        blend,
    })
}

fn make_pipeline(
    device: &gpu::Device,
    layout: &gpu::PipelineLayout,
    shader: &gpu::ShaderModule,
    key: PipelineKey,
    interpolated: bool,
    cache: Option<&gpu::PipelineCache>,
) -> gpu::RenderPipeline {
    use gpu::CompareFunction as C;
    let buffers = [
        gpu::VertexBufferLayout {
            array_stride: 36,
            step_mode: gpu::VertexStepMode::Vertex,
            attributes: &VERTEX_ATTRIBUTES,
        },
        gpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<geometry_interpolation::MotionVertex>() as u64,
            step_mode: gpu::VertexStepMode::Vertex,
            attributes: &MOTION_ATTRIBUTES,
        },
    ];
    let write_mask = if key.color_write {
        gpu::ColorWrites::ALL
    } else {
        gpu::ColorWrites::empty()
    };
    let targets = [
        Some(gpu::ColorTargetState {
            format: COLOR,
            write_mask,
            blend: key.blend.map(|color| gpu::BlendState {
                color,
                alpha: gpu::BlendComponent::OVER,
            }),
        }),
        Some(gpu::ColorTargetState {
            format: COVERAGE,
            write_mask: write_mask & gpu::ColorWrites::RED,
            blend: None,
        }),
    ];
    device.create_render_pipeline(&gpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(layout),
        vertex: gpu::VertexState {
            module: shader,
            entry_point: Some(if interpolated {
                "vertex_interpolated"
            } else {
                "vertex_main"
            }),
            compilation_options: Default::default(),
            buffers: &buffers[..if interpolated { 2 } else { 1 }],
        },
        fragment: Some(gpu::FragmentState {
            module: shader,
            entry_point: Some(if interpolated {
                "fragment_replay"
            } else {
                "fragment_main"
            }),
            compilation_options: Default::default(),
            targets: &targets[..if interpolated { 2 } else { 1 }],
        }),
        depth_stencil: Some(gpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: key.depth_write,
            depth_compare: [
                C::Never,
                C::Always,
                C::Equal,
                C::NotEqual,
                C::Less,
                C::LessEqual,
                C::Greater,
                C::GreaterEqual,
            ][key.depth_func as usize],
            stencil: Default::default(),
            bias: Default::default(),
        }),
        primitive: Default::default(),
        multisample: Default::default(),
        multiview: None,
        cache,
    })
}

fn make_vertex_buffer(device: &gpu::Device, size: u64) -> gpu::Buffer {
    device.create_buffer(&gpu::BufferDescriptor {
        label: None,
        size,
        usage: gpu::BufferUsages::VERTEX | gpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn extent(width: u32, height: u32) -> gpu::Extent3d {
    gpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

fn mip_levels_for(width: u32, height: u32) -> u32 {
    if width.min(height) < 4 {
        return 1;
    }
    let mut levels = 1u32;
    let mut w = width;
    let mut h = height;
    while w >= 2 && h >= 2 && levels < 6 {
        w /= 2;
        h /= 2;
        levels += 1;
    }
    levels
}

/// Premultiplied-alpha-aware 2x2 box filter so cutout foliage/hair edges do
/// not develop dark fringes when mipmapped in the distance.
#[inline(always)]
fn downsample_2x2_premul(p00: u32, p10: u32, p01: u32, p11: u32) -> u32 {
    let ps = [p00, p10, p01, p11];
    let mut sum_a = 0u32;
    let mut sum_r = 0u32;
    let mut sum_g = 0u32;
    let mut sum_b = 0u32;
    for p in ps {
        let a = (p >> 24) & 0xFF;
        sum_a += a;
        sum_r += (p & 0xFF) * a;
        sum_g += ((p >> 8) & 0xFF) * a;
        sum_b += ((p >> 16) & 0xFF) * a;
    }
    let a = (sum_a + 2) / 4;
    if sum_a == 0 {
        let r = ps.iter().map(|p| p & 0xFF).sum::<u32>() / 4;
        let g = ps.iter().map(|p| (p >> 8) & 0xFF).sum::<u32>() / 4;
        let b = ps.iter().map(|p| (p >> 16) & 0xFF).sum::<u32>() / 4;
        return r | (g << 8) | (b << 16);
    }
    let r = (sum_r + sum_a / 2) / sum_a;
    let g = (sum_g + sum_a / 2) / sum_a;
    let b = (sum_b + sum_a / 2) / sum_a;
    r | (g << 8) | (b << 16) | (a << 24)
}

fn make_texture_mips(
    device: &gpu::Device,
    size: gpu::Extent3d,
    mip_level_count: u32,
    format: gpu::TextureFormat,
    usage: gpu::TextureUsages,
) -> gpu::Texture {
    device.create_texture(&gpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count,
        sample_count: 1,
        dimension: gpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

fn make_texture(
    device: &gpu::Device,
    size: gpu::Extent3d,
    format: gpu::TextureFormat,
    usage: gpu::TextureUsages,
) -> gpu::Texture {
    make_texture_mips(device, size, 1, format, usage)
}

fn copy_texture(
    texture: &gpu::Texture,
    aspect: gpu::TextureAspect,
) -> gpu::TexelCopyTextureInfo<'_> {
    gpu::TexelCopyTextureInfo {
        texture,
        mip_level: 0,
        origin: gpu::Origin3d::ZERO,
        aspect,
    }
}

fn layout(pitch: u32, offset: u64) -> gpu::TexelCopyBufferLayout {
    gpu::TexelCopyBufferLayout {
        offset,
        bytes_per_row: Some(pitch),
        rows_per_image: None,
    }
}

fn copy_rows(src: &[u8], src_pitch: u32, dst: &mut [u8], dst_pitch: u32) {
    if src_pitch == dst_pitch {
        dst.copy_from_slice(src);
    } else {
        for (src, dst) in src
            .chunks_exact(src_pitch as usize)
            .zip(dst.chunks_exact_mut(dst_pitch as usize))
        {
            dst.copy_from_slice(&src[..dst.len()]);
        }
    }
}

fn uniform_value<T: Copy + Eq>(values: &[T]) -> Option<T> {
    let (&first, rest) = values.split_first()?;
    rest.iter().all(|&value| value == first).then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ge::Vertex3D;

    #[test]
    #[ignore = "requires a hardware Vulkan adapter"]
    fn image_reuse_requires_the_same_size_and_no_replay_references() {
        let (mut gpu, _) = VulkanRaster::new().expect("hardware Vulkan adapter");
        let draw = Draw {
            pipeline: PipelineKey {
                color_write: true,
                depth_func: 1,
                depth_write: false,
                blend: None,
            },
            texture: 1,
            texture_slot: Some(0),
            sampler: 3,
            scissor: [0, 0, 480, 272],
        };
        gpu.upload_image(1, 8, 4, &[u32::MAX; 32]);
        gpu.ensure_image_binding(draw, &[]);
        gpu.draws.push((draw, 3));
        let mut frame = GeometryFrame::new(extent(480, 272), (0, 512));
        assert!(frame.record(
            (0, 512),
            gpu::LoadOp::Clear(gpu::Color::BLACK),
            gpu::LoadOp::Clear(1.0),
            &gpu,
            &[],
            None,
        ));
        gpu.retire_image(1);
        assert!(gpu.image_pool.take(extent(8, 4)).is_none());
        drop(frame);

        gpu.upload_image(2, 8, 4, &[0; 32]);
        gpu.ensure_image_binding(Draw { texture: 2, ..draw }, &[]);
        let binding = Arc::downgrade(gpu.images[&2].bindings[3].as_ref().unwrap());
        gpu.retire_image(2);
        assert_eq!(gpu.image_pool.bytes, (8 * 4 + 4 * 2 + 2) * 4);
        gpu.upload_image(3, 4, 8, &[0; 32]);
        assert_eq!(gpu.image_pool.bytes, (8 * 4 + 4 * 2 + 2) * 4);
        gpu.upload_image(4, 8, 4, &[0xff00_ff00; 32]);
        assert_eq!(gpu.image_pool.bytes, 0);
        assert!(Arc::ptr_eq(
            &binding.upgrade().unwrap(),
            gpu.images[&4].bindings[3].as_ref().unwrap(),
        ));
    }

    #[test]
    #[ignore = "requires a hardware Vulkan adapter"]
    fn vulkan_preserves_depth_and_untouched_pixels() {
        let (mut gpu, _) = VulkanRaster::new().expect("hardware Vulkan adapter");
        let mut pixels = vec![0xff00_00ff; 480 * 272];
        let mut depth = vec![u16::MAX; pixels.len()];
        // Force the upload path and check that data outside the draw survives the readback.
        pixels[0] = 0xffab_cdef;
        depth[0] = 42;
        let state = Draw3DState {
            world: false,
            use_tex: false,
            upscaled_idx: None,
            color_write: true,
            z_en: true,
            z_func: 5,
            z_write: true,
            a_test: false,
            a_test_func: 1,
            a_test_ref: 0,
            a_test_mask: 0xff,
            a_blend: false,
            blend_mode: 0,
            blend_sfix: 0,
            blend_dfix: 0,
            tex_func: 0,
            tex_filter: 0,
            clamp_u: false,
            clamp_v: false,
            min_zi: 0,
            max_zi: 65535,
            scissor: [0, 0, 480, 272],
        };
        let triangle = |sz, col| {
            let vertex = |sx, sy| Vertex3D {
                sx,
                sy,
                sz,
                inv_w: 1.0,
                u: 0.0,
                v: 0.0,
                col,
            };
            QueuedTriangle {
                v0: vertex(10.0, 10.0),
                v1: vertex(90.0, 10.0),
                v2: vertex(10.0, 90.0),
                min_x: 10,
                max_x: 90,
                sy0: 10,
                sy1: 90,
                inv_area: -1.0 / 6400.0,
                batch_idx: 0,
                motion_key: None,
            }
        };
        let fb_key = (0x0400_0000, 512, 3);
        let z_key = (0x0408_8000, 512);
        let near = triangle(100.0, 0xff00_ff00);
        let far = triangle(200.0, 0xffff_0000);
        assert!(gpu.draw(
            1,
            fb_key,
            z_key,
            &[near, far],
            &[state],
            &[],
            &pixels,
            &depth
        ));
        assert!(gpu.readback_color(fb_key, &mut pixels, false));
        assert!(gpu.readback_depth(z_key, &mut depth, false));
        assert_eq!(pixels[20 * 480 + 20], 0xff00_ff00);
        assert_eq!(depth[20 * 480 + 20], 100);
        assert_eq!(pixels[0], 0xffab_cdef);
        assert_eq!(depth[0], 42);

        // A batch can reference a texture without emitting any triangles.
        // Only the second packet below actually needs the image on the GPU.
        let textured = Draw3DState { use_tex: true, upscaled_idx: Some(0), ..state };
        let packets = [TexPacket {
            id: 47, uv_scale: [1.0, 1.0], width: 1, height: 1, pixels: Arc::new(vec![0xffff_ffff]),
        }];
        let first = triangle(100., 0xffff_ffff);
        assert!(gpu.draw_packets_with_fallback(
            1, fb_key, z_key, &[first], &[state, textured], &packets, &pixels, &depth,
        ));
        assert!(!gpu.images.contains_key(&47));
        let second = triangle(101., 0xffff_ffff);
        assert!(gpu.draw_packets_with_fallback(
            1, fb_key, z_key, &[second], &[textured], &packets, &pixels, &depth,
        ));
        assert!(gpu.images.contains_key(&47));
    }

    #[test]
    #[ignore = "requires a hardware Vulkan adapter"]
    fn vulkan_keeps_target_resident_across_draws() {
        let (mut gpu, _) = VulkanRaster::new().expect("hardware Vulkan adapter");
        let mut pixels = vec![0u32; 480 * 272];
        let depth = vec![u16::MAX; pixels.len()];
        let state = Draw3DState {
            world: false,
            use_tex: false,
            upscaled_idx: None,
            color_write: true,
            z_en: true,
            z_func: 5,
            z_write: true,
            a_test: false,
            a_test_func: 1,
            a_test_ref: 0,
            a_test_mask: 0xff,
            a_blend: false,
            blend_mode: 0,
            blend_sfix: 0,
            blend_dfix: 0,
            tex_func: 0,
            tex_filter: 0,
            clamp_u: false,
            clamp_v: false,
            min_zi: 0,
            max_zi: 65535,
            scissor: [0, 0, 480, 272],
        };
        let triangle = |x0: f32, sz, col| {
            let vertex = |sx, sy| Vertex3D {
                sx,
                sy,
                sz,
                inv_w: 1.0,
                u: 0.0,
                v: 0.0,
                col,
            };
            QueuedTriangle {
                v0: vertex(x0, 10.0),
                v1: vertex(x0 + 80.0, 10.0),
                v2: vertex(x0, 90.0),
                min_x: x0 as i32,
                max_x: (x0 + 80.0) as i32,
                sy0: 10,
                sy1: 90,
                inv_area: -1.0 / 6400.0,
                batch_idx: 0,
                motion_key: None,
            }
        };
        let fb_key = (0x0400_0000, 512, 3);
        let z_key = (0x0408_8000, 512);
        gpu.set_color_clear(fb_key, 1, 0xff11_2233);
        gpu.set_depth_clear(z_key, 1, u16::MAX);
        assert_eq!(gpu.frame_status(fb_key), VulkanFrameStatus::Clearing);
        assert_eq!(gpu.profile_tick(), None);
        // Pass 1: draw near green triangle.
        assert!(gpu.draw(
            1,
            fb_key,
            z_key,
            &[triangle(10.0, 100.0, 0xff00_ff00)],
            &[state],
            &[],
            &pixels,
            &depth
        ));
        let VulkanFrameStatus::Ready(first_revision) = gpu.frame_status(fb_key) else {
            panic!("color draw should complete the target");
        };
        // Pass 2 (no readback between passes): draw far red triangle overlapping it, plus offset blue triangle.
        assert!(gpu.draw(
            1,
            fb_key,
            z_key,
            &[
                triangle(10.0, 200.0, 0xffff_0000),
                triangle(200.0, 200.0, 0xffff_0000),
            ],
            &[state],
            &[],
            &pixels,
            &depth
        ));
        assert_eq!(gpu.profile_tick(), None);
        assert!(gpu.readback_color(fb_key, &mut pixels, true));
        if gpu.device.features().contains(gpu::Features::TIMESTAMP_QUERY) {
            // The blocking readback above also completes the earlier timestamp resolve.
            assert!(gpu.profile_tick().is_some_and(|ms| ms > 0. && ms.is_finite()));
        }
        assert!(
            matches!(gpu.frame_status(fb_key), VulkanFrameStatus::Ready(revision) if revision > first_revision)
        );
        assert_eq!(pixels[0], 0xff11_2233);
        assert_eq!(pixels[20 * 480 + 20], 0xff00_ff00);
        assert_eq!(pixels[20 * 480 + 210], 0xffff_0000);

        // Doubled source alpha is applied after the alpha test and saturates at one.
        let additive = Draw3DState {
            a_blend: true,
            blend_mode: 0xa6,
            blend_dfix: 0xffffff,
            a_test: true,
            a_test_func: 4,
            a_test_ref: 200,
            ..state
        };
        let background = 0xff11_2233;
        gpu.set_color_clear(fb_key, 1, background);
        gpu.set_depth_clear(z_key, 1, u16::MAX);
        let colors = [0x4080_8040, 0x9080_8040, 0xff80_8040];
        let triangles = [
            triangle(10.0, 100.0, colors[0]),
            triangle(110.0, 100.0, colors[1]),
            triangle(210.0, 100.0, colors[2]),
        ];
        assert!(gpu.draw(
            1,
            fb_key,
            z_key,
            &triangles,
            &[additive],
            &[],
            &pixels,
            &depth
        ));
        assert!(gpu.readback_color(fb_key, &mut pixels, true));
        for (i, color) in colors.into_iter().enumerate() {
            let expected = if i == 2 {
                background
            } else {
                crate::ge::blend_ge(color, background, 0xa6, 0, 0xffffff)
            };
            assert_eq!(pixels[20 * 480 + 20 + i * 100], expected);
        }

        gpu.capture_geometry(true);
        // Each edge receives geometry from outside the previous viewport.
        // Reversing the pair must also move it out instead of freezing it.
        {
            let mut presenter = gpu.geometry_presenter();
            let mut poses = Vec::new();
            for (left, right) in [(-90.0, 490.0), (-10.0, 410.0)] {
                gpu.set_color_clear(fb_key, 1, 0xff00_0000);
                gpu.set_depth_clear(z_key, 1, u16::MAX);
                let mut a = triangle(left, 100.0, 0xff00_ff00);
                let mut b = triangle(right, 100.0, 0xff00_00ff);
                a.motion_key = Some(MotionKey::World(1));
                b.motion_key = Some(MotionKey::World(2));
                assert!(gpu.draw(1, fb_key, z_key, &[a, b], &[state], &[], &pixels, &depth));
                poses.push(gpu.take_geometry_frame(fb_key).unwrap());
            }
            let mut inside = poses.pop().unwrap();
            let mut outside = poses.pop().unwrap();
            assert!(outside.match_next(&inside));
            assert!(inside.match_next(&outside));
            for pose in [&outside, &inside] {
                assert!(presenter.render(pose, 0.5, 1, &mut pixels));
                assert_eq!(pixels[20 * 480], 0xff00_ff00);
                assert_eq!(pixels[20 * 480 + 479], 0xff00_00ff);
                assert_eq!(pixels[20 * 480 + 40], 0xff00_0000);
                assert_eq!(pixels[20 * 480 + 430], 0xff00_0000);
            }
        }
        // Hold more frames than the pool can lend. The fifth and sixth
        // batches share a worker slot, so the fifth needs its CPU copy.
        {
            let mut frames = Vec::new();
            for i in 0..6 {
                gpu.set_color_clear(fb_key, 1, 0xff00_0000);
                gpu.set_depth_clear(z_key, 1, u16::MAX);
                let color = if i % 2 == 0 { 0xff80_4020 } else { 0xff40_2080 };
                let mut tri = triangle(10.0 + 40.0 * i as f32, 100.0, color);
                tri.motion_key = Some(MotionKey::World(1));
                assert!(gpu.draw(1, fb_key, z_key, &[tri], &[state], &[], &pixels, &depth));
                frames.push(gpu.take_geometry_frame(fb_key).unwrap());
            }
            assert_eq!(gpu.vertex_buffers.len(), 5);
            let mut presenter = gpu.geometry_presenter();
            for i in [4, 0, 2] {
                let (before, after) = frames.split_at_mut(i + 1);
                assert!(before[i].match_next(&after[0]));
                assert!(presenter.render(&before[i], 0.5, 1, &mut pixels));
                assert_eq!(pixels[20 * 480 + 40 + 40 * i], 0xff60_3050);
                assert_eq!(pixels[20 * 480 + 20 + 40 * i], 0xff00_0000);
            }
        }
        let record = |gpu: &mut VulkanRaster, x, overlay_color| {
            gpu.set_color_clear(fb_key, 1, 0xff00_0000);
            gpu.set_depth_clear(z_key, 1, u16::MAX);
            let mut world = triangle(x, 100.0, 0xff00_ff00);
            world.motion_key = Some(MotionKey::World(1));
            let overlay = triangle(320.0, 100.0, overlay_color);
            assert!(gpu.draw(
                1,
                fb_key,
                z_key,
                &[world],
                &[state],
                &[],
                &pixels,
                &depth
            ));
            assert!(gpu.draw(
                1,
                fb_key,
                z_key,
                &[overlay],
                &[state],
                &[],
                &pixels,
                &depth
            ));
            gpu.take_geometry_frame(fb_key).unwrap()
        };
        let mut old = record(&mut gpu, 10.0, 0xffff_0000);
        let mut new = record(&mut gpu, 90.0, 0xff00_00ff);
        let later = record(&mut gpu, 150.0, 0xff00_00ff);
        let mut presenter = gpu.geometry_presenter();
        assert!(presenter.match_frames(&mut old, &new, None));
        // Submit new guest draws while replaying an earlier pair. The two
        // owners must not overwrite one another's vertices or attachments.
        let mut replay_pixels = vec![0; pixels.len()];
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..4 {
                    assert!(presenter.render_frame(&old, 0.5, 1, None).is_some());
                }
                assert!(presenter.render(&old, 0.5, 1, &mut replay_pixels));
            });
            for x in [30.0, 60.0, 90.0, 120.0] {
                record(&mut gpu, x, 0xff00_00ff);
            }
        });
        assert!(gpu.readback_color(fb_key, &mut pixels, true));
        assert_eq!(pixels[20 * 480 + 130], 0xff00_ff00);
        assert_eq!(pixels[20 * 480 + 330], 0xff00_00ff);
        let mut pixels = replay_pixels;
        assert_eq!(pixels[20 * 480 + 55], 0xff00_ff00);
        assert_eq!(pixels[20 * 480 + 115], 0xff00_ff00);
        assert_eq!(pixels[20 * 480 + 20], 0xff00_0000);
        assert_eq!(pixels[20 * 480 + 330], 0xffff_0000);

        // Reusing the retired CPU buffer must still upload the new pair.
        assert!(presenter.match_frames(&mut new, &later, Some(old)));
        assert!(presenter.render(&new, 0.5, 1, &mut pixels));
        assert_eq!(pixels[20 * 480 + 55], 0xff00_0000);
        assert_eq!(pixels[20 * 480 + 125], 0xff00_ff00);
        assert_eq!(pixels[20 * 480 + 330], 0xff00_00ff);
    }
}
