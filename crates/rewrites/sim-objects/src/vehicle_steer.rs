//! The vehicle's steering follow `ef070`, as typed Rust over the body's
//! working copy (docs/rewrites/sim-objects/object-update-bodies-units.md, "Slice 10
//! body"). Read at its address with `h2 disasm`; compared with the lifted
//! original by `sim_bridge::sim_vehicle::body_tests`.
//!
//! `ef070 (object: eax)`, a plain `ret`. It reads the body's heading pair
//! (`+150`, `+154`), the velocity (`+1b0`) and the two floats at `+70` and
//! `+74`; it normalises them in turn (a vector under the x87 length test
//! takes the default direction `[468778]`), takes the signed angle between
//! two of the results with `fpatan` and slides the steering cell `+358`
//! toward the target the definition's rate makes.

use guest_layout::Off;

use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;
use crate::table::ObjectRecord;
use crate::vehicle_leaves::slide;
use x87::abi::arith_op;

const F70: Off<f32> = Off::new(0x70);
const F74: Off<f32> = Off::new(0x74);
const F150: Off<f32> = Off::new(0x150);
const F154: Off<f32> = Off::new(0x154);
const V1B0: Off<f32> = Off::new(0x1b0);
const V1B4: Off<f32> = Off::new(0x1b4);
const V1B8: Off<f32> = Off::new(0x1b8);
const LEAN: Off<f32> = Off::new(0x358);
const BYTE_38B: Off<u8> = Off::new(0x38b);
const FLAGS_349: Off<u8> = Off::new(0x349);

/// The image's constants `ef070` loads.
#[derive(Clone, Copy, Debug)]
pub struct SteerK {
    /// `45dbc0`: one.
    pub one: f32,
    /// `45dbdc`: the length below which a vector counts as none.
    pub epsilon: f32,
    /// `45e098`: the angle `|a|` at or above which `bl` is set.
    pub wide: f32,
    /// `45df50`: added to the half turn when its sign is positive.
    pub turn_pos: f32,
    /// `45dddc`: added when it is not.
    pub turn_neg: f32,
    /// `45dfe0` and `45e01c`: the scaled angle's floor and ceiling.
    pub low: f32,
    pub high: f32,
    /// `45e094`: the clamp's scale.
    pub scale: f32,
    /// `45df88`: the speed squared above which bit 1 of `+349` is set.
    pub fast: f32,
}

/// What `ef070` reads besides the body.
#[derive(Clone, Copy, Debug)]
pub struct SteerInputs {
    pub k: SteerK,
    /// The two floats at `[468778]`: the direction a null vector takes.
    pub default_dir: [f32; 2],
    /// The definition's `+220`.
    pub d220: f32,
    /// The definition's `+22c` (the slide's rates: the upper limit, the
    /// negated lower, the two rates).
    pub rates: [f32; 4],
    /// The clock's step, `[[510c54] + 4]`.
    pub step: f32,
}

/// `|(first, second)|`, as `ef070` takes it: the sum of two x87 squares
/// square-rooted at 53 bits; the `f32` of it, and whether the unrounded
/// length is under `epsilon` (`ja` over the `fcomip`).
fn length(first: f32, second: f32, epsilon: f32) -> (f32, bool) {
    let mut x = Fpu::new();
    x.ld(first.to_bits());
    x.op_mem(arith_op::MUL, first.to_bits());
    x.ld(second.to_bits());
    x.op_mem(arith_op::MUL, second.to_bits());
    x.faddp();
    x.sqrt();
    let l = f32::from_bits(x.store(false));
    x.abs();
    x.ld(epsilon.to_bits());
    let small = x.above();
    x.drop_top();
    (l, small)
}

/// The unit of `(first, second)`: `(r * first, second * r)` with `r = one /
/// length`, or `None` for a length under epsilon or exactly zero.
fn unit(s: &mut Sse, k: &SteerK, first: f32, second: f32, len: (f32, bool)) -> Option<(f32, f32)> {
    let (l, small) = len;
    if small {
        return None;
    }
    let r = s.div(k.one, l);
    let out = (s.mul(r, first), s.mul(second, r));
    if s.differs(l, 0.0) { Some(out) } else { None }
}

/// `ef070`'s effects on the body: `+38b`, `+358` and bit 1 of `+349`.
pub fn steer(body: &mut ObjectRecord, i: &SteerInputs) {
    let k = &i.k;
    let mut s = Sse::new();
    let (a, b) = (body.field(F150), body.field(F154));
    let (x, y, z) = (body.field(V1B0), body.field(V1B4), body.field(V1B8));
    let (d, c) = (body.field(F70), body.field(F74));
    // `xmm0 = (x * x + y * y) + z * z`, the speed squared.
    let (xx, yy, zz) = (s.mul(x, x), s.mul(y, y), s.mul(z, z));
    let speed2 = {
        let t = s.add(xx, yy);
        s.add(t, zz)
    };
    // The heading `(a, b)` made unit; a short one stays.
    let heading = length(a, b, k.epsilon);
    let (ux, uy) = if heading.1 {
        (a, b)
    } else {
        let r = s.div(k.one, heading.0);
        (s.mul(r, a), s.mul(r, b))
    };
    // The velocity in the heading's frame.
    let (t0, t1) = (s.mul(x, ux), s.mul(y, uy));
    let s1 = s.sub(t0, t1);
    let (t2, t3) = (s.mul(y, ux), s.mul(x, uy));
    let s2 = s.add(t2, t3);
    // `(+70, +74)` made unit, else the default direction.
    let l2 = length(c, d, k.epsilon);
    let (px, py) = unit_or(&mut s, k, i.default_dir, d, c, l2);
    let npy = s.sub(0.0, py);
    // The heading again, over the default direction.
    let l3 = length(b, a, k.epsilon);
    let (qx, qy) = unit_or(&mut s, k, i.default_dir, a, b, l3);
    // The blend of `p` and `q`: `p * (one - dot) + q`.
    let (m0, m1) = (s.mul(qy, py), s.mul(qx, px));
    let dot = s.add(m0, m1);
    let t = s.sub(k.one, dot);
    let (m2, m3) = (s.mul(py, t), s.mul(px, t));
    let wy = s.add(m2, qy);
    let wx = s.add(m3, qx);
    let l4 = length(wy, wx, k.epsilon);
    let (wx, wy) = if l4.1 {
        (px, py)
    } else {
        let r = s.div(k.one, l4.0);
        let n = (s.mul(r, wx), s.mul(wy, r));
        if s.differs(l4.0, 0.0) { n } else { (px, py) }
    };
    // The first angle: `atan2(s2 * wx - wy * s1, wy * s2 + wx * s1)`;
    // `bl` is set when it is not under the wide limit.
    let mut f = Fpu::new();
    f.ld(wy.to_bits());
    f.chs();
    f.ld(s2.to_bits());
    f.op_mem(arith_op::MUL, wx.to_bits());
    f.xch(1);
    f.op_mem(arith_op::MUL, s1.to_bits());
    f.faddp();
    f.ld(wy.to_bits());
    f.op_mem(arith_op::MUL, s2.to_bits());
    f.ld(wx.to_bits());
    f.op_mem(arith_op::MUL, s1.to_bits());
    f.faddp();
    f.patan();
    f.abs();
    f.ld(k.wide.to_bits());
    f.xch(1);
    let narrow = f.below();
    f.drop_top();
    let bl = !narrow;
    // The second angle, over `p`: `atan2(s2 * px - py * s1, py * s2 + px * s1)`.
    f.ld(s2.to_bits());
    f.op_mem(arith_op::MUL, px.to_bits());
    f.ld(npy.to_bits());
    f.op_mem(arith_op::MUL, s1.to_bits());
    f.faddp();
    f.ld(py.to_bits());
    f.op_mem(arith_op::MUL, s2.to_bits());
    f.ld(px.to_bits());
    f.op_mem(arith_op::MUL, s1.to_bits());
    f.faddp();
    f.patan();
    let angle = f32::from_bits(f.store(true));
    let half = if !bl {
        0.0
    } else if s.above(angle, 0.0) {
        k.turn_pos
    } else {
        k.turn_neg
    };
    let sum = s.add(half, angle);
    // The speed squared again (same operands): none keeps `+38b`.
    if s.differs(speed2, 0.0) {
        body.set_field(BYTE_38B, u8::from(!bl));
    }
    // The scaled angle, clamped, picks the rate.
    let mut t = s.mul(i.d220, sum);
    if s.above(k.low, t) {
        t = k.low;
    } else if s.above(t, k.high) {
        t = k.high;
    }
    t = s.mul(t, k.scale);
    let rate = if s.above(0.0, t) { i.rates[1] } else { i.rates[0] };
    let target = s.mul(rate, t);
    let cur = body.field(LEAN);
    if s.above(cur, target) {
        body.set_field(LEAN, slide(cur, i.rates, k.one, -1.0, i.step));
        let now = body.field(LEAN);
        if !s.below(target, now) {
            body.set_field(LEAN, target);
        }
    } else if s.above(target, cur) {
        body.set_field(LEAN, slide(cur, i.rates, k.one, 1.0, i.step));
        let now = body.field(LEAN);
        if !s.below(now, target) {
            body.set_field(LEAN, target);
        }
    }
    let fast = bl && s.above(speed2, k.fast);
    let flags = body.field(FLAGS_349);
    body.set_field(FLAGS_349, if fast { flags | 2 } else { flags & 0xfd });
}

/// A vector `(first, second)` made unit by its length `len`, or the
/// default direction when [`unit`] has none.
fn unit_or(s: &mut Sse, k: &SteerK, default: [f32; 2], first: f32, second: f32, len: (f32, bool)) -> (f32, f32) {
    unit(s, k, first, second, len).unwrap_or((default[0], default[1]))
}
