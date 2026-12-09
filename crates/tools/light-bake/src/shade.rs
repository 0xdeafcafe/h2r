//! The `shade` layer (docs/rewrites/native-render/lighting/lighting-tiers.md,
//! "Retail: the shade layer"): per sun, the sun's edge on a page as a
//! signed distance and a penumbra width, at the page's shade density over
//! its crop, so the arm rebuilds the edge at the screen's resolution.
//!
//! For each covered shade texel, in order ("The bake's steps"):
//!
//! 1. **Hard rays**: one ray from the texel's centre on its triangle,
//!    lifted along the triangle's normal by [`SunParams::lift`], to the
//!    disc's centre: lit, or blocked with the blocker's distance `t`. A
//!    ray that faces the sun by the smooth normal but not by the
//!    triangle's plane leaves from the smooth surface above the triangle
//!    (`receivers::smooth_point`, the terminator fix `sun.rs` uses); on a
//!    concave facet, which has no smooth surface above it, the texel is
//!    soft at its `V`. A first hit that is a back face nearer than one
//!    page texel (at most [`MAX_VOID_DISTANCE`]) is void, and the texel
//!    takes its chart neighbours' answer, spreading [`VOID_PASSES`] rings
//!    at most (the rest is soft at its `V`, never contact shade). A back
//!    face farther off means the ray started inside a solid, which is
//!    contact: `t` is 0. A soft texel makes no edge with its neighbours.
//! 2. **Bisect**: where two neighbours of a chart differ, [`BISECT_RAYS`]
//!    rays halve the segment between their centres, so the edge is known
//!    to 1/32 of a shade texel; the edge point keeps the blocked side's `t`.
//!    The same is done across each seam of the page ([`seam_seeds`]): a
//!    lattice of points over both sides of the shared world edge has its
//!    differing neighbours bisected, and each edge point is a seed in the
//!    UV of both charts, so the texels either side of the border see the
//!    one edge.
//! 3. **Distance**: the exact distance to the nearest edge point of the
//!    texel's chart (its own bisected pairs and the seams' seeds in its
//!    UV), clamped at [`SPREAD`], signed by the texel's answer.
//! 4. **Penumbra**: `p = t tan(radius) / max(dot(n, sun), COS_FLOOR)` at
//!    that edge point, in shade texels.
//! 5. **Soft texels**: where `p` passes `SPREAD`, `p` is `SPREAD` and `d`
//!    the one the arm turns into `V` (bilinear over the page's texels of
//!    the chart). So is a texel with no edge point of its chart in reach
//!    whose `V` parts from its answer by over [`LONE_BAR`]: an edge that
//!    crosses into another chart past a seam the lattices do not reach (a
//!    triangle that is not the seam's). So is any texel whose `V` parts
//!    from its answer by over [`OPPOSE_BAR`].
//! 6. **Thin casters**: a page texel whose rebuilt shade, averaged over its
//!    16 footprint points, parts from its `V` by over [`THIN_BAR`], and from
//!    a stratified trace ([`recheck`]) too, makes each shade texel in it
//!    soft, at its `V`.
//!
//! Uncovered texels of the crop take their neighbours' within the gutter
//! while the page is worked; once the pages are finished and stitched,
//! [`rewrite_gutter`] makes each one the soft texel of the finished `V` at
//! its page texel, so a border read over the gutter agrees with `V`. A soft texel stores `p` as 255 and no other does, so a layer the density
//! picker halves ([`halve`]) knows its soft texels.
//!
//! The density a page takes ("Density per page") is [`wanted_density`],
//! one texel where `V` is one value; [`pick`] drops pages a step at a time
//! until the BSP's bundle fits its byte limit.
//!
//! A page is worked a strip of rows at a time ([`bake_at`], `Spans`):
//! each strip works the apron its steps read, so the layer is the one the
//! whole page gives, and the step holds at most [`WORK_BYTES`] besides the
//! layers it makes. A group's pages are planned ([`plan_page`]) and shade
//! in waves that together hold that budget: many small pages at once, each
//! its whole page in one strip, a page too big for it alone over strips of
//! the budget.
//!
//! Within a strip the per-texel passes (the receivers, making the hard,
//! bisect and recheck rays, the hits' answers, the distance and penumbra,
//! the thin casters' means, the gutter's first pass) run on every core
//! (`run_jobs`), each job a band of rows or a run of rays gathered in
//! order, and the next batch of hard rays is made while the device traces
//! this one. A texel's answer reads only the pass before's, so the layer
//! is one thread's bit for bit. The distance search reads a row of its
//! window's buckets as one run of edge points (`Buckets::row`), and the
//! gutter's later passes look only at the ring the pass before grew.
use crate::finish::{GUTTER, MIP_FLOOR};
use crate::flat::{self, Ray, Record};
use crate::receivers::{self, Mesh, MeshTri, NONE, Page};
use crate::sun::{MAX_VOID_DISTANCE, SunParams};
use crate::{V3, add, dot, length, scale, sub, unit};
use level_packs::lightmap_bundle::irradiance::{shade_of, soft_texel, unorm_pack, unorm_pair};
use level_packs::lightmap_bundle::{self as lm, Shade};
use std::time::{Duration, Instant};

/// Shade texels on each side of an edge the distance spans.
pub const SPREAD: f32 = lm::SHADE_SPREAD;
/// Rays a bisected edge traces: the segment between two texel centres
/// halved five times.
pub const BISECT_RAYS: u32 = 5;
/// The least `dot(n, sun)` the penumbra divides by.
pub const COS_FLOOR: f32 = 0.2;
/// A page takes the least density that brings a shade texel under this
/// many world units.
pub const TEXEL_TARGET: f32 = 0.02;
/// How far a page texel's rebuilt shade may part from its `V` before the
/// texel is soft.
pub const THIN_BAR: f32 = 0.1;
/// How far a texel's `V` may part from its hard answer, with no edge point
/// of its chart in reach, before the texel is soft: `V`'s 64 rays err by
/// up to 0.2 at an edge.
pub const LONE_BAR: f32 = 0.25;
/// How far a texel's `V` may part from its hard answer, edge point in
/// reach or not, before the texel is soft: `V` all dark under a lit answer
/// (or all lit under a dark one) is a wrong answer at a chart's border,
/// where a texel's point lies off its triangle, not an edge, as `V`
/// averages a whole page texel and an edge leaves it part lit.
pub const OPPOSE_BAR: f32 = 0.85;
/// [`OPPOSE_BAR`] for a texel on its chart's border, once the pages are
/// finished ([`rewrite_gutter`]).
pub const BORDER_BAR: f32 = 0.45;
/// The bundle bytes a BSP may hold on the Mac (lighting-tiers.md,
/// "Budget").
pub const BYTE_LIMIT: u64 = 192 << 20;
/// The largest `p` a texel that is not soft stores, so 255 marks a soft
/// texel.
const HARD_P: f32 = 254.0 / 255.0;

/// What a batch of rays hit, in order (`gpu::Tracer::trace`).
pub type Trace<'a> = &'a dyn Fn(&[Ray]) -> Vec<Record>;

/// Where a page's shade layer lies: the crop, `[x, y, width, height]` in
/// page texels, and the shade texels a page texel on each axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub crop: [u32; 4],
    pub density: u32,
}

impl Frame {
    /// The layer's size in shade texels.
    pub fn size(&self) -> [u32; 2] {
        [self.crop[2] * self.density, self.crop[3] * self.density]
    }

    /// The page coordinates (`[0, 1]` over the page) of shade-space point
    /// `s`, whose texel `i` has its centre at `i + 0.5`.
    pub fn uv(&self, page: [u32; 2], s: [f32; 2]) -> [f32; 2] {
        let d = self.density as f32;
        [
            (self.crop[0] as f32 + s[0] / d) / page[0] as f32,
            (self.crop[1] as f32 + s[1] / d) / page[1] as f32,
        ]
    }
}

/// The bounding rectangle of `page`'s covered texels and [`GUTTER`] texels
/// around it, clamped to the page; `None` for a page with none covered.
pub fn crop(page: &Page) -> Option<[u32; 4]> {
    let [w, h] = page.size;
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (i, t) in page.texels.iter().enumerate() {
        if t.covered() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
    }
    if x0 == u32::MAX {
        return None;
    }
    let g = GUTTER as u32;
    let (x0, y0) = (x0.saturating_sub(g), y0.saturating_sub(g));
    let (x1, y1) = ((x1 + g).min(w - 1), (y1 + g).min(h - 1));
    Some([x0, y0, x1 - x0 + 1, y1 - y0 + 1])
}

/// The median world size of `page`'s covered texels
/// ([`receivers::texel_world_size`]); `None` for a page with none.
pub fn texel_world(mesh: &Mesh, page: &Page) -> Option<f32> {
    let mut sizes: Vec<f32> = page
        .texels
        .iter()
        .filter(|t| t.covered())
        .filter_map(|t| receivers::texel_world_size(&mesh.tris[t.tri as usize], page.size))
        .filter(|s| s.is_finite())
        .collect();
    if sizes.is_empty() {
        return None;
    }
    let mid = sizes.len() / 2;
    sizes.select_nth_unstable_by(mid, f32::total_cmp);
    Some(sizes[mid])
}

/// "Density per page", rule 2: the least of [`lm::SHADE_DENSITIES`] that
/// brings a page texel of `texel_world` units under [`TEXEL_TARGET`], at
/// most `cap` and the density that keeps the crop's longer edge within
/// [`lm::MAX_EDGE`] (at least 1).
pub fn wanted_density(texel_world: f32, cap: u32, crop: [u32; 4]) -> u32 {
    let mut best = 1;
    for d in lm::SHADE_DENSITIES {
        if d > cap.max(1) || crop[2].max(crop[3]) * d > lm::MAX_EDGE {
            break;
        }
        best = d;
        if texel_world / (d as f32) < TEXEL_TARGET {
            break;
        }
    }
    best
}

/// One page's shade layers as baked, mip 0 only ([`with_mips`] adds the
/// rest once [`pick`] has settled the density).
#[derive(Clone, Debug, PartialEq)]
pub struct Baked {
    pub shade: Shade,
    /// Shade texels a page texel; 0 for a one-texel layer.
    pub density: u32,
    /// The suns' edges, in page texels: the bisected pairs over the density.
    pub edge: f32,
}

/// `page`'s shade layers, one a sun of `suns` with its `V` in
/// `visibility` (row-major over the page, as `sun::visibility_pages`
/// gives it), at the density [`wanted_density`] picks under `cap`; one
/// texel a sun where every sun's `V` is one value over the page. `None`
/// for a page with nothing covered or no sun.
pub fn bake_page(
    trace: Trace<'_>,
    mesh: &Mesh,
    page: &Page,
    visibility: &[&[f32]],
    suns: &[SunParams],
    cap: u32,
) -> Option<Baked> {
    bake_page_within(trace, mesh, page, visibility, suns, cap, WORK_BYTES)
}

/// Where a page's shade went, summed over its strips and suns (the bake's
/// `shade phases` line sums them over its pages, `bsp::Phases`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Times {
    /// The seams' lattices laid out ([`seam_lattices`]).
    pub lattices: Duration,
    /// The edges across the seams found ([`seam_seeds`]): their lattice
    /// points' rays and bisection.
    pub ghosts: Duration,
    /// The strips' cells rasterised.
    pub raster: Duration,
    /// Each strip's hard rays made, traced and answered.
    pub hard: Duration,
    /// Each strip's void fill ([`fill_void`]).
    pub void: Duration,
    /// Each strip's pairs bisected into edge points (`bisect`).
    pub bisect: Duration,
    /// The distance search, the penumbra and the soft texels.
    pub distance: Duration,
    /// The thin casters: candidates, their stratified recheck ([`recheck`])
    /// and the layer rewritten where they stand.
    pub thin: Duration,
    /// The gutter ([`fill_gutter`]) and the strip's bytes.
    pub gutter: Duration,
}

impl std::ops::AddAssign for Times {
    fn add_assign(&mut self, o: Times) {
        self.lattices += o.lattices;
        self.ghosts += o.ghosts;
        self.raster += o.raster;
        self.hard += o.hard;
        self.void += o.void;
        self.bisect += o.bisect;
        self.distance += o.distance;
        self.thin += o.thin;
        self.gutter += o.gutter;
    }
}

/// [`bake_page`] holding at most `work` bytes of strip besides the layers
/// it makes: pages shaded side by side each take their share of
/// [`WORK_BYTES`]. The layer is the same whatever `work` is.
pub fn bake_page_within(
    trace: Trace<'_>,
    mesh: &Mesh,
    page: &Page,
    visibility: &[&[f32]],
    suns: &[SunParams],
    cap: u32,
    work: usize,
) -> Option<Baked> {
    bake_page_timed(trace, mesh, page, visibility, suns, cap, work).0
}

/// [`bake_page_within`] with where its time went.
pub fn bake_page_timed(
    trace: Trace<'_>,
    mesh: &Mesh,
    page: &Page,
    visibility: &[&[f32]],
    suns: &[SunParams],
    cap: u32,
    work: usize,
) -> (Option<Baked>, Times) {
    let mut times = Times::default();
    let baked = bake_page_counting(trace, mesh, page, visibility, suns, cap, work, &mut times);
    (baked, times)
}

/// A page's shade planned before the waves run ([`plan_page`]).
#[derive(Clone, Copy, Debug)]
pub enum Plan {
    /// One texel a sun: every sun's `V` is one value over the page's
    /// covered texels, so no ray is traced and the page holds nothing.
    Uniform,
    /// The page traces, over strips within `work` bytes, holding `hold` of
    /// [`WORK_BYTES`] besides the layers it makes.
    Framed(Planned),
}

/// A framed page's place in the shade step's waves ([`Plan::Framed`]).
#[derive(Clone, Copy, Debug)]
pub struct Planned {
    /// The bytes its strips run under ([`strip_rows_within`]): the whole
    /// page in one strip where that fits the step's budget.
    pub work: usize,
    /// What the page holds of [`WORK_BYTES`] while it shades: its strips
    /// at most ([`real_strip_bytes`]) and its seam seeds ([`GHOST_BYTES`]).
    pub hold: usize,
}

/// [`bake_page`]'s layer planned, no ray traced: `None` where `bake_page`
/// makes no layer (no sun, nothing covered); [`Plan::Uniform`] where it
/// makes one texel a sun; the bytes of its strips where it traces, so the
/// pages of a group pack into waves under [`WORK_BYTES`] before any of
/// them starts. [`bake_page_within`] makes the same layer under the
/// planned `work`.
pub fn plan_page(
    mesh: &Mesh,
    page: &Page,
    visibility: &[&[f32]],
    suns: &[SunParams],
    cap: u32,
) -> Option<Plan> {
    if suns.is_empty() {
        return None;
    }
    let crop = crop(page)?;
    let first = page.texels.iter().position(|t| t.covered())?;
    let uniform = visibility.iter().all(|v| {
        page.texels
            .iter()
            .zip(v.iter())
            .all(|(t, &x)| !t.covered() || x == v[first])
    });
    if uniform {
        return Some(Plan::Uniform);
    }
    let density = texel_world(mesh, page).map_or(1, |s| wanted_density(s, cap, crop));
    let frame = Frame { crop, density };
    let [w, h] = frame.size().map(|s| s as usize);
    let whole = real_strip_bytes(w, h, density as usize);
    let (work, hold) = if whole + GHOST_BYTES <= WORK_BYTES {
        // One strip of the whole page: `strip_bytes`' bound is the work
        // that has `strip_rows_within` take the page whole.
        (strip_bytes(w, h, density as usize), whole + GHOST_BYTES)
    } else {
        // Strips of what the budget leaves beside the page's seeds.
        (WORK_BYTES - GHOST_BYTES, WORK_BYTES)
    };
    Some(Plan::Framed(Planned { work, hold }))
}

#[allow(clippy::too_many_arguments)]
fn bake_page_counting(
    trace: Trace<'_>,
    mesh: &Mesh,
    page: &Page,
    visibility: &[&[f32]],
    suns: &[SunParams],
    cap: u32,
    work: usize,
    times: &mut Times,
) -> Option<Baked> {
    if suns.is_empty() {
        return None;
    }
    let crop = crop(page)?;
    let first = page.texels.iter().position(|t| t.covered())?;
    let uniform = visibility.iter().all(|v| {
        page.texels
            .iter()
            .zip(v.iter())
            .all(|(t, &x)| !t.covered() || x == v[first])
    });
    if uniform {
        let layers = visibility.iter().map(|v| vec![unorm_pack(soft_texel(v[first]))]).collect();
        return Some(Baked {
            shade: Shade {
                crop,
                width: 1,
                height: 1,
                mips: vec![layers],
            },
            density: 0,
            edge: 0.0,
        });
    }
    let density = texel_world(mesh, page).map_or(1, |s| wanted_density(s, cap, crop));
    let frame = Frame { crop, density };
    let rows = strip_rows_within(frame.size()[0] as usize, frame.density as usize, work);
    Some(bake_in_strips_timed(trace, mesh, page, visibility, suns, frame, rows, times))
}

/// [`bake_page`] at a given frame, whatever `V` holds, a strip of rows at
/// a time ([`strip_rows`]), so the step holds at most [`WORK_BYTES`]
/// besides the layers it makes.
pub fn bake_at(
    trace: Trace<'_>,
    mesh: &Mesh,
    page: &Page,
    visibility: &[&[f32]],
    suns: &[SunParams],
    frame: Frame,
) -> Baked {
    bake_at_within(trace, mesh, page, visibility, suns, frame, WORK_BYTES)
}

/// [`bake_at`] holding at most `work` bytes of strip ([`strip_rows_within`]).
pub fn bake_at_within(
    trace: Trace<'_>,
    mesh: &Mesh,
    page: &Page,
    visibility: &[&[f32]],
    suns: &[SunParams],
    frame: Frame,
    work: usize,
) -> Baked {
    let rows = strip_rows_within(frame.size()[0] as usize, frame.density as usize, work);
    bake_in_strips(trace, mesh, page, visibility, suns, frame, rows)
}

/// [`bake_at`] in strips of `rows` shade rows. Each strip works its rows
/// and the apron its steps read (`Spans`), so the layer is the same
/// whatever `rows` is.
pub(crate) fn bake_in_strips(
    trace: Trace<'_>,
    mesh: &Mesh,
    page: &Page,
    visibility: &[&[f32]],
    suns: &[SunParams],
    frame: Frame,
    rows: usize,
) -> Baked {
    bake_in_strips_timed(trace, mesh, page, visibility, suns, frame, rows, &mut Times::default())
}

/// [`bake_in_strips`] adding where its time went to `times`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn bake_in_strips_timed(
    trace: Trace<'_>,
    mesh: &Mesh,
    page: &Page,
    visibility: &[&[f32]],
    suns: &[SunParams],
    frame: Frame,
    rows: usize,
    times: &mut Times,
) -> Baked {
    let [width, height] = frame.size();
    let (w, h) = (width as usize, height as usize);
    let mut layers: Vec<Vec<[u8; 2]>> = suns.iter().map(|_| vec![[0u8; 2]; w * h]).collect();
    let mut edges = 0usize;
    // The edges across the page's seams, per sun, whole: a chart's border
    // is anywhere on the page, so these are made once and each strip takes
    // those in its rows.
    let at = Instant::now();
    let lattices = seam_lattices(mesh, page, &frame);
    times.lattices += at.elapsed();
    let at = Instant::now();
    let ghosts: Vec<Vec<Seed>> = suns
        .iter()
        .map(|sun| seam_seeds(trace, mesh, page, &frame, sun, &lattices))
        .collect();
    times.ghosts += at.elapsed();
    drop(lattices);
    let mut y0 = 0;
    while y0 < h {
        let y1 = (y0 + rows.max(1)).min(h);
        let spans = Spans::new(y0, y1, h, frame.density as usize);
        let at = Instant::now();
        let cells = rasterise(mesh, page, &frame, spans.raw);
        times.raster += at.elapsed();
        for (((sun, v), layer), ghost) in suns.iter().zip(visibility).zip(layers.iter_mut()).zip(&ghosts) {
            edges += sun_strip(trace, mesh, page, &frame, &cells, &spans, v, sun, ghost, layer, times);
        }
        y0 = y1;
    }
    Baked {
        shade: Shade {
            crop: frame.crop,
            width,
            height,
            mips: vec![layers],
        },
        density: frame.density,
        edge: edges as f32 / frame.density as f32,
    }
}

/// Passes of the void fill: a void texel further than this from an answer
/// of its chart is blocked at contact.
pub const VOID_PASSES: usize = 4;

/// Shade texels the distance search reaches past its own, in buckets.
const REACH: usize = SPREAD as usize + 1;

/// Rays the shade step traces a batch.
const SHADE_BATCH: usize = 1 << 16;

/// Under this many items a step runs on the calling thread alone.
const SERIAL_BELOW: usize = 1 << 14;

/// Threads the shade step's per-texel passes run on.
fn workers() -> usize {
    #[cfg(test)]
    let forced = FORCE_WORKERS.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(test))]
    let forced = 0;
    if forced > 0 {
        return forced;
    }
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
}

/// The tests' worker count (0: the machine's), so a bake on one thread can
/// be held against a bake on many.
#[cfg(test)]
pub(crate) static FORCE_WORKERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How many items of `n` one job takes, a multiple of `step` (a row's
/// width, or 1): all of them under [`SERIAL_BELOW`], else about four jobs
/// a worker.
fn job_len(n: usize, step: usize) -> usize {
    let step = step.max(1);
    let units = n.div_ceil(step).max(1);
    let per = if n < SERIAL_BELOW {
        units
    } else {
        units.div_ceil(workers() * 4).max(1)
    };
    per * step
}

/// `f` over `jobs` (`count` of them) on the workers; the results in the
/// jobs' order. Each job's answer depends on its own inputs alone, so the
/// results are the ones one thread gives, whatever the worker count.
fn run_jobs<J: Send, R: Send>(count: usize, jobs: impl Iterator<Item = J> + Send, f: impl Fn(J) -> R + Sync) -> Vec<R> {
    let threads = workers().min(count);
    if threads <= 1 {
        return jobs.map(f).collect();
    }
    let queue = std::sync::Mutex::new(jobs.enumerate());
    let mut done: Vec<(usize, R)> = std::thread::scope(|s| {
        let (queue, f) = (&queue, &f);
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(move || {
                    let mut mine = Vec::new();
                    loop {
                        let job = queue.lock().unwrap_or_else(|e| e.into_inner()).next();
                        let Some((k, j)) = job else { break mine };
                        mine.push((k, f(j)));
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    done.sort_unstable_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

/// `f(start, chunk)` over `data` in chunks of `len` items, on the workers.
fn par_chunks<T: Send, R: Send>(data: &mut [T], len: usize, f: impl Fn(usize, &mut [T]) -> R + Sync) -> Vec<R> {
    let len = len.max(1);
    let count = data.len().div_ceil(len);
    run_jobs(count, data.chunks_mut(len).enumerate(), |(k, c)| f(k * len, c))
}

/// `f(range)` over `0..n` in ranges of `len`, on the workers.
fn par_ranges<R: Send>(n: usize, len: usize, f: impl Fn(std::ops::Range<usize>) -> R + Sync) -> Vec<R> {
    let len = len.max(1);
    let count = n.div_ceil(len);
    run_jobs(count, (0..count).map(move |k| k * len..((k + 1) * len).min(n)), f)
}

/// The most the shade step holds while it works a page, besides the
/// layers it makes: one strip ([`strip_bytes`]).
pub const WORK_BYTES: usize = 112 << 20;

/// The bytes a strip holds a shade texel of its rows at most: its
/// receiver, hard answer, `[d, p]` and coverage; a void fill's writes; a
/// gutter pass's writes as the workers make them and gathered, the next
/// ring's places and their marks; its distance bucket and the search's
/// copy; two edge points (a texel bisects at most two pairs) and their
/// bucket items; and a thin-caster candidate's place, mean, check, count
/// and reach.
pub const STRIP_TEXEL_BYTES: usize = std::mem::size_of::<Cell>()
    + std::mem::size_of::<Hard>()
    + std::mem::size_of::<[f32; 2]>()
    + 1
    + std::mem::size_of::<(usize, Hard)>()
    + 2 * std::mem::size_of::<(usize, [f32; 2])>()
    + std::mem::size_of::<usize>()
    + 1
    + 2 * 4
    + 2 * (std::mem::size_of::<Seed>() + 4)
    + 2 * std::mem::size_of::<(usize, f32)>()
    + std::mem::size_of::<Option<f32>>()
    + std::mem::size_of::<(u32, u32)>()
    + 4
    + 4;

/// The bytes a strip holds whatever its size: three batches of hard rays
/// (one tracing, the next made by the workers and gathered), a texel's
/// ray and its place or its answer, the smaller; the hits; the bisected
/// pairs, their places and answers. A page's triangles' spans
/// (`rasterise`) are 20 bytes a triangle on top.
pub const STRIP_FIXED_BYTES: usize = SHADE_BATCH
    * (3 * (std::mem::size_of::<Ray>() + std::mem::size_of::<usize>())
        + std::mem::size_of::<Record>()
        + std::mem::size_of::<Edge>()
        + std::mem::size_of::<Hard>()
        + std::mem::size_of::<(usize, u32)>());

/// Rows of apron a strip works on each side of its own at `density`: the
/// gutter's passes, the thin-caster rule's page texels and bilinear
/// neighbour, the distance search and its pairs, and the void fill.
pub fn apron(density: usize) -> usize {
    GUTTER * density + 1 + density + REACH + 1 + VOID_PASSES
}

/// The bytes a strip of `rows` rows of a layer `width` shade texels wide
/// holds at most at `density`.
pub fn strip_bytes(width: usize, rows: usize, density: usize) -> usize {
    STRIP_FIXED_BYTES + (rows + 2 * apron(density)) * width * STRIP_TEXEL_BYTES
}

/// The most rows a strip of a layer `width` wide takes at `density` and
/// stays within [`WORK_BYTES`]; at least one.
pub fn strip_rows(width: usize, density: usize) -> usize {
    strip_rows_within(width, density, WORK_BYTES)
}

/// [`strip_rows`] within `work` bytes in place of [`WORK_BYTES`].
pub fn strip_rows_within(width: usize, density: usize, work: usize) -> usize {
    let worked = work.saturating_sub(STRIP_FIXED_BYTES) / (width.max(1) * STRIP_TEXEL_BYTES);
    worked.saturating_sub(2 * apron(density)).max(1)
}

/// The bytes a page's seam seeds hold at most besides its strips while
/// they are made: one lattice group's points (at most [`SHADE_BATCH`]) hold
/// their hard answers, a ray, a hit, the two pairs a point bisects with
/// their midpoints, and the seeds the pairs leave in both charts.
pub const GHOST_BYTES: usize = SHADE_BATCH
    * (std::mem::size_of::<Hard>()
        + std::mem::size_of::<Ray>()
        + std::mem::size_of::<Record>()
        + 2 * (std::mem::size_of::<Pair>() + std::mem::size_of::<[f32; 2]>())
        + 2 * std::mem::size_of::<Seed>());

/// The bytes a strip of `rows` rows of a layer `width` shade texels wide
/// really holds at most at `density`: [`strip_bytes`]'s bound with its
/// fixed part counted only for the batches of rays the strip's texels
/// fill, so a small page's whole-page strip costs what its texels hold,
/// not a full batch's overhead. Never above [`strip_bytes`].
pub fn real_strip_bytes(width: usize, rows: usize, density: usize) -> usize {
    let texels = (rows + 2 * apron(density)) * width.max(1);
    let per_ray = STRIP_FIXED_BYTES.div_ceil(SHADE_BATCH);
    per_ray * texels.min(SHADE_BATCH) + texels * STRIP_TEXEL_BYTES
}

/// Shade rows `lo..hi` of the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rows {
    pub lo: usize,
    pub hi: usize,
}

impl Rows {
    fn has(&self, y: usize) -> bool {
        (self.lo..self.hi).contains(&y)
    }
}

/// The rows a strip's steps work, each one the apron of the one after:
/// `raw` takes hard rays; `seeds`, its void fill done, bisects its pairs;
/// `thin` takes the distance and penumbra; the page rows `base` decide
/// thin casters; `gutter` fills the gutter; `own` is written out. Each
/// reaches as far as the next step reads, so `own` comes out as the
/// whole page gives it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spans {
    pub own: Rows,
    pub gutter: Rows,
    /// Frame page rows (crop-relative).
    pub base: Rows,
    pub thin: Rows,
    pub seeds: Rows,
    pub raw: Rows,
}

impl Spans {
    pub fn new(y0: usize, y1: usize, h: usize, density: usize) -> Self {
        let d = density.max(1);
        let g = GUTTER * d + 1;
        let gutter = Rows {
            lo: y0.saturating_sub(g),
            hi: (y1 + g).min(h),
        };
        let base = Rows {
            lo: gutter.lo / d,
            hi: gutter.hi.div_ceil(d),
        };
        let thin = Rows {
            lo: (base.lo * d).saturating_sub(1),
            hi: (base.hi * d + 1).min(h),
        };
        let seeds = Rows {
            lo: thin.lo.saturating_sub(REACH + 1),
            hi: (thin.hi + REACH + 1).min(h),
        };
        let raw = Rows {
            lo: seeds.lo.saturating_sub(VOID_PASSES),
            hi: (seeds.hi + VOID_PASSES).min(h),
        };
        Self {
            own: Rows { lo: y0, hi: y1 },
            gutter,
            base,
            thin,
            seeds,
            raw,
        }
    }
}

/// A shade texel's receiver: a triangle and the barycentrics of its
/// centre, or no triangle.
#[derive(Clone, Copy)]
struct Cell {
    tri: u32,
    w: [f32; 3],
}

const EMPTY: Cell = Cell {
    tri: NONE,
    w: [0.0; 3],
};

/// A point on a triangle a ray leaves from: the triangle and the
/// barycentrics, so the smooth surface above it
/// (`receivers::smooth_point`) is found only for the rays that need it.
struct Point<'m> {
    position: V3,
    flat: V3,
    normal: V3,
    tri: &'m MeshTri,
    w: [f32; 3],
}

fn point(t: &MeshTri, w: [f32; 3]) -> Option<Point<'_>> {
    let flat = t.flat_normal()?;
    let p = t.v.map(|v| v.position);
    let position = add(add(scale(p[0], w[0]), scale(p[1], w[1])), scale(p[2], w[2]));
    Some(Point {
        position,
        flat,
        normal: receivers::smooth_normal(t, flat, w),
        tri: t,
        w,
    })
}

/// The receivers at the centres of the shade texels of `rows`: of the
/// page's triangles whose UVs hold a centre, the last. Row-major from
/// `rows.lo`. The workers take bands of rows, each walking the page's
/// triangles in order, so a centre still takes the last.
fn rasterise(mesh: &Mesh, page: &Page, f: &Frame, rows: Rows) -> Vec<Cell> {
    let [w, h] = f.size();
    let mut cells = vec![EMPTY; w as usize * (rows.hi.saturating_sub(rows.lo))];
    if rows.hi <= rows.lo {
        return cells;
    }
    let d = f.density as f32;
    // The page's triangles and the shade texels their UVs span, in order.
    let spans: Vec<(u32, [u32; 4])> = mesh
        .tris
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            if t.page != page.index || t.flat_normal().is_none() || receivers::bary(t, [0.0; 2]).is_none() {
                return None;
            }
            let s = t.v.map(|v| {
                [
                    (v.uv[0] * page.size[0] as f32 - f.crop[0] as f32) * d,
                    (v.uv[1] * page.size[1] as f32 - f.crop[1] as f32) * d,
                ]
            });
            let span = |k: usize, n: u32| {
                let lo = s.iter().map(|q| q[k]).fold(f32::INFINITY, f32::min);
                let hi = s.iter().map(|q| q[k]).fold(f32::NEG_INFINITY, f32::max);
                let (a, b) = ((lo - 0.5).ceil().max(0.0), (hi - 0.5).floor().min(n as f32 - 1.0));
                (a <= b).then_some((a as u32, b as u32))
            };
            let (Some((x0, x1)), Some((y0, y1))) = (span(0, w), span(1, h)) else {
                return None;
            };
            Some((i as u32, [x0, x1, y0, y1]))
        })
        .collect();
    let w = w as usize;
    let len = job_len(cells.len(), w);
    par_chunks(&mut cells, len, |start, band| {
        let lo = rows.lo + start / w;
        let hi = lo + band.len() / w;
        for &(i, [x0, x1, y0, y1]) in &spans {
            let t = &mesh.tris[i as usize];
            let (y0, y1) = (y0.max(lo as u32), y1.min(hi as u32 - 1));
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let q = f.uv(page.size, [x as f32 + 0.5, y as f32 + 0.5]);
                    if let Some(b) = receivers::bary(t, q)
                        && b.iter().all(|&v| v >= -1e-6)
                    {
                        band[(y as usize - lo) * w + x as usize] = Cell { tri: i, w: b };
                    }
                }
            }
        }
    });
    cells
}

/// A hard ray's answer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hard {
    Empty,
    Lit,
    /// Blocked, the blocker this far along the ray.
    Blocked(f32),
    Void,
    /// No hard answer: the texel takes its `V` as a soft texel. A ray
    /// facing the sun by the smooth normal but not the facet with no
    /// smooth surface above it, or a void the neighbours didn't fill.
    Soft,
}

impl Hard {
    fn lit(self) -> bool {
        self == Hard::Lit
    }
}

/// The hit's answer: a back face nearer than `near` is void, a farther
/// one contact.
fn outcome(rec: &Record, near: f32) -> Hard {
    match rec.hit() {
        None => Hard::Lit,
        Some(h) if !h.front && h.t < near => Hard::Void,
        Some(h) if !h.front => Hard::Blocked(0.0),
        Some(h) => Hard::Blocked(h.t),
    }
}

/// The ray from `p` to the sun, or its answer without one: facing away by
/// the smooth normal is blocked. Facing the sun by it but not by the
/// triangle's plane, the ray leaves from the smooth surface above the
/// triangle (as `sun::texel_rays` does from a lifted footprint point);
/// with no smooth surface there (a concave facet) the texel is soft at
/// its `V`, never contact shade.
fn ray(p: &Point<'_>, d: V3, lift: f32) -> Result<Ray, Hard> {
    if dot(d, p.normal) <= 0.0 {
        return Err(Hard::Blocked(0.0));
    }
    if dot(d, p.flat) <= 0.0 {
        return match receivers::smooth_point(p.tri, p.w) {
            Some(q) => Ok(Ray::new(crate::offset(q, p.flat, lift), d, flat::FAR)),
            None => Err(Hard::Soft),
        };
    }
    Ok(Ray::new(add(p.position, scale(p.flat, lift)), d, flat::FAR))
}

/// The distance under which a back face makes a ray from triangle `t`
/// void: one page texel, at most [`MAX_VOID_DISTANCE`].
fn near_of(t: &MeshTri, page: &Page) -> f32 {
    receivers::texel_world_size(t, page.size)
        .unwrap_or(0.0)
        .min(MAX_VOID_DISTANCE)
}

/// One batch of hard rays: the rays, the texel each leaves from (in
/// order), and the answers of the texels that need no ray.
#[derive(Default)]
struct HardBatch {
    rays: Vec<Ray>,
    who: Vec<usize>,
    answers: Vec<(usize, Hard)>,
}

/// The hard rays of `cells[lo..hi]`, made by the workers and gathered in
/// the texels' order.
fn hard_batch(mesh: &Mesh, cells: &[Cell], lo: usize, hi: usize, d: V3, lift: f32) -> HardBatch {
    let parts = par_ranges(hi - lo, job_len(hi - lo, 1), |r| {
        let mut part = HardBatch::default();
        for i in lo + r.start..lo + r.end {
            let c = cells[i];
            if c.tri == NONE {
                continue;
            }
            match point(&mesh.tris[c.tri as usize], c.w)
                .ok_or(Hard::Void)
                .and_then(|p| ray(&p, d, lift))
            {
                Ok(r) => {
                    part.rays.push(r);
                    part.who.push(i);
                }
                Err(answer) => part.answers.push((i, answer)),
            }
        }
        part
    });
    let mut batch = HardBatch {
        rays: Vec::with_capacity(parts.iter().map(|p| p.rays.len()).sum()),
        who: Vec::with_capacity(parts.iter().map(|p| p.who.len()).sum()),
        answers: Vec::with_capacity(parts.iter().map(|p| p.answers.len()).sum()),
    };
    for p in parts {
        batch.rays.extend(p.rays);
        batch.who.extend(p.who);
        batch.answers.extend(p.answers);
    }
    batch
}

/// A pair of neighbours that differ, bisected: shade-space points on the
/// lit and blocked sides, the blocked side's `t`, and the two triangles.
struct Edge {
    lit: [f32; 2],
    dark: [f32; 2],
    t: f32,
    tris: [u32; 2],
    chart: u32,
}

/// The point at UV `q` on whichever of `tris` holds it best.
fn point_at(mesh: &Mesh, tris: [u32; 2], q: [f32; 2]) -> Option<(Point<'_>, u32)> {
    let mut best: Option<(f32, u32, [f32; 3])> = None;
    for k in tris {
        if let Some(b) = receivers::bary(&mesh.tris[k as usize], q) {
            let m = b[0].min(b[1]).min(b[2]);
            if best.is_none_or(|(bm, _, _)| m > bm) {
                best = Some((m, k, b));
            }
        }
    }
    let (_, k, b) = best?;
    Some((point(&mesh.tris[k as usize], b)?, k))
}

/// An edge point: where, the blocked side's `t`, and its chart.
pub(crate) type Seed = ([f32; 2], f32, u32);

/// Shade texels either side of a seam the edge lattice reaches: the
/// distance search's reach.
const GHOST_REACH: f32 = SPREAD + 1.0;
/// The most rows a seam's lattice takes on a side, and the most points
/// along it.
const GHOST_ROWS: usize = 48;
const GHOST_ALONG: usize = 8192;
/// How far past its triangle (in barycentrics) a lattice point may lie and
/// still be on it.
const GHOST_TOL: f32 = 1e-3;

/// A lattice of points over the two sides of one seam, in world space
/// ("Seams"): `n` points along the edge (point `i` at `i + 0.5`), and
/// rows of them on each side at a step of `s`, the offset from the edge
/// `y` running negative into side 0's triangle and positive into side 1's.
/// A side's rows lie in its triangle's plane; the seam's other side is
/// that plane unfolded past the edge (the two charts are one surface
/// there).
pub(crate) struct Lattice {
    tris: [u32; 2],
    e: [V3; 2],
    /// In each triangle's plane, square to the edge, into the triangle.
    dir: [V3; 2],
    s: f32,
    n: usize,
    rows: [usize; 2],
    /// A shade texel's world size on each side.
    texel: [f32; 2],
}

impl Lattice {
    fn new(mesh: &Mesh, l: &receivers::SeamLink, shade_size: [u32; 2]) -> Option<Self> {
        let ts = l.tris.map(|k| &mesh.tris[k as usize]);
        let texel = [
            receivers::texel_world_size(ts[0], shade_size)?,
            receivers::texel_world_size(ts[1], shade_size)?,
        ];
        if !texel.iter().all(|t| t.is_finite() && *t > 0.0) {
            return None;
        }
        let e = [l.ends[0][0].position, l.ends[0][1].position];
        let edge = sub(e[1], e[0]);
        let len = length(edge);
        let along = unit(edge)?;
        let perp = |p: V3| {
            let v = sub(p, e[0]);
            sub(v, scale(along, dot(v, along)))
        };
        let mut dir = [[0.0; 3]; 2];
        for k in 0..2 {
            let third = ts[k]
                .v
                .iter()
                .map(|v| perp(v.position))
                .max_by(|a, b| length(*a).total_cmp(&length(*b)))?;
            dir[k] = unit(third)?;
        }
        let s = texel[0].min(texel[1]);
        let rows = texel.map(|t| ((GHOST_REACH * t / s).ceil() as usize).clamp(1, GHOST_ROWS));
        let n = ((len / s).ceil() as usize).clamp(2, GHOST_ALONG);
        Some(Self {
            tris: l.tris,
            e,
            dir,
            s,
            n,
            rows,
            texel,
        })
    }

    fn height(&self) -> usize {
        self.rows[0] + self.rows[1]
    }

    /// The offset of lattice row `j`: the rows on side 0 first, the one
    /// nearest the edge last.
    fn y(&self, j: usize) -> f32 {
        (j as f32 - self.rows[0] as f32 + 0.5) * self.s
    }

    /// The side a row's or offset's point is on.
    fn side(&self, y: f32) -> usize {
        usize::from(y >= 0.0)
    }

    /// The point `y` off the edge at `c` along it (in lattice points) in
    /// the plane of side `k`, `y` being the lattice's offset.
    fn on_plane(&self, c: f32, y: f32, k: usize) -> V3 {
        let u = c / self.n as f32;
        let at = add(self.e[0], scale(sub(self.e[1], self.e[0]), u));
        let inward = if k == 0 { -y } else { y };
        add(at, scale(self.dir[k], inward))
    }

    /// The hard ray from the lattice point `(c, y)`: of the triangle of
    /// the side it is on, or the answer that needs none; `Hard::Empty`
    /// where it lies off the triangle.
    fn ray(&self, mesh: &Mesh, c: f32, y: f32, d: V3, lift: f32) -> Result<Ray, Hard> {
        let k = self.side(y);
        let t = &mesh.tris[self.tris[k] as usize];
        let w = receivers::world_bary(t, self.on_plane(c, y, k)).ok_or(Hard::Empty)?;
        if w.iter().any(|&x| x < -GHOST_TOL) {
            return Err(Hard::Empty);
        }
        ray(&point(t, w).ok_or(Hard::Empty)?, d, lift)
    }
}

/// The lattices of `page`'s seams (`receivers::seam_links`, those whose two
/// sides draw the edge at different UVs).
pub(crate) fn seam_lattices(mesh: &Mesh, page: &Page, f: &Frame) -> Vec<Lattice> {
    let shade_size = [page.size[0] * f.density, page.size[1] * f.density];
    receivers::seam_links(mesh, &|t| t.page == page.index)
        .iter()
        .filter(|l| receivers::link_is_seam(l, [page.size; 2]))
        .filter_map(|l| Lattice::new(mesh, l, shade_size))
        .collect()
}

/// The sun's edge points across `page`'s seams, as seeds in both charts of
/// each: each seam's lattice, whose points on both sides of the edge are
/// one surface, has its neighbours that differ bisected ([`BISECT_RAYS`]
/// rays), and each edge point found is put in the UV of each side's
/// triangle, so the texels of both charts see the one shade edge. A texel
/// pair's bisection and the distance search read one chart only
/// (`sun_strip`); these are the edges that cross a chart's border. The
/// seeds of one point come together, side 0's first; those within the
/// distance search's reach of the border, the point's offset into a side's
/// plane being measured from the edge, are kept. The lattices are worked
/// in groups of at most [`SHADE_BATCH`] points.
pub(crate) fn seam_seeds(trace: Trace<'_>, mesh: &Mesh, page: &Page, f: &Frame, sun: &SunParams, lattices: &[Lattice]) -> Vec<Seed> {
    let Some(d) = unit(sun.direction) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut group: Vec<&Lattice> = Vec::new();
    let mut points = 0usize;
    for l in lattices {
        let size = l.n * l.height();
        if !group.is_empty() && points + size > SHADE_BATCH {
            ghost_group(trace, mesh, page, f, sun, d, &group, &mut out);
            group.clear();
            points = 0;
        }
        group.push(l);
        points += size;
    }
    if !group.is_empty() {
        ghost_group(trace, mesh, page, f, sun, d, &group, &mut out);
    }
    out
}

/// A pair of lattice neighbours that differ, bisected: their lattice
/// points on the lit and blocked sides, and the blocked side's `t`.
struct Pair {
    lattice: usize,
    lit: [f32; 2],
    dark: [f32; 2],
    t: f32,
}

#[allow(clippy::too_many_arguments)]
fn ghost_group(
    trace: Trace<'_>,
    mesh: &Mesh,
    page: &Page,
    f: &Frame,
    sun: &SunParams,
    d: V3,
    group: &[&Lattice],
    out: &mut Vec<Seed>,
) {
    let near = |l: &Lattice, y: f32| near_of(&mesh.tris[l.tris[l.side(y)] as usize], page);
    // The hard answers over each lattice, row-major.
    let mut hard: Vec<Vec<Hard>> = group.iter().map(|l| vec![Hard::Empty; l.n * l.height()]).collect();
    let mut rays: Vec<Ray> = Vec::new();
    let mut who: Vec<(usize, usize)> = Vec::new();
    for (g, l) in group.iter().enumerate() {
        for j in 0..l.height() {
            for i in 0..l.n {
                match l.ray(mesh, i as f32 + 0.5, l.y(j), d, sun.lift) {
                    Ok(r) => {
                        rays.push(r);
                        who.push((g, j * l.n + i));
                    }
                    Err(answer) => hard[g][j * l.n + i] = answer,
                }
            }
        }
    }
    if !rays.is_empty() {
        for (&(g, k), rec) in who.iter().zip(trace(&rays)) {
            let l = group[g];
            hard[g][k] = outcome(&rec, near(l, l.y(k / l.n)));
        }
    }
    // The neighbours, along the edge and across the rows, that differ.
    let usable = |h: Hard| matches!(h, Hard::Lit | Hard::Blocked(_));
    let mut pairs: Vec<Pair> = Vec::new();
    for (g, l) in group.iter().enumerate() {
        for j in 0..l.height() {
            for i in 0..l.n {
                let a = hard[g][j * l.n + i];
                for (ni, nj) in [(i + 1, j), (i, j + 1)] {
                    if ni >= l.n || nj >= l.height() {
                        continue;
                    }
                    let b = hard[g][nj * l.n + ni];
                    if !usable(a) || !usable(b) || a.lit() == b.lit() {
                        continue;
                    }
                    let (pa, pb) = ([i as f32 + 0.5, l.y(j)], [ni as f32 + 0.5, l.y(nj)]);
                    let (lit, dark, blocked) = if a.lit() { (pa, pb, b) } else { (pb, pa, a) };
                    pairs.push(Pair {
                        lattice: g,
                        lit,
                        dark,
                        t: match blocked {
                            Hard::Blocked(t) => t,
                            _ => 0.0,
                        },
                    });
                }
            }
        }
    }
    // Each pair's segment halved, its edge known to 1/32 of a step.
    for _ in 0..BISECT_RAYS {
        rays.clear();
        who.clear();
        let mut mids: Vec<[f32; 2]> = Vec::new();
        for k in 0..pairs.len() {
            let (lit, dark, lattice) = (pairs[k].lit, pairs[k].dark, pairs[k].lattice);
            let mid = [0.5 * (lit[0] + dark[0]), 0.5 * (lit[1] + dark[1])];
            match group[lattice].ray(mesh, mid[0], mid[1], d, sun.lift) {
                Ok(r) => {
                    rays.push(r);
                    who.push((k, mids.len()));
                    mids.push(mid);
                }
                // Facing away from the sun: blocked at contact.
                Err(Hard::Blocked(t)) => {
                    pairs[k].dark = mid;
                    pairs[k].t = t;
                }
                Err(_) => {}
            }
        }
        if rays.is_empty() {
            break;
        }
        for (&(k, m), rec) in who.iter().zip(trace(&rays)) {
            let l = group[pairs[k].lattice];
            match outcome(&rec, near(l, mids[m][1])) {
                Hard::Lit => pairs[k].lit = mids[m],
                Hard::Blocked(t) => {
                    pairs[k].dark = mids[m];
                    pairs[k].t = t;
                }
                _ => {}
            }
        }
    }
    // Each edge point in the UV of both sides' triangles.
    let density = f.density as f32;
    for p in &pairs {
        let l = group[p.lattice];
        let c = 0.5 * (p.lit[0] + p.dark[0]);
        let y = 0.5 * (p.lit[1] + p.dark[1]);
        for k in 0..2 {
            let inward = if k == 0 { -y } else { y };
            if inward.abs() > GHOST_REACH * l.texel[k] {
                continue;
            }
            let t = &mesh.tris[l.tris[k] as usize];
            let Some(w) = receivers::world_bary(t, l.on_plane(c, y, k)) else {
                continue;
            };
            let uv = receivers::uv_at(t, w);
            out.push((
                [
                    (uv[0] * page.size[0] as f32 - f.crop[0] as f32) * density,
                    (uv[1] * page.size[1] as f32 - f.crop[1] as f32) * density,
                ],
                p.t,
                t.chart,
            ));
        }
    }
}

/// One sun's layer over the strip `s`, its rows `s.own` written into
/// `out` (the whole layer, row-major), and how many neighbour pairs whose
/// upper or left texel is in `s.own` it bisected. `cells` are the
/// receivers of `s.raw`.
#[allow(clippy::too_many_arguments)]
fn sun_strip(
    trace: Trace<'_>,
    mesh: &Mesh,
    page: &Page,
    f: &Frame,
    cells: &[Cell],
    s: &Spans,
    v: &[f32],
    sun: &SunParams,
    ghosts: &[Seed],
    out: &mut [[u8; 2]],
    times: &mut Times,
) -> usize {
    let [w, h] = f.size().map(|s| s as usize);
    let r0 = s.raw.lo;
    let n = cells.len();
    let at = |x: usize, y: usize| (y - r0) * w + x;
    let d = unit(sun.direction).expect("a sun direction");
    let tan = sun.radius_degrees.to_radians().tan();
    let chart = |i: usize| mesh.tris[cells[i].tri as usize].chart;
    let covered = |i: usize| cells[i].tri != NONE;
    let centre = |i: usize| [(i % w) as f32 + 0.5, (r0 + i / w) as f32 + 0.5];

    // 1. Hard rays over `raw`, a batch at a time: the workers make the
    // next batch while the device traces this one.
    let at_hard = Instant::now();
    let mut hard = vec![Hard::Empty; n];
    let build = |lo: usize| hard_batch(mesh, cells, lo, (lo + SHADE_BATCH).min(n), d, sun.lift);
    let mut ahead = (n > 0).then(|| build(0));
    let mut lo = 0;
    while let Some(batch) = ahead.take() {
        let hi = (lo + SHADE_BATCH).min(n);
        let hits = std::thread::scope(|scope| {
            let next = (hi < n).then(|| scope.spawn(|| build(hi)));
            let hits = if batch.rays.is_empty() {
                Vec::new()
            } else {
                trace(&batch.rays)
            };
            ahead = next.map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)));
            hits
        });
        for &(i, answer) in &batch.answers {
            hard[i] = answer;
        }
        let who = &batch.who;
        par_chunks(&mut hard[lo..hi], job_len(hi - lo, 1), |start, part| {
            let first = lo + start;
            let from = who.partition_point(|&i| i < first);
            for (&i, rec) in who[from..].iter().zip(&hits[from..]) {
                if i >= first + part.len() {
                    break;
                }
                part[i - first] = outcome(rec, near_of(&mesh.tris[cells[i].tri as usize], page));
            }
        });
        lo = hi;
    }
    times.hard += at_hard.elapsed();
    let at_void = Instant::now();
    fill_void(&mut hard, cells, mesh, w);
    times.void += at_void.elapsed();

    // 2. Bisect each pair of neighbours of a chart in `seeds` that differ,
    // a batch at a time.
    let at_bisect = Instant::now();
    let mut seeds: Vec<Seed> = Vec::new();
    let mut owned = 0usize;
    let mut batch: Vec<Edge> = Vec::new();
    for y in s.seeds.lo..s.seeds.hi {
        for x in 0..w {
            let i = at(x, y);
            if !covered(i) {
                continue;
            }
            let right = (x + 1 < w).then(|| at(x + 1, y));
            let down = (y + 1 < s.seeds.hi).then(|| at(x, y + 1));
            for j in [right, down].into_iter().flatten() {
                if !covered(j) || chart(j) != chart(i) || hard[i].lit() == hard[j].lit() {
                    continue;
                }
                // A soft texel has no edge of its own: it reads `V`.
                if hard[i] == Hard::Soft || hard[j] == Hard::Soft {
                    continue;
                }
                let (l, k) = if hard[i].lit() { (i, j) } else { (j, i) };
                let t = match hard[k] {
                    Hard::Blocked(t) => t,
                    _ => 0.0,
                };
                owned += usize::from(s.own.has(y));
                batch.push(Edge {
                    lit: centre(l),
                    dark: centre(k),
                    t,
                    tris: [cells[l].tri, cells[k].tri],
                    chart: chart(i),
                });
                if batch.len() == SHADE_BATCH {
                    bisect(trace, mesh, page, f, d, sun, &mut batch, &mut seeds);
                }
            }
        }
    }
    bisect(trace, mesh, page, f, d, sun, &mut batch, &mut seeds);
    drop(batch);
    // The edges across seams, those in the rows the search reads.
    seeds.extend(
        ghosts
            .iter()
            .filter(|g| {
                let [x, y] = g.0;
                x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32 && s.seeds.has(y as usize)
            })
            .copied(),
    );
    times.bisect += at_bisect.elapsed();

    // 3 to 5. Distance, penumbra and soft texels over `thin`.
    let at_distance = Instant::now();
    let buckets = Buckets::new(&seeds, w, h, s.seeds);
    let reach = REACH as i64;
    let shade_size = [page.size[0] * f.density, page.size[1] * f.density];
    let mut rg = vec![[0.0f32; 2]; n];
    let (lo, hi) = (at(0, s.thin.lo), at(0, s.thin.hi.max(s.thin.lo)));
    par_chunks(&mut rg[lo..hi], job_len(hi - lo, w), |start, part| {
        for (j, out) in part.iter_mut().enumerate() {
            let i = lo + start + j;
            if !covered(i) {
                continue;
            }
            let c = centre(i);
            let ci = chart(i);
            let mut best: Option<(f32, f32)> = None;
            let (cx, cy) = (c[0].floor() as i64, c[1].floor() as i64);
            let (x0, x1) = ((cx - reach).max(0) as usize, (cx + reach).min(w as i64 - 1) as usize);
            let (y0, y1) = ((cy - reach).max(0), (cy + reach).min(h as i64 - 1));
            // No edge point under the window (most texels, far from any
            // edge): no search.
            let rows_to_search = if buckets.any(x0, x1, y0 as usize, y1 as usize) { y0..=y1 } else { 1..=0 };
            for by in rows_to_search {
                // The row's buckets `x0..=x1` in one run of items.
                for &k in buckets.row(by as usize, x0, x1) {
                    let (p, t, ch) = seeds[k as usize];
                    if ch != ci {
                        continue;
                    }
                    let d2 = (p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2);
                    if best.is_none_or(|(b, _)| d2 < b) {
                        best = Some((d2, t));
                    }
                }
            }
            let tri = &mesh.tris[cells[i].tri as usize];
            let (dist, p) = match best {
                Some((d2, t)) if d2.sqrt() < SPREAD => {
                    let normal = point(tri, cells[i].w).map_or([0.0, 0.0, 1.0], |p| p.normal);
                    let texel = receivers::texel_world_size(tri, shade_size).unwrap_or(0.0);
                    let p = if texel > 0.0 {
                        t * tan / dot(normal, d).max(COS_FLOOR) / texel
                    } else {
                        0.0
                    };
                    (d2.sqrt(), p)
                }
                _ => (SPREAD, 0.0),
            };
            let base = base_coords(f, c);
            let vb = v_at(page, v, tri.chart, base);
            // An edge across a chart's border has no point in the chart:
            // a texel with none in reach whose `V` parts from its hard
            // answer reads `V`, which runs on across the border
            // ([`LONE_BAR`]).
            let apart = (vb - if hard[i].lit() { 1.0 } else { 0.0 }).abs();
            let lone = dist >= SPREAD && apart > LONE_BAR;
            *out = if p > SPREAD || hard[i] == Hard::Soft || lone || apart > OPPOSE_BAR {
                soft_texel(vb)
            } else {
                let sd = if hard[i].lit() { dist } else { -dist };
                [0.5 + sd / (2.0 * SPREAD), (p / SPREAD).min(HARD_P)]
            };
        }
    });
    drop((hard, buckets, seeds));
    times.distance += at_distance.elapsed();

    // 6. Thin casters over the page rows `base`: decided on the layer as
    // it stands, then applied.
    let at_thin = Instant::now();
    let have: Vec<bool> = (0..n).map(covered).collect();
    let px = page.size[0];
    let dd = f.density as usize;
    let (cw, base_rows) = (f.crop[2] as usize, s.base.hi.saturating_sub(s.base.lo));
    let (rg_now, have_now) = (&rg, &have);
    let parts = par_ranges(base_rows, job_len(base_rows * cw, cw) / cw.max(1), |r| {
        let mut part: Vec<(usize, f32)> = Vec::new();
        for by in f.crop[1] + (s.base.lo + r.start) as u32..f.crop[1] + (s.base.lo + r.end) as u32 {
            for bx in f.crop[0]..f.crop[0] + f.crop[2] {
                let b = (by * px + bx) as usize;
                if !page.texels[b].covered() {
                    continue;
                }
                let (mut sum, mut count) = (0.0f32, 0u32);
                for k in 0..receivers::FOOTPRINT {
                    let q = [
                        bx as f32 + ((k % 4) as f32 + 0.5) / 4.0,
                        by as f32 + ((k / 4) as f32 + 0.5) / 4.0,
                    ];
                    let sp = [
                        (q[0] - f.crop[0] as f32) * f.density as f32,
                        (q[1] - f.crop[1] as f32) * f.density as f32,
                    ];
                    if let Some(x) = sample(rg_now, have_now, [w, h], r0, sp) {
                        sum += shade_of(x, 1.0, 0.0);
                        count += 1;
                    }
                }
                if count > 0 && (sum / count as f32 - v[b]).abs() > THIN_BAR {
                    part.push((b, sum / count as f32));
                }
            }
        }
        part
    });
    let thin: Vec<(usize, f32)> = parts.into_iter().flatten().collect();
    // `V`'s 64 rays put each footprint point's four in one quarter of the
    // disc, so at an edge the layer resolves `V` errs by up to 0.2: a
    // candidate stands only if a stratified trace agrees.
    let checked = recheck(trace, mesh, page, &thin, d, sun);
    let thin: Vec<(usize, f32)> = thin
        .iter()
        .zip(checked)
        .filter(|&(&(_, mean), at)| at.is_some_and(|at| (mean - at).abs() > THIN_BAR))
        .map(|(&(b, _), _)| (b, v[b]))
        .collect();
    for (b, vb) in thin {
        let (bx, by) = (b % px as usize - f.crop[0] as usize, b / px as usize - f.crop[1] as usize);
        for sy in by * dd..(by + 1) * dd {
            for sx in bx * dd..(bx + 1) * dd {
                let j = at(sx, sy);
                if have[j] {
                    rg[j] = soft_texel(vb);
                }
            }
        }
    }

    times.thin += at_thin.elapsed();

    // The gutter over `gutter`, then `own`'s bytes.
    let at_gutter = Instant::now();
    fill_gutter(&mut rg, have, w, r0, s.gutter, GUTTER * dd + 1);
    for y in s.own.lo..s.own.hi {
        for x in 0..w {
            out[y * w + x] = unorm_pack(rg[at(x, y)]);
        }
    }
    times.gutter += at_gutter.elapsed();
    owned
}

/// Bisects each pair of `batch` with [`BISECT_RAYS`] rays and adds their
/// edge points to `seeds`, in order; `batch` is left empty.
#[allow(clippy::too_many_arguments)]
fn bisect(
    trace: Trace<'_>,
    mesh: &Mesh,
    page: &Page,
    f: &Frame,
    d: V3,
    sun: &SunParams,
    batch: &mut Vec<Edge>,
    seeds: &mut Vec<Seed>,
) {
    for _ in 0..BISECT_RAYS {
        let mut answers = vec![Hard::Empty; batch.len()];
        let edges: &[Edge] = batch;
        // The workers make the rays, gathered in the pairs' order.
        let parts = par_chunks(&mut answers, job_len(edges.len(), 1), |start, part| {
            let (mut rays, mut who) = (Vec::new(), Vec::new());
            for (j, answer) in part.iter_mut().enumerate() {
                let (k, e) = (start + j, &edges[start + j]);
                let m = [0.5 * (e.lit[0] + e.dark[0]), 0.5 * (e.lit[1] + e.dark[1])];
                match point_at(mesh, e.tris, f.uv(page.size, m)) {
                    None => *answer = Hard::Void,
                    Some((p, tri)) => match ray(&p, d, sun.lift) {
                        Ok(r) => {
                            rays.push(r);
                            who.push((k, tri));
                        }
                        Err(a) => *answer = a,
                    },
                }
            }
            (rays, who)
        });
        let (mut rays, mut who) = (Vec::new(), Vec::new());
        for (r, w) in parts {
            rays.extend(r);
            who.extend(w);
        }
        if !rays.is_empty() {
            for ((k, tri), rec) in who.into_iter().zip(trace(&rays)) {
                answers[k] = outcome(&rec, near_of(&mesh.tris[tri as usize], page));
            }
        }
        for (e, a) in batch.iter_mut().zip(answers) {
            let m = [0.5 * (e.lit[0] + e.dark[0]), 0.5 * (e.lit[1] + e.dark[1])];
            match a {
                Hard::Lit => e.lit = m,
                // Void inside a bisect is a point inside a solid: shade
                // at contact.
                Hard::Blocked(t) => (e.dark, e.t) = (m, t),
                Hard::Void | Hard::Soft | Hard::Empty => (e.dark, e.t) = (m, 0.0),
            }
        }
    }
    seeds.extend(
        batch
            .drain(..)
            .map(|e| ([0.5 * (e.lit[0] + e.dark[0]), 0.5 * (e.lit[1] + e.dark[1])], e.t, e.chart)),
    );
}

/// Disc samples each footprint point traces in [`recheck`].
pub const RECHECK_DISC: usize = 16;

/// The visibility of each page texel of `candidates` (its index first) by
/// a stratified trace: [`RECHECK_DISC`] rays over the disc from each of
/// its 16 footprint points, on a Fibonacci spiral turned a sixteenth of a
/// turn a point, lifted and answered as `sun::visibility` answers (below
/// the smooth normal's plane blocked, below the triangle's void unless
/// the point sits on the smooth surface, a back face nearer than one
/// texel void). `None` where every ray is void.
fn recheck(
    trace: Trace<'_>,
    mesh: &Mesh,
    page: &Page,
    candidates: &[(usize, f32)],
    d: V3,
    sun: &SunParams,
) -> Vec<Option<f32>> {
    let (e1, e2) = crate::sun::frame(d);
    let tan = sun.radius_degrees.to_radians().tan();
    let golden = std::f32::consts::PI * (3.0 - 5f32.sqrt());
    let per = receivers::FOOTPRINT * RECHECK_DISC;
    // Per candidate: rays seen open and rays counted.
    let mut counts = vec![(0u32, 0u32); candidates.len()];
    let near: Vec<f32> = candidates
        .iter()
        .map(|&(b, _)| near_of(&mesh.tris[page.texels[b].tri as usize], page))
        .collect();
    let group = (SHADE_BATCH / per).max(1);
    for (g, block) in candidates.chunks(group).enumerate() {
        // The workers make the block's rays, gathered in its order, and
        // count each candidate's rays below its smooth normal.
        let first = g * group;
        let len = job_len(block.len() * per, per) / per;
        let parts = par_chunks(&mut counts[first..first + block.len()], len, |start, part| {
            let (mut rays, mut who) = (Vec::new(), Vec::new());
            for (j, count) in part.iter_mut().enumerate() {
                let c = first + start + j;
                let b = block[start + j].0;
                let texel = &page.texels[b];
                let (x, y) = (b as u32 % page.size[0], b as u32 / page.size[0]);
                for k in 0..receivers::FOOTPRINT {
                    let p = receivers::footprint_at(mesh, page, x, y, k);
                    let turn = std::f32::consts::TAU * k as f32 / receivers::FOOTPRINT as f32;
                    for s in 0..RECHECK_DISC {
                        let r = tan * ((s as f32 + 0.5) / RECHECK_DISC as f32).sqrt();
                        let a = turn + golden * s as f32;
                        let Some(dir) = unit(add(d, add(scale(e1, r * a.cos()), scale(e2, r * a.sin())))) else {
                            continue;
                        };
                        if dot(dir, texel.normal) <= 0.0 {
                            count.1 += 1;
                            continue;
                        }
                        let lifted = page.footprints.as_ref().is_some_and(|f| f.lifted(b, k));
                        if dot(dir, texel.flat) <= 0.0 && !lifted {
                            continue;
                        }
                        rays.push(Ray::new(crate::offset(p, texel.flat, sun.lift), dir, flat::FAR));
                        who.push(c);
                    }
                }
            }
            (rays, who)
        });
        let (mut rays, mut who) = (Vec::new(), Vec::new());
        for (r, w) in parts {
            rays.extend(r);
            who.extend(w);
        }
        if rays.is_empty() {
            continue;
        }
        for (c, rec) in who.into_iter().zip(trace(&rays)) {
            match rec.hit() {
                None => counts[c] = (counts[c].0 + 1, counts[c].1 + 1),
                Some(h) if !h.front && h.t < near[c] => {}
                Some(_) => counts[c].1 += 1,
            }
        }
    }
    counts
        .into_iter()
        .map(|(open, all)| (all > 0).then(|| open as f32 / all as f32))
        .collect()
}

/// Shade-space point `s`'s page texel coordinates (texel `k` spans
/// `k..k + 1`).
fn base_coords(f: &Frame, s: [f32; 2]) -> [f32; 2] {
    let d = f.density as f32;
    [f.crop[0] as f32 + s[0] / d, f.crop[1] as f32 + s[1] / d]
}

/// `V` at page texel coordinates `b`, bilinear over the covered texels of
/// `chart`; the texel `b` is in where none of the four is.
fn v_at(page: &Page, v: &[f32], chart: u32, b: [f32; 2]) -> f32 {
    let [w, h] = page.size;
    let fx = (b[0] - 0.5).clamp(0.0, (w - 1) as f32);
    let fy = (b[1] - 0.5).clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (fx.floor() as u32, fy.floor() as u32);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (ax, ay) = (fx - x0 as f32, fy - y0 as f32);
    let (mut sum, mut total) = (0.0f32, 0.0f32);
    for (x, y, k) in [
        (x0, y0, (1.0 - ax) * (1.0 - ay)),
        (x1, y0, ax * (1.0 - ay)),
        (x0, y1, (1.0 - ax) * ay),
        (x1, y1, ax * ay),
    ] {
        let i = (y * w + x) as usize;
        let t = &page.texels[i];
        if k > 0.0 && t.covered() && t.chart == chart {
            sum += k * v[i];
            total += k;
        }
    }
    if total > 0.0 {
        return sum / total;
    }
    let (x, y) = ((b[0].max(0.0) as u32).min(w - 1), (b[1].max(0.0) as u32).min(h - 1));
    v[(y * w + x) as usize]
}

/// `[d, p]` at shade-space point `s`, bilinear over the texels that hold
/// data; `None` where none of the four does. `rg` and `have` hold the
/// rows from `r0` of a layer of `size`, and the four are among them.
fn sample(rg: &[[f32; 2]], have: &[bool], size: [usize; 2], r0: usize, s: [f32; 2]) -> Option<[f32; 2]> {
    let [w, h] = size;
    let fx = (s[0] - 0.5).clamp(0.0, (w - 1) as f32);
    let fy = (s[1] - 0.5).clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (ax, ay) = (fx - x0 as f32, fy - y0 as f32);
    let (mut sum, mut total) = ([0.0f32; 2], 0.0f32);
    for (x, y, k) in [
        (x0, y0, (1.0 - ax) * (1.0 - ay)),
        (x1, y0, ax * (1.0 - ay)),
        (x0, y1, (1.0 - ax) * ay),
        (x1, y1, ax * ay),
    ] {
        if k > 0.0 {
            let i = (y - r0) * w + x;
            if have[i] {
                sum = [sum[0] + k * rg[i][0], sum[1] + k * rg[i][1]];
                total += k;
            }
        }
    }
    (total > 0.0).then(|| [sum[0] / total, sum[1] / total])
}

/// Gives each void texel of the rows `hard` holds (`w` wide) the answer
/// most of its chart neighbours give (blocked on a tie, at their mean
/// `t`), spreading inwards [`VOID_PASSES`] rings at most; what is left is
/// soft at its `V` ([`Hard::Soft`]), not contact shade.
fn fill_void(hard: &mut [Hard], cells: &[Cell], mesh: &Mesh, w: usize) {
    let h = hard.len() / w.max(1);
    let chart = |i: usize| mesh.tris[cells[i].tri as usize].chart;
    for _ in 0..VOID_PASSES {
        let mut write = Vec::new();
        for i in 0..w * h {
            if hard[i] != Hard::Void {
                continue;
            }
            let (x, y) = (i % w, i / w);
            let (mut lit, mut blocked, mut t) = (0u32, 0u32, 0.0f32);
            for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = yy * w + xx;
                    if cells[j].tri == NONE || chart(j) != chart(i) {
                        continue;
                    }
                    match hard[j] {
                        Hard::Lit => lit += 1,
                        Hard::Blocked(b) => {
                            blocked += 1;
                            t += b;
                        }
                        _ => {}
                    }
                }
            }
            if lit + blocked > 0 {
                let answer = if lit > blocked {
                    Hard::Lit
                } else {
                    Hard::Blocked(t / blocked as f32)
                };
                write.push((i, answer));
            }
        }
        if write.is_empty() {
            break;
        }
        for (i, a) in write {
            hard[i] = a;
        }
    }
    for x in hard.iter_mut().filter(|x| **x == Hard::Void) {
        *x = Hard::Soft;
    }
}

/// Spreads `[d, p]` from the texels of `rows` that have it into the rest
/// of `rows`, `passes` rings deep; what is left is lit. `rg` and `have`
/// hold the rows from `r0`, `w` wide.
///
/// A pass writes exactly the texels without data that touch one with it,
/// so after the first (every row, on the workers) a pass looks only at
/// the texels about the last pass's writes: the ring it grew. Each texel
/// is written once, from the texels the pass before left, so the result
/// is the full scan's ([`fill_gutter_scan`]) bit for bit.
pub(crate) fn fill_gutter(rg: &mut [[f32; 2]], mut have: Vec<bool>, w: usize, r0: usize, rows: Rows, passes: usize) {
    let at = |x: usize, y: usize| (y - r0) * w + x;
    let place = |i: usize| (i % w, r0 + i / w);
    // The mean of the texels with data about `(x, y)` in `rows`.
    let mean = |rg: &[[f32; 2]], have: &[bool], x: usize, y: usize| {
        let (mut sum, mut count) = ([0.0f32; 2], 0u32);
        for yy in y.saturating_sub(1).max(rows.lo)..=(y + 1).min(rows.hi - 1) {
            for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                let j = at(xx, yy);
                if have[j] {
                    sum = [sum[0] + rg[j][0], sum[1] + rg[j][1]];
                    count += 1;
                }
            }
        }
        (count > 0).then(|| [sum[0] / count as f32, sum[1] / count as f32])
    };
    let n_rows = rows.hi.saturating_sub(rows.lo);
    let mut write: Vec<(usize, [f32; 2])> = if passes == 0 {
        Vec::new()
    } else {
        let (now, had) = (&*rg, &have[..]);
        par_ranges(n_rows, job_len(n_rows * w, w) / w.max(1), |r| {
            let mut part = Vec::new();
            for y in rows.lo + r.start..rows.lo + r.end {
                for x in 0..w {
                    let i = at(x, y);
                    if !had[i]
                        && let Some(m) = mean(now, had, x, y)
                    {
                        part.push((i, m));
                    }
                }
            }
            part
        })
        .into_iter()
        .flatten()
        .collect()
    };
    let mut queued = vec![false; have.len()];
    for pass in 0..passes {
        if write.is_empty() {
            break;
        }
        for &(i, x) in &write {
            rg[i] = x;
            have[i] = true;
        }
        if pass + 1 == passes {
            break;
        }
        // The ring about this pass's writes, then its means.
        let mut next = Vec::new();
        for &(i, _) in &write {
            let (x, y) = place(i);
            for yy in y.saturating_sub(1).max(rows.lo)..=(y + 1).min(rows.hi - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = at(xx, yy);
                    if !have[j] && !queued[j] {
                        queued[j] = true;
                        next.push(j);
                    }
                }
            }
        }
        write.clear();
        write.extend(next.into_iter().filter_map(|j| {
            let (x, y) = place(j);
            mean(&*rg, &have[..], x, y).map(|m| (j, m))
        }));
    }
    for y in rows.lo..rows.hi {
        for x in 0..w {
            let i = at(x, y);
            if !have[i] {
                rg[i] = [1.0, 0.0];
            }
        }
    }
}

/// [`fill_gutter`] as a full scan of `rows` each pass: the tests' oracle.
#[cfg(test)]
pub(crate) fn fill_gutter_scan(rg: &mut [[f32; 2]], mut have: Vec<bool>, w: usize, r0: usize, rows: Rows, passes: usize) {
    let at = |x: usize, y: usize| (y - r0) * w + x;
    for _ in 0..passes {
        let mut write = Vec::new();
        for y in rows.lo..rows.hi {
            for x in 0..w {
                let i = at(x, y);
                if have[i] {
                    continue;
                }
                let (mut sum, mut count) = ([0.0f32; 2], 0u32);
                for yy in y.saturating_sub(1).max(rows.lo)..=(y + 1).min(rows.hi - 1) {
                    for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        let j = at(xx, yy);
                        if have[j] {
                            sum = [sum[0] + rg[j][0], sum[1] + rg[j][1]];
                            count += 1;
                        }
                    }
                }
                if count > 0 {
                    write.push((i, [sum[0] / count as f32, sum[1] / count as f32]));
                }
            }
        }
        if write.is_empty() {
            break;
        }
        for (i, x) in write {
            rg[i] = x;
            have[i] = true;
        }
    }
    for y in rows.lo..rows.hi {
        for x in 0..w {
            let i = at(x, y);
            if !have[i] {
                rg[i] = [1.0, 0.0];
            }
        }
    }
}

/// The edge points under each shade texel of `rows`, for the distance's
/// search.
struct Buckets {
    width: usize,
    rows: Rows,
    start: Vec<u32>,
    items: Vec<u32>,
    /// The buckets' counts summed over rectangles: `(w + 1)` by one more
    /// than `rows`' rows, so [`Buckets::any`] reads four of them.
    sums: Vec<u32>,
}

impl Buckets {
    /// `seeds` of a layer `w` by `h`, each in `rows`.
    fn new(seeds: &[Seed], w: usize, h: usize, rows: Rows) -> Self {
        let cells = w * (rows.hi - rows.lo);
        let cell = |at: [f32; 2]| {
            let x = (at[0].max(0.0) as usize).min(w - 1);
            let y = (at[1].max(0.0) as usize).min(h - 1).clamp(rows.lo, rows.hi.max(1) - 1);
            (y - rows.lo) * w + x
        };
        let mut start = vec![0u32; cells + 1];
        for s in seeds {
            start[cell(s.0) + 1] += 1;
        }
        for j in 0..cells {
            start[j + 1] += start[j];
        }
        let mut next = start.clone();
        let mut items = vec![0u32; seeds.len()];
        for (k, s) in seeds.iter().enumerate() {
            let c = cell(s.0);
            items[next[c] as usize] = k as u32;
            next[c] += 1;
        }
        let nrows = rows.hi.saturating_sub(rows.lo);
        let sw = w + 1;
        let mut sums = vec![0u32; sw * (nrows + 1)];
        if !seeds.is_empty() {
            for r in 0..nrows {
                for x in 0..w {
                    let j = r * w + x;
                    let c = start[j + 1] - start[j];
                    sums[(r + 1) * sw + x + 1] = c + sums[r * sw + x + 1] + sums[(r + 1) * sw + x] - sums[r * sw + x];
                }
            }
        }
        Self {
            width: w,
            rows,
            start,
            items,
            sums,
        }
    }

    /// Whether any edge point is under shade texels `x0..=x1` of rows
    /// `y0..=y1` (the rows of `rows` among them): whether [`Buckets::row`]
    /// has an item in any of them.
    fn any(&self, x0: usize, x1: usize, y0: usize, y1: usize) -> bool {
        let (lo, hi) = (y0.max(self.rows.lo), (y1 + 1).min(self.rows.hi));
        if x1 < x0 || hi <= lo || self.items.is_empty() {
            return false;
        }
        let sw = self.width + 1;
        let (r0, r1) = (lo - self.rows.lo, hi - self.rows.lo);
        let at = |r: usize, x: usize| self.sums[r * sw + x] as i64;
        at(r1, x1 + 1) - at(r0, x1 + 1) - at(r1, x0) + at(r0, x0) > 0
    }

    /// The edge points under shade texel `(x, y)`: the tests' oracle for
    /// [`Buckets::row`].
    #[cfg(test)]
    fn at(&self, x: usize, y: usize) -> &[u32] {
        if !self.rows.has(y) {
            return &[];
        }
        let j = (y - self.rows.lo) * self.width + x;
        &self.items[self.start[j] as usize..self.start[j + 1] as usize]
    }

    /// The edge points under shade texels `x0..=x1` of row `y`, bucket by
    /// bucket in order: the buckets of a row are one run of items, so the
    /// search reads a row of its window at once.
    fn row(&self, y: usize, x0: usize, x1: usize) -> &[u32] {
        if !self.rows.has(y) || x1 < x0 {
            return &[];
        }
        let j = (y - self.rows.lo) * self.width;
        &self.items[self.start[j + x0] as usize..self.start[j + x1 + 1] as usize]
    }
}

/// [`Buckets::row`] is the run of [`Buckets::at`] over the row's texels,
/// for seeds anywhere in `rows`, at its edges and past them.
#[cfg(test)]
pub(crate) fn buckets_rows_match(seeds: &[([f32; 2], f32, u32)], w: usize, h: usize, rows: (usize, usize)) {
    let rows = Rows { lo: rows.0, hi: rows.1 };
    let b = Buckets::new(seeds, w, h, rows);
    for y in rows.lo.saturating_sub(2)..(rows.hi + 2).min(h) {
        for x0 in 0..w {
            for x1 in x0..w {
                let run: Vec<u32> = (x0..=x1).flat_map(|x| b.at(x, y).iter().copied()).collect();
                assert_eq!(b.row(y, x0, x1), run.as_slice(), "row {y}, {x0}..={x1}");
            }
        }
    }
    // The window test is the rows' runs: any item under the window.
    for y0 in 0..h {
        for y1 in y0..h.min(y0 + 7) {
            for x0 in (0..w).step_by(3) {
                for x1 in (x0..w).step_by(2) {
                    let items = (y0..=y1).any(|y| !b.row(y, x0, x1).is_empty());
                    assert_eq!(b.any(x0, x1, y0, y1), items, "window {x0}..={x1} by {y0}..={y1}");
                }
            }
        }
    }
}

/// The texels a mip chain of a `w` by `h` layer holds, down to the level
/// whose shorter edge is [`MIP_FLOOR`] (as `finish` stops the base
/// layers).
fn chain_texels(mut w: u64, mut h: u64) -> u64 {
    let mut n = w * h;
    while (w.min(h) >> 1) >= MIP_FLOOR as u64 {
        (w, h) = (w >> 1, h >> 1);
        n += w * h;
    }
    n
}

/// The bytes a page's shade layers hold over `crop` at `density` (0: one
/// texel) for `suns` suns, every mip.
pub fn layer_bytes(crop: [u32; 4], density: u32, suns: usize) -> u64 {
    let (w, h) = if density == 0 {
        (1, 1)
    } else {
        (u64::from(crop[2] * density), u64::from(crop[3] * density))
    };
    chain_texels(w, h) * lm::SHADE_TEXEL_BYTES * suns as u64
}

/// A page's shade as the picker weighs it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Want {
    pub crop: [u32; 4],
    /// The density it was baked at; 0 for one texel.
    pub density: u32,
    /// Its edges in page texels ([`Baked::edge`]).
    pub edge: f32,
}

/// "Density per page", rule 3: while the layers of `wants` for `suns` suns
/// pass `budget` bytes, the page with the least edge length a byte (the
/// first in page order of equals) drops one step; a page at density 1 or
/// one texel drops no further. Returns each page's density.
pub fn pick(wants: &[Want], suns: usize, budget: u64) -> Vec<u32> {
    let mut d: Vec<u32> = wants.iter().map(|w| w.density).collect();
    loop {
        let total: u64 = wants.iter().zip(&d).map(|(w, &d)| layer_bytes(w.crop, d, suns)).sum();
        if total <= budget {
            break;
        }
        let drop = wants
            .iter()
            .zip(&d)
            .enumerate()
            .filter(|(_, (_, d))| **d > 1)
            .map(|(i, (w, &d))| (i, w.edge / layer_bytes(w.crop, d, suns).max(1) as f32))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((i, _)) = drop else { break };
        d[i] /= 2;
    }
    d
}

/// `s` (mip 0 only) at half its density: each texel from the four under
/// it. Where one of them is soft the four's drawn shade is averaged into a
/// soft texel; else their distance and width are averaged and halved into
/// the new texels. One texel or density 1 is left as it is.
pub fn halve(s: &mut Shade) {
    let density = s.width / s.crop[2].max(1);
    if density <= 1 || (s.width, s.height) == (1, 1) {
        return;
    }
    let (sw, w, h) = (s.width as usize, (s.width / 2) as usize, (s.height / 2) as usize);
    let Some(level) = s.mips.first_mut() else { return };
    for layer in level.iter_mut() {
        let mut out = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| layer[(2 * y + j) * sw + 2 * x + i]);
                out.push(combine(four));
            }
        }
        *layer = out;
    }
    s.mips.truncate(1);
    (s.width, s.height) = (w as u32, h as u32);
}

fn combine(four: [[u8; 2]; 4]) -> [u8; 2] {
    if four.iter().any(|t| t[1] == 255) {
        let v = four.iter().map(|&t| shade_of(unorm_pair(t), 1.0, 0.0)).sum::<f32>() / 4.0;
        return unorm_pack(soft_texel(v));
    }
    let (mut sd, mut p) = (0.0f32, 0.0f32);
    for t in four {
        let [r, g] = unorm_pair(t);
        sd += (r - 0.5) * 2.0 * SPREAD;
        p += g * SPREAD;
    }
    let (sd, p) = (sd / 8.0, p / 8.0);
    unorm_pack([0.5 + sd / (2.0 * SPREAD), (p / SPREAD).min(HARD_P)])
}

/// Adds `s`'s mips below mip 0: box means of `[d, p]`, down to the level
/// whose shorter edge is [`MIP_FLOOR`]. A distance in a mip stays in mip
/// 0's shade texels, which the arm measures in.
pub fn with_mips(s: &mut Shade) {
    s.mips.truncate(1);
    let (mut w, mut h) = (s.width as usize, s.height as usize);
    while (w.min(h) >> 1) >= MIP_FLOOR {
        let (dw, dh) = (w >> 1, h >> 1);
        let last = s.mips.last().expect("mip 0");
        let next: Vec<Vec<[u8; 2]>> = last
            .iter()
            .map(|layer| {
                let mut out = Vec::with_capacity(dw * dh);
                for y in 0..dh {
                    for x in 0..dw {
                        let (x0, x1) = (x * w / dw, ((x + 1) * w).div_ceil(dw).min(w));
                        let (y0, y1) = (y * h / dh, ((y + 1) * h).div_ceil(dh).min(h));
                        let (mut sum, mut n) = ([0.0f32; 2], 0.0f32);
                        for yy in y0..y1 {
                            for xx in x0..x1 {
                                let [r, g] = unorm_pair(layer[yy * w + xx]);
                                sum = [sum[0] + r, sum[1] + g];
                                n += 1.0;
                            }
                        }
                        out.push(unorm_pack([sum[0] / n, sum[1] / n]));
                    }
                }
                out
            })
            .collect();
        s.mips.push(next);
        (w, h) = (dw, dh);
    }
}

/// The shade layers' gutter, made to agree with the finished `V`: every
/// shade texel whose page texel no triangle covers (`covered`, row-major
/// over the page) becomes the soft texel of `page`'s mip 0 `V` at that page
/// texel, per sun; so does a covered texel whose drawn shade parts from
/// that `V` by over [`OPPOSE_BAR`]. The bake's own gutter ([`fill_gutter`]) copies the
/// neighbours' hard answers before the finish, so it parts from `V`, whose
/// gutter the finish fills and stitches; a border drawn from these texels
/// would read one over the shade and the other over `V`. Call it over the
/// finished pages (after `finish::stitch_pages`) and before [`with_mips`].
/// A page with no shade, or one whose layer is a single texel, is left.
pub fn rewrite_gutter(page: &mut lm::Page, covered: &[bool]) {
    let (pw, ph) = (page.width as usize, page.height as usize);
    let Some(base) = page.mips.first() else { return };
    let Some(s) = page.shade.as_mut() else { return };
    let [cx, cy, cw, ch] = s.crop;
    let (w, h) = (s.width as usize, s.height as usize);
    if w == 0 || h == 0 || cw == 0 || ch == 0 || covered.len() != pw * ph || ((w, h) == (1, 1) && (cw, ch) != (1, 1)) {
        return;
    }
    let dd = w / cw as usize;
    if dd == 0 || w != cw as usize * dd || h != ch as usize * dd {
        return;
    }
    let Some(level) = s.mips.first_mut() else { return };
    for (k, layer) in level.iter_mut().enumerate() {
        let Some(v) = base.suns.get(k) else { continue };
        for sy in 0..h {
            for sx in 0..w {
                let (px, py) = (cx as usize + sx / dd, cy as usize + sy / dd);
                if px >= pw || py >= ph {
                    continue;
                }
                let b = py * pw + px;
                let vis = lm::snorm8_unpack(v[b][3]).clamp(0.0, 1.0);
                let t = &mut layer[sy * w + sx];
                if covered[b] {
                    // A covered texel keeps its answer unless the finish
                    // turned `V` against it ([`OPPOSE_BAR`]): a sliver's
                    // texel whose point lies off its triangle, stitched.
                    // On a chart's border (a gutter texel beside it) the
                    // bar is [`BORDER_BAR`]: an edge along the border is
                    // placed by each chart apart, and `V` runs on across.
                    let border = [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)].iter().any(|&(ox, oy)| {
                        let (nx, ny) = (px as i64 + ox, py as i64 + oy);
                        nx < 0 || ny < 0 || nx >= pw as i64 || ny >= ph as i64 || !covered[ny as usize * pw + nx as usize]
                    });
                    let bar = if border { BORDER_BAR } else { OPPOSE_BAR };
                    if (shade_of(unorm_pair(*t), 1.0, 0.0) - vis).abs() <= bar {
                        continue;
                    }
                }
                *t = unorm_pack(soft_texel(vis));
            }
        }
    }
}

#[cfg(test)]
mod gutter_tests {
    use super::*;

    #[test]
    fn gutter_texels_take_the_finished_v_as_soft_texels() {
        // A 2x1 page: texel 0 covered, texel 1 gutter; shade density 2.
        let mut page = lm::Page {
            width: 2,
            height: 1,
            mips: vec![lm::Level {
                suns: vec![vec![[0, 0, 0, lm::snorm8_pack(0.9)], [0, 0, 0, lm::snorm8_pack(0.4)]]],
                ..lm::Level::default()
            }],
            ..lm::Page::default()
        };
        let hard = unorm_pack([0.9, 0.0]);
        page.shade = Some(Shade {
            crop: [0, 0, 2, 1],
            width: 4,
            height: 2,
            mips: vec![vec![vec![hard; 8]]],
        });
        rewrite_gutter(&mut page, &[true, false]);
        let soft = unorm_pack(soft_texel(lm::snorm8_unpack(lm::snorm8_pack(0.4))));
        let l = &page.shade.as_ref().unwrap().mips[0][0];
        for y in 0..2 {
            assert_eq!(&l[y * 4..y * 4 + 2], &[hard, hard], "covered texel kept");
            assert_eq!(&l[y * 4 + 2..y * 4 + 4], &[soft, soft], "gutter is soft V");
        }
        // A border texel whose hard answer (lit) the finished `V` (0.25)
        // opposes by over BORDER_BAR reads `V` too.
        page.mips[0].suns[0][0][3] = lm::snorm8_pack(0.25);
        page.shade.as_mut().unwrap().mips = vec![vec![vec![hard; 8]]];
        rewrite_gutter(&mut page, &[true, false]);
        let opposed = unorm_pack(soft_texel(lm::snorm8_unpack(lm::snorm8_pack(0.25))));
        let l = &page.shade.as_ref().unwrap().mips[0][0];
        for y in 0..2 {
            assert_eq!(&l[y * 4..y * 4 + 2], &[opposed, opposed], "opposed border texel is soft V");
        }
    }
}
