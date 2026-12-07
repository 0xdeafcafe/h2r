//! Step 5 of the bake (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "The bake"): one path a texel a pass, on the CPU.
//!
//! A cosine ray leaves a footprint point of the texel. At each of its
//! first two hits the path takes the surface's glow and a shadow ray to
//! every sun (a point of the disc) and to one chosen local light, then
//! bounces. The hit after that ends the path with the solved surfel
//! radiance ([`Tail`]), and a ray that leaves the level ends it with the
//! sky. The sun's direct light at the texel is never added: it stays in
//! the sun layer. Sun light that arrives by a bounce is. A placed light's
//! direct light at the texel is not a path's either: the bake adds it to
//! the page after the paths, exactly ([`crate::placed`]).
//!
//! The estimate is radiance along a cosine-distributed direction, so the
//! irradiance on the texel's normal (the smooth one, `receivers::Texel::normal`)
//! is pi times its mean ([`crate::accumulate`]). A first ray that would
//! leave behind the texel's own triangle is mirrored in front of it
//! ([`above`]), and its origin lifts along that triangle's normal. Pass `i` of a texel uses the `i`-th point of a
//! low-discrepancy sequence shifted by a hash of the texel, so a run is
//! deterministic.
use crate::accumulate::{Accumulator, BakedPage, SunInput};
use crate::receivers::{self, Mesh, Page, Texel};
use crate::solve::Solved;
use crate::transport::{Cell, Transport, hash01, light_share, par_map};
use crate::{Material, Sources, V3, World, add, cross, dot, luminance, mul, scale, unit};
use std::collections::HashMap;

/// How far a ray's origin is lifted along its surface's normal.
pub const LIFT: f32 = 2e-3;
/// The sun's angular radius in degrees.
pub const SUN_DISC_DEGREES: f32 = crate::sun::DISC_DEGREES;

/// A surface's look for the paths: a per-material constant for now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub albedo: V3,
    /// Radiance the surface emits.
    pub glow: V3,
}

impl Look {
    /// The transport's materials at unit glow strength.
    pub fn from_materials(materials: &[Material]) -> Vec<Look> {
        materials
            .iter()
            .map(|m| Look {
                albedo: m.albedo,
                glow: m.emission,
            })
            .collect()
    }
}

/// The strength of each source: the sun and the light at index `i` of
/// [`Sources`] scale their unit shares by `suns[i]` and `lights[i]`.
#[derive(Clone, Debug, Default)]
pub struct Lights {
    pub suns: Vec<V3>,
    pub lights: Vec<V3>,
}

/// What ends a path: the radiance leaving a surface point, from a solve.
pub trait Tail: Sync {
    /// Radiance out of the surface of `cluster` at `p` facing `n`.
    fn radiance(&self, cluster: u32, p: V3, n: V3) -> V3;
}

/// The tail that is dark.
pub struct Dark;
impl Tail for Dark {
    fn radiance(&self, _: u32, _: V3, _: V3) -> V3 {
        [0.0; 3]
    }
}

/// The surfel solve's radiance at a point: that of the nearest surfel of
/// its cell. A point with no surfel is dark, as the transport's lost rays
/// are.
pub struct SolvedTail<'a> {
    transport: &'a Transport,
    solved: &'a Solved,
    index: HashMap<Cell, u32>,
}

impl<'a> SolvedTail<'a> {
    pub fn new(transport: &'a Transport, solved: &'a Solved) -> Self {
        Self {
            index: transport.cell_index(),
            transport,
            solved,
        }
    }
}

impl Tail for SolvedTail<'_> {
    fn radiance(&self, cluster: u32, p: V3, n: V3) -> V3 {
        self.transport
            .surfel_at(&self.index, cluster, n, p)
            .and_then(|i| self.solved.surfel.get(i as usize).copied())
            .unwrap_or([0.0; 3])
    }
}

/// Everything a path reads.
pub struct Scene<'a, 'w> {
    pub world: &'a World<'w>,
    pub sources: &'a Sources,
    pub lights: &'a Lights,
    /// Indexed by `Tri::material`; a material past the end is black.
    pub looks: &'a [Look],
    pub tail: &'a dyn Tail,
    /// Radiance of the sky along a direction that leaves the level.
    pub sky: &'a (dyn Fn(V3, V3) -> V3 + Sync),
}

/// One path's result: its direction in the texel's tangent frame (`z` is
/// the cosine to the normal) and the radiance it brings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub dir: V3,
    pub radiance: V3,
    /// The path's first hit was a back face of a solid (a card's is not,
    /// `World::is_card`): the texel's origin is inside a solid (`finish`
    /// fills a texel most of whose rays are).
    pub buried: bool,
}

/// The texel's orthonormal frame `(tangent, bitangent, normal)`; the
/// tangent is made square to the normal, and a texel without one takes an
/// arbitrary frame about it.
pub fn frame_of(t: &Texel) -> (V3, V3, V3) {
    let n = unit(t.normal).unwrap_or([0.0, 0.0, 1.0]);
    let raw = [t.tangent[0], t.tangent[1], t.tangent[2]];
    let off = add(raw, scale(n, -dot(raw, n)));
    match unit(off) {
        Some(tan) => {
            let w = if t.tangent[3] < 0.0 { -1.0 } else { 1.0 };
            (tan, scale(cross(n, tan), w), n)
        }
        None => about(n),
    }
}

/// The plane a texel's rays leave: its triangle's own normal, or the
/// smooth one for a texel made without it.
pub fn plane_normal(t: &Texel) -> V3 {
    unit(t.flat)
        .or_else(|| unit(t.normal))
        .unwrap_or([0.0, 0.0, 1.0])
}

/// `d` mirrored to the front of the plane square to `flat` when it leaves
/// behind it: a direction about the smooth normal that would go into the
/// texel's own surface. `gpu_paths.wgsl`'s `generate` is the same.
pub fn above(d: V3, flat: V3) -> V3 {
    let c = dot(d, flat);
    if c < 0.0 { add(d, scale(flat, -2.0 * c)) } else { d }
}

/// An orthonormal frame about `n` (Duff et al. 2017).
pub(crate) fn about(n: V3) -> (V3, V3, V3) {
    let s = 1.0f32.copysign(n[2]);
    let a = -1.0 / (s + n[2]);
    let b = n[0] * n[1] * a;
    (
        [1.0 + s * n[0] * n[0] * a, s * b, -s * n[0]],
        [b, s + n[1] * n[1] * a, -n[1]],
        n,
    )
}

fn to_world(f: (V3, V3, V3), d: V3) -> V3 {
    add(add(scale(f.0, d[0]), scale(f.1, d[1])), scale(f.2, d[2]))
}

fn fract(x: f32) -> f32 {
    x - x.floor()
}

/// A cosine-distributed direction in a frame (`z` up) from two numbers
/// in `[0, 1)`.
fn cosine(u: f32, v: f32) -> V3 {
    let (r, a) = (u.sqrt(), std::f32::consts::TAU * v);
    [r * a.cos(), r * a.sin(), (1.0 - u).max(0.0).sqrt()]
}

/// The numbers a path draws after its first ray, from the texel's hash.
struct Stream {
    key: u32,
    n: u32,
}

impl Stream {
    fn next(&mut self) -> f32 {
        self.n += 1;
        hash01(
            self.key
                .wrapping_add(self.n.wrapping_mul(0x9e37_79b9))
                .wrapping_mul(0x85eb_ca6b),
        )
    }
}

/// The hash of texel `(x, y)` that turns its sample set and seeds its
/// stream; `gpu_paths.wgsl` takes it from here.
pub(crate) fn texel_key(page: &Page, x: u32, y: u32) -> u32 {
    page.index
        .wrapping_mul(0x9e37_79b9)
        .wrapping_add(y.wrapping_mul(page.size[0]).wrapping_add(x))
        .wrapping_mul(0x2545_f491)
}

/// Texel `(x, y)`'s pass `pass`: `None` for an uncovered texel.
pub fn sample(
    scene: &Scene,
    mesh: &Mesh,
    page: &Page,
    x: u32,
    y: u32,
    pass: u32,
) -> Option<Sample> {
    let texel = page.at(x, y);
    if !texel.covered() {
        return None;
    }
    let key = texel_key(page, x, y);
    let mut s = Stream { key, n: 0 };
    // The R2 sequence, shifted by the texel.
    let shift = [hash01(key ^ 0x1b87_3593), hash01(key ^ 0x7f4a_7c15)];
    let u = fract(0.5 + pass as f32 * 0.754_877_7 + shift[0]);
    let v = fract(0.5 + pass as f32 * 0.569_840_3 + shift[1]);
    let k = (s.next() * receivers::FOOTPRINT as f32) as usize % receivers::FOOTPRINT;
    let f = frame_of(texel);
    let dir = cosine(u, v);
    // Every first ray leaves above the facet (`above`): from the facet.
    let from = receivers::facet_point(mesh, page, x, y, k);
    let flat = plane_normal(texel);
    let o = crate::offset(from, flat, LIFT);
    let mut buried = false;
    let radiance = path(scene, o, above(to_world(f, dir), flat), &mut s, &mut buried);
    Some(Sample {
        dir,
        radiance,
        buried,
    })
}

fn gain(sum: &mut V3, through: V3, c: V3) {
    *sum = add(*sum, mul(through, c));
}

/// Radiance arriving at `o` along `-d`: two surfaces with their own
/// light, then the third ends the path.
fn path(scene: &Scene, mut o: V3, mut d: V3, s: &mut Stream, buried: &mut bool) -> V3 {
    let world = scene.world;
    let mut through = [1.0f32; 3];
    let mut sum = [0.0f32; 3];
    for depth in 0..3 {
        let Some(hit) = world.closest(o, d, f32::INFINITY) else {
            gain(&mut sum, through, (scene.sky)(o, d));
            return sum;
        };
        let tri = &world.tris[hit.tri as usize];
        // A back face is a leak, as in the transport: dark. A card's
        // (`World::is_card`) is not: it lights and bounces off the side
        // the ray met.
        if !hit.front && !world.is_card(tri.material) {
            *buried |= depth == 0;
            return sum;
        }
        let Some(own) = tri.normal() else {
            return sum;
        };
        // The side the ray met.
        let n = if dot(own, d) > 0.0 { scale(own, -1.0) } else { own };
        let p = add(o, scale(d, hit.t));
        if depth == 2 {
            // A card's one surfel faces its own normal, whichever side.
            let facing = if hit.front { n } else { own };
            gain(&mut sum, through, scene.tail.radiance(tri.cluster, p, facing));
            return sum;
        }
        let look = scene
            .looks
            .get(tri.material as usize)
            .copied()
            .unwrap_or_default();
        gain(&mut sum, through, look.glow);
        gain(&mut sum, through, direct(scene, p, n, look.albedo, s));
        through = mul(through, look.albedo);
        if through.iter().all(|&c| c <= 0.0) {
            return sum;
        }
        let dir = cosine(s.next(), s.next());
        o = add(p, scale(n, LIFT));
        d = to_world(about(n), dir);
    }
    sum
}

/// Radiance a surface of `albedo` at `p` reflects of the suns' and the
/// chosen light's direct light: one shadow ray each.
fn direct(scene: &Scene, p: V3, n: V3, albedo: V3, s: &mut Stream) -> V3 {
    let world = scene.world;
    let o = add(p, scale(n, LIFT));
    let mut e = [0.0f32; 3];
    for (i, sun) in scene.sources.suns.iter().enumerate() {
        let Some(strength) = scene.lights.suns.get(i).copied() else {
            continue;
        };
        let (u, v) = (s.next(), s.next());
        let Some(d) = disc_dir(sun.direction, u, v) else {
            continue;
        };
        let c = dot(n, d);
        if c > 0.0 && !world.blocked(o, d, f32::INFINITY) {
            e = add(e, scale(strength, c));
        }
    }
    let count = scene.sources.lights.len().min(scene.lights.lights.len());
    if count > 0 {
        let j = ((s.next() * count as f32) as usize).min(count - 1);
        let l = &scene.sources.lights[j];
        if let Some(share) = light_share(world, l, p, n) {
            e = add(e, scale(scene.lights.lights[j], share * count as f32));
        }
    }
    scale(mul(albedo, e), 1.0 / std::f32::consts::PI)
}

/// A direction in the sun's disc about `d`, from two numbers in `[0, 1)`.
fn disc_dir(d: V3, u: f32, v: f32) -> Option<V3> {
    let d = unit(d)?;
    let (e1, e2, _) = about(d);
    let (r, a) = (
        SUN_DISC_DEGREES.to_radians().tan() * u.sqrt(),
        std::f32::consts::TAU * v,
    );
    unit(add(d, add(scale(e1, r * a.cos()), scale(e2, r * a.sin()))))
}

/// How a page is baked.
#[derive(Clone, Copy, Debug)]
pub struct Plan {
    /// The most passes a texel takes.
    pub passes: u32,
    /// A texel stops when the standard error of its irradiance's
    /// luminance is under this; negative never stops it early.
    pub bar: f32,
    /// A texel is done only with at least this many samples.
    pub min: u32,
    /// `bar` is a share of the texel's own irradiance luminance, not an
    /// absolute error.
    pub relative: bool,
}

/// Texel `i` takes no more samples under `plan`.
pub(crate) fn done(acc: &Accumulator, i: usize, plan: Plan) -> bool {
    let bar = if plan.relative {
        plan.bar * luminance(acc.ambient(i))
    } else {
        plan.bar
    };
    acc.count(i) >= plan.min && acc.done(i, bar)
}

/// Runs the passes over `page` and accumulates them: a texel that is done
/// takes no more. Deterministic for the same inputs.
pub fn bake_page(
    scene: &Scene,
    mesh: &Mesh,
    page: &Page,
    plan: Plan,
    sun: Option<SunInput>,
) -> BakedPage {
    let mut acc = Accumulator::covered(page);
    let w = page.size[0] as usize;
    for pass in 0..plan.passes {
        let active: Vec<usize> = (0..page.texels.len())
            .filter(|&i| page.texels[i].covered() && !done(&acc, i, plan))
            .collect();
        if active.is_empty() {
            break;
        }
        let samples = par_map(active.len(), |j| {
            let i = active[j];
            sample(scene, mesh, page, (i % w) as u32, (i / w) as u32, pass)
        });
        for (&i, s) in active.iter().zip(samples) {
            if let Some(s) = s {
                acc.add(i, &s);
            }
        }
    }
    acc.finish(page, sun)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receivers::{MeshTri, Vertex};
    use crate::{Solid, SunLight, Tri, luminance};

    struct Const(V3);
    impl Tail for Const {
        fn radiance(&self, _: u32, _: V3, _: V3) -> V3 {
            self.0
        }
    }

    fn dark_sky(_: V3, _: V3) -> V3 {
        [0.0; 3]
    }

    fn bright_sky(_: V3, _: V3) -> V3 {
        [1.0; 3]
    }

    /// A card on z = 1 over x and y in 0..2, of material 1, facing up or
    /// down. Its UV is half its position, so each texel of [`checker`]'s
    /// 2 by 2 mask is a metre square: covered about (0.5, 0.5) and
    /// (1.5, 1.5), clear about (1.5, 0.5) and (0.5, 1.5).
    fn card(up: bool) -> Vec<Tri> {
        face(2, 1.0, [0.0, 0.0], [2.0, 2.0], up, 1)
            .map(|mut t| {
                t.uv = t.p.map(|p| [p[0] / 2.0, p[1] / 2.0]);
                t
            })
            .to_vec()
    }

    fn checker() -> crate::mask::Masks {
        use crate::mask::{Coverage, Masks};
        Masks::new(&[
            Coverage::Solid,
            Coverage::Mask {
                width: 2,
                height: 2,
                covered: vec![true, false, false, true],
            },
        ])
    }

    /// One path straight up from `(x, y, 0)` under a sky of 1: its
    /// radiance and whether it was buried.
    fn up_from(w: &World, looks: &[Look], x: f32, y: f32) -> (V3, bool) {
        let (sources, lights) = (Sources::default(), Lights::default());
        let scene = Scene {
            world: w,
            sources: &sources,
            lights: &lights,
            looks,
            tail: &Dark,
            sky: &bright_sky,
        };
        let mut buried = false;
        let mut s = Stream { key: 1, n: 0 };
        let radiance = path(&scene, [x, y, 0.0], Z, &mut s, &mut buried);
        (radiance, buried)
    }

    #[test]
    fn a_path_passes_a_cards_clear_texel() {
        // A black card facing down, met from below on its front.
        let masks = checker();
        let w = World::new(card(false), vec![Material::default(); 2], &masks);
        let looks = [look(0.0, 0.0), look(0.0, 0.0)];
        // Clear: the ray goes on to the sky. Covered: the black card.
        assert_eq!(up_from(&w, &looks, 1.5, 0.5), ([1.0; 3], false));
        assert_eq!(up_from(&w, &looks, 0.5, 1.5), ([1.0; 3], false));
        assert_eq!(up_from(&w, &looks, 0.5, 0.5), ([0.0; 3], false));
        assert_eq!(up_from(&w, &looks, 1.5, 1.5), ([0.0; 3], false));
    }

    #[test]
    fn a_cards_back_face_is_lit_not_buried() {
        // A glowing card facing up: the ray from below meets its back
        // face where it is covered, and takes its glow there.
        let looks = [look(0.0, 0.0), look(0.0, 1.0)];
        let masks = checker();
        let w = World::new(card(true), vec![Material::default(); 2], &masks);
        assert_eq!(up_from(&w, &looks, 0.5, 0.5), ([1.0; 3], false));
        assert_eq!(up_from(&w, &looks, 1.5, 0.5), ([1.0; 3], false), "clear: the sky");
        // A solid sheet's back face is a leak: dark, and the texel buried.
        let solid = crate::mask::Masks::solid(2);
        let w = World::new(card(true), vec![Material::default(); 2], &solid);
        assert_eq!(up_from(&w, &looks, 0.5, 0.5), ([0.0; 3], true));
    }

    /// A quad on the plane `axis = at`, facing `+axis` or `-axis`.
    fn face(axis: usize, at: f32, lo: [f32; 2], hi: [f32; 2], up: bool, m: u32) -> [Tri; 2] {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let p = |a: f32, b: f32| {
            let mut p = [0.0; 3];
            p[axis] = at;
            p[u] = a;
            p[v] = b;
            p
        };
        let q = [
            p(lo[0], lo[1]),
            p(hi[0], lo[1]),
            p(hi[0], hi[1]),
            p(lo[0], hi[1]),
        ];
        let [a, b, c, d] = if up { q } else { [q[0], q[3], q[2], q[1]] };
        let t = |p| Tri {
            p,
            uv: [[0.0; 2]; 3],
            material: m,
            cluster: 0,
        };
        [t([a, b, c]), t([a, c, d])]
    }

    /// A box facing in; `m` by face: -x, +x, -y, +y, floor, ceiling.
    fn closed_box(lo: V3, hi: V3, m: [u32; 6]) -> Vec<Tri> {
        let mut tris = Vec::new();
        for axis in 0..3 {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let (a, b) = ([lo[u], lo[v]], [hi[u], hi[v]]);
            tris.extend(face(axis, lo[axis], a, b, true, m[axis * 2]));
            tris.extend(face(axis, hi[axis], a, b, false, m[axis * 2 + 1]));
        }
        tris
    }

    /// A page of one covered texel at `position`.
    fn one(position: V3, normal: V3, tangent: V3) -> (Mesh, Page) {
        let bit = cross(normal, tangent);
        let h = 0.01;
        let t4 = [tangent[0], tangent[1], tangent[2], 1.0];
        let v = |p: V3, uv: [f32; 2]| Vertex {
            position: p,
            normal,
            tangent: t4,
            uv,
        };
        let mesh = Mesh {
            tris: vec![MeshTri {
                v: [
                    v(position, [0.0, 0.0]),
                    v(add(position, scale(tangent, h)), [1.0, 0.0]),
                    v(add(position, scale(bit, h)), [0.0, 1.0]),
                ],
                page: 0,
                chart: 0,
            }],
        };
        let page = Page {
            index: 0,
            size: [1, 1],
            texels: vec![Texel {
                tri: 0,
                chart: 0,
                position,
                normal,
                flat: normal,
                tangent: t4,
            }],
            footprints: None,
        };
        (mesh, page)
    }

    fn world(tris: Vec<Tri>, materials: usize) -> World<'static> {
        World::new(tris, vec![Material::default(); materials], &Solid)
    }

    fn look(albedo: f32, glow: f32) -> Look {
        Look {
            albedo: [albedo; 3],
            glow: [glow; 3],
        }
    }

    const Z: V3 = [0.0, 0.0, 1.0];
    const X: V3 = [1.0, 0.0, 0.0];

    fn run(
        w: &World,
        sources: &Sources,
        lights: &Lights,
        looks: &[Look],
        tail: &dyn Tail,
        at: (&Mesh, &Page),
        passes: u32,
    ) -> BakedPage {
        let scene = Scene {
            world: w,
            sources,
            lights,
            looks,
            tail,
            sky: &dark_sky,
        };
        let plan = Plan {
            passes,
            bar: -1.0,
            min: 0,
            relative: false,
        };
        let sun = None;
        bake_page(&scene, at.0, at.1, plan, sun)
    }

    #[test]
    fn a_black_box_under_an_emitting_ceiling_converges_to_the_closed_form() {
        // Walls and floor black, the ceiling emits 1: the irradiance at the
        // floor's centre is pi times the form factor of the ceiling,
        // four corner rectangles of half-sides 2 at height 3.
        let tris = closed_box([-2.0, -2.0, 0.0], [2.0, 2.0, 3.0], [0, 0, 0, 0, 0, 1]);
        let w = world(tris, 2);
        let looks = [look(0.0, 0.0), look(0.0, 1.0)];
        let (mesh, page) = one([0.0; 3], Z, X);
        let sources = Sources::default();
        let lights = Lights::default();
        let scene = Scene {
            world: &w,
            sources: &sources,
            lights: &lights,
            looks: &looks,
            tail: &Dark,
            sky: &dark_sky,
        };
        let mut acc = Accumulator::new(1);
        for pass in 0..40_000 {
            acc.add(0, &sample(&scene, &mesh, &page, 0, 0, pass).unwrap());
        }
        let k = 2.0f32 / 3.0;
        let a = k / (1.0 + k * k).sqrt();
        let f = 4.0 * (2.0 * a * (k / (1.0 + k * k).sqrt()).atan()) / std::f32::consts::TAU;
        let want = std::f32::consts::PI * f;
        let got = acc.ambient(0)[0];
        assert!(
            (got - want).abs() < 0.01 * want,
            "irradiance {got} against the closed form {want}"
        );
    }

    #[test]
    fn a_white_box_with_glowing_walls_reaches_the_furnace_value() {
        // Every face emits 0.2 and reflects 0.5: radiance 0.2 / (1 - 0.5)
        // everywhere, and the tail is that radiance.
        let tris = closed_box([-2.0, -2.0, 0.0], [2.0, 2.0, 3.0], [0; 6]);
        let w = world(tris, 1);
        let looks = [look(0.5, 0.2)];
        let (mesh, page) = one([0.0, 0.0, 0.0], Z, X);
        let sources = Sources::default();
        let lights = Lights::default();
        let baked = run(
            &w,
            &sources,
            &lights,
            &looks,
            &Const([0.4; 3]),
            (&mesh, &page),
            64,
        );
        let want = std::f32::consts::PI * 0.4;
        for c in 0..3 {
            assert!((baked.ambient[0][c] - want).abs() < 0.01 * want);
        }
    }

    /// A floor, and a wall at `x = 1` facing -x, lit by a sun from the -x
    /// side; the texel is the floor's centre.
    fn sunny(strength: V3) -> BakedPage {
        let mut tris = face(2, 0.0, [-20.0, -20.0], [20.0, 20.0], true, 0).to_vec();
        tris.extend(face(0, 1.0, [-5.0, 0.0], [5.0, 3.0], false, 0));
        let w = world(tris, 1);
        let looks = [look(0.5, 0.0)];
        let sources = Sources {
            suns: vec![SunLight {
                direction: [-0.5, 0.0, 0.866],
                sky: 0,
            }],
            ..Default::default()
        };
        let lights = Lights {
            suns: vec![strength],
            lights: vec![],
        };
        let (mesh, page) = one([0.0; 3], Z, X);
        run(&w, &sources, &lights, &looks, &Dark, (&mesh, &page), 300)
    }

    #[test]
    fn the_sun_reaches_ambient_only_through_a_bounce() {
        let off = sunny([0.0; 3]);
        let on = sunny([1.0; 3]);
        assert_eq!(off.ambient[0], [0.0; 3]);
        assert!(luminance(on.ambient[0]) > 0.01, "{:?}", on.ambient[0]);

        // With nothing to bounce from, the sun's direct light at the texel
        // is not in ambient at all.
        let floor = world(
            face(2, 0.0, [-20.0, -20.0], [20.0, 20.0], true, 0).to_vec(),
            1,
        );
        let sources = Sources {
            suns: vec![SunLight {
                direction: [-0.5, 0.0, 0.866],
                sky: 0,
            }],
            ..Default::default()
        };
        let lights = Lights {
            suns: vec![[1.0; 3]],
            lights: vec![],
        };
        let (mesh, page) = one([0.0; 3], Z, X);
        let baked = run(
            &floor,
            &sources,
            &lights,
            &[look(0.5, 0.0)],
            &Dark,
            (&mesh, &page),
            100,
        );
        assert_eq!(baked.ambient[0], [0.0; 3]);
    }

    #[test]
    fn a_run_is_deterministic() {
        assert_eq!(sunny([1.0; 3]), sunny([1.0; 3]));
    }

    /// One wall at `x = 2` emitting 1, facing -x; the texel at the origin.
    fn lit_from_x(tangent: V3) -> BakedPage {
        let w = world(face(0, 2.0, [-5.0, 0.0], [5.0, 3.0], false, 0).to_vec(), 1);
        let (mesh, page) = one([0.0; 3], Z, tangent);
        run(
            &w,
            &Sources::default(),
            &Lights::default(),
            &[look(0.0, 1.0)],
            &Dark,
            (&mesh, &page),
            4000,
        )
    }

    #[test]
    fn sh_points_towards_the_light_in_the_tangent_frame() {
        // Tangent +x: the light is along +x and above the horizon.
        let a = lit_from_x(X);
        for c in 0..3 {
            let v = a.sh[c][0];
            assert!(v[0] > 0.05, "{v:?}");
            assert!(v[1].abs() < 0.2 * v[0], "{v:?}");
            assert!(v[2] > 0.0, "{v:?}");
        }
        // Tangent +y: bitangent is -x, so the light is along -bitangent.
        let b = lit_from_x([0.0, 1.0, 0.0]);
        let v = b.sh[0][0];
        assert!(v[1] < -0.05, "{v:?}");
        assert!(v[0].abs() < 0.2 * v[1].abs(), "{v:?}");
    }

    #[test]
    fn the_sun_layer_holds_the_tangent_direction_and_visibility() {
        let (_, page) = one([0.0; 3], Z, X);
        let acc = Accumulator::new(1);
        let vis = [0.75];
        let baked = acc.finish(
            &page,
            Some(SunInput {
                direction: [0.0, 0.6, 0.8],
                visibility: &vis,
            }),
        );
        let s = baked.sun[0];
        assert!(s[0].abs() < 1e-6);
        assert!((s[1] - 0.6).abs() < 1e-6 && (s[2] - 0.8).abs() < 1e-6);
        assert_eq!(s[3], 0.75);
    }

    #[test]
    fn a_texel_is_done_once_its_error_is_under_the_bar() {
        let tris = closed_box([-2.0, -2.0, 0.0], [2.0, 2.0, 3.0], [0; 6]);
        let w = world(tris, 1);
        let looks = [look(0.5, 0.2)];
        let (mesh, page) = one([0.0; 3], Z, X);
        let sources = Sources::default();
        let lights = Lights::default();
        let scene = Scene {
            world: &w,
            sources: &sources,
            lights: &lights,
            looks: &looks,
            tail: &Const([0.4; 3]),
            sky: &dark_sky,
        };
        let mut acc = Accumulator::new(1);
        assert!(!acc.done(0, 1.0));
        for pass in 0..8 {
            acc.add(0, &sample(&scene, &mesh, &page, 0, 0, pass).unwrap());
        }
        // Every path is the same radiance: no spread.
        assert!(acc.done(0, 1e-3));
        assert!(!acc.done(0, -1.0));
    }
}
