//! The transport cache's products (live-gi.md, "Transport, offline"):
//! surfels, receivers, probes, their links, the sky senders and the light
//! footprints. Traced once per BSP with no random number: ray sets are
//! low-discrepancy sequences turned by a hash of the point's index.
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
pub(crate) fn run_bytes() -> usize {
    use std::mem::size_of;
    let rays = GATHER_RUN * RAYS as usize;
    let prepared = GATHER_RUN * size_of::<Shot>() + rays * (size_of::<V3>() + size_of::<Ray>() + 2 * 4);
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
    /// Ray directions and each batch's order and rays (CPU).
    pub shoot: Duration,
    /// Waiting for the device's trace.
    pub wait: Duration,
    /// Hits copied out of the read-back buffer.
    pub readback: Duration,
    /// Cutout tests at hits on masks and the rays sent on past them, less
    /// their waits and read-backs.
    pub resolve: Duration,
    /// Hits merged into links (with no device, the CPU's trace too).
    pub fold: Duration,
    /// The probe grid laid out.
    pub probes: Duration,
    pub footprints: Duration,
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
            "setup {:.1} s, surfels {:.1}, shoot {:.1}, trace wait {:.1}, readback {:.1}, \
             resolve {:.1}, fold {:.1}, probe grid {:.1}, footprints {:.1}; \
             {:.1} M rays, {:.2} M sent on, {:.2} M on the CPU",
            s(self.setup),
            s(self.surfels),
            s(self.shoot),
            s(self.wait),
            s(self.readback),
            s(self.resolve),
            s(self.fold),
            s(self.probes),
            s(self.footprints),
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
        let k = (0..3)
            .max_by(|&i, &j| normal[i].abs().total_cmp(&normal[j].abs()))
            .unwrap();
        let facing = (k * 2 + usize::from(normal[k] < 0.0)) as u8;
        Self {
            cluster,
            facing,
            at: p.map(|x| (x / size).floor() as i32),
        }
    }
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
    /// is on, which offsets its rays and picks its surfel's facing.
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
/// `gpu::Tracer`, a material whose cutout varies traced there as solid; a
/// ray whose hit on one the cutout lets through is sent on past it, on the
/// device, so both give the CPU's links but for a ray the device's float
/// rounding parts at an edge.
pub fn build(inputs: Inputs<'_, '_>) -> Result<Transport> {
    build_timed(inputs).map(|(t, _)| t)
}

/// [`build`], with where its time went.
pub fn build_timed(inputs: Inputs<'_, '_>) -> Result<(Transport, Phases)> {
    let Inputs {
        world,
        sources,
        receivers,
        cluster_of,
        gpu,
    } = inputs;
    let mut phases = Phases::default();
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
    let (surfels, cell) = surfels(world)?;
    phases.surfels = started.elapsed();
    let index: FxMap<Cell, u32> = surfels
        .iter()
        .enumerate()
        .map(|(i, s)| (s.cell, i as u32))
        .collect();
    let sky_dirs = fibonacci(SKY_BINS);
    let tracer = Tracer {
        world,
        sources,
        surfels: &surfels,
        index: &index,
        cell,
        sky_dirs: &sky_dirs,
    };
    let surfel_points: Vec<Point> = surfels
        .iter()
        .enumerate()
        .map(|(i, s)| Point {
            p: s.position,
            normal: Some(s.normal),
            geometric: Some(s.normal),
            cluster: s.cluster,
            seed: i as u32 ^ 0x5u32 << 28,
        })
        .collect();
    let mut surfel_rows = Rows::new(surfel_points.len());
    tracer.gather_all(&surfel_points, device, &mut phases, &mut |_, f| surfel_rows.push(&f, false));
    drop(surfel_points);
    let receiver_points: Vec<Point> = receivers
        .iter()
        .enumerate()
        .map(|(i, r)| Point {
            p: r.position,
            normal: Some(r.normal),
            geometric: Some(r.geometric),
            cluster: r.cluster,
            seed: i as u32 ^ 0xau32 << 28,
        })
        .collect();
    let mut receiver_rows = Rows::new(receiver_points.len());
    tracer.gather_all(&receiver_points, device, &mut phases, &mut |_, f| receiver_rows.push(&f, false));
    drop(receiver_points);
    let (probes, probe_rows) = probes(world, &tracer, cluster_of, device, &mut phases);
    let back_by_origin = [surfel_rows.back, receiver_rows.back, probe_rows.back];
    let lost_rays = surfel_rows.lost + receiver_rows.lost + probe_rows.lost;
    let (surfel_links, receiver_links) = (surfel_rows.links, receiver_rows.links);
    let (probe_links, probe_dirs) = (probe_rows.links, probe_rows.dirs);
    let back_rays = back_by_origin.iter().sum();
    let started = Instant::now();
    let footprints = footprints(world, sources, &surfels);
    phases.footprints = started.elapsed();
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
/// A BSP over [`MAX_SURFELS`] at [`CELL`] takes a coarser grid, each step
/// the root of the overshoot wider, so the surfels fit; the size is returned
/// with them.
fn surfels(world: &World) -> Result<(Vec<Surfel>, f32)> {
    let mut size = CELL;
    for _ in 0..8 {
        let cells = surfel_cells(world, size);
        if cells.len() <= MAX_SURFELS {
            return Ok((finish_surfels(cells), size));
        }
        size *= ((cells.len() as f32 / MAX_SURFELS as f32).sqrt() * 1.05).max(1.05);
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
    let mut at: HashMap<(u32, [i64; 3]), Vec<(V3, f32)>> = HashMap::new();
    for t in tris {
        let Some(n) = t.normal() else { continue };
        for p in t.p {
            at.entry(key(t.cluster, p)).or_default().push((n, t.area()));
        }
    }
    tris.iter()
        .map(|t| {
            let Some(n) = t.normal() else { return [[0., 0., 1.]; 3] };
            t.p.map(|p| {
                let sum = at[&key(t.cluster, p)]
                    .iter()
                    .filter(|(m, _)| dot(*m, n) >= SMOOTH_COS)
                    .fold([0.0f32; 3], |s, (m, a)| add(s, scale(*m, *a)));
                unit(sum).unwrap_or(n)
            })
        })
        .collect()
}

fn surfel_cells(world: &World, size: f32) -> BTreeMap<Cell, Acc> {
    let mut cells: BTreeMap<Cell, Acc> = BTreeMap::new();
    let smooth = smooth_normals(&world.tris);
    for (t, corners) in world.tris.iter().zip(&smooth) {
        let Some(n) = t.normal() else { continue };
        let m = &world.materials[t.material as usize];
        let longest = (0..3)
            .map(|i| length(sub(t.p[(i + 1) % 3], t.p[i])))
            .fold(0.0f32, f32::max);
        let k = ((longest / (size * 0.5)).ceil() as usize).clamp(1, 96);
        let area = f64::from(t.area()) / (k * k) as f64;
        for (b1, b2) in sub_centroids(k) {
            let p = point(t, b1, b2);
            let shading = std::array::from_fn(|c| {
                corners[0][c] * (1.0 - b1 - b2) + corners[1][c] * b1 + corners[2][c] * b2
            });
            let shading = unit(shading).unwrap_or(n);
            let a = cells.entry(Cell::of(t.cluster, n, p, size)).or_default();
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
        }
    }
    cells
}

fn finish_surfels(cells: BTreeMap<Cell, Acc>) -> Vec<Surfel> {
    cells
        .into_iter()
        .filter(|(_, a)| a.area > 0.0)
        .map(|(cell, a)| {
            let mean = |v: [f64; 3]| v.map(|x| (x / a.area) as f32);
            Surfel {
                position: mean(a.p),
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
        .collect()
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
#[derive(Default)]
pub struct Gathered {
    senders: FxMap<u32, (u32, V3)>,
    back: u32,
    lost: u32,
    distance: [(f32, u32); 16],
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

impl Gathered {
    fn fold(&self) -> Folded {
        let (links, dirs) = self.links();
        Folded {
            links,
            dirs,
            back: self.back,
            lost: self.lost,
            distance: self.distances(),
        }
    }

    /// The links (weakest dropped past [`MAX_LINKS`], their weight shared
    /// by the rest in proportion) and each link's mean direction.
    fn links(&self) -> (Vec<u32>, Vec<[i16; 2]>) {
        let total: u32 = self.senders.values().map(|v| v.0).sum();
        let mut kept: Vec<(u32, u32, V3)> =
            self.senders.iter().map(|(&s, &(n, d))| (s, n, d)).collect();
        kept.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        kept.truncate(MAX_LINKS);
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

struct Tracer<'a, 'w> {
    world: &'a World<'w>,
    sources: &'a Sources,
    surfels: &'a [Surfel],
    index: &'a FxMap<Cell, u32>,
    cell: f32,
    sky_dirs: &'a [V3],
}

/// One point's rays, as [`Tracer::gather`] traces them: the lifted
/// origin, the point's sky and the [`RAYS`] directions in order.
struct Shot {
    origin: V3,
    sky: Option<u32>,
    dirs: Vec<V3>,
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

/// Ray `k` (point `k / RAYS`, ray `k % RAYS`) in `shots`.
fn ray_of(shots: &[Shot], k: usize) -> (&Shot, V3) {
    let shot = &shots[k / RAYS as usize];
    (shot, shot.dirs[k % RAYS as usize])
}

/// A point the transport gathers at: its position, its shading and
/// winding normals (none for a probe), its cluster and its ray seed.
#[derive(Clone, Copy)]
struct Point {
    p: V3,
    normal: Option<V3>,
    geometric: Option<V3>,
    cluster: u32,
    seed: u32,
}

/// The transport's rays on the GPU (`gpu::Tracer`): every material whose
/// cutout is the same everywhere is traced there, one that varies as solid.
/// A hit on such a material is tested with the cutout itself on the CPU,
/// and a ray it lets through is sent on past the hit on the device
/// ([`Tracer::resolve`]), so the answer is the CPU's.
struct Device {
    tracer: crate::gpu::Tracer,
    /// Per material: its cutout depends on the point.
    varies: Vec<bool>,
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
        let kinds: Vec<Option<bool>> = (0..materials)
            .map(|m| world.cutout.uniform(m as u32))
            .collect();
        let coverage: Vec<crate::mask::Coverage> = kinds
            .iter()
            .map(|k| match k {
                Some(false) => crate::mask::Coverage::Empty,
                Some(true) | None => crate::mask::Coverage::Solid,
            })
            .collect();
        let masks = crate::mask::Masks::new(&coverage);
        let scene = crate::flat::Scene::new(&world.tris, &world.bvh, &masks);
        Self {
            tracer: crate::gpu::Tracer::new(device, queue, &scene),
            varies: kinds.iter().map(Option::is_none).collect(),
        }
    }
}

impl Tracer<'_, '_> {
    /// [`RAYS`] rays from `p`: cosine-weighted about `normal`, or uniform
    /// over the sphere with none (probes). `geometric` is the surface's
    /// winding normal: the origin lifts along it, and a ray that would go
    /// below its plane is mirrored above it.
    fn shoot(&self, at: &Point) -> Shot {
        let Point {
            p,
            normal,
            geometric,
            cluster,
            seed,
        } = *at;
        let shift = [
            hash01(seed),
            hash01(seed.wrapping_mul(0x9e37_79b9) ^ 0x7f4a_7c15),
        ];
        let frame = normal.map(basis);
        let origin = match geometric.or(normal) {
            Some(n) => add(p, scale(n, LIFT)),
            None => p,
        };
        let sky = self
            .sources
            .cluster_sky
            .get(cluster as usize)
            .copied()
            .flatten();
        let dirs = (0..RAYS)
            .map(|i| {
                let u = [
                    ((i as f32 + 0.5) / RAYS as f32 + shift[0]).fract(),
                    (radical(i) + shift[1]).fract(),
                ];
                let dir = match frame {
                    Some((t, b, n)) => {
                        let r = u[0].sqrt();
                        let (s, c) = (std::f32::consts::TAU * u[1]).sin_cos();
                        let z = (1.0 - u[0]).max(0.0).sqrt();
                        std::array::from_fn(|k| t[k] * r * c + b[k] * r * s + n[k] * z)
                    }
                    None => {
                        let z = 1.0 - 2.0 * u[0];
                        let r = (1.0 - z * z).max(0.0).sqrt();
                        let (s, c) = (std::f32::consts::TAU * u[1]).sin_cos();
                        [r * c, r * s, z]
                    }
                };
                match geometric {
                    Some(g) if dot(dir, g) < 0.0 => {
                        let d = 2.0 * dot(dir, g);
                        std::array::from_fn(|k| dir[k] - d * g[k])
                    }
                    _ => dir,
                }
            })
            .collect();
        Shot { origin, sky, dirs }
    }

    /// The rays of `at` traced on the CPU, their hits merged by sender.
    fn gather(&self, at: &Point) -> Gathered {
        let shot = self.shoot(at);
        let mut g = Gathered::default();
        for &dir in &shot.dirs {
            let hit = self.world.closest(shot.origin, dir, f32::INFINITY);
            self.take(&mut g, &shot, dir, hit);
        }
        g
    }

    /// Every point's [`Folded`], in order, handed to `sink` with the
    /// point's index: on the CPU, or with `gpu` in batches of
    /// [`crate::gpu::BATCH`] rays on the device. The points go
    /// [`GATHER_RUN`] at a time, each point's sender map folded into its
    /// links by the worker that filled it ([`run_bytes`]).
    fn gather_all(
        &self,
        points: &[Point],
        gpu: Option<&Device>,
        phases: &mut Phases,
        sink: &mut dyn FnMut(usize, Folded),
    ) {
        if let Some(gpu) = gpu {
            return self.gather_device(points, gpu, phases, sink);
        }
        for (r, run) in points.chunks(GATHER_RUN).enumerate() {
            let started = Instant::now();
            let folded = par_map(run.len(), |i| self.gather(&run[i]).fold());
            phases.fold += started.elapsed();
            let rays = (run.len() * RAYS as usize) as u64;
            phases.rays += rays;
            phases.cpu_rays += rays;
            for (i, f) in folded.into_iter().enumerate() {
                sink(r * GATHER_RUN + i, f);
            }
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
        sink: &mut dyn FnMut(usize, Folded),
    ) {
        let runs: Vec<&[Point]> = points.chunks(GATHER_RUN).collect();
        let mut flight: Option<(usize, Prepared, crate::gpu::Pending)> = None;
        for r in 0..=runs.len() {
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
                let pending = gpu.tracer.submit(&prepared.rays);
                flight = Some((r, prepared, pending));
            }
            if let Some((at, prepared, records)) = done {
                let started = Instant::now();
                let folded = par_map(prepared.shots.len(), |i| {
                    let shot = &prepared.shots[i];
                    let first = i * RAYS as usize;
                    let mut g = Gathered::default();
                    for (j, &dir) in shot.dirs.iter().enumerate() {
                        let record = records[prepared.place[first + j] as usize];
                        self.take(&mut g, shot, dir, record.hit());
                    }
                    g.fold()
                });
                phases.fold += started.elapsed();
                for (i, f) in folded.into_iter().enumerate() {
                    sink(at * GATHER_RUN + i, f);
                }
            }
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
            let (shot, dir) = ray_of(&shots, order[p] as usize);
            Ray::new(shot.origin, dir, f32::INFINITY)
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
        let mut open = self.passing(gpu, records, None);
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
            open = self.passing(gpu, records, Some(&open));
        }
        if !open.is_empty() {
            phases.cpu_rays += open.len() as u64;
            let hits = par_map(open.len(), |i| {
                let (shot, dir) = ray_of(&prepared.shots, prepared.order[open[i] as usize] as usize);
                Record::of(self.world.closest(shot.origin, dir, f32::INFINITY))
            });
            for (&p, h) in open.iter().zip(hits) {
                records[p as usize] = h;
            }
        }
        phases.resolve += started.elapsed().saturating_sub(device);
    }

    /// One ray of `shot` along `dir` and its nearest hit, merged into `g`.
    fn take(&self, g: &mut Gathered, shot: &Shot, dir: V3, hit: Option<crate::bvh::Hit>) {
        let bin = oct_bin(dir);
        match hit {
            None => {
                g.distance[bin].0 += SKY_DISTANCE;
                g.distance[bin].1 += 1;
                let Some(sky) = shot.sky else {
                    g.lost += 1;
                    return;
                };
                // The nearest bin, ties to the lower index: one dot a bin.
                let mut b = 0;
                let mut best = dot(dir, self.sky_dirs[0]);
                for (i, &s) in self.sky_dirs.iter().enumerate().skip(1) {
                    let d = dot(dir, s);
                    if d.total_cmp(&best).is_gt() {
                        (b, best) = (i, d);
                    }
                }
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
                let at = add(shot.origin, scale(dir, hit.t));
                let n = tri.normal().unwrap_or([0., 0., 1.]);
                match nearest_surfel(self.surfels, self.index, Cell::of(tri.cluster, n, at, self.cell), at)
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
        let mut points = Vec::new();
        for (c, (lo, hi)) in bounds.iter().enumerate() {
            if lo[0] > hi[0] {
                continue;
            }
            // Cell centres: the grid stays off the bounds' own surfaces.
            let n = std::array::from_fn::<usize, 3, _>(|k| {
                ((hi[k] - lo[k]) / spacing).floor().max(1.0) as usize
            });
            for i in 0..n[0] {
                for j in 0..n[1] {
                    for l in 0..n[2] {
                        let p = [i, j, l].map(|x| x as f32);
                        let p: V3 = std::array::from_fn(|k| {
                            let span = hi[k] - lo[k];
                            lo[k] + (span - (n[k] - 1) as f32 * spacing) * 0.5 + p[k] * spacing
                        });
                        if cluster_of.is_none_or(|f| f(p) == Some(c as u32)) {
                            points.push((p, c as u32));
                        }
                    }
                }
            }
        }
        if points.len() <= MAX_PROBES {
            break points;
        }
        spacing *= 1.26;
    };
    phases.probes += started.elapsed();
    let shots: Vec<Point> = points
        .iter()
        .enumerate()
        .map(|(i, &(p, cluster))| Point {
            p,
            normal: None,
            geometric: None,
            cluster,
            seed: i as u32 ^ 0xcu32 << 28,
        })
        .collect();
    let mut probes = Vec::new();
    let mut rows = Rows::new(points.len());
    tracer.gather_all(&shots, device, phases, &mut |i, f| {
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

/// A placed light's unit-strength share at a surface point: a sphere's
/// [`point_share`], or a frustum's facing times its [`Cone::profile`], zero
/// where the level is in the way.
pub fn light_share(world: &World, light: &PointLight, p: V3, n: V3) -> Option<f32> {
    let Some(cone) = &light.cone else {
        return point_share(world, light.position, light.radius, p, n);
    };
    let o = add(p, scale(n, LIFT));
    let d = sub(light.position, o);
    let distance = length(d);
    if !(distance > 0.0) {
        return None;
    }
    let profile = cone.profile(scale(d, -1.0))?;
    let l = scale(d, 1.0 / distance);
    let facing = dot(n, l);
    (facing > 0.0 && !world.blocked(o, l, distance)).then_some(facing * profile)
}

/// A point light's unit-strength share at a surface point: linear radial
/// falloff times facing, zero where the level is in the way.
pub fn point_share(world: &World, light: V3, radius: f32, p: V3, n: V3) -> Option<f32> {
    let o = add(p, scale(n, LIFT));
    let d = sub(light, o);
    let distance = length(d);
    if !(distance > 0.0 && distance < radius) {
        return None;
    }
    let l = scale(d, 1.0 / distance);
    let facing = dot(n, l);
    (facing > 0.0 && !world.blocked(o, l, distance)).then(|| facing * (1.0 - distance / radius))
}

/// The sun's unit-strength share at a surface point: facing, zero where
/// the level is in the way.
pub fn sun_share(world: &World, direction: V3, p: V3, n: V3) -> f32 {
    let facing = dot(n, direction);
    if facing <= 0.0 || world.blocked(add(p, scale(n, LIFT)), direction, f32::INFINITY) {
        0.0
    } else {
        facing
    }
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
    let [u, v] = oct(d).map(|x| (((x + 1.0) * 2.0) as usize).min(3));
    v * 4 + u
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
    par_runs(n, 1, f)
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

fn par_runs<T: Send>(n: usize, run: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = threads().min(n.div_ceil(run));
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
        let (links, dirs) = g.links();
        assert_eq!(links.len(), MAX_LINKS);
        assert_eq!(dirs.len(), MAX_LINKS);
        let units: u32 = links
            .iter()
            .map(|&l| (weight(l) * 256.0).round() as u32)
            .sum();
        assert_eq!(units, 190, "the dropped weight is shared, not lost");
        assert!(links[..10].iter().all(|&l| sender(l) < 10));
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
            want.push(g.links());
            rows.push(&g.fold(), p == 1);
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
        };
        let points: Vec<Point> = (0..37u32)
            .map(|i| Point {
                p: [i as f32, 0.0, 0.0],
                normal: (i % 3 != 0).then_some([0.0, 0.0, 1.0]),
                geometric: (i % 3 != 0).then_some([0.0, 0.0, 1.0]),
                cluster: 0,
                seed: i,
            })
            .collect();
        let prepared = tracer.prepare(&points);
        let n = points.len() * RAYS as usize;
        assert_eq!((prepared.rays.len(), prepared.place.len()), (n, n));
        for k in 0..n {
            assert_eq!(prepared.order[prepared.place[k] as usize] as usize, k);
            let (shot, dir) = ray_of(&prepared.shots, k);
            assert_eq!(prepared.rays[prepared.place[k] as usize], Ray::new(shot.origin, dir, f32::INFINITY));
        }
        let bins: Vec<u8> = prepared.order.iter().map(|&k| order_bin(ray_of(&prepared.shots, k as usize).1)).collect();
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
}
