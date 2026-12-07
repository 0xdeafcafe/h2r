//! `0x172bf0` (**E**): a sphere moved through the structure, sliding on
//! what it meets, as `0x49600`'s collide part calls it (`0x49d8e`).
//!
//! | Routine | What |
//! |---|---|
//! | [`collide`] `0x172bf0` | gathers the features about the whole move (`0x171f10`), then slides; with none, the move is free |
//! | [`slide`] `0x170c10` | up to `max` sweeps (`0x864c0`); each hit takes the remaining move onto its plane, and onto the crease or corner it makes with the last pass's planes |
//! | [`crease`] `0xb1680` | the line two planes meet on |
//! | [`corner`] `0xb2d80` | the point three planes meet at |
//! | [`along`] `0x170980` | a vector onto a line's direction |
//! | [`onto_line`] `0x1709d0` | a point onto a line |
//!
//! The x87 chains run in `f64` between a load and a store, in the
//! executable's order ([`crate::physics`]).

use super::orient::UP;
use super::vector::normalize;
use crate::physics::{cmp, ld, st};
use crate::world::{Feature, World};

/// `0x1f0aa0`.
const HALF: f64 = 0.5;
/// `0x1f0af8`, the double `1e-4` widens to: a move component under it is
/// none.
const TINY: f64 = 9.999_999_747_378_752e-5;
/// `0x1f0c24`: a plane the move runs into, `n . v` below it.
const FACING: f64 = -9.999_999_747_378_752e-5;

/// One `0x2c`-byte contact record `0x170c10` writes: `+0x00` how far
/// along its pass the sphere stopped, `+0x04` its centre, `+0x10` the
/// plane pushed out by the radius, `+0x20` the feature.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Record {
    pub t: f32,
    pub point: [f32; 3],
    pub plane: [f32; 4],
    pub feature: Feature,
}

/// What `0x172bf0` leaves: its out position and velocity, and the
/// records (their count is its answer).
#[derive(Clone, Debug, PartialEq)]
pub struct Collided {
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub records: Vec<Record>,
}

/// `0x172bf0` (`edi` the start, `esi` the move; stack: the gather flags,
/// the height, the radius, the out position, the record count, the
/// records; `ebx` the out velocity): the features within the sphere about
/// the move's middle (half the move's length, half the height and the
/// radius) are gathered, and the sphere slides through them; with none it
/// moves freely and leaves no record.
pub fn collide(
    world: &mut dyn World,
    flags: u32,
    start: [f32; 3],
    delta: [f32; 3],
    height: f32,
    radius: f32,
    max: usize,
) -> Collided {
    let (s, d) = (start.map(ld), delta.map(ld));
    let half_height = ld(height) * HALF;
    let center = [st(d[0] * HALF + s[0]), st(d[1] * HALF + s[1]), st((d[2] * HALF + s[2]) + half_height)];
    // `0x172c61`: `((z z + y y) + x x)`.
    let length = ((d[2] * d[2] + d[1] * d[1]) + d[0] * d[0]).sqrt();
    let query = st((length * HALF + half_height) + ld(radius));
    if world.gather_move(flags, center, query, radius, height) {
        return slide(world, start, delta, max);
    }
    Collided { position: [st(s[0] + d[0]), st(s[1] + d[1]), st(s[2] + d[2])], velocity: delta, records: Vec::new() }
}

/// `v . n` as the slide's tests chain it: `(v z n z + v y n y) + v x n x`.
fn into(v: [f32; 3], n: [f32; 4]) -> f64 {
    (ld(v[2]) * ld(n[2]) + ld(v[1]) * ld(n[1])) + ld(v[0]) * ld(n[0])
}

/// `0x170e8d` to `0x170eff`: the remaining move `r` onto the crease's
/// direction `dir`: `((dy ry + dz rz) + dx rx) / ((dy dy + dx dx) + dz dz)`
/// times `dir`.
fn onto_crease(dir: [f32; 3], r: [f32; 3]) -> [f32; 3] {
    let (d, r) = (dir.map(ld), r.map(ld));
    let k = ((d[1] * r[1] + d[2] * r[2]) + d[0] * r[0]) / ((d[1] * d[1] + d[0] * d[0]) + d[2] * d[2]);
    [st(d[0] * k), st(d[1] * k), st(k * d[2])]
}

/// `0x170c10` (`eax` the start; stack: the move, the gathered features,
/// the out position, the out velocity, the most records, the records;
/// `ret 0x18`).
pub fn slide(world: &dyn World, start: [f32; 3], delta: [f32; 3], max: usize) -> Collided {
    let mut records: Vec<Record> = Vec::new();
    // `+0x54` the centre, `+0x3c` this pass's move, `+0x48` what is left of
    // the whole move.
    let mut p = start;
    let mut v = delta;
    let mut r = delta;
    // `+0x20`, `+0x28`: the last pass's planes and this pass's (record
    // indices), `ebp` how many the last pass had.
    let mut last: Vec<usize> = Vec::new();
    // `+0x84`: the last hit's plane; `+0x30`, `+0x78`: the last crease's
    // direction and point; `+0x6c`: the last corner.
    let mut plane = [0.0f32; 4];
    let mut dir = [0.0f32; 3];
    let mut point = [0.0f32; 3];
    let mut corner_at = [0.0f32; 3];
    loop {
        if v.iter().all(|c| ld(*c).abs() < TINY) {
            break;
        }
        let Some((hit, feature)) = world.sweep_feature(p, v) else {
            // `0x1710be`: no hit: the sweep's end.
            let (o, d) = (p.map(ld), v.map(ld));
            p = std::array::from_fn(|i| st(o[i] + d[i]));
            break;
        };
        let n = hit.surface.normal;
        let rec = Record { t: hit.t, point: hit.point, plane: [n[0], n[1], n[2], hit.surface.d], feature };
        records.push(rec);
        let this = records.len() - 1;
        // `0x170ce2`: the rest of the move scaled by `1 - t`.
        let k = 1.0 - ld(rec.t);
        r = r.map(|c| st(ld(c) * k));
        plane = rec.plane;
        let pn = plane.map(ld);
        // `0x170d5a`: the move onto the plane.
        let s = -((pn[2] * ld(r[2]) + pn[1] * ld(r[1])) + pn[0] * ld(r[0]));
        v = std::array::from_fn(|i| st(pn[i] * s + ld(r[i])));
        // `0x170dcf`: the centre onto the plane.
        let h = rec.point.map(ld);
        let s = -(((h[2] * pn[2] + h[1] * pn[1]) + h[0] * pn[0]) - pn[3]);
        p = std::array::from_fn(|i| st(pn[i] * s + h[i]));
        let mut list = vec![this];
        if !last.is_empty() {
            let mut creased = false;
            let first = records[last[0]].plane;
            if into(v, first) < FACING {
                if let Some((d, at)) = crease(plane, first, &mut dir) {
                    point = at;
                    v = onto_crease(d, r);
                    p = onto_line(d, at, rec.point);
                    list = vec![this, last[0]];
                    creased = true;
                    if last.len() > 1 {
                        let second = records[last[1]].plane;
                        if into(v, second) < FACING {
                            if let Some(c) = corner(plane, first, second) {
                                corner_at = c;
                                p = c;
                                v = [0.0; 3];
                                list = vec![this, last[0], last[1]];
                            }
                        }
                    }
                }
            }
            if !creased && last.len() > 1 {
                // `0x170fb8`: the last pass's second plane alone.
                let second = records[last[1]].plane;
                if into(v, second) < FACING {
                    if let Some((d, at)) = crease(plane, second, &mut dir) {
                        point = at;
                        v = onto_crease(d, r);
                        p = onto_line(d, at, rec.point);
                        list = vec![this, last[1]];
                    }
                }
            }
        }
        last = list;
        if records.len() >= max {
            break;
        }
    }
    // `0x1710d5`: what is left of the whole move, by the planes the last
    // pass held.
    let d = delta.map(ld);
    let velocity = match last.len() {
        0 => delta,
        1 => {
            let n = plane.map(ld);
            let s = -((n[0] * d[0] + n[2] * d[2]) + n[1] * d[1]);
            std::array::from_fn(|i| st(n[i] * s + d[i]))
        }
        2 => along(dir, delta),
        _ => [0.0; 3],
    };
    if last.len() >= 2 && records.len() < max {
        end_record(&mut records, &last, dir, point, corner_at);
    }
    Collided { position: p, velocity, records }
}

/// `0x171199` to `0x171410`: the record `0x170c10` adds when the last
/// pass held two planes or three (`0x171199`: none for one): the place of the last of them, and the plane the
/// sphere rests on: for a crease, square to it and to the most downward
/// plane (or the world's up made square to the crease), through the
/// crease's point; else the world's up made square to the most downward
/// plane, through the corner. A plane that does not normalise drops the
/// record.
fn end_record(records: &mut Vec<Record>, list: &[usize], dir: [f32; 3], point: [f32; 3], corner_at: [f32; 3]) {
    let from = records[list[list.len() - 1]];
    // `0x171214`: the plane with the lowest normal z below 0.
    let mut low: Option<usize> = None;
    let mut z = 0.0f64;
    for (j, &i) in list.iter().enumerate() {
        let nz = ld(records[i].plane[2]);
        if z > nz {
            low = Some(j);
            z = nz;
        }
    }
    let (dv, up) = (dir.map(ld), UP.map(ld));
    let (mut n, through) = if list.len() == 2 {
        let n = match low {
            None => {
                let s = -(dv[2] / ((dv[1] * dv[1] + dv[0] * dv[0]) + dv[2] * dv[2]));
                std::array::from_fn(|i| st(dv[i] * s + up[i]))
            }
            Some(j) => {
                let q = records[list[j]].plane.map(ld);
                let a = dv[0] * q[1] - dv[1] * q[0];
                let b = dv[2] * q[0] - dv[0] * q[2];
                let c = dv[1] * q[2] - dv[2] * q[1];
                if j == 0 { [st(c), st(b), st(a)] } else { [st(-c), st(-b), st(-a)] }
            }
        };
        (n, point)
    } else {
        let n = match low {
            None => UP,
            Some(j) => {
                let q = records[list[j]].plane.map(ld);
                let s = -q[2];
                std::array::from_fn(|i| st(s * q[i] + up[i]))
            }
        };
        (n, corner_at)
    };
    if low.is_some() || list.len() == 2 {
        if normalize(&mut n) == 0.0 {
            return;
        }
    }
    let (nn, t) = (n.map(ld), through.map(ld));
    let d = st((t[1] * nn[1] + t[2] * nn[2]) + t[0] * nn[0]);
    records.push(Record {
        t: from.t,
        point: from.point,
        plane: [n[0], n[1], n[2], d],
        feature: Feature::STRUCTURE,
    });
}

/// `0xb1680` (`edx` the plane `a`, `ecx` the plane `b`, `esi` the
/// direction, `edi` the point): the line the two planes meet on, its
/// direction `a x b` (written to `dir` even when the planes are parallel)
/// and its point `(a.d (b x dir) + b.d (dir x a)) / |dir|²`; `None` when
/// `|dir|²` is under `1e-4`.
pub fn crease(a: [f32; 4], b: [f32; 4], dir: &mut [f32; 3]) -> Option<([f32; 3], [f32; 3])> {
    let (a, b) = (a.map(ld), b.map(ld));
    let z = st(a[0] * b[1] - a[1] * b[0]);
    let y = b[0] * a[2] - a[0] * b[2];
    let x = st(a[1] * b[2] - a[2] * b[1]);
    *dir = [x, st(y), z];
    let (xf, zf) = (ld(x), ld(z));
    // `0xb16b9`: `y` from the register, not the stored word.
    let l2 = st((xf * xf + y * y) + zf * zf);
    if ld(l2).abs() < TINY {
        return None;
    }
    let p = zf * b[1] - y * b[2];
    let q = b[2] * xf - zf * b[0];
    let r = st(y * b[0] - xf * b[1]);
    let mut out = [st(p * a[3]), st(q * a[3]), st(ld(r) * a[3])];
    let (dy, dz) = (ld(dir[1]), zf);
    let s0 = dy * a[2] - a[1] * dz;
    let s1 = a[0] * dz - a[2] * xf;
    let s2 = st(a[1] * xf - dy * a[0]);
    let inv = ld(st(1.0 / ld(l2)));
    out[0] = st((s0 * b[3] + ld(out[0])) * inv);
    out[1] = st((s1 * b[3] + ld(out[1])) * inv);
    out[2] = st((ld(s2) * b[3] + ld(out[2])) * inv);
    Some((*dir, out))
}

/// `0xb2d80` (`edx` `a`, `ecx` `b`, `esi` `c`, `edi` the point): where
/// the three planes meet; `None` when their determinant is under `1e-4`.
pub fn corner(a: [f32; 4], b: [f32; 4], c: [f32; 4]) -> Option<[f32; 3]> {
    let (a, b, c) = (a.map(ld), b.map(ld), c.map(ld));
    let c0 = b[2] * a[1] - a[2] * b[1];
    let c1 = a[2] * b[0] - a[0] * b[2];
    let c2 = a[0] * b[1] - b[0] * a[1];
    let det = (c1 * c[1] + c2 * c[2]) + c0 * c[0];
    if det.abs() < TINY {
        return None;
    }
    let u0 = c[2] * b[1] - c[1] * b[2];
    let u1 = b[2] * c[0] - c[2] * b[0];
    let u2 = st(c[1] * b[0] - c[0] * b[1]);
    let mut out = [st(u0 * a[3]), st(u1 * a[3]), st(ld(u2) * a[3])];
    let v0 = a[2] * c[1] - c[2] * a[1];
    let v1 = c[2] * a[0] - a[2] * c[0];
    let v2 = st(c[0] * a[1] - c[1] * a[0]);
    out[0] = st(v0 * b[3] + ld(out[0]));
    out[1] = st(v1 * b[3] + ld(out[1]));
    out[2] = st(ld(v2) * b[3] + ld(out[2]));
    let w0 = b[2] * a[1] - a[2] * b[1];
    let w1 = a[2] * b[0] - a[0] * b[2];
    let w2 = st(a[0] * b[1] - b[0] * a[1]);
    let inv = ld(st(1.0 / det));
    out[0] = st((w0 * c[3] + ld(out[0])) * inv);
    out[1] = st((w1 * c[3] + ld(out[1])) * inv);
    out[2] = st((ld(w2) * c[3] + ld(out[2])) * inv);
    Some(out)
}

/// `0x170980` (`eax` the direction, `edx` the vector, `ecx` the out):
/// `v` onto `dir`, the scale kept in the register.
pub fn along(dir: [f32; 3], v: [f32; 3]) -> [f32; 3] {
    let (d, v) = (dir.map(ld), v.map(ld));
    let k = ((v[2] * d[2] + v[1] * d[1]) + v[0] * d[0]) / ((d[0] * d[0] + d[1] * d[1]) + d[2] * d[2]);
    [st(k * d[0]), st(k * d[1]), st(k * d[2])]
}

/// `0x1709d0` (`eax` the direction, `ecx` the line's point, `edx` the
/// out; stack: the point): `p` onto the line; the scale is stored once.
pub fn onto_line(dir: [f32; 3], at: [f32; 3], p: [f32; 3]) -> [f32; 3] {
    let (d, a, q) = (dir.map(ld), at.map(ld), p.map(ld));
    let w = [q[0] - a[0], q[1] - a[1], q[2] - a[2]];
    let num = (w[2] * d[2] + w[1] * d[1]) + w[0] * d[0];
    let k = ld(st(num / ((d[0] * d[0] + d[1] * d[1]) + d[2] * d[2])));
    [st(k * d[0] + a[0]), st(k * d[1] + a[1]), st(k * d[2] + a[2])]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Plane;

    #[test]
    fn a_free_move_leaves_no_record() {
        let mut w = Plane::ground(0.0);
        let c = collide(&mut w, 0, [0.0, 0.0, 2.0], [0.1, 0.0, 0.0], 0.0, 0.2, 16);
        assert!(c.records.is_empty());
        assert_eq!(c.position, [0.1, 0.0, 2.0]);
        assert_eq!(c.velocity, [0.1, 0.0, 0.0]);
    }

    #[test]
    fn a_fall_onto_the_ground_stops_on_it_and_keeps_the_slide() {
        let mut w = Plane::ground(0.0);
        let c = collide(&mut w, 0, [0.0, 0.0, 0.25], [0.1, 0.0, -0.1], 0.0, 0.2, 16);
        assert!(!c.records.is_empty());
        assert!((c.position[2] - 0.2).abs() < 1e-5, "{:?}", c.position);
        assert!(c.position[0] > 0.0);
        assert_eq!(c.velocity[2], 0.0);
        assert!((c.velocity[0] - 0.1).abs() < 1e-6);
    }

    #[test]
    fn two_planes_crease_on_their_line_and_three_meet_at_a_point() {
        let mut dir = [0.0; 3];
        let (d, at) = crease([0.0, 0.0, 1.0, 0.0], [1.0, 0.0, 0.0, 2.0], &mut dir).expect("crease");
        assert_eq!(d.map(f32::abs), [0.0, 1.0, 0.0]);
        assert_eq!((at[0], at[2]), (2.0, 0.0));
        assert!(crease([0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 1.0, 1.0], &mut dir).is_none());
        let p = corner([1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 2.0], [0.0, 0.0, 1.0, 3.0]).expect("corner");
        assert_eq!(p, [1.0, 2.0, 3.0]);
    }
}
