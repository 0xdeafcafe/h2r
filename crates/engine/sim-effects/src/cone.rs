//! `0x146320`, the random direction in a cone, typed
//! (docs/engine/sim-effects/effects-parts.md, "The update's leaves"): the effect
//! update's acceleration step `0x179fb0` turns each acceleration's
//! direction by it.
//!
//! The vector at `out` takes the one at `axis`, then, unless the turn is
//! degenerate, is turned about a random axis perpendicular to it by an
//! angle drawn from `[lo, hi]`:
//!
//! ```text
//! seed = next(seed)            r = table[((seed >> 16) * 0x402) >> 16]   (0x4417f0, 12 bytes each)
//! c = axis x r                 (x87: each product and difference at 53 bits, stored as f32;
//!                               the length squared from c.z unrounded times c.z stored)
//! len = sqrt(|c|^2)            (x87; stored as f32, compared unrounded)
//! |len| below [45dbdc]: done   (out = axis)
//! n = c * (1 / len)            (SSE; done too when len is not above 0)
//! seed = next(seed)            theta = lo + (hi - lo) * (seed >> 16) * [45dc50]   (x87)
//! s, c = sin theta, cos theta  (x87 fsin, fcos of the unrounded theta, each stored as f32)
//! out = out c + n (n . out)(1 - c) - (out x n) s   (SSE, retail's operand order)
//! ```
//!
//! The x87 steps run on the recompiler's model (`x87::abi`) under the
//! game's control word ([`crate::event::CONTROL`]: 53-bit precision, round
//! to nearest), so they depend on it: the products and differences of `c`
//! and the length are rounded to 53 bits, not 24 or 64. The SSE steps run
//! through `simd` under MXCSR `0x1f80` (round to nearest, no flush), with
//! each instruction's destination as the first operand, so a NaN keeps
//! retail's payload. Retail writes the sine and cosine over its two stack
//! arguments; they are dead after its `ret 8`, and the kernel does not
//! write them.

use guest    r.unwrap_or_else(|_| logging::gap!(0, "effects: cone: the x87 model refuses the {what}; it answers 0"))layout::memory::{GuestMemory, MemFault};
use x87::abi::{self, ARITH_POP, X87Abi, arith_op, src_kind, unary_op};

use crate::event;
use crate::random::{self, Refused};

/// The table of unit vectors the perpendicular is drawn from: `0x402`
/// entries of three `f32`.
pub const VECTORS: u32 = 0x0044_17f0;
/// `0x402`, the table's size, as the draw scales to it.
const VECTOR_COUNT: u32 = 0x402;
/// The length a turn needs (`f32`).
pub const EPSILON: u32 = 0x0045_dbdc;
/// `1.0f32` and `0.0f32` in the image.
pub const ONE: u32 = 0x0045_dbc0;
pub const ZERO: u32 = 0x0045_dbd8;
/// MXCSR the game runs with.
pub const MXCSR: u32 = 0x1f80;

fn x(what: &str, r: Result<u32, Refused>) -> u32 {
    r.unwrap_or_else(|_| panic!("effects: cone: the x87 model refuses the {what}"))
}

fn step(s: &mut X87Abi, what: &str, run: impl FnOnce(&mut X87Abi) -> u32) {
    let code = run(s);
    if code & abi::status::MASK != abi::status::OK || s.status & abi::SW_ES != 0 {
        logging::gap!((), "effects: cone: the x87 model refuses the {what} ({code:#x}); the step goes on");
    }
}

fn fld(s: &mut X87Abi, v: u32) {
    step(s, "fld", |s| abi::ld_f32(s, v));
}

fn fmul(s: &mut X87Abi, v: u32) {
    step(s, "fmul", |s| abi::arith(s, arith_op::MUL, 0, src_kind::F32, u64::from(v)));
}

fn popped(s: &mut X87Abi, op: u32) {
    step(s, "pop", |s| abi::arith(s, op | ARITH_POP, 1, src_kind::ST, 0));
}

fn unary(s: &mut X87Abi, op: u32) {
    step(s, "unary", |s| abi::unary(s, op));
}

/// `fst dword` (`pop` false) or `fstp dword`.
fn store(s: &mut X87Abi, pop: bool) -> u32 {
    let (code, st) = abi::st_f32(s, 0);
    if code & abi::status::MASK != abi::status::OK {
        logging::gap!((), "effects: cone: the x87 model refuses the store ({code:#x}); the step goes on");
    }
    abi::store_commit(s, st.status, pop);
    st.value
}

/// One SSE scalar op, `dest op src`.
fn ss(op: fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>, dest: u32, src: u32) -> u32 {
    let mut m = MXCSR;
    op(&mut m, u128::from(dest), src).unwrap_or_else(|_| panic!("effects: cone: an SSE exception under MXCSR {MXCSR:#x}")) as u32
}

fn mul(a: u32, b: u32) -> u32 {
    ss(simd::mulss, a, b)
}

fn add(a: u32, b: u32) -> u32 {
    ss(simd::addss, a, b)
}

fn sub(a: u32, b: u32) -> u32 {
    ss(simd::subss, a, b)
}

/// `0x146320 (eax: out, ecx: axis, edi: the seed, lo: stack 0, hi: stack 1)`.
pub fn random_in_cone(m: &mut dyn GuestMemory, out: u32, axis: u32, seed_at: u32, lo: u32, hi: u32) -> Result<(), MemFault> {
    let at = |p: u32, i: u32| p.wrapping_add(i * 4);
    for i in 0..3 {
        let v = m.u32(at(axis, i))?;
        m.set_u32(at(out, i), v)?;
    }
    let seed = random::next(m.u32(seed_at)?);
    let index = (((seed >> 16).wrapping_mul(VECTOR_COUNT)) >> 16) as u16 as i16 as i32 as u32;
    m.set_u32(seed_at, seed)?;
    let entry = VECTORS.wrapping_add(index.wrapping_mul(12));
    let (rx, ry, rz) = (m.u32(entry)?, m.u32(entry.wrapping_add(4))?, m.u32(entry.wrapping_add(8))?);

    let mut s = event::state();
    // c.x = r.z * a.y - r.y * a.z
    fld(&mut s, rz);
    fmul(&mut s, m.u32(at(axis, 1))?);
    fld(&mut s, ry);
    fmul(&mut s, m.u32(at(axis, 2))?);
    popped(&mut s, arith_op::SUB);
    let cx = store(&mut s, true);
    // c.y = r.x * a.z - r.z * a.x
    fld(&mut s, rx);
    fmul(&mut s, m.u32(at(axis, 2))?);
    fld(&mut s, rz);
    fmul(&mut s, m.u32(axis)?);
    popped(&mut s, arith_op::SUB);
    let cy = store(&mut s, true);
    // c.z = r.y * a.x - r.x * a.y, kept on the stack.
    fld(&mut s, ry);
    fmul(&mut s, m.u32(axis)?);
    fld(&mut s, rx);
    fmul(&mut s, m.u32(at(axis, 1))?);
    popped(&mut s, arith_op::SUB);
    let cz = store(&mut s, false);
    fmul(&mut s, cz);
    fld(&mut s, cy);
    fmul(&mut s, cy);
    popped(&mut s, arith_op::ADD);
    fld(&mut s, cx);
    fmul(&mut s, cx);
    popped(&mut s, arith_op::ADD);
    unary(&mut s, unary_op::SQRT);
    let len = store(&mut s, false);
    unary(&mut s, unary_op::ABS);
    // `fld [eps]; fcomip st, st(1); fstp st(0)`, `ja`: too short to turn.
    if x("length test", random::below(&mut s, m.u32(EPSILON)?).map(u32::from)) != 0 {
        return Ok(());
    }

    // `comiss len, 0`, then the divide and scales, then `jbe`.
    let one = m.u32(ONE)?;
    let positive = f32::from_bits(len) > f32::from_bits(m.u32(ZERO)?);
    let inv = ss(simd::divss, one, len);
    let (nx, ny, nz) = (mul(cx, inv), mul(cy, inv), mul(cz, inv));
    if !positive {
        return Ok(());
    }

    let seed = random::next(seed);
    m.set_u32(seed_at, seed)?;
    step(&mut s, "fild", |s| abi::ld_int(s, i64::from(seed >> 16)));
    fmul(&mut s, m.u32(random::SCALE)?);
    let oz = m.u32(at(out, 2))?;
    fld(&mut s, hi);
    step(&mut s, "fsub", |s| abi::arith(s, arith_op::SUB, 0, src_kind::F32, u64::from(lo)));
    let oy = m.u32(at(out, 1))?;
    let t5 = mul(oy, ny);
    popped(&mut s, arith_op::MUL);
    let dot = add(mul(oz, nz), t5);
    step(&mut s, "fadd", |s| abi::arith(s, arith_op::ADD, 0, src_kind::F32, u64::from(lo)));
    let ox = m.u32(out)?;
    let dot = add(dot, mul(ox, nx));
    step(&mut s, "fld st0", |s| abi::ld_st(s, 0));
    unary(&mut s, unary_op::SIN);
    let ynx = mul(oy, nx);
    let zx = mul(nz, ox);
    let sin = store(&mut s, true);
    unary(&mut s, unary_op::COS);
    let cos = store(&mut s, true);

    let k = mul(dot, sub(one, cos));
    let e4 = sub(mul(oz, nx), zx);
    let e5 = sub(mul(ox, ny), ynx);
    let new_x = add(mul(ox, cos), mul(nx, k));
    let e6 = sub(mul(oy, nz), mul(oz, ny));
    let new_x = sub(new_x, mul(e6, sin));
    m.set_u32(out, new_x)?;
    let oy = m.u32(at(out, 1))?;
    let new_y = add(mul(oy, cos), mul(ny, k));
    let oz = m.u32(at(out, 2))?;
    let new_z = add(mul(oz, cos), mul(nz, k));
    let new_y = sub(new_y, mul(e4, sin));
    let new_z = sub(new_z, mul(e5, sin));
    m.set_u32(at(out, 1), new_y)?;
    m.set_u32(at(out, 2), new_z)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const OUT: u32 = 0x0060_0000;
    const AXIS: u32 = 0x0060_0100;
    const SEED: u32 = 0x0060_0200;

    fn world(axis: [f32; 3], r: [f32; 3], seed: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        for (i, v) in axis.iter().enumerate() {
            g.put_u32(AXIS + i as u32 * 4, v.to_bits());
        }
        g.put_u32(SEED, seed);
        // Every entry of the table is `r`.
        for e in 0..VECTOR_COUNT {
            for (i, v) in r.iter().enumerate() {
                g.put_u32(VECTORS + e * 12 + i as u32 * 4, v.to_bits());
            }
        }
        g.put_u32(EPSILON, 1e-4f32.to_bits()).put_u32(ONE, 1.0f32.to_bits()).put_u32(ZERO, 0);
        g.put_u32(random::SCALE, 0x3780_0000);
        g
    }

    fn out(g: &FakeGuest) -> [f32; 3] {
        [0, 4, 8].map(|o| f32::from_bits(g.u32(OUT + o).unwrap()))
    }

    #[test]
    fn a_parallel_draw_leaves_the_axis_and_draws_once() {
        let mut g = world([0.0, 0.0, 1.0], [0.0, 0.0, 1.0], 5);
        random_in_cone(&mut g, OUT, AXIS, SEED, 0, 1.0f32.to_bits()).unwrap();
        assert_eq!(out(&g), [0.0, 0.0, 1.0]);
        assert_eq!(g.u32(SEED), Ok(random::next(5)));
    }

    #[test]
    fn a_zero_angle_keeps_the_direction_and_a_right_angle_turns_it() {
        let mut g = world([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], 5);
        random_in_cone(&mut g, OUT, AXIS, SEED, 0, 0).unwrap();
        assert_eq!(out(&g), [0.0, 0.0, 1.0]);
        assert_eq!(g.u32(SEED), Ok(random::next(random::next(5))));
        let right = std::f32::consts::FRAC_PI_2.to_bits();
        let mut g = world([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], 5);
        random_in_cone(&mut g, OUT, AXIS, SEED, right, right).unwrap();
        let [x, y, z] = out(&g);
        // n = a x r = (0, 1, 0): the axis turns onto +x.
        assert!((x - 1.0).abs() < 1e-6 && y.abs() < 1e-6 && z.abs() < 1e-6, "{x} {y} {z}");
    }
}
