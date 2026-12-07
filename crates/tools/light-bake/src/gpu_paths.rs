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
use crate::accumulate::{Accumulator, BakedPage, SunInput};
use crate::gpu::{self, Tracer};
use crate::paths::{self, Lights, Look, Plan, SUN_DISC_DEGREES, Sample, frame_of};
use crate::receivers::{self, Mesh, Page};
use crate::solve::Solved;
use crate::transport::{Cell, Transport};
use crate::{Sources, V3, World, add, scale, unit};
use anyhow::{Result, bail, ensure};
use bytemuck::{Pod, Zeroable};
use std::sync::atomic::{AtomicU64, Ordering};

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

/// The most the CPU holds per pass's chunk of [`CHUNK`] paths read back:
/// the `Sample`s made from the mapped samples in place.
pub(crate) const READ_BACK_BYTES: usize = CHUNK * std::mem::size_of::<Sample>();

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
        b.u(0);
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
    read: wgpu::Buffer,
    generate: wgpu::BindGroup,
    shade: wgpu::BindGroup,
    resolve: wgpu::BindGroup,
    emit: wgpu::BindGroup,
}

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
        })
    }

    /// Covered texel `i` of `page` as `generate` reads it, and its 16
    /// footprint points (`receivers::footprint_at`).
    fn texel(&self, mesh: &Mesh, page: &Page, i: usize) -> (TexelIn, [f32; POINT_FLOATS]) {
        let w = page.size[0] as usize;
        let (x, y) = ((i % w) as u32, (i / w) as u32);
        let t = &page.texels[i];
        let mut points = [0.0f32; POINT_FLOATS];
        for k in 0..receivers::FOOTPRINT {
            points[3 * k..3 * k + 3].copy_from_slice(&receivers::footprint_at(mesh, page, x, y, k));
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
            queue.submit([]);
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
        let read = plain(
            device,
            "light bake paths read back",
            slots * 32,
            wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        );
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
            read,
        })
    }

    /// One pass over the texels `chosen` (indices into the page's covered
    /// texels): each one's sample, in order.
    fn run(&self, work: &Work, chosen: &[u32], pass: u32) -> Vec<Sample> {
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
        let trace = self.tracer.bind(&work.rays, &work.hits, n);
        let shadow =
            (self.stride > 0).then(|| self.tracer.bind(&work.shadows, &work.shadow_hits, n * self.stride));
        let mut encoder = device.create_command_encoder(&Default::default());
        dispatch(&mut encoder, &self.generate, &work.generate, g);
        for depth in 0..3 {
            self.tracer.record(&mut encoder, &trace);
            dispatch(&mut encoder, &self.shade, &work.shade, g);
            if let Some(s) = shadow.as_ref().filter(|_| depth < 2) {
                self.tracer.record(&mut encoder, s);
                dispatch(&mut encoder, &self.resolve, &work.resolve, g);
            }
        }
        dispatch(&mut encoder, &self.emit, &work.emit, g);
        let size = u64::from(n) * 32;
        encoder.copy_buffer_to_buffer(&work.samples, 0, &work.read, 0, size);
        queue.submit([encoder.finish()]);
        let slice = work.read.slice(..size);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("map the light bake samples"));
        self.tracer.wait();
        // Read in place: the CPU holds only the `Sample`s
        // ([`READ_BACK_BYTES`]).
        let out: Vec<Sample> = {
            let mapped = slice.get_mapped_range().expect("mapped");
            mapped
                .chunks_exact(std::mem::size_of::<GpuSample>())
                .map(|b| {
                    let s: GpuSample = bytemuck::pod_read_unaligned(b);
                    Sample {
                        dir: s.dir,
                        radiance: s.radiance,
                        buried: s.buried != 0,
                    }
                })
                .collect()
        };
        work.read.unmap();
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
        let acc = self
            .accumulate(mesh, &[page], plan)?
            .pop()
            .expect("one page in, one out");
        Ok(acc.finish(page, sun))
    }

    /// [`PathTracer::bake_page`] over several pages at once, with no sun
    /// layer: a pass takes one sample of every texel of every page that is
    /// not done, in the same chunks of [`CHUNK`] paths, so small pages
    /// share a submission and its read back. A path's numbers come from
    /// its texel's key and the pass alone, so each page's layers are the
    /// ones it bakes alone.
    pub fn bake_pages(&self, mesh: &Mesh, pages: &[&Page], plan: Plan) -> Result<Vec<BakedPage>> {
        let accs = self.accumulate(mesh, pages, plan)?;
        Ok(accs
            .into_iter()
            .zip(pages)
            .map(|(acc, page)| acc.finish(page, None))
            .collect())
    }

    /// The passes over `pages`' covered texels: each page's sums.
    fn accumulate(&self, mesh: &Mesh, pages: &[&Page], plan: Plan) -> Result<Vec<Accumulator>> {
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
        let mut accs: Vec<Accumulator> = pages.iter().map(|p| Accumulator::covered(p)).collect();
        if at.is_empty() {
            return Ok(accs);
        }
        let work = self.work(at.len(), at.len().min(CHUNK), |first, n| {
            crate::transport::par_map(n, |c| {
                let (k, i) = at[first + c];
                self.texel(mesh, pages[k], i)
            })
        })?;
        for pass in 0..plan.passes {
            let chosen: Vec<u32> = (0..count(at.len()))
                .filter(|&c| {
                    let (k, i) = at[c as usize];
                    !paths::done(&accs[k], i, plan)
                })
                .collect();
            if chosen.is_empty() {
                break;
            }
            for chunk in chosen.chunks(CHUNK) {
                for (&c, s) in chunk.iter().zip(self.run(&work, chunk, pass)) {
                    let (k, i) = at[c as usize];
                    accs[k].add(i, &s);
                }
            }
        }
        Ok(accs)
    }
}

#[cfg(test)]
mod tests;
