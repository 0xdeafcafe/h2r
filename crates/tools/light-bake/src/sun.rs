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
use crate::flat::{self, Ray};
use crate::gpu::{BATCH, Tracer};
use crate::receivers::{self, FOOTPRINT, Mesh, Page};
use crate::transport::{hash01, radical};
use crate::{V3, add, cross, dot, scale, unit};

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

/// [`visibility`] of several pages, their rays traced together in batches
/// of up to [`BATCH`]: each texel's rays and answer are the ones it has
/// alone.
///
/// A ray whose first hit is a back face nearer than one texel
/// ([`receivers::texel_world_size`], at most [`MAX_VOID_DISTANCE`])
/// started inside a solid: it is void, left out of `V`. A card's back face
/// is no solid's: it shades (`gpu::Tracer::trace_two_sided`). A texel over
/// [`crate::finish::BURIED`] of whose rays are void is invalid and takes
/// its chart neighbours' `V` ([`fill_void`]).
pub fn visibility_pages(tracer: &Tracer, mesh: &Mesh, pages: &[&Page], params: &SunParams) -> Vec<Vec<f32>> {
    assert!(params.rays > 0, "a texel traces at least one ray");
    let d = unit(params.direction).expect("a sun direction");
    let basis = frame(d);
    let mut counts: Vec<Vec<Count>> = pages.iter().map(|p| vec![Count::default(); p.texels.len()]).collect();
    let mut rays: Vec<Ray> = Vec::new();
    // Each ray's page, texel, and the distance under which a back face
    // makes it void.
    let mut owner: Vec<(u32, u32, f32)> = Vec::new();
    let flush = |rays: &mut Vec<Ray>, owner: &mut Vec<(u32, u32, f32)>, counts: &mut [Vec<Count>]| {
        for (rec, &(k, o, near)) in tracer.trace_two_sided(rays).iter().zip(owner.iter()) {
            let c = &mut counts[k as usize][o as usize];
            match rec.hit() {
                None => c.open += 1,
                Some(h) if !h.front && h.t < near => c.void += 1,
                Some(_) => {}
            }
        }
        rays.clear();
        owner.clear();
    };
    for (k, page) in pages.iter().enumerate() {
        for y in 0..page.size[1] {
            for x in 0..page.size[0] {
                let at = (y * page.size[0] + x) as usize;
                let texel = &page.texels[at];
                if !texel.covered() {
                    continue;
                }
                if rays.len() + params.rays as usize > BATCH {
                    flush(&mut rays, &mut owner, &mut counts);
                }
                let near = receivers::texel_world_size(&mesh.tris[texel.tri as usize], page.size)
                    .unwrap_or(0.0)
                    .min(MAX_VOID_DISTANCE);
                let before = rays.len();
                counts[k][at].void += texel_rays(mesh, page, x, y, d, basis, params, &mut rays);
                owner.resize(owner.len() + rays.len() - before, (k as u32, at as u32, near));
            }
        }
    }
    flush(&mut rays, &mut owner, &mut counts);
    pages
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
        .collect()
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
