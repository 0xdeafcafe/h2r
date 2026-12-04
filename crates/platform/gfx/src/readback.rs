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
/// worker thread watches every read in flight, strips the row padding and
/// hands the rows to an answer thread, so the render thread goes on to its
/// next frame while the GPU finishes the last (docs/extensions/game/vr-head-look.md,
/// "The eye stream").
///
/// Up to [`Self::RING`] reads are in flight at once, tracked by
/// [`crate::inflight::Ring`]. A request made with the ring full is answered
/// with an error at once (a live stream wants the newest frame, not a queue
/// of old ones). The worker does not wait on the oldest read alone: a read
/// whose mapping is ready is handed over without waiting for an older one,
/// and a read tagged with an older pose id than one already handed over is
/// answered with an error instead ([`Self::start_tagged`]). Answers run on
/// their own thread, so a slow answer (the eye stream's pack and encode
/// hand-off) never holds up the next mapping.
#[cfg(not(target_arch = "wasm32"))]
pub struct PipelinedReader {
    jobs: std::sync::mpsc::Sender<PipelinedJob>,
    free: std::sync::Arc<std::sync::Mutex<Vec<wgpu::Buffer>>>,
    ring: std::sync::Arc<std::sync::Mutex<crate::inflight::Ring<Settled>>>,
    answers: std::sync::mpsc::Sender<Task>,
    observer: Option<Observer>,
}

/// The stages of a read the GPU and the driver decide, for a tag (the eye
/// stream's pose id): when its submission finished on the GPU, and when
/// its buffer's map callback fired.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadStage {
    /// `Queue::on_submitted_work_done` for the read's submission (the
    /// draws before it in the queue included), seen on the worker's poll.
    GpuDone,
    /// The buffer's `map_async` callback fired.
    Mapped,
}

/// Told each [`ReadStage`] of every tagged read, on the readback worker.
#[cfg(not(target_arch = "wasm32"))]
pub type Observer = std::sync::Arc<dyn Fn(ReadStage, u64, std::time::Instant) + Send + Sync>;

/// A finished read: its rows (or why none) and who to tell.
#[cfg(not(target_arch = "wasm32"))]
type Settled = (Result<Vec<u8>, String>, PipelinedAnswer);

#[cfg(not(target_arch = "wasm32"))]
type Task = Box<dyn FnOnce() + Send>;

#[cfg(not(target_arch = "wasm32"))]
struct PipelinedJob {
    seq: u64,
    buffer: wgpu::Buffer,
    index: wgpu::SubmissionIndex,
    mapped: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    started: std::time::Instant,
    padded: usize,
    unpadded: usize,
    rows: usize,
    answer: PipelinedAnswer,
}

/// Hands the ring's verdicts to the answer thread: delivered rows as they
/// are, stale reads as an error.
#[cfg(not(target_arch = "wasm32"))]
fn settle(ring: &std::sync::Mutex<crate::inflight::Ring<Settled>>, answers: &std::sync::mpsc::Sender<Task>) {
    use crate::inflight::Verdict;
    let verdicts = ring.lock().unwrap_or_else(|e| e.into_inner()).drain();
    for verdict in verdicts {
        let task: Task = match verdict {
            Verdict::Deliver((rows, answer)) => Box::new(move || answer(rows)),
            Verdict::Stale((_, answer)) => Box::new(move || answer(Err("a newer picture was read first".into()))),
        };
        if let Err(gone) = answers.send(task) {
            (gone.0)();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl PipelinedReader {
    /// Reads in flight at once.
    pub const RING: usize = 3;

    /// Whether a new read would be dropped. Producers that prepare their own
    /// GPU copy sources can use this before submitting that work.
    pub fn is_full(&self) -> bool {
        self.ring.lock().unwrap_or_else(|e| e.into_inner()).is_full()
    }

    pub fn new(device: wgpu::Device) -> Self {
        use std::sync::{Arc, Mutex, mpsc};
        use std::time::Duration;
        let (jobs, inbox) = mpsc::channel::<PipelinedJob>();
        let (answers, answer_inbox) = mpsc::channel::<Task>();
        let free: Arc<Mutex<Vec<wgpu::Buffer>>> = Arc::default();
        let ring: Arc<Mutex<crate::inflight::Ring<Settled>>> = Arc::new(Mutex::new(crate::inflight::Ring::new(Self::RING)));
        let _ = std::thread::Builder::new().name("gfx-readback-answer".to_owned()).spawn(move || {
            for task in answer_inbox {
                task();
            }
        });
        let (pool, shared, out) = (free.clone(), ring.clone(), answers.clone());
        let _ = std::thread::Builder::new().name("gfx-readback".to_owned()).spawn(move || {
            let mut pending: Vec<PipelinedJob> = Vec::new();
            let mut closed = false;
            loop {
                if pending.is_empty() {
                    match inbox.recv() {
                        Ok(job) => pending.push(job),
                        Err(_) => break,
                    }
                }
                while let Ok(job) = inbox.try_recv() {
                    pending.push(job);
                }
                // Wait (briefly) for the oldest read's submission; the poll
                // runs every mapping callback that is due, so a younger read
                // that is ready is seen below without waiting for it.
                let oldest = pending[0].index.clone();
                let _ = device.poll(wgpu::PollType::Wait { submission_index: Some(oldest), timeout: Some(Duration::from_millis(2)) });
                let _ = device.poll(wgpu::PollType::Poll);
                let mut at = 0;
                while at < pending.len() {
                    let outcome = match pending[at].mapped.try_recv() {
                        Ok(Ok(())) => Some(copy_rows(&pending[at])),
                        Ok(Err(e)) => Some(Err(e.to_string())),
                        Err(mpsc::TryRecvError::Disconnected) => Some(Err("the readback mapping was dropped".into())),
                        Err(mpsc::TryRecvError::Empty) if pending[at].started.elapsed() > Duration::from_secs(5) => {
                            Some(Err("the readback mapping never completed".into()))
                        }
                        Err(mpsc::TryRecvError::Empty) => None,
                    };
                    let Some(result) = outcome else {
                        at += 1;
                        continue;
                    };
                    let PipelinedJob { seq, buffer, answer, .. } = pending.remove(at);
                    buffer.unmap();
                    pool.lock().unwrap_or_else(|e| e.into_inner()).push(buffer);
                    shared.lock().unwrap_or_else(|e| e.into_inner()).complete(seq, (result, answer));
                    settle(&shared, &out);
                }
                if !closed {
                    match inbox.recv_timeout(Duration::from_millis(1)) {
                        Ok(job) => pending.push(job),
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => closed = true,
                    }
                }
                if closed && pending.is_empty() {
                    break;
                }
            }
        });
        Self { jobs, free, ring, answers, observer: None }
    }

    /// Has `observer` told the [`ReadStage`]s of every tagged read (tag 0
    /// is not reported).
    pub fn set_observer(&mut self, observer: Observer) {
        self.observer = Some(observer);
    }

    /// Takes a place in the ring, or answers `answer` with an error now.
    fn admit(&self, tag: u64, answer: PipelinedAnswer) -> Option<(u64, PipelinedAnswer)> {
        let seq = self.ring.lock().unwrap_or_else(|e| e.into_inner()).admit(tag);
        match seq {
            Some(seq) => Some((seq, answer)),
            None => {
                answer(Err("the readback ring is full".into()));
                None
            }
        }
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
        self.start_tagged(ctx, texture, aspect, bytes_per_pixel, size, 0, answer);
    }

    /// [`Self::start`] for a read of the picture drawn from pose `tag`: when
    /// a read with a newer tag is handed over first, this one is answered
    /// with an error. Tag 0 is never stale.
    #[allow(clippy::too_many_arguments)]
    pub fn start_tagged(
        &self,
        ctx: &crate::context::GfxContext,
        texture: &wgpu::Texture,
        aspect: wgpu::TextureAspect,
        bytes_per_pixel: u32,
        size: (u32, u32),
        tag: u64,
        answer: PipelinedAnswer,
    ) {
        let Some((seq, answer)) = self.admit(tag, answer) else { return };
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
        self.queue(ctx, seq, tag, buffer, index, padded as usize, unpadded as usize, h as usize, answer);
    }

    /// [`Self::start`] for a buffer (`COPY_SRC`) the caller's own pass
    /// wrote, `bytes` of it (a multiple of 4): the eye stream's NV12
    /// ([`crate::nv12::Nv12Pass`]) is read this way.
    pub fn start_buffer(&self, ctx: &crate::context::GfxContext, source: &wgpu::Buffer, bytes: u64, answer: PipelinedAnswer) {
        self.start_buffer_tagged(ctx, source, bytes, 0, answer);
    }

    /// [`Self::start_buffer`] with a pose `tag` ([`Self::start_tagged`]).
    pub fn start_buffer_tagged(&self, ctx: &crate::context::GfxContext, source: &wgpu::Buffer, bytes: u64, tag: u64, answer: PipelinedAnswer) {
        let Some((seq, answer)) = self.admit(tag, answer) else { return };
        let buffer = self.staging(ctx, bytes);
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(source, 0, &buffer, 0, bytes);
        let index = ctx.queue.submit([enc.finish()]);
        self.queue(ctx, seq, tag, buffer, index, bytes as usize, bytes as usize, 1, answer);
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
    #[allow(clippy::too_many_arguments)]
    fn queue(&self, ctx: &crate::context::GfxContext, seq: u64, tag: u64, buffer: wgpu::Buffer, index: wgpu::SubmissionIndex, padded: usize, unpadded: usize, rows: usize, answer: PipelinedAnswer) {
        let (tx, mapped) = std::sync::mpsc::channel();
        let seen = self.observer.clone().filter(|_| tag != 0);
        if let Some(observer) = &seen {
            let observer = observer.clone();
            ctx.queue.on_submitted_work_done(move || observer(ReadStage::GpuDone, tag, std::time::Instant::now()));
        }
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            if let Some(observer) = &seen {
                observer(ReadStage::Mapped, tag, std::time::Instant::now());
            }
            let _ = tx.send(r);
        });
        let job = PipelinedJob { seq, buffer, index, mapped, started: std::time::Instant::now(), padded, unpadded, rows, answer };
        if let Err(gone) = self.jobs.send(job) {
            let job = gone.0;
            self.ring
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .complete(job.seq, (Err("the readback worker is gone".into()), job.answer));
            settle(&self.ring, &self.answers);
        }
    }
}

/// Copies the mapped rows out, without their padding.
#[cfg(not(target_arch = "wasm32"))]
fn copy_rows(job: &PipelinedJob) -> Result<Vec<u8>, String> {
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
    fn a_tagged_read_reports_gpu_done_then_mapped_to_its_observer() {
        let Ok(ctx) = GfxContext::headless() else { return };
        let mut reader = PipelinedReader::new(ctx.device.clone());
        let (seen, stages) = mpsc::channel();
        reader.set_observer(std::sync::Arc::new(move |stage, tag, _| {
            let _ = seen.send((stage, tag));
        }));
        let t = texture(&ctx, (4, 4), 1);
        let (tx, rx) = mpsc::channel();
        reader.start_tagged(&ctx, &t, wgpu::TextureAspect::All, 4, (4, 4), 7, Box::new(move |r| tx.send(r).unwrap()));
        reader.start(&ctx, &t, wgpu::TextureAspect::All, 4, (4, 4), Box::new(|_| {}));
        rx.recv_timeout(Duration::from_secs(10)).expect("answered").unwrap();
        let mut got: Vec<_> = (0..2).map(|_| stages.recv_timeout(Duration::from_secs(10)).expect("a stage")).collect();
        got.sort_by_key(|(stage, _)| *stage as u8);
        assert_eq!(got, vec![(ReadStage::GpuDone, 7), (ReadStage::Mapped, 7)]);
        assert!(stages.recv_timeout(Duration::from_millis(100)).is_err(), "untagged reads are not reported");
    }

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
        for _ in 0..PipelinedReader::RING {
            reader.ring.lock().unwrap().admit(0).expect("a place");
        }
        assert!(reader.is_full());
        let t = texture(&ctx, (4, 4), 9);
        let (tx, rx) = mpsc::channel();
        reader.start(&ctx, &t, wgpu::TextureAspect::All, 4, (4, 4), Box::new(move |r| tx.send(r).unwrap()));
        assert!(rx.try_recv().expect("answered at once").is_err());
    }

    /// A read tagged with an older pose than one handed over first is
    /// answered with an error; the newer one carries its rows.
    #[test]
    fn a_read_tagged_older_than_one_delivered_is_answered_stale() {
        let Ok(ctx) = GfxContext::headless() else { return };
        let reader = PipelinedReader::new(ctx.device.clone());
        let (tx, rx) = mpsc::channel();
        for (tag, fill) in [(9u64, 1u8), (5, 2)] {
            let t = texture(&ctx, (4, 4), fill);
            let tx = tx.clone();
            reader.start_tagged(&ctx, &t, wgpu::TextureAspect::All, 4, (4, 4), tag, Box::new(move |r| tx.send((tag, r)).unwrap()));
        }
        let first = rx.recv_timeout(Duration::from_secs(10)).expect("answered");
        let second = rx.recv_timeout(Duration::from_secs(10)).expect("answered");
        assert_eq!((first.0, first.1.unwrap()), (9, vec![1; 64]));
        assert_eq!(second.0, 5);
        assert!(second.1.is_err());
    }
}
