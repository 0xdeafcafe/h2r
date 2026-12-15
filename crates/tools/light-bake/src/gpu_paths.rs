//! Step 5 of the bake on the GPU (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "The bake"): the paths of [`crate::paths`] as a wavefront around the
//! compute tracer, `gpu_paths.wgsl`.
//!
//! A pass takes one sample of every texel that is not done. On the
//! device: `generate` makes each path's first ray from the texel's
//! footprint and the same R2 point and stream as `paths::sample`; three
//! rounds of [`Tracer`] and `shade` follow the path (glow and albedo from
//! the [`Look`] table, a shadow ray to each sun's disc and to one chosen
//! light, the sky's bins where a ray leaves, the solved surfel radiance at
//! the third hit), the first two with a round of shadow rays traced and
//! summed (`resolve`). `emit` writes each path's sample, which is read
//! back and summed by the CPU's [`Accumulator`], so the done test and the
//! layers are the CPU's own. The CPU path, [`paths::bake_page`], is the
//! oracle the tests hold this to.
//!
//! Everything a hit reads is one storage buffer of words (the blob): the
//! triangles' normals, materials and clusters, the looks, the suns, the
//! lights, the sky's bins and fitted radiance, each cluster's sky, the
//! surfels' cell table and their solved radiance.
//!
//! After the first round, a round traces only its live rays
//! (`PathTracer::trace_compacted`; `gpu_paths.wgsl` says how), and the
//! shadow rays stop at their first hit (`gpu::Tracer::record_any`). At a
//! fixed sample count (Draft, Standard) the passes are submitted ahead of
//! the sums ([`crate::memory::Memory::passes_in_flight`]) and each chunk's
//! samples are summed on every core straight from the mapped read back.
//! None of it changes a sample.
use crate::accumulate::{self, Accumulator, BakedPage, Sums, SunInput};
use crate::gpu::{self, Tracer};
use crate::memory::Memory;
use crate::paths::{self, Lights, Look, Plan, SUN_DISC_DEGREES, Sample, frame_of};
use crate::receivers::{self, Mesh, Page};
use crate::solve::Solved;
use crate::transport::{Cell, Transport};
use crate::{Sources, V3, World, add, scale, unit};
use anyhow::{Result, bail, ensure};
use bytemuck::{Pod, Zeroable};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const SHADER: &str = include_str!("gpu_paths.wgsl");
/// The shader's workgroup size.
const GROUP: u32 = 64;
/// Workgroups along x; more go on along y.
const GROUPS_X: u32 = 32_768;
/// Paths in flight at once: a page with more covered texels runs a pass
/// in chunks of this many.
pub const CHUNK: usize = 1 << 19;
const NONE: u32 = u32::MAX;
/// Bytes of a path's state, `Path` in the shader.
const PATH_BYTES: u64 = 80;

/// The sky the GPU's paths read where a ray leaves the level: the bins'
/// directions (`Transport::sky_dirs`), each sky's fitted radiance in them
/// (`cache::Baseline::sky`, sky by sky), each cluster's sky
/// (`Sources::cluster_sky`), and the sky at a point. A ray that leaves
/// from a texel takes the sky at the texel's centre lifted off its
/// surface ([`texel_sky_point`]), one that leaves from a hit the sky of the
/// hit triangle's cluster; `cache::sky_radiance` gives the value.
pub struct SkyTable<'a> {
    pub dirs: &'a [V3],
    pub radiance: &'a [V3],
    pub cluster_sky: &'a [Option<u32>],
    pub texel_sky: &'a (dyn Fn(V3) -> Option<u32> + Sync),
}

/// What the GPU's paths read: [`paths::Scene`]'s parts, the tail as the
/// transport and its solve (`None` is dark) and the sky as a table.
pub struct Inputs<'a, 'w> {
    pub world: &'a World<'w>,
    pub sources: &'a Sources,
    pub lights: &'a Lights,
    pub looks: &'a [Look],
    pub tail: Option<(&'a Transport, &'a Solved)>,
    pub sky: &'a SkyTable<'a>,
}

/// The shader's `Params`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct Params {
    count: u32,
    groups_x: u32,
    pass_index: u32,
    stride: u32,
    tris: u32,
    tri_count: u32,
    looks: u32,
    look_count: u32,
    suns: u32,
    sun_count: u32,
    lights: u32,
    light_count: u32,
    sky_dirs: u32,
    bins: u32,
    sky_table: u32,
    sky_entries: u32,
    cluster_sky: u32,
    clusters: u32,
    hash: u32,
    hash_mask: u32,
    surfels: u32,
    surfel_count: u32,
    cell: f32,
    pad: u32,
}

/// The shader's `TexelIn`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct TexelIn {
    flat: [f32; 3],
    key: u32,
    t: [f32; 3],
    sky: u32,
    b: [f32; 3],
    pad0: u32,
    n: [f32; 3],
    pad1: u32,
}

/// Floats of a texel's footprint in the shader's `points`.
const POINT_FLOATS: usize = 3 * receivers::FOOTPRINT;

/// The bytes one covered texel's input holds on the device: its
/// [`TexelIn`] and its footprint.
pub(crate) const TEXEL_IN_BYTES: usize = std::mem::size_of::<TexelIn>() + POINT_FLOATS * 4;

/// Covered texels whose inputs the CPU makes and writes to the device at
/// a time.
const UPLOAD_BLOCK: usize = 1 << 14;

/// The most the CPU holds while it writes the inputs: a block's runs, the
/// block, its two halves and the queue's staging copy.
pub(crate) const UPLOAD_BYTES: usize = 5 * UPLOAD_BLOCK * TEXEL_IN_BYTES;

/// The bytes a path's sample takes in a read-back buffer (the shader's
/// `Sample`): each pass in flight maps one of `chunk` of them, summed in
/// place.
pub(crate) const SAMPLE_BYTES: usize = std::mem::size_of::<GpuSample>();

/// The most the CPU holds per pass's chunk of [`CHUNK`] paths read back:
/// the mapped samples.
pub(crate) const READ_BACK_BYTES: usize = CHUNK * SAMPLE_BYTES;

/// The shader's `Compact`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct CompactParams {
    count: u32,
    groups_x: u32,
    pad: [u32; 2],
}

/// Where a texel's sky is looked up ([`SkyTable::texel_sky`]): its centre
/// lifted [`paths::LIFT`] along its triangle's normal, as the CPU's first
/// ray leaves its footprint (`paths::sample`). The centre itself is on the
/// surface, which a BSP's node plane holds: a cluster lookup there falls
/// to either side by rounding, and the solid side has no cluster, so its
/// texels would take no sky at all.
pub fn texel_sky_point(t: &receivers::Texel) -> V3 {
    add(t.position, scale(paths::plane_normal(t), paths::LIFT))
}

/// The sky most clusters have, `None` when none has one. A texel above the
/// play space (a cliff's upper face, a canyon's rim) lifts into no cluster
/// at all; it takes this sky rather than none, which left such faces dark
/// from where the clusters end. A map of one sky, most of them, gets the
/// right one.
pub fn main_sky(cluster_sky: &[Option<u32>]) -> Option<u32> {
    let mut counts: Vec<(u32, usize)> = Vec::new();
    for &k in cluster_sky.iter().flatten() {
        match counts.iter_mut().find(|(s, _)| *s == k) {
            Some((_, n)) => *n += 1,
            None => counts.push((k, 1)),
        }
    }
    counts.into_iter().max_by_key(|&(s, n)| (n, std::cmp::Reverse(s))).map(|(s, _)| s)
}

/// The shader's `Sample`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct GpuSample {
    dir: [f32; 3],
    buried: u32,
    radiance: [f32; 3],
    pad: u32,
}

/// The surfel cell table's hash; `gpu_paths.wgsl`'s `cell_hash` is the same.
fn cell_hash(c: &Cell) -> u32 {
    let mut h = c.cluster.wrapping_mul(0x9e37_79b1);
    h = (h ^ u32::from(c.facing)).wrapping_mul(0x85eb_ca6b);
    h = (h ^ c.at[0] as u32).wrapping_mul(0xc2b2_ae35);
    h = (h ^ c.at[1] as u32).wrapping_mul(0x27d4_eb2f);
    h = (h ^ c.at[2] as u32).wrapping_mul(0x1656_67b1);
    h ^ (h >> 15)
}

#[derive(Default)]
struct Blob(Vec<u32>);

impl Blob {
    fn at(&self) -> u32 {
        u32::try_from(self.0.len()).expect("a blob under 4 G words")
    }
    fn u(&mut self, v: u32) {
        self.0.push(v);
    }
    fn f(&mut self, v: f32) {
        self.0.push(v.to_bits());
    }
    fn v3(&mut self, v: V3) {
        v.into_iter().for_each(|x| self.f(x));
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).expect("under 4 G entries")
}

/// The scene's words and the offsets into them.
fn pack(inputs: &Inputs) -> Result<(Blob, Params, u32)> {
    let mut b = Blob::default();
    let mut p = Params::default();

    p.tris = b.at();
    p.tri_count = count(inputs.world.tris.len());
    for t in &inputs.world.tris {
        let n = t.normal();
        b.v3(n.unwrap_or([0.0; 3]));
        b.u(t.material);
        b.u(t.cluster);
        b.u(u32::from(n.is_some()));
        // `shade` meets a card's back face as a surface, not a leak.
        b.u(u32::from(inputs.world.is_card(t.material)));
        b.u(0);
    }

    p.looks = b.at();
    p.look_count = count(inputs.looks.len());
    for l in inputs.looks {
        b.v3(l.albedo);
        b.u(0);
        b.v3(l.glow);
        b.u(0);
    }

    // The suns with a strength, as `paths::direct` takes them.
    p.suns = b.at();
    let suns = inputs.sources.suns.len().min(inputs.lights.suns.len());
    p.sun_count = count(suns);
    let spread = SUN_DISC_DEGREES.to_radians().tan();
    for (sun, &strength) in inputs.sources.suns.iter().zip(&inputs.lights.suns) {
        match unit(sun.direction) {
            Some(d) => {
                let (e1, e2, _) = paths::about(d);
                b.v3(d);
                b.u(1);
                b.v3(e1);
                b.f(spread);
                b.v3(e2);
                b.u(0);
            }
            None => (0..12).for_each(|_| b.u(0)),
        }
        b.v3(strength);
        b.u(0);
    }

    p.lights = b.at();
    let lights = inputs.sources.lights.len().min(inputs.lights.lights.len());
    p.light_count = count(lights);
    for (j, (l, &strength)) in inputs
        .sources
        .lights
        .iter()
        .zip(&inputs.lights.lights)
        .enumerate()
    {
        b.v3(l.position);
        b.f(l.radius);
        b.v3(strength);
        match &l.cone {
            None => {
                b.u(0);
                (0..16).for_each(|_| b.u(0));
            }
            Some(c) => {
                if c.gel.is_some() {
                    bail!("light {j} has a gel, which the GPU's paths do not carry");
                }
                b.u(1);
                b.v3(c.axis);
                b.f(c.falloff);
                b.v3(c.right);
                b.f(c.cutoff);
                b.v3(c.up);
                b.u(0);
                b.f(c.slopes[0]);
                b.f(c.slopes[1]);
                b.f(c.near_extent[0]);
                b.f(c.near_extent[1]);
            }
        }
    }

    let sky = inputs.sky;
    p.sky_dirs = b.at();
    p.bins = count(sky.dirs.len());
    for &d in sky.dirs {
        b.v3(d);
        b.u(0);
    }
    p.sky_table = b.at();
    p.sky_entries = count(sky.radiance.len());
    for &r in sky.radiance {
        b.v3(r);
        b.u(0);
    }
    p.cluster_sky = b.at();
    p.clusters = count(sky.cluster_sky.len());
    for s in sky.cluster_sky {
        b.u(s.unwrap_or(NONE));
    }

    p.hash = b.at();
    p.surfels = b.at();
    if let Some((transport, solved)) = inputs.tail {
        // The cells as `Transport::cell_index` keeps them, by surfel.
        let mut cells: Vec<(Cell, u32)> = transport.cell_index().into_iter().collect();
        cells.sort_by_key(|&(_, i)| i);
        let size = (cells.len() * 2).next_power_of_two().max(2);
        let mask = count(size - 1);
        let mut table = vec![[0u32, 0, 0, 0, 0, NONE, 0, 0]; size];
        for (c, i) in &cells {
            let mut s = cell_hash(c) & mask;
            while table[s as usize][5] != NONE {
                s = (s + 1) & mask;
            }
            table[s as usize] = [
                c.cluster,
                u32::from(c.facing),
                c.at[0] as u32,
                c.at[1] as u32,
                c.at[2] as u32,
                *i,
                0,
                0,
            ];
        }
        p.hash_mask = mask;
        table.iter().flatten().for_each(|&w| b.u(w));
        p.surfels = b.at();
        p.surfel_count = count(transport.surfels.len());
        for (i, s) in transport.surfels.iter().enumerate() {
            b.v3(s.position);
            b.u(0);
            b.v3(solved.surfel.get(i).copied().unwrap_or([0.0; 3]));
            b.u(0);
        }
        p.cell = transport.cell;
    }
    // A binding is never empty.
    b.u(0);

    let stride = p.sun_count + u32::from(lights > 0);
    p.stride = stride;
    Ok((b, p, stride))
}

/// The paths' pipelines and the scene's words on the tracer's device.
pub struct PathTracer<'a> {
    tracer: &'a Tracer,
    texel_sky: &'a (dyn Fn(V3) -> Option<u32> + Sync),
    /// The sky most clusters have ([`main_sky`]): a texel whose lifted
    /// point is in no cluster with a sky takes it.
    main_sky: Option<u32>,
    /// Covered texels whose point took no sky ([`PathTracer::skyless`]).
    skyless: AtomicU64,
    blob: wgpu::Buffer,
    head: Params,
    stride: u32,
    generate: wgpu::ComputePipeline,
    shade: wgpu::ComputePipeline,
    resolve: wgpu::ComputePipeline,
    emit: wgpu::ComputePipeline,
    compact: wgpu::ComputePipeline,
    settle: wgpu::ComputePipeline,
    scatter: wgpu::ComputePipeline,
    /// Paths in flight at once ([`PathTracer::chunk`]).
    chunk: usize,
    /// Passes submitted ahead of the sums at a fixed sample count.
    in_flight: usize,
    /// Rounds after the first trace only their live rays.
    compacting: bool,
    /// At a fixed sample count, the sums and the denoiser run on the
    /// device ([`crate::gpu_sums`]); off, the samples are read back and
    /// summed by the CPU, unfiltered, as the tests compare.
    on_device: bool,
    sums: crate::gpu_sums::Pipelines,
    /// Where [`PathTracer::bake_pages`]' time went, summed over its calls
    /// ([`PathTracer::times`]).
    times: std::sync::Mutex<PathTimes>,
}

/// Where the paths' time went, for the bake's `phases` line: each call's
/// steps, summed.
#[derive(Clone, Copy, Debug, Default)]
pub struct PathTimes {
    /// The texels' path inputs made and uploaded, the sums' buffers made.
    pub prep: Duration,
    /// Passes encoded and submitted (CPU).
    pub submit: Duration,
    /// Waiting for a pass `DEVICE_AHEAD` back, or for a pass's samples.
    pub wait: Duration,
    /// The sums made into layers and filtered on the device, read back and
    /// unpacked; or the CPU's sums of the read-back samples.
    pub read: Duration,
}

/// One page's buffers and bindings, sized for its chunk.
struct Work {
    params: wgpu::Buffer,
    chosen: wgpu::Buffer,
    rays: wgpu::Buffer,
    hits: wgpu::Buffer,
    shadows: wgpu::Buffer,
    shadow_hits: wgpu::Buffer,
    samples: wgpu::Buffer,
    /// One read-back buffer a pass in flight.
    reads: Vec<wgpu::Buffer>,
    generate: wgpu::BindGroup,
    shade: wgpu::BindGroup,
    resolve: wgpu::BindGroup,
    emit: wgpu::BindGroup,
    /// `None` where the passes trace every slot.
    compaction: Option<Compaction>,
}

/// The buffers and bindings a round's compaction goes through, shared by
/// the rounds of rays and of shadow rays (one round at a time).
struct Compaction {
    rays_params: wgpu::Buffer,
    shadow_params: wgpu::Buffer,
    counter: wgpu::Buffer,
    args: wgpu::Buffer,
    /// The tracer over the compacted rays and their hits.
    trace: gpu::Bound,
    compact_rays: wgpu::BindGroup,
    compact_shadows: wgpu::BindGroup,
    settle: wgpu::BindGroup,
    scatter_rays: wgpu::BindGroup,
    scatter_shadows: wgpu::BindGroup,
}

/// A pass submitted: its submission, its read-back buffer and the bytes
/// of samples it maps.
struct Flight {
    index: wgpu::SubmissionIndex,
    slot: usize,
    size: u64,
}

/// What [`PathTracer::accumulate`] ends with.
enum Done {
    /// Each page's sums, on the CPU.
    Sums(Vec<Accumulator>),
    /// Each page's layers, summed and filtered on the device.
    Layers(Vec<BakedPage>),
}

/// The passes' inputs for a group's pages, made apart from the passes
/// ([`PathTracer::prepare`]) so a bake can run them beside its sun's rays:
/// every covered texel's page and index, the work's buffers with their
/// inputs uploaded, and the sums where they stay on the device. `None`
/// inside: no covered texel, nothing to make and no pass to run.
pub(crate) struct Prepared<'t>(Option<PreparedParts<'t>>);

struct PreparedParts<'t> {
    at: Vec<(usize, usize)>,
    work: Work,
    sums: Option<crate::gpu_sums::DeviceSums<'t>>,
    /// What making the inputs took, folded into the paths' `prep` time.
    prep: Duration,
}

impl Done {
    /// Each page's layers, with no sun layer.
    fn layers(self, pages: &[&Page]) -> Vec<BakedPage> {
        match self {
            Done::Layers(l) => l,
            Done::Sums(accs) => accs
                .into_iter()
                .zip(pages)
                .map(|(acc, page)| acc.finish(page, None))
                .collect(),
        }
    }
}

/// Where a pass's samples go.
#[derive(Clone, Copy)]
enum Sink<'s, 't> {
    /// Copied to read-back buffer `slot` for the CPU's sums.
    Read(usize),
    /// Added on the device to the sums, rows from `first`.
    Device(&'s crate::gpu_sums::DeviceSums<'t>, u32),
}

/// A pass submitted: its flight to collect, or its submission alone.
enum Submitted {
    Read(Flight),
    Device(wgpu::SubmissionIndex),
}

/// Passes submitted ahead of the one waited for when the sums are on the
/// device: deep enough to keep the device busy, shallow enough that
/// another caller's trace (a group's shade beside these paths) waits for
/// a few passes, not all of them.
const DEVICE_AHEAD: usize = 4;

/// The device's largest storage binding, in bytes.
fn binding_limit(device: &wgpu::Device) -> u64 {
    let l = device.limits();
    l.max_storage_buffer_binding_size.min(l.max_buffer_size)
}

fn plain(device: &wgpu::Device, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(256).next_multiple_of(16),
        usage,
        mapped_at_creation: false,
    })
}

fn bind(
    device: &wgpu::Device,
    pipeline: &wgpu::ComputePipeline,
    label: &str,
    buffers: &[(u32, &wgpu::Buffer)],
) -> wgpu::BindGroup {
    let layout = pipeline.get_bind_group_layout(0);
    let entries: Vec<wgpu::BindGroupEntry> = buffers
        .iter()
        .map(|&(binding, b)| wgpu::BindGroupEntry {
            binding,
            resource: b.as_entire_binding(),
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout: &layout,
        entries: &entries,
    })
}

fn dispatch(
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::ComputePipeline,
    group: &wgpu::BindGroup,
    groups: [u32; 2],
) {
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some("light bake paths"),
        timestamp_writes: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.dispatch_workgroups(groups[0], groups[1], 1);
}

/// [`dispatch`] over the workgroups the device wrote to `args`.
fn dispatch_indirect(
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::ComputePipeline,
    group: &wgpu::BindGroup,
    args: &wgpu::Buffer,
) {
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some("light bake paths, compacted"),
        timestamp_writes: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.dispatch_workgroups_indirect(args, 0);
}

/// `n` rounded up to whole workgroups.
fn whole_groups(n: usize) -> usize {
    n.div_ceil(GROUP as usize) * GROUP as usize
}

/// A sample read back.
fn sample_of(b: &[u8]) -> Sample {
    let s: GpuSample = bytemuck::pod_read_unaligned(b);
    Sample {
        dir: s.dir,
        radiance: s.radiance,
        buried: s.buried != 0,
    }
}

/// Adds the samples in `bytes` to their texels' sums, in order.
fn add_run(rows: &mut [Sums], bytes: &[u8]) {
    for (sums, b) in rows.iter_mut().zip(bytes.chunks_exact(SAMPLE_BYTES)) {
        accumulate::add_to(sums, &sample_of(b));
    }
}

/// Adds a chunk's samples, read back for the covered texels `first..` in
/// order (page after page, as `accumulate` lists them), to `accs`, on
/// every core: each texel's sums take its samples in pass order, as one
/// thread adds them.
fn add_samples(accs: &mut [Accumulator], first: usize, bytes: &[u8]) {
    const RUN: usize = 1 << 14;
    let mut runs: Vec<(&mut [Sums], &[u8])> = Vec::new();
    let (mut skip, mut left) = (first, bytes);
    for acc in accs.iter_mut() {
        if left.is_empty() {
            break;
        }
        let rows = acc.rows_mut();
        if skip >= rows.len() {
            skip -= rows.len();
            continue;
        }
        let (_, rows) = rows.split_at_mut(skip);
        skip = 0;
        let take = rows.len().min(left.len() / SAMPLE_BYTES);
        let (rows, _) = rows.split_at_mut(take);
        let (b, rest) = left.split_at(take * SAMPLE_BYTES);
        left = rest;
        runs.extend(rows.chunks_mut(RUN).zip(b.chunks(RUN * SAMPLE_BYTES)));
    }
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(runs.len());
    if threads <= 1 {
        runs.into_iter().for_each(|(r, b)| add_run(r, b));
        return;
    }
    let mut shares: Vec<Vec<(&mut [Sums], &[u8])>> = (0..threads).map(|_| Vec::new()).collect();
    for (k, run) in runs.into_iter().enumerate() {
        shares[k % threads].push(run);
    }
    std::thread::scope(|s| {
        for share in shares {
            s.spawn(move || share.into_iter().for_each(|(r, b)| add_run(r, b)));
        }
    });
}

/// `want` paths in flight, or as many whole workgroups of them as the
/// device's largest storage binding `limit` holds: a path's state, its
/// shadow rays (`stride` a path) and their compacted copies are its
/// largest buffers.
fn chunk_within(want: usize, stride: u32, limit: u64) -> usize {
    let per = (PATH_BYTES as usize).max(32 * stride as usize);
    let most = (limit as usize / per).saturating_sub(GROUP as usize);
    want.min(most / GROUP as usize * GROUP as usize).max(GROUP as usize)
}

/// Workgroups for `count` invocations: along x, then rows of x.
fn groups(count: u32) -> [u32; 2] {
    let g = count.div_ceil(GROUP).max(1);
    let x = g.min(GROUPS_X);
    [x, g.div_ceil(x)]
}

impl<'a> PathTracer<'a> {
    /// The pipelines and the scene's words. Fails where the GPU cannot
    /// carry the scene: a light with a gel, or words over the device's
    /// largest storage binding.
    pub fn new(tracer: &'a Tracer, inputs: &Inputs<'a, '_>) -> Result<Self> {
        let device = tracer.device();
        let (blob, head, stride) = pack(inputs)?;
        let bytes = blob.0.len() as u64 * 4;
        ensure!(
            bytes <= binding_limit(device),
            "the scene's {bytes} bytes are over the device's largest storage binding"
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("light bake paths"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Ok(Self {
            blob: gpu::buffer(
                device,
                "light bake paths scene",
                bytemuck::cast_slice(&blob.0),
                wgpu::BufferUsages::STORAGE,
            ),
            tracer,
            texel_sky: inputs.sky.texel_sky,
            main_sky: main_sky(inputs.sky.cluster_sky),
            skyless: AtomicU64::new(0),
            head,
            stride,
            generate: pipeline("generate"),
            shade: pipeline("shade"),
            resolve: pipeline("resolve"),
            emit: pipeline("emit"),
            compact: pipeline("compact"),
            settle: pipeline("settle"),
            scatter: pipeline("scatter"),
            chunk: chunk_within(CHUNK, stride.max(1), binding_limit(device)),
            in_flight: 1,
            compacting: true,
            on_device: true,
            sums: crate::gpu_sums::Pipelines::new(device),
            times: std::sync::Mutex::new(PathTimes::default()),
        })
    }

    /// Where the paths' time went since the last call, and the count
    /// started again.
    pub fn take_times(&self) -> PathTimes {
        std::mem::take(&mut *self.times.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn add_times(&self, t: PathTimes) {
        let mut held = self.times.lock().unwrap_or_else(|e| e.into_inner());
        held.prep += t.prep;
        held.submit += t.submit;
        held.wait += t.wait;
        held.read += t.read;
    }

    /// The paths sized for `memory`: its paths in flight, as many as the
    /// device's largest storage binding holds, and its passes in flight.
    pub fn with_memory(mut self, memory: Memory) -> Self {
        let limit = binding_limit(self.tracer.device());
        self.chunk = chunk_within(memory.chunk(), self.stride.max(1), limit);
        self.in_flight = memory.passes_in_flight();
        self
    }

    /// Whether rounds after the first trace only their live rays (on by
    /// default); off, every round traces every slot, as the tests compare.
    pub fn compacting(mut self, on: bool) -> Self {
        self.compacting = on;
        self
    }

    /// Whether a fixed sample count sums and denoises on the device (on
    /// by default). Off, [`PathTracer::bake_pages`] gives the CPU's
    /// unfiltered sums of the same samples.
    pub fn on_device(mut self, on: bool) -> Self {
        self.on_device = on;
        self
    }

    /// Paths in flight at once: a pass over more covered texels runs in
    /// chunks of this many.
    pub fn chunk(&self) -> usize {
        self.chunk
    }

    /// The most covered texels a group's one set of buffers holds: a
    /// chunk, and no more inputs than the device's largest storage binding
    /// takes (a texel's footprint is its largest).
    pub fn group_covered(&self) -> usize {
        let limit = binding_limit(self.tracer.device()) as usize;
        self.chunk.min(limit / (POINT_FLOATS * 4)).max(1)
    }

    /// Passes submitted ahead of the sums.
    pub fn passes_in_flight(&self) -> usize {
        self.in_flight
    }

    /// Covered texel `i` of `page` as `generate` reads it, and its 16
    /// footprint points on its facet (`receivers::facet_point`): every
    /// first ray leaves above the facet.
    fn texel(&self, mesh: &Mesh, page: &Page, i: usize) -> (TexelIn, [f32; POINT_FLOATS]) {
        let w = page.size[0] as usize;
        let (x, y) = ((i % w) as u32, (i / w) as u32);
        let t = &page.texels[i];
        let mut points = [0.0f32; POINT_FLOATS];
        for k in 0..receivers::FOOTPRINT {
            points[3 * k..3 * k + 3].copy_from_slice(&receivers::facet_point(mesh, page, x, y, k));
        }
        let (tan, bit, n) = frame_of(t);
        let sky = (self.texel_sky)(texel_sky_point(t))
            .or_else(|| {
                self.skyless.fetch_add(1, Ordering::Relaxed);
                self.main_sky
            })
            .unwrap_or(NONE);
        let texel = TexelIn {
            flat: paths::plane_normal(t),
            key: paths::texel_key(page, x, y),
            sky,
            t: tan,
            b: bit,
            n,
            ..TexelIn::default()
        };
        (texel, points)
    }

    /// Covered texels so far whose point ([`texel_sky_point`]) is in no
    /// cluster with a sky: they take [`main_sky`] (none when no cluster
    /// has a sky). Counted each
    /// time a page's inputs are made.
    pub fn skyless(&self) -> u64 {
        self.skyless.load(Ordering::Relaxed)
    }

    /// The passes' buffers for `count` covered texels, `fill(first, n)`
    /// giving texels `first..first + n` as [`PathTracer::texel`] does.
    fn work(
        &self,
        count: usize,
        slots: usize,
        fill: impl Fn(usize, usize) -> Vec<(TexelIn, [f32; POINT_FLOATS])>,
    ) -> Result<Work> {
        let device = self.tracer.device();
        let slots = slots as u64;
        let shadow = slots * u64::from(self.stride.max(1));
        let limit = binding_limit(device);
        // The compacted rays: the larger round, in whole workgroups, which
        // one dispatch along x reaches.
        let dense = whole_groups(slots.max(shadow) as usize) as u64;
        let compacting = self.compacting
            && dense / u64::from(GROUP) <= u64::from(device.limits().max_compute_workgroups_per_dimension)
            && dense * 32 <= limit;
        for (what, bytes) in [
            ("texels", (count * std::mem::size_of::<TexelIn>()) as u64),
            ("footprints", (count * POINT_FLOATS * 4) as u64),
            ("paths", slots * PATH_BYTES),
            ("shadow rays", shadow * 32),
        ] {
            ensure!(
                bytes <= limit,
                "the page's {what} take {bytes} bytes, over the device's largest storage binding"
            );
        }
        let storage = wgpu::BufferUsages::STORAGE;
        let params = plain(
            device,
            "light bake paths params",
            std::mem::size_of::<Params>() as u64,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        );
        let texel_size = std::mem::size_of::<TexelIn>() as u64;
        let point_size = (POINT_FLOATS * 4) as u64;
        let dst = storage | wgpu::BufferUsages::COPY_DST;
        let texels = plain(device, "light bake paths texels", count as u64 * texel_size, dst);
        let points = plain(device, "light bake paths footprints", count as u64 * point_size, dst);
        // A block at a time, each written before the next is made, so the
        // CPU holds one block's inputs, not the group's.
        let queue = self.tracer.queue();
        for first in (0..count).step_by(UPLOAD_BLOCK) {
            let block = fill(first, UPLOAD_BLOCK.min(count - first));
            let (t, p): (Vec<TexelIn>, Vec<[f32; POINT_FLOATS]>) = block.into_iter().unzip();
            queue.write_buffer(&texels, first as u64 * texel_size, bytemuck::cast_slice(&t));
            queue.write_buffer(&points, first as u64 * point_size, bytemuck::cast_slice(p.as_flattened()));
            // Paced, the upload waits its turn and rests after (`pace`).
            crate::pace::submit(device, crate::pace::Kind::Whole, 1, || queue.submit([]));
            self.tracer.wait();
        }
        let chosen = plain(
            device,
            "light bake paths chosen",
            slots * 4,
            storage | wgpu::BufferUsages::COPY_DST,
        );
        let paths = plain(device, "light bake paths", slots * PATH_BYTES, storage);
        let rays = plain(device, "light bake paths rays", slots * 32, storage);
        let hits = plain(device, "light bake paths hits", slots * 16, storage);
        let shadows = plain(device, "light bake shadow rays", shadow * 32, storage);
        let pending = plain(device, "light bake shadow light", shadow * 16, storage);
        let shadow_hits = plain(device, "light bake shadow hits", shadow * 16, storage);
        let samples = plain(
            device,
            "light bake paths samples",
            slots * 32,
            storage | wgpu::BufferUsages::COPY_SRC,
        );
        let reads = (0..self.in_flight.max(1))
            .map(|_| {
                plain(
                    device,
                    "light bake paths read back",
                    slots * 32,
                    wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                )
            })
            .collect();
        let compaction = compacting.then(|| {
            let uniform = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
            let size = std::mem::size_of::<CompactParams>() as u64;
            let rays_params = plain(device, "light bake compact rays params", size, uniform);
            let shadow_params = plain(device, "light bake compact shadows params", size, uniform);
            let counter = plain(device, "light bake compact counter", 16, dst);
            let args = plain(
                device,
                "light bake compact dispatch",
                16,
                storage | wgpu::BufferUsages::INDIRECT,
            );
            let dense_rays = plain(device, "light bake compacted rays", dense * 32, storage);
            let dense_hits = plain(device, "light bake compacted hits", dense * 16, storage);
            let order = plain(device, "light bake compacted slots", dense * 4, storage);
            let compact = |params: &wgpu::Buffer, rays: &wgpu::Buffer, hits: &wgpu::Buffer| {
                bind(
                    device,
                    &self.compact,
                    "light bake compact",
                    &[
                        (5, rays),
                        (12, params),
                        (14, hits),
                        (15, &dense_rays),
                        (16, &order),
                        (17, &counter),
                    ],
                )
            };
            let scatter = |hits: &wgpu::Buffer| {
                bind(
                    device,
                    &self.scatter,
                    "light bake scatter",
                    &[(14, hits), (16, &order), (17, &counter), (19, &dense_hits)],
                )
            };
            Compaction {
                trace: self.tracer.bind(&dense_rays, &dense_hits, self::count(dense as usize)),
                compact_rays: compact(&rays_params, &rays, &hits),
                compact_shadows: compact(&shadow_params, &shadows, &shadow_hits),
                settle: bind(
                    device,
                    &self.settle,
                    "light bake settle",
                    &[(15, &dense_rays), (17, &counter), (18, &args)],
                ),
                scatter_rays: scatter(&hits),
                scatter_shadows: scatter(&shadow_hits),
                rays_params,
                shadow_params,
                counter,
                args,
            }
        });
        Ok(Work {
            generate: bind(
                device,
                &self.generate,
                "light bake paths generate",
                &[
                    (0, &params),
                    (2, &texels),
                    (3, &chosen),
                    (4, &paths),
                    (5, &rays),
                    (11, &points),
                ],
            ),
            shade: bind(
                device,
                &self.shade,
                "light bake paths shade",
                &[
                    (0, &params),
                    (1, &self.blob),
                    (4, &paths),
                    (5, &rays),
                    (6, &hits),
                    (7, &shadows),
                    (8, &pending),
                ],
            ),
            resolve: bind(
                device,
                &self.resolve,
                "light bake paths resolve",
                &[(0, &params), (4, &paths), (8, &pending), (9, &shadow_hits)],
            ),
            emit: bind(
                device,
                &self.emit,
                "light bake paths emit",
                &[(0, &params), (4, &paths), (10, &samples)],
            ),
            params,
            chosen,
            rays,
            hits,
            shadows,
            shadow_hits,
            samples,
            reads,
            compaction,
        })
    }

    /// Submits one pass over the texels `chosen` (indices into the group's
    /// covered texels), its samples copied to read-back buffer `slot` and
    /// mapped; `PathTracer::collect` reads them.
    fn submit(&self, work: &Work, chosen: &[u32], pass: u32, slot: usize) -> Flight {
        match self.submit_to(work, chosen, pass, Sink::Read(slot)) {
            Submitted::Read(f) => f,
            Submitted::Device(_) => unreachable!("a pass read back has a flight"),
        }
    }

    /// One pass over `chosen`, its samples read back to slot `slot`
    /// ([`Sink::Read`], returning its flight) or added to the sums on the
    /// device ([`Sink::Device`], returning its submission).
    fn submit_to(&self, work: &Work, chosen: &[u32], pass: u32, sink: Sink<'_, '_>) -> Submitted {
        if crate::pace::paced() {
            return self.submit_paced(work, chosen, pass, sink);
        }
        let queue = self.tracer.queue();
        let (mut encoder, n) = self.record_pass(work, chosen, pass);
        let slot = match sink {
            Sink::Device(sums, first) => {
                sums.record_add(&mut encoder, first, n);
                return Submitted::Device(queue.submit([encoder.finish()]));
            }
            Sink::Read(slot) => slot,
        };
        let size = u64::from(n) * SAMPLE_BYTES as u64;
        let read = &work.reads[slot];
        encoder.copy_buffer_to_buffer(&work.samples, 0, read, 0, size);
        let index = queue.submit([encoder.finish()]);
        read.slice(..size)
            .map_async(wgpu::MapMode::Read, |r| r.expect("map the light bake samples"));
        Submitted::Read(Flight { index, slot, size })
    }

    /// [`PathTracer::submit_to`] under a paced share (`pace`): the pass in
    /// pieces of [`pace::piece`](crate::pace::piece) paths, each run at the
    /// front of the buffers, its samples added to the sums from their row
    /// or copied to their place in the read-back buffer, and waited for and
    /// rested after before the next. A texel's sample is its own (its
    /// stream is its key and the pass), so the pieces sample what the whole
    /// pass does.
    fn submit_paced(&self, work: &Work, chosen: &[u32], pass: u32, sink: Sink<'_, '_>) -> Submitted {
        let (device, queue) = (self.tracer.device(), self.tracer.queue());
        let mut at = 0usize;
        let mut last = None;
        while at < chosen.len() {
            let k = crate::pace::piece(crate::pace::Kind::Paths, chosen.len() - at);
            let (mut encoder, n) = self.record_pass(work, &chosen[at..at + k], pass);
            match sink {
                Sink::Device(sums, first) => sums.record_add(&mut encoder, first + count(at), n),
                Sink::Read(slot) => encoder.copy_buffer_to_buffer(
                    &work.samples,
                    0,
                    &work.reads[slot],
                    at as u64 * SAMPLE_BYTES as u64,
                    u64::from(n) * SAMPLE_BYTES as u64,
                ),
            }
            last = Some(crate::pace::submit(device, crate::pace::Kind::Paths, k, || queue.submit([encoder.finish()])));
            at += k;
        }
        let index = match last {
            Some(i) => i,
            None => queue.submit([]),
        };
        match sink {
            Sink::Device(..) => Submitted::Device(index),
            Sink::Read(slot) => {
                let size = chosen.len() as u64 * SAMPLE_BYTES as u64;
                work.reads[slot]
                    .slice(..size)
                    .map_async(wgpu::MapMode::Read, |r| r.expect("map the light bake samples"));
                Submitted::Read(Flight { index, slot, size })
            }
        }
    }

    /// One pass over `chosen` recorded, through `emit`'s samples at the
    /// front of the samples buffer, its parameters written: the encoder and
    /// the count.
    fn record_pass(&self, work: &Work, chosen: &[u32], pass: u32) -> (wgpu::CommandEncoder, u32) {
        let (device, queue) = (self.tracer.device(), self.tracer.queue());
        let n = count(chosen.len());
        let g = groups(n);
        let params = Params {
            count: n,
            groups_x: g[0],
            pass_index: pass,
            ..self.head
        };
        queue.write_buffer(&work.params, 0, bytemuck::bytes_of(&params));
        queue.write_buffer(&work.chosen, 0, bytemuck::cast_slice(chosen));
        let shadow_count = n * self.stride;
        if let Some(c) = &work.compaction {
            for (buffer, count) in [(&c.rays_params, n), (&c.shadow_params, shadow_count)] {
                let p = CompactParams {
                    count,
                    groups_x: groups(count)[0],
                    ..CompactParams::default()
                };
                queue.write_buffer(buffer, 0, bytemuck::bytes_of(&p));
            }
        }
        let trace = self.tracer.bind(&work.rays, &work.hits, n);
        let shadow =
            (self.stride > 0).then(|| self.tracer.bind(&work.shadows, &work.shadow_hits, shadow_count));
        let mut encoder = device.create_command_encoder(&Default::default());
        dispatch(&mut encoder, &self.generate, &work.generate, g);
        for depth in 0..3 {
            // Every path is alive for its first ray.
            match &work.compaction {
                Some(c) if depth > 0 => self.trace_compacted(&mut encoder, c, false, n),
                _ => self.tracer.record(&mut encoder, &trace),
            }
            dispatch(&mut encoder, &self.shade, &work.shade, g);
            if let Some(s) = shadow.as_ref().filter(|_| depth < 2) {
                match &work.compaction {
                    Some(c) => self.trace_compacted(&mut encoder, c, true, shadow_count),
                    None => self.tracer.record_any(&mut encoder, s),
                }
                dispatch(&mut encoder, &self.resolve, &work.resolve, g);
            }
        }
        dispatch(&mut encoder, &self.emit, &work.emit, g);
        (encoder, n)
    }

    /// One round's rays (`shadows`: the shadow rays, to their first hit),
    /// `count` slots of them, traced through the compaction: the live ones
    /// gathered, traced and their hits returned to their slots, a dead
    /// slot given the miss.
    fn trace_compacted(&self, encoder: &mut wgpu::CommandEncoder, c: &Compaction, shadows: bool, count: u32) {
        encoder.clear_buffer(&c.counter, 0, None);
        let (compact, scatter) = if shadows {
            (&c.compact_shadows, &c.scatter_shadows)
        } else {
            (&c.compact_rays, &c.scatter_rays)
        };
        dispatch(encoder, &self.compact, compact, groups(count));
        dispatch(encoder, &self.settle, &c.settle, [1, 1]);
        self.tracer.record_indirect(encoder, &c.trace, &c.args, shadows);
        dispatch_indirect(encoder, &self.scatter, scatter, &c.args);
    }

    /// Waits for `flight`'s pass (not later ones) and hands its samples, in
    /// the order its texels were chosen, to `read` in place.
    fn collect<R>(&self, work: &Work, flight: Flight, read: impl FnOnce(&[u8]) -> R) -> R {
        self.tracer
            .device()
            .poll(wgpu::PollType::Wait {
                submission_index: Some(flight.index),
                timeout: None,
            })
            .expect("wait for the light bake paths");
        let buffer = &work.reads[flight.slot];
        let out = {
            let mapped = buffer.slice(..flight.size).get_mapped_range().expect("mapped");
            read(&mapped)
        };
        buffer.unmap();
        out
    }

    /// [`paths::bake_page`] on the GPU: the same passes, done test and
    /// layers. Fails where a page's buffers are over the device's largest
    /// storage binding.
    pub fn bake_page(
        &self,
        mesh: &Mesh,
        page: &Page,
        plan: Plan,
        sun: Option<SunInput>,
    ) -> Result<BakedPage> {
        let mut out = self
            .accumulate(mesh, &[page], plan)?
            .layers(&[page])
            .pop()
            .expect("one page in, one out");
        if let Some(s) = sun {
            out.sun = accumulate::sun_layer(page, s);
        }
        Ok(out)
    }

    /// [`PathTracer::bake_page`] over several pages at once, with no sun
    /// layer: a pass takes one sample of every texel of every page that is
    /// not done, in the same chunks of [`CHUNK`] paths, so small pages
    /// share a submission and its read back. A path's numbers come from
    /// its texel's key and the pass alone, so each page's layers are the
    /// ones it bakes alone.
    ///
    /// At a fixed sample count with the sums on the device (the default,
    /// [`PathTracer::on_device`]) the layers come back filtered
    /// ([`BakedPage::denoised`]); otherwise they are the CPU's sums, and
    /// `bsp` filters them on the CPU.
    pub fn bake_pages(&self, mesh: &Mesh, pages: &[&Page], plan: Plan) -> Result<Vec<BakedPage>> {
        Ok(self.accumulate(mesh, pages, plan)?.layers(pages))
    }

    /// [`PathTracer::bake_pages`] over [`Prepared`] inputs: the passes
    /// alone. `pages` and `plan` are the ones the inputs were prepared
    /// for.
    pub(crate) fn bake_pages_prepared(
        &self,
        pages: &[&Page],
        plan: Plan,
        prepared: Prepared<'_>,
    ) -> Result<Vec<BakedPage>> {
        Ok(self.accumulate_prepared(pages, plan, prepared)?.layers(pages))
    }

    /// The passes' inputs for `pages`' covered texels made and uploaded,
    /// apart from the passes: a bake runs this beside a group's sun's rays
    /// (the cores make both, the device takes the sun's batches meanwhile)
    /// and the passes after ([`PathTracer::bake_pages_prepared`]). `plan`
    /// is the one the passes will run.
    pub(crate) fn prepare(&self, mesh: &Mesh, pages: &[&Page], plan: Plan) -> Result<Prepared<'_>> {
        // Every covered texel, page by page: its page and its index there.
        let at: Vec<(usize, usize)> = pages
            .iter()
            .enumerate()
            .flat_map(|(k, page)| {
                (0..page.texels.len())
                    .filter(|&i| page.texels[i].covered())
                    .map(move |i| (k, i))
            })
            .collect();
        if at.is_empty() {
            return Ok(Prepared(None));
        }
        let started = Instant::now();
        let work = self.work(at.len(), at.len().min(self.chunk), |first, n| {
            crate::transport::par_map(n, |c| {
                let (k, i) = at[first + c];
                self.texel(mesh, pages[k], i)
            })
        })?;
        let mut prep = started.elapsed();
        let sums = if !plan.relative && plan.bar < 0.0 && self.on_device {
            // No texel is ever done and the sums stay on the device.
            let started = Instant::now();
            let sums = crate::gpu_sums::DeviceSums::new(self.tracer, &self.sums, pages, &at, &work.samples)?;
            prep += started.elapsed();
            Some(sums)
        } else {
            None
        };
        Ok(Prepared(Some(PreparedParts { at, work, sums, prep })))
    }

    /// The passes over `pages`' covered texels: each page's sums, or its
    /// layers where the sums stayed on the device.
    fn accumulate(&self, mesh: &Mesh, pages: &[&Page], plan: Plan) -> Result<Done> {
        let prepared = self.prepare(mesh, pages, plan)?;
        self.accumulate_prepared(pages, plan, prepared)
    }

    /// [`PathTracer::accumulate`] over [`Prepared`] inputs.
    fn accumulate_prepared(
        &self,
        pages: &[&Page],
        plan: Plan,
        prepared: Prepared<'_>,
    ) -> Result<Done> {
        let Some(PreparedParts { at, work, sums, prep }) = prepared.0 else {
            return Ok(Done::Sums(pages.iter().map(|p| Accumulator::covered(p)).collect()));
        };
        let chunk = self.chunk;
        let mut times = PathTimes { prep, ..Default::default() };
        if let Some(sums) = sums {
            // No texel is ever done and the sums stay on the device: the
            // passes go back to back, a few ahead of the one waited for.
            let all: Vec<u32> = (0..count(at.len())).collect();
            let mut ahead: std::collections::VecDeque<wgpu::SubmissionIndex> = std::collections::VecDeque::new();
            for pass in 0..plan.passes {
                crate::pace::progress(pass as usize, plan.passes as usize);
                for (c, chosen) in all.chunks(chunk).enumerate() {
                    if ahead.len() >= DEVICE_AHEAD {
                        let started = Instant::now();
                        let index = ahead.pop_front().expect("a pass ahead");
                        self.tracer
                            .device()
                            .poll(wgpu::PollType::Wait {
                                submission_index: Some(index),
                                timeout: None,
                            })
                            .expect("wait for the light bake paths");
                        times.wait += started.elapsed();
                    }
                    let started = Instant::now();
                    let first = count(c * chunk);
                    match self.submit_to(&work, chosen, pass, Sink::Device(&sums, first)) {
                        Submitted::Device(index) => ahead.push_back(index),
                        Submitted::Read(_) => unreachable!("a pass on the device reads nothing back"),
                    }
                    times.submit += started.elapsed();
                }
            }
            // `finish` waits for the passes still ahead, then its own.
            let started = Instant::now();
            let layers = sums.finish(pages, &at);
            times.read = started.elapsed();
            self.add_times(times);
            return Ok(Done::Layers(layers));
        }
        self.add_times(times);
        let mut accs: Vec<Accumulator> = pages.iter().map(|p| Accumulator::covered(p)).collect();
        if !plan.relative && plan.bar < 0.0 {
            // No texel is ever done: every pass takes every texel, so the
            // passes go ahead of the sums, a read-back buffer each.
            let all: Vec<u32> = (0..count(at.len())).collect();
            let slots = work.reads.len();
            let mut flights: std::collections::VecDeque<(Flight, usize)> = std::collections::VecDeque::new();
            let mut submitted = 0usize;
            for pass in 0..plan.passes {
                crate::pace::progress(pass as usize, plan.passes as usize);
                for (c, chosen) in all.chunks(chunk).enumerate() {
                    if flights.len() == slots {
                        let (f, first) = flights.pop_front().expect("a pass in flight");
                        self.collect(&work, f, |bytes| add_samples(&mut accs, first, bytes));
                    }
                    flights.push_back((self.submit(&work, chosen, pass, submitted % slots), c * chunk));
                    submitted += 1;
                }
            }
            while let Some((f, first)) = flights.pop_front() {
                self.collect(&work, f, |bytes| add_samples(&mut accs, first, bytes));
            }
            return Ok(Done::Sums(accs));
        }
        for pass in 0..plan.passes {
            crate::pace::progress(pass as usize, plan.passes as usize);
            let chosen: Vec<u32> = (0..count(at.len()))
                .filter(|&c| {
                    let (k, i) = at[c as usize];
                    !paths::done(&accs[k], i, plan)
                })
                .collect();
            if chosen.is_empty() {
                break;
            }
            for part in chosen.chunks(chunk) {
                let f = self.submit(&work, part, pass, 0);
                self.collect(&work, f, |bytes| {
                    for (&c, b) in part.iter().zip(bytes.chunks_exact(SAMPLE_BYTES)) {
                        let (k, i) = at[c as usize];
                        accs[k].add(i, &sample_of(b));
                    }
                });
            }
        }
        Ok(Done::Sums(accs))
    }
}

#[cfg(test)]
mod tests;
