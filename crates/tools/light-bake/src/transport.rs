//! The transport cache's products (live-gi.md, "Transport, offline"):
//! surfels, receivers, probes, their links, the sky senders and the light
//! footprints. Traced once per BSP with no random number: ray sets are
//! low-discrepancy sequences turned by a hash of the point's index.
//!
//! A receiver's and a surfel's rays leave the facet they lie on, lifted by
//! the scale-relative bias (`crate::offset`). A texel receiver's [`RAYS`]
//! spread over its 16 footprint points; a direction of the cosine lobe
//! (about the smooth shading normal) that goes below its origin's facet is
//! dropped and another drawn in its place ([`Tracer::shoot`]), so the rays
//! that count are the lobe above the facet, reweighted, never mirrored.
//!
//! No ray leaves the smooth (Phong) surface above the facet
//! ([`phong_point`]). That surface is the terminator fix's (Hanika,
//! "Hacking the shadow terminator"), for a ray that leaves below the
//! facet; every ray kept here leaves above it, which the facet itself
//! never blocks. Over a large triangle with bent vertex normals the Phong
//! surface rises tens of centimetres off the ground, and rays from there
//! saw over the crests and stones that shade it and out of the creases
//! between triangles: lit lines along terrain creases and missing contact
//! shade in the indirect light and sky.
use super::{PointLight, Sources, Tri, V3, World, add, dot, length, scale, sub, unit};
use crate::flat::{Ray, Record};
use anyhow::{Result, ensure};
use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasher, BuildHasherDefault, Hasher};
use std::time::{Duration, Instant};

/// Surfel grid cell, world units.
pub const CELL: f32 = 0.3;
/// Rays per surfel, receiver and probe.
pub const RAYS: u32 = 256;
/// Links kept per point; the weakest are dropped and their weight shared.
pub const MAX_LINKS: usize = 48;
pub const SKY_BINS: usize = 32;
pub const MAX_SURFELS: usize = 150_000;
pub const MAX_RECEIVERS: usize = 500_000;
pub const MAX_PROBES: usize = 8_000;
pub const PROBE_SPACING: f32 = 1.0;
/// Ray origins leave the surface by this much (world units).
const LIFT: f32 = 1e-3;
const SENDER_BITS: u32 = 20;
/// Points whose rays are traced and merged together: one GPU batch of
/// rays. Each point's rays are folded into its links ([`Folded`]) by the
/// worker that merged them, so a run holds its links, not sender maps.
const GATHER_RUN: usize = crate::gpu::BATCH / RAYS as usize;
const _: () = assert!(GATHER_RUN >= 1);
/// Rounds a batch's rays are sent on past hits the cutout lets through
/// ([`Tracer::resolve`]); a ray still going after them is traced on the CPU.
const SEND_ON_ROUNDS: usize = 16;
/// Direction bins a batch's rays are ordered by on the device: 8 by 8
/// octahedral cells ([`order_bin`]).
const ORDER_BINS: usize = 64;

/// The most heap the device's trace holds at once: two runs made ready
/// ([`Prepared`]: shots, rays, their order), one run's hits, and one
/// run's folded links at [`MAX_LINKS`] each, every worker's sender map
/// aside (one point's at a time).
#[cfg(test)]
pub(crate) fn run_bytes() -> usize {
    use std::mem::size_of;
    let rays = GATHER_RUN * RAYS as usize;
    let shots = GATHER_RUN * (size_of::<Shot>() + FOOT_POINTS * size_of::<V3>());
    let prepared = shots + rays * (size_of::<V3>() + 1 + size_of::<Ray>() + 2 * 4);
    let folded = GATHER_RUN * (size_of::<Folded>() + MAX_LINKS * (4 + 4));
    2 * prepared + rays * size_of::<Record>() + folded
}

/// FxHash (rustc's): a multiply and a rotate a word. The trace's maps are
/// keyed by small integers and grid cells, looked up once a ray; SipHash
/// was most of a lookup. Only the speed of a lookup depends on it.
#[derive(Clone, Copy, Default)]
pub(crate) struct Fx(u64);

impl Fx {
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

impl Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for c in bytes.chunks(8) {
            let mut w = [0u8; 8];
            w[..c.len()].copy_from_slice(c);
            self.add(u64::from_le_bytes(w));
        }
    }
    fn write_u8(&mut self, i: u8) {
        self.add(u64::from(i));
    }
    fn write_u32(&mut self, i: u32) {
        self.add(u64::from(i));
    }
    fn write_i32(&mut self, i: i32) {
        self.add(u64::from(i as u32));
    }
    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }
}

pub(crate) type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;

/// Where the transport's time went, for the bake's log line. On the
/// device the CPU's phases (shoot, resolve, fold) run while the device
/// traces the next batch, so `wait` is the time the CPU had nothing to do.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Phases {
    /// The scene's buffers made and put on the device.
    pub setup: Duration,
    pub surfels: Duration,
    /// The smoothed corner normals and facings of the triangles.
    pub smooth: Duration,
    /// The points and rows made for the gathers, between them.
    pub points: Duration,
    /// Ray directions and each batch's order and rays (CPU).
    pub shoot: Duration,
    /// Each batch handed to the device: the rays grouped for the walk
    /// ([`crate::group`]), uploaded and dispatched (`Tracer::submit`).
    pub submit: Duration,
    /// Each batch's buffers (shots, rays, hits, folded runs) dropped.
    pub release: Duration,
    /// Waiting for the device's trace.
    pub wait: Duration,
    /// Hits copied out of the read-back buffer.
    pub readback: Duration,
    /// Cutout tests at hits on masks and the rays sent on past them, less
    /// their waits and read-backs.
    pub resolve: Duration,
    /// Of `resolve`: the cutout tested at hits on materials whose cutout
    /// varies (`Tracer::passing`, the cutout's own test on the CPU).
    pub cutout: Duration,
    /// Of `resolve`: the rays still going after [`SEND_ON_ROUNDS`], traced
    /// on the CPU (`World::closest`, the cutout tested at each hit).
    pub cpu_trace: Duration,
    /// Send-on rounds run, over every batch.
    pub rounds: u64,
    /// Hits merged into links on the CPU (with no device, the CPU's trace
    /// too).
    pub fold: Duration,
    /// Hits merged into links on the device: the fold's slots uploaded and
    /// dispatched, and its rows waited for and read back
    /// ([`FoldOn::Gpu`]).
    pub fold_gpu: Duration,
    /// Each folded point's rows appended, in order, on the calling thread.
    pub sink: Duration,
    /// The surfel cell index made.
    pub index: Duration,
    /// Buried surfels' links mended ([`mend_buried`]).
    pub mend: Duration,
    /// The whole transport, setup to the footprints; what the phases leave
    /// out is the time between them (the scene and the dropped buffers).
    pub total: Duration,
    /// The probe grid laid out.
    pub probes: Duration,
    pub footprints: Duration,
    /// The result put together and the working buffers dropped, after the
    /// footprints.
    pub assemble: Duration,
    pub rays: u64,
    /// Rays sent on past a hit the cutout let through, every round.
    pub sent_on: u64,
    /// Rays traced on the CPU: all of them with no device, else those
    /// still going after [`SEND_ON_ROUNDS`].
    pub cpu_rays: u64,
}

impl std::fmt::Display for Phases {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = |d: Duration| d.as_secs_f64();
        write!(
            f,
            "setup {:.1} s, surfels {:.1}, smooth {:.1}, points {:.1}, shoot {:.1}, submit {:.1}, trace wait {:.1}, readback {:.1}, \
             resolve {:.1} (cutout tests {:.1}, CPU rays {:.1}, {} send-on rounds), fold {:.1}, fold (gpu) {:.1}, \
             release {:.1}, sink {:.1}, index {:.1}, mend {:.1}, probe grid {:.1}, footprints {:.1}, \
             assemble {:.1}; \
             total {:.1}, left over {:.1}; \
             {:.1} M rays, {:.2} M sent on, {:.2} M on the CPU",
            s(self.setup),
            s(self.surfels),
            s(self.smooth),
            s(self.points),
            s(self.shoot),
            s(self.submit),
            s(self.wait),
            s(self.readback),
            s(self.resolve),
            s(self.cutout),
            s(self.cpu_trace),
            self.rounds,
            s(self.fold),
            s(self.fold_gpu),
            s(self.release),
            s(self.sink),
            s(self.index),
            s(self.mend),
            s(self.probes),
            s(self.footprints),
            s(self.assemble),
            s(self.total),
            s(self.total.saturating_sub(
                self.setup + self.surfels + self.smooth + self.points + self.shoot + self.submit + self.wait + self.readback + self.resolve
                    + self.fold + self.fold_gpu + self.release + self.sink + self.index + self.mend + self.probes + self.footprints + self.assemble
            )),
            self.rays as f64 / 1e6,
            self.sent_on as f64 / 1e6,
            self.cpu_rays as f64 / 1e6,
        )
    }
}

/// One link: a sender, a weight in 1/256 steps and a gate, in 32 bits.
pub fn pack(sender: u32, units: u32, gate: u8) -> u32 {
    debug_assert!(sender < 1 << SENDER_BITS && (1..=256).contains(&units) && gate < 16);
    sender | (units - 1) << SENDER_BITS | u32::from(gate) << 28
}
pub fn sender(link: u32) -> usize {
    (link & ((1 << SENDER_BITS) - 1)) as usize
}
pub fn weight(link: u32) -> f32 {
    (((link >> SENDER_BITS) & 0xff) + 1) as f32 / RAYS as f32
}
pub fn gate(link: u32) -> u8 {
    (link >> 28) as u8
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surfel {
    pub position: V3,
    pub normal: V3,
    pub area: f32,
    pub albedo: V3,
    pub emission: V3,
    pub glow: Option<u32>,
    pub cluster: u32,
    pub cell: Cell,
}

/// A surfel's grid cell: cluster, facing (the normal's major axis and
/// sign, 0..6) and the integer cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cell {
    pub cluster: u32,
    pub facing: u8,
    pub at: [i32; 3],
}

impl Cell {
    pub fn of(cluster: u32, normal: V3, p: V3, size: f32) -> Self {
        Self::facing(cluster, facing_of(normal), p, size)
    }

    /// The cell of `p` with a facing already known ([`facing_of`]).
    pub fn facing(cluster: u32, facing: u8, p: V3, size: f32) -> Self {
        Self {
            cluster,
            facing,
            at: p.map(|x| (x / size).floor() as i32),
        }
    }
}

/// A normal's facing: its major axis and sign, 0..6, ties to the later.
pub fn facing_of(normal: V3) -> u8 {
    let k = (0..3)
        .max_by(|&i, &j| normal[i].abs().total_cmp(&normal[j].abs()))
        .unwrap();
    (k * 2 + usize::from(normal[k] < 0.0)) as u8
}

/// Where a receiver's result is read: a texel of a lightmap page, or a
/// vertex lit per vertex.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum At {
    Texel { page: u32, x: u16, y: u16 },
    Vertex { run: u32, index: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Receiver {
    pub position: V3,
    /// The shading normal: the structure's vertex normals interpolated at
    /// the texel (the winding normal where the part has none). It sets the
    /// cosine lobe and the sun's and lights' facing.
    pub normal: V3,
    /// The triangle's winding normal: the side of the surface the receiver
    /// is on. A ray of its lobe below this plane is dropped.
    pub geometric: V3,
    pub cluster: u32,
    pub chart: u32,
    pub at: At,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Probe {
    pub position: V3,
    pub cluster: u32,
    /// Mean hit distance in 16 octahedral bins (4 by 4).
    pub distance: [f32; 16],
}

/// Links in compressed rows: point `i`'s are `packed[offsets[i]..offsets[i + 1]]`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Links {
    pub offsets: Vec<u32>,
    pub packed: Vec<u32>,
}

impl Links {
    pub fn of(&self, i: usize) -> &[u32] {
        &self.packed[self.offsets[i] as usize..self.offsets[i + 1] as usize]
    }
    pub fn len(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Each point's links as the trace merges them ([`Tracer::gather_all`]
/// hands each point's [`Folded`] over in order): the rows, the
/// link directions when kept (probes), and the rays that met a back face
/// or found no sender.
struct Rows {
    links: Links,
    dirs: Vec<[i16; 2]>,
    back: u64,
    lost: u64,
}

impl Rows {
    fn new(points: usize) -> Self {
        let mut offsets = Vec::with_capacity(points + 1);
        offsets.push(0);
        Self {
            links: Links {
                offsets,
                packed: Vec::new(),
            },
            dirs: Vec::new(),
            back: 0,
            lost: 0,
        }
    }

    fn push(&mut self, f: &Folded, keep_dirs: bool) {
        self.back += u64::from(f.back);
        self.lost += u64::from(f.lost);
        self.links.packed.extend_from_slice(&f.links);
        let end = u32::try_from(self.links.packed.len()).expect("under 4 G links");
        self.links.offsets.push(end);
        if keep_dirs {
            self.dirs.extend_from_slice(&f.dirs);
        }
    }
}

/// Per placed light, the surfels it reaches and the share of its unit
/// strength each takes (falloff times facing, shadowed by the level).
#[derive(Clone, Debug, PartialEq)]
pub struct Footprint {
    pub light: u32,
    pub entries: Vec<(u32, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transport {
    pub surfels: Vec<Surfel>,
    pub surfel_links: Links,
    pub receivers: Vec<Receiver>,
    pub receiver_links: Links,
    pub probes: Vec<Probe>,
    pub probe_links: Links,
    /// Each probe link's mean direction, octahedral, in snorm16 pairs.
    pub probe_dirs: Vec<[i16; 2]>,
    pub skies: u32,
    pub sky_dirs: Vec<V3>,
    pub footprints: Vec<Footprint>,
    /// What the trace found: rays that met a back face, and those whose
    /// hit had no surfel (both dark).
    pub back_rays: u64,
    /// `back_rays` by the origin of the ray: surfels, receivers, probes.
    pub back_by_origin: [u64; 3],
    pub lost_rays: u64,
    /// The surfel grid's cell size: [`CELL`], or coarser where the BSP
    /// would be over [`MAX_SURFELS`] at it.
    pub cell: f32,
}

impl Transport {
    /// Index of sky sender `bin` of sky `sky`.
    pub fn sky_sender(&self, sky: u32, bin: usize) -> usize {
        self.surfels.len() + sky as usize * SKY_BINS + bin
    }
    pub fn senders(&self) -> usize {
        self.surfels.len() + self.skies as usize * SKY_BINS
    }

    /// The surfel a point of a surface with `normal` in `cluster` belongs to.
    pub fn surfel_at(
        &self,
        index: &HashMap<Cell, u32>,
        cluster: u32,
        normal: V3,
        p: V3,
    ) -> Option<u32> {
        nearest_surfel(&self.surfels, index, Cell::of(cluster, normal, p, self.cell), p)
    }

    pub fn cell_index(&self) -> HashMap<Cell, u32> {
        self.surfels
            .iter()
            .enumerate()
            .map(|(i, s)| (s.cell, i as u32))
            .collect()
    }
}

fn nearest_surfel<S: BuildHasher>(
    surfels: &[Surfel],
    index: &HashMap<Cell, u32, S>,
    cell: Cell,
    p: V3,
) -> Option<u32> {
    if let Some(&i) = index.get(&cell) {
        return Some(i);
    }
    let mut best: Option<(f32, u32)> = None;
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                let at = [cell.at[0] + dx, cell.at[1] + dy, cell.at[2] + dz];
                if let Some(&i) = index.get(&Cell { at, ..cell }) {
                    let d = length(sub(surfels[i as usize].position, p));
                    if best.is_none_or(|(bd, bi)| d < bd || (d == bd && i < bi)) {
                        best = Some((d, i));
                    }
                }
            }
        }
    }
    best.map(|(_, i)| i)
}

/// What the bake needs to trace: the level, its sources and receivers,
/// where a point's cluster is (for probes; `None` takes every point), and
/// the device the rays are traced on (`None`: the CPU).
pub struct Inputs<'a, 'w> {
    pub world: &'a World<'w>,
    pub sources: &'a Sources,
    pub receivers: Vec<Receiver>,
    pub cluster_of: Option<&'a (dyn Fn(V3) -> Option<u32> + Sync)>,
    pub gpu: Option<(&'a wgpu::Device, &'a wgpu::Queue)>,
}

/// Traces the transport. On a device the rays go in batches through
/// `gpu::Tracer`, a material whose cutout varies traced there with the
/// grid the cutout gives (`Cutout::sampled`), or as solid when it gives none:
/// a ray whose hit on one the cutout lets through is sent on past it, on the
/// device. Both give the CPU's links but for a ray the device's float
/// rounding parts at an edge.
pub fn build(inputs: Inputs<'_, '_>) -> Result<Transport> {
    build_timed(inputs).map(|(t, _)| t)
}

/// [`build`], with where its time went.
pub fn build_timed(inputs: Inputs<'_, '_>) -> Result<(Transport, Phases)> {
    build_timed_on(inputs, FoldOn::Gpu)
}

/// Where the hits are folded into links. The CPU's fold ([`Gathered`]) is
/// the reference the device's (`gpu_fold`) is held to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FoldOn {
    /// On the device when there is one (the CPU's with none).
    #[default]
    Gpu,
    /// On the CPU, every core.
    Cpu,
}

/// [`build_timed`] with the fold's place chosen.
pub fn build_timed_on(inputs: Inputs<'_, '_>, fold: FoldOn) -> Result<(Transport, Phases)> {
    let Inputs {
        world,
        sources,
        receivers,
        cluster_of,
        gpu,
    } = inputs;
    let mut phases = Phases::default();
    let whole = Instant::now();
    let started = Instant::now();
    let device = gpu.map(|(device, queue)| Device::new(world, device, queue));
    let device = device.as_ref();
    phases.setup = started.elapsed();
    ensure!(
        receivers.len() <= MAX_RECEIVERS,
        "{} receivers, over the cap of {MAX_RECEIVERS}",
        receivers.len()
    );
    let started = Instant::now();
    let smooth = smooth_normals(&world.tris);
    let facings = smooth_facings(&smooth);
    phases.smooth = started.elapsed();
    let started = Instant::now();
    let (surfels, anchors, cell) = surfels(world, &smooth)?;
    phases.surfels = started.elapsed();
    let started = Instant::now();
    let index: FxMap<Cell, u32> = surfels
        .iter()
        .enumerate()
        .map(|(i, s)| (s.cell, i as u32))
        .collect();
    phases.index = started.elapsed();
    let sky_dirs = fibonacci(SKY_BINS);
    let sky_table = SkyTable::new(&sky_dirs);
    if let (Some(device), Some((dev, queue)), FoldOn::Gpu) = (device, gpu, fold) {
        let started = Instant::now();
        let tables = fold_tables(world, &surfels, &smooth, &facings, cell, &sky_dirs, &sky_table);
        let _ = device.folder.set(crate::gpu_fold::Folder::new(dev, queue, tables));
        phases.index += started.elapsed();
    }
    let tracer = Tracer {
        world,
        sources,
        surfels: &surfels,
        index: &index,
        cell,
        sky_dirs: &sky_dirs,
        sky_table: &sky_table,
        smooth: &smooth,
        facings: &facings,
    };
    let started = Instant::now();
    let surfel_points: Vec<Point> = surfels
        .iter()
        .zip(&anchors)
        .enumerate()
        .map(|(i, (s, &(tri, w)))| Point {
            p: s.position,
            normal: Some(s.normal),
            geometric: world.tris[tri as usize].normal().or(Some(s.normal)),
            cluster: s.cluster,
            seed: i as u32 ^ 0x5u32 << 28,
            anchor: Some((tri, w)),
            foot: None,
        })
        .collect();
    drop(anchors);
    let mut surfel_rows = Rows::new(surfel_points.len());
    let mut surfel_back: Vec<u32> = Vec::with_capacity(surfel_points.len());
    // The progress a paced bake prints (`pace`): the surfels' and the
    // receivers' gathers by their points, the probes after them.
    phases.points += started.elapsed();
    let split = surfel_points.len() as f32 / (surfel_points.len() + receivers.len()).max(1) as f32;
    let span = crate::pace::span(0.0, split);
    tracer.gather_all(&surfel_points, device, &mut phases, false, &mut |_, f| {
        surfel_back.push(f.back);
        surfel_rows.push(&f, false);
    });
    drop(span);
    let span = crate::pace::span(split, 1.0);
    drop(surfel_points);
    let started = Instant::now();
    surfel_rows.links = mend_buried(&surfels, &index, &surfel_rows.links, &surfel_back);
    phases.mend = started.elapsed();
    drop(surfel_back);
    let started = Instant::now();
    let anchors = receiver_anchors(world, &receivers, device);
    let feet = footprints_of(&receivers);
    phases.shoot += started.elapsed();
    let started = Instant::now();
    let receiver_points: Vec<Point> = receivers
        .iter()
        .enumerate()
        .map(|(i, r)| Point {
            p: r.position,
            normal: Some(r.normal),
            geometric: Some(r.geometric),
            cluster: r.cluster,
            seed: i as u32 ^ 0xau32 << 28,
            anchor: anchors[i],
            foot: feet[i],
        })
        .collect();
    drop((anchors, feet));
    let mut receiver_rows = Rows::new(receiver_points.len());
    phases.points += started.elapsed();
    tracer.gather_all(&receiver_points, device, &mut phases, false, &mut |_, f| receiver_rows.push(&f, false));
    drop((receiver_points, span));
    let (probes, probe_rows) = probes(world, &tracer, cluster_of, device, &mut phases);
    let back_by_origin = [surfel_rows.back, receiver_rows.back, probe_rows.back];
    let lost_rays = surfel_rows.lost + receiver_rows.lost + probe_rows.lost;
    let (surfel_links, receiver_links) = (surfel_rows.links, receiver_rows.links);
    let (probe_links, probe_dirs) = (probe_rows.links, probe_rows.dirs);
    let back_rays = back_by_origin.iter().sum();
    let started = Instant::now();
    let footprints = footprints(world, sources, &surfels);
    phases.footprints = started.elapsed();
    let started = Instant::now();
    drop((index, smooth, facings));
    let transport = Transport {
        surfels,
        surfel_links,
        receivers,
        receiver_links,
        probes,
        probe_links,
        probe_dirs,
        skies: sources.skies,
        sky_dirs,
        footprints,
        back_rays,
        back_by_origin,
        lost_rays,
        cell,
    };
    phases.assemble = started.elapsed();
    phases.total = whole.elapsed();
    Ok((transport, phases))
}

#[derive(Default)]
struct Acc {
    area: f64,
    p: [f64; 3],
    n: [f64; 3],
    albedo: [f64; 3],
    emission: [f64; 3],
    glow: BTreeMap<u32, f64>,
}

/// One sample per occupied cell of the grid, per facing and cluster, over
/// every static triangle; each is the area-weighted mean of what fell in it.
/// Its normal is the mean of the smoothed shading normal ([`smooth_normals`])
/// over its area, not the facets': a faceted cliff's surfels take the sun
/// as one smooth surface, so its bounce paints no triangles on what it lights.
/// The facing that keys its cell is the smoothed normal's too, so a cell of
/// a cliff near 45 degrees is not split into surfels of whole triangles.
/// Its position is on the surface: the sub-centroid of the cell nearest
/// the area-weighted mean, on its facet (the mean itself lies under a bump
/// or off a crease; the smooth surface over it rises off the ground, and
/// the surfel's sun and lamps would be traced from above what shades it). A BSP over [`MAX_SURFELS`] at [`CELL`] takes a coarser grid, each step
/// the root of the overshoot wider, so the surfels fit; the size is returned
/// with them.
fn surfels(world: &World, smooth: &[[V3; 3]]) -> Result<(Vec<Surfel>, Vec<(u32, [f32; 3])>, f32)> {
    let mut size = CELL;
    for _ in 0..8 {
        let count = count_cells(world, smooth, size);
        if count <= MAX_SURFELS {
            let cells = surfel_cells(world, smooth, size);
            let (surfels, anchors) = finish_surfels(world, smooth, cells, size);
            return Ok((surfels, anchors, size));
        }
        size *= ((count as f32 / MAX_SURFELS as f32).sqrt() * 1.05).max(1.05);
    }
    anyhow::bail!("over the cap of {MAX_SURFELS} surfels even at a {size:.2} unit grid")
}

/// Cosine of the widest angle between two faces that share a corner and are
/// smoothed together (60 degrees): a faceted cliff's triangles join, a wall
/// meeting a floor keeps its edge.
const SMOOTH_COS: f32 = 0.5;

/// Each triangle's corner normals: the area-weighted mean of the face
/// normals of the triangles of its cluster that share the corner's point
/// (welded at 1/1000 of a unit) and face within [`SMOOTH_COS`] of it.
pub(crate) fn smooth_normals(tris: &[Tri]) -> Vec<[V3; 3]> {
    let key = |c: u32, p: V3| (c, p.map(|x| (x * 1000.0).round() as i64));
    let mut at: FxMap<(u32, [i64; 3]), Vec<(V3, f32)>> = FxMap::default();
    for t in tris {
        let Some(n) = t.normal() else { continue };
        for p in t.p {
            at.entry(key(t.cluster, p)).or_default().push((n, t.area()));
        }
    }
    par_map(tris.len(), |i| {
        let t = &tris[i];
        let Some(n) = t.normal() else { return [[0., 0., 1.]; 3] };
        t.p.map(|p| {
            let sum = at[&key(t.cluster, p)]
                .iter()
                .filter(|(m, _)| dot(*m, n) >= SMOOTH_COS)
                .fold([0.0f32; 3], |s, (m, a)| add(s, scale(*m, *a)));
            unit(sum).unwrap_or(n)
        })
    })
}

/// Shards the surfel cells are merged in, by a hash of the cell.
const SHARDS: usize = 64;
/// Runs the triangles are cut into by their sample counts. Fixed, so the
/// sums are the same on every machine.
const SAMPLE_RUNS: usize = 128;

fn shard_of(c: &Cell) -> usize {
    let h = (c.at[0] as u32).wrapping_mul(0x9E37_79B1)
        ^ (c.at[1] as u32).wrapping_mul(0x85EB_CA6B)
        ^ (c.at[2] as u32).wrapping_mul(0xC2B2_AE35)
        ^ c.cluster.wrapping_mul(0x27D4_EB2F)
        ^ u32::from(c.facing);
    ((h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D) >> 26) as usize
}

/// Sub-triangles along a triangle's longest side at grid `size`.
fn cuts(t: &Tri, size: f32) -> usize {
    let longest = (0..3)
        .map(|i| length(sub(t.p[(i + 1) % 3], t.p[i])))
        .fold(0.0f32, f32::max);
    ((longest / (size * 0.5)).ceil() as usize).clamp(1, 96)
}

/// The triangles cut into [`SAMPLE_RUNS`] ranges of about equal samples.
fn sample_runs(world: &World, size: f32) -> Vec<std::ops::Range<usize>> {
    let work: Vec<usize> = world
        .tris
        .iter()
        .map(|t| if t.normal().is_some() { cuts(t, size).pow(2) } else { 0 })
        .collect();
    let each = work.iter().sum::<usize>().div_ceil(SAMPLE_RUNS).max(1);
    let (mut runs, mut from, mut sum) = (Vec::new(), 0, 0);
    for (i, w) in work.iter().enumerate() {
        sum += w;
        if sum >= each {
            runs.push(from..i + 1);
            (from, sum) = (i + 1, 0);
        }
    }
    if from < work.len() {
        runs.push(from..work.len());
    }
    runs
}

/// Every sub-centroid sample of the triangles in `range`: its cell, its
/// triangle, its area, its point and its shading normal.
fn for_samples(
    world: &World,
    smooth: &[[V3; 3]],
    size: f32,
    range: std::ops::Range<usize>,
    mut f: impl FnMut(Cell, &Tri, f64, V3, V3),
) {
    for ti in range {
        let (t, corners) = (&world.tris[ti], &smooth[ti]);
        let Some(n) = t.normal() else { continue };
        let k = cuts(t, size);
        let area = f64::from(t.area()) / (k * k) as f64;
        for (b1, b2) in sub_centroids(k) {
            let p = point(t, b1, b2);
            let shading = std::array::from_fn(|c| {
                corners[0][c] * (1.0 - b1 - b2) + corners[1][c] * b1 + corners[2][c] * b2
            });
            let shading = unit(shading).unwrap_or(n);
            f(Cell::of(t.cluster, shading, p, size), t, area, p, shading);
        }
    }
}

/// How many cells the grid at `size` fills: each run's cells, merged by
/// shard, every step on every core.
fn count_cells(world: &World, smooth: &[[V3; 3]], size: f32) -> usize {
    type Set = std::collections::HashSet<Cell, BuildHasherDefault<Fx>>;
    let runs = sample_runs(world, size);
    let parts: Vec<Vec<Vec<Cell>>> = par_each(runs.len(), |r| {
        let mut sets: Vec<Set> = (0..SHARDS).map(|_| Set::default()).collect();
        for_samples(world, smooth, size, runs[r].clone(), |cell, _, _, _, _| {
            sets[shard_of(&cell)].insert(cell);
        });
        sets.into_iter().map(|s| s.into_iter().collect()).collect()
    });
    par_each(SHARDS, |s| {
        let mut set = Set::default();
        for part in &parts {
            set.extend(part[s].iter().copied());
        }
        set.len()
    })
    .into_iter()
    .sum()
}

impl Acc {
    fn merge(&mut self, o: Acc) {
        self.area += o.area;
        for c in 0..3 {
            self.p[c] += o.p[c];
            self.n[c] += o.n[c];
            self.albedo[c] += o.albedo[c];
            self.emission[c] += o.emission[c];
        }
        for (g, a) in o.glow {
            *self.glow.entry(g).or_default() += a;
        }
    }
}

/// The cells of the grid at `size`, summed by run on every core and merged
/// by shard in run order.
fn surfel_cells(world: &World, smooth: &[[V3; 3]], size: f32) -> BTreeMap<Cell, Acc> {
    let runs = sample_runs(world, size);
    let parts: Vec<Vec<FxMap<Cell, Acc>>> = par_each(runs.len(), |r| {
        let mut maps: Vec<FxMap<Cell, Acc>> = (0..SHARDS).map(|_| FxMap::default()).collect();
        for_samples(world, smooth, size, runs[r].clone(), |cell, t, area, p, shading| {
            let m = &world.materials[t.material as usize];
            let a = maps[shard_of(&cell)].entry(cell).or_default();
            a.area += area;
            for c in 0..3 {
                a.p[c] += area * f64::from(p[c]);
                a.n[c] += area * f64::from(shading[c]);
                a.albedo[c] += area * f64::from(m.albedo[c]);
                a.emission[c] += area * f64::from(m.emission[c]);
            }
            if let Some(g) = m.glow {
                *a.glow.entry(g).or_default() += area;
            }
        });
        maps
    });
    let mut by_shard: Vec<std::sync::Mutex<Vec<FxMap<Cell, Acc>>>> =
        (0..SHARDS).map(|_| Default::default()).collect();
    for part in parts {
        for (s, m) in part.into_iter().enumerate() {
            by_shard[s].get_mut().unwrap().push(m);
        }
    }
    let merged: Vec<Vec<(Cell, Acc)>> = par_each(SHARDS, |s| {
        let mut maps = std::mem::take(&mut *by_shard[s].lock().unwrap()).into_iter();
        let mut all = maps.next().unwrap_or_default();
        for m in maps {
            for (cell, a) in m {
                all.entry(cell).or_default().merge(a);
            }
        }
        all.into_iter().collect()
    });
    merged.into_iter().flatten().collect()
}

/// The surfels of `cells`, and each one's anchor: the triangle and
/// barycentrics of its sub-centroid nearest the cell's mean, which is its
/// position. A second walk of the triangles'
/// sub-centroids, as [`surfel_cells`] cuts them, on every core, finds it.
fn finish_surfels(
    world: &World,
    smooth: &[[V3; 3]],
    cells: BTreeMap<Cell, Acc>,
    size: f32,
) -> (Vec<Surfel>, Vec<(u32, [f32; 3])>) {
    let cells: Vec<(Cell, Acc)> = cells.into_iter().filter(|(_, a)| a.area > 0.0).collect();
    let means: Vec<V3> = cells
        .iter()
        .map(|(_, a)| a.p.map(|x| (x / a.area) as f32))
        .collect();
    let at: FxMap<Cell, u32> = cells.iter().enumerate().map(|(i, (c, _))| (*c, i as u32)).collect();
    // Per triangle, its sub-centroid nearest each cell's mean of the cells
    // it falls in; the merge keeps the nearest, ties to the lower triangle.
    let found: Vec<Vec<(u32, f32, [f32; 3])>> = par_map(world.tris.len(), |ti| {
        let t = &world.tris[ti];
        let corners = &smooth[ti];
        let Some(n) = t.normal() else { return Vec::new() };
        let longest = (0..3)
            .map(|i| length(sub(t.p[(i + 1) % 3], t.p[i])))
            .fold(0.0f32, f32::max);
        let k = ((longest / (size * 0.5)).ceil() as usize).clamp(1, 96);
        let mut best: Vec<(u32, f32, [f32; 3])> = Vec::new();
        for (b1, b2) in sub_centroids(k) {
            let p = point(t, b1, b2);
            let shading = std::array::from_fn(|c| {
                corners[0][c] * (1.0 - b1 - b2) + corners[1][c] * b1 + corners[2][c] * b2
            });
            let shading = unit(shading).unwrap_or(n);
            let Some(&c) = at.get(&Cell::of(t.cluster, shading, p, size)) else { continue };
            let d = length(sub(p, means[c as usize]));
            let w = [1.0 - b1 - b2, b1, b2];
            match best.iter_mut().find(|b| b.0 == c) {
                Some(b) => {
                    if d < b.1 {
                        *b = (c, d, w);
                    }
                }
                None => best.push((c, d, w)),
            }
        }
        best
    });
    let mut nearest: Vec<(f32, u32, [f32; 3])> = vec![(f32::INFINITY, 0, [1.0 / 3.0; 3]); cells.len()];
    for (ti, list) in found.into_iter().enumerate() {
        for (c, d, w) in list {
            let a = &mut nearest[c as usize];
            if d < a.0 {
                *a = (d, ti as u32, w);
            }
        }
    }
    let anchors: Vec<(u32, [f32; 3])> = nearest.into_iter().map(|(_, t, w)| (t, w)).collect();
    let surfels = cells
        .into_iter()
        .zip(&anchors)
        .map(|((cell, a), &(tri, w))| {
            let mean = |v: [f64; 3]| v.map(|x| (x / a.area) as f32);
            Surfel {
                position: point(&world.tris[tri as usize], w[1], w[2]),
                normal: unit(mean(a.n)).unwrap_or([0., 0., 1.]),
                area: a.area as f32,
                albedo: mean(a.albedo),
                emission: mean(a.emission),
                glow: a
                    .glow
                    .iter()
                    .max_by(|x, y| x.1.total_cmp(y.1).then(y.0.cmp(x.0)))
                    .map(|(&g, _)| g),
                cluster: cell.cluster,
                cell,
            }
        })
        .collect();
    (surfels, anchors)
}

/// The point at barycentrics `w` of `t` on the Phong-tessellated surface
/// its corner normals `corners` describe (Boubekeur and Alexa 2008), where
/// that lies above the triangle; the triangle's own point where it lies
/// on or below it (a concave corner). `receivers::smooth_point` for the
/// transport's triangles, whose corners are [`smooth_normals`].
pub fn phong_point(t: &Tri, corners: &[V3; 3], w: [f32; 3]) -> V3 {
    let x = point(t, w[1], w[2]);
    let Some(flat) = t.normal() else { return x };
    let mut q = [0.0f32; 3];
    for i in 0..3 {
        let n = corners[i];
        let along = dot(sub(x, t.p[i]), n);
        q = add(q, scale(sub(x, scale(n, along)), w[i]));
    }
    if dot(sub(q, x), flat) > 0.0 { q } else { x }
}

/// Each triangle's facing ([`facing_of`]) where its smoothed corner
/// normals all share one, else [`MIXED`]: most hits find their cell with
/// no interpolation.
fn smooth_facings(smooth: &[[V3; 3]]) -> Vec<u8> {
    smooth
        .iter()
        .map(|c| {
            let f = c.map(facing_of);
            if f[0] == f[1] && f[1] == f[2] { f[0] } else { MIXED }
        })
        .collect()
}

/// [`smooth_facings`]' mark for a triangle whose corners face apart.
const MIXED: u8 = u8::MAX;

/// How far above a receiver its anchor ray starts: the receiver lies on
/// its triangle, so a few lifts.
const ANCHOR_REACH: f32 = 4.0 * LIFT;

/// Each receiver's triangle and barycentrics: one short ray down its
/// winding normal from just above it, on the device when there is one,
/// that meets the front of a facet facing as the receiver's does. `None`
/// where none is met: its rays leave the receiver's point, lifted.
fn receiver_anchors(world: &World, receivers: &[Receiver], device: Option<&Device>) -> Vec<Option<(u32, [f32; 3])>> {
    let rays: Vec<Ray> = par_map(receivers.len(), |i| {
        let r = &receivers[i];
        Ray::new(
            crate::offset(r.position, r.geometric, ANCHOR_REACH),
            scale(r.geometric, -1.0),
            2.0 * ANCHOR_REACH + LIFT,
        )
    });
    // A paced bake keeps a few rays off the device (`pace::prefer_cpu`).
    let records: Vec<Record> = match device {
        Some(d) if !crate::pace::prefer_cpu(rays.len()) => d.tracer.trace(&rays),
        _ => par_map(rays.len(), |i| {
            let r = &rays[i];
            Record::of(world.closest(r.origin, r.dir, r.limit))
        }),
    };
    par_map(receivers.len(), |i| {
        let h = records[i].hit()?;
        let t = world.tris.get(h.tri as usize)?;
        (h.front && dot(t.normal()?, receivers[i].geometric) > 0.999)
            .then(|| (h.tri, [1.0 - h.uv[0] - h.uv[1], h.uv[0], h.uv[1]]))
    })
}

/// The longest a footprint's axis may be: a texel of a triangle with
/// almost no UV area is metres across.
const MAX_FOOT: f32 = 2.0 * CELL;

/// Each texel receiver's footprint: the world steps to the next texel in
/// x and in y, from its neighbours of the same page and chart (the one
/// before where the one after is missing), in the plane of its facet.
/// `None` for a vertex receiver or a texel with no neighbour.
fn footprints_of(receivers: &[Receiver]) -> Vec<Option<[V3; 2]>> {
    let at: FxMap<(u32, u16, u16), u32> = receivers
        .iter()
        .enumerate()
        .filter_map(|(i, r)| match r.at {
            At::Texel { page, x, y } => Some(((page, x, y), i as u32)),
            At::Vertex { .. } => None,
        })
        .collect();
    par_map(receivers.len(), |i| {
        let r = &receivers[i];
        let At::Texel { page, x, y } = r.at else { return None };
        let g = r.geometric;
        let step = |dx: i32, dy: i32| -> Option<V3> {
            let side = |s: i32| -> Option<V3> {
                let (nx, ny) = (i32::from(x) + s * dx, i32::from(y) + s * dy);
                let j = *at.get(&(page, u16::try_from(nx).ok()?, u16::try_from(ny).ok()?))?;
                let o = &receivers[j as usize];
                (o.chart == r.chart).then(|| scale(sub(o.position, r.position), s as f32))
            };
            let d = side(1).or_else(|| side(-1))?;
            let d = sub(d, scale(g, dot(d, g)));
            let l = length(d);
            (l > 0.0).then(|| scale(d, l.min(MAX_FOOT) / l))
        };
        match (step(1, 0), step(0, 1)) {
            (Some(ex), Some(ey)) => Some([ex, ey]),
            (Some(ex), None) => Some([ex, super::cross(g, ex)]),
            (None, Some(ey)) => Some([super::cross(ey, g), ey]),
            (None, None) => None,
        }
    })
}

/// The barycentrics of `q`'s projection onto `t`'s plane, clamped into the
/// triangle: a footprint point past an edge stays on its own facet.
fn clamped_bary(t: &Tri, q: V3) -> Option<[f32; 3]> {
    let (e1, e2, d) = (sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0]), sub(q, t.p[0]));
    let (a, b, c) = (dot(e1, e1), dot(e1, e2), dot(e2, e2));
    let (p1, p2) = (dot(d, e1), dot(d, e2));
    let det = a * c - b * b;
    if !(det.abs() > 0.0) {
        return None;
    }
    let w1 = ((c * p1 - b * p2) / det).max(0.0);
    let w2 = ((a * p2 - b * p1) / det).max(0.0);
    let s = w1 + w2;
    let (w1, w2) = if s > 1.0 { (w1 / s, w2 / s) } else { (w1, w2) };
    Some([1.0 - w1 - w2, w1, w2])
}

/// Surfels over half of whose rays met a back face start under a bump or
/// in a crease and gather nothing (CoD:IW's "feeler" rays; Frostbite drops
/// a texel over 50%): each takes the mean of the links of its cell's
/// neighbours of the same cluster and facing that are not, folded to
/// [`MAX_LINKS`]. One with no such neighbour keeps its own.
fn mend_buried(surfels: &[Surfel], index: &FxMap<Cell, u32>, links: &Links, back: &[u32]) -> Links {
    let buried = |i: usize| back.get(i).is_some_and(|&b| b * 2 > RAYS);
    let mended: Vec<Option<Vec<u32>>> = par_map(surfels.len(), |i| {
        if !buried(i) {
            return None;
        }
        let cell = surfels[i].cell;
        let mut g = Gathered::default();
        let mut count = 0u32;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let at = [cell.at[0] + dx, cell.at[1] + dy, cell.at[2] + dz];
                    let Some(&j) = index.get(&Cell { at, ..cell }) else { continue };
                    if j as usize == i || buried(j as usize) {
                        continue;
                    }
                    count += 1;
                    for &l in links.of(j as usize) {
                        let units = (weight(l) * RAYS as f32).round() as u32;
                        g.senders.entry(sender(l) as u32).or_insert((0, [0.0; 3])).0 += units;
                    }
                }
            }
        }
        (count > 0).then(|| g.mean_links(count))
    });
    if mended.iter().all(Option::is_none) {
        return links.clone();
    }
    let mut out = Links {
        offsets: Vec::with_capacity(surfels.len() + 1),
        packed: Vec::with_capacity(links.packed.len()),
    };
    out.offsets.push(0);
    for (i, m) in mended.iter().enumerate() {
        out.packed.extend_from_slice(m.as_deref().unwrap_or(links.of(i)));
        out.offsets.push(u32::try_from(out.packed.len()).expect("under 4 G links"));
    }
    out
}


/// Barycentrics `(b1, b2)` of the centroids of a triangle cut into `k * k`.
fn sub_centroids(k: usize) -> impl Iterator<Item = (f32, f32)> {
    let kf = k as f32;
    (0..k).flat_map(move |i| {
        (0..k - i).flat_map(move |j| {
            let up = Some(((i as f32 + 1.0 / 3.0) / kf, (j as f32 + 1.0 / 3.0) / kf));
            let down =
                (j + 1 < k - i).then(|| ((i as f32 + 2.0 / 3.0) / kf, (j as f32 + 2.0 / 3.0) / kf));
            up.into_iter().chain(down)
        })
    })
}

fn point(t: &Tri, b1: f32, b2: f32) -> V3 {
    std::array::from_fn(|c| t.p[0][c] * (1.0 - b1 - b2) + t.p[1][c] * b1 + t.p[2][c] * b2)
}

/// Rays from one point, their hits merged by sender. The links sort the
/// senders by weight and index, so the map's order is not in the answer.
pub struct Gathered {
    senders: FxMap<u32, (u32, V3)>,
    back: u32,
    lost: u32,
    distance: [(f32, u32); 16],
    /// [`Tracer::take_all`]'s scratch, kept between points: the surface
    /// hits waiting for their surfel (ray, cell, position) and the surfels
    /// found.
    todo: Vec<(u32, Cell, V3)>,
    found: Vec<Option<u32>>,
}

/// One point's rays folded: its links and their mean directions, the rays
/// that met a back face or found no sender, and its mean hit distances.
pub(crate) struct Folded {
    links: Vec<u32>,
    dirs: Vec<[i16; 2]>,
    back: u32,
    lost: u32,
    distance: [f32; 16],
}

impl Default for Gathered {
    /// Room for a point's senders up front: the map would grow through
    /// seven sizes to reach it, each a rehash.
    fn default() -> Self {
        Self {
            senders: FxMap::with_capacity_and_hasher(RAYS as usize / 2, Default::default()),
            back: 0,
            lost: 0,
            distance: [(0.0, 0); 16],
            todo: Vec::with_capacity(RAYS as usize),
            found: Vec::with_capacity(RAYS as usize),
        }
    }
}

/// Points a worker folds with one [`Gathered`] (its map's allocation kept).
const FOLD_RUN: usize = 32;

/// `fold(g, i)` for `i` in `0..n`, in order, over every core: each worker
/// takes [`FOLD_RUN`] points at a time and clears one [`Gathered`] between
/// them, rather than allocating a sender map a point. A fold reads only the
/// map's contents (its links sort by count then sender), so the result is
/// the one a fresh map a point gives.
fn par_fold(n: usize, fold: impl Fn(&mut Gathered, usize) -> Folded + Sync) -> Vec<Folded> {
    par_each(n.div_ceil(FOLD_RUN), |run| {
        let mut g = Gathered::default();
        (run * FOLD_RUN..((run + 1) * FOLD_RUN).min(n))
            .map(|i| {
                g.clear();
                fold(&mut g, i)
            })
            .collect::<Vec<Folded>>()
    })
    .into_iter()
    .flatten()
    .collect()
}

impl Gathered {
    /// Empty, the map's room kept.
    fn clear(&mut self) {
        self.senders.clear();
        self.back = 0;
        self.lost = 0;
        self.distance = [(0.0, 0); 16];
    }

    /// Its links ([`Gathered::links`]); senders under `surfels` are
    /// surfels, the rest the sky's bins.
    fn fold(&self, surfels: u32) -> Folded {
        let (links, dirs) = self.links(surfels);
        Folded {
            links,
            dirs,
            back: self.back,
            lost: self.lost,
            distance: self.distances(),
        }
    }

    /// The links and each link's mean direction. Past [`MAX_LINKS`] the
    /// weakest are dropped, each one's rays given to the kept sender of
    /// its kind (surfel or sky, by `surfels`) nearest it in direction.
    ///
    /// Shared by all the kept in proportion, the dropped rays went to the
    /// strong senders: the near walls, whose rays meet a few surfels many
    /// times. A far wall's rays spread over many surfels a few rays each,
    /// the most dropped, so its light fell to the walls beside the point
    /// (a shaft's bounce on the walls beside the lit one instead of opposite it).
    fn links(&self, surfels: u32) -> (Vec<u32>, Vec<[i16; 2]>) {
        let total: u32 = self.senders.values().map(|v| v.0).sum();
        self.links_to(total, Some(surfels))
    }

    /// The links of the mean of `count` points whose units `senders` sums
    /// ([`mend_buried`]): their units summing to the mean's, a dropped
    /// sender's shared by the kept in proportion (the rows hold no
    /// directions).
    fn mean_links(&self, count: u32) -> Vec<u32> {
        let total: u32 = self.senders.values().map(|v| v.0).sum();
        let mean = (f64::from(total) / f64::from(count.max(1))).round() as u32;
        self.links_to(mean.min(RAYS), None).0
    }

    /// The links whose units sum to `total`: past [`MAX_LINKS`], each
    /// dropped sender's count given to the nearest kept one of its kind
    /// when `surfels` parts the kinds ([`Gathered::links`]), else the
    /// counts kept in proportion.
    fn links_to(&self, total: u32, surfels: Option<u32>) -> (Vec<u32>, Vec<[i16; 2]>) {
        let mut kept: Vec<(u32, u32, V3)> =
            self.senders.iter().map(|(&s, &(n, d))| (s, n, d)).collect();
        kept.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let dropped = kept.split_off(kept.len().min(MAX_LINKS));
        if let Some(surfels) = surfels {
            let way = |d: V3| unit(d).unwrap_or([0., 0., 1.]);
            for (s, n, d) in dropped {
                let to = way(d);
                let near = |same: bool| {
                    kept.iter()
                        .enumerate()
                        .filter(|(_, k)| !same || (k.0 < surfels) == (s < surfels))
                        .max_by(|(_, a), (_, b)| dot(way(a.2), to).total_cmp(&dot(way(b.2), to)).then(b.0.cmp(&a.0)))
                        .map(|(j, _)| j)
                };
                let j = near(true).or_else(|| near(false)).expect("links keep a sender when they drop one");
                kept[j].1 += n;
                kept[j].2 = add(kept[j].2, d);
            }
        }
        let kept_total: u32 = kept.iter().map(|k| k.1).sum();
        if kept_total == 0 {
            return (Vec::new(), Vec::new());
        }
        // Largest remainder: the units sum to the rays that found a sender.
        let exact: Vec<f64> = kept
            .iter()
            .map(|k| f64::from(k.1) * f64::from(total) / f64::from(kept_total))
            .collect();
        let mut units: Vec<u32> = exact.iter().map(|e| e.floor() as u32).collect();
        let mut left = total - units.iter().sum::<u32>();

        let mut order: Vec<usize> = (0..kept.len()).collect();
        order.sort_by(|&a, &b| {
            (exact[b] - exact[b].floor())
                .total_cmp(&(exact[a] - exact[a].floor()))
                .then(a.cmp(&b))
        });
        for i in order {
            if left == 0 {
                break;
            }
            units[i] += 1;
            left -= 1;
        }
        let mut links = Vec::new();
        let mut dirs = Vec::new();
        for (k, u) in kept.iter().zip(units) {
            if u > 0 {
                links.push(pack(k.0, u.min(RAYS), 0));
                dirs.push(oct_encode(unit(k.2).unwrap_or([0., 0., 1.])));
            }
        }
        (links, dirs)
    }

    fn distances(&self) -> [f32; 16] {
        self.distance
            .map(|(sum, n)| if n == 0 { 0.0 } else { sum / n as f32 })
    }
}

/// Distance kept for a ray that leaves the level.
const SKY_DISTANCE: f32 = 1.0e4;

/// Where each ray of a run is in the grouped batch: ray `k` is input ray
/// `place[k]`, and grouped position `j` holds input ray `order[j]` (`None`:
/// the batch went in as it came).
pub(crate) fn slots(place: &[u32], order: Option<&[u32]>) -> Vec<u32> {
    match order {
        None => place.to_vec(),
        Some(order) => {
            let mut inverse = vec![0u32; order.len()];
            for (j, &i) in order.iter().enumerate() {
                inverse[i as usize] = j as u32;
            }
            par_map(place.len(), |k| inverse[place[k] as usize])
        }
    }
}

/// A run's rows as the device wrote them ([`crate::gpu_fold::Raw`]) as each
/// point's [`Folded`]; a point's directions are kept only with `keep_dirs`.
fn folded_rows(rows: &crate::gpu_fold::Raw, keep_dirs: bool) -> Vec<Folded> {
    use crate::gpu_fold::META;
    (0..rows.points)
        .map(|i| {
            let m = &rows.meta[i * META..(i + 1) * META];
            let n = (m[2] as usize).min(MAX_LINKS);
            let at = i * MAX_LINKS;
            Folded {
                links: rows.links[at..at + n].to_vec(),
                dirs: if keep_dirs {
                    rows.dirs[at..at + n].iter().map(|&w| [w as u16 as i16, (w >> 16) as u16 as i16]).collect()
                } else {
                    Vec::new()
                },
                back: m[0],
                lost: m[1],
                distance: std::array::from_fn(|b| f32::from_bits(m[4 + b])),
            }
        })
        .collect()
}

/// The tables the device's fold looks up ([`crate::gpu_fold::Tables`]): per
/// world triangle its cluster, its facing (or [`MIXED`]) with the card bit
/// at 8 and its place among the mixed triangles' corner normals.
fn fold_tables(
    world: &World,
    surfels: &[Surfel],
    smooth: &[[V3; 3]],
    facings: &[u8],
    cell: f32,
    sky_dirs: &[V3],
    sky_table: &SkyTable,
) -> crate::gpu_fold::Tables {
    let materials = world.tris.iter().map(|t| t.material as usize + 1).max().unwrap_or(0);
    let card: Vec<bool> = (0..materials).map(|m| world.is_card(m as u32)).collect();
    let mut mixed: Vec<f32> = Vec::new();
    let mut tris: Vec<u32> = Vec::with_capacity(world.tris.len() * 3);
    for (i, t) in world.tris.iter().enumerate() {
        let f = facings.get(i).copied().unwrap_or(MIXED);
        let at = if f == MIXED {
            let at = (mixed.len() / 12) as u32;
            for c in smooth.get(i).copied().unwrap_or([[0.0; 3]; 3]) {
                mixed.extend([c[0], c[1], c[2], 0.0]);
            }
            at
        } else {
            0
        };
        tris.extend([t.cluster, u32::from(f) | u32::from(card[t.material as usize]) << 8, at]);
    }
    crate::gpu_fold::Tables::new(surfels, &tris, &mixed, sky_dirs, sky_table.cells(), cell)
}

struct Tracer<'a, 'w> {
    world: &'a World<'w>,
    sources: &'a Sources,
    surfels: &'a [Surfel],
    index: &'a FxMap<Cell, u32>,
    cell: f32,
    sky_dirs: &'a [V3],
    /// The nearest sky bin by direction, without the scan of every bin.
    sky_table: &'a SkyTable,
    /// Each world triangle's smoothed corner normals ([`smooth_normals`]).
    smooth: &'a [[V3; 3]],
    /// Each world triangle's facing by them ([`smooth_facings`]).
    facings: &'a [u8],
}

/// One point's rays, as [`Tracer::gather`] traces them: the lifted
/// origins, the point's sky, the [`RAYS`] directions in order and the
/// origin each leaves from.
struct Shot {
    origins: Vec<V3>,
    sky: Option<u32>,
    dirs: Vec<V3>,
    from: Vec<u8>,
}

impl Shot {
    fn origin(&self, ray: usize) -> V3 {
        self.origins[usize::from(self.from[ray])]
    }
}

/// One run of points made ready for the device: their shots, and the
/// rays ordered by direction ([`order_bin`]) so an invocation group walks
/// the BVH together: `rays[place[k]]` is ray `k % RAYS` of point
/// `k / RAYS`, and `order` is `place`'s inverse.
struct Prepared {
    shots: Vec<Shot>,
    rays: Vec<Ray>,
    place: Vec<u32>,
    order: Vec<u32>,
}

/// A direction's cell of [`ORDER_BINS`]: 8 by 8 over the octahedral map.
fn order_bin(d: V3) -> u8 {
    let [u, v] = oct(d).map(|x| (((x + 1.0) * 4.0) as usize).min(7));
    (v * 8 + u) as u8
}

/// Ray `k` (point `k / RAYS`, ray `k % RAYS`) in `shots`: its origin and
/// direction.
fn ray_of(shots: &[Shot], k: usize) -> (&Shot, V3, V3) {
    let shot = &shots[k / RAYS as usize];
    let i = k % RAYS as usize;
    (shot, shot.origin(i), shot.dirs[i])
}

/// A point the transport gathers at: its position, its shading and
/// winding normals (none for a probe), its cluster, its ray seed, the
/// world triangle and barycentrics it lies on (`None`: its rays leave
/// `p`) and a texel receiver's footprint ([`footprints_of`]).
#[derive(Clone, Copy)]
struct Point {
    p: V3,
    normal: Option<V3>,
    geometric: Option<V3>,
    cluster: u32,
    seed: u32,
    anchor: Option<(u32, [f32; 3])>,
    foot: Option<[V3; 2]>,
}

/// Directions a point may draw to find [`RAYS`] above its facets: four
/// Hammersley sets of [`RAYS`], each shifted a quarter of a stratum, the
/// first the set a point on a flat surface takes.
const CANDIDATES: u32 = 4 * RAYS;

/// Footprint points a texel receiver's rays spread over (4 by 4, as
/// `receivers::FOOTPRINT`).
const FOOT_POINTS: usize = 16;

/// The transport's rays on the GPU (`gpu::Tracer`): every material is
/// traced there with its coverage, a cutout that varies as the grid the
/// cutout gives (`Cutout::sampled`), so the device's alpha test lets a ray
/// through in the trace itself. A material whose cutout varies and gives no
/// grid is traced as solid, and a hit on it is tested with the cutout on
/// the CPU, a ray it lets through sent on past the hit on the device
/// ([`Tracer::resolve`]), so the answer is the CPU's.
struct Device {
    tracer: crate::gpu::Tracer,
    /// Per material: its cutout depends on the point and gave no grid.
    varies: Vec<bool>,
    /// The fold on the device ([`FoldOn::Gpu`]): made once the surfels are,
    /// since its tables hold them. Unset, the CPU folds.
    folder: std::sync::OnceLock<crate::gpu_fold::Folder>,
}

impl Device {
    fn new(world: &World, device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let materials = world
            .tris
            .iter()
            .map(|t| t.material as usize + 1)
            .max()
            .unwrap_or(0)
            .max(world.materials.len());
        // A material whose cutout varies is traced with its own grid on
        // the device when the cutout gives one (`Cutout::sampled`, the
        // grid the main bake's tracer tests); without one it is traced as
        // solid and tested on the CPU at each hit ([`Tracer::resolve`]).
        let mut varies = vec![false; materials];
        let coverage: Vec<crate::mask::Coverage> = (0..materials)
            .map(|m| match world.cutout.uniform(m as u32) {
                Some(false) => crate::mask::Coverage::Empty,
                Some(true) => crate::mask::Coverage::Solid,
                None => world.cutout.sampled(m as u32).unwrap_or_else(|| {
                    varies[m] = true;
                    crate::mask::Coverage::Solid
                }),
            })
            .collect();
        let masks = crate::mask::Masks::new(&coverage);
        let scene = crate::flat::Scene::new(&world.tris, &world.bvh, &masks);
        Self {
            tracer: crate::gpu::Tracer::new(device, queue, &scene),
            varies,
            folder: std::sync::OnceLock::new(),
        }
    }
}

impl Tracer<'_, '_> {
    /// Where `at`'s rays leave from, each with the facet under it: its
    /// anchor's point of the facet, or each of its footprint's 16 points
    /// (projected onto its own facet, clamped into it), lifted by
    /// `crate::offset`; with no anchor, `p` lifted along its winding
    /// normal. Never the smooth surface above the facet (the module's
    /// note).
    fn origins(&self, at: &Point) -> Vec<(V3, V3)> {
        let g = at.geometric.or(at.normal).unwrap_or([0.0, 0.0, 1.0]);
        let Some((tri, w)) = at.anchor else {
            return vec![(crate::offset(at.p, g, LIFT), g)];
        };
        let t = &self.world.tris[tri as usize];
        let facet = t.normal().unwrap_or(g);
        let on = |w: [f32; 3]| (crate::offset(point(t, w[1], w[2]), facet, LIFT), facet);
        let Some([ex, ey]) = at.foot else { return vec![on(w)] };
        (0..FOOT_POINTS)
            .map(|k| {
                let (fx, fy) = (((k % 4) as f32 + 0.5) / 4.0 - 0.5, ((k / 4) as f32 + 0.5) / 4.0 - 0.5);
                let q = add(at.p, add(scale(ex, fx), scale(ey, fy)));
                on(clamped_bary(t, q).unwrap_or(w))
            })
            .collect()
    }

    /// [`RAYS`] rays from `at`: cosine-weighted about its shading normal,
    /// or uniform over the sphere with none (probes, from `p`).
    ///
    /// A surface point's rays leave from its [`Tracer::origins`], ray `i`
    /// from origin `(7 i + h) mod 16` for a hash `h` of the point, which
    /// visits all 16. A direction below the facet under its origin would
    /// only meet that facet: it is dropped, and the next candidate of
    /// [`CANDIDATES`] drawn, so the [`RAYS`] kept are the lobe above the
    /// facets, each weighing `1 / RAYS` (the drop reweighted). On a flat
    /// surface none is dropped and the set is the first Hammersley set.
    /// Should the candidates run out (a facet near edge-on to the shading
    /// normal), the kept rays repeat in order; with none kept, the lobe is
    /// mirrored above the facet.
    fn shoot(&self, at: &Point) -> Shot {
        let shift = [
            hash01(at.seed),
            hash01(at.seed.wrapping_mul(0x9e37_79b9) ^ 0x7f4a_7c15),
        ];
        let sky = self
            .sources
            .cluster_sky
            .get(at.cluster as usize)
            .copied()
            .flatten();
        let hammersley = |c: u32| {
            let (i, set) = (c % RAYS, c / RAYS);
            [
                ((i as f32 + 0.5 + 0.25 * set as f32) / RAYS as f32 + shift[0]).fract(),
                (radical(i) + radical(set) + shift[1]).fract(),
            ]
        };
        let Some(normal) = at.normal else {
            let dirs = (0..RAYS)
                .map(|i| {
                    let u = hammersley(i);
                    let z = 1.0 - 2.0 * u[0];
                    let r = (1.0 - z * z).max(0.0).sqrt();
                    let (s, c) = (std::f32::consts::TAU * u[1]).sin_cos();
                    [r * c, r * s, z]
                })
                .collect();
            return Shot {
                origins: vec![at.p],
                sky,
                dirs,
                from: vec![0; RAYS as usize],
            };
        };
        let origins = self.origins(at);
        let (t, b, n) = basis(normal);
        let lobe = |u: [f32; 2]| -> V3 {
            let r = u[0].sqrt();
            let (s, c) = (std::f32::consts::TAU * u[1]).sin_cos();
            let z = (1.0 - u[0]).max(0.0).sqrt();
            std::array::from_fn(|k| t[k] * r * c + b[k] * r * s + n[k] * z)
        };
        let h = (hash01(at.seed ^ 0x1b87_3593) * FOOT_POINTS as f32) as usize;
        let mut dirs = Vec::with_capacity(RAYS as usize);
        let mut from = Vec::with_capacity(RAYS as usize);
        for c in 0..CANDIDATES {
            if dirs.len() == RAYS as usize {
                break;
            }
            let k = if origins.len() > 1 { (c as usize * 7 + h) % origins.len() } else { 0 };
            let dir = lobe(hammersley(c));
            if dot(dir, origins[k].1) > 0.0 {
                dirs.push(dir);
                from.push(k as u8);
            }
        }
        if dirs.is_empty() {
            let g = origins[0].1;
            for i in 0..RAYS {
                let dir = lobe(hammersley(i));
                let d = 2.0 * dot(dir, g).min(0.0);
                dirs.push(std::array::from_fn(|k| dir[k] - d * g[k]));
                from.push(0);
            }
        }
        for i in 0..RAYS as usize - dirs.len() {
            dirs.push(dirs[i]);
            from.push(from[i]);
        }
        Shot {
            origins: origins.into_iter().map(|o| o.0).collect(),
            sky,
            dirs,
            from,
        }
    }

    /// The rays of `at` traced on the CPU, their hits merged by sender.
    fn gather(&self, at: &Point) -> Gathered {
        let shot = self.shoot(at);
        let mut g = Gathered::default();
        for (i, &dir) in shot.dirs.iter().enumerate() {
            let origin = shot.origin(i);
            let hit = self.world.closest(origin, dir, f32::INFINITY);
            self.take(&mut g, &shot, origin, dir, hit);
        }
        g
    }

    /// Every point's [`Folded`], in order, handed to `sink` with the
    /// point's index: on the CPU, or with `gpu` in batches of
    /// [`crate::gpu::BATCH`] rays on the device. The points go
    /// [`GATHER_RUN`] at a time, each point's sender map folded into its
    /// links by the worker that filled it (`run_bytes`).
    fn gather_all(
        &self,
        points: &[Point],
        gpu: Option<&Device>,
        phases: &mut Phases,
        keep_dirs: bool,
        sink: &mut dyn FnMut(usize, Folded),
    ) {
        if let Some(gpu) = gpu {
            if let Some(folder) = gpu.folder.get() {
                if !gpu.varies.iter().any(|&v| v) && !crate::pace::paced() {
                    return self.gather_resident(points, gpu, folder, phases, keep_dirs, sink);
                }
            }
            return self.gather_device(points, gpu, phases, keep_dirs, sink);
        }
        for (r, run) in points.chunks(GATHER_RUN).enumerate() {
            crate::pace::progress(r * GATHER_RUN, points.len());
            let started = Instant::now();
            let folded = par_map(run.len(), |i| self.gather(&run[i]).fold(self.surfels.len() as u32));
            phases.fold += started.elapsed();
            let rays = (run.len() * RAYS as usize) as u64;
            phases.rays += rays;
            phases.cpu_rays += rays;
            let started = Instant::now();
            for (i, f) in folded.into_iter().enumerate() {
                sink(r * GATHER_RUN + i, f);
            }
            phases.sink += started.elapsed();
        }
    }

    /// [`Tracer::gather_all`] on the device, one run in flight: while the
    /// device traces run `r`, the CPU makes run `r + 1` ready, and once run
    /// `r`'s hits are resolved run `r + 1` goes to the device and the CPU
    /// folds run `r`. No CPU step waits on the device but the collect.
    fn gather_device(
        &self,
        points: &[Point],
        gpu: &Device,
        phases: &mut Phases,
        keep_dirs: bool,
        sink: &mut dyn FnMut(usize, Folded),
    ) {
        let runs: Vec<&[Point]> = points.chunks(GATHER_RUN).collect();
        let mut flight: Option<(usize, Prepared, crate::gpu::Pending)> = None;
        for r in 0..=runs.len() {
            crate::pace::progress(r * GATHER_RUN, points.len());
            let next = runs.get(r).map(|run| {
                let started = Instant::now();
                let prepared = self.prepare(run);
                phases.shoot += started.elapsed();
                prepared
            });
            let done = flight.take().map(|(at, prepared, pending)| {
                let mut records = Vec::with_capacity(prepared.rays.len());
                let c = gpu.tracer.collect(pending, &mut records);
                phases.wait += c.wait;
                phases.readback += c.readback;
                self.resolve(&prepared, &mut records, gpu, phases);
                (at, prepared, records)
            });
            if let Some(prepared) = next {
                phases.rays += prepared.rays.len() as u64;
                let started = Instant::now();
                let pending = gpu.tracer.submit(&prepared.rays);
                phases.submit += started.elapsed();
                flight = Some((r, prepared, pending));
            }
            if let Some((at, prepared, records)) = done {
                let started = Instant::now();
                let folded = if let Some(folder) = gpu.folder.get() {
                    // The records the cutout's rounds left, folded on the
                    // device (a run whose materials vary, or a paced one).
                    let sky: Vec<u32> = prepared.shots.iter().map(|s| s.sky.unwrap_or(crate::gpu_fold::NONE)).collect();
                    let job = folder.start_uploaded(at % 2, &prepared.rays, &records, &prepared.place, &sky, keep_dirs);
                    let rows = folder.finish(job);
                    phases.fold_gpu += started.elapsed();
                    folded_rows(&rows, keep_dirs)
                } else {
                    let folded = par_fold(prepared.shots.len(), |g, i| {
                        let shot = &prepared.shots[i];
                        let first = i * RAYS as usize;
                        // The point's records in one pass first: they lie scattered
                        // by direction order, and loads that do not wait on the
                        // fold's own work overlap their cache misses.
                        let mine: [Record; RAYS as usize] =
                            std::array::from_fn(|j| records[prepared.place[first + j] as usize]);
                        self.take_all(g, shot, &mine);
                        g.fold(self.surfels.len() as u32)
                    });
                    phases.fold += started.elapsed();
                    folded
                };
                let started = Instant::now();
                for (i, f) in folded.into_iter().enumerate() {
                    sink(at * GATHER_RUN + i, f);
                }
                phases.sink += started.elapsed();
                let started = Instant::now();
                drop((prepared, records));
                phases.release += started.elapsed();
            }
        }
    }

    /// [`Tracer::gather_device`] with the hits kept on the device: no
    /// material's cutout is tested on the CPU, so no run's hits are needed
    /// there, and each run's fold (`gpu_fold`) is queued behind its trace.
    /// While the device traces and folds run `r`, the CPU readies run
    /// `r + 1`; run `r`'s rows are read after run `r + 1` is submitted.
    /// Only the folded rows cross to the CPU.
    fn gather_resident(
        &self,
        points: &[Point],
        gpu: &Device,
        folder: &crate::gpu_fold::Folder,
        phases: &mut Phases,
        keep_dirs: bool,
        sink: &mut dyn FnMut(usize, Folded),
    ) {
        let runs: Vec<&[Point]> = points.chunks(GATHER_RUN).collect();
        let mut flight: Option<(usize, crate::gpu_fold::Job)> = None;
        for r in 0..=runs.len() {
            crate::pace::progress(r * GATHER_RUN, points.len());
            let next = runs.get(r).map(|run| {
                let started = Instant::now();
                let prepared = self.prepare(run);
                let grouped = gpu.tracer.group(&prepared.rays);
                // Ray `k` of the run is the grouped batch's `slot[k]`th.
                let slot = slots(&prepared.place, grouped.order());
                let sky: Vec<u32> = prepared.shots.iter().map(|s| s.sky.unwrap_or(crate::gpu_fold::NONE)).collect();
                phases.shoot += started.elapsed();
                (prepared, grouped, slot, sky)
            });
            let job = next.map(|(prepared, grouped, slot, sky)| {
                phases.rays += prepared.rays.len() as u64;
                let started = Instant::now();
                let _pending = gpu.tracer.submit_resident(&prepared.rays, grouped);
                phases.submit += started.elapsed();
                let started = Instant::now();
                let job = gpu
                    .tracer
                    .with_resident(|rays, hits| folder.start(r % 2, rays, hits, &slot, &sky, keep_dirs));
                phases.fold_gpu += started.elapsed();
                let started = Instant::now();
                drop((prepared, slot, sky));
                phases.release += started.elapsed();
                (r, job)
            });
            if let Some((at, job)) = flight.take() {
                let started = Instant::now();
                let rows = folder.finish(job);
                phases.fold_gpu += started.elapsed();
                let folded = folded_rows(&rows, keep_dirs);
                let started = Instant::now();
                for (i, f) in folded.into_iter().enumerate() {
                    sink(at * GATHER_RUN + i, f);
                }
                phases.sink += started.elapsed();
            }
            flight = job;
        }
    }

    /// A run's shots and its rays in direction order: a stable counting
    /// sort by [`order_bin`], so within a bin the rays keep the points'
    /// order (neighbours on the surface) and the device's invocation
    /// groups walk the same nodes. The order changes no ray.
    fn prepare(&self, run: &[Point]) -> Prepared {
        let shots = par_map(run.len(), |i| self.shoot(&run[i]));
        let bins: Vec<u8> = par_map(shots.len(), |i| {
            shots[i].dirs.iter().map(|&d| order_bin(d)).collect::<Vec<u8>>()
        })
        .concat();
        let mut start = [0u32; ORDER_BINS];
        for &b in &bins {
            start[usize::from(b)] += 1;
        }
        let mut at = 0;
        for s in &mut start {
            (*s, at) = (at, at + *s);
        }
        let mut place = vec![0u32; bins.len()];
        let mut order = vec![0u32; bins.len()];
        for (k, &b) in bins.iter().enumerate() {
            let p = start[usize::from(b)];
            start[usize::from(b)] += 1;
            place[k] = p;
            order[p as usize] = k as u32;
        }
        let rays = par_map(order.len(), |p| {
            let (_, origin, dir) = ray_of(&shots, order[p] as usize);
            Ray::new(origin, dir, f32::INFINITY)
        });
        Prepared {
            shots,
            rays,
            place,
            order,
        }
    }

    /// Whether `record` is a hit on a material whose cutout varies (the
    /// device took it as solid) that the cutout lets through: the CPU's
    /// walk would have gone on past it. The cutout reads the material's UV
    /// at the hit's barycentrics as `Bvh::closest` does.
    fn passes(&self, gpu: &Device, record: &Record) -> bool {
        let Some(h) = record.hit() else {
            return false;
        };
        let tri = &self.world.tris[h.tri as usize];
        if !gpu.varies.get(tri.material as usize).copied().unwrap_or(false) {
            return false;
        }
        let uv = std::array::from_fn(|k| {
            tri.uv[0][k] * (1.0 - h.uv[0] - h.uv[1]) + tri.uv[1][k] * h.uv[0] + tri.uv[2][k] * h.uv[1]
        });
        !self.world.cutout.covers(tri.material, uv)
    }

    /// The positions of `among` (all of them when `None`) whose record
    /// [`Tracer::passes`], in order.
    fn passing(&self, gpu: &Device, records: &[Record], among: Option<&[u32]>) -> Vec<u32> {
        const RUN: usize = 1 << 14;
        let n = among.map_or(records.len(), <[u32]>::len);
        par_map(n.div_ceil(RUN), |c| {
            (c * RUN..((c + 1) * RUN).min(n))
                .map(|i| among.map_or(i as u32, |a| a[i]))
                .filter(|&p| self.passes(gpu, &records[p as usize]))
                .collect::<Vec<u32>>()
        })
        .concat()
    }

    /// The CPU's answer for every ray of the run: a hit on a material whose
    /// cutout varies that the cutout lets through is sent on past it on
    /// the device (`flat::Ray::after`: the same origin, so a later hit has
    /// the distance a ray from the origin gives it), round after round;
    /// a ray still going after [`SEND_ON_ROUNDS`] is traced on the CPU.
    fn resolve(&self, prepared: &Prepared, records: &mut [Record], gpu: &Device, phases: &mut Phases) {
        let started = Instant::now();
        let mut device = Duration::ZERO;
        let at = Instant::now();
        let mut open = self.passing(gpu, records, None);
        phases.cutout += at.elapsed();
        for _ in 0..SEND_ON_ROUNDS {
            if open.is_empty() {
                break;
            }
            let again: Vec<Ray> = open
                .iter()
                .map(|&p| prepared.rays[p as usize].after(records[p as usize].t))
                .collect();
            phases.sent_on += again.len() as u64;
            let mut hits = Vec::with_capacity(again.len());
            for chunk in again.chunks(crate::gpu::BATCH) {
                let pending = gpu.tracer.submit(chunk);
                let c = gpu.tracer.collect(pending, &mut hits);
                phases.wait += c.wait;
                phases.readback += c.readback;
                device += c.wait + c.readback;
            }
            for (&p, h) in open.iter().zip(hits) {
                records[p as usize] = h;
            }
            let at = Instant::now();
            open = self.passing(gpu, records, Some(&open));
            phases.cutout += at.elapsed();
            phases.rounds += 1;
        }
        if !open.is_empty() {
            let at = Instant::now();
            phases.cpu_rays += open.len() as u64;
            let hits = par_map(open.len(), |i| {
                let (_, origin, dir) = ray_of(&prepared.shots, prepared.order[open[i] as usize] as usize);
                Record::of(self.world.closest(origin, dir, f32::INFINITY))
            });
            for (&p, h) in open.iter().zip(hits) {
                records[p as usize] = h;
            }
            phases.cpu_trace += at.elapsed();
        }
        phases.resolve += started.elapsed().saturating_sub(device);
    }

    /// The facing of the smoothed normal of world triangle `tri` at the
    /// hit's barycentrics `uv` (of `p[1]` and `p[2]`): its corners' when
    /// they share one ([`smooth_facings`]), else interpolated.
    fn hit_facing(&self, tri: usize, uv: [f32; 2]) -> u8 {
        let f = self.facings.get(tri).copied().unwrap_or(MIXED);
        if f != MIXED {
            return f;
        }
        let c = &self.smooth[tri];
        let w = [1.0 - uv[0] - uv[1], uv[0], uv[1]];
        facing_of(std::array::from_fn(|k| c[0][k] * w[0] + c[1][k] * w[1] + c[2][k] * w[2]))
    }

    /// One ray of `shot` from `origin` along `dir` and its nearest hit,
    /// merged into `g`. A hit's surfel is its cell's by the smoothed
    /// normal at the hit, as the surfels are keyed.
    fn take(&self, g: &mut Gathered, shot: &Shot, origin: V3, dir: V3, hit: Option<crate::bvh::Hit>) {
        let bin = oct_bin(dir);
        match hit {
            None => {
                g.distance[bin].0 += SKY_DISTANCE;
                g.distance[bin].1 += 1;
                let Some(sky) = shot.sky else {
                    g.lost += 1;
                    return;
                };
                // The nearest bin, ties to the lower index.
                let b = self.sky_table.nearest(self.sky_dirs, dir, oct(dir));
                let first_sky = self.surfels.len() as u32;
                let e = g
                    .senders
                    .entry(first_sky + sky * SKY_BINS as u32 + b as u32)
                    .or_insert((0, [0.; 3]));
                e.0 += 1;
                e.1 = add(e.1, dir);
            }
            Some(hit) => {
                g.distance[bin].0 += hit.t;
                g.distance[bin].1 += 1;
                let tri = &self.world.tris[hit.tri as usize];
                // A card's back face is its surface seen from behind, not a
                // leak (`World::is_card`): the ray takes the card's surfel,
                // which faces its own normal.
                if !hit.front && !self.world.is_card(tri.material) {
                    g.back += 1;
                    return;
                }
                let at = add(origin, scale(dir, hit.t));
                let facing = self.hit_facing(hit.tri as usize, hit.uv);
                match nearest_surfel(self.surfels, self.index, Cell::facing(tri.cluster, facing, at, self.cell), at)
                {
                    Some(s) => {
                        let e = g.senders.entry(s).or_insert((0, [0.; 3]));
                        e.0 += 1;
                        e.1 = add(e.1, dir);
                    }
                    None => g.lost += 1,
                }
            }
        }
    }
}

impl Tracer<'_, '_> {
    /// [`Tracer::take`] for every ray of `shot`, `records[j]` the hit of ray
    /// `j`, in three passes: each ray's cell and distance, then every
    /// surfel lookup (independent of each other, so their cache misses
    /// overlap), then the senders merged. A sender's rays are merged in ray
    /// order as `take` merges them, so `g` holds what `take` per ray gives
    /// (the sky's and the surfels' senders are different keys, so their
    /// interleaving does not matter).
    fn take_all(&self, g: &mut Gathered, shot: &Shot, records: &[Record; RAYS as usize]) {
        g.todo.clear();
        g.found.clear();
        let first_sky = self.surfels.len() as u32;
        for (j, &dir) in shot.dirs.iter().enumerate() {
            let o = oct(dir);
            let bin = oct_bin_of(o);
            match records[j].hit() {
                None => {
                    g.distance[bin].0 += SKY_DISTANCE;
                    g.distance[bin].1 += 1;
                    let Some(sky) = shot.sky else {
                        g.lost += 1;
                        continue;
                    };
                    let b = self.sky_table.nearest(self.sky_dirs, dir, o);
                    let e = g
                        .senders
                        .entry(first_sky + sky * SKY_BINS as u32 + b as u32)
                        .or_insert((0, [0.; 3]));
                    e.0 += 1;
                    e.1 = add(e.1, dir);
                }
                Some(hit) => {
                    g.distance[bin].0 += hit.t;
                    g.distance[bin].1 += 1;
                    let tri = &self.world.tris[hit.tri as usize];
                    if !hit.front && !self.world.is_card(tri.material) {
                        g.back += 1;
                        continue;
                    }
                    let at = add(shot.origin(j), scale(dir, hit.t));
                    let facing = self.hit_facing(hit.tri as usize, hit.uv);
                    g.todo.push((j as u32, Cell::facing(tri.cluster, facing, at, self.cell), at));
                }
            }
        }
        g.found
            .extend(g.todo.iter().map(|&(_, cell, at)| nearest_surfel(self.surfels, self.index, cell, at)));
        for (&(j, _, _), found) in g.todo.iter().zip(&g.found) {
            match *found {
                Some(s) => {
                    let e = g.senders.entry(s).or_insert((0, [0.; 3]));
                    e.0 += 1;
                    e.1 = add(e.1, shot.dirs[j as usize]);
                }
                None => g.lost += 1,
            }
        }
    }
}

/// Grid rows (one `i`, `j` and every `l`) a worker takes at once.
const GRID_ROWS: usize = 1024;

/// The probe grid at `spacing`: cell centres inside each cluster's bounds,
/// those `cluster_of` puts in that cluster, in cluster, `i`, `j`, `l`
/// order; `None` when over [`MAX_PROBES`]. The rows are cut into runs for
/// every core, and a run that starts after the count passed the cap does
/// nothing, so a spacing too fine is refused after about a cap's worth of
/// points, not after the whole grid.
fn probe_grid(
    bounds: &[([f32; 3], [f32; 3])],
    spacing: f32,
    cluster_of: Option<&(dyn Fn(V3) -> Option<u32> + Sync)>,
) -> Option<Vec<(V3, u32)>> {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    // Per cluster: its index, its cells per axis and its first row.
    let mut layout: Vec<(u32, [usize; 3], usize)> = Vec::new();
    let mut rows = 0usize;
    for (c, (lo, hi)) in bounds.iter().enumerate() {
        if lo[0] > hi[0] {
            continue;
        }
        // Cell centres: the grid stays off the bounds' own surfaces.
        let n = std::array::from_fn::<usize, 3, _>(|k| ((hi[k] - lo[k]) / spacing).floor().max(1.0) as usize);
        layout.push((c as u32, n, rows));
        rows += n[0] * n[1];
    }
    let found = AtomicUsize::new(0);
    let runs = par_map(rows.div_ceil(GRID_ROWS), |run| {
        let mut out: Vec<(V3, u32)> = Vec::new();
        let first = run * GRID_ROWS;
        let mut at = layout.partition_point(|l| l.2 <= first) - 1;
        for row in first..(first + GRID_ROWS).min(rows) {
            if found.load(Relaxed) > MAX_PROBES {
                break;
            }
            while at + 1 < layout.len() && layout[at + 1].2 <= row {
                at += 1;
            }
            let (c, n, start) = layout[at];
            let (lo, hi) = &bounds[c as usize];
            let (i, j) = ((row - start) / n[1], (row - start) % n[1]);
            let before = out.len();
            for l in 0..n[2] {
                let p = [i, j, l].map(|x| x as f32);
                let p: V3 = std::array::from_fn(|k| {
                    let span = hi[k] - lo[k];
                    lo[k] + (span - (n[k] - 1) as f32 * spacing) * 0.5 + p[k] * spacing
                });
                if cluster_of.is_none_or(|f| f(p) == Some(c)) {
                    out.push((p, c));
                }
            }
            found.fetch_add(out.len() - before, Relaxed);
        }
        out
    });
    (found.load(Relaxed) <= MAX_PROBES).then(|| runs.into_iter().flatten().collect())
}

/// Probes on a grid inside each cluster's bounds, less those that see
/// mostly back faces (inside solid). The grid widens until under the cap.
fn probes(
    world: &World,
    tracer: &Tracer,
    cluster_of: Option<&(dyn Fn(V3) -> Option<u32> + Sync)>,
    device: Option<&Device>,
    phases: &mut Phases,
) -> (Vec<Probe>, Rows) {
    let started = Instant::now();
    let clusters = world.tris.iter().map(|t| t.cluster + 1).max().unwrap_or(0) as usize;
    let mut bounds = vec![([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]); clusters];
    for t in &world.tris {
        let (lo, hi) = &mut bounds[t.cluster as usize];
        for p in t.p {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
    }
    let mut spacing = PROBE_SPACING;
    let points = loop {
        if let Some(points) = probe_grid(&bounds, spacing, cluster_of) {
            break points;
        }
        spacing *= 1.26;
    };
    phases.probes += started.elapsed();
    let started = Instant::now();
    let shots: Vec<Point> = points
        .iter()
        .enumerate()
        .map(|(i, &(p, cluster))| Point {
            p,
            normal: None,
            geometric: None,
            cluster,
            seed: i as u32 ^ 0xcu32 << 28,
            anchor: None,
            foot: None,
        })
        .collect();
    let mut probes = Vec::new();
    let mut rows = Rows::new(points.len());
    phases.points += started.elapsed();
    tracer.gather_all(&shots, device, phases, true, &mut |i, f| {
        if f.back * 2 > RAYS {
            return;
        }
        let (p, cluster) = points[i];
        probes.push(Probe {
            position: p,
            cluster,
            distance: f.distance,
        });
        rows.push(&f, true);
    });
    (probes, rows)
}

fn footprints(world: &World, sources: &Sources, surfels: &[Surfel]) -> Vec<Footprint> {
    sources
        .lights
        .iter()
        .enumerate()
        .map(|(l, light)| Footprint {
            light: l as u32,
            entries: par_map(surfels.len(), |i| {
                let s = &surfels[i];
                light_share(world, light, s.position, s.normal).map(|v| (i as u32, v))
            })
            .into_iter()
            .flatten()
            .collect(),
        })
        .collect()
}

/// What a light does at a surface point before the level is asked whether
/// it is in the way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reach {
    /// Past the light's radius or cutoff, or at the light itself.
    OutOfReach,
    /// Within its cutoff, but beside or behind a frustum.
    OutsideCone,
    /// The surface faces away from it.
    FacingAway,
    /// It lights the point with `share` of its strength, unless something
    /// lies on the ray from `origin` along `toward` within `distance`.
    Lit { origin: V3, toward: V3, distance: f32, share: f32 },
}

/// A placed light's [`Reach`] at a surface point: a sphere's linear radial
/// falloff ([`point_reach`]) or a frustum's [`Cone::profile`], times facing.
pub fn light_reach(light: &PointLight, p: V3, n: V3) -> Reach {
    let Some(cone) = &light.cone else {
        return point_reach(light.position, light.radius, p, n);
    };
    let o = add(p, scale(n, LIFT));
    let d = sub(light.position, o);
    let distance = length(d);
    if !(distance > 0.0) {
        return Reach::OutOfReach;
    }
    let offset = scale(d, -1.0);
    let Some(profile) = cone.profile(offset) else {
        return if dot(offset, cone.axis) < cone.cutoff { Reach::OutsideCone } else { Reach::OutOfReach };
    };
    faced(o, n, d, distance, profile)
}

/// A point light's [`Reach`] at a surface point.
pub fn point_reach(light: V3, radius: f32, p: V3, n: V3) -> Reach {
    let o = add(p, scale(n, LIFT));
    let d = sub(light, o);
    let distance = length(d);
    if !(distance > 0.0 && distance < radius) {
        return Reach::OutOfReach;
    }
    faced(o, n, d, distance, 1.0 - distance / radius)
}

/// `strength` times the facing of a surface at `o` to the light `d` away.
fn faced(o: V3, n: V3, d: V3, distance: f32, strength: f32) -> Reach {
    let toward = scale(d, 1.0 / distance);
    let facing = dot(n, toward);
    if facing > 0.0 {
        Reach::Lit { origin: o, toward, distance, share: facing * strength }
    } else {
        Reach::FacingAway
    }
}

impl Reach {
    /// The share once the level is asked: `None` where it is in the way.
    fn seen(self, world: &World) -> Option<f32> {
        match self {
            Reach::Lit { origin, toward, distance, share } if !world.blocked(origin, toward, distance) => Some(share),
            _ => None,
        }
    }
}

/// A placed light's unit-strength share at a surface point ([`light_reach`]),
/// zero where the level is in the way.
pub fn light_share(world: &World, light: &PointLight, p: V3, n: V3) -> Option<f32> {
    light_reach(light, p, n).seen(world)
}

/// A point light's unit-strength share at a surface point ([`point_reach`]),
/// zero where the level is in the way.
pub fn point_share(world: &World, light: V3, radius: f32, p: V3, n: V3) -> Option<f32> {
    point_reach(light, radius, p, n).seen(world)
}

/// A sun's [`Reach`] at a surface point: its facing, with no end to the ray.
pub fn sun_reach(direction: V3, p: V3, n: V3) -> Reach {
    let facing = dot(n, direction);
    if facing <= 0.0 {
        return Reach::FacingAway;
    }
    Reach::Lit { origin: add(p, scale(n, LIFT)), toward: direction, distance: f32::INFINITY, share: facing }
}

/// The sun's unit-strength share at a surface point: facing, zero where
/// the level is in the way.
pub fn sun_share(world: &World, direction: V3, p: V3, n: V3) -> f32 {
    sun_reach(direction, p, n).seen(world).unwrap_or(0.0)
}

/// An orthonormal frame about `n` (Duff et al. 2017).
fn basis(n: V3) -> (V3, V3, V3) {
    let s = 1.0f32.copysign(n[2]);
    let a = -1.0 / (s + n[2]);
    let b = n[0] * n[1] * a;
    (
        [1.0 + s * n[0] * n[0] * a, s * b, -s * n[0]],
        [b, s + n[1] * n[1] * a, -n[1]],
        n,
    )
}

pub(crate) fn radical(mut i: u32) -> f32 {
    i = i.reverse_bits();
    i as f32 * (1.0 / 4_294_967_296.0)
}

pub(crate) fn hash01(mut x: u32) -> f32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

/// `n` directions spread evenly over the sphere.
pub fn fibonacci(n: usize) -> Vec<V3> {
    (0..n)
        .map(|i| {
            let z = 1.0 - (2.0 * i as f32 + 1.0) / n as f32;
            let r = (1.0 - z * z).max(0.0).sqrt();
            let (s, c) = (i as f32 * 2.399_963_2).sin_cos();
            [r * c, r * s, z]
        })
        .collect()
}

fn oct(d: V3) -> [f32; 2] {
    let l1 = d[0].abs() + d[1].abs() + d[2].abs();
    let (x, y) = (d[0] / l1, d[1] / l1);
    if d[2] >= 0.0 {
        [x, y]
    } else {
        [(1.0 - y.abs()) * x.signum(), (1.0 - x.abs()) * y.signum()]
    }
}

fn oct_bin(d: V3) -> usize {
    oct_bin_of(oct(d))
}

/// [`oct_bin`] of a direction's octahedral coordinates ([`oct`]).
fn oct_bin_of(o: [f32; 2]) -> usize {
    let [u, v] = o.map(|x| (((x + 1.0) * 2.0) as usize).min(3));
    v * 4 + u
}

/// Cells an axis of the sky table's octahedral grid.
const SKY_GRID: usize = 128;
/// A cell of the sky table whose nearest bin depends on the direction.
const SKY_SCAN: u8 = u8::MAX;

/// The nearest of `dirs` to `dir` by dot, ties to the lower index: one dot
/// a bin.
fn nearest_dir(dirs: &[V3], dir: V3) -> usize {
    let mut b = 0;
    let mut best = dot(dir, dirs[0]);
    for (i, &s) in dirs.iter().enumerate().skip(1) {
        let d = dot(dir, s);
        if d.total_cmp(&best).is_gt() {
            (b, best) = (i, d);
        }
    }
    b
}

/// The sky bin nearest a direction, read from a grid over the octahedral
/// map instead of a dot with every bin ([`nearest_dir`]). A cell holds a
/// bin when the same bin is nearest to every direction in it, by a margin
/// that covers the cell's size and float rounding; any other cell holds
/// [`SKY_SCAN`] and the scan answers. The answer is the scan's always.
pub(crate) struct SkyTable {
    cells: Vec<u8>,
}

impl SkyTable {
    pub(crate) fn new(dirs: &[V3]) -> Self {
        if dirs.is_empty() || dirs.len() >= usize::from(SKY_SCAN) {
            return Self { cells: Vec::new() };
        }
        let edge = 2.0 / SKY_GRID as f32;
        let decode = |x: f32, y: f32| -> V3 {
            let z = 1.0 - x.abs() - y.abs();
            let (x, y) = if z < 0.0 {
                ((1.0 - y.abs()) * x.signum(), (1.0 - x.abs()) * y.signum())
            } else {
                (x, y)
            };
            unit([x, y, z]).unwrap_or([0., 0., 1.])
        };
        let angle = |a: V3, b: V3| dot(a, b).clamp(-1.0, 1.0).acos();
        let mut cells = vec![SKY_SCAN; SKY_GRID * SKY_GRID];
        for j in 0..SKY_GRID {
            for i in 0..SKY_GRID {
                let (x0, y0) = (-1.0 + i as f32 * edge, -1.0 + j as f32 * edge);
                let centre = decode(x0 + edge * 0.5, y0 + edge * 0.5);
                // The cell's reach from its centre, on a 5 by 5 sampling
                // with a margin over the sampling and the map's creases.
                let mut reach = 0.0f32;
                for sj in 0..5 {
                    for si in 0..5 {
                        let d = decode(x0 + edge * si as f32 / 4.0, y0 + edge * sj as f32 / 4.0);
                        reach = reach.max(angle(centre, d));
                    }
                }
                let reach = reach * 1.5 + 2.0e-3;
                let angles: Vec<f32> = dirs.iter().map(|&s| angle(centre, s)).collect();
                let nearest = nearest_dir(dirs, centre);
                let near = angles[nearest];
                let rivals = angles
                    .iter()
                    .enumerate()
                    .filter(|&(k, &a)| k != nearest && a - reach <= near + reach)
                    .count();
                if rivals == 0 {
                    cells[j * SKY_GRID + i] = nearest as u8;
                }
            }
        }
        Self { cells }
    }

    /// The grid's cells, bin or [`SKY_SCAN`] (none when the table is empty),
    /// for the device's fold.
    pub(crate) fn cells(&self) -> &[u8] {
        &self.cells
    }

    /// The bin of `dirs` nearest `dir`, whose octahedral coordinates are `o`.
    fn nearest(&self, dirs: &[V3], dir: V3, o: [f32; 2]) -> usize {
        if !self.cells.is_empty() && o[0].is_finite() && o[1].is_finite() {
            let [i, j] = o.map(|x| (((x + 1.0) * (SKY_GRID as f32 * 0.5)) as usize).min(SKY_GRID - 1));
            let b = self.cells[j * SKY_GRID + i];
            if b != SKY_SCAN {
                return usize::from(b);
            }
        }
        nearest_dir(dirs, dir)
    }
}

pub fn oct_encode(d: V3) -> [i16; 2] {
    oct(d).map(|x| (x.clamp(-1.0, 1.0) * 32767.0).round() as i16)
}

pub fn oct_decode(e: [i16; 2]) -> V3 {
    let [x, y] = e.map(|v| f32::from(v) / 32767.0);
    let z = 1.0 - x.abs() - y.abs();
    let (x, y) = if z < 0.0 {
        ((1.0 - y.abs()) * x.signum(), (1.0 - x.abs()) * y.signum())
    } else {
        (x, y)
    };
    unit([x, y, z]).unwrap_or([0., 0., 1.])
}

/// `f(0..n)` over the machine's cores, in order. The workers take small
/// runs of indices from a shared counter, so a slow stretch (a dense part
/// of the level) does not leave the other cores idle; each `f(i)` is the
/// same call whichever worker makes it.
pub fn par_map<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    if n < 64 {
        return (0..n).map(f).collect();
    }
    // About 16 runs a worker: small enough to balance, large enough that
    // the counter is not contended.
    let run = n.div_ceil(threads() * 16).max(1);
    par_runs(n, run, f)
}

/// [`par_map`] for a few heavy calls: each index is a run of its own.
pub fn par_each<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    par_runs_on(n, 1, threads(), f)
}

/// [`par_each`] on at most `workers` threads (one or none: the calling
/// thread alone), for work that runs beside other work and must leave it
/// the cores.
pub fn par_each_on<T: Send>(n: usize, workers: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    par_runs_on(n, 1, workers, f)
}

/// The machine's cores.
pub fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

fn par_runs<T: Send>(n: usize, run: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    par_runs_on(n, run, threads(), f)
}

fn par_runs_on<T: Send>(n: usize, run: usize, workers: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = workers.min(n.div_ceil(run));
    if threads <= 1 {
        return (0..n).map(f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut runs: Vec<(usize, Vec<T>)> = std::thread::scope(|s| {
        let (f, next) = (&f, &next);
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(move || {
                    let mut mine = Vec::new();
                    loop {
                        let start = next.fetch_add(run, std::sync::atomic::Ordering::Relaxed);
                        if start >= n {
                            break mine;
                        }
                        mine.push((start, (start..(start + run).min(n)).map(f).collect::<Vec<T>>()));
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("transport worker panicked"))
            .collect()
    });
    runs.sort_unstable_by_key(|r| r.0);
    let mut out = Vec::with_capacity(n);
    for (_, r) in runs {
        out.extend(r);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::cross;
    use super::*;

    #[test]
    fn links_pack_and_their_units_keep_the_rays_that_found_a_sender() {
        let l = pack(123_456, 256, 15);
        assert_eq!((sender(l), weight(l), gate(l)), (123_456, 1.0, 15));
        assert_eq!(weight(pack(0, 1, 0)), 1.0 / 256.0);
        let mut g = Gathered::default();
        for s in 0..100u32 {
            g.senders
                .insert(s, (if s < 10 { 10 } else { 1 }, [0., 0., 1.]));
        }
        let (links, dirs) = g.links(u32::MAX);
        assert_eq!(links.len(), MAX_LINKS);
        assert_eq!(dirs.len(), MAX_LINKS);
        let units: u32 = links
            .iter()
            .map(|&l| (weight(l) * 256.0).round() as u32)
            .sum();
        assert_eq!(units, 190, "the dropped weight is shared, not lost");
        assert!(links[..10].iter().all(|&l| sender(l) < 10));
    }

    /// A reach says why a light does not light a point, and its share is
    /// what [`light_share`] gives with nothing in the way.
    #[test]
    fn a_reach_says_why_a_light_does_not_light_a_point() {
        let world = World::new(Vec::new(), Vec::new(), &crate::Solid);
        let cone = crate::Cone {
            axis: [0.0, 0.0, -1.0],
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            slopes: [1.0, 1.0],
            near_extent: [0.0, 0.0],
            falloff: 2.0,
            cutoff: 6.0,
            gel: None,
        };
        let light = |cone| PointLight { position: [0.0, 0.0, 4.0], radius: 6.0, definition: 0, cone };
        let up = [0.0, 0.0, 1.0];
        for l in [light(None), light(Some(cone))] {
            let flat = l.cone.is_some();
            let Reach::Lit { distance, share, .. } = light_reach(&l, [0.0; 3], up) else { panic!("under it") };
            assert!((distance - 4.0).abs() < 0.01 && share > 0.3);
            assert_eq!(light_share(&world, &l, [0.0; 3], up), Some(share));
            assert_eq!(light_reach(&l, [0.0; 3], [0.0, 0.0, -1.0]), Reach::FacingAway);
            assert_eq!(light_reach(&l, [0.0, 0.0, -3.0], up), Reach::OutOfReach);
            let beside = light_reach(&l, [4.4, 0.0, 0.0], up);
            assert_eq!(beside == Reach::OutsideCone, flat, "{beside:?}");
        }
    }

    /// A sender dropped past [`MAX_LINKS`] gives its rays to the kept
    /// sender of its kind nearest it in direction, not to all the kept in
    /// proportion: a far wall's light stays on the far wall, and the sky's
    /// stays sky.
    #[test]
    fn a_dropped_sender_goes_to_the_nearest_kept_of_its_kind() {
        let surfels = 1000;
        let mut g = Gathered::default();
        // 46 strong surfels straight up, a strong surfel to +x and a
        // strong sky bin to -x; weak surfels towards the sky bin and weak
        // sky bins towards the +x surfel.
        for s in 0..46u32 {
            g.senders.insert(s, (4, [0., 0., 4.]));
        }
        g.senders.insert(100, (3, [3., 0., 0.]));
        g.senders.insert(surfels + 5, (3, [-3., 0., 0.]));
        for s in 0..10u32 {
            g.senders.insert(200 + s, (1, [-1., 0., 0.1]));
            g.senders.insert(surfels + 10 + s, (1, [1., 0., 0.1]));
        }
        let (links, _) = g.links(surfels);
        assert_eq!(links.len(), MAX_LINKS);
        let units = |s: u32| links.iter().filter(|&&l| sender(l) == s as usize).map(|&l| (weight(l) * 256.0).round() as u32).sum::<u32>();
        assert_eq!(units(surfels + 5), 13, "the weak sky bins join the sky bin, not the nearer +x surfel");
        assert_eq!(units(100), 3);
        let up: u32 = (0..46).map(units).sum();
        assert_eq!(up, 46 * 4 + 10, "the weak surfels join the surfels nearest them, not the sky bin");
    }

    /// The trace folds each run of points into rows as it goes: the rows
    /// are each point's links in order, and the device's trace holds under
    /// 128 MiB at once, well inside a page group's `GROUP_BYTES` (all of
    /// 05a's points held at once were gigabytes).
    #[test]
    fn rows_fold_each_point_and_a_run_is_bounded() {
        let mut rows = Rows::new(3);
        let mut want = Vec::new();
        for p in 0..3u32 {
            let mut g = Gathered {
                back: p,
                lost: 2 * p,
                ..Gathered::default()
            };
            for s in 0..(p * 40) {
                g.senders.insert(s * 7 + p, (1 + s % 3, [0., 0., 1.]));
            }
            want.push(g.links(u32::MAX));
            rows.push(&g.fold(u32::MAX), p == 1);
        }
        assert_eq!(rows.links.len(), 3);
        for (i, (links, _)) in want.iter().enumerate() {
            assert_eq!(rows.links.of(i), &links[..]);
        }
        assert_eq!(rows.dirs, want[1].1, "only the kept points' directions");
        assert_eq!((rows.back, rows.lost), (3, 6));
        assert!(
            run_bytes() <= 128 << 20 && run_bytes() <= crate::bsp::GROUP_BYTES / 2,
            "a run of {GATHER_RUN} points may hold {} bytes",
            run_bytes()
        );
    }

    /// The sky table gives the scan's bin for every direction, and most
    /// directions are read from the table.
    #[test]
    fn the_sky_table_is_the_scan() {
        let dirs = fibonacci(SKY_BINS);
        let table = SkyTable::new(&dirs);
        let mut seed = 0x1234_5678u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        let mut from_table = 0;
        let total = 200_000;
        for _ in 0..total {
            let z = 1.0 - 2.0 * next();
            let r = (1.0 - z * z).max(0.0).sqrt();
            let (s, c) = (std::f32::consts::TAU * next()).sin_cos();
            let d = [r * c, r * s, z];
            let o = oct(d);
            let scan = nearest_dir(&dirs, d);
            assert_eq!(table.nearest(&dirs, d, o), scan, "{d:?}");
            let [i, j] = o.map(|x| (((x + 1.0) * (SKY_GRID as f32 * 0.5)) as usize).min(SKY_GRID - 1));
            from_table += usize::from(table.cells[j * SKY_GRID + i] != SKY_SCAN);
        }
        assert!(from_table * 4 > total, "{from_table} of {total} from the table");
        // The axes and the corners of the octahedron, where the map creases.
        for d in [
            [1., 0., 0.],
            [-1., 0., 0.],
            [0., 1., 0.],
            [0., -1., 0.],
            [0., 0., 1.],
            [0., 0., -1.],
            [0.577_350_3, 0.577_350_3, 0.577_350_3],
            [-0.577_350_3, 0.577_350_3, -0.577_350_3],
        ] {
            assert_eq!(table.nearest(&dirs, d, oct(d)), nearest_dir(&dirs, d), "{d:?}");
        }
    }

    /// `take_all` merges a point's rays as `take` merges them one by one:
    /// sky rays here (no level), over probes' sphere of directions.
    #[test]
    fn take_all_is_take_per_ray() {
        let surfels = Vec::new();
        let index = FxMap::default();
        let sky_dirs = fibonacci(SKY_BINS);
        let world = World::new(Vec::new(), Vec::new(), &crate::Solid);
        let mut sources = Sources::default();
        sources.cluster_sky = vec![Some(0)];
        let tracer = Tracer {
            world: &world,
            sources: &sources,
            surfels: &surfels,
            index: &index,
            cell: CELL,
            sky_dirs: &sky_dirs,
            sky_table: &SkyTable::new(&sky_dirs),
            smooth: &[],
            facings: &[],
        };
        for seed in 0..8u32 {
            let at = Point {
                p: [seed as f32, 1.0, 2.0],
                normal: None,
                geometric: None,
                cluster: 0,
                seed,
                anchor: None,
                foot: None,
            };
            let shot = tracer.shoot(&at);
            assert!(shot.sky.is_some());
            let mut one = Gathered::default();
            for (j, &dir) in shot.dirs.iter().enumerate() {
                tracer.take(&mut one, &shot, shot.origin(j), dir, None);
            }
            let mut all = Gathered::default();
            tracer.take_all(&mut all, &shot, &[Record::MISS; RAYS as usize]);
            assert_eq!(one.senders, all.senders);
            assert_eq!((one.back, one.lost, one.distance), (all.back, all.lost, all.distance));
            assert_eq!(one.fold(0).links, all.fold(0).links);
        }
    }

    /// FxMap keys the trace's maps: the same entries whatever the hasher,
    /// and a cell's lookup finds it.
    #[test]
    fn the_fast_maps_find_every_cell() {
        let cells: Vec<Cell> = (0..2000)
            .map(|i| Cell {
                cluster: i % 7,
                facing: (i % 6) as u8,
                at: [i as i32 - 1000, -(i as i32) / 3, (i % 11) as i32],
            })
            .collect();
        let fx: FxMap<Cell, u32> = cells.iter().enumerate().map(|(i, &c)| (c, i as u32)).collect();
        let sip: HashMap<Cell, u32> = cells.iter().enumerate().map(|(i, &c)| (c, i as u32)).collect();
        assert_eq!(fx.len(), sip.len());
        for c in &cells {
            assert_eq!(fx.get(c), sip.get(c));
        }
    }

    /// The rays of a run go to the device by direction, each once: the
    /// order is a permutation, `place` its inverse, every bin's rays
    /// together and in the points' order within it.
    #[test]
    fn a_runs_rays_are_ordered_by_direction_and_each_traced_once() {
        let surfels = Vec::new();
        let index = FxMap::default();
        let sky_dirs = fibonacci(SKY_BINS);
        let world = World::new(Vec::new(), Vec::new(), &crate::Solid);
        let sources = Sources::default();
        let tracer = Tracer {
            world: &world,
            sources: &sources,
            surfels: &surfels,
            index: &index,
            cell: CELL,
            sky_dirs: &sky_dirs,
            sky_table: &SkyTable::new(&sky_dirs),
            smooth: &[],
            facings: &[],
        };
        let points: Vec<Point> = (0..37u32)
            .map(|i| Point {
                p: [i as f32, 0.0, 0.0],
                normal: (i % 3 != 0).then_some([0.0, 0.0, 1.0]),
                geometric: (i % 3 != 0).then_some([0.0, 0.0, 1.0]),
                cluster: 0,
                seed: i,
                anchor: None,
                foot: None,
            })
            .collect();
        let prepared = tracer.prepare(&points);
        let n = points.len() * RAYS as usize;
        assert_eq!((prepared.rays.len(), prepared.place.len()), (n, n));
        for k in 0..n {
            assert_eq!(prepared.order[prepared.place[k] as usize] as usize, k);
            let (_, origin, dir) = ray_of(&prepared.shots, k);
            assert_eq!(prepared.rays[prepared.place[k] as usize], Ray::new(origin, dir, f32::INFINITY));
        }
        let bins: Vec<u8> = prepared.order.iter().map(|&k| order_bin(ray_of(&prepared.shots, k as usize).2)).collect();

        assert!(bins.windows(2).all(|w| w[0] <= w[1]), "bins in order");
        assert!(
            prepared.order.windows(2).zip(bins.windows(2)).all(|(o, b)| b[0] != b[1] || o[0] < o[1]),
            "the points' order within a bin"
        );
    }

    #[test]
    fn octahedral_directions_round_trip_and_bins_cover_the_sphere() {
        let mut seen = [false; 16];
        for d in fibonacci(200) {
            let back = oct_decode(oct_encode(d));
            assert!(dot(back, d) > 0.9999, "{d:?} {back:?}");
            seen[oct_bin(d)] = true;
        }
        assert!(seen.iter().all(|&s| s));
    }

    #[test]
    fn sub_triangles_cover_the_triangle_evenly() {
        for k in [1, 2, 5] {
            let c: Vec<_> = sub_centroids(k).collect();
            assert_eq!(c.len(), k * k);
            let mean = c.iter().fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
            assert!((mean.0 / c.len() as f32 - 1.0 / 3.0).abs() < 1e-5);
            assert!(c.iter().all(|&(a, b)| a > 0.0 && b > 0.0 && a + b < 1.0));
        }
    }

    #[test]
    fn the_frame_is_orthonormal() {
        for n in fibonacci(50) {
            let (t, b, n) = basis(n);
            assert!(
                dot(t, b).abs() < 1e-5 && dot(t, n).abs() < 1e-5 && (length(t) - 1.0).abs() < 1e-5
            );
            assert!(dot(cross(t, b), n).abs() > 0.999);
        }
    }

    const GREY: crate::Material = crate::Material {
        albedo: [0.5; 3],
        emission: [0.0; 3],
        glow: None,
    };

    /// A faceted shallow curve's tracer triangles: a cylinder of `radius`
    /// about the y axis, its top at the origin, cut into `facets` strips
    /// from normal angle `from` to `to` degrees, y from -2 to 10
    /// (`receivers::fixtures::arc`'s shape, longer).
    fn arc(radius: f32, from: f32, to: f32, facets: usize) -> Vec<Tri> {
        let at = |i: usize| (from + (to - from) * i as f32 / facets as f32).to_radians();
        let p = |i: usize, y: f32| [radius * at(i).sin(), y, radius * (at(i).cos() - 1.0)];
        let tri = |p: [V3; 3]| Tri {
            p,
            uv: [[0.0; 2]; 3],
            material: 0,
            cluster: 0,
        };
        (0..facets)
            .flat_map(|i| {
                let (a0, a1, b0, b1) = (p(i, -2.0), p(i + 1, -2.0), p(i, 10.0), p(i + 1, 10.0));
                [tri([a0, a1, b1]), tri([a0, b1, b0])]
            })
            .collect()
    }

    /// A cell of a cliff near 45 degrees is not split into surfels of
    /// whole triangles: on a curve from 31 to 61 degrees in 5-degree
    /// facets, the facet from 41 to 46 has a flat normal facing up (43.5
    /// degrees) and smoothed corners on both sides of 45. Each surfel's
    /// cell faces as its smoothed normal does, and each lies on the
    /// surface, never inside it (a mean of points across a convex crease
    /// lies under both facets).
    #[test]
    fn a_faceted_curve_keys_its_surfels_by_the_smooth_normal_and_on_its_surface() {
        let radius = 6.0;
        let world = World::new(arc(radius, 31.0, 61.0, 6), vec![GREY], &crate::Solid);
        let smooth = smooth_normals(&world.tris);
        let (surfels, anchors, _) = surfels(&world, &smooth).unwrap();
        assert_eq!(surfels.len(), anchors.len());
        let sag = radius * (1.0 - 2.5f32.to_radians().cos());
        let (mut up, mut side) = (0, 0);
        for s in &surfels {
            assert_eq!(facing_of(s.normal), s.cell.facing, "{s:?}");
            let r = length([s.position[0], 0.0, s.position[2] + radius]);
            // Phong's surface rises up to twice the circle's sag over a facet.
            assert!(r >= radius - sag - 1e-4 && r <= radius + sag + 1e-4, "off the surface at {r}: {s:?}");
            match s.cell.facing {
                4 => up += 1,
                0 => side += 1,
                f => panic!("facing {f}"),
            }
        }
        assert!(up > 0 && side > 0, "{up} {side}");
    }

    /// The smooth surface over a facet has no step at an edge: the point
    /// at the middle of a shared edge, found from either triangle, is one
    /// point; inside a convex facet it rises above the facet.
    #[test]
    fn the_smooth_surface_has_no_step_at_a_facet_edge() {
        let tris = arc(4.0, -30.0, 30.0, 6);
        let smooth = smooth_normals(&tris);
        // Triangle 0's vertices 1 and 2 and triangle 3's 0 and 2 are the
        // edge between facets 0 and 1.
        let a = phong_point(&tris[0], &smooth[0], [0.0, 0.5, 0.5]);
        let b = phong_point(&tris[3], &smooth[3], [0.5, 0.0, 0.5]);
        assert!(length(sub(a, b)) < 1e-5, "{a:?} {b:?}");
        let mid = [1.0 / 3.0; 3];
        let x = point(&tris[0], mid[1], mid[2]);
        let q = phong_point(&tris[0], &smooth[0], mid);
        assert!(dot(sub(q, x), tris[0].normal().unwrap()) > 1e-3);
        assert_eq!(clamped_bary(&tris[0], add(tris[0].p[1], [5.0, 0.0, 0.0])).map(|w| w[1] > 0.99), Some(true));
    }

    /// A receiver on a facet turned 5 degrees from its shading normal keeps
    /// [`RAYS`] rays, none below the facet under its origin and none
    /// mirrored, each leaving one of its 16 footprint points on the smooth
    /// surface above the facet.
    #[test]
    fn a_receivers_rays_leave_the_smooth_surface_and_stay_above_its_facet() {
        let tris = arc(4.0, -30.0, 30.0, 6);
        let world = World::new(tris, vec![GREY], &crate::Solid);
        let smooth = smooth_normals(&world.tris);
        let facings = smooth_facings(&smooth);
        let (surfels, index, sky_dirs, sources) = (Vec::new(), FxMap::default(), fibonacci(SKY_BINS), Sources::default());
        let tracer = Tracer {
            world: &world,
            sources: &sources,
            surfels: &surfels,
            index: &index,
            cell: CELL,
            sky_dirs: &sky_dirs,
            sky_table: &SkyTable::new(&sky_dirs),
            smooth: &smooth,
            facings: &facings,
        };
        // Near the edge of facet 2 (-10 to 0 degrees), at y = 4.
        let t = &world.tris[4];
        let facet = t.normal().unwrap();
        let w = [0.1, 0.8, 0.1];
        let p = point(t, w[1], w[2]);
        let shading = unit([(-0.5f32).to_radians().sin(), 0.0, (-0.5f32).to_radians().cos()]).unwrap();
        let at = Point {
            p,
            normal: Some(shading),
            geometric: Some(facet),
            cluster: 0,
            seed: 7,
            anchor: Some((4, w)),
            foot: Some([[0.05, 0.0, 0.0], [0.0, 0.05, 0.0]]),
        };
        let origins = tracer.origins(&at);
        assert_eq!(origins.len(), FOOT_POINTS);
        for (o, f) in &origins {
            assert_eq!(*f, facet);
            assert!(dot(sub(*o, p), facet) >= LIFT * 0.9, "{o:?} under the lift");
        }
        let shot = tracer.shoot(&at);
        assert_eq!((shot.dirs.len(), shot.from.len()), (RAYS as usize, RAYS as usize));
        let mut used = [false; FOOT_POINTS];
        for (i, d) in shot.dirs.iter().enumerate() {
            assert!(dot(*d, facet) > 0.0 && dot(*d, shading) > 0.0, "ray {i}: {d:?}");
            used[usize::from(shot.from[i])] = true;
        }
        assert!(used.iter().all(|&u| u), "every footprint point");
    }

    /// Indirect light and sky on a faceted shallow curve beside a wall:
    /// a receiver's sky share and its share of the wall change across a
    /// facet edge by no more than between neighbours inside a facet (a
    /// per-facet bias steps at the edges; noise does not).
    #[test]
    fn a_faceted_curve_gathers_sky_and_bounce_with_no_step_at_its_edges() {
        let (radius, from, to, facets, per) = (4.0f32, -30.0f32, 30.0f32, 6usize, 8usize);
        let mut tris = arc(radius, from, to, facets);
        // A wall at x = 4 facing -x, 6 high.
        let wall = |p: [V3; 3]| Tri {
            p,
            uv: [[0.0; 2]; 3],
            material: 0,
            cluster: 0,
        };
        let (a, b, c, d) = ([4.0, -2.0, -4.0], [4.0, 10.0, -4.0], [4.0, 10.0, 2.0], [4.0, -2.0, 2.0]);
        tris.extend([wall([a, c, b]), wall([a, d, c])]);
        let world = World::new(tris, vec![GREY], &crate::Solid);
        let angle = |i: usize| (from + (to - from) * i as f32 / facets as f32).to_radians();
        let corner = |i: usize, y: f32| [radius * angle(i).sin(), y, radius * (angle(i).cos() - 1.0)];
        let mut receivers = Vec::new();
        for (row, y) in [(0u16, 4.0f32), (1, 4.2)] {
            for f in 0..facets {
                let flat = world.tris[2 * f].normal().unwrap();
                for k in 0..per {
                    let s = (k as f32 + 0.5) / per as f32;
                    let (p0, p1) = (corner(f, y), corner(f + 1, y));
                    let a = angle(f) + (angle(f + 1) - angle(f)) * s;
                    receivers.push(Receiver {
                        position: std::array::from_fn(|c| p0[c] + (p1[c] - p0[c]) * s),
                        normal: [a.sin(), 0.0, a.cos()],
                        geometric: flat,
                        cluster: 0,
                        chart: 0,
                        at: At::Texel { page: 0, x: (f * per + k) as u16, y: row },
                    });
                }
            }
        }
        let sources = Sources {
            cluster_sky: vec![Some(0)],
            skies: 1,
            ..Default::default()
        };
        let t = build(Inputs {
            world: &world,
            sources: &sources,
            receivers,
            cluster_of: None,
            gpu: None,
        })
        .unwrap();
        let shares = |i: usize| {
            let (mut sky, mut wall) = (0.0f32, 0.0f32);
            for &l in t.receiver_links.of(i) {
                let s = sender(l);
                if s >= t.surfels.len() {
                    sky += weight(l);
                } else if t.surfels[s].normal[0] < -0.9 {
                    wall += weight(l);
                }
            }
            [sky, wall]
        };
        let n = facets * per;
        let (mut inside, mut across) = ([0.0f32; 2], [0.0f32; 2]);
        for i in 0..n - 1 {
            let (a, b) = (shares(i), shares(i + 1));
            let into = if (i + 1) % per == 0 { &mut across } else { &mut inside };
            for c in 0..2 {
                into[c] = into[c].max((a[c] - b[c]).abs());
            }
        }
        eprintln!("largest step: inside a facet {inside:?}, across an edge {across:?}");
        assert!(shares(n - 1)[1] > 0.05, "the wall is seen: {:?}", shares(n - 1));
        for c in 0..2 {
            assert!(across[c] <= (1.5 * inside[c]).max(0.04), "term {c}: {across:?} against {inside:?}");
        }
    }

    /// A surfel most of whose rays met back faces takes the mean of its
    /// cell neighbours' links; the others keep theirs.
    #[test]
    fn a_buried_surfel_takes_its_neighbours_links() {
        let surfel = |x: i32| Surfel {
            position: [x as f32 * CELL, 0.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            area: 1.0,
            albedo: [0.5; 3],
            emission: [0.0; 3],
            glow: None,
            cluster: 0,
            cell: Cell {
                cluster: 0,
                facing: 4,
                at: [x, 0, 0],
            },
        };
        let surfels = vec![surfel(0), surfel(1), surfel(2)];
        let index: FxMap<Cell, u32> = surfels.iter().enumerate().map(|(i, s)| (s.cell, i as u32)).collect();
        let links = Links {
            offsets: vec![0, 1, 2, 3],
            packed: vec![pack(10, 200, 0), pack(11, 8, 0), pack(12, 100, 0)],
        };
        let mended = mend_buried(&surfels, &index, &links, &[0, 200, 0]);
        assert_eq!(mended.of(0), links.of(0));
        assert_eq!(mended.of(2), links.of(2));
        let mut got: Vec<(usize, u32)> = mended
            .of(1)
            .iter()
            .map(|&l| (sender(l), (weight(l) * RAYS as f32).round() as u32))
            .collect();
        got.sort();
        assert_eq!(got, vec![(10, 100), (12, 50)]);
        assert_eq!(mend_buried(&surfels, &index, &links, &[0, 0, 0]), links);
    }

    /// The surfel cells before they were summed by run on every core: one
    /// walk of the triangles into one ordered map.
    fn serial_cells(world: &World, smooth: &[[V3; 3]], size: f32) -> BTreeMap<Cell, Acc> {
        let mut cells: BTreeMap<Cell, Acc> = BTreeMap::new();
        for ti in 0..world.tris.len() {
            for_samples(world, smooth, size, ti..ti + 1, |cell, t, area, p, shading| {
                let m = &world.materials[t.material as usize];
                let a = cells.entry(cell).or_default();
                a.area += area;
                for c in 0..3 {
                    a.p[c] += area * f64::from(p[c]);
                    a.n[c] += area * f64::from(shading[c]);
                    a.albedo[c] += area * f64::from(m.albedo[c]);
                    a.emission[c] += area * f64::from(m.emission[c]);
                }
            });
        }
        cells
    }

    /// The cells counted and summed by shard are the serial walk's: the
    /// same cells, their sums equal to rounding.
    #[test]
    fn sharded_surfel_cells_are_the_serial_walks() {
        let world = World::new(arc(6.0, -50.0, 60.0, 12), vec![GREY], &crate::Solid);
        let smooth = smooth_normals(&world.tris);
        for size in [CELL, 0.7] {
            let serial = serial_cells(&world, &smooth, size);
            assert_eq!(count_cells(&world, &smooth, size), serial.len());
            let sharded = surfel_cells(&world, &smooth, size);
            assert!(sharded.keys().eq(serial.keys()));
            for (a, b) in sharded.values().zip(serial.values()) {
                assert!((a.area - b.area).abs() <= 1e-9 * b.area.max(1.0), "{} {}", a.area, b.area);
                for c in 0..3 {
                    assert!((a.p[c] - b.p[c]).abs() <= 1e-9 * b.p[c].abs().max(1.0));
                    assert!((a.n[c] - b.n[c]).abs() <= 1e-9 * b.n[c].abs().max(1.0));
                }
            }
        }
    }

    /// The probe grid, as one thread walked it cluster by cluster.
    fn serial_grid(
        bounds: &[([f32; 3], [f32; 3])],
        spacing: f32,
        cluster_of: &(dyn Fn(V3) -> Option<u32> + Sync),
    ) -> Option<Vec<(V3, u32)>> {
        let mut points = Vec::new();
        for (c, (lo, hi)) in bounds.iter().enumerate() {
            let n = std::array::from_fn::<usize, 3, _>(|k| ((hi[k] - lo[k]) / spacing).floor().max(1.0) as usize);
            for i in 0..n[0] {
                for j in 0..n[1] {
                    for l in 0..n[2] {
                        let q = [i, j, l].map(|x| x as f32);
                        let p: V3 = std::array::from_fn(|k| {
                            lo[k] + ((hi[k] - lo[k]) - (n[k] - 1) as f32 * spacing) * 0.5 + q[k] * spacing
                        });
                        if cluster_of(p) == Some(c as u32) {
                            points.push((p, c as u32));
                        }
                    }
                }
            }
        }
        (points.len() <= MAX_PROBES).then_some(points)
    }

    /// The probe grid cut into runs for every core is the serial grid, in
    /// its order, and refuses a spacing over the cap as it does.
    #[test]
    fn the_probe_grid_by_runs_is_the_serial_grid() {
        let bounds = vec![
            ([-10.0, 0.0, 0.0], [0.0, 30.0, 12.0]),
            ([-4.0, -2.0, 1.0], [20.0, 40.0, 25.0]),
        ];
        let split = |p: V3| Some(u32::from(p[0] > 0.0));
        for spacing in [0.2, 0.5, 1.0, 1.26, 2.0] {
            assert_eq!(probe_grid(&bounds, spacing, Some(&split)), serial_grid(&bounds, spacing, &split), "{spacing}");
        }
        assert!(probe_grid(&bounds, 0.2, Some(&split)).is_none());
        assert!(probe_grid(&bounds, 2.0, Some(&split)).is_some());
    }

    /// Point `i`'s rays as a stand-in for a trace: senders hashed from the
    /// point, more than [`MAX_LINKS`] of them on some, so links are dropped.
    fn fake_rays(g: &mut Gathered, i: usize) {
        let spread = 8 + (hash01(i as u32) * 120.0) as u32;
        for r in 0..RAYS {
            let h = (hash01(i as u32 * 977 + r) * 4096.0) as u32;
            let e = g.senders.entry(h % spread.max(1)).or_insert((0, [0.; 3]));
            e.0 += 1;
            e.1 = add(e.1, [hash01(r + 1), hash01(r + 2), hash01(r + 3)]);
            g.distance[(r % 16) as usize].0 += hash01(r + i as u32);
            g.distance[(r % 16) as usize].1 += 1;
            g.back += u32::from(h % 17 == 0);
            g.lost += u32::from(h % 23 == 0);
        }
    }

    /// The fold over every core, one map a worker cleared between points,
    /// is the fold of a fresh map a point, in order.
    #[test]
    fn the_slot_table_finds_each_ray_in_the_grouped_batch() {
        let level = crate::rooms::level([4, 3], 3, 11);
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for t in &level.tris {
            for p in t.p {
                for a in 0..3 {
                    lo[a] = lo[a].min(p[a]);
                    hi[a] = hi[a].max(p[a]);
                }
            }
        }
        let rays = crate::rays::proof(&level.tris, 20_000, 9);
        // The transport's own order: a permutation standing for `place`.
        let place: Vec<u32> = (0..rays.len() as u32).map(|k| (k * 7919) % rays.len() as u32).collect();
        let mut seen = place.clone();
        seen.sort_unstable();
        assert!(seen.iter().copied().eq(0..rays.len() as u32));
        let order = crate::group::order(&rays, lo, hi);
        let moved = crate::group::gather(&rays, &order);
        let slot = slots(&place, Some(&order));
        for k in 0..rays.len() {
            assert_eq!(moved[slot[k] as usize], rays[place[k] as usize], "{k}");
        }
        assert_eq!(slots(&place, None), place);
    }

    #[test]
    fn the_fold_by_runs_is_the_serial_fold() {
        for n in [0, 1, FOLD_RUN - 1, FOLD_RUN, 5 * FOLD_RUN + 3, 3000] {
            let by_runs = par_fold(n, |g, i| {
                fake_rays(g, i);
                g.fold(100)
            });
            assert_eq!(by_runs.len(), n);
            for (i, f) in by_runs.iter().enumerate() {
                let mut g = Gathered::default();
                fake_rays(&mut g, i);
                let s = g.fold(100);
                assert_eq!(f.links, s.links, "links {i}");
                assert_eq!(f.dirs, s.dirs, "dirs {i}");
                assert_eq!((f.back, f.lost), (s.back, s.lost), "{i}");
                assert_eq!(f.distance.map(f32::to_bits), s.distance.map(f32::to_bits), "{i}");
            }
        }
    }
}
