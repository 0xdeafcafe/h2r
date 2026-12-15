//! The sun's visibility (gpu-lightmaps.md, "The bake", step 4): for each
//! covered texel, `V` in `0..=1`, the share of its rays that reach the
//! sky. Each ray starts at one of the texel's 16 footprint positions
//! (`receivers::footprint_at`), lifted off the surface along the
//! triangle's own normal, and goes to a point on the sun's disc; the
//! tracer says whether anything covered is in the way. A ray that leaves
//! below the smooth normal's plane counts as blocked, so a texel facing
//! away from the sun has `V = 0`. A ray between that plane and the
//! triangle's own is void, unless its footprint point sits on the smooth
//! surface above the triangle (`receivers::smooth_point`), from where it is
//! traced. A ray above the triangle's own plane leaves the triangle
//! (`receivers::facet_point`), never the smooth surface, which over a
//! large triangle with bent normals lies above the stones that shade it.
//! A ray that would start inside a solid is void and left out of
//! `V`; a texel over half of whose rays are void is filled from its
//! neighbours ([`visibility_pages`]). Origins take the scale-relative
//! bias ([`crate::offset`]).
//!
//! Nothing is random. Sample `i` of `n` for a texel is the Hammersley
//! point `((i + 0.5) / n, radical(i))` turned by two hashes of the texel
//! (as `transport` turns its set), mapped to the disc by area; the
//! footprint position is `(7 i + h) mod 16` for a third hash `h`, which
//! visits all 16 when `n` is 16 or more. The same inputs on the same GPU
//! give the same `V`.
use crate::flat::{self, Ray, Record};
use crate::gpu::{BATCH, Tracer};
use crate::receivers::{self, FOOTPRINT, Mesh, Page};
use crate::transport::{hash01, par_map, radical};
use crate::{V3, add, cross, dot, scale, unit};
use std::ops::Range;
use std::time::{Duration, Instant};

/// Rays a texel traces at each tier (gpu-lightmaps.md, "The bake").
pub const DRAFT: u32 = 1;
pub const STANDARD: u32 = 16;
pub const FINAL: u32 = 64;
/// The sun's angular radius in degrees unless a recipe says otherwise.
pub const DISC_DEGREES: f32 = 0.27;

#[derive(Clone, Copy, Debug)]
pub struct SunParams {
    /// Towards the sun; need not be unit.
    pub direction: V3,
    /// The disc's angular radius, in degrees.
    pub radius_degrees: f32,
    /// Rays a texel traces: [`DRAFT`], [`STANDARD`] or [`FINAL`].
    pub rays: u32,
    /// How far a ray's origin is lifted along the texel's normal.
    pub lift: f32,
}

impl SunParams {
    pub fn new(direction: V3, rays: u32) -> Self {
        Self {
            direction,
            radius_degrees: DISC_DEGREES,
            rays,
            lift: 2e-3,
        }
    }
}

/// Two unit vectors that with `d` make a frame.
pub(crate) fn frame(d: V3) -> (V3, V3) {
    let a = if d[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let e1 = unit(cross(d, a)).expect("a direction off the axis");
    (e1, cross(d, e1))
}

fn fract(x: f32) -> f32 {
    x - x.floor()
}

/// Texel `(x, y)`'s rays on `page`: `params.rays` of them, less those that
/// leave below the smooth normal's plane, which are blocked and so absent,
/// and those that leave between that plane and the triangle's own, which
/// are void. Returns how many were void.
fn texel_rays(
    mesh: &Mesh,
    page: &Page,
    x: u32,
    y: u32,
    d: V3,
    basis: (V3, V3),
    params: &SunParams,
    out: &mut Vec<Ray>,
) -> u32 {
    let mut void = 0;
    let texel = page.at(x, y);
    let key = page
        .index
        .wrapping_mul(0x9e37_79b9)
        .wrapping_add(y * page.size[0] + x);
    let (turn_r, turn_a) = (
        hash01(key ^ 0x2545_f491),
        hash01(key.wrapping_mul(0x9e37_79b9) ^ 0x7f4a_7c15),
    );
    let shift = (hash01(key ^ 0x1b87_3593) * FOOTPRINT as f32) as usize;
    let tan = params.radius_degrees.to_radians().tan();
    let n = params.rays;
    for i in 0..n {
        let u = fract((i as f32 + 0.5) / n as f32 + turn_r);
        let v = fract(radical(i) + turn_a);
        let (r, a) = (tan * u.sqrt(), std::f32::consts::TAU * v);
        let dir = add(
            d,
            add(scale(basis.0, r * a.cos()), scale(basis.1, r * a.sin())),
        );
        let Some(dir) = unit(dir) else { continue };
        if dot(dir, texel.normal) <= 0.0 {
            continue;
        }
        let k = (i as usize * 7 + shift) % FOOTPRINT;
        if dot(dir, texel.flat) <= 0.0 && !lifted(page, x, y, k) {
            // Facing the sun by the smooth normal but not by the
            // triangle's plane, from a point on the triangle: the ray
            // would only meet its own surface. From a point on the smooth
            // surface above it (`receivers::smooth_point`) it is traced.
            void += 1;
            continue;
        }
        // Above the facet the ray leaves the facet itself; below it, the
        // smooth surface over it (`receivers::facet_point`).
        let p = if dot(dir, texel.flat) > 0.0 {
            receivers::facet_point(mesh, page, x, y, k)
        } else {
            receivers::footprint_at(mesh, page, x, y, k)
        };
        out.push(Ray::new(crate::offset(p, texel.flat, params.lift), dir, flat::FAR));
    }
    void
}

/// Whether texel `(x, y)`'s footprint point `k` sits on the smooth
/// surface above its triangle (`receivers::Footprints::lifted`).
fn lifted(page: &Page, x: u32, y: u32, k: usize) -> bool {
    page.footprints
        .as_ref()
        .is_some_and(|f| f.lifted((y * page.size[0] + x) as usize, k))
}

/// What one texel's rays found.
#[derive(Clone, Copy, Default)]
struct Count {
    open: u32,
    void: u32,
}

/// The farthest a back face can be and still make a ray void, in world
/// units, whatever a texel's size: a triangle with almost no UV area has
/// texels metres across.
pub const MAX_VOID_DISTANCE: f32 = 0.5;

/// Gives each covered texel whose `V` is NaN (over half its rays void) the mean of
/// its neighbours of the same chart that have one, spreading inwards until
/// none is left; a chart with no `V` at all is 0.
pub fn fill_void(page: &Page, v: &mut [f32]) {
    let [w, h] = page.size.map(|s| s as usize);
    loop {
        let mut write = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if !v[i].is_nan() {
                    continue;
                }
                let (mut sum, mut n) = (0.0f32, 0u32);
                for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        let j = yy * w + xx;
                        let t = &page.texels[j];
                        if t.covered() && t.chart == page.texels[i].chart && !v[j].is_nan() {
                            sum += v[j];
                            n += 1;
                        }
                    }
                }
                if n > 0 {
                    write.push((i, sum / n as f32));
                }
            }
        }
        if write.is_empty() {
            break;
        }
        for (i, x) in write {
            v[i] = x;
        }
    }
    for x in v.iter_mut().filter(|x| x.is_nan()) {
        *x = 0.0;
    }
}

/// The sun's visibility at every texel of `page`, row-major; an
/// uncovered texel is 0. Panics if `params.direction` is zero or
/// `params.rays` is 0.
pub fn visibility(tracer: &Tracer, mesh: &Mesh, page: &Page, params: &SunParams) -> Vec<f32> {
    visibility_pages(tracer, mesh, &[page], params)
        .pop()
        .expect("one page in, one out")
}

/// Where the sun's visibility went, for the bake's `sun phases` line
/// (`bsp::Phases`, summed over a bake's calls, one a sun).
#[derive(Clone, Copy, Debug, Default)]
pub struct Times {
    /// The texels' rays made on the cores, with each texel's counts and
    /// the batch gathered into one `Vec`.
    pub make: Duration,
    /// The batches grouped, uploaded and submitted.
    pub submit: Duration,
    /// Waiting for the device to trace a batch.
    pub device: Duration,
    /// The hits read back, a card's back face flipped, and counted a texel.
    pub count: Duration,
    /// `V` made and the void texels filled ([`fill_void`]).
    pub fill: Duration,
    /// Rays traced, and the batches they went in.
    pub rays: u64,
    pub submits: u64,
}

impl std::ops::AddAssign for Times {
    fn add_assign(&mut self, o: Times) {
        self.make += o.make;
        self.submit += o.submit;
        self.device += o.device;
        self.count += o.count;
        self.fill += o.fill;
        self.rays += o.rays;
        self.submits += o.submits;
    }
}

/// One covered texel of the pages a call traces: its page (an index into
/// `pages`, not the page's own number), its index there, and the distance
/// under which a back face makes its ray void.
#[derive(Clone, Copy)]
struct Spot {
    page: u32,
    at: u32,
    near: f32,
}

/// What making one batch made: its rays in texel order, each texel's rays
/// among them, and each texel's void count.
struct Made {
    rays: Vec<Ray>,
    traced: Vec<u32>,
    void: Vec<u32>,
}

/// Rays a batch holds at most. A batch is a run of whole texels and
/// [`batch_texels`] takes the most whose rays can fill it, so a batch
/// never goes over.
pub(crate) const BATCH_RAYS: usize = BATCH;

/// Texels a batch takes at most, whatever share of a texel's `rays` it
/// keeps: the most whose rays can fill [`BATCH_RAYS`] between them.
pub(crate) fn batch_texels(rays: u32) -> usize {
    (BATCH_RAYS / rays as usize).max(1)
}

/// Texels a making task makes the rays of: enough that a task's pages are
/// walked once, few enough that the cores balance over a batch.
pub(crate) const MAKE_RUN: usize = 4096;

/// `list[range]`'s rays made ([`texel_rays`]) on the cores, in texel order,
/// each task a run of texels and its runs gathered in order.
fn make_rays(
    mesh: &Mesh,
    pages: &[&Page],
    list: &[Spot],
    range: Range<usize>,
    d: V3,
    basis: (V3, V3),
    params: &SunParams,
) -> Made {
    let part = |range: Range<usize>| -> Made {
        let mut rays = Vec::new();
        let (mut traced, mut void) = (
            Vec::with_capacity(range.len()),
            Vec::with_capacity(range.len()),
        );
        for &Spot { page: k, at, .. } in &list[range] {
            let page = pages[k as usize];
            let w = page.size[0];
            let before = rays.len();
            void.push(texel_rays(mesh, page, at % w, at / w, d, basis, params, &mut rays));
            traced.push((rays.len() - before) as u32);
        }
        Made { rays, traced, void }
    };
    let runs = range.len().div_ceil(MAKE_RUN);
    let parts = par_map(runs, |i| {
        part(range.start + i * MAKE_RUN..(range.start + (i + 1) * MAKE_RUN).min(range.end))
    });
    let mut out = Made {
        rays: Vec::with_capacity(range.len() * params.rays as usize),
        traced: Vec::with_capacity(range.len()),
        void: Vec::with_capacity(range.len()),
    };
    for p in parts {
        out.rays.extend(p.rays);
        out.traced.extend(p.traced);
        out.void.extend(p.void);
    }
    out
}

/// A batch in flight: its texels of `list` at `start`, each of their ray
/// and void counts, its ray count, and its submission. Its rays themselves
/// are on the device; the next batch is being made while it traces.
struct Flight {
    start: usize,
    rays: usize,
    traced: Vec<u32>,
    void: Vec<u32>,
    pending: crate::gpu::Pending,
}

/// One batch's hits counted into its texels' `counts`: the batch's texels
/// are `list`, their ray and void counts `traced` and `void`, their hits
/// `records`, a texel's rays at its running offset.
fn count_hits(
    list: &[Spot],
    traced: &[u32],
    void: &[u32],
    records: &[Record],
    counts: &mut [Vec<Count>],
) {
    let mut at = 0usize;
    for ((spot, &n), &v) in list.iter().zip(traced).zip(void) {
        let c = &mut counts[spot.page as usize][spot.at as usize];
        c.void += v;
        for rec in &records[at..at + n as usize] {
            match rec.hit() {
                None => c.open += 1,
                Some(h) if !h.front && h.t < spot.near => c.void += 1,
                Some(_) => {}
            }
        }
        at += n as usize;
    }
}

/// [`visibility`] of several pages, their rays traced together in batches
/// of up to [`BATCH_RAYS`]: each texel's rays and answer are the ones it
/// has alone. The rays of a batch are made on the cores while the batch
/// before traces, one batch in flight ([`Tracer::submit_grouped`], under
/// [`Tracer::turn`]), and a batch's texels, in texel order, say whose hits
/// are whose; no ray carries an owner.
///
/// A ray whose first hit is a back face nearer than one texel
/// ([`receivers::texel_world_size`], at most [`MAX_VOID_DISTANCE`])
/// started inside a solid: it is void, left out of `V`. A card's back face
/// is no solid's: it shades (`gpu::Tracer::trace_two_sided`). A texel over
/// [`crate::finish::BURIED`] of whose rays are void is invalid and takes
/// its chart neighbours' `V` ([`fill_void`]).
pub fn visibility_pages(tracer: &Tracer, mesh: &Mesh, pages: &[&Page], params: &SunParams) -> Vec<Vec<f32>> {
    visibility_pages_timed(tracer, mesh, pages, params, &mut Times::default())
}

/// [`visibility_pages`] with where its time went ([`Times`]).
pub fn visibility_pages_timed(
    tracer: &Tracer,
    mesh: &Mesh,
    pages: &[&Page],
    params: &SunParams,
    times: &mut Times,
) -> Vec<Vec<f32>> {
    assert!(params.rays > 0, "a texel traces at least one ray");
    let d = unit(params.direction).expect("a sun direction");
    let basis = frame(d);
    let mut counts: Vec<Vec<Count>> = pages.iter().map(|p| vec![Count::default(); p.texels.len()]).collect();
    // The pages' covered texels in page and texel order, each with the
    // distance under which a back face makes its ray void.
    let list: Vec<Spot> = pages
        .iter()
        .enumerate()
        .flat_map(|(k, page)| {
            page.texels.iter().enumerate().filter(|(_, t)| t.covered()).map(move |(at, t)| Spot {
                page: k as u32,
                at: at as u32,
                near: receivers::texel_world_size(&mesh.tris[t.tri as usize], page.size)
                    .unwrap_or(0.0)
                    .min(MAX_VOID_DISTANCE),
            })
        })
        .collect();
    // The tracer's turn from the first submit to the last collect: the
    // batches share its scratch, and a trace beside these (a group's shade,
    // through the coalescer) must not meet a batch in flight.
    let _turn = tracer.turn();
    let mut flight: Option<Flight> = None;
    let stride = batch_texels(params.rays);
    for (b, batch) in list.chunks(stride).enumerate() {
        crate::pace::progress(b, list.len().div_ceil(stride));
        let at = Instant::now();
        let made = make_rays(
            mesh,
            pages,
            &list,
            b * stride..b * stride + batch.len(),
            d,
            basis,
            params,
        );
        times.make += at.elapsed();
        times.rays += made.rays.len() as u64;
        // The next batch grouped while this one is made; the batch before
        // collected, its submit gone in, and its hits counted, while this
        // one traces.
        let at = Instant::now();
        let grouped = tracer.group(&made.rays);
        let grouped_at = at.elapsed();
        let pending = if let Some(prev) = flight.take() {
            let mut records = Vec::with_capacity(prev.rays);
            let collected = tracer.collect(prev.pending, &mut records);
            times.device += collected.wait;
            let pending = tracer.submit_grouped(&made.rays, grouped);
            times.submit += grouped_at + pending.upload() + pending.dispatch();
            let at = Instant::now();
            tracer.two_sided(&mut records);
            count_hits(
                &list[prev.start..prev.start + prev.traced.len()],
                &prev.traced,
                &prev.void,
                &records,
                &mut counts,
            );
            times.count += collected.readback + at.elapsed();
            pending
        } else {
            let pending = tracer.submit_grouped(&made.rays, grouped);
            times.submit += grouped_at + pending.upload() + pending.dispatch();
            pending
        };
        times.submits += 1;
        let Made { rays, traced, void } = made;
        flight = Some(Flight {
            start: b * stride,
            rays: rays.len(),
            traced,
            void,
            pending,
        });
    }
    if let Some(prev) = flight.take() {
        let mut records = Vec::with_capacity(prev.rays);
        let collected = tracer.collect(prev.pending, &mut records);
        times.device += collected.wait;
        let at = Instant::now();
        tracer.two_sided(&mut records);
        count_hits(
            &list[prev.start..prev.start + prev.traced.len()],
            &prev.traced,
            &prev.void,
            &records,
            &mut counts,
        );
        times.count += collected.readback + at.elapsed();
    }
    let at = Instant::now();
    let out = pages
        .iter()
        .zip(counts)
        .map(|(page, counts)| {
            let mut v: Vec<f32> = counts
                .iter()
                .zip(&page.texels)
                .map(|(c, t)| {
                    if !t.covered() {
                        0.0
                    } else if c.void as f32 > crate::finish::BURIED * params.rays as f32 {
                        // Invalid, as a path texel is (`finish::BURIED`).
                        f32::NAN
                    } else {
                        c.open as f32 / (params.rays - c.void) as f32
                    }
                })
                .collect();
            fill_void(page, &mut v);
            v
        })
        .collect();
    times.fill += at.elapsed();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tri;
    use crate::bvh::Bvh;
    use crate::flat::Scene;
    use crate::mask::{Coverage, Masks};
    use crate::receivers::{MeshTri, Rasteriser, Vertex};

    const SIZE: [u32; 2] = [192, 128];
    /// The floor is 12 by 8 metres: a texel is 1/16 m.
    const TEXEL: f32 = 12.0 / 192.0;
    const WALL: f32 = 3.0;

    fn tri(p: [V3; 3]) -> Tri {
        Tri {
            p,
            uv: [[0.0; 2]; 3],
            material: 0,
            cluster: 0,
        }
    }

    /// A floor over x in -4..8, y in -4..4 at z = 0, and a wall in the
    /// plane x = 0, 3 m tall and 40 m long. Returns the tracer's triangles
    /// and the floor's receivers.
    fn world() -> (Vec<Tri>, Mesh) {
        let f = |x: f32, y: f32| [x, y, 0.0];
        let (a, b, c, d) = (f(-4.0, -4.0), f(8.0, -4.0), f(8.0, 4.0), f(-4.0, 4.0));
        let w = |y: f32, z: f32| [0.0, y, z];
        let (e, g, h, i) = (w(-20.0, 0.0), w(20.0, 0.0), w(20.0, WALL), w(-20.0, WALL));
        let tris = vec![
            tri([a, b, c]),
            tri([a, c, d]),
            tri([e, g, h]),
            tri([e, h, i]),
        ];
        let uv = |p: V3| [(p[0] + 4.0) / 12.0, (p[1] + 4.0) / 8.0];
        let v = |p: V3| Vertex {
            position: p,
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv: uv(p),
        };
        let mesh = Mesh {
            tris: vec![
                MeshTri {
                    v: [v(a), v(b), v(c)],
                    page: 0,
                    chart: 0,
                },
                MeshTri {
                    v: [v(a), v(c), v(d)],
                    page: 0,
                    chart: 0,
                },
            ],
        };
        (tris, mesh)
    }

    fn run(rays: u32, radius_degrees: f32) -> Option<(Vec<f32>, Page)> {
        let ctx = gfx::GfxContext::headless().ok()?;
        let (tris, mesh) = world();
        let bvh = Bvh::new(&tris);
        let masks = Masks::new(&[Coverage::Solid]);
        let scene = Scene::new(&tris, &bvh, &masks);
        let tracer = Tracer::new(&ctx.device, &ctx.queue, &scene);
        let page = Rasteriser::new(&ctx.device, &ctx.queue)
            .rasterise(&mesh, SIZE)
            .remove(0);
        // 45 degrees up, towards -x: the wall's shadow falls on +x.
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let mut params = SunParams::new([-s, 0.0, s], rays);
        params.radius_degrees = radius_degrees;
        let v = visibility(&tracer, &mesh, &page, &params);
        Some((v, page))
    }

    /// The floor of [`world`] (no wall) under a card at z = 1 over x in
    /// 0..4 and y in -2..2, of material 1 with coverage `card`. The card's
    /// UV is half its position, so each texel of a 2 by 2 mask is a metre
    /// square of it.
    fn card_world(card: Coverage) -> (Vec<Tri>, Masks, Mesh) {
        let (mut tris, mesh) = world();
        tris.truncate(2);
        let c = |x: f32, y: f32| [x, y, 1.0];
        let (a, b, e, d) = (c(0.0, -2.0), c(4.0, -2.0), c(4.0, 2.0), c(0.0, 2.0));
        for p in [[a, b, e], [a, e, d]] {
            tris.push(Tri {
                p,
                uv: p.map(|q| [q[0] / 2.0, q[1] / 2.0]),
                material: 1,
                cluster: 0,
            });
        }
        (tris, Masks::new(&[Coverage::Solid, card]), mesh)
    }

    /// Covered where the metre squares' parities match.
    fn checker() -> Coverage {
        Coverage::Mask {
            width: 2,
            height: 2,
            covered: vec![true, false, false, true],
        }
    }

    /// Each metre square under the card: its centre and whether
    /// [`checker`] covers it.
    fn squares() -> Vec<(f32, f32, bool)> {
        (0..4i32)
            .flat_map(|i| (-2..2i32).map(move |j| (i as f32 + 0.5, j as f32 + 0.5, (i - j).rem_euclid(2) == 0)))
            .collect()
    }

    /// The floor texel under world `(x, y)`.
    fn texel_at(x: f32, y: f32) -> usize {
        let (tx, ty) = (((x + 4.0) / TEXEL) as u32, ((y + 4.0) / TEXEL) as u32);
        (ty * SIZE[0] + tx) as usize
    }

    /// `V` on the floor with the sun straight overhead, a point.
    fn card_visibility(ctx: &gfx::GfxContext, tris: &[Tri], masks: &Masks, mesh: &Mesh) -> Vec<f32> {
        let bvh = Bvh::new(tris);
        let scene = Scene::new(tris, &bvh, masks);
        let tracer = Tracer::new(&ctx.device, &ctx.queue, &scene);
        let page = Rasteriser::new(&ctx.device, &ctx.queue).rasterise(mesh, SIZE).remove(0);
        let mut params = SunParams::new([0.0, 0.0, 1.0], STANDARD);
        params.radius_degrees = 0.0;
        visibility(&tracer, mesh, &page, &params)
    }

    /// A card's alpha test is any-hit on every ray: the sun goes through
    /// its clear texels and stops at its covered ones, on the CPU's walk
    /// and on the GPU's.
    #[test]
    fn a_checkerboard_card_casts_a_checkerboard_of_sun() {
        let (tris, masks, mesh) = card_world(checker());
        let world = crate::World::new(tris.clone(), vec![crate::Material::default(); 2], &masks);
        for (x, y, covered) in squares() {
            let blocked = world.blocked([x, y, 0.01], [0.0, 0.0, 1.0], f32::INFINITY);
            assert_eq!(blocked, covered, "CPU at ({x}, {y})");
        }
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("skipped the GPU: no device");
            return;
        };
        let v = card_visibility(&ctx, &tris, &masks, &mesh);
        for (x, y, covered) in squares() {
            let want = if covered { 0.0 } else { 1.0 };
            assert_eq!(v[texel_at(x, y)], want, "GPU at ({x}, {y})");
        }
        assert_eq!(v[texel_at(-2.0, 0.0)], 1.0, "open floor beside the card");
    }

    /// A card lying just over the floor, nearer than a texel, its back to
    /// the floor: a ray up from under a covered square meets the card's
    /// back face first. A card is a sheet with no inside, so that hit
    /// shades (`Tracer::trace_two_sided`). Read as a solid's back face it
    /// was void, and the square took its lit neighbours' sun: the lit rim
    /// along cutouts that touch the ground.
    #[test]
    fn a_card_back_face_beside_a_texel_shades_it() {
        let (mut tris, masks, mesh) = card_world(checker());
        for t in &mut tris[2..] {
            for q in &mut t.p {
                q[2] = 0.03;
            }
        }
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("skipped: no GPU device");
            return;
        };
        let v = card_visibility(&ctx, &tris, &masks, &mesh);
        for (x, y, covered) in squares() {
            let want = if covered { 0.0 } else { 1.0 };
            assert_eq!(v[texel_at(x, y)], want, "under the card at ({x}, {y})");
        }
    }

    /// A card whose mask is clear everywhere, and one of an empty
    /// material, cast no shadow.
    #[test]
    fn a_clear_card_casts_no_shadow() {
        let clear = Coverage::Mask {
            width: 2,
            height: 2,
            covered: vec![false; 4],
        };
        let ctx = gfx::GfxContext::headless().ok();
        for card in [clear, Coverage::Empty] {
            let (tris, masks, mesh) = card_world(card);
            let world = crate::World::new(tris.clone(), vec![crate::Material::default(); 2], &masks);
            for (x, y, _) in squares() {
                assert!(!world.blocked([x, y, 0.01], [0.0, 0.0, 1.0], f32::INFINITY), "CPU at ({x}, {y})");
            }
            if let Some(ctx) = &ctx {
                let v = card_visibility(ctx, &tris, &masks, &mesh);
                for (x, y, _) in squares() {
                    assert_eq!(v[texel_at(x, y)], 1.0, "GPU at ({x}, {y})");
                }
            }
        }
    }

    /// The mean of `V` down column `x`, over the rows away from the
    /// floor's edges.
    fn column(v: &[f32], x: u32) -> f32 {
        let rows = 16..SIZE[1] - 16;
        let sum: f32 = rows.clone().map(|y| v[(y * SIZE[0] + x) as usize]).sum();
        sum / rows.len() as f32
    }

    fn world_x(x: u32) -> f32 {
        -4.0 + (x as f32 + 0.5) * TEXEL
    }

    #[test]
    fn a_wall_casts_a_penumbra_the_width_of_the_disc_at_its_distance() {
        let radius = 2.0f32;
        let Some((v, page)) = run(FINAL, radius) else {
            eprintln!("skipped: no GPU device");
            return;
        };
        assert_eq!(page.covered(), (SIZE[0] * SIZE[1]) as usize);
        let cols: Vec<f32> = (0..SIZE[0]).map(|x| column(&v, x)).collect();
        // Open ground, on both sides of the shadow, is fully lit; deep in
        // the shadow nothing is.
        for x in 0..SIZE[0] {
            let wx = world_x(x);
            if wx < -0.3 || wx > 3.6 {
                assert_eq!(cols[x as usize], 1.0, "open at x = {wx}");
            }
            if (0.4..2.4).contains(&wx) {
                assert_eq!(cols[x as usize], 0.0, "shadow at x = {wx}");
            }
        }
        // The edge falls where the wall's top meets the sun's centre.
        let zenith = 45.0f32.to_radians();
        let near = |a: f32, b: f32| (a - b).abs() < 0.1;
        let half = (0..SIZE[0])
            .find(|&x| world_x(x) > 2.4 && cols[x as usize] >= 0.5)
            .map(world_x)
            .unwrap();
        assert!(near(half, WALL * zenith.tan()), "half-lit at {half}");
        // Treat the rise 0 to 1 as a density of the shadow edge: a disc
        // seen edge-on has a semicircle's, whose standard deviation is a
        // quarter of the full width. The texel's footprint and the binning
        // each add a twelfth of a texel squared.
        let (mut mass, mut mean, mut sq) = (0.0f32, 0.0f32, 0.0f32);
        let ramp: Vec<u32> = (1..SIZE[0])
            .filter(|&x| (2.4..4.0).contains(&world_x(x)))
            .collect();
        for &x in &ramp {
            let p = cols[x as usize] - cols[x as usize - 1];
            let at = 0.5 * (world_x(x) + world_x(x - 1));
            mass += p;
            mean += p * at;
            sq += p * at * at;
        }
        assert!((mass - 1.0).abs() < 0.02, "the ramp carries {mass}");
        let mean = mean / mass;
        let var = sq / mass - mean * mean - TEXEL * TEXEL / 6.0;
        let width = 4.0 * var.max(0.0).sqrt();
        let rho = radius.to_radians();
        let expect = WALL * ((zenith + rho).tan() - (zenith - rho).tan());
        eprintln!("penumbra {width:.4} m, disc radius times distance says {expect:.4} m");
        assert!(
            (width - expect).abs() <= 0.15 * expect,
            "penumbra {width} against {expect}"
        );
    }

    /// The leak proofs' floor (`rooms::walls`) under `extra` geometry, its
    /// page resolved or not, and `V` with the sun towards `sun`.
    fn walls_run(extra: Vec<Tri>, sun: V3, resolved: bool) -> Option<(Vec<f32>, Page)> {
        use crate::rooms::walls;
        let ctx = gfx::GfxContext::headless().ok()?;
        let (mut tris, mesh) = walls::floor();
        tris.extend(extra);
        let scene = walls::scene(&tris);
        let tracer = Tracer::new(&ctx.device, &ctx.queue, &scene);
        let mut page = receivers::reference(&mesh, 0, walls::SIZE);
        if resolved {
            receivers::resolve(&mesh, &mut page, &|r: &[Ray]| tracer.trace(r));
        }
        let v = visibility(&tracer, &mesh, &page, &SunParams::new(sun, FINAL));
        Some((v, page))
    }

    /// "Proofs", No leaks: a floor chart that runs under a thick wall,
    /// lit from the front low enough that the wall shades all the floor
    /// behind it. No texel behind the wall is lit over 2 of 255, and none
    /// in front is darkened, those whose footprints reach under the wall
    /// included.
    #[test]
    fn the_no_leak_room() {
        use crate::rooms::walls;
        // The wall's faces fall inside texels 15 and 20 (a quarter unit
        // each), so both have footprint points under it.
        let (back, front) = (3.9, 5.1);
        let wall = walls::open_box([back, -10.0, 0.0], [front, 10.0, 4.0]);
        let sun = [1.0, 0.0, 0.5];
        let Some((v, page)) = walls_run(wall.clone(), sun, true) else {
            eprintln!("skipped: no GPU device");
            return;
        };
        let bar = 2.0 / 255.0;
        let (mut behind, mut ahead) = (0, 0);
        for (i, t) in page.texels.iter().enumerate() {
            let x = t.position[0];
            if x < back {
                assert!(v[i] <= bar, "texel {i} at x = {x} behind the wall is lit: {}", v[i]);
                behind += 1;
            } else if x > front {
                assert!(v[i] >= 1.0 - bar, "texel {i} at x = {x} in front is darkened: {}", v[i]);
                ahead += 1;
            }
        }
        assert_eq!((behind, ahead), (16 * 16, 20 * 16));
    }

    /// "No leaks, no seams", row 3: a ray that starts inside a solid is
    /// void. A thin slab lies on the floor, under the sun: the floor's
    /// texels under it start every ray inside it, meet its top's back
    /// face within a texel, and take their chart neighbours' `V` (lit)
    /// rather than reading as shadow. Under a box taller than a texel the
    /// rays are blocked, not void.
    #[test]
    fn a_ray_that_starts_inside_a_solid_is_void() {
        use crate::rooms::walls;
        let mut extra = walls::open_box([4.0, -1.0, 0.0], [6.0, 1.0, 0.1]);
        extra.extend(walls::open_box([7.0, -1.0, 0.0], [8.0, 1.0, 2.0]));
        let sun = [0.0, 0.0, 1.0];
        let Some((v, page)) = walls_run(extra, sun, false) else {
            eprintln!("skipped: no GPU device");
            return;
        };
        let bar = 2.0 / 255.0;
        let (mut under_slab, mut under_box) = (0, 0);
        for (i, t) in page.texels.iter().enumerate() {
            let [x, y, _] = t.position;
            if y.abs() > 0.9 {
                continue;
            }
            if (4.0..6.0).contains(&x) {
                assert!(v[i] >= 1.0 - bar, "under the slab at ({x}, {y}): {}", v[i]);
                under_slab += 1;
            }
            if (7.15..7.85).contains(&x) {
                assert!(v[i] <= bar, "under the box at ({x}, {y}): {}", v[i]);
                under_box += 1;
            }
        }
        assert!(under_slab >= 8 * 7 && under_box >= 2 * 7, "{under_slab} {under_box}");
    }

    /// The terminator fix: a rock's ridge whose vertex normals are shared
    /// along it, lit low from the right (20 degrees up), so the left
    /// facet's plane faces away while its smooth normal near the ridge
    /// faces the sun. The texels either side of the ridge read the same
    /// light; down the left facet `V` falls once, where the smooth surface
    /// turns from the sun, with no lit or dark islands; at its foot,
    /// whose normal faces away, it is 0.
    #[test]
    fn a_crease_with_one_smooth_normal_reads_the_same_light_across_it() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("skipped: no GPU device");
            return;
        };
        let mesh = receivers::fixtures::ridge();
        let tris: Vec<Tri> = mesh.tris.iter().map(|t| tri(t.v.map(|v| v.position))).collect();
        let bvh = Bvh::new(&tris);
        let masks = Masks::new(&[Coverage::Solid]);
        let scene = Scene::new(&tris, &bvh, &masks);
        let tracer = Tracer::new(&ctx.device, &ctx.queue, &scene);
        let mut page = receivers::reference(&mesh, 0, [32, 32]);
        receivers::resolve(&mesh, &mut page, &|r: &[Ray]| tracer.trace(r));
        let e = 20f32.to_radians();
        let v = visibility(&tracer, &mesh, &page, &SunParams::new([e.cos(), 0.0, e.sin()], FINAL));
        let y = 16;
        let row: Vec<(f32, f32)> = (0..32)
            .filter(|&x| page.at(x, y).covered())
            .map(|x| (page.at(x, y).position[0], v[(y * 32 + x) as usize]))
            .collect();
        let left_top = row.iter().filter(|r| r.0 < 0.0).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1;
        let right_top = row.iter().filter(|r| r.0 > 0.0).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1;
        assert!(left_top >= 0.75, "the left of the ridge is dark: {row:?}");
        assert!((left_top - right_top).abs() <= 0.25, "a step at the ridge: {row:?}");
        for &(x, vis) in &row {
            if x > 0.3 {
                assert!(vis >= 0.95, "the lit facet at x = {x}: {vis}");
            }
            if x < -3.5 {
                assert_eq!(vis, 0.0, "the foot faces away at x = {x}");
            }
        }
        // From the ridge down the left facet: lit, then dark, once.
        let mut left: Vec<(f32, f32)> = row.iter().copied().filter(|r| r.0 < 0.0).collect();
        left.sort_by(|a, b| b.0.total_cmp(&a.0));
        let falls = left.windows(2).filter(|w| (w[0].1 >= 0.5) != (w[1].1 >= 0.5)).count();
        assert_eq!(falls, 1, "lit and dark islands down the facet: {left:?}");
    }

    /// A low stone's shade on a large facet with bent vertex normals (lab
    /// audit 05, a rock's shade on a berm; 04, a lit band in a crest's
    /// shade): the ridge's left facet rises 0.5 off its plane on the
    /// smooth surface, and a wall 0.1 high stands across it at x = -2. The
    /// sun grazes the facet from the ridge, 10 degrees above its plane, so
    /// the wall shades the facet from x = -2.38 to -2. A ray
    /// that faces the sun by the facet leaves the facet, not the smooth
    /// surface over it, and the shade is there.
    #[test]
    fn a_low_stones_shade_on_a_bent_facet_is_kept() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("skipped: no GPU device");
            return;
        };
        let mesh = receivers::fixtures::ridge();
        let mut tris: Vec<Tri> = mesh.tris.iter().map(|t| tri(t.v.map(|v| v.position))).collect();
        // The facet is at z = (x + 4) tan 30 = 1.155 at x = -2; the wall
        // faces -x, from just under it to 0.1 above.
        let (lo, hi) = (1.10, 1.255);
        let (a, b, c, d) = ([-2.0, 0.0, lo], [-2.0, 8.0, lo], [-2.0, 8.0, hi], [-2.0, 0.0, hi]);
        tris.extend([tri([a, c, b]), tri([a, d, c])]);
        let bvh = Bvh::new(&tris);
        let masks = Masks::new(&[Coverage::Solid]);
        let scene = Scene::new(&tris, &bvh, &masks);
        let tracer = Tracer::new(&ctx.device, &ctx.queue, &scene);
        let mut page = receivers::reference(&mesh, 0, [32, 32]);
        receivers::resolve(&mesh, &mut page, &|r: &[Ray]| tracer.trace(r));
        let lifted = page.footprints.as_ref().is_some_and(|f| (0..page.texels.len()).any(|i| f.lifted(i, 5)));
        assert!(lifted, "the left facet's footprints rise to the smooth surface");
        let e = 40f32.to_radians();
        let v = visibility(&tracer, &mesh, &page, &SunParams::new([e.cos(), 0.0, e.sin()], FINAL));
        let (mut shade, mut open) = (0, 0);
        for (i, t) in page.texels.iter().enumerate() {
            let [x, y, _] = t.position;
            if !t.covered() || !(1.0..7.0).contains(&y) {
                continue;
            }
            if (-2.3..-2.08).contains(&x) {
                assert!(v[i] <= 0.25, "in the stone's shade at ({x}, {y}): {}", v[i]);
                shade += 1;
            }
            if (-3.6..-2.9).contains(&x) {
                assert!(v[i] >= 0.9, "past the shade at ({x}, {y}): {}", v[i]);
                open += 1;
            }
        }
        assert!(shade > 0 && open > 0, "{shade} {open}");
    }

    /// [`world`]'s floor a page each of `pages` copies, side by side in x,
    /// the wall shading the first: enough covered texels that a group of
    /// them fills more than one batch.
    fn paged_world(pages: usize) -> (Vec<Tri>, Mesh) {
        let (tris, mesh) = world();
        let mut all_tris = tris.clone();
        let mut all_mesh = mesh.clone();
        for p in 1..pages {
            let dx = [12.0 * p as f32, 0.0, 0.0];
            for t in &mesh.tris {
                let mut t = t.clone();
                t.page = p as u32;
                for v in &mut t.v {
                    v.position = [v.position[0] + dx[0], v.position[1], v.position[2]];
                }
                all_mesh.tris.push(t);
            }
            for t in &tris[..2] {
                let mut t = t.clone();
                for q in &mut t.p {
                    q[0] += dx[0];
                }
                all_tris.push(t);
            }
        }
        (all_tris, all_mesh)
    }

    /// A batch is a run of whole texels sized so it cannot pass
    /// [`BATCH_RAYS`] whatever each texel keeps, at every tier.
    #[test]
    fn a_batch_of_texels_never_holds_more_rays_than_the_tracer_takes() {
        for rays in [DRAFT, STANDARD, FINAL] {
            assert!(batch_texels(rays) * rays as usize <= BATCH_RAYS, "{rays} rays");
        }
        assert_eq!(batch_texels(DRAFT), BATCH_RAYS);
    }

    /// Three pages' rays traced together, over batch boundaries that cut
    /// through a page's texels, give each page the visibility it has alone:
    /// a ray's hit does not depend on its batch, and a batch's texels, in
    /// texel order, say whose hits are whose. The first page is shaded and
    /// the others lit, so a miscounted owner cannot pass unnoticed.
    #[test]
    fn a_rays_batch_mates_do_not_change_its_visibility() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("skipped: no GPU device");
            return;
        };
        let (tris, mesh) = paged_world(3);
        let bvh = Bvh::new(&tris);
        let masks = Masks::new(&[Coverage::Solid]);
        let scene = Scene::new(&tris, &bvh, &masks);
        let tracer = Tracer::new(&ctx.device, &ctx.queue, &scene);
        let pages = Rasteriser::new(&ctx.device, &ctx.queue).rasterise(&mesh, SIZE);
        assert_eq!(pages.len(), 3, "a page a mesh page");
        assert!(
            pages.iter().map(|p| p.covered()).sum::<usize>() > batch_texels(STANDARD),
            "the pages' texels fill more than one batch"
        );
        let refs: Vec<&Page> = pages.iter().collect();
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let params = SunParams::new([-s, 0.0, s], STANDARD);
        let together = visibility_pages(&tracer, &mesh, &refs, &params);
        for (k, page) in pages.iter().enumerate() {
            let alone = visibility(&tracer, &mesh, page, &params);
            assert_eq!(together[k], alone, "page {k}");
        }
        assert!(together[0].iter().any(|&v| v == 0.0), "the wall shades page 0");
        assert!(together[1].iter().all(|&v| v == 1.0), "pages past the wall are lit");
    }

    #[test]
    fn the_same_inputs_give_the_same_visibility() {
        let Some((a, page)) = run(STANDARD, DISC_DEGREES) else {
            eprintln!("skipped: no GPU device");
            return;
        };
        let (b, _) = run(STANDARD, DISC_DEGREES).unwrap();
        assert_eq!(a, b);
        assert!(a.contains(&1.0) && a.contains(&0.0));
        // Every share is a count of the tier's rays.
        assert!(a.iter().all(|&v| (v * STANDARD as f32).fract() == 0.0));
        // A draft texel is lit or not.
        let (draft, _) = run(DRAFT, DISC_DEGREES).unwrap();
        assert!(draft.iter().all(|&v| v == 0.0 || v == 1.0));
        assert_eq!(draft.len(), page.texels.len());
    }
}
