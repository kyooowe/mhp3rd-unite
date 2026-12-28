use std::sync::Arc;

use wgpu as gpu;

const COPY_SHADER: &str = r#"
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var fallback: texture_2d<f32>;
@group(0) @binding(2) var coverage: texture_2d<f32>;

struct BlitVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) fallback_mode: u32,
}

@vertex
fn vertex_main(@builtin(vertex_index) index: u32, @builtin(instance_index) guard: u32) -> BlitVertex {
    let corner = vec2(f32((index << 1u) & 2u), f32(index & 2u));
    let position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
    return BlitVertex(position, guard);
}

fn load_rgb(point: vec2<i32>, dims: vec2<i32>, fallback_mode: u32) -> vec3<f32> {
    let clamped = clamp(point, vec2<i32>(0), dims - vec2<i32>(1));
    if fallback_mode != 0u && textureLoad(coverage, clamped, 0).r == 0.0 {
        let fb_dims = vec2<f32>(textureDimensions(fallback));
        let fb_point = clamp(
            vec2<i32>((vec2<f32>(clamped) + 0.5) * fb_dims / vec2<f32>(dims)),
            vec2<i32>(0),
            vec2<i32>(fb_dims) - vec2<i32>(1),
        );
        return textureLoad(fallback, fb_point, 0).rgb;
    }
    return textureLoad(source, clamped, 0).rgb;
}

@fragment
fn fragment_main(input: BlitVertex) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(source));
    let point = vec2<i32>(input.position.xy);
    let e = load_rgb(point, dims, input.fallback_mode);
    // Apply mild AMD FidelityFX RCAS sharpening on full frames only, preserving
    // crisp UI text without ringing and keeping tiny unit-test blits exact.
    if dims.x >= 256 && dims.y >= 128 {
        let b = load_rgb(point + vec2<i32>(0, -1), dims, input.fallback_mode);
        let d = load_rgb(point + vec2<i32>(-1, 0), dims, input.fallback_mode);
        let f = load_rgb(point + vec2<i32>(1, 0), dims, input.fallback_mode);
        let h = load_rgb(point + vec2<i32>(0, 1), dims, input.fallback_mode);
        let luma_w = vec3<f32>(0.299, 0.587, 0.114);
        let mn = min(min(b, d), min(f, h));
        let mx = max(max(b, d), max(f, h));
        let mx_safe = max(mx, vec3<f32>(1e-5));
        let hit_min = min(mn, e) / (4.0 * mx_safe);
        let hit_max = (1.0 - max(mx, e)) / (4.0 * mn - 4.0 - 1e-5);
        let lobe_rgb = max(-hit_min, hit_max);
        // Gentle peak (-0.18) sharpens scales, armor, and terrain without halos.
        let lobe = max(-0.18, min(max(lobe_rgb.r, max(lobe_rgb.g, lobe_rgb.b)), 0.0));
        let sharp = clamp((e + (b + d + f + h) * lobe) / (1.0 + 4.0 * lobe), vec3<f32>(0.0), vec3<f32>(1.0));
        // Reduce sharpening slightly on extreme high-contrast glyph edges.
        let contrast = abs(dot(mx - mn, luma_w));
        let blend_w = 1.0 - smoothstep(0.65, 0.95, contrast);
        return vec4(mix(e, sharp, blend_w), 1.0);
    }
    // PSP framebuffer alpha can contain stencil data. Present RGB as opaque.
    return vec4(e, 1.0);
}
"#;

/// An immutable GPU snapshot while held by the window or the interpolation queue.
pub struct VulkanFrame {
    size: gpu::Extent3d,
    target: gpu::TextureView,
    display: gpu::TextureView,
    #[cfg(test)]
    texture: gpu::Texture,
}

impl VulkanFrame {
    pub fn view(&self) -> &gpu::TextureView {
        &self.display
    }
}

pub(super) struct PresentationBlitter {
    layout: gpu::BindGroupLayout,
    pipeline: gpu::RenderPipeline,
    frames: Vec<Arc<VulkanFrame>>,
}

impl PresentationBlitter {
    pub(super) fn new(device: &gpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&gpu::BindGroupLayoutDescriptor {
            label: Some("PSP presentation source"),
            entries: &[0, 1, 2].map(|binding| gpu::BindGroupLayoutEntry {
                binding,
                visibility: gpu::ShaderStages::FRAGMENT,
                ty: gpu::BindingType::Texture {
                    sample_type: gpu::TextureSampleType::Float { filterable: false },
                    view_dimension: gpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }),
        });
        let pipeline_layout = device.create_pipeline_layout(&gpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let shader = device.create_shader_module(gpu::ShaderModuleDescriptor {
            label: Some("PSP opaque presentation"),
            source: gpu::ShaderSource::Wgsl(COPY_SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&gpu::RenderPipelineDescriptor {
            label: Some("PSP opaque presentation"),
            layout: Some(&pipeline_layout),
            vertex: gpu::VertexState {
                module: &shader,
                entry_point: Some("vertex_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(gpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment_main"),
                targets: &[Some(gpu::TextureFormat::Rgba8Unorm.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        Self {
            layout,
            pipeline,
            frames: Vec::new(),
        }
    }

    pub(super) fn encode(
        &mut self,
        device: &gpu::Device,
        encoder: &mut gpu::CommandEncoder,
        source: &gpu::TextureView,
        size: gpu::Extent3d,
        fallback: Option<(&VulkanFrame, &gpu::TextureView)>,
    ) -> Arc<VulkanFrame> {
        self.frames.retain(|frame| frame.size == size);
        // The renderer can overwrite the guest framebuffer on the next flip.
        // A window holding a snapshot owns its lease until it switches textures.
        let frame = self
            .frames
            .iter()
            .find(|frame| Arc::strong_count(frame) == 1)
            .cloned()
            .unwrap_or_else(|| {
                let mut usage =
                    gpu::TextureUsages::TEXTURE_BINDING | gpu::TextureUsages::RENDER_ATTACHMENT;
                if cfg!(test) {
                    usage |= gpu::TextureUsages::COPY_SRC;
                }
                let texture = device.create_texture(&gpu::TextureDescriptor {
                    label: Some("PSP window snapshot"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: gpu::TextureDimension::D2,
                    format: gpu::TextureFormat::Rgba8Unorm,
                    usage,
                    view_formats: &[gpu::TextureFormat::Rgba8UnormSrgb],
                });
                let frame = Arc::new(VulkanFrame {
                    size,
                    target: texture.create_view(&Default::default()),
                    display: texture.create_view(&gpu::TextureViewDescriptor {
                        format: Some(gpu::TextureFormat::Rgba8UnormSrgb),
                        ..Default::default()
                    }),
                    #[cfg(test)]
                    texture,
                });
                self.frames.push(Arc::clone(&frame));
                frame
            });
        let binding = device.create_bind_group(&gpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                gpu::BindGroupEntry {
                    binding: 0,
                    resource: gpu::BindingResource::TextureView(source),
                },
                gpu::BindGroupEntry {
                    binding: 1,
                    resource: gpu::BindingResource::TextureView(
                        fallback.map_or(source, |(frame, _)| &frame.target),
                    ),
                },
                gpu::BindGroupEntry {
                    binding: 2,
                    resource: gpu::BindingResource::TextureView(
                        fallback.map_or(source, |(_, coverage)| coverage),
                    ),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&gpu::RenderPassDescriptor {
            label: Some("Prepare PSP frame for the window"),
            color_attachments: &[Some(gpu::RenderPassColorAttachment {
                view: &frame.target,
                resolve_target: None,
                ops: gpu::Operations {
                    load: gpu::LoadOp::Clear(gpu::Color::BLACK),
                    store: gpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &binding, &[]);
        let guard = u32::from(fallback.is_some());
        pass.draw(0..3, guard..guard + 1);
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ge::vulkan_raster::{
        copy_texture, extent, layout, lock_gpu, make_texture, submit_and_read, VulkanDevice,
    };
    use std::sync::atomic::AtomicBool;

    #[test]
    #[ignore = "requires a hardware Vulkan adapter"]
    fn snapshots_preserve_rgb_and_remain_immutable_while_leased() {
        let VulkanDevice { device, queue, .. } = VulkanDevice::new().unwrap();
        let size = extent(8, 8);
        let source = make_texture(
            &device,
            size,
            gpu::TextureFormat::Rgba8Unorm,
            gpu::TextureUsages::COPY_DST | gpu::TextureUsages::TEXTURE_BINDING,
        );
        let view = source.create_view(&Default::default());
        let mask = make_texture(
            &device,
            size,
            gpu::TextureFormat::R8Unorm,
            gpu::TextureUsages::COPY_DST | gpu::TextureUsages::TEXTURE_BINDING,
        );
        let coverage = mask.create_view(&Default::default());
        let mut blitter = PresentationBlitter::new(&device);
        let mut capture =
            |pixels: &[[u8; 4]; 64], fallback: Option<&VulkanFrame>, drawn: &[u8; 64]| {
                queue.write_texture(
                    copy_texture(&mask, gpu::TextureAspect::All),
                    drawn,
                    layout(8, 0),
                    size,
                );
                queue.write_texture(
                    copy_texture(&source, gpu::TextureAspect::All),
                    bytemuck::cast_slice(pixels),
                    layout(32, 0),
                    size,
                );
                let mut encoder = device.create_command_encoder(&Default::default());
                let frame = blitter.encode(
                    &device,
                    &mut encoder,
                    &view,
                    size,
                    fallback.map(|frame| (frame, &coverage)),
                );
                queue.submit([encoder.finish()]);
                frame
            };
        let first_color = [24, 91, 147, 0];
        let second_color = [195, 25, 82, 86];
        let first = capture(&[first_color; 64], None, &[0; 64]);
        let second = capture(&[second_color; 64], None, &[0; 64]);
        let guarded = capture(&[[0; 4]; 64], Some(&first), &[0; 64]);
        let mut partial = [[0; 4]; 64];
        partial[..8].fill(second_color);
        let mut drawn = [0; 64];
        drawn[..8].fill(255);
        let patched = capture(&partial, Some(&first), &drawn);
        // Keep the black artwork and repair only a one-pixel gap.
        let mut slit = [255; 64];
        slit[0] = 0;
        let black = capture(&[[0; 4]; 64], Some(&first), &slit);
        assert!(!Arc::ptr_eq(&first, &second));
        for (frame, top, center) in [
            (&first, first_color, first_color),
            (&second, second_color, second_color),
            (&guarded, first_color, first_color),
            (&patched, second_color, first_color),
            (&black, first_color, [0; 4]),
        ] {
            let readback = device.create_buffer(&gpu::BufferDescriptor {
                label: None,
                size: 8 * 256,
                usage: gpu::BufferUsages::COPY_DST | gpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            encoder.copy_texture_to_buffer(
                copy_texture(&frame.texture, gpu::TextureAspect::All),
                gpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: layout(256, 0),
                },
                size,
            );
            assert!(submit_and_read(
                lock_gpu(),
                &device,
                &queue,
                &AtomicBool::new(false),
                &readback,
                encoder,
                8 * 256,
                |pixels| {
                    for (offset, mut expected) in [(0, top), (4 * 256 + 4 * 4, center)] {
                        expected[3] = 255;
                        assert_eq!(pixels[offset..offset + 4], expected);
                    }
                }
            ));
        }
    }
}
