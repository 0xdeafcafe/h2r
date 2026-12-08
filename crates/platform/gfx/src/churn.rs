//! Counters of per-frame GPU allocation churn, for tests, benches and the
//! memory probes.
//!
//! [`Churn`] is kept per thread: the render thread (or a test driving a
//! backend directly) sees only its own work, so tests running side by side
//! do not disturb each other's numbers. Read them with [`snapshot`] and
//! subtract two snapshots for a frame's share.
//!
//! [`totals`] are the whole process's, never reset, and are the memory
//! watchdog's `gfx.churn_*` probes (`host.memory`, `host.memory.gpu`):
//! read twice, the difference over the time between is the creation rate.
//! A path that makes its resources through [`create_buffer`],
//! [`create_buffer_init`], [`create_texture`] and [`create_bind_group`]
//! shows there; a settled frame adds nothing
//! (docs/engine/native-render/lighting/dynamic-gpu-memory.md).

use std::cell::Cell;
use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering};

/// What was allocated on this thread so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Churn {
    /// GPU buffers created by `gfx`:
    /// rings, persistent vertex and index buffers, staging chunks, count
    /// and read-back buffers.
    pub buffers_created: u64,
    /// Staging buffers wgpu made for a `queue.write_buffer` or
    /// `write_buffer_with` from `gfx` (each is a GPU buffer created and
    /// freed by wgpu).
    pub queue_writes: u64,
    /// Staging chunks reused from a pool instead of created.
    pub staging_reused: u64,
    /// Buffers reused from a pool instead of created (persistent vertex and
    /// index buffers).
    pub buffers_reused: u64,
    /// Render passes of counted draws that wrote nothing, left out.
    pub idle_counted_skipped: u64,
}

impl std::ops::Sub for Churn {
    type Output = Churn;
    fn sub(self, o: Churn) -> Churn {
        Churn {
            buffers_created: self.buffers_created - o.buffers_created,
            queue_writes: self.queue_writes - o.queue_writes,
            staging_reused: self.staging_reused - o.staging_reused,
            buffers_reused: self.buffers_reused - o.buffers_reused,
            idle_counted_skipped: self.idle_counted_skipped - o.idle_counted_skipped,
        }
    }
}

thread_local! {
    static CHURN: Cell<Churn> = const { Cell::new(Churn {
        buffers_created: 0,
        queue_writes: 0,
        staging_reused: 0,
        buffers_reused: 0,
        idle_counted_skipped: 0,
    }) };
}

fn bump(f: impl FnOnce(&mut Churn)) {
    CHURN.with(|c| {
        let mut v = c.get();
        f(&mut v);
        c.set(v);
    });
}

/// This thread's counters so far.
pub fn snapshot() -> Churn {
    CHURN.with(Cell::get)
}

/// The whole process's creations so far, on every thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub buffers: u64,
    /// Bytes of the buffers made through [`create_buffer`] and
    /// [`create_buffer_init`] (a ring's buffers count in `buffers` alone).
    pub buffer_bytes: u64,
    pub textures: u64,
    /// Bytes of the textures' top level times their layers (or depth) and
    /// samples.
    pub texture_bytes: u64,
    pub bind_groups: u64,
}

static BUFFERS: AtomicU64 = AtomicU64::new(0);
static BUFFER_BYTES: AtomicU64 = AtomicU64::new(0);
static TEXTURES: AtomicU64 = AtomicU64::new(0);
static TEXTURE_BYTES: AtomicU64 = AtomicU64::new(0);
static BIND_GROUPS: AtomicU64 = AtomicU64::new(0);
static PROBES: Once = Once::new();

/// The probe names [`totals`] is read under in the memory watchdog, in
/// [`Totals`]' order.
pub const PROBE_NAMES: [&str; 5] = [
    "gfx.churn_buffers",
    "gfx.churn_buffer_bytes",
    "gfx.churn_textures",
    "gfx.churn_texture_bytes",
    "gfx.churn_bind_groups",
];

/// Registers the `gfx.churn_*` probes, once.
fn register() {
    PROBES.call_once(|| {
        let counters: [&'static AtomicU64; 5] = [&BUFFERS, &BUFFER_BYTES, &TEXTURES, &TEXTURE_BYTES, &BIND_GROUPS];
        for (name, counter) in PROBE_NAMES.into_iter().zip(counters) {
            mem_watch::register_probe(name, move || counter.load(Ordering::Relaxed));
        }
    });
}

fn add(counter: &AtomicU64, n: u64) {
    register();
    counter.fetch_add(n, Ordering::Relaxed);
}

/// The process's creations so far.
pub fn totals() -> Totals {
    Totals {
        buffers: BUFFERS.load(Ordering::Relaxed),
        buffer_bytes: BUFFER_BYTES.load(Ordering::Relaxed),
        textures: TEXTURES.load(Ordering::Relaxed),
        texture_bytes: TEXTURE_BYTES.load(Ordering::Relaxed),
        bind_groups: BIND_GROUPS.load(Ordering::Relaxed),
    }
}

/// Counts a GPU buffer created.
pub fn buffer_created() {
    timeline::native::resource(timeline::native::Metric::Buffers, 1);
    add(&BUFFERS, 1);
    bump(|c| c.buffers_created += 1);
}

/// Counts a queue write (a wgpu staging buffer), here and in the frame
/// stats (`queue_writes`).
pub fn queue_write() {
    bump(|c| c.queue_writes += 1);
    timeline::phase::count(timeline::phase::Counter::QueueWrites, 1);
}

/// Counts a render or compute pass begun, in the frame stats (`passes`).
pub fn pass() {
    timeline::phase::count(timeline::phase::Counter::Passes, 1);
}

/// [`pass`], one that is side work (`pass_side`).
pub fn side_pass() {
    pass();
    timeline::phase::count(timeline::phase::Counter::PassSide, 1);
}

/// `n` of the passes counted are a visibility test's (`pass_counted`).
pub fn counted_passes(n: u64) {
    timeline::phase::count(timeline::phase::Counter::PassCounted, n);
}

/// Counts a counted draw's render pass left out (it wrote nothing).
pub fn idle_counted_skipped() {
    bump(|c| c.idle_counted_skipped += 1);
}

/// Counts a staging chunk taken from the pool.
pub fn staging_reused() {
    bump(|c| c.staging_reused += 1);
}

/// Counts a buffer taken from a pool.
pub fn buffer_reused() {
    bump(|c| c.buffers_reused += 1);
}

/// `device.create_buffer`, counted.
pub fn create_buffer(device: &wgpu::Device, desc: &wgpu::BufferDescriptor<'_>) -> wgpu::Buffer {
    buffer_created();
    add(&BUFFER_BYTES, desc.size);
    device.create_buffer(desc)
}

/// `device.create_texture`, counted.
pub fn create_texture(device: &wgpu::Device, desc: &wgpu::TextureDescriptor<'_>) -> wgpu::Texture {
    add(&TEXTURES, 1);
    add(&TEXTURE_BYTES, texture_bytes(desc));
    device.create_texture(desc)
}

/// The top level's bytes of `desc` times its layers (or depth) and
/// samples; a compressed format's by its blocks.
fn texture_bytes(desc: &wgpu::TextureDescriptor<'_>) -> u64 {
    let (bw, bh) = desc.format.block_dimensions();
    let block = u64::from(desc.format.block_copy_size(None).unwrap_or(4));
    let w = u64::from(desc.size.width.div_ceil(bw.max(1)));
    let h = u64::from(desc.size.height.div_ceil(bh.max(1)));
    w * h * block * u64::from(desc.size.depth_or_array_layers) * u64::from(desc.sample_count.max(1))
}

/// Resource operations used by native stages. Count at creation, including
/// resources discarded when one copy refuses the replacement.
pub fn create_buffer_init(device: &wgpu::Device, desc: &wgpu::util::BufferInitDescriptor<'_>) -> wgpu::Buffer {
    use wgpu::util::DeviceExt;
    buffer_created();
    add(&BUFFER_BYTES, desc.contents.len() as u64);
    upload_bytes(desc.contents.len());
    device.create_buffer_init(desc)
}

/// `device.create_bind_group`, counted, in all and by its label
/// ([`by_label`]).
pub fn create_bind_group(device: &wgpu::Device, desc: &wgpu::BindGroupDescriptor<'_>) -> wgpu::BindGroup {
    timeline::native::resource(timeline::native::Metric::BindGroups, 1);
    add(&BIND_GROUPS, 1);
    label_counter(desc.label.unwrap_or("unlabelled")).fetch_add(1, Ordering::Relaxed);
    device.create_bind_group(desc)
}

/// The probe prefix of the bind groups counted by label: a creation site
/// that churns names itself in `host.memory` as
/// `gfx.churn_bind_groups.<label>`.
pub const BY_LABEL_PREFIX: &str = "gfx.churn_bind_groups.";

/// Each label's counter, made (and registered as a probe) at its first
/// creation. Labels are a creation site's own, so the set is bounded.
fn label_counter(label: &str) -> &'static AtomicU64 {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static COUNTERS: Mutex<Option<HashMap<String, &'static AtomicU64>>> = Mutex::new(None);
    let mut counters = COUNTERS.lock().unwrap_or_else(|e| e.into_inner());
    let counters = counters.get_or_insert_with(HashMap::new);
    if let Some(counter) = counters.get(label) {
        return counter;
    }
    let counter: &'static AtomicU64 = Box::leak(Box::new(AtomicU64::new(0)));
    let name: &'static str = Box::leak(format!("{BY_LABEL_PREFIX}{label}").into_boxed_str());
    mem_watch::register_probe(name, move || counter.load(Ordering::Relaxed));
    counters.insert(label.to_owned(), counter);
    counter
}

/// The bind groups [`create_bind_group`] has made so far under `label`.
pub fn by_label(label: &str) -> u64 {
    label_counter(label).load(Ordering::Relaxed)
}

/// Builds of one vertex module run one at a time
/// ([`crate::compile::Exclusive`]): the compile workers never ask Metal for
/// one library at once.
pub fn create_render_pipeline(device: &wgpu::Device, desc: &wgpu::RenderPipelineDescriptor<'_>) -> wgpu::RenderPipeline {
    static BUILDS: crate::compile::Exclusive<wgpu::ShaderModule> = crate::compile::Exclusive::new();
    timeline::native::resource(timeline::native::Metric::PipelineMisses, 1);
    BUILDS.run(desc.vertex.module.clone(), || device.create_render_pipeline(desc))
}

pub fn upload_bytes(n: usize) {
    timeline::native::resource(timeline::native::Metric::UploadBytes, n as u64);
}

/// Result of looking up resident geometry and material resources for a native draw.
pub fn native_cache(hit: bool) {
    use timeline::native::Metric;
    timeline::native::resource(if hit { Metric::CacheHits } else { Metric::CacheMisses }, 1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_totals_are_the_watchdogs_probes() {
        add(&BIND_GROUPS, 0);
        let probes = mem_watch::probe_values();
        for name in PROBE_NAMES {
            assert!(probes.contains_key(name), "{name} is not a probe");
        }
        let before = totals();
        add(&BIND_GROUPS, 2);
        add(&TEXTURE_BYTES, 64);
        let after = totals();
        assert!(after.bind_groups >= before.bind_groups + 2);
        assert!(after.texture_bytes >= before.texture_bytes + 64);
    }

    /// A bind group counts under its label too, which the watchdog reads
    /// as a probe of its own.
    #[test]
    fn a_bind_groups_label_is_counted_and_a_probe() {
        let Ok(ctx) = crate::GfxContext::headless() else { return };
        let layout = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[] });
        let before = by_label("churn test group");
        for _ in 0..3 {
            create_bind_group(&ctx.device, &wgpu::BindGroupDescriptor { label: Some("churn test group"), layout: &layout, entries: &[] });
        }
        assert_eq!(by_label("churn test group"), before + 3);
        assert!(mem_watch::probe_values().contains_key("gfx.churn_bind_groups.churn test group"));
    }

    #[test]
    fn a_textures_bytes_are_its_top_level_by_layers() {
        let desc = |format, w, h, layers| wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: layers },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        };
        assert_eq!(texture_bytes(&desc(wgpu::TextureFormat::Rgba8Unorm, 4, 2, 3)), 4 * 2 * 4 * 3);
        assert_eq!(texture_bytes(&desc(wgpu::TextureFormat::Depth32Float, 1024, 1024, 2)), 1024 * 1024 * 4 * 2);
        assert_eq!(texture_bytes(&desc(wgpu::TextureFormat::Bc1RgbaUnorm, 8, 8, 1)), 2 * 2 * 8);
    }
}
