//! SH lighting at a world position from the active lightmap's probes:
//! `0x00022cf0` and its callees `0x00022750` (a lerp of `order²` words)
//! and `0x00022c30` (the position's parameter between two probes).
//!
//! A probe is `0xdc` bytes: `+0` the position, `+0x0c`/`+0x30`/`+0x54`
//! the red, green and blue coefficients, `+0xa4` a direction
//! (docs/formats/tags/lighting.md, "Spatial lighting probes").
//!
//! | Probes | Writes |
//! |---|---|
//! | none (count `<= 0`) | `0x00146020` of a light along `(0, 0, [0x0045dbcc])`, colour `(0, 1, 0)` |
//! | `[0x005093f4]` set | nine words of each channel from `0x004b8940`/`64`/`88` |
//! | one | probe 0's channels and direction |
//! | two or more | the nearest probe, or the nearest across it, or a lerp of the two |

use super::sh::directional_light;
use super::Channel;
use crate::light_constants::constant::{MINUS_ONE, ONE};
use crate::light_constants::{Error, Sse, X87};
use guest_layout::memory::GuestMemory;
use x87::abi::arith_op::{ADD, MUL, SUB};
use x87::abi::unary_op::SQRT;

/// `[0x004e0344]`: the active lightmap; its `+0x84` the group whose
/// `+0x38` is the probe count `0x00022cf0` loops on.
const LIGHTMAP: u32 = 0x004e_0344;
const GROUP: u32 = 0x84;
const PROBE_COUNT: u32 = 0x38;
/// A byte: set, `0x00022cf0` writes the fixed coefficients at [`FIXED`].
const OVERRIDE: u32 = 0x0050_93f4;
/// Nine words each of red, green and blue.
const FIXED: [u32; 3] = [0x004b_8940, 0x004b_8964, 0x004b_8988];
const FIXED_WORDS: usize = 9;
/// The starting best squared distance of both searches.
const FAR: u32 = 0x0045_e118;
/// `0x00022c30`'s floor on the two probes' distance.
const EPSILON: u32 = 0x0045_dbdc;
/// `1.0`, pushed as an immediate at `0x00023508`.
const GREEN: u32 = 0x3f80_0000;

const STRIDE: u32 = 0xdc;
const CHANNELS: [u32; 3] = [0x0c, 0x30, 0x54];
const DIRECTION: u32 = 0xa4;
/// The port's cap on the probe count; the original loops on any.
const MAX_PROBES: i32 = 0x1_0000;

fn vec3(m: &dyn GuestMemory, at: u32) -> Result<[u32; 3], Error> {
    Ok([m.u32(at)?, m.u32(at.wrapping_add(4))?, m.u32(at.wrapping_add(8))?])
}

/// `order²` words: more than a [`Channel`] holds is refused.
fn words(order: u8) -> Result<usize, Error> {
    let n = order as usize * order as usize;
    if n > 16 {
        return Err(Error::Data);
    }
    Ok(n)
}

/// `0x00022cf0`: EDX the position, stack the probe block (`+4` the
/// array; the count is re-read at `[[0x004e0344]+0x84]+0x38`), the red,
/// green and blue outs, the order and the direction out; `ret 18h`.
/// Writes `order²` words of each channel and the three direction words,
/// except where the table above says otherwise.
#[allow(clippy::too_many_arguments)]
pub(super) fn sample(
    m: &dyn GuestMemory, sse: &mut Sse, control: u16, position: [u32; 3], probes: u32, order: u8,
    r: &mut Channel, g: &mut Channel, b: &mut Channel, vector: &mut [u32; 3],
) -> Result<(), Error> {
    let group = m.u32(m.u32(LIGHTMAP)?.wrapping_add(GROUP))?;
    let count = m.u32(group.wrapping_add(PROBE_COUNT))? as i32;
    if count <= 0 {
        // 0x000234ef: a light from below, green only.
        let dir = [0, 0, m.u32(MINUS_ONE)?];
        return directional_light(m, sse, control, order as u32, dir, [0, GREEN, 0], r, Some(g), Some(b));
    }
    if m.u8(OVERRIDE)? != 0 {
        // 0x000234b6: nine words whatever the order; the direction is left.
        for (out, at) in [&mut *r, &mut *g, &mut *b].into_iter().zip(FIXED) {
            for (i, w) in out.iter_mut().enumerate().take(FIXED_WORDS) {
                *w = m.u32(at + 4 * i as u32)?;
            }
        }
        return Ok(());
    }
    let array = m.u32(probes.wrapping_add(4))?;
    if count == 1 {
        return copy(m, array, order, r, g, b, vector);
    }
    if count > MAX_PROBES {
        return Err(Error::Data);
    }
    let probe = |i: i32| array.wrapping_add((i as u32).wrapping_mul(STRIDE));
    let far = m.u32(FAR)?;

    // 0x00022d98..0x00022f6b: the nearest probe, the first on a tie.
    let mut best = far;
    let mut nearest = 0i32;
    for k in 0..count {
        let p = vec3(m, probe(k))?;
        let dx = sse.sub(position[0], p[0])?;
        let dy = sse.sub(position[1], p[1])?;
        let dz = sse.sub(position[2], p[2])?;
        let xx = sse.mul(dx, dx)?;
        let zz = sse.mul(dz, dz)?;
        let d = sse.add(zz, xx)?;
        let yy = sse.mul(dy, dy)?;
        let d = sse.add(d, yy)?;
        if sse.above(best, d)? {
            best = d;
            nearest = k;
        }
    }

    // 0x00022f6f..0x000232da: the nearest of the others whose offset
    // from the position does not point the way the nearest's does.
    let near = probe(nearest);
    let n = vec3(m, near)?;
    let nz = sse.sub(position[2], n[2])?;
    let nx = sse.sub(position[0], n[0])?;
    let ny = sse.sub(position[1], n[1])?;
    let mut best = far;
    let mut second = -1i32;
    for k in 0..count {
        if k == nearest {
            continue;
        }
        let p = vec3(m, probe(k))?;
        let dy = sse.sub(position[1], p[1])?;
        let dz = sse.sub(position[2], p[2])?;
        let dx = sse.sub(position[0], p[0])?;
        let yn = sse.mul(dy, ny)?;
        let zn = sse.mul(dz, nz)?;
        let dot = sse.add(zn, yn)?;
        let xn = sse.mul(nx, dx)?;
        let dot = sse.add(dot, xn)?;
        if sse.below(0, dot)? {
            continue;
        }
        let yy = sse.mul(dy, dy)?;
        let zz = sse.mul(dz, dz)?;
        let xx = sse.mul(dx, dx)?;
        let d = sse.add(zz, yy)?;
        let d = sse.add(d, xx)?;
        if sse.above(best, d)? {
            best = d;
            second = k;
        }
    }

    // 0x000232e4: `je` on the ZF of `add esi, ecx`, a wrapped zero address.
    if second == -1 || probe(second) == 0 {
        return copy(m, near, order, r, g, b, vector);
    }
    let far_probe = probe(second);
    let t = parameter(m, sse, control, near, far_probe, position)?;
    if !sse.below(0, t)? {
        return copy(m, near, order, r, g, b, vector);
    }
    if !sse.below(t, m.u32(ONE)?)? {
        return copy(m, far_probe, order, r, g, b, vector);
    }

    // 0x000233f6: each channel and the direction from the nearest
    // towards the second by t.
    let n_words = words(order)?;
    for (out, at) in [&mut *r, &mut *g, &mut *b].into_iter().zip(CHANNELS) {
        lerp(m, sse, n_words, near.wrapping_add(at), far_probe.wrapping_add(at), t, out)?;
    }
    let a = vec3(m, near.wrapping_add(DIRECTION))?;
    let z = vec3(m, far_probe.wrapping_add(DIRECTION))?;
    for ((w, a), z) in vector.iter_mut().zip(a).zip(z) {
        let v = sse.sub(z, a)?;
        let v = sse.mul(v, t)?;
        *w = sse.add(v, a)?;
    }
    Ok(())
}

/// `0x00022d26`, `0x0002330c`, `0x00023386`: `order²` words of each
/// channel and the direction of the probe at `at`, as word copies.
fn copy(
    m: &dyn GuestMemory, at: u32, order: u8, r: &mut Channel, g: &mut Channel, b: &mut Channel,
    vector: &mut [u32; 3],
) -> Result<(), Error> {
    let n = words(order)?;
    for (out, off) in [r, g, b].into_iter().zip(CHANNELS) {
        let from = at.wrapping_add(off);
        for (i, w) in out.iter_mut().enumerate().take(n) {
            *w = m.u32(from.wrapping_add(4 * i as u32))?;
        }
    }
    *vector = vec3(m, at.wrapping_add(DIRECTION))?;
    Ok(())
}

/// `0x00022750`: EAX the order, ECX `b`, stack `a` then the out, XMM0
/// `t`; `out[i] = (b[i] - a[i]) * t + a[i]` for `order²` words, unrolled
/// by four with the same per-word operations; `ret 8`.
fn lerp(m: &dyn GuestMemory, sse: &mut Sse, n: usize, a: u32, b: u32, t: u32, out: &mut Channel) -> Result<(), Error> {
    for (i, w) in out.iter_mut().enumerate().take(n) {
        let off = 4 * i as u32;
        let av = m.u32(a.wrapping_add(off))?;
        let v = sse.sub(m.u32(b.wrapping_add(off))?, av)?;
        let v = sse.mul(v, t)?;
        *w = sse.add(v, av)?;
    }
    Ok(())
}

/// `0x00022c30`: EAX the nearest probe `n`, ECX the second `s`, EDX the
/// position `p`; XMM0 out. `a = n - s` on the x87 (each stored as f32,
/// `|a|` from the unrounded z), and `0` when `|a|` is not above
/// `[0x0045dbdc]`; else `((a/|a|) . (n - p)) / |a|` in SSE.
fn parameter(m: &dyn GuestMemory, sse: &mut Sse, control: u16, n: u32, s: u32, p: [u32; 3]) -> Result<u32, Error> {
    let nv = vec3(m, n)?;
    let sv = vec3(m, s)?;
    let mut f = X87::new(control);
    f.fld(nv[0])?;
    f.arith_m(SUB, sv[0])?;
    let e0 = sse.sub(nv[0], p[0])?;
    let ax = f.fstp_m32()?;
    let e1 = sse.sub(nv[1], p[1])?;
    f.fld(nv[1])?;
    let e2 = sse.sub(nv[2], p[2])?;
    f.arith_m(SUB, sv[1])?;
    let ay = f.fstp_m32()?;
    f.fld(nv[2])?;
    f.arith_m(SUB, sv[2])?;
    let az = f.fst_m32()?;
    f.arith_m(MUL, az)?;
    f.fld(ay)?;
    f.arith_m(MUL, ay)?;
    f.arith_reg(ADD, 1, 0, true)?;
    f.fld(ax)?;
    f.arith_m(MUL, ax)?;
    f.arith_reg(ADD, 1, 0, true)?;
    f.unary(SQRT)?;
    let length = f.fstp_m32()?;
    f.fld(m.u32(EPSILON)?)?;
    f.fld(length)?;
    let flags = f.fcomip(1)?;
    f.fstp_st(0)?;
    // jbe: CF or ZF (unordered sets both).
    if flags & 0x41 != 0 {
        return Ok(0);
    }
    let inv = sse.div(m.u32(ONE)?, length)?;
    let z = sse.mul(az, inv)?;
    let z = sse.mul(z, e2)?;
    let y = sse.mul(ay, inv)?;
    let x = sse.mul(ax, inv)?;
    let y = sse.mul(y, e1)?;
    let d = sse.add(z, y)?;
    let x = sse.mul(x, e0)?;
    let d = sse.add(d, x)?;
    sse.mul(d, inv)
}
