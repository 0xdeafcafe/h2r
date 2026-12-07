//! The placed lights' direct light at each texel (gpu-lightmaps.md, "The
//! bake", step 5, and "Placed lights"): what a scenario light fixture
//! (a `ligh` placement the fit counts, `Sources::lights`) puts straight on
//! a surface, as retail's lightmapper baked it into the page.
//!
//! The paths take a placed light's light at their hits (`paths::direct`)
//! and so its bounce, but never at the texel itself: the sun's direct
//! light stays out of `ambient` because the arm lights it live, and a
//! placed light has no live term. So each covered texel takes here, from
//! every light within reach of its page, the mean over its footprint
//! points (`receivers::footprint_at`) of the light's strength
//! (`Lights::lights`, page units) times its share (`transport::light_share`:
//! facing, the sphere's linear falloff or the frustum's fade and gel, and
//! a shadow ray). It is exact, not sampled: there is no noise to bar, and
//! every tier gets the same value.
//!
//! The light adds to `ambient`, and its direction to the vectors: a
//! light from `l` (the texel's tangent frame) of irradiance `E` is the
//! gradient `E * l / max(l.z, COSINE_FLOOR)`, as a path's sample along `l`
//! would be (`accumulate`).
use crate::accumulate::{BakedPage, COSINE_FLOOR, SH_SCALE};
use crate::paths::{LIFT, Scene, frame_of, plane_normal};
use crate::receivers::{self, FOOTPRINT, Mesh, Page};
use crate::transport::{light_share, par_map};
use crate::{V3, add, dot, length, scale, sub, unit};

/// How far past a light's reach a texel's centre may lie and still be
/// looked at: a footprint point sits within about a texel of its centre.
pub const REACH_PAD: f32 = 2.0;

/// One texel's direct light: its irradiance per channel and the gradient
/// per channel, in its tangent frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Direct {
    pub irradiance: V3,
    pub gradient: [V3; 3],
}

/// The direct light of `scene`'s placed lights at covered texel `(x, y)`
/// of `page`, over the lights `near` (indices into `scene.sources.lights`).
pub fn at(scene: &Scene, mesh: &Mesh, page: &Page, x: u32, y: u32, near: &[usize]) -> Direct {
    let texel = page.at(x, y);
    let mut out = Direct::default();
    if !texel.covered() {
        return out;
    }
    let (t, b, n) = frame_of(texel);
    let flat = plane_normal(texel);
    let weight = 1.0 / FOOTPRINT as f32;
    for &j in near {
        let (light, strength) = (&scene.sources.lights[j], scene.lights.lights[j]);
        if length(sub(light.position, texel.position)) > light.radius + REACH_PAD {
            continue;
        }
        for k in 0..FOOTPRINT {
            // From the facet where the light is in front of it; from the
            // smooth surface (the terminator fix) where it is behind.
            let on = receivers::facet_point(mesh, page, x, y, k);
            let from = if dot(sub(light.position, on), flat) > 0.0 { on } else { receivers::footprint_at(mesh, page, x, y, k) };
            let p = crate::offset(from, flat, LIFT);
            let Some(share) = light_share(scene.world, light, p, n) else {
                continue;
            };
            if !(share > 0.0) {
                continue;
            }
            let Some(d) = unit(sub(light.position, p)) else {
                continue;
            };
            let l = [dot(d, t), dot(d, b), dot(d, n)];
            let w = scale(l, 1.0 / l[2].max(COSINE_FLOOR));
            for c in 0..3 {
                let e = strength[c] * share * weight;
                out.irradiance[c] += e;
                out.gradient[c] = add(out.gradient[c], scale(w, e));
            }
        }
    }
    out
}

/// The lights of `scene` with a strength that may reach a covered texel of
/// `page`: their reach overlaps the box of its texels' centres, padded by
/// [`REACH_PAD`].
pub fn near(scene: &Scene, page: &Page) -> Vec<usize> {
    let count = scene.sources.lights.len().min(scene.lights.lights.len());
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for t in page.texels.iter().filter(|t| t.covered()) {
        for a in 0..3 {
            lo[a] = lo[a].min(t.position[a]);
            hi[a] = hi[a].max(t.position[a]);
        }
    }
    if lo[0] > hi[0] {
        return Vec::new();
    }
    (0..count)
        .filter(|&j| {
            let l = &scene.sources.lights[j];
            let gap: V3 = std::array::from_fn(|a| (lo[a] - l.position[a]).max(l.position[a] - hi[a]).max(0.0));
            scene.lights.lights[j].iter().any(|&c| c > 0.0) && length(gap) <= l.radius + REACH_PAD
        })
        .collect()
}

/// Adds the placed lights' direct light to `baked`'s covered texels:
/// `ambient` gains it, and the vectors, stored as the gradient over
/// `ambient`, gain its gradient.
pub fn apply(scene: &Scene, mesh: &Mesh, page: &Page, baked: &mut BakedPage) {
    let near = near(scene, page);
    if near.is_empty() {
        return;
    }
    let w = page.size[0];
    let covered: Vec<usize> = (0..page.texels.len()).filter(|&i| page.texels[i].covered()).collect();
    let direct = par_map(covered.len(), |k| {
        let i = covered[k] as u32;
        at(scene, mesh, page, i % w, i / w, &near)
    });
    for (&i, d) in covered.iter().zip(direct) {
        add_to(baked, i, &d);
    }
}

/// Texel `i` of `baked` with `d` added.
pub fn add_to(baked: &mut BakedPage, i: usize, d: &Direct) {
    for c in 0..3 {
        let e = d.irradiance[c];
        if !(e > 0.0) {
            continue;
        }
        let a = baked.ambient[i][c];
        let v = baked.sh[c][i];
        let g: V3 = std::array::from_fn(|k| v[k] * SH_SCALE * a + d.gradient[c][k]);
        let lit = a + e;
        baked.ambient[i][c] = lit;
        baked.sh[c][i] = [
            (g[0] / (lit * SH_SCALE)).clamp(-1.0, 1.0),
            (g[1] / (lit * SH_SCALE)).clamp(-1.0, 1.0),
            (g[2] / (lit * SH_SCALE)).clamp(-1.0, 1.0),
            0.0,
        ];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::{Dark, Lights, Look};
    use crate::receivers::{MeshTri, Texel, Vertex};
    use crate::{Material, PointLight, Solid, Sources, Tri, World};

    fn dark_sky(_: V3, _: V3) -> V3 {
        [0.0; 3]
    }

    /// A quad on the plane `z = at`, facing up or down.
    fn plate(at: f32, lo: [f32; 2], hi: [f32; 2], up: bool) -> [Tri; 2] {
        let q = [[lo[0], lo[1], at], [hi[0], lo[1], at], [hi[0], hi[1], at], [lo[0], hi[1], at]];
        let [a, b, c, d] = if up { q } else { [q[0], q[3], q[2], q[1]] };
        let t = |p| Tri { p, uv: [[0.0; 2]; 3], material: 0, cluster: 0 };
        [t([a, b, c]), t([a, c, d])]
    }

    /// A page of one covered texel at `position` facing up, its footprint
    /// a hundredth of a unit across.
    fn one(position: V3) -> (Mesh, Page) {
        let (normal, tangent) = ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let t4 = [1.0, 0.0, 0.0, 1.0];
        let v = |p: V3, uv: [f32; 2]| Vertex { position: p, normal, tangent: t4, uv };
        let mesh = Mesh {
            tris: vec![MeshTri {
                v: [
                    v(position, [0.0, 0.0]),
                    v(add(position, scale(tangent, 0.01)), [1.0, 0.0]),
                    v(add(position, [0.0, 0.01, 0.0]), [0.0, 1.0]),
                ],
                page: 0,
                chart: 0,
            }],
        };
        let page = Page {
            index: 0,
            size: [1, 1],
            texels: vec![Texel { tri: 0, chart: 0, position, normal, flat: normal, tangent: t4 }],
            footprints: None,
        };
        (mesh, page)
    }

    /// A black closed room 4 by 4 by 3 about the origin's column, with
    /// `extra` triangles inside, lit by one sphere light at `light`.
    fn baked(light: V3, radius: f32, strength: f32, extra: &[Tri]) -> BakedPage {
        let mut tris = Vec::new();
        tris.extend(plate(0.0, [-2.0, -2.0], [2.0, 2.0], true));
        tris.extend(plate(3.0, [-2.0, -2.0], [2.0, 2.0], false));
        // The walls: a shadow ray stops at a face either way, so their
        // winding does not matter here.
        for (axis, at) in [(0, -2.0), (0, 2.0), (1, -2.0), (1, 2.0)] {
            let p = |u: f32, z: f32| {
                let mut p = [0.0, 0.0, z];
                p[axis] = at;
                p[1 - axis] = u;
                p
            };
            let (a, b, c, d) = (p(-2.0, 0.0), p(2.0, 0.0), p(2.0, 3.0), p(-2.0, 3.0));
            let t = |p| Tri { p, uv: [[0.0; 2]; 3], material: 0, cluster: 0 };
            tris.extend([t([a, b, c]), t([a, c, d])]);
        }
        tris.extend_from_slice(extra);
        let world = World::new(tris, vec![Material::default()], &Solid);
        let sources = Sources {
            lights: vec![PointLight { position: light, radius, definition: 0, cone: None }],
            definitions: 1,
            ..Sources::default()
        };
        let lights = Lights { suns: Vec::new(), lights: vec![[strength; 3]] };
        let looks = [Look::default()];
        let scene = Scene { world: &world, sources: &sources, lights: &lights, looks: &looks, tail: &Dark, sky: &dark_sky };
        let (mesh, page) = one([0.0, 0.0, 0.0]);
        let mut out = BakedPage {
            ambient: vec![[0.0; 3]],
            sh: std::array::from_fn(|_| vec![[0.0; 4]]),
            sun: vec![[0.0; 4]],
            buried: vec![0.0],
            variance: vec![-1.0],
            samples: 0,
            denoised: false,
        };
        apply(&scene, &mesh, &page, &mut out);
        out
    }

    #[test]
    fn a_floor_texel_under_a_placed_light_takes_its_analytic_direct_light() {
        // Straight below at 2.5 of a reach of 5: facing 1, falloff 0.5.
        let lit = baked([0.0, 0.0, 2.5], 5.0, 0.8, &[]);
        let want = 0.8 * 0.5;
        for c in 0..3 {
            assert!((lit.ambient[0][c] - want).abs() < 0.01 * want, "{:?} against {want}", lit.ambient[0]);
            // The light is straight above: the vector is along z.
            let v = lit.sh[c][0];
            assert!(v[0].abs() < 5e-3 && v[1].abs() < 5e-3 && v[2] > 0.0, "{v:?}");
        }
        // Off to +x at 45 degrees: facing cos 45, and the vector leans +x.
        let side = baked([1.5, 0.0, 1.5], 5.0, 0.8, &[]);
        let d = 1.5f32 * 2f32.sqrt();
        let want = 0.8 * std::f32::consts::FRAC_1_SQRT_2 * (1.0 - d / 5.0);
        assert!((side.ambient[0][0] - want).abs() < 0.01 * want, "{:?} against {want}", side.ambient[0]);
        assert!(side.sh[0][0][0] > 0.05 && side.sh[0][0][1].abs() < 5e-3, "{:?}", side.sh[0][0]);
    }

    #[test]
    fn a_placed_light_is_shadowed_and_ends_at_its_reach() {
        // A plate between the light and the floor.
        let shade = plate(1.0, [-0.5, -0.5], [0.5, 0.5], false);
        assert_eq!(baked([0.0, 0.0, 2.5], 5.0, 0.8, &shade).ambient[0], [0.0; 3]);
        // Out of reach.
        assert_eq!(baked([0.0, 0.0, 2.5], 2.0, 0.8, &[]).ambient[0], [0.0; 3]);
    }

    #[test]
    fn added_light_keeps_the_gradient_already_there() {
        let mut b = BakedPage {
            ambient: vec![[0.5; 3]],
            sh: std::array::from_fn(|_| vec![[0.1, 0.0, 0.0, 0.0]]),
            sun: vec![[0.0; 4]],
            buried: vec![0.0],
            variance: vec![-1.0],
            samples: 0,
            denoised: false,
        };
        let d = Direct { irradiance: [0.5, 0.0, 0.0], gradient: [[0.0, 0.0, 0.5], [0.0; 3], [0.0; 3]] };
        add_to(&mut b, 0, &d);
        assert!((b.ambient[0][0] - 1.0).abs() < 1e-6 && b.ambient[0][1] == 0.5);
        // Red: gradient 0.1 * 4 * 0.5 = 0.2 along x and 0.5 along z, over 1.
        let v = b.sh[0][0];
        assert!((v[0] - 0.2 / SH_SCALE).abs() < 1e-6 && (v[2] - 0.5 / SH_SCALE).abs() < 1e-6, "{v:?}");
        assert_eq!(b.sh[1][0], [0.1, 0.0, 0.0, 0.0], "green has no light added");
    }
}
