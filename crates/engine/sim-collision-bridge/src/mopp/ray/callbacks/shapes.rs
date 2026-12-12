//! The convex primitives' ray casts (`vt[+0x20]`: out, input, hit;
//! `ret 0xc`): the sphere `0x002deda0`, the box `0x002fe550` and the
//! triangle `0x002fcc80`. Each is Havok's class, which Halo's `phmo`
//! shapes subclass (`0x001ea9c0` builds them); the subclass changes only
//! the destructor. SSE runs through [`Fp`] under the guest's MXCSR, the x87
//! on [`X87`] under the guest's control word, in retail's operand order.
use super::{Hit, data, rd, vec4};
use crate::glue::Memory;
use sim_collision::{Bail, data_bail, layout};
use sim_core::det::{self, Fp, X87};
use std::cmp::Ordering::{self, Equal, Greater, Less};

/// `mulps` then `addss` the shuffled lanes: `m2 + (m1 + m0)`.
pub(super) fn dot3(fp: &mut Fp, a: [u32; 4], b: [u32; 4]) -> u32 {
    let m = fp.mul4(a, b);
    let s = fp.add(m[1], m[0]);
    fp.add(m[2], s)
}

/// `(1 - t) * from + t * to` as the casts interpolate: `mulps` the splat
/// by `to`, `subps` it from `[0x00412420]`, `mulps` by `from`, `addps`.
pub(super) fn lerp(fp: &mut Fp, ones: [u32; 4], t: u32, from: [u32; 4], to: [u32; 4]) -> [u32; 4] {
    let splat = [t; 4];
    let far = fp.mul4(splat, to);
    let rest = fp.sub4(ones, splat);
    let near = fp.mul4(rest, from);
    fp.add4(near, far)
}

/// `fcom`'s order as `test ah, 1`/`jne` reads it: C0 is set on less and
/// unordered.
fn c0(o: Option<Ordering>) -> bool {
    !matches!(o, Some(Greater | Equal))
}

/// `0x002deda0`: the sphere of radius `[shape+0x0c]` about the origin
/// ([`sphere_ray`] on the input's two points).
pub fn sphere_cast(g: &impl Memory, fp: &mut Fp, fpu: &X87, shape: u32, input: u32) -> Result<Option<Hit>, Bail> {
    let radius = rd(g, shape.wrapping_add(0x0c))?;
    let (from, to) = (vec4(g, input)?, vec4(g, input.wrapping_add(0x10))?);
    sphere_ray(g, fp, fpu, radius, from, to)
}

/// The body of `0x002deda0` for a sphere of `radius` about the origin and
/// the ray `from`, `to` (the capsule casts its end caps through it). With
/// `d = to - from` and `b = d.from` (SSE), a ray not heading in (`b` not
/// below `[0x0045dbd8]`) misses. When `|d|^2 r^2 * 100 < b^2` the ray's
/// closest point `p` at `t0 = -b / |d|^2` takes the root's centre (a ray
/// shorter than the radius misses); otherwise `from` does, with `b` kept
/// for the discriminant. The root `(-x - sqrt(x^2 - (|p|^2 - r^2)|d|^2) +
/// b') / |d|^2` must be below one and not negative. A hit is the point at
/// it over the radius (all four lanes), key `-1` and the root; the hit's
/// earlier fraction is not read.
pub fn sphere_ray(
    g: &impl Memory,
    fp: &mut Fp,
    fpu: &X87,
    radius: u32,
    from: [u32; 4],
    to: [u32; 4],
) -> Result<Option<Hit>, Bail> {
    let zero = rd(g, layout::ZERO)?;
    let ones = vec4(g, data::ONES)?;
    let hundred = rd(g, data::HUNDRED)?;
    let one = rd(g, data::ONE)?;
    let ld = |v: u32| fpu.load32(v);
    let r = ld(radius);
    let rr = fpu.store32(fpu.mul(r, r));
    let d = fp.sub4(to, from);
    let b = dot3(fp, d, from);
    let x_b = ld(b);
    if !c0(fpu.compare(ld(b), ld(zero), false)) {
        return Ok(None);
    }
    let bb = fpu.mul(ld(b), ld(b));
    let dd = dot3(fp, d, d);
    let scaled = fpu.mul(fpu.mul(ld(dd), ld(rr)), ld(hundred));
    // `fcompp; test ah, 5; jp`: the closest point only when strictly less.
    let (x, offset, p) = if fpu.compare(scaled, bb, false) == Some(Less) {
        if fpu.compare(ld(dd), ld(rr), false) == Some(Less) {
            return Ok(None);
        }
        let negb = fpu.neg(ld(b));
        let offset = fpu.store32(negb);
        let t0 = fpu.store32(fpu.div(negb, ld(dd)));
        (ld(zero), offset, lerp(fp, ones, t0, from, to))
    } else {
        (x_b, 0, from)
    };
    let pp = dot3(fp, p, p);
    let xx = fpu.mul(x, x);
    let q = fpu.mul(fpu.sub(ld(pp), ld(rr)), ld(dd));
    let disc = fpu.sub(xx, q);
    // `fcom; test ah, 0x41; jp`: on above or unordered.
    if matches!(fpu.compare(disc, ld(zero), false), Some(Less | Equal)) {
        return Ok(None);
    }
    let root = fpu.add(fpu.sub(fpu.neg(x), fpu.sqrt(disc)), ld(offset));
    let n = fpu.store32(root);
    if !c0(fpu.compare(root, ld(dd), false)) {
        return Ok(None);
    }
    if fpu.compare(ld(n), ld(zero), false) == Some(Less) {
        return Ok(None);
    }
    let t = fpu.div(ld(n), ld(dd));
    let fraction = fpu.store32(t);
    let t = fpu.store32(t);
    let point = lerp(fp, ones, t, from, to);
    let inverse = fpu.store32(fpu.div(ld(one), ld(radius)));
    let normal = fp.mul4([inverse; 4], point);
    Ok(Some(Hit { normal, key: u32::MAX, fraction }))
}

/// `0x002fe550`: the box of half extents `[shape+0x10]` about the origin.
/// `cmpleps` sorts each end against `h` and `-h` (IE on any NaN lane, `w`
/// too): both beyond one face, or `from` inside, miss. Then per face the
/// ray crosses, `+` faces first, `z` to `x`, the x87 takes `t = a / (a - b)`
/// from the two ends' heights `a`, `b` above the face: from outside it
/// raises the entry (from 0) to `t` when not below it and makes the normal
/// that axis's sign; from inside it lowers the exit (the hit's fraction)
/// unless it is already below `t`. An exit below the entry misses. A hit is
/// the axis normal (`w` 0), key `-1` and the entry.
pub fn box_cast(
    g: &impl Memory,
    fp: &mut Fp,
    fpu: &X87,
    shape: u32,
    input: u32,
    fraction: u32,
) -> Result<Option<Hit>, Bail> {
    let h = vec4(g, shape.wrapping_add(0x10))?;
    let signs = vec4(g, data::SIGNS)?;
    let neg = std::array::from_fn::<u32, 4, _>(|k| h[k] ^ signs[k]);
    let from = vec4(g, input)?;
    let mask = |v: [u32; 4]| (0..3).fold(0u32, |m, k| m | ((v[k] >> 31) << k));
    let from_above = mask(fp.cmple4(h, from));
    let from_below = mask(fp.cmple4(from, neg));
    let to = vec4(g, input.wrapping_add(0x10))?;
    let to_above = mask(fp.cmple4(h, to));
    let to_below = mask(fp.cmple4(to, neg));
    if from_above & to_above != 0 || from_below & to_below != 0 || from_above | from_below == 0 {
        return Ok(None);
    }
    let ld = |v: u32| fpu.load32(v);
    let (mut enter, mut exit) = (0u32, fraction);
    // `[esp+0x30]`, unwritten until an entering face.
    let mut normal = None;
    let one = rd(g, data::ONE)?;
    let neg_one = rd(g, data::NEG_ONE)?;
    for (sign, crossed, outside) in [(one, to_above | from_above, from_above), (neg_one, to_below | from_below, from_below)] {
        let s = ld(sign);
        for axis in (0..3).rev() {
            if crossed & (1 << axis) == 0 {
                continue;
            }
            let face = ld(neg[axis]);
            let a = fpu.add(fpu.mul(s, ld(from[axis])), face);
            let b = fpu.add(face, fpu.mul(s, ld(to[axis])));
            let t = fpu.div(a, fpu.sub(a, b));
            if outside & (1 << axis) != 0 {
                if !c0(fpu.compare(t, ld(enter), false)) {
                    enter = fpu.store32(t);
                    let mut n = [0; 4];
                    n[axis] = fpu.store32(s);
                    normal = Some(n);
                }
            } else if fpu.compare(ld(exit), t, false) != Some(Less) {
                exit = fpu.store32(t);
            }
            if fpu.compare(ld(exit), ld(enter), false) == Some(Less) {
                return Ok(None);
            }
        }
    }
    // A NaN crossing never enters: retail would hand on its stack garbage.
    let normal = normal.ok_or_else(|| {
        data_bail("box_cast 0x002fe550", format_args!("a hit at {enter:#010x} from no face (box {shape:#010x})"))
    })?;
    Ok(Some(Hit { normal, key: u32::MAX, fraction: enter }))
}

/// `[x, y, z, w]` as `shufps 0xc9` and `0xd2` leave it: `yzx` and `zxy`.
fn yzx(v: [u32; 4]) -> [u32; 4] {
    [v[1], v[2], v[0], v[3]]
}

fn zxy(v: [u32; 4]) -> [u32; 4] {
    [v[2], v[0], v[1], v[3]]
}

/// `a x b` as the triangle cast forms it: `a.yzx * b.zxy - a.zxy * b.yzx`.
fn cross(fp: &mut Fp, a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    let r = fp.mul4(zxy(a), yzx(b));
    let l = fp.mul4(yzx(a), zxy(b));
    fp.sub4(l, r)
}

/// `0x002fcc80`: the triangle `[shape+0x10]`, `+0x20`, `+0x30`. With
/// `n = (v1 - v0) x (v2 - v0)` (SSE), the ends' heights `s`, `e` above its
/// plane (x87, from the SSE dots) must straddle it (`s * e < 0`) or `s` be
/// zero and `e` not. `t = s / (s - e)` must be below the hit's fraction.
/// The point at `t` must lie inside each edge by `|n|^2 * [0x0045ddfc]`
/// (`-1e-4`). A hit is `n`, negated unless `s > 0` and scaled by the
/// `rsqrtss` Newton step `0.5 r (3 - |n|^2 r^2)`, key `-1` and `t`.
pub fn triangle_cast(
    g: &impl Memory,
    fp: &mut Fp,
    fpu: &X87,
    shape: u32,
    input: u32,
    fraction: u32,
) -> Result<Option<Hit>, Bail> {
    let v0 = vec4(g, shape.wrapping_add(0x10))?;
    let v2 = vec4(g, shape.wrapping_add(0x30))?;
    let v1 = vec4(g, shape.wrapping_add(0x20))?;
    let e2 = fp.sub4(v2, v0);
    let e1 = fp.sub4(v1, v0);
    let n = cross(fp, e1, e2);
    let plane = dot3(fp, v0, n);
    let from = vec4(g, input)?;
    let ds = dot3(fp, n, from);
    let to = vec4(g, input.wrapping_add(0x10))?;
    let zero = rd(g, layout::ZERO)?;
    let ld = |v: u32| fpu.load32(v);
    let s = fpu.store32(fpu.sub(ld(ds), ld(plane)));
    let de = dot3(fp, n, to);
    let e_wide = fpu.sub(ld(de), ld(plane));
    let e = fpu.store32(e_wide);
    if !c0(fpu.compare(fpu.mul(e_wide, ld(s)), ld(zero), false)) {
        // `fucompp; test ah, 0x44`: equal only.
        if fpu.compare(ld(s), ld(zero), true) != Some(Equal) || fpu.compare(ld(e), ld(zero), true) == Some(Equal) {
            return Ok(None);
        }
    }
    let t = fpu.store32(fpu.div(ld(s), fpu.sub(ld(s), ld(e))));
    if fpu.compare(ld(t), ld(fraction), false) != Some(Less) {
        return Ok(None);
    }
    let nn = dot3(fp, n, n);
    let p = lerp(fp, vec4(g, data::ONES)?, t, from, to);
    let pa = fp.sub4(v0, p);
    let pb = fp.sub4(v1, p);
    let tolerance = fpu.store32(fpu.mul(ld(nn), ld(rd(g, data::EDGE_TOLERANCE)?)));
    let pc = fp.sub4(v2, p);
    for (a, b) in [(pa, pb), (pb, pc), (pc, pa)] {
        let c = cross(fp, a, b);
        let side = dot3(fp, c, n);
        if c0(fpu.compare(ld(side), ld(tolerance), false)) {
            return Ok(None);
        }
    }
    let signs = vec4(g, data::SIGNS)?;
    // `test ah, 0x41; je`: kept only above zero.
    let n = if fpu.compare(ld(s), ld(zero), false) != Some(Greater) {
        std::array::from_fn(|k| n[k] ^ signs[k])
    } else {
        n
    };
    let len = dot3(fp, n, n);
    let r = det::rsqrt(len);
    let x = fp.mul(len, r);
    let x = fp.mul(x, r);
    let three = fp.sub(0x4040_0000, x);
    let half = fp.mul(0x3f00_0000, r);
    let scale = fp.mul(half, three);
    let normal = fp.mul4([scale; 4], n);
    Ok(Some(Hit { normal, key: u32::MAX, fraction: t }))
}
