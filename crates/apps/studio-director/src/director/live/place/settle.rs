//! Part rock that cuts into its neighbours before the checks run. Kits
//! place each outcrop on its own; where one reaches into another
//! structure deeper than `check::footing::CUT`, narrow the rock about its
//! own foot until the two only touch, and failing that, draw it back.
//! The base keeps its depth, so a narrowed rock stays seated. Architecture
//! never moves: only rock gives way, and between two rocks the smaller.
use super::check::footing::{CUT, bounds, ground, overlap, overlay_word, rock, span, structure};
use crate::director::site::{Hull, Instance};

/// The narrowest share of its width a rock keeps before it is drawn back.
const NARROWEST: f32 = 0.4;
/// How far a rock may be drawn back from the one it cuts.
const RETREAT: f32 = 8.;

fn solid(id: &str) -> bool {
    !overlay_word(id) && !span(id) && !ground(id)
}

fn volume(h: &Hull) -> f32 {
    let [lo, hi] = bounds(h);
    (0..3).map(|k| (hi[k] - lo[k]).max(0.01)).product()
}

// Scale x and y by `s` about `c`, keeping every face plane exact.
fn narrow(h: &Hull, [cx, cy]: [f32; 2], s: f32) -> Hull {
    let mut out = h.clone();
    for f in &mut out.faces {
        for p in &mut f.ring {
            p[0] = cx + s * (p[0] - cx);
            p[1] = cy + s * (p[1] - cy);
        }
    }
    for plane in &mut out.planes {
        let [a, b, c, d] = *plane;
        // n.p <= d with p = c0 + (p' - c0) / s across x and y.
        let n = [a / s, b / s, c];
        let d = d - a * cx - b * cy + n[0] * cx + n[1] * cy;
        let len = n[0].hypot(n[1]).hypot(n[2]);
        *plane = [n[0] / len, n[1] / len, n[2] / len, d / len];
    }
    out
}

fn shift(h: &Hull, [dx, dy]: [f32; 2]) -> Hull {
    let mut out = h.clone();
    for f in &mut out.faces {
        for p in &mut f.ring {
            p[0] += dx;
            p[1] += dy;
        }
    }
    for plane in &mut out.planes {
        plane[3] += plane[0] * dx + plane[1] * dy;
    }
    out
}

fn centre(h: &Hull) -> [f32; 2] {
    let [lo, hi] = bounds(h);
    [0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1])]
}

// The foot: the middle of the lowest quarter of the hull.
fn foot(h: &Hull) -> [f32; 2] {
    let [lo, hi] = bounds(h);
    let band = lo[2] + 0.25 * (hi[2] - lo[2]);
    let (mut sum, mut n) = ([0.; 2], 0.);
    for p in h.faces.iter().flat_map(|f| &f.ring).filter(|p| p[2] <= band) {
        sum[0] += p[0];
        sum[1] += p[1];
        n += 1.;
    }
    if n == 0. { centre(h) } else { [sum[0] / n, sum[1] / n] }
}

// Give way from `other`: the widest narrowing that clears it, else the
// shortest retreat, straight back or turned aside, at two narrowings.
fn give_way(h: &Hull, other: &Hull) -> Option<Hull> {
    let at = foot(h);
    let clear = |c: &Hull| overlap(c, other) <= 0.8 * CUT;
    let mut s = 0.95;
    while s >= NARROWEST - 1e-3 {
        let c = narrow(h, at, s);
        if clear(&c) {
            return Some(c);
        }
        s -= 0.05;
    }
    let [ax, ay] = centre(h);
    let [bx, by] = centre(other);
    let away = (ay - by).atan2(ax - bx);
    let mut step = 0.5;
    while step <= RETREAT {
        for s in [0.7, NARROWEST] {
            let base = narrow(h, at, s);
            for turn in [0_f32, 0.6, -0.6, 1.2, -1.2] {
                let (sin, cos) = (away + turn).sin_cos();
                let c = shift(&base, [step * cos, step * sin]);
                if clear(&c) {
                    return Some(c);
                }
            }
        }
        step += 0.5;
    }
    None
}

// Lower a parted rock until its foot is back in the ground: narrowing
// draws the foot towards the middle and a retreat can lead downhill.
fn sink(h: Hull, z_at: &dyn Fn(f32, f32) -> Option<f32>) -> Hull {
    let [lo, hi] = bounds(&h);
    let band = lo[2] + (0.1 * (hi[2] - lo[2])).max(0.25);
    let rise = h
        .faces
        .iter()
        .flat_map(|f| &f.ring)
        .filter(|p| p[2] <= band)
        .filter_map(|p| z_at(p[0], p[1]).map(|z| p[2] - z + 0.1))
        .fold(0_f32, f32::max);
    if rise <= 0. {
        return h;
    }
    let mut out = h;
    for f in &mut out.faces {
        for p in &mut f.ring {
            p[2] -= rise;
        }
    }
    for plane in &mut out.planes {
        plane[3] -= plane[2] * rise;
    }
    out
}

/// Part every rock hull from the hulls of other structures it cuts. A
/// rock that cannot be parted is left for the footing check to refuse.
pub(super) fn part(instances: &mut [Instance], z_at: &dyn Fn(f32, f32) -> Option<f32>) {
    // (instance, hull, rock, bounds) for every solid hull.
    let mut index: Vec<(usize, usize, bool, [[f32; 3]; 2])> = instances
        .iter()
        .enumerate()
        .filter(|(_, inst)| solid(&inst.id))
        .flat_map(|(i, inst)| inst.hulls.iter().enumerate().map(move |(n, h)| (i, n, rock(h), bounds(h))))
        .collect();
    for _ in 0..5 {
        let mut moved = false;
        for x in 0..index.len() {
            for y in x + 1..index.len() {
                let ((ia, na, ra, [alo, ahi]), (ib, nb, rb, [blo, bhi])) = (index[x], index[y]);
                if !(ra || rb) || (0..3).any(|k| alo[k] > bhi[k] - CUT || blo[k] > ahi[k] - CUT) {
                    continue;
                }
                if structure(&instances[ia].id) == structure(&instances[ib].id) {
                    continue;
                }
                let (a, b) = (&instances[ia].hulls[na], &instances[ib].hulls[nb]);
                if overlap(a, b) <= CUT {
                    continue;
                }
                // The rock gives way; of two rocks, the smaller.
                let a_moves = ra && (!rb || volume(a) <= volume(b));
                let (k, other) = if a_moves { (x, b) } else { (y, a) };
                let (mi, mn, ..) = index[k];
                if let Some(h) = give_way(&instances[mi].hulls[mn], other) {
                    let h = sink(h, z_at);
                    index[k].3 = bounds(&h);
                    instances[mi].hulls[mn] = h;
                    moved = true;
                }
            }
        }
        if !moved {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::site::Face;

    fn block([x0, y0, z0]: [f32; 3], [x1, y1, z1]: [f32; 3], material: &str) -> Hull {
        let c = |x, y, z| [x, y, z];
        let ring = |pts: [[f32; 3]; 4]| Face { ring: pts.into(), material: material.into() };
        Hull {
            faces: vec![
                ring([c(x0, y0, z0), c(x0, y1, z0), c(x1, y1, z0), c(x1, y0, z0)]),
                ring([c(x0, y0, z1), c(x1, y0, z1), c(x1, y1, z1), c(x0, y1, z1)]),
                ring([c(x0, y0, z0), c(x1, y0, z0), c(x1, y0, z1), c(x0, y0, z1)]),
                ring([c(x1, y0, z0), c(x1, y1, z0), c(x1, y1, z1), c(x1, y0, z1)]),
                ring([c(x1, y1, z0), c(x0, y1, z0), c(x0, y1, z1), c(x1, y1, z1)]),
                ring([c(x0, y1, z0), c(x0, y0, z0), c(x0, y0, z1), c(x0, y1, z1)]),
            ],
            planes: vec![
                [0., 0., -1., -z0],
                [0., 0., 1., z1],
                [0., -1., 0., -y0],
                [1., 0., 0., x1],
                [0., 1., 0., y1],
                [-1., 0., 0., -x0],
            ],
        }
    }

    const ROCK: &str = r"shad:scenarios\shaders\multi\halo\coagulation\coag_rocks";

    #[test]
    fn narrowing_keeps_every_face_plane_exact() {
        let h = narrow(&block([0.; 3], [4., 2., 3.], ROCK), [1., 1.], 0.6);
        for (f, &[a, b, c, d]) in h.faces.iter().zip(&h.planes) {
            for p in &f.ring {
                assert!((a * p[0] + b * p[1] + c * p[2] - d).abs() < 1e-4, "{p:?} off {:?}", [a, b, c, d]);
            }
        }
    }

    #[test]
    fn the_smaller_rock_gives_way_and_architecture_never_moves() {
        let wall = block([0.; 3], [10., 10., 8.], "starter/forerunner_metal");
        let big = block([12., 0., 0.], [24., 10., 8.], ROCK);
        let small = block([8., 3., 0.], [13., 6., 3.], ROCK);
        let mut instances = vec![
            Instance { id: "live.1.fold.20:0".into(), hulls: vec![wall.clone()] },
            Instance { id: "live.1.wall:3".into(), hulls: vec![big.clone()] },
            Instance { id: "live.1.stone:4".into(), hulls: vec![small.clone()] },
        ];
        part(&mut instances, &|_, _| Some(0.));
        assert_eq!(instances[0].hulls[0], wall);
        assert_eq!(instances[1].hulls[0], big);
        let parted = &instances[2].hulls[0];
        assert!(overlap(parted, &wall) <= CUT && overlap(parted, &big) <= CUT);
        // Still seated: the base stays in the ground.
        assert!(bounds(parted)[0][2] <= 0.);
    }
}
