//! Dedicated background submission thread (`psp-ge-vk`) for `VulkanRaster`.
//!
//! Keeps `execute_list` and the ARM64 JIT CPU thread running in parallel with
//! vertex packing, texture uploads, pipeline lookup, `wgpu` command recording,
//! `queue.submit`, and `GeometryFrame` capture via a bounded double-buffered
//! FIFO channel with recycled triangle/batch arenas.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, SyncSender},
    Arc,
};
use std::thread::JoinHandle;

use rustc_hash::FxHashSet;

use super::{
    Draw3DState, FbKey, GeometryFrame, GeometryPresenter, QueuedTriangle, VulkanFrame,
    VulkanFrameStatus, VulkanRaster, ZKey,
};

pub(in crate::ge) struct TexPacket {
    pub id: u64,
    pub uv_scale: [f32; 2],
    pub width: u32,
    pub height: u32,
    // A queued batch may have no surviving triangles. Only the renderer
    // knows which images it actually uploaded. Retain shared storage until
    // the draw is consumed, even when an earlier packet used the same ID.
    pub pixels: Arc<Vec<u32>>,
}

type Snapshot = (Option<Arc<VulkanFrame>>, Option<GeometryFrame>);

enum Cmd {
    Draw {
        scale: usize,
        fb_key: FbKey,
        z_key: ZKey,
        tris: Vec<QueuedTriangle>,
        batches: Vec<Draw3DState>,
        textures: Vec<TexPacket>,
    },
    DrawSync {
        scale: usize,
        fb_key: FbKey,
        z_key: ZKey,
        tris: Vec<QueuedTriangle>,
        batches: Vec<Draw3DState>,
        textures: Vec<TexPacket>,
        pixels: Vec<u32>,
        depth: Vec<u16>,
        reply: SyncSender<(Vec<QueuedTriangle>, Vec<Draw3DState>, Vec<u32>, Vec<u16>, bool)>,
    },
    SetColorClear {
        fb_key: FbKey,
        scale: usize,
        color: u32,
    },
    SetDepthClear {
        z_key: ZKey,
        scale: usize,
        depth: u16,
    },
    RetireImage(u64),
    ClearTargets,
    ClearColorTargets,
    RetainColorTargets(Vec<FbKey>),
    CaptureGeometry(bool),
    GeometryPresenter(SyncSender<GeometryPresenter>),
    TakeGeometryFrame(FbKey, SyncSender<Option<GeometryFrame>>),
    HasLoadingFrame(FbKey, SyncSender<bool>),
    FrameStatus(FbKey, SyncSender<VulkanFrameStatus>),
    PresentColor(FbKey, bool, SyncSender<Snapshot>),
    Inspect(FbKey, SyncSender<(VulkanFrameStatus, bool)>),
    ProfileTick(SyncSender<Option<f32>>),
    ReadbackColor {
        fb_key: FbKey,
        pixels: Vec<u32>,
        keep_gpu_valid: bool,
        reply: SyncSender<(Vec<u32>, bool)>,
    },
    ReadbackDepth {
        z_key: ZKey,
        depth: Vec<u16>,
        keep_gpu_valid: bool,
        reply: SyncSender<(Vec<u16>, bool)>,
    },
    Shutdown,
}

/// Async front-end over `VulkanRaster` with strict FIFO ordering and recycled draw arenas.
pub(in crate::ge) struct AsyncVulkan {
    tx: SyncSender<Cmd>,
    recycle_rx: Receiver<(Vec<QueuedTriangle>, Vec<Draw3DState>)>,
    thread: Option<JoinHandle<()>>,
    failed: Arc<AtomicBool>,
    capturing: bool,
    pending_profile: Option<Receiver<Option<f32>>>,
    ready_color: FxHashSet<(FbKey, usize)>,
    ready_depth: FxHashSet<(ZKey, usize)>,
}

impl AsyncVulkan {
    pub(in crate::ge) fn spawn(raster: VulkanRaster) -> Self {
        let failed = raster.failed_flag();
        let capturing = raster.capturing();
        let (tx, rx) = mpsc::sync_channel::<Cmd>(2);
        let (recycle_tx, recycle_rx) =
            mpsc::sync_channel::<(Vec<QueuedTriangle>, Vec<Draw3DState>)>(3);
        let thread = std::thread::Builder::new()
            .name("psp-ge-vk".into())
            .spawn(move || worker_loop(raster, rx, recycle_tx))
            .ok();
        Self {
            tx,
            recycle_rx,
            thread,
            failed,
            capturing,
            pending_profile: None,
            ready_color: FxHashSet::default(),
            ready_depth: FxHashSet::default(),
        }
    }

    #[inline]
    pub(in crate::ge) fn supports_state(state: &Draw3DState) -> bool {
        VulkanRaster::supports_state(state)
    }

    #[inline]
    pub(in crate::ge) fn capturing(&self) -> bool {
        self.capturing
    }

    pub(in crate::ge) fn geometry_presenter(&self) -> Option<GeometryPresenter> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.tx.send(Cmd::GeometryPresenter(reply_tx)).ok()?;
        reply_rx.recv().ok()
    }

    #[inline]
    pub(in crate::ge) fn can_draw_async(&self, fb_key: FbKey, z_key: ZKey, scale: usize) -> bool {
        !self.failed.load(Ordering::Relaxed)
            && self.ready_color.contains(&(fb_key, scale))
            && self.ready_depth.contains(&(z_key, scale))
    }

    #[inline]
    pub(in crate::ge) fn take_recycled_arenas(&self) -> (Vec<QueuedTriangle>, Vec<Draw3DState>) {
        self.recycle_rx.try_recv().unwrap_or_default()
    }

    pub(in crate::ge) fn submit_draw_async(
        &mut self,
        scale: usize,
        fb_key: FbKey,
        z_key: ZKey,
        tris: Vec<QueuedTriangle>,
        batches: Vec<Draw3DState>,
        textures: Vec<TexPacket>,
    ) -> bool {
        if self.failed.load(Ordering::Relaxed) {
            return false;
        }
        self.tx
            .send(Cmd::Draw {
                scale,
                fb_key,
                z_key,
                tris,
                batches,
                textures,
            })
            .is_ok()
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::ge) fn draw_sync(
        &mut self,
        scale: usize,
        fb_key: FbKey,
        z_key: ZKey,
        tris: Vec<QueuedTriangle>,
        batches: Vec<Draw3DState>,
        textures: Vec<TexPacket>,
        pixels: Vec<u32>,
        depth: Vec<u16>,
    ) -> (Vec<QueuedTriangle>, Vec<Draw3DState>, Vec<u32>, Vec<u16>, bool) {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        if self
            .tx
            .send(Cmd::DrawSync {
                scale,
                fb_key,
                z_key,
                tris,
                batches,
                textures,
                pixels,
                depth,
                reply: reply_tx,
            })
            .is_err()
        {
            return (Vec::new(), Vec::new(), Vec::new(), Vec::new(), false);
        }
        let Ok((tris, batches, pixels, depth, ok)) = reply_rx.recv() else {
            return (Vec::new(), Vec::new(), Vec::new(), Vec::new(), false);
        };
        if ok {
            if self.ready_color.len() >= 8 && !self.ready_color.contains(&(fb_key, scale)) {
                self.ready_color.clear();
            }
            if self.ready_depth.len() >= 8 && !self.ready_depth.contains(&(z_key, scale)) {
                self.ready_depth.clear();
            }
            self.ready_color.retain(|&(k, s)| k != fb_key || s == scale);
            self.ready_depth.retain(|&(k, s)| k != z_key || s == scale);
            self.ready_color.insert((fb_key, scale));
            self.ready_depth.insert((z_key, scale));
        }
        (tris, batches, pixels, depth, ok)
    }

    pub(in crate::ge) fn set_color_clear(&mut self, fb_key: FbKey, scale: usize, color: u32) {
        if self.ready_color.len() >= 8 && !self.ready_color.contains(&(fb_key, scale)) {
            self.ready_color.clear();
        }
        self.ready_color.retain(|&(k, s)| k != fb_key || s == scale);
        self.ready_color.insert((fb_key, scale));
        let _ = self.tx.send(Cmd::SetColorClear {
            fb_key,
            scale,
            color,
        });
    }

    pub(in crate::ge) fn set_depth_clear(&mut self, z_key: ZKey, scale: usize, depth: u16) {
        if self.ready_depth.len() >= 8 && !self.ready_depth.contains(&(z_key, scale)) {
            self.ready_depth.clear();
        }
        self.ready_depth.retain(|&(k, s)| k != z_key || s == scale);
        self.ready_depth.insert((z_key, scale));
        let _ = self.tx.send(Cmd::SetDepthClear { z_key, scale, depth });
    }

    pub(in crate::ge) fn retire_image(&mut self, id: u64) {
        let _ = self.tx.send(Cmd::RetireImage(id));
    }

    pub(in crate::ge) fn clear_targets(&mut self) {
        self.ready_color.clear();
        self.ready_depth.clear();
        let _ = self.tx.send(Cmd::ClearTargets);
    }

    pub(in crate::ge) fn clear_color_targets(&mut self) {
        self.ready_color.clear();
        let _ = self.tx.send(Cmd::ClearColorTargets);
    }

    pub(in crate::ge) fn retain_color_targets(&mut self, keep: Vec<FbKey>) {
        self.ready_color.retain(|(k, _)| keep.contains(k));
        let _ = self.tx.send(Cmd::RetainColorTargets(keep));
    }

    pub(in crate::ge) fn capture_geometry(&mut self, enabled: bool) {
        if self.capturing == enabled { return; }
        self.capturing = enabled;
        let _ = self.tx.send(Cmd::CaptureGeometry(enabled));
    }

    pub(in crate::ge) fn take_geometry_frame(&mut self, key: FbKey) -> Option<GeometryFrame> {
        if !self.capturing { return None; }
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.tx.send(Cmd::TakeGeometryFrame(key, reply_tx)).ok()?;
        reply_rx.recv().ok().flatten()
    }

    pub(in crate::ge) fn has_loading_frame(&self, key: FbKey) -> bool {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        if self.tx.send(Cmd::HasLoadingFrame(key, reply_tx)).is_err() {
            return false;
        }
        reply_rx.recv().unwrap_or(false)
    }

    pub(in crate::ge) fn frame_status(&self, key: FbKey) -> VulkanFrameStatus {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        if self.tx.send(Cmd::FrameStatus(key, reply_tx)).is_err() {
            return VulkanFrameStatus::Unavailable;
        }
        reply_rx.recv().unwrap_or(VulkanFrameStatus::Unavailable)
    }

    pub(in crate::ge) fn inspect(&self, key: FbKey) -> (VulkanFrameStatus, bool) {
        let (tx, rx) = mpsc::sync_channel(1);
        let _ = self.tx.send(Cmd::Inspect(key, tx));
        rx.recv().unwrap_or((VulkanFrameStatus::Unavailable, false))
    }

    pub(in crate::ge) fn present_color(&mut self, key: FbKey, geometry: bool) -> Snapshot {
        let (tx, rx) = mpsc::sync_channel(1);
        let _ = self.tx.send(Cmd::PresentColor(key, geometry && self.capturing, tx));
        rx.recv().unwrap_or_default()
    }

    pub(in crate::ge) fn profile_tick(&mut self) -> Option<f32> {
        let previous = match self.pending_profile.as_ref().map(Receiver::try_recv) {
            Some(Err(mpsc::TryRecvError::Empty)) => return None,
            Some(Ok(value)) => value,
            _ => None,
        };
        let (tx, rx) = mpsc::sync_channel(1);
        self.pending_profile = self.tx.try_send(Cmd::ProfileTick(tx)).ok().map(|_| rx);
        previous
    }

    pub(in crate::ge) fn readback_color(
        &mut self,
        fb_key: FbKey,
        pixels: &mut Vec<u32>,
        keep_gpu_valid: bool,
    ) -> bool {
        let owned = std::mem::take(pixels);
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        if self
            .tx
            .send(Cmd::ReadbackColor {
                fb_key,
                pixels: owned,
                keep_gpu_valid,
                reply: reply_tx,
            })
            .is_err()
        {
            return false;
        }
        let Ok((out, ok)) = reply_rx.recv() else {
            return false;
        };
        *pixels = out;
        if !keep_gpu_valid || !ok {
            self.ready_color.retain(|&(k, _)| k != fb_key);
        }
        ok
    }

    pub(in crate::ge) fn readback_depth(
        &mut self,
        z_key: ZKey,
        depth: &mut Vec<u16>,
        keep_gpu_valid: bool,
    ) -> bool {
        let owned = std::mem::take(depth);
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        if self
            .tx
            .send(Cmd::ReadbackDepth {
                z_key,
                depth: owned,
                keep_gpu_valid,
                reply: reply_tx,
            })
            .is_err()
        {
            return false;
        }
        let Ok((out, ok)) = reply_rx.recv() else {
            return false;
        };
        *depth = out;
        if !keep_gpu_valid || !ok {
            self.ready_depth.retain(|&(k, _)| k != z_key);
        }
        ok
    }
}

impl Drop for AsyncVulkan {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Shutdown);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn worker_loop(
    mut raster: VulkanRaster,
    rx: Receiver<Cmd>,
    recycle_tx: SyncSender<(Vec<QueuedTriangle>, Vec<Draw3DState>)>,
) {
    #[cfg(target_os = "android")]
    unsafe {
        extern "C" {
            fn setpriority(
                which: std::ffi::c_int,
                who: u32,
                prio: std::ffi::c_int,
            ) -> std::ffi::c_int;
            fn gettid() -> std::ffi::c_int;
        }
        let tid = gettid();
        if tid > 0 {
            let _ = setpriority(0, tid as u32, -2);
        }
    }

    while let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::Draw {
                scale,
                fb_key,
                z_key,
                mut tris,
                mut batches,
                textures,
            } => {
                let _ = raster.draw_packets(scale, fb_key, z_key, &tris, &batches, &textures);
                tris.clear();
                batches.clear();
                let _ = recycle_tx.try_send((tris, batches));
            }
            Cmd::DrawSync {
                scale,
                fb_key,
                z_key,
                tris,
                batches,
                textures,
                pixels,
                depth,
                reply,
            } => {
                let ok = raster.draw_packets_with_fallback(
                    scale, fb_key, z_key, &tris, &batches, &textures, &pixels, &depth,
                );
                let _ = reply.send((tris, batches, pixels, depth, ok));
            }
            Cmd::SetColorClear {
                fb_key,
                scale,
                color,
            } => raster.set_color_clear(fb_key, scale, color),
            Cmd::SetDepthClear {
                z_key,
                scale,
                depth,
            } => raster.set_depth_clear(z_key, scale, depth),
            Cmd::RetireImage(id) => raster.retire_image(id),
            Cmd::ClearTargets => raster.clear_targets(),
            Cmd::ClearColorTargets => raster.clear_color_targets(),
            Cmd::RetainColorTargets(keep) => {
                raster.retain_color_targets(|k| keep.contains(k));
            }
            Cmd::CaptureGeometry(enabled) => raster.capture_geometry(enabled),
            Cmd::GeometryPresenter(reply) => {
                let _ = reply.send(raster.geometry_presenter());
            }
            Cmd::TakeGeometryFrame(key, reply) => {
                let _ = reply.send(raster.take_geometry_frame(key));
            }
            Cmd::HasLoadingFrame(key, reply) => {
                let _ = reply.send(raster.has_loading_frame(key));
            }
            Cmd::FrameStatus(key, reply) => {
                let _ = reply.send(raster.frame_status(key));
            }
            Cmd::Inspect(key, reply) => {
                let _ = reply.send((raster.frame_status(key), raster.has_loading_frame(key)));
            }
            Cmd::PresentColor(key, geometry, reply) => {
                let frame = raster.present_color(key);
                let recorded = if geometry && frame.is_some() {
                    raster.take_geometry_frame(key)
                } else { None };
                let _ = reply.send((frame, recorded));
            }
            Cmd::ProfileTick(reply) => {
                let _ = reply.send(raster.profile_tick());
            }
            Cmd::ReadbackColor {
                fb_key,
                mut pixels,
                keep_gpu_valid,
                reply,
            } => {
                let ok = raster.readback_color(fb_key, &mut pixels, keep_gpu_valid);
                let _ = reply.send((pixels, ok));
            }
            Cmd::ReadbackDepth {
                z_key,
                mut depth,
                keep_gpu_valid,
                reply,
            } => {
                let ok = raster.readback_depth(z_key, &mut depth, keep_gpu_valid);
                let _ = reply.send((depth, ok));
            }
            Cmd::Shutdown => break,
        }
    }
    #[cfg(target_os = "android")]
    raster.save_cache();
}
