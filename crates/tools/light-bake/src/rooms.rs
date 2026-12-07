//! Invented levels for the tracer's proof and its bench: a grid of 4 m by
//! 4 m rooms, 3 m high, in a closed solid shell that faces in. Rooms are parted by
//! grates (an alpha-tested mask), so rays cross from room to room. Each
//! room holds four boxes turned at random, solid or with leaves (a
//! random checker mask), and a ghost panel whose material covers nowhere.
//! Floors, ceilings and walls are cut into `tiles` by `tiles` quads, which
//! sets the triangle count: about `8 * tiles^2 + 50` a room.
use crate::mask::Coverage;
use crate::rays::hash01;
use crate::{Tri, V3, add, cross, scale};

/// Covers everywhere.
pub const WALL: u32 = 0;
/// Bars a quarter wide, four to a metre.
pub const GRATE: u32 = 1;
/// A random checker of 8 by 8 texels a metre.
pub const LEAVES: u32 = 2;
/// Covers nowhere.
pub const GHOST: u32 = 3;

const ROOM: f32 = 4.0;
const HEIGHT: f32 = 3.0;

pub struct Level {
    pub tris: Vec<Tri>,
    /// Indexed by `Tri::material`.
    pub coverage: Vec<Coverage>,
}

pub fn level(rooms: [u32; 2], tiles: u32, seed: u32) -> Level {
    let [nx, ny] = rooms.map(|r| r.max(1));
    let tiles = tiles.max(1);
    let mut tris = Vec::new();
    let x = [ROOM, 0.0, 0.0];
    let y = [0.0, ROOM, 0.0];
    let z = [0.0, 0.0, HEIGHT];
    for i in 0..nx {
        for j in 0..ny {
            let at = [i as f32 * ROOM, j as f32 * ROOM, 0.0];
            // The floor faces up, the ceiling down.
            quad(&mut tris, at, x, y, tiles, WALL);
            quad(&mut tris, add(at, z), y, x, tiles, WALL);
        }
    }
    // Walls on every grid line: the shell's are solid and face in, the
    // others are grates facing +x or +y.
    for i in 0..=nx {
        for j in 0..ny {
            let m = if i == 0 || i == nx { WALL } else { GRATE };
            let (du, dv) = if i == nx { (z, y) } else { (y, z) };
            quad(
                &mut tris,
                [i as f32 * ROOM, j as f32 * ROOM, 0.0],
                du,
                dv,
                tiles,
                m,
            );
        }
    }
    for j in 0..=ny {
        for i in 0..nx {
            let m = if j == 0 || j == ny { WALL } else { GRATE };
            let (du, dv) = if j == ny { (x, z) } else { (z, x) };
            quad(
                &mut tris,
                [i as f32 * ROOM, j as f32 * ROOM, 0.0],
                du,
                dv,
                tiles,
                m,
            );
        }
    }
    for i in 0..nx {
        for j in 0..ny {
            let room = i * ny + j;
            let r = |k: u32| hash01(seed, room, k);
            let base = [i as f32 * ROOM, j as f32 * ROOM, 0.0];
            for b in 0..4u32 {
                let k = 16 * b;
                let centre = add(
                    base,
                    [1.1 + 1.8 * r(k), 1.1 + 1.8 * r(k + 1), 1.1 + 0.8 * r(k + 2)],
                );
                let half = [
                    0.1 + 0.5 * r(k + 3),
                    0.1 + 0.5 * r(k + 4),
                    0.1 + 0.5 * r(k + 5),
                ];
                let q = rotation(r(k + 6), r(k + 7), r(k + 8));
                let m = if r(k + 9) < 0.5 { WALL } else { LEAVES };
                cuboid(&mut tris, centre, half, q, m);
            }
            // The ghost panel stands across the room's middle.
            let c = add(base, [0.5, 2.0 + r(100) - 0.5, 0.2]);
            quad(&mut tris, c, [3.0, 0.0, 0.0], [0.0, 0.0, 2.6], 1, GHOST);
        }
    }
    let grate = Coverage::Mask {
        width: 16,
        height: 16,
        covered: (0..256).map(|t| t % 4 == 0 || (t / 16) % 4 == 0).collect(),
    };
    let leaves = Coverage::Mask {
        width: 8,
        height: 8,
        covered: (0..64).map(|t| hash01(seed, t, 7) < 0.5).collect(),
    };
    Level {
        tris,
        coverage: vec![Coverage::Solid, grate, leaves, Coverage::Empty],
    }
}

/// `tiles` by `tiles` quads over the parallelogram at `corner` spanned by
/// `du` and `dv`, front face along `du x dv`; UVs in metres.
fn quad(tris: &mut Vec<Tri>, corner: V3, du: V3, dv: V3, tiles: u32, material: u32) {
    let (lu, lv) = (crate::length(du), crate::length(dv));
    let n = tiles as f32;
    for a in 0..tiles {
        for b in 0..tiles {
            let at = |s: u32, t: u32| {
                let (s, t) = (s as f32 / n, t as f32 / n);
                (
                    add(corner, add(scale(du, s), scale(dv, t))),
                    [s * lu, t * lv],
                )
            };
            let (p00, u00) = at(a, b);
            let (p10, u10) = at(a + 1, b);
            let (p11, u11) = at(a + 1, b + 1);
            let (p01, u01) = at(a, b + 1);
            for (p, uv) in [
                ([p00, p10, p11], [u00, u10, u11]),
                ([p00, p11, p01], [u00, u11, u01]),
            ] {
                tris.push(Tri {
                    p,
                    uv,
                    material,
                    cluster: 0,
                });
            }
        }
    }
}

/// A unit quaternion `[x, y, z, w]`, uniform over rotations (Shoemake).
fn rotation(u1: f32, u2: f32, u3: f32) -> [f32; 4] {
    let tau = std::f32::consts::TAU;
    let (a, b) = ((1.0 - u1).sqrt(), u1.sqrt());
    [
        a * (tau * u2).sin(),
        a * (tau * u2).cos(),
        b * (tau * u3).sin(),
        b * (tau * u3).cos(),
    ]
}

fn rotate(q: [f32; 4], v: V3) -> V3 {
    let u = [q[0], q[1], q[2]];
    let t = scale(cross(u, v), 2.0);
    add(add(v, scale(t, q[3])), cross(u, t))
}

/// A box of half sizes `half` turned by `q` about `centre`.
fn cuboid(tris: &mut Vec<Tri>, centre: V3, half: V3, q: [f32; 4], material: u32) {
    for k in 0..3 {
        let (u, v) = ((k + 1) % 3, (k + 2) % 3);
        let axis = |i: usize, s: f32| {
            let mut a = [0.0; 3];
            a[i] = s;
            a
        };
        for s in [1.0f32, -1.0] {
            // Front faces outwards: `du x dv` is `s` along axis `k`.
            let (du, dv) = if s > 0.0 {
                (axis(u, 2.0 * half[u]), axis(v, 2.0 * half[v]))
            } else {
                (axis(v, 2.0 * half[v]), axis(u, 2.0 * half[u]))
            };
            let corner = add(
                axis(k, s * half[k]),
                add(axis(u, -half[u]), axis(v, -half[v])),
            );
            quad(
                tris,
                add(centre, rotate(q, corner)),
                rotate(q, du),
                rotate(q, dv),
                1,
                material,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Solid;
    use crate::bvh::{Bvh, Visits};
    use crate::mask::Masks;
    use crate::rays;

    #[test]
    fn the_shell_is_closed_and_the_count_follows_the_tiles() {
        let level = level([3, 2], 4, 2);
        let per_room = 8 * 16 + 50;
        let n = level.tris.len();
        assert!(n.abs_diff(6 * per_room) < 6 * per_room / 5, "{n}");
        // With every material solid, no surface ray leaves the shell.
        let bvh = Bvh::new(&level.tris);
        for r in crate::rays::surface(&level.tris, 5000, 4) {
            let h = bvh.closest(&level.tris, &Solid, r.origin, r.dir, r.limit);
            assert!(h.is_some(), "{r:?}");
        }
    }

    /// The rooms level and the fixed ray set both builds are walked with.
    fn fixture() -> (Level, Masks, Vec<crate::flat::Ray>) {
        let level = level([4, 3], 3, 11);
        let masks = Masks::new(&level.coverage);
        let mut r = rays::proof(&level.tris, 20_000, 5);
        r.extend(rays::surface(&level.tris, 20_000, 6));
        (level, masks, r)
    }

    #[test]
    fn the_sah_build_visits_fewer_nodes_and_tests_fewer_triangles() {
        let (level, masks, rays) = fixture();
        let count = |bvh: &Bvh| {
            let mut v = Visits::default();
            for r in &rays {
                bvh.closest_counted(&level.tris, &masks, r.origin, r.dir, r.limit, &mut v);
            }
            v
        };
        let (median, sah) = (Bvh::median(&level.tris), Bvh::new(&level.tris));
        let (m, s) = (count(&median), count(&sah));
        let per = |x: u64| x as f64 / rays.len() as f64;
        println!(
            "{} triangles, {} rays\nmedian: {:.2} nodes, {:.2} triangles a ray, depth {}\nsah:    {:.2} nodes, {:.2} triangles a ray, depth {}",
            level.tris.len(),
            rays.len(),
            per(m.nodes),
            per(m.tris),
            median.depth(),
            per(s.nodes),
            per(s.tris),
            sah.depth(),
        );
        assert!(s.nodes < m.nodes, "{s:?} against {m:?}");
        assert!(s.tris < m.tris, "{s:?} against {m:?}");
        assert!(sah.depth() <= crate::bvh::MAX_DEPTH);
    }

    #[test]
    fn the_two_builds_hit_the_same_triangles() {
        let (level, masks, rays) = fixture();
        let (median, sah) = (Bvh::median(&level.tris), Bvh::new(&level.tris));
        let mut hits = 0;
        for r in &rays {
            let a = median.closest(&level.tris, &masks, r.origin, r.dir, r.limit);
            let b = sah.closest(&level.tris, &masks, r.origin, r.dir, r.limit);
            assert_eq!(a, b, "{r:?}");
            hits += a.is_some() as usize;
        }
        assert!(hits > rays.len() / 2, "{hits} of {} hit", rays.len());
    }

    #[test]
    fn the_build_is_deterministic() {
        let level = level([3, 2], 6, 4);
        let (a, b) = (Bvh::new(&level.tris), Bvh::new(&level.tris));
        let (an, ao) = a.parts();
        let (bn, bo) = b.parts();
        assert_eq!(ao, bo);
        assert!(an.iter().zip(bn).all(|(x, y)| {
            (x.lo, x.hi, x.first, x.second, x.count) == (y.lo, y.hi, y.first, y.second, y.count)
        }));
        assert_eq!(an.len(), bn.len());
    }
}

/// A floor chart and the walls and slabs that stand on it, for the leak
/// proofs (lighting-tiers.md, "Proofs": "No leaks").
#[cfg(test)]
pub(crate) mod walls {
    use crate::bvh::Bvh;
    use crate::flat::{Ray, Record, Scene};
    use crate::mask::{Coverage, Masks};
    use crate::receivers::{Mesh, MeshTri, Vertex};
    use crate::{Tri, V3};

    fn tri(p: [V3; 3]) -> Tri {
        Tri {
            p,
            uv: [[0.0; 2]; 3],
            material: 0,
            cluster: 0,
        }
    }

    /// A quad as two triangles, `p` counter-clockwise from its front.
    pub fn quad(p: [V3; 4]) -> [Tri; 2] {
        [tri([p[0], p[1], p[2]]), tri([p[0], p[2], p[3]])]
    }

    /// A box from `lo` to `hi`, its faces out, with no bottom: it stands
    /// on a floor at `lo[2]`.
    pub fn open_box(lo: V3, hi: V3) -> Vec<Tri> {
        let ([x0, y0, z0], [x1, y1, z1]) = (lo, hi);
        [
            [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
            [[x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1]],
            [[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]],
            [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
            [[x1, y1, z0], [x0, y1, z0], [x0, y1, z1], [x1, y1, z1]],
        ]
        .into_iter()
        .flat_map(quad)
        .collect()
    }

    /// The page size [`floor`] is drawn at: a texel is a quarter unit.
    pub const SIZE: [u32; 2] = [40, 16];

    /// A floor at `z = 0` over x in `0..10` and y in `-2..2`, one chart
    /// whose UVs fill the page. Returns its tracer triangles and its
    /// receivers.
    pub fn floor() -> (Vec<Tri>, Mesh) {
        let p = [[0.0, -2.0, 0.0], [10.0, -2.0, 0.0], [10.0, 2.0, 0.0], [0.0, 2.0, 0.0]];
        let v = |p: V3| Vertex {
            position: p,
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv: [p[0] / 10.0, (p[1] + 2.0) / 4.0],
        };
        let mesh = Mesh {
            tris: vec![
                MeshTri {
                    v: [v(p[0]), v(p[1]), v(p[2])],
                    page: 0,
                    chart: 0,
                },
                MeshTri {
                    v: [v(p[0]), v(p[2]), v(p[3])],
                    page: 0,
                    chart: 0,
                },
            ],
        };
        (quad(p).to_vec(), mesh)
    }

    /// `tris` as the flat scene the tracer and the CPU's trace read.
    pub fn scene(tris: &[Tri]) -> Scene {
        Scene::new(tris, &Bvh::new(tris), &Masks::new(&[Coverage::Solid]))
    }

    /// Traces `rays` in `scene` on the CPU, as `gpu::Tracer::trace` does.
    pub fn cpu_trace(scene: &Scene, rays: &[Ray]) -> Vec<Record> {
        rays.iter().map(|r| scene.closest(r)).collect()
    }
}
