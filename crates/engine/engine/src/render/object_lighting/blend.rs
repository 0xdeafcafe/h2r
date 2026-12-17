//! The blend `0x0003dfe0` runs on a sampled, lit record: how fast the
//! root moves decides the step, and the record's light copy `+0x1c`
//! walks that far towards the fresh sample `+0x30`
//! (docs/engine/native-render/objects/native-objects.md, "Object setup").
//!
//! | Guest | Here | Does |
//! |---|---|---|
//! | `0x000ba1d0` | [`velocity`] | the root's velocity: its rigid body's when it has one, else the body's `+0x88` |
//! | `0x001d09d0` | `rigid_velocity` | a rigid body's velocity, or zero when it sleeps |
//! | `0x00024590` | [`length`] | a vector's length on the x87 stack |
//! | `0x0003ea30` | [`distance`] | two points' distance on the x87 stack |
//! | `0x000badc0` | [`typed_body`] | an object's body when its type is in a mask, else 0 |
//! | `0x0003e5a0` | [`direction`] | a direction turned towards another by at most an angle, its length stepped |
//! | `0x00322bd8` | `acos` | the CRT's `acos` for `|x| < 1`, and ±1 |
//! | `0x00030bf0` | [`normalise`] | a vector divided by its length unless it is shorter than `[0x0045dbdc]` |
//! | `0x0003e4e0` | [`colour`] | a packed colour stepped towards another, each channel by at most a step |
//! | `0x00131bb0` | [`unpack`] | a packed colour's red, green and blue as floats |
//!
//! SSE operations run under the caller's MXCSR ([`Sse`]) and x87 ones
//! under its control word ([`X87`]); constants are read at their
//! addresses.
use super::{NONE, OBJECTS, body};
#[cfg(any(feature = "runtime-glue", test))]
use super::pack;
use crate::light_constants::{Error, Sse, X87};
#[cfg(any(feature = "runtime-glue", test))]
use crate::light_constants::Fpu;
use guest_layout::memory::GuestMemory;
#[cfg(any(feature = "runtime-glue", test))]
use x87::abi::arith_op::{ADD, MUL, SUB};
#[cfg(any(feature = "runtime-glue", test))]
use x87::abi::unary_op::{ABS, PATAN, SQRT};

/// The rigid body array's header pointer (body `+0xb4` names a record).
const RIGID_BODIES: u32 = 0x0051_e9b8;
/// A pointer to the zero vector.
const ZERO: u32 = 0x0046_87a4;
pub(super) const EPSILON: u32 = 0x0045_dbdc;
pub(super) const ONE: u32 = 0x0045_dbc0;
/// The longest length `0x0003e5a0` blends.
#[cfg(any(feature = "runtime-glue", test))]
const LONGEST: u32 = 0x0045_dc00;
/// Below this `|cos|` the directions are far enough apart to rotate.
#[cfg(any(feature = "runtime-glue", test))]
const PARALLEL: u32 = 0x0045_dc78;
#[cfg(any(feature = "runtime-glue", test))]
const INV_255: u32 = 0x0045_dbb4;

fn vec3(m: &dyn GuestMemory, a: u32) -> Result<[u32; 3], Error> {
    Ok([
        m.u32(a)?,
        m.u32(a.wrapping_add(4))?,
        m.u32(a.wrapping_add(8))?,
    ])
}

/// `fcomip` then `ja`: CF and ZF clear.
pub(super) fn above(flags: u32) -> bool {
    flags & 0x41 == 0
}

/// `0x000ba1d0(eax = object, ecx = out, push 0)`, as `0x0003e1ac` calls
/// it: the root of `object`'s parent chain (`+0x14`), then its rigid
/// body's velocity when its body `+0xb4` names one whose byte `+0x18` is
/// below its count `+0x74`, zero when the body holds still (`+0xc1` bit
/// 0); with no rigid body the body's `+0x88`. The second output is null
/// at this call, so its arms are not run.
pub(crate) fn velocity(m: &dyn GuestMemory, object: u32) -> Result<[u32; 3], Error> {
    let mut root = NONE;
    let mut next = object;
    while next != NONE {
        root = next;
        next = m.u32(body(m, next)?.wrapping_add(0x14))?;
    }
    let b = body(m, root)?;
    let rigid = m.u32(b.wrapping_add(0xb4))?;
    if rigid != NONE {
        let array = m.u32(m.u32(RIGID_BODIES)?.wrapping_add(0x44))?;
        let record = array.wrapping_add((rigid & 0xffff) * 0xa0);
        let byte = m.u8(record.wrapping_add(0x18))? as i8;
        let count = m.u32(record.wrapping_add(0x74))? as i32;
        if byte >= 0 && i32::from(byte) < count {
            if m.u8(b.wrapping_add(0xc1))? & 1 != 0 {
                return vec3(m, m.u32(ZERO)?);
            }
            return rigid_velocity(m, byte as u32, record);
        }
    }
    vec3(m, b.wrapping_add(0x88))
}

/// `0x001d09d0(eax = index, edx = record, ecx = out)`: entry `index` of
/// the record's `+0x70` (0x60 bytes each) points at a body; a sleeping
/// one (`+0x40` set) gives zero, else its motion's `+0x40..+0x4c`.
fn rigid_velocity(m: &dyn GuestMemory, index: u32, record: u32) -> Result<[u32; 3], Error> {
    let entries = m.u32(record.wrapping_add(0x70))?;
    let rigid = m.u32(
        entries
            .wrapping_add(index.wrapping_mul(0x60))
            .wrapping_add(0x40),
    )?;
    if m.u8(rigid.wrapping_add(0x40))? != 0 {
        return vec3(m, m.u32(ZERO)?);
    }
    let motion = m.u32(rigid.wrapping_add(0x3c))?;
    vec3(m, motion.wrapping_add(0x40))
}

/// `0x00024590(eax = v)`: `sqrt((x·x + y·y) + z·z)` pushed, unrounded.
#[cfg(any(feature = "runtime-glue", test))]
pub(crate) fn length(x: &mut X87, v: [u32; 3]) -> Result<(), Error> {
    x.length3(v)
}

/// `0x0003ea30(eax = a, ecx = b)`: `sqrt((dx·dx + dy·dy) + dz·dz)` of
/// `a - b`, pushed, unrounded.
#[cfg(any(feature = "runtime-glue", test))]
pub(crate) fn distance(x: &mut X87, a: [u32; 3], b: [u32; 3]) -> Result<(), Error> {
    for i in 0..3 {
        x.fld(a[i])?;
        x.arith_m(SUB, b[i])?;
    }
    x.fld_st(2)?;
    x.arith_reg(MUL, 3, 0, true)?;
    x.fld_st(1)?;
    x.arith_st(MUL, 2)?;
    x.arith_reg(ADD, 3, 0, true)?;
    x.fld_st(0)?;
    x.arith_st(MUL, 1)?;
    x.arith_reg(ADD, 3, 0, true)?;
    x.fxch(2)?;
    x.unary(SQRT)?;
    x.fstp_st(2)?;
    x.fstp_st(0)
}

/// `0x000badc0(eax = object, push mask)`: the object's header when its
/// index is below the array's count `+0x38` and its salt (word `+0`,
/// nonzero) matches the handle's top half, then its body `+8` when bit
/// `type` (header byte `+3`) of `mask` is set; else 0.
pub(crate) fn typed_body(m: &dyn GuestMemory, object: u32, mask: u32) -> Result<u32, Error> {
    let mut header = 0;
    if object != NONE {
        let array = m.u32(OBJECTS)?;
        let index = object & 0xffff;
        if (index as i32) < m.u32(array.wrapping_add(0x38))? as i32 {
            let at = m
                .u32(array.wrapping_add(0x24))?
                .wrapping_mul(index)
                .wrapping_add(m.u32(array.wrapping_add(0x44))?);
            let salt = m.u16(at)?;
            if salt != 0 && i32::from(salt as i16) == (object as i32) >> 16 {
                header = at;
            }
        }
    }
    if header != 0 && mask & 1u32 << (m.u8(header.wrapping_add(3))? & 31) != 0 {
        return Ok(m.u32(header.wrapping_add(8))?);
    }
    Ok(0)
}

/// `0x00030bf0(eax = v)`: `v` over its length, stored as
/// f32 first; a vector whose unrounded length is below `[0x0045dbdc]`
/// stays.
pub(crate) fn normalise(
    m: &dyn GuestMemory,
    sse: &mut Sse,
    control: u16,
    v: [u32; 3],
) -> Result<[u32; 3], Error> {
    let mut x = X87::new(control);
    let (length, flags) = x.normalise_length(v, m.u32(EPSILON)?)?;
    if above(flags) {
        return Ok(v);
    }
    sse.normalise3(v, length, m.u32(ONE)?)
}

/// `0x00322bd8`: `acos(st0)` in place. The CRT runs it under
/// `(control & 0x300) | 0x7f` (`0x00327f99`) and restores the caller's
/// after. `|x| < 1` is `fpatan(sqrt((1 + x)·(1 - x)), x)`; ±1 exactly is 0
/// or π. Anything else is its domain error, which `0x0003e5a0` cannot
/// reach (`|x|` is below [`PARALLEL`] there): it stops as unmodelled.
#[cfg(any(feature = "runtime-glue", test))]
fn acos(x: &mut X87) -> Result<(), Error> {
    let (code, store) = x87::abi::st_f64(&x.0, 0);
    X87::ok(code)?;
    x87::abi::store_commit(&mut x.0, store.status, false);
    let high = (store.value >> 32) as u32;
    let low = store.value as u32;
    let exponent = high & 0x7ff0_0000;
    let unmodelled = Err(Error::X87(x87::abi::status::UNMODELLED));
    if exponent == 0x7ff0_0000 {
        return unmodelled;
    }
    let caller = x.0.control;
    x.0.control = (caller & 0x300) | 0x7f;
    let r = if exponent < 0x3ff0_0000 {
        (|| {
            X87::ok(x87::abi::ld_const(&mut x.0, 0))?;
            x.arith_st(ADD, 1)?;
            X87::ok(x87::abi::ld_const(&mut x.0, 0))?;
            x.arith_st(SUB, 2)?;
            x.arith_reg(MUL, 1, 0, true)?;
            x.unary(SQRT)?;
            x.fxch(1)?;
            x.unary(PATAN)
        })()
    } else if exponent == 0x3ff0_0000 && high & 0xf_ffff == 0 && low == 0 {
        (|| {
            x.fstp_st(0)?;
            X87::ok(x87::abi::ld_const(
                &mut x.0,
                if high & 0x8000_0000 != 0 { 2 } else { 1 },
            ))
        })()
    } else {
        unmodelled
    };
    x.0.control = caller;
    r
}

/// The x87 `|v|` of `0x0003e5a0`'s second vector: `x·x` by SSE (`saved`),
/// the rest on the stack, `sqrt((y·y + z·z) + saved)` left on it.
#[cfg(any(feature = "runtime-glue", test))]
fn fresh_length(x: &mut X87, v: [u32; 3], saved: u32) -> Result<(), Error> {
    x.fld(v[2])?;
    x.fld(v[1])?;
    x.fld_st(0)?;
    x.arith_st(MUL, 1)?;
    x.fld_st(2)?;
    x.arith_st(MUL, 3)?;
    x.arith_reg(ADD, 1, 0, true)?;
    x.arith_m(ADD, saved)?;
    x.unary(SQRT)?;
    x.fstp_st(2)?;
    x.fstp_st(0)
}

/// `0x0003e5a0(esi = current, eax = target, push step)`: both lengths
/// clamped to `[0x0045dbdc]..[0x0045dc00]`. Directions apart by more than
/// `acos([0x0045dc78])` turn `current` about their cross product by at
/// most `step` times the angle between them; its length moves by at most
/// `step` towards the target's. Near-parallel or near-zero ones step each
/// component by at most `step` instead.
#[cfg(any(feature = "runtime-glue", test))]
pub(crate) fn direction(
    m: &mut dyn GuestMemory,
    sse: &mut Sse,
    control: u16,
    current: u32,
    target: u32,
    step: u32,
) -> Result<(), Error> {
    let s = &mut *sse;
    let eps = m.u32(EPSILON)?;
    let longest = m.u32(LONGEST)?;
    let a = vec3(m, current)?;
    let b = vec3(m, target)?;
    let mut x = X87::new(control);
    length(&mut x, a)?;
    let len_a = x.fstp_m32()?;
    x.fld(len_a)?;
    x.fld(eps)?;
    let short = above(x.fcomip(1)?);
    x.fstp_st(0)?;
    let la = if short {
        eps
    } else if s.above(len_a, longest)? {
        longest
    } else {
        len_a
    };
    let saved = s.mul(b[0], b[0])?;
    fresh_length(&mut x, b, saved)?;
    x.fld(eps)?;
    let short = above(x.fcomip(1)?);
    x.fstp_st(0)?;
    let lb = if short {
        eps
    } else {
        fresh_length(&mut x, b, saved)?;
        x.fld(longest)?;
        x.fxch(1)?;
        let long = above(x.fcomip(1)?);
        x.fstp_st(0)?;
        if long {
            longest
        } else {
            fresh_length(&mut x, b, saved)?;
            x.fstp_m32()?
        }
    };
    // 0x0003e68c: both unit vectors and their dot product.
    let one = m.u32(ONE)?;
    let ia = s.div(one, la)?;
    let ib = s.div(one, lb)?;
    let bz = s.mul(b[2], ib)?;
    let ax = s.mul(a[0], ia)?;
    let ay = s.mul(ia, a[1])?;
    let az = s.mul(ia, a[2])?;
    let by = s.mul(b[1], ib)?;
    let bx = s.mul(b[0], ib)?;
    let zz = s.mul(bz, az)?;
    let yy = s.mul(by, ay)?;
    let dot = s.add(zz, yy)?;
    let xx = s.mul(bx, ax)?;
    let dot = s.add(dot, xx)?;
    x.fld(dot)?;
    x.unary(ABS)?;
    x.fld(m.u32(PARALLEL)?)?;
    let apart = above(x.fcomip(1)?);
    x.fstp_st(0)?;
    if !apart || !s.above(la, eps)? || !s.above(lb, eps)? {
        // 0x0003e92e: each component by at most the step.
        let lo = s.sub(0, step)?;
        let d = s.sub(b[0], a[0])?;
        let d = s.clamp(d, lo, step)?;
        m.set_u32(current, s.add(d, a[0])?)?;
        for i in 1..3 {
            let at = current.wrapping_add(4 * i as u32);
            let c = m.u32(at)?;
            let d = s.sub(b[i], c)?;
            let d = s.clamp(d, lo, step)?;
            m.set_u32(at, s.add(c, d)?)?;
        }
        return Ok(());
    }
    // 0x0003e742: `step` times the angle, about `a × b` normalised.
    x.fld(dot)?;
    acos(&mut x)?;
    let t = s.mul(by, az)?;
    let u = s.mul(bz, ay)?;
    let cx = s.sub(u, t)?;
    x.fmul_m(step)?;
    let t = s.mul(az, bx)?;
    let theta = x.fstp_m32()?;
    let u = s.mul(bz, ax)?;
    let v = s.mul(by, ax)?;
    let w = s.mul(ay, bx)?;
    let cy = s.sub(t, u)?;
    let cz = s.sub(v, w)?;
    let [cx, cy, cz] = normalise(m, s, control, [cx, cy, cz])?;
    // 0x0003e7bf: Rodrigues' rotation of a about c by theta.
    x.fld(theta)?;
    x.fsin()?;
    let k = s.mul(cz, az)?;
    let t = s.mul(cy, ay)?;
    let k = s.add(k, t)?;
    let t = s.mul(cx, ax)?;
    let k = s.add(k, t)?;
    let zx = s.mul(cz, ax)?;
    let sin = x.fstp_m32()?;
    x.fld(theta)?;
    x.fcos()?;
    let cos = x.fstp_m32()?;
    let t = s.sub(one, cos)?;
    let k = s.mul(k, t)?;
    let t = s.mul(az, cx)?;
    let t1 = s.sub(t, zx)?;
    let t = s.mul(cy, ax)?;
    let u = s.mul(ay, cx)?;
    let t2 = s.sub(t, u)?;
    let w = s.mul(k, cx)?;
    let t = s.mul(cos, ax)?;
    let w = s.add(w, t)?;
    let t = s.mul(cz, ay)?;
    let u = s.mul(cy, az)?;
    let t = s.sub(t, u)?;
    let t = s.mul(t, sin)?;
    let rx = s.sub(w, t)?;
    let y = s.mul(cy, k)?;
    let z = s.mul(cz, k)?;
    let t = s.mul(ay, cos)?;
    let y = s.add(y, t)?;
    let t = s.mul(az, cos)?;
    let z = s.add(z, t)?;
    let t2 = s.mul(t2, sin)?;
    let t1 = s.mul(t1, sin)?;
    let rz = s.sub(z, t2)?;
    let d = s.sub(lb, la)?;
    let ry = s.sub(y, t1)?;
    let lo = s.sub(0, step)?;
    let d = s.clamp(d, lo, step)?;
    let len = s.add(d, la)?;
    let out = [s.mul(len, rx)?, s.mul(ry, len)?, s.mul(rz, len)?];
    for (i, w) in out.into_iter().enumerate() {
        m.set_u32(current.wrapping_add(4 * i as u32), w)?;
    }
    Ok(())
}

/// `0x00131bb0(ecx = c, eax = out)`: bits 16..23, 8..15 and 0..7 each
/// `fild`'d, times `[0x0045dbb4]`, stored as f32. Its `jge` around adding
/// `[0x0045dbb8]` never falls through for a byte.
#[cfg(any(feature = "runtime-glue", test))]
pub(crate) fn unpack(m: &dyn GuestMemory, control: u16, c: u32) -> Result<[u32; 3], Error> {
    let scale = m.u32(INV_255)?;
    let mut out = [0; 3];
    for (lane, shift) in out.iter_mut().zip([16, 8, 0]) {
        let mut x = X87::new(control);
        x.fild(((c >> shift) & 0xff) as i32)?;
        x.fmul_m(scale)?;
        *lane = x.fstp_m32()?;
    }
    Ok(out)
}

/// `0x0003e4e0(esi = current, push target, xmm2 = step)`: each channel of
/// the packed colour at `current` moved towards the target's by at most
/// `step`, packed back by `0x00131ed0`.
#[cfg(any(feature = "runtime-glue", test))]
pub(crate) fn colour(
    m: &mut dyn GuestMemory,
    sse: &mut Sse,
    fpu: Fpu,
    current: u32,
    target: u32,
    step: u32,
) -> Result<(), Error> {
    let a = unpack(m, fpu.x87_control, m.u32(current)?)?;
    let b = unpack(m, fpu.x87_control, m.u32(target)?)?;
    let lo = sse.sub(0, step)?;
    let mut out = [0; 3];
    for i in 0..3 {
        let d = sse.sub(b[i], a[i])?;
        let d = sse.clamp(d, lo, step)?;
        out[i] = sse.add(d, a[i])?;
    }
    let packed = pack(m, out, fpu)?;
    m.set_u32(current, packed)?;
    Ok(())
}

#[cfg(test)]
mod tests;
