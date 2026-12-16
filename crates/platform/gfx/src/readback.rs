//! Blocking GPU-to-CPU texture copies. Not on wasm32: a WebGPU buffer maps
//! only once the worker's event loop runs, so a blocking read there answers
//! an error ([`try_read_texture`]) instead of waiting.

use crate::context::GfxContext;

/// Where a pipelined buffer read puts its rows instead of a `Vec`: the
/// caller's own destination (a video encoder's pool buffer), written on
/// the readback worker straight from the mapped bytes.
pub trait RowSink: Send {
    /// Takes the mapped bytes of a read of a picture of `size`. `true`:
    /// the rows are written, and the answer carries an empty `Vec`.
    /// `false`: the sink could not take them (a size it was not made
    /// for, no free buffer); the worker copies them to a `Vec` as if
    /// there were no sink.
    fn take(&mut self, mapped: &[u8], size: (u32, u32)) -> bool;

    /// The zero-copy path ([`PipelinedReader::start_surface`]): an
    /// IOSurface-backed NV12 (P010 at ten bits) picture of `size` at `depth` the GPU writes into
    /// directly, with no readback. `None` (the default) declines, and the
    /// rows come through [`Self::take`] as before. The sink keeps the
    /// surface alive until [`Self::written`] or [`Self::unwritten`].
    fn surface(&mut self, _size: (u32, u32), _depth: crate::nv12::Depth) -> Option<IoSurface> {
        None
    }

    /// The GPU finished writing the surface [`Self::surface`] gave: the
    /// picture is the caller's (the answer carries an empty `Vec`).
    /// `false` when the sink has no surface pending.
    fn written(&mut self) -> bool {
        false
    }

    /// The surface [`Self::surface`] gave was not written (its planes
    /// could not be wrapped, or the ring was full): the sink drops it.
    fn unwritten(&mut self) {}
}

/// An `IOSurfaceRef` a [`RowSink`] lends the GPU ([`RowSink::surface`]),
/// not retained by this handle: the sink holds the picture that owns it.
#[derive(Clone, Copy, Debug)]
pub struct IoSurface(pub std::ptr::NonNull<std::ffi::c_void>);

// SAFETY: an IOSurfaceRef is a thread-safe CoreFoundation object; the
// handle only carries the pointer from the sink to the render thread.
unsafe impl Send for IoSurface {}

/// Copies `rows` rows of `row_bytes` from `src` (rows `src_stride` apart)
/// to `dst` (rows `dst_stride` apart). Both strides are at least
/// `row_bytes`, and each slice holds its last row; the whole block is one
/// copy when both strides equal the row.
pub fn copy_strided(src: &[u8], src_stride: usize, dst: &mut [u8], dst_stride: usize, row_bytes: usize, rows: usize) -> Result<(), String> {
    if rows == 0 || row_bytes == 0 {
        return Ok(());
    }
    if src_stride < row_bytes || dst_stride < row_bytes {
        return Err(format!("a stride of {src_stride} or {dst_stride} is under the {row_bytes} byte row"));
    }
    let (src_need, dst_need) = ((rows - 1) * src_stride + row_bytes, (rows - 1) * dst_stride + row_bytes);
    if src.len() < src_need || dst.len() < dst_need {
        return Err(format!("{} source and {} destination bytes for {rows} rows of {row_bytes}", src.len(), dst.len()));
    }
    if src_stride == row_bytes && dst_stride == row_bytes {
        dst[..row_bytes * rows].copy_from_slice(&src[..row_bytes * rows]);
        return Ok(());
    }
    for row in 0..rows {
        dst[row * dst_stride..][..row_bytes].copy_from_slice(&src[row * src_stride..][..row_bytes]);
    }
    Ok(())
}

/// Writes a tightly packed NV12 picture of `size` (even sides: the luma
/// plane, then the interleaved chroma at half the rows) into two planes
/// whose rows are `luma_stride` and `chroma_stride` apart.
pub fn copy_nv12(mapped: &[u8], size: (u32, u32), luma: &mut [u8], luma_stride: usize, chroma: &mut [u8], chroma_stride: usize) -> Result<(), String> {
    let (w, h) = (size.0 as usize, size.1 as usize);
    if w == 0 || h == 0 || w % 2 != 0 || h % 2 != 0 {
        return Err(format!("NV12 of {w}x{h}"));
    }
    if mapped.len() < w * h * 3 / 2 {
        return Err(format!("{} NV12 bytes for {w}x{h}", mapped.len()));
    }
    let (y, uv) = mapped.split_at(w * h);
    copy_strided(y, w, luma, luma_stride, w, h)?;
    copy_strided(uv, w, chroma, chroma_stride, w, h / 2)
}

/// [`copy_nv12`] for a P010 picture: two bytes a sample, so each row is
/// twice as long and the chroma plane has the same number of rows.
pub fn copy_p010(mapped: &[u8], size: (u32, u32), luma: &mut [u8], luma_stride: usize, chroma: &mut [u8], chroma_stride: usize) -> Result<(), String> {
    let (w, h) = (size.0 as usize, size.1 as usize);
    if w == 0 || h == 0 || w % 2 != 0 || h % 2 != 0 {
        return Err(format!("P010 of {w}x{h}"));
    }
    if mapped.len() < w * h * 3 {
        return Err(format!("{} P010 bytes for {w}x{h}", mapped.len()));
    }
    let (y, uv) = mapped.split_at(w * h * 2);
    copy_strided(y, w * 2, luma, luma_stride, w * 2, h)?;
    copy_strided(uv, w * 2, chroma, chroma_stride, w * 2, h / 2)
}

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
    read_blocking(ctx, texture, aspect, bytes_per_pixel, size, 0).map(|(rows, _)| rows)
}

/// Where a blocking readback's time went, in microseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadTiming {
    /// Making the buffer, encoding the copy and `queue.submit`.
    pub submit_us: u32,
    /// From asking for the mapping until the GPU answered.
    pub wait_us: u32,
    /// Copying the rows out of the mapping.
    pub copy_us: u32,
}

/// [`try_read_texture`] with where its time went: a reader that runs slow
/// (`render.picture.status`) says whether the submit, the GPU or the copy
/// held it.
pub fn try_read_texture_timed(
    ctx: &GfxContext,
    texture: &wgpu::Texture,
    aspect: wgpu::TextureAspect,
    bytes_per_pixel: u32,
    size: (u32, u32),
) -> Result<(Vec<u8>, ReadTiming), String> {
    read_blocking(ctx, texture, aspect, bytes_per_pixel, size, 0)
}

/// [`try_read_texture`] of array layer `layer` of the base level (a cube's
/// face, `0..6`).
pub fn try_read_texture_layer(
    ctx: &GfxContext,
    texture: &wgpu::Texture,
    aspect: wgpu::TextureAspect,
    bytes_per_pixel: u32,
    size: (u32, u32),
    layer: u32,
) -> Result<Vec<u8>, String> {
    read_blocking(ctx, texture, aspect, bytes_per_pixel, size, layer).map(|(rows, _)| rows)
}

#[cfg(target_arch = "wasm32")]
fn read_blocking(
    _: &GfxContext,
    _: &wgpu::Texture,
    _: wgpu::TextureAspect,
    _: u32,
    _: (u32, u32),
    _: u32,
) -> Result<(Vec<u8>, ReadTiming), String> {
    Err("a blocking texture readback is not available on wasm32".into())
}

#[cfg(not(target_arch = "wasm32"))]
fn read_blocking(
    ctx: &GfxContext,
    texture: &wgpu::Texture,
    aspect: wgpu::TextureAspect,
    bytes_per_pixel: u32,
    size: (u32, u32),
    layer: u32,
) -> Result<(Vec<u8>, ReadTiming), String> {
    let started = timeline::host_clock::Instant::now();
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
        wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: layer }, aspect },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(h) },
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    ctx.queue.submit([enc.finish()]);
    let submitted = timeline::host_clock::Instant::now();
    let slice = buffer.slice(..);
    let (tx, mapped) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    wait_for_callback(&ctx.device, &mapped, None)?.map_err(|e| e.to_string())?;
    let mapped_at = timeline::host_clock::Instant::now();
    let data = slice.get_mapped_range().map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity((unpadded * h) as usize);
    for row in data.chunks(padded as usize).take(h as usize) {
        out.extend_from_slice(&row[..unpadded as usize]);
    }
    let us = |d: std::time::Duration| u32::try_from(d.as_micros()).unwrap_or(u32::MAX);
    let timing = ReadTiming {
        submit_us: us(submitted.saturating_duration_since(started)),
        wait_us: us(mapped_at.saturating_duration_since(submitted)),
        copy_us: us(timeline::host_clock::Instant::now().saturating_duration_since(mapped_at)),
    };
    Ok((out, timing))
}

/// Waits for `done`, the channel a map or submitted-work-done callback
/// sends on, by looking at the device ([`wgpu::PollType::Poll`]) once a
/// millisecond, never by waiting inside wgpu; `None` waits for as long as
/// it takes. A device lost on the way is the error.
///
/// `device.poll` with [`wgpu::PollType::Wait`] holds the device's resource
/// lock (wgpu-core's snatch lock, to read) for the whole GPU wait, and a
/// surface present takes that lock to write. A thread waiting on the GPU
/// there keeps the render thread's present, and every submit and poll
/// queued behind it, waiting until the GPU has finished everything
/// submitted before its own work (docs/platform/gfx/graphics.md, "Waiting on
/// the GPU").
#[cfg(not(target_arch = "wasm32"))]
pub fn wait_for_callback<T>(
    device: &wgpu::Device,
    done: &std::sync::mpsc::Receiver<T>,
    timeout: Option<std::time::Duration>,
) -> Result<T, String> {
    wait_polling(|| device.poll(wgpu::PollType::Poll).map(drop).map_err(|e| e.to_string()), done, timeout)
}

/// [`wait_for_callback`] with the device's look as `poll`.
#[cfg(not(target_arch = "wasm32"))]
fn wait_polling<T>(
    mut poll: impl FnMut() -> Result<(), String>,
    done: &std::sync::mpsc::Receiver<T>,
    timeout: Option<std::time::Duration>,
) -> Result<T, String> {
    use std::sync::mpsc::RecvTimeoutError;
    const LOOK: std::time::Duration = std::time::Duration::from_millis(1);
    let until = timeout.map(|t| timeline::host_clock::Instant::now() + t);
    loop {
        poll()?;
        match done.recv_timeout(LOOK) {
            Ok(value) => return Ok(value),
            Err(RecvTimeoutError::Disconnected) => return Err("the GPU callback was dropped unanswered".into()),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if until.is_some_and(|until| timeline::host_clock::Instant::now() >= until) {
            return Err(format!("the GPU had not finished after {} ms", timeout.unwrap_or_default().as_millis()));
        }
    }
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
pub type Observer = std::sync::Arc<dyn Fn(ReadStage, u64, timeline::host_clock::Instant) + Send + Sync>;

/// A finished read: its rows (or why none) and who to tell.
#[cfg(not(target_arch = "wasm32"))]
type Settled = (Result<Vec<u8>, String>, PipelinedAnswer);

#[cfg(not(target_arch = "wasm32"))]
type Task = Box<dyn FnOnce() + Send>;

#[cfg(not(target_arch = "wasm32"))]
struct PipelinedJob {
    seq: u64,
    /// The staging buffer the read maps; `None` for a surface the GPU
    /// wrote directly ([`PipelinedReader::start_surface`]), done when its
    /// submission is.
    buffer: Option<wgpu::Buffer>,
    mapped: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    started: timeline::host_clock::Instant,
    padded: usize,
    unpadded: usize,
    rows: usize,
    /// The destination of the rows, and the size they are a picture of.
    sink: Option<(Box<dyn RowSink>, (u32, u32))>,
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
        // Both threads stand between the GPU and the eye stream's encoder:
        // they run at the game's own top priority (`background::raise_current`).
        let _ = std::thread::Builder::new().name("gfx-readback-answer".to_owned()).spawn(move || {
            background::raise_current();
            for task in answer_inbox {
                task();
            }
        });
        let (pool, shared, out) = (free.clone(), ring.clone(), answers.clone());
        let _ = std::thread::Builder::new().name("gfx-readback".to_owned()).spawn(move || {
            background::raise_current();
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
                // Run every mapping callback that is due; the 1 ms inbox wait
                // below paces the loop. No wait on a submission index: with
                // another thread submitting at the same moment wgpu-core 30
                // can see an empty queue under a stale fence and assert
                // (device/resource.rs, "If the queue is empty, the current
                // submission index ... should be at least the wait submission
                // index"), and that panic ended this thread: no frame reached
                // the eye stream's encoder again ("no unit from the encoder
                // for 3 s" on loop). A panic in the poll is caught and logged
                // so the worker outlives it.
                poll_quietly(&device);
                let mut at = 0;
                while at < pending.len() {
                    let outcome = match pending[at].mapped.try_recv() {
                        Ok(Ok(())) if pending[at].buffer.is_none() => Some(surface_written(&mut pending[at])),
                        Ok(Ok(())) => Some(copy_rows(&mut pending[at])),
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
                    if let Some(buffer) = buffer {
                        buffer.unmap();
                        pool.lock().unwrap_or_else(|e| e.into_inner()).push(buffer);
                    }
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
        ctx.queue.submit([enc.finish()]);
        self.queue(ctx, seq, tag, buffer, padded as usize, unpadded as usize, h as usize, None, answer);
    }

    /// [`Self::start`] for a buffer (`COPY_SRC`) the caller's own pass
    /// wrote, `bytes` of it (a multiple of 4): the eye stream's NV12
    /// ([`crate::nv12::Nv12Pass`]) is read this way.
    pub fn start_buffer(&self, ctx: &crate::context::GfxContext, source: &wgpu::Buffer, bytes: u64, answer: PipelinedAnswer) {
        self.start_buffer_tagged(ctx, source, bytes, 0, answer);
    }

    /// [`Self::start_buffer`] with a pose `tag` ([`Self::start_tagged`]).
    pub fn start_buffer_tagged(&self, ctx: &crate::context::GfxContext, source: &wgpu::Buffer, bytes: u64, tag: u64, answer: PipelinedAnswer) {
        self.start_buffer_into(ctx, source, bytes, tag, None, answer);
    }

    /// [`Self::start_buffer_tagged`] with the rows written by `sink` (and
    /// the `size` of the picture they are) on the worker, straight from
    /// the mapped bytes, when it takes them: the answer then carries an
    /// empty `Vec`. A sink that declines leaves the rows in the `Vec`.
    pub fn start_buffer_into(
        &self,
        ctx: &crate::context::GfxContext,
        source: &wgpu::Buffer,
        bytes: u64,
        tag: u64,
        sink: Option<(Box<dyn RowSink>, (u32, u32))>,
        answer: PipelinedAnswer,
    ) {
        let Some((seq, answer)) = self.admit(tag, answer) else { return };
        let buffer = self.staging(ctx, bytes);
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(source, 0, &buffer, 0, bytes);
        ctx.queue.submit([enc.finish()]);
        self.queue(ctx, seq, tag, buffer, bytes as usize, bytes as usize, 1, sink, answer);
    }

    /// The zero-copy read: the caller has already submitted the GPU work
    /// that writes `sink`'s surface ([`RowSink::surface`]), so there is
    /// nothing to copy or map. The read is done when that submission is:
    /// the worker then calls [`RowSink::written`] and answers an empty
    /// `Vec` (an error if the sink had no surface pending). It takes a
    /// place in the ring and keeps the tag order as a mapped read does;
    /// its [`ReadStage::Mapped`] is reported with its
    /// [`ReadStage::GpuDone`]. With the ring full the sink is told
    /// [`RowSink::unwritten`] and `answer` gets an error now.
    pub fn start_surface(&self, ctx: &crate::context::GfxContext, tag: u64, mut sink: Box<dyn RowSink>, answer: PipelinedAnswer) {
        let Some((seq, answer)) = self.admit(tag, answer) else {
            sink.unwritten();
            return;
        };
        let (tx, done) = std::sync::mpsc::channel();
        let seen = self.observer.clone().filter(|_| tag != 0);
        ctx.queue.on_submitted_work_done(move || {
            if let Some(observer) = &seen {
                let now = timeline::host_clock::Instant::now();
                observer(ReadStage::GpuDone, tag, now);
                observer(ReadStage::Mapped, tag, now);
            }
            let _ = tx.send(Ok(()));
        });
        let job = PipelinedJob {
            seq,
            buffer: None,
            mapped: done,
            started: timeline::host_clock::Instant::now(),
            padded: 0,
            unpadded: 0,
            rows: 0,
            sink: Some((sink, (0, 0))),
            answer,
        };
        self.send_job(job);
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
    fn queue(&self, ctx: &crate::context::GfxContext, seq: u64, tag: u64, buffer: wgpu::Buffer, padded: usize, unpadded: usize, rows: usize, sink: Option<(Box<dyn RowSink>, (u32, u32))>, answer: PipelinedAnswer) {
        let (tx, mapped) = std::sync::mpsc::channel();
        let seen = self.observer.clone().filter(|_| tag != 0);
        if let Some(observer) = &seen {
            let observer = observer.clone();
            ctx.queue.on_submitted_work_done(move || observer(ReadStage::GpuDone, tag, timeline::host_clock::Instant::now()));
        }
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            if let Some(observer) = &seen {
                observer(ReadStage::Mapped, tag, timeline::host_clock::Instant::now());
            }
            let _ = tx.send(r);
        });
        let job = PipelinedJob { seq, buffer: Some(buffer), mapped, started: timeline::host_clock::Instant::now(), padded, unpadded, rows, sink, answer };
        self.send_job(job);
    }

    /// Hands `job` to the worker, or answers it now when the worker is gone.
    fn send_job(&self, job: PipelinedJob) {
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

/// A surface read's submission finished: the sink keeps its picture.
#[cfg(not(target_arch = "wasm32"))]
fn surface_written(job: &mut PipelinedJob) -> Result<Vec<u8>, String> {
    match job.sink.take() {
        Some((mut sink, _)) => match sink.written() {
            true => Ok(Vec::new()),
            false => Err("the surface's sink had no picture pending".into()),
        },
        None => Err("a surface read with no sink".into()),
    }
}

/// Copies the mapped rows out, without their padding.
#[cfg(not(target_arch = "wasm32"))]
fn copy_rows(job: &mut PipelinedJob) -> Result<Vec<u8>, String> {
    let buffer = job.buffer.as_ref().ok_or("a surface read has no buffer to map")?;
    let data = buffer.slice(..).get_mapped_range().map_err(|e| e.to_string())?;
    Ok(deliver(&data, job.padded, job.unpadded, job.rows, job.sink.take()))
}

/// The mapped bytes as the answer's rows: handed to the sink when it takes
/// them (an empty `Vec`), else copied out without their padding.
#[cfg(not(target_arch = "wasm32"))]
fn deliver(data: &[u8], padded: usize, unpadded: usize, rows: usize, sink: Option<(Box<dyn RowSink>, (u32, u32))>) -> Vec<u8> {
    if let Some((mut sink, size)) = sink
        && sink.take(data, size)
    {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(unpadded * rows);
    for row in data.chunks(padded).take(rows) {
        out.extend_from_slice(&row[..unpadded]);
    }
    out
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

    /// Both reads carry their rows when the second is asked with a lower
    /// pose id: the ids started again.
    #[test]
    fn a_lower_tag_asked_after_a_higher_one_starts_a_new_run_and_is_delivered() {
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
        // A later read with a lower pose id is a new run of ids (a
        // reconnect, a replay, a posed rig), not an older picture
        // (`inflight::Ring::admit`).
        assert_eq!((second.0, second.1.unwrap()), (5, vec![2; 64]));
    }

    struct Landing {
        seen: std::sync::Arc<std::sync::Mutex<Vec<(usize, (u32, u32))>>>,
        accept: bool,
    }

    impl RowSink for Landing {
        fn take(&mut self, mapped: &[u8], size: (u32, u32)) -> bool {
            self.seen.lock().unwrap().push((mapped.len(), size));
            self.accept
        }
    }

    /// A sink that takes the mapped bytes leaves the answer empty and sees
    /// the whole read; one that declines leaves the rows in the `Vec`.
    #[test]
    fn a_sink_takes_the_mapped_bytes_or_the_rows_stay_in_the_vec() {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let data: Vec<u8> = (0..24).collect();
        let sink = |accept| Some((Box::new(Landing { seen: seen.clone(), accept }) as Box<dyn RowSink>, (4, 4)));
        assert!(deliver(&data, 24, 24, 1, sink(true)).is_empty());
        assert_eq!(deliver(&data, 24, 24, 1, sink(false)), data);
        assert_eq!(deliver(&data, 24, 24, 1, None), data);
        assert_eq!(*seen.lock().unwrap(), vec![(24, (4, 4)), (24, (4, 4))]);
    }

    /// A surface sink: counts its `written` and `unwritten` calls; `pending`
    /// is whether it lent a surface.
    struct Surface {
        calls: std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>,
        pending: bool,
    }

    impl RowSink for Surface {
        fn take(&mut self, _: &[u8], _: (u32, u32)) -> bool {
            false
        }

        fn written(&mut self) -> bool {
            self.calls.lock().unwrap().push("written");
            std::mem::take(&mut self.pending)
        }

        fn unwritten(&mut self) {
            self.calls.lock().unwrap().push("unwritten");
            self.pending = false;
        }
    }

    /// The zero-copy read answers an empty `Vec` once its submission is
    /// done, reports the GPU and map stages together, and keeps the ring's
    /// tag order; a sink with nothing pending answers an error; a full
    /// ring tells the sink its surface went unwritten.
    #[test]
    fn a_surface_read_answers_empty_when_its_submission_is_done() {
        let Ok(ctx) = GfxContext::headless() else { return };
        let mut reader = PipelinedReader::new(ctx.device.clone());
        let (seen, stages) = mpsc::channel();
        reader.set_observer(std::sync::Arc::new(move |stage, tag, _| {
            let _ = seen.send((stage, tag));
        }));
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = |pending| Box::new(Surface { calls: calls.clone(), pending }) as Box<dyn RowSink>;
        // Some work for the submission to finish.
        let t = texture(&ctx, (4, 4), 3);
        let (tx, rx) = mpsc::channel();
        let answer = |tx: mpsc::Sender<Result<Vec<u8>, String>>| -> PipelinedAnswer { Box::new(move |r| tx.send(r).unwrap()) };
        reader.start_surface(&ctx, 9, sink(true), answer(tx.clone()));
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).expect("answered"), Ok(Vec::new()));
        let mut got: Vec<_> = (0..2).map(|_| stages.recv_timeout(Duration::from_secs(10)).expect("a stage")).collect();
        got.sort_by_key(|(stage, _)| *stage as u8);
        assert_eq!(got, vec![(ReadStage::GpuDone, 9), (ReadStage::Mapped, 9)]);
        reader.start_surface(&ctx, 10, sink(false), answer(tx.clone()));
        assert!(rx.recv_timeout(Duration::from_secs(10)).expect("answered").is_err(), "nothing pending is an error");
        assert_eq!(*calls.lock().unwrap(), vec!["written", "written"]);
        // A mapped read and a surface read share the ring and its order.
        reader.start_tagged(&ctx, &t, wgpu::TextureAspect::All, 4, (4, 4), 11, answer(tx.clone()));
        reader.start_surface(&ctx, 12, sink(true), answer(tx.clone()));
        let answers: Vec<_> = (0..2).map(|_| rx.recv_timeout(Duration::from_secs(10)).expect("answered")).collect();
        assert!(answers.iter().filter(|a| a.as_ref().is_ok_and(Vec::is_empty)).count() == 1, "{answers:?}");
        // Fill the ring with reads that never finish their map: none here,
        // so fill it by admitting directly, then a surface read is refused.
        for tag in 20..20 + PipelinedReader::RING as u64 {
            let _ = reader.ring.lock().unwrap().admit(tag);
        }
        calls.lock().unwrap().clear();
        reader.start_surface(&ctx, 30, sink(true), answer(tx));
        assert!(rx.recv_timeout(Duration::from_secs(1)).expect("answered now").is_err());
        assert_eq!(*calls.lock().unwrap(), vec!["unwritten"]);
    }

    /// Padded rows lose their padding when no sink takes them.
    #[test]
    fn rows_without_a_sink_lose_their_padding() {
        assert_eq!(deliver(&[1, 2, 9, 9, 3, 4, 9, 9], 4, 2, 2, None), vec![1, 2, 3, 4]);
    }

    /// Rows go to a destination with a wider stride, leaving its padding
    /// alone; equal strides are one block copy; a short slice is an error.
    #[test]
    fn rows_copy_between_strides() {
        let src = [1u8, 2, 3, 4, 5, 6];
        let mut wide = [0u8; 10];
        copy_strided(&src, 3, &mut wide, 5, 3, 2).unwrap();
        assert_eq!(wide, [1, 2, 3, 0, 0, 4, 5, 6, 0, 0]);
        let mut tight = [0u8; 6];
        copy_strided(&src, 3, &mut tight, 3, 3, 2).unwrap();
        assert_eq!(tight, src);
        let mut short = [0u8; 7];
        assert!(copy_strided(&src, 3, &mut short, 5, 3, 2).is_err());
        assert!(copy_strided(&src, 2, &mut tight, 3, 3, 2).is_err());
    }

    /// An NV12 picture lands in its two planes at their own strides.
    #[test]
    fn nv12_lands_in_planes_with_their_strides() {
        let mapped: Vec<u8> = (1..=12).collect(); // 4x2: luma 8, chroma 4
        let (mut luma, mut chroma) = ([0u8; 12], [0u8; 6]);
        copy_nv12(&mapped, (4, 2), &mut luma, 6, &mut chroma, 6).unwrap();
        assert_eq!(luma, [1, 2, 3, 4, 0, 0, 5, 6, 7, 8, 0, 0]);
        assert_eq!(chroma, [9, 10, 11, 12, 0, 0]);
        assert!(copy_nv12(&mapped[..11], (4, 2), &mut luma, 6, &mut chroma, 6).is_err());
        assert!(copy_nv12(&mapped, (3, 2), &mut luma, 6, &mut chroma, 6).is_err());
    }

    /// A P010 picture (two bytes a sample) lands the same way, rows twice as long.
    #[test]
    fn p010_lands_in_planes_with_their_strides() {
        let mapped: Vec<u8> = (1..=24).collect(); // 4x2: luma 16 bytes, chroma 8
        let (mut luma, mut chroma) = ([0u8; 20], [0u8; 10]);
        copy_p010(&mapped, (4, 2), &mut luma, 10, &mut chroma, 10).unwrap();
        assert_eq!(luma, [1, 2, 3, 4, 5, 6, 7, 8, 0, 0, 9, 10, 11, 12, 13, 14, 15, 16, 0, 0]);
        assert_eq!(chroma, [17, 18, 19, 20, 21, 22, 23, 24, 0, 0]);
        assert!(copy_p010(&mapped[..23], (4, 2), &mut luma, 10, &mut chroma, 10).is_err());
    }

    /// The wait looks at the device until the callback has sent, then
    /// answers what it sent: no wait inside wgpu.
    #[test]
    fn a_callback_wait_looks_until_the_callback_sends() {
        let (tx, done) = mpsc::channel();
        let mut looks = 0;
        let mut tx = Some(tx);
        let got = wait_polling(
            || {
                looks += 1;
                // The third look runs the callback, as a poll would.
                if looks == 3 {
                    tx.take().unwrap().send(7).unwrap();
                }
                Ok(())
            },
            &done,
            None,
        );
        assert_eq!(got, Ok(7));
        assert_eq!(looks, 3);
    }

    /// A callback that never comes is given up at the timeout, a dropped
    /// one at once, and a failed look (a lost device) is the error.
    #[test]
    fn a_callback_wait_ends_at_its_timeout_a_drop_or_a_failed_look() {
        let (_tx, done) = mpsc::channel::<()>();
        let start = timeline::host_clock::Instant::now();
        assert!(wait_polling(|| Ok(()), &done, Some(Duration::from_millis(20))).is_err());
        assert!(start.elapsed() >= Duration::from_millis(20));
        let (tx, done) = mpsc::channel::<()>();
        drop(tx);
        assert!(wait_polling(|| Ok(()), &done, None).unwrap_err().contains("dropped"));
        let (_tx, done) = mpsc::channel::<()>();
        assert_eq!(wait_polling(|| Err("lost".into()), &done, None), Err("lost".into()));
    }

    /// The blocking read still lands its rows, waiting through the helper.
    #[test]
    fn a_blocking_read_lands_its_rows() {
        let Ok(ctx) = GfxContext::headless() else { return };
        let tex = texture(&ctx, (3, 2), 0x5a);
        assert_eq!(try_read_texture(&ctx, &tex, wgpu::TextureAspect::All, 4, (3, 2)).unwrap(), vec![0x5a; 24]);
    }
}

/// One non-blocking `device.poll` that a panic inside wgpu cannot take the
/// readback worker down with: it is logged (the first, then every 1000th)
/// and the loop goes on.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn poll_quietly(device: &wgpu::Device) {
    static PANICS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let polled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| device.poll(wgpu::PollType::Poll)));
    if polled.is_err() {
        let n = PANICS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if n % 1000 == 0 {
            eprintln!("gfx readback: a device poll panicked ({} so far); the worker carries on", n + 1);
        }
    }
}
