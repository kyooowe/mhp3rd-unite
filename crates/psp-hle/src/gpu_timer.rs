//! Optional non-blocking timestamps. Each sample covers one batch of raster
//! passes. Read back only the query results, never the rendered image.
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use wgpu as gpu;

const CAPACITY: u32 = 256;
const RESOLVE_STRIDE: u64 = wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT;

pub(super) struct GpuTimer {
    queries: gpu::QuerySet,
    resolve: gpu::Buffer,
    staging: gpu::Buffer,
    pending: Option<mpsc::Receiver<bool>>,
    count: u32,
    sampling: bool,
    next: Instant,
}

impl GpuTimer {
    fn new(device: &gpu::Device) -> Self {
        let buffer = |size, usage| {
            device.create_buffer(&gpu::BufferDescriptor {
                label: Some("Profiler timestamps"),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        Self {
            queries: device.create_query_set(&gpu::QuerySetDescriptor {
                label: Some("PSP raster passes"),
                ty: gpu::QueryType::Timestamp,
                count: CAPACITY,
            }),
            // Each pass resolves into its own 256-byte aligned slot so the copy
            // to staging can happen in a separate submit once per sample window.
            // (On AMD Vulkan + wgpu 24, copying in the same encoder reads stale
            // data before cmd_copy_query_pool_results becomes visible.)
            resolve: buffer(
                u64::from(CAPACITY / 2) * RESOLVE_STRIDE,
                gpu::BufferUsages::QUERY_RESOLVE | gpu::BufferUsages::COPY_SRC,
            ),
            staging: buffer(
                u64::from(CAPACITY) * 8,
                gpu::BufferUsages::MAP_READ | gpu::BufferUsages::COPY_DST,
            ),
            pending: None,
            count: 0,
            sampling: true,
            next: Instant::now(),
        }
    }

    pub(super) fn writes(&mut self) -> Option<gpu::RenderPassTimestampWrites<'_>> {
        if !self.sampling {
            return None;
        }
        self.count += 2;
        if self.count > CAPACITY {
            return None;
        }
        Some(gpu::RenderPassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: Some(self.count - 2),
            end_of_pass_write_index: Some(self.count - 1),
        })
    }

    pub(super) fn resolve_pass(&self, encoder: &mut gpu::CommandEncoder) {
        if self.sampling && (2..=CAPACITY).contains(&self.count) {
            let pass = u64::from((self.count - 2) / 2);
            encoder.resolve_query_set(
                &self.queries,
                self.count - 2..self.count,
                &self.resolve,
                pass * RESOLVE_STRIDE,
            );
        }
    }

    pub(super) fn sample(
        slot: &mut Option<Self>,
        device: &gpu::Device,
        queue: &gpu::Queue,
    ) -> Option<f32> {
        if !device.features().contains(gpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let timer = slot.get_or_insert_with(|| Self::new(device));
        if let Some(rx) = &timer.pending {
            {
                let _gpu = super::lock_gpu();
                let _ = device.poll(gpu::Maintain::Poll);
            }
            let ok = rx.try_recv().ok()?;
            timer.pending = None;
            let count = std::mem::take(&mut timer.count);
            if !ok {
                return None;
            }
            let result = {
                let bytes = timer
                    .staging
                    .slice(..u64::from(count) * 8)
                    .get_mapped_range();
                elapsed_ms(&bytes, queue.get_timestamp_period())
            };
            timer.staging.unmap();
            return result;
        }
        if !timer.sampling {
            timer.sampling = Instant::now() >= timer.next;
            return None;
        }
        if timer.count == 0 {
            return None;
        }
        timer.sampling = false;
        timer.next = Instant::now() + Duration::from_millis(200);
        // Omit over-capacity frames instead of reporting partial timings.
        if timer.count > CAPACITY {
            timer.count = 0;
            return None;
        }
        let pairs = u64::from(timer.count / 2);
        let size = u64::from(timer.count) * 8;
        {
            let _gpu = super::lock_gpu();
            let mut encoder = device.create_command_encoder(&Default::default());
            for pass in 0..pairs {
                encoder.copy_buffer_to_buffer(
                    &timer.resolve,
                    pass * RESOLVE_STRIDE,
                    &timer.staging,
                    pass * 16,
                    16,
                );
            }
            queue.submit([encoder.finish()]);
        }
        let (tx, rx) = mpsc::channel();
        timer
            .staging
            .slice(..size)
            .map_async(gpu::MapMode::Read, move |r| {
                let _ = tx.send(r.is_ok());
            });
        timer.pending = Some(rx);
        None
    }
}

fn elapsed_ms(bytes: &[u8], period_ns: f32) -> Option<f32> {
    let mut ticks = 0u64;
    for pass in bytes.chunks_exact(16) {
        let start = u64::from_ne_bytes(pass[..8].try_into().ok()?);
        let end = u64::from_ne_bytes(pass[8..].try_into().ok()?);
        ticks = ticks.checked_add(end.checked_sub(start)?)?;
    }
    (ticks > 0).then_some(ticks as f32 * period_ns / 1_000_000.)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_only_pass_time_and_discards_invalid_samples() {
        let ticks = [10u64, 500010, 900000, 1400000];
        assert_eq!(elapsed_ms(bytemuck::cast_slice(&ticks), 2.), Some(2.));
        assert_eq!(elapsed_ms(bytemuck::cast_slice(&[8u64, 4]), 1.), None);
    }

    #[test]
    fn resolves_multiple_passes_across_submits_with_nonzero_timestamps() {
        let instance = gpu::Instance::new(&gpu::InstanceDescriptor {
            backends: gpu::Backends::VULKAN,
            ..Default::default()
        });
        let Some(adapter) = pollster::block_on(instance.request_adapter(&Default::default()))
        else {
            return;
        };
        if !adapter.features().contains(gpu::Features::TIMESTAMP_QUERY) {
            return;
        }
        let (device, queue) = pollster::block_on(adapter.request_device(
            &gpu::DeviceDescriptor {
                required_features: gpu::Features::TIMESTAMP_QUERY,
                ..Default::default()
            },
            None,
        ))
        .unwrap();
        let tex = device.create_texture(&gpu::TextureDescriptor {
            label: None,
            size: gpu::Extent3d {
                width: 64,
                height: 64,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: gpu::TextureDimension::D2,
            format: gpu::TextureFormat::Rgba8Unorm,
            usage: gpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        let mut slot = None;
        assert_eq!(GpuTimer::sample(&mut slot, &device, &queue), None);
        for color in [gpu::Color::GREEN, gpu::Color::BLUE] {
            let mut enc = device.create_command_encoder(&Default::default());
            {
                let _pass = enc.begin_render_pass(&gpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(gpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: gpu::Operations {
                            load: gpu::LoadOp::Clear(color),
                            store: gpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: slot.as_mut().and_then(GpuTimer::writes),
                    occlusion_query_set: None,
                });
            }
            if let Some(timer) = &slot {
                timer.resolve_pass(&mut enc);
            }
            queue.submit([enc.finish()]);
        }
        assert_eq!(GpuTimer::sample(&mut slot, &device, &queue), None);
        device.poll(gpu::Maintain::Wait);
        let timer = slot.as_ref().unwrap();
        let bytes = timer.staging.slice(..32).get_mapped_range();
        let u64s: &[u64] = bytemuck::cast_slice(&bytes);
        assert!(u64s[0] > 0 && u64s[1] >= u64s[0], "pass 0 invalid: {u64s:?}");
        assert!(u64s[2] > 0 && u64s[3] >= u64s[2], "pass 1 invalid: {u64s:?}");
        assert!(u64s[2] >= u64s[0], "non-monotonic passes: {u64s:?}");
        drop(bytes);
        let ms = GpuTimer::sample(&mut slot, &device, &queue);
        assert!(ms.is_some_and(|v| v > 0. && v.is_finite()), "ms={ms:?}");
    }
}
