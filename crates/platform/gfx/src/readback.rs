//! Blocking GPU-to-CPU texture copies. Not on wasm32: a WebGPU buffer maps
//! only once the worker's event loop runs, so a blocking read there answers
//! an error ([`try_read_texture`]) instead of waiting.

use crate::context::GfxContext;

/// Copies one aspect of a 2D texture's base level to the CPU as tightly
/// packed rows of `bytes_per_pixel` bytes.
///
/// The texture needs `COPY_SRC`, and the format/aspect combination must be
/// copyable (wgpu validates that).
pub fn read_texture(
    ctx: &GfxContext,
    texture: &wgpu::Texture,
    aspect: wgpu::TextureAspect,
    bytes_per_pixel: u32,
    size: (u32, u32),
) -> Vec<u8> {
    try_read_texture(ctx, texture, aspect, bytes_per_pixel, size).expect("texture readback")
}

/// Propagate a failed device poll or buffer mapping to an interactive request.
pub fn try_read_texture(
    ctx: &GfxContext,
    texture: &wgpu::Texture,
    aspect: wgpu::TextureAspect,
    bytes_per_pixel: u32,
    size: (u32, u32),
) -> Result<Vec<u8>, String> {
    read_blocking(ctx, texture, aspect, bytes_per_pixel, size)
}

#[cfg(target_arch = "wasm32")]
fn read_blocking(
    _: &GfxContext,
    _: &wgpu::Texture,
    _: wgpu::TextureAspect,
    _: u32,
    _: (u32, u32),
) -> Result<Vec<u8>, String> {
    Err("a blocking texture readback is not available on wasm32".into())
}

#[cfg(not(target_arch = "wasm32"))]
fn read_blocking(
    ctx: &GfxContext,
    texture: &wgpu::Texture,
    aspect: wgpu::TextureAspect,
    bytes_per_pixel: u32,
    size: (u32, u32),
) -> Result<Vec<u8>, String> {
    let (w, h) = size;
    let unpadded = w * bytes_per_pixel;
    let padded = unpadded.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = crate::churn::create_buffer(&ctx.device, &wgpu::BufferDescriptor {
        label: Some("gfx readback"),
        size: u64::from(padded) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(h) },
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    ctx.queue.submit([enc.finish()]);
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
    let data = slice.get_mapped_range().map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity((unpadded * h) as usize);
    for row in data.chunks(padded as usize).take(h as usize) {
        out.extend_from_slice(&row[..unpadded as usize]);
    }
    Ok(out)
}

/// What a [`PipelinedReader`] answers with: the tightly packed rows, or
/// why there are none.
#[cfg(not(target_arch = "wasm32"))]
pub type PipelinedAnswer = Box<dyn FnOnce(Result<Vec<u8>, String>) + Send>;

/// A texture readback that never blocks the caller: the copy is queued
/// behind the work already submitted, the mapping requested at once, and a
/// worker thread waits for that one submission, strips the row padding and
/// calls the answer, so the render thread goes on to its next frame while
/// the GPU finishes the last (docs/extensions/game/vr-head-look.md, "The
/// eye stream"). A ring of [`Self::RING`] staging buffers is reused; a
/// request made with the ring full is answered with an error at once (a
/// live stream wants the newest frame, not a queue of old ones).
///
/// Answers come in request order, from the worker thread.
#[cfg(not(target_arch = "wasm32"))]
pub struct PipelinedReader {
    jobs: std::sync::mpsc::Sender<PipelinedJob>,
    free: std::sync::Arc<std::sync::Mutex<Vec<wgpu::Buffer>>>,
    in_flight: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

#[cfg(not(target_arch = "wasm32"))]
struct PipelinedJob {
    buffer: wgpu::Buffer,
    index: wgpu::SubmissionIndex,
    mapped: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    padded: usize,
    unpadded: usize,
    rows: usize,
    answer: PipelinedAnswer,
}

#[cfg(not(target_arch = "wasm32"))]
impl PipelinedReader {
    /// Reads in flight at once.
    pub const RING: usize = 3;

    /// Whether a new read would be dropped. Producers that prepare their own
    /// GPU copy sources can use this before submitting that work.
    pub fn is_full(&self) -> bool {
        self.in_flight.load(std::sync::atomic::Ordering::Acquire) >= Self::RING
    }

    pub fn new(device: wgpu::Device) -> Self {
        use std::sync::{Arc, Mutex, atomic::AtomicUsize, mpsc};
        let (jobs, inbox) = mpsc::channel::<PipelinedJob>();
        let free: Arc<Mutex<Vec<wgpu::Buffer>>> = Arc::default();
        let in_flight = Arc::new(AtomicUsize::new(0));
        let (pool, count) = (free.clone(), in_flight.clone());
        let _ = std::thread::Builder::new().name("gfx-readback".to_owned()).spawn(move || {
            for job in inbox {
                let result = finish(&device, job.index.clone(), &job);
                let PipelinedJob { buffer, answer, .. } = job;
                buffer.unmap();
                pool.lock().unwrap_or_else(|e| e.into_inner()).push(buffer);
                count.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                answer(result);
            }
        });
        Self { jobs, free, in_flight }
    }

    /// Queues the copy of `texture`'s base level behind everything
    /// submitted so far and returns; `answer` gets the rows later. With
    /// [`Self::RING`] reads still in flight it is answered with an error
    /// now.
    pub fn start(
        &self,
        ctx: &crate::context::GfxContext,
        texture: &wgpu::Texture,
        aspect: wgpu::TextureAspect,
        bytes_per_pixel: u32,
        size: (u32, u32),
        answer: PipelinedAnswer,
    ) {
        use std::sync::atomic::Ordering;
        if self.in_flight.fetch_add(1, Ordering::AcqRel) >= Self::RING {
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
            answer(Err("the readback ring is full".into()));
            return;
        }
        let (w, h) = size;
        let unpadded = w * bytes_per_pixel;
        let padded = unpadded.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let bytes = u64::from(padded) * u64::from(h);
        let buffer = self.staging(ctx, bytes);
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(h) },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let index = ctx.queue.submit([enc.finish()]);
        self.queue(buffer, index, padded as usize, unpadded as usize, h as usize, answer);
    }

    /// [`Self::start`] for a buffer (`COPY_SRC`) the caller's own pass
    /// wrote, `bytes` of it (a multiple of 4): the eye stream's NV12
    /// ([`crate::nv12::Nv12Pass`]) is read this way.
    pub fn start_buffer(&self, ctx: &crate::context::GfxContext, source: &wgpu::Buffer, bytes: u64, answer: PipelinedAnswer) {
        use std::sync::atomic::Ordering;
        if self.in_flight.fetch_add(1, Ordering::AcqRel) >= Self::RING {
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
            answer(Err("the readback ring is full".into()));
            return;
        }
        let buffer = self.staging(ctx, bytes);
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(source, 0, &buffer, 0, bytes);
        let index = ctx.queue.submit([enc.finish()]);
        self.queue(buffer, index, bytes as usize, bytes as usize, 1, answer);
    }

    /// A staging buffer of `bytes`, reused when one is free; buffers of
    /// another size (a size change) are dropped.
    fn staging(&self, ctx: &crate::context::GfxContext, bytes: u64) -> wgpu::Buffer {
        let mut free = self.free.lock().unwrap_or_else(|e| e.into_inner());
        let reused = free.iter().position(|b| b.size() == bytes).map(|at| free.swap_remove(at));
        free.retain(|b| b.size() == bytes);
        drop(free);
        reused.unwrap_or_else(|| {
            crate::churn::create_buffer(&ctx.device, &wgpu::BufferDescriptor {
                label: Some("gfx pipelined readback"),
                size: bytes,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            })
        })
    }

    /// Hands a submitted copy into `buffer` to the worker.
    fn queue(&self, buffer: wgpu::Buffer, index: wgpu::SubmissionIndex, padded: usize, unpadded: usize, rows: usize, answer: PipelinedAnswer) {
        use std::sync::atomic::Ordering;
        let (tx, mapped) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let job = PipelinedJob { buffer, index, mapped, padded, unpadded, rows, answer };
        if let Err(gone) = self.jobs.send(job) {
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
            (gone.0.answer)(Err("the readback worker is gone".into()));
        }
    }
}

/// Waits for `index` alone (not the submissions after it), then the
/// mapping, and copies the rows out.
#[cfg(not(target_arch = "wasm32"))]
fn finish(device: &wgpu::Device, index: wgpu::SubmissionIndex, job: &PipelinedJob) -> Result<Vec<u8>, String> {
    use std::time::{Duration, Instant};
    device
        .poll(wgpu::PollType::Wait { submission_index: Some(index), timeout: None })
        .map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match job.mapped.recv_timeout(Duration::from_millis(1)) {
            Ok(Ok(())) => break,
            Ok(Err(e)) => return Err(e.to_string()),
            Err(_) if Instant::now() > deadline => return Err("the readback mapping never completed".into()),
            Err(_) => {
                let _ = device.poll(wgpu::PollType::Poll);
            }
        }
    }
    let data = job.buffer.slice(..).get_mapped_range().map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(job.unpadded * job.rows);
    for row in data.chunks(job.padded).take(job.rows) {
        out.extend_from_slice(&row[..job.unpadded]);
    }
    Ok(out)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod pipelined_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    fn texture(ctx: &GfxContext, size: (u32, u32), fill: u8) -> wgpu::Texture {
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("pipelined test"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let rows = vec![fill; (size.0 * size.1 * 4) as usize];
        ctx.queue.write_texture(
            texture.as_image_copy(),
            &rows,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.0 * 4), rows_per_image: Some(size.1) },
            wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        );
        texture
    }

    /// A read answers later with the rows unpadded, in request order, and
    /// the call itself returns before the answer.
    #[test]
    fn a_pipelined_read_answers_from_the_worker_with_unpadded_rows_in_order() {
        let Ok(ctx) = GfxContext::headless() else { return };
        let reader = PipelinedReader::new(ctx.device.clone());
        // 5 px * 4 B = 20 B a row: padded to 256 in the staging buffer.
        let (tx, rx) = mpsc::channel();
        for fill in [1u8, 2, 3] {
            let t = texture(&ctx, (5, 3), fill);
            let tx = tx.clone();
            let caller = std::thread::current().id();
            reader.start(&ctx, &t, wgpu::TextureAspect::All, 4, (5, 3), Box::new(move |r| {
                assert_ne!(std::thread::current().id(), caller, "answered on the caller");
                tx.send((fill, r)).unwrap();
            }));
        }
        for fill in [1u8, 2, 3] {
            let (got, rows) = rx.recv_timeout(Duration::from_secs(10)).expect("answered");
            assert_eq!(got, fill);
            assert_eq!(rows.unwrap(), vec![fill; 60]);
        }
    }

    /// Reads past the ring are answered with an error and take no buffer.
    #[test]
    fn a_read_with_the_ring_full_is_answered_with_an_error() {
        let Ok(ctx) = GfxContext::headless() else { return };
        let reader = PipelinedReader::new(ctx.device.clone());
        assert!(!reader.is_full());
        reader.in_flight.store(PipelinedReader::RING, std::sync::atomic::Ordering::Relaxed);
        assert!(reader.is_full());
        let t = texture(&ctx, (4, 4), 9);
        let (tx, rx) = mpsc::channel();
        reader.start(&ctx, &t, wgpu::TextureAspect::All, 4, (4, 4), Box::new(move |r| tx.send(r).unwrap()));
        assert!(rx.try_recv().expect("answered at once").is_err());
    }
}
