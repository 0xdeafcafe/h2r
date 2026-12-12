//! `0x002de1b0`, the capsule's ray cast (Havok's vtable `0x00455458`,
//! Halo's pill `0x00455500`, `phmo` shape type 1): radius `+0x0c`, the
//! axis from `+0x10` to `+0x20`. SSE runs through [`Fp`] under the guest's
//! MXCSR, the x87 on [`X87`] under the guest's control word, in retail's
//! operand order; the helpers it calls (`0x002ddfc0`, `0x002dddf0`,
//! `0x001c58f0`) are inlined, the end cap is [`sphere_ray`].
use super::shapes::{dot3, lerp, sphere_ray};
use super::{Hit, data, rd, vec4};
use crate::glue::Memory;
use sim_collision::{Bail, data_bail, layout};
use sim_core::det::{self, Fp, St, X87};
use std::cmp::Ordering::{Equal, Greater, Less};

/// `FLT_EPSILON`: a shorter axis (squared) is a sphere.
const EPSILON: u32 = 0x0041_240c;
/// `0x002dddf0`'s parallel tolerance, `2^-20`.
const PARALLEL: u32 = 0x0045_dd4c;
/// The object-property map `0x002d7240` looks the stack sphere up in.
const PROPERTY_MAP: u32 = 0x0048_011c;
/// `3.0` and `0.5`, the Newton step's immediates.
const THREE: u32 = 0x4040_0000;
const HALF: u32 = 0x3f00_0000;

/// `rsqrtss` and one Newton step, `0.5 r (3 - x r^2)`, in scalar SSE.
fn inverse_root(fp: &mut Fp, x: u32) -> u32 {
    let r = det::rsqrt(x);
    let y = fp.mul(x, r);
    let y = fp.mul(y, r);
    let three = fp.sub(THREE, y);
    let half = fp.mul(HALF, r);
    fp.mul(half, three)
}

/// The capsule's stack sphere sits `0xa0` below the 16-aligned frame of
/// `0x002de1b0`; `entry_esp` is its ESP at its first instruction.
pub fn sphere_key(entry_esp: u32) -> u32 {
    (entry_esp.wrapping_sub(4) & !0xf).wrapping_sub(0xa0)
}

/// `0x002de1b0` (out, input, hit; `ret 0xc`) without the stack sphere's
/// address: [`capsule_cast_keyed`] with no key.
pub fn capsule_cast(
    g: &impl Memory,
    fp: &mut Fp,
    fpu: &X87,
    shape: u32,
    input: u32,
    _fraction: u32,
) -> Result<Option<Hit>, Bail> {
    capsule_cast_keyed(g, fp, fpu, shape, input, None)
}

/// `0x002de1b0`. `0x002ddfc0` clamps the start's closest point on the axis
/// and a start within the radius of it misses. `0x002dddf0` takes the
/// closest points of the ray's and the axis's lines: the ray's parameter
/// `s` (0 when the lines are near parallel) and their distance squared,
/// over `r^2` a miss. The cylinder entry is `s' = s - sqrt(r^2 - dist^2) /
/// |d_perp|` (`d_perp` the ray's direction off the unit axis, by
/// `rsqrtss`); over one a miss. When `s'` is not negative and its point
/// projects strictly inside the axis, the hit is the point's offset from
/// the axis (normalised by `rsqrtss`), key `-1` and `s'`. Otherwise the ray
/// is cast at the end sphere (by the projection's sign), unless the start
/// is outside the infinite cylinder's radius of its axis point and `s'` is
/// negative. The hit's earlier fraction is never read.
///
/// The stack sphere's destructor (`0x000dc370`) runs `0x002d7240` when its
/// uninitialised `+4` word has bit 15 set (the low half of a `mulps` lane
/// left there): a lookup of the sphere's address (`sphere`, see
/// [`sphere_key`]) in the property map `[0x0048011c]`, which frees the
/// entry it finds. A found entry, or an unknown key with a non-empty map,
/// is refused.
pub fn capsule_cast_keyed(
    g: &impl Memory,
    fp: &mut Fp,
    fpu: &X87,
    shape: u32,
    input: u32,
    sphere: Option<u32>,
) -> Result<Option<Hit>, Bail> {
    use std::cmp::Ordering;
    let ld = |v: u32| fpu.load32(v);
    // `fcom`; `test ah, 1`: C0 on less and unordered.
    let c0 = |o: Option<Ordering>| !matches!(o, Some(Greater | Equal));
    let a = vec4(g, shape.wrapping_add(0x10))?;
    let b = vec4(g, shape.wrapping_add(0x20))?;
    let from = vec4(g, input)?;
    let zero = rd(g, layout::ZERO)?;

    // `0x002ddfc0` (from, a, b, out): the closest point of the segment.
    let ab = fp.sub4(b, a);
    let ap = fp.sub4(a, from);
    let s = dot3(fp, ab, ap);
    let neg = fpu.neg(ld(s));
    let ns = fpu.store32(neg);
    let abab = dot3(fp, ab, ab);
    let closest = if matches!(fpu.compare(neg, ld(zero), false), Some(Less | Equal)) {
        a
    } else if !c0(fpu.compare(ld(ns), ld(abab), false)) {
        b
    } else {
        let t = fpu.store32(fpu.div(ld(ns), ld(abab)));
        let step = fp.mul4([t; 4], ab);
        fp.add4(a, step)
    };
    let off = fp.sub4(from, closest);
    let gap = dot3(fp, off, off);
    let gap = fp.sqrt(gap);
    let radius = rd(g, shape.wrapping_add(0x0c))?;
    // `test ah, 5; jnp`: inside when below.
    if fpu.compare(ld(gap), ld(radius), false) == Some(Less) {
        return Ok(None);
    }

    let to = vec4(g, input.wrapping_add(0x10))?;
    let axis_d = fp.sub4(b, a);
    let d = fp.sub4(to, from);

    // `0x002dddf0` (from, d, a, axis_d, out dist^2, out s, out u, out p1,
    // out p2): the lines' closest points.
    let w = fp.sub4(a, from);
    let bd = dot3(fp, d, axis_d);
    let dw = dot3(fp, d, w);
    let ew = dot3(fp, axis_d, w);
    let aa = dot3(fp, d, d);
    let cc = dot3(fp, axis_d, axis_d);
    let ca = fpu.mul(ld(cc), ld(aa));
    let bb = fpu.mul(ld(bd), ld(bd));
    let bb32 = fpu.store32(bb);
    let den = fpu.sub(ca, bb);
    let den32 = fpu.store32(den);
    let scale = fpu.mul(fpu.add(fpu.abs(ca), ld(bb32)), ld(rd(g, PARALLEL)?));
    let s = if fpu.compare(scale, fpu.abs(den), false) == Some(Less) {
        let num = fpu.sub(fpu.mul(ld(cc), ld(dw)), fpu.mul(ld(ew), ld(bd)));
        fpu.store32(fpu.div(num, ld(den32)))
    } else {
        0
    };
    let u = fpu.div(fpu.sub(fpu.mul(ld(bd), ld(s)), ld(ew)), ld(cc));
    let u = fpu.store32(u);
    let p1 = {
        let step = fp.mul4([s; 4], d);
        fp.add4(from, step)
    };
    let p2 = {
        let step = fp.mul4([u; 4], axis_d);
        fp.add4(a, step)
    };
    let between = fp.sub4(p1, p2);
    let dist2 = dot3(fp, between, between);
    let dist2 = fpu.store32(ld(dist2));

    let r = ld(radius);
    // `fcompp; test ah, 0x41; je`: the lines pass farther apart than `r`.
    if fpu.compare(ld(dist2), fpu.mul(r, r), false) == Some(Greater) {
        return Ok(None);
    }

    // The unit axis, or none for an axis shorter than `FLT_EPSILON`.
    let length2 = dot3(fp, axis_d, axis_d);
    let (length, axis): (St, [u32; 4]) = if fpu.compare(ld(length2), ld(rd(g, EPSILON)?), false) == Some(Greater) {
        let inverse = inverse_root(fp, length2);
        let length = fp.mul(length2, inverse);
        (ld(length), fp.mul4([inverse; 4], axis_d))
    } else {
        (ld(zero), [0; 4])
    };

    // The cylinder's entry.
    let along = dot3(fp, d, axis);
    let along = fpu.store32(fpu.neg(ld(along)));
    let rr = fpu.mul(ld(radius), ld(radius));
    let back = fp.mul4([along; 4], axis);
    let across = fp.add4(d, back);
    let reach = fpu.sqrt(fpu.sub(rr, ld(dist2)));
    let across2 = dot3(fp, across, across);
    let inverse = inverse_root(fp, across2);
    let h = fpu.mul(reach, ld(inverse));
    let entry = fpu.store32(fpu.sub(ld(s), h));
    if fpu.compare(ld(entry), ld(rd(g, data::ONE)?), false) == Some(Greater) {
        return Ok(None);
    }

    let ones = vec4(g, data::ONES)?;
    let base = dot3(fp, a, axis);
    let point = lerp(fp, ones, entry, from, to);
    let height = dot3(fp, point, axis);
    let height = fpu.store32(fpu.sub(ld(height), ld(base)));
    let side = !c0(fpu.compare(ld(entry), ld(zero), false))
        && fpu.compare(ld(height), ld(zero), false) == Some(Greater)
        && fpu.compare(ld(height), length, false) == Some(Less);
    if side {
        // `0x001c58f0` splats the fraction along the axis.
        let f = fpu.store32(fpu.div(ld(height), length));
        let foot = lerp(fp, ones, f, a, b);
        let n = fp.sub4(point, foot);
        let n2 = dot3(fp, n, n);
        let scale = inverse_root(fp, n2);
        let normal = fp.mul4([scale; 4], n);
        return Ok(Some(Hit { normal, key: u32::MAX, fraction: entry }));
    }

    // An end cap.
    let start = dot3(fp, from, axis);
    let f = fpu.store32(fpu.div(fpu.sub(ld(start), ld(base)), length));
    let rest = fp.sub4(ones, [f; 4]);
    let far = fp.mul4([f; 4], b);
    let near = fp.mul4(rest, a);
    let foot = fp.add4(near, far);
    let off = fp.sub4(from, foot);
    let m = fp.mul4(off, off);
    let partial = fp.add(m[1], m[0]);
    let gap = fp.add(m[2], partial);
    let gap = fp.sqrt(gap);
    // `test ah, 0x41; jne`: on to the cap when within or unordered.
    if fpu.compare(ld(gap), ld(radius), false) == Some(Greater)
        && fpu.compare(ld(entry), ld(zero), false) == Some(Less)
    {
        return Ok(None);
    }
    // `test ah, 0x41; jp`: the far cap above zero or unordered.
    let centre = if matches!(fpu.compare(ld(height), ld(zero), false), Some(Greater) | None) { b } else { a };
    let rel_from = fp.sub4(from, centre);
    let rel_to = fp.sub4(to, centre);
    let hit = sphere_ray(g, fp, fpu, radius, rel_from, rel_to)?;
    // The destructor's flag word is lane 1 of the gap's `movaps`: `m[2]`.
    if m[2] & 0x8000 != 0 {
        property_lookup(g, sphere)?;
    }
    Ok(hit)
}

/// `0x002d7180` from `0x002d7240` with value 0: find the sphere in the map
/// `[[0x0048011c] + 8]` (`0x002d9370`: keys at `+0`, mask `+8`, count
/// `+4`); a found entry would be freed, which is refused.
fn property_lookup(g: &impl Memory, sphere: Option<u32>) -> Result<(), Bail> {
    let map = rd(g, PROPERTY_MAP)?.wrapping_add(8);
    let keys = rd(g, map)?;
    let count = rd(g, map.wrapping_add(4))?;
    let mask = rd(g, map.wrapping_add(8))?;
    let Some(key) = sphere else {
        if count == 0 {
            return Ok(());
        }
        return Err(data_bail(
            "capsule_cast 0x002de1b0",
            format_args!("the stack sphere's destructor looks it up in the property map at {map:#010x} ({count} entries) without its address"),
        ));
    };
    let mut at = ((key >> 4).wrapping_mul(0x9e37_79b1)) & mask;
    for _ in 0..=mask {
        match rd(g, keys.wrapping_add(at.wrapping_mul(4)))? {
            0 => return Ok(()),
            k if k == key => {
                return Err(data_bail(
                    "capsule_cast 0x002de1b0",
                    format_args!("the stack sphere {key:#010x} has an entry in the property map at {map:#010x}, which its destructor frees"),
                ));
            }
            _ => at = at.wrapping_add(1) & mask,
        }
    }
    Err(data_bail("capsule_cast 0x002de1b0", format_args!("the property map at {map:#010x} is full: the lookup never ends")))
}
