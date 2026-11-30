//! The vehicle's attach follow `eec90`, as typed Rust over the body's
//! working copy (docs/rewrites/sim-objects/object-update-bodies-units.md, "Slice 10
//! body"). Read at its address with `h2 disasm`; compared with the lifted
//! original by `sim_bridge::sim_vehicle::body_tests`.
//!
//! `eec90 (object: eax; cell: stack 0)`; `ret 4`. It takes the signed angle
//! between the body's axis (`+150`..`+158`) and the cross of its two
//! vectors (`+70`..`+84`) with `fpatan`, clamps it, and (through the CRT's
//! `pow` `372d48`, the one guest call left) turns it into the follow
//! value the cell receives; the same function moves the two input cells
//! `+354` and `+358` (toward zero while the attach timer is over and the
//! import fraction is not above zero, else toward the definition's limits
//! scaled by the velocity `+1b0` and `+1b4`) and the cell `+35c` (toward
//! the follow value at the definition's rate).

use std::future::Future;

use guest_layout::Off;
use x87::abi::arith_op;

use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;
use crate::table::ObjectRecord;
use crate::vehicle_leaves::{SlideRates, attach_running, slide};

const F70: Off<f32> = Off::new(0x70);
const F74: Off<f32> = Off::new(0x74);
const F78: Off<f32> = Off::new(0x78);
const F7C: Off<f32> = Off::new(0x7c);
const F80: Off<f32> = Off::new(0x80);
const F84: Off<f32> = Off::new(0x84);
const F150: Off<f32> = Off::new(0x150);
const F154: Off<f32> = Off::new(0x154);
const F158: Off<f32> = Off::new(0x158);
const V1B0: Off<f32> = Off::new(0x1b0);
const V1B4: Off<f32> = Off::new(0x1b4);
const IN_A: Off<f32> = Off::new(0x354);
const IN_B: Off<f32> = Off::new(0x358);
const FOLLOW: Off<f32> = Off::new(0x35c);
const STATE: Off<u8> = Off::new(0x348);
const BYTE_38B: Off<u8> = Off::new(0x38b);

/// The image's constants `eec90` loads.
#[derive(Clone, Copy, Debug)]
pub struct FollowK {
    /// `45dbc0` and `45dbcc`: one and its negative.
    pub one: f32,
    pub minus_one: f32,
    /// `45dc54`: the scale of the definition's `+204`, `+208` and `+210`.
    pub scale: f32,
    /// `45df50` and `45dddc`: the angle's floor and ceiling.
    pub low: f32,
    pub high: f32,
    /// `45dcc0`: the qword a definition float of zero is replaced by.
    pub zero_value: u64,
    /// `45e0a0`: the qword the definition's `+250` is multiplied by.
    pub factor: u64,
    /// `4678c0` and `4678bc`: `f42f0`'s limits.
    pub attach_short: f32,
    pub attach_long: f32,
}

/// What `eec90` reads besides the body: the definition's floats and the
/// clock's step.
#[derive(Clone, Copy, Debug)]
pub struct FollowInputs {
    pub k: FollowK,
    /// The clock's step, `[[510c54] + 4]`.
    pub step: f32,
    /// The definition's `+1d4` to `+1e0` (`d1210`'s ramp).
    pub ramp: [f32; 4],
    /// The definition's `+1f4` and `+22c`: the slide's rates (the upper
    /// limit, the negated lower, the two rates) of the cells `+354` and
    /// `+358`.
    pub rates_a: SlideRates,
    pub rates_b: SlideRates,
    /// The definition's `+204`, `+208` and `+210`.
    pub d204: f32,
    pub d208: f32,
    pub d210: f32,
    /// The definition's `+250` and `+254`.
    pub d250: f32,
    pub d254: f32,
}

/// The one guest function `eec90` calls.
pub trait FollowHost {
    /// `372d48`: `base` to the power `exponent` as the 80-bit `st(0)` the
    /// CRT leaves.
    fn pow_st0(&mut self, base: f64, exponent: f32) -> impl Future<Output = [u8; 10]> + Send;
}

/// `2054b0 (cell: ecx, rates: edx, target: xmm3; direction, step: stack)`
/// as `eec90` calls it, and the inline copies of it: the cell slides toward
/// `target` by [`slide`] and is set to it once reached. The cell's new value.
fn approach(s: &mut Sse, cell: f32, target: f32, rates: SlideRates, one: f32, direction: f32, step: f32) -> f32 {
    let mut c = cell;
    if s.above(cell, target) {
        c = slide(cell, rates, one, 0.0 - direction, step);
        if s.at_least(target, c) {
            c = target;
        }
    } else if s.above(target, cell) {
        c = slide(cell, rates, one, direction, step);
        if s.at_least(c, target) {
            c = target;
        }
    }
    c
}

/// The cross-product angle: `atan2` over the body's two vectors and its
/// axis, as `eec90` does on the x87 (53-bit precision), stored as `f32`.
fn cross_angle(body: &ObjectRecord) -> f32 {
    let f = |o: Off<f32>| body.field(o).to_bits();
    let mut x = Fpu::new();
    x.ld(f(F78));
    x.op_mem(arith_op::MUL, f(F80));
    x.ld(f(F74));
    x.op_mem(arith_op::MUL, f(F84));
    x.op_pop(arith_op::SUB, 1);
    x.ld(f(F70));
    x.op_mem(arith_op::MUL, f(F84));
    x.ld(f(F78));
    x.op_mem(arith_op::MUL, f(F7C));
    x.op_pop(arith_op::SUB, 1);
    x.ld(f(F74));
    x.op_mem(arith_op::MUL, f(F7C));
    x.ld(f(F70));
    x.op_mem(arith_op::MUL, f(F80));
    x.op_pop(arith_op::SUB, 1);
    x.xch(1);
    x.op_mem(arith_op::MUL, f(F154));
    x.xch(1);
    x.op_mem(arith_op::MUL, f(F158));
    x.faddp();
    x.xch(1);
    x.op_mem(arith_op::MUL, f(F150));
    x.faddp();
    x.ld(f(F158));
    x.op_mem(arith_op::MUL, f(F78));
    x.ld(f(F154));
    x.op_mem(arith_op::MUL, f(F74));
    x.faddp();
    x.ld(f(F70));
    x.op_mem(arith_op::MUL, f(F150));
    x.faddp();
    x.patan();
    f32::from_bits(x.store(true))
}

/// `eec90`'s effects on the body: the cells `+354`, `+358` and `+35c`; the
/// follow value it writes through its stack cell.
pub async fn follow<H: FollowHost>(host: &mut H, body: &mut ObjectRecord, i: &FollowInputs) -> f32 {
    let k = &i.k;
    let step = i.step;
    let angle = cross_angle(body);
    // The two input cells.
    {
        let mut s = Sse::new();
        let held = body.field(STATE) >> 3 & 1 != 0;
        // `f42f0`, then `d1210`: the cells go to zero while the timer is
        // over and the import fraction is not above zero.
        let to_zero = held
            && !attach_running(body, step, k.attach_short, k.attach_long)
            && !s.above(body.unit_import_fraction(|| i.ramp), 0.0);
        if to_zero {
            let a = approach(&mut s, body.field(IN_A), 0.0, i.rates_a, k.one, 1.0, step);
            body.set_field(IN_A, a);
            let b = approach(&mut s, body.field(IN_B), 0.0, i.rates_b, k.one, 1.0, step);
            body.set_field(IN_B, b);
        } else {
            for (cell, velocity, rates) in [(IN_A, V1B0, i.rates_a), (IN_B, V1B4, i.rates_b)] {
                let v = body.field(velocity);
                let limit = if s.above(0.0, v) { rates[1] } else { rates[0] };
                let target = s.mul(limit, v);
                let c = approach(&mut s, body.field(cell), target, rates, k.one, 1.0, step);
                body.set_field(cell, c);
            }
        }
    }
    // The follow value's scale (`+250`, as a qword when it is zero) and
    // exponent (`+254`), both stored as `f32`.
    let (scale, exponent) = {
        let mut s = Sse::new();
        let mut f = Fpu::new();
        if s.differs(i.d250, 0.0) {
            f.ld(i.d250.to_bits());
        } else {
            f.ld64(k.zero_value);
        }
        f.op_mem64(arith_op::MUL, k.factor);
        let scale = f32::from_bits(f.store(true));
        if s.differs(i.d254, 0.0) {
            f.ld(i.d254.to_bits());
        } else {
            f.ld64(k.zero_value);
        }
        (scale, f32::from_bits(f.store(true)))
    };
    // The angle clamped to the floor and ceiling.
    let (ratio, nonnegative) = {
        let mut s = Sse::new();
        let mut a = angle;
        if s.above(k.low, a) {
            a = k.low;
        } else if s.above(a, k.high) {
            a = k.high;
        }
        let nonnegative = s.at_least(a, 0.0);
        let mut f = Fpu::new();
        f.ld(a.to_bits());
        f.op_mem(arith_op::DIV, scale.to_bits());
        f.abs();
        (f32::from_bits(f.store(true)), nonnegative)
    };
    let sign = if nonnegative { k.one } else { k.minus_one };
    let st0 = host.pow_st0(f64::from(ratio), exponent).await;
    // The product on the x87 against the floor, then the ceiling.
    let mut s = Sse::new();
    let value = {
        let mut f = Fpu::new();
        f.ld_f80(st0);
        f.op_mem(arith_op::MUL, sign.to_bits());
        f.op_mem(arith_op::MUL, scale.to_bits());
        let w = f32::from_bits(f.store(false));
        f.ld(k.low.to_bits());
        let below_floor = f.above();
        f.drop_top();
        if below_floor {
            k.low
        } else if s.above(w, k.high) {
            k.high
        } else {
            w
        }
    };
    // The follow cell `+35c` moves toward the value (negated unless the
    // byte `+38b` is set) at the definition's rate, within its limits.
    let target = if body.field(BYTE_38B) != 0 { value } else { s.sub(0.0, value) };
    let high = s.mul(i.d204, k.scale);
    let low = s.mul(i.d208, k.scale);
    let rate = s.mul(i.d210, k.scale);
    let diff = s.sub(target, body.field(FOLLOW));
    if s.differs(diff, 0.0) {
        let way = if s.above(diff, 0.0) { k.one } else { k.minus_one };
        let t = s.mul(way, rate);
        let t = s.mul(t, step);
        let next = s.add(t, body.field(FOLLOW));
        body.set_field(FOLLOW, next);
        if s.above(low, next) {
            body.set_field(FOLLOW, low);
        } else if s.above(next, high) {
            body.set_field(FOLLOW, high);
        }
        let rest = s.sub(target, body.field(FOLLOW));
        let after = if !s.differs(rest, 0.0) {
            rest
        } else if s.above(rest, 0.0) {
            k.one
        } else {
            k.minus_one
        };
        if s.differs(way, after) {
            body.set_field(FOLLOW, target);
        }
    }
    value
}
