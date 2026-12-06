//! The sun's visibility (gpu-lightmaps.md, "The bake", step 4): for each
//! covered texel, `V` in `0..=1`, the share of its rays that reach the
//! sky. Each ray starts at one of the texel's 16 footprint positions
//! (`receivers::footprint_at`), lifted off the surface, and goes to a
//! point on the sun's disc; the tracer says whether anything covered is
//! in the way. A ray that leaves below the surface's plane counts as
//! blocked, so a texel facing away from the sun has `V = 0`.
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
fn frame(d: V3) -> (V3, V3) {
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
/// leave below the surface, which are blocked and so absent.
fn texel_rays(
    mesh: &Mesh,
    page: &Page,
    x: u32,
    y: u32,
    d: V3,
    basis: (V3, V3),
    params: &SunParams,
    out: &mut Vec<Ray>,
) {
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
        let p = receivers::footprint_at(mesh, page, x, y, k);
        out.push(Ray::new(
            add(p, scale(texel.normal, params.lift)),
            dir,
            flat::FAR,
        ));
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
pub fn visibility_pages(tracer: &Tracer, mesh: &Mesh, pages: &[&Page], params: &SunParams) -> Vec<Vec<f32>> {
    assert!(params.rays > 0, "a texel traces at least one ray");
    let d = unit(params.direction).expect("a sun direction");
    let basis = frame(d);
    let mut open: Vec<Vec<u32>> = pages.iter().map(|p| vec![0u32; p.texels.len()]).collect();
    let mut rays: Vec<Ray> = Vec::new();
    let mut owner: Vec<(u32, u32)> = Vec::new();
    let flush = |rays: &mut Vec<Ray>, owner: &mut Vec<(u32, u32)>, open: &mut [Vec<u32>]| {
        for (rec, &(k, o)) in tracer.trace(rays).iter().zip(owner.iter()) {
            open[k as usize][o as usize] += rec.hit().is_none() as u32;
        }
        rays.clear();
        owner.clear();
    };
    for (k, page) in pages.iter().enumerate() {
        for y in 0..page.size[1] {
            for x in 0..page.size[0] {
                let at = (y * page.size[0] + x) as usize;
                if !page.texels[at].covered() {
                    continue;
                }
                if rays.len() + params.rays as usize > BATCH {
                    flush(&mut rays, &mut owner, &mut open);
                }
                let before = rays.len();
                texel_rays(mesh, page, x, y, d, basis, params, &mut rays);
                owner.resize(owner.len() + rays.len() - before, (k as u32, at as u32));
            }
        }
    }
    flush(&mut rays, &mut owner, &mut open);
    open.into_iter()
        .map(|o| o.iter().map(|&o| o as f32 / params.rays as f32).collect())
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
