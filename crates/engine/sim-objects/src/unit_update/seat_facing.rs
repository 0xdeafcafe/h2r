//! `d0080 (eax unit, esi &desired_facing)`: the facing a unit with the seat
//! facing flag (unit flags bit 21) is given, as retail computes it
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Unit callouts"). Read at
//! its address with `h2 disasm`.
//!
//! 1. The unit's actor (`+12c`), when it has one, is asked for its facing
//!    (`1e3370`, a guest call that writes the desired facing). With no actor,
//!    or none given, the desired facing is the image's vector `[[4687a8]]`.
//! 2. The wander's yaw (`+2d8`) and its rate (`+2dc`) bound two limits, each
//!    from one: the yaw's distance from its span (`[45e01c]`, scaled by
//!    `[45e24c]`) when the actor steered, and the rate's distance from the
//!    turn (`[43f17c]`, scaled by `[45e248]`).
//! 3. A step drawn from the game's random stream (`[[4e7408]]`) on the x87
//!    at 53 bits, stored as binary32, is added to the rate; the rate times
//!    the tick's seconds is added to the yaw, which is folded back into
//!    `[45df50]`..`[45dddc]` by a turn.
//! 4. The desired facing is turned about the axis `[[4687b0]]` by the yaw
//!    (`fsin` and `fcos` of the binary32 yaw, each stored as binary32):
//!    `v cos + a (a . v)(1 - cos) - (v x a) sin`, in retail's SSE order.
//!
//! The two stack words retail keeps (the clamped limit and the sine and
//! cosine) are dead after it returns and are not written.

use guest_layout::Datum;

use super::fx::Fx;
use super::{UnitHost, rec, rec_mut};
use crate::sse::Sse;
use crate::unit_part::UnitPart;

/// The image's constants `d0080` reads, each at the address named.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Constants {
    /// `[45dbc0]`, one: the limits' start and the cosine's complement.
    pub one: f32,
    /// `[45dbcc]`, minus one: the limit under which the step is fixed.
    pub neg_one: f32,
    /// `[45e01c]` and `[45e24c]`: the yaw's span and its scale.
    pub span: f32,
    pub span_scale: f32,
    /// `[43f17c]`, the turn, and `[45e248]`, the rate's scale.
    pub turn: f32,
    pub rate_scale: f32,
    /// `[45e240]` and `[45e244]`: the step's two bounds.
    pub step_a: f32,
    pub step_b: f32,
    /// `[45dc50]`: a draw's scale to a fraction.
    pub draw_scale: f32,
    /// `[45df50]` and `[45dddc]`: the yaw's fold bounds.
    pub lo: f32,
    pub hi: f32,
}

/// `fild` of the draw (never negative: it has sixteen bits, so retail's
/// `fadd [45dbb8]` is never taken) times the scale.
fn load_draw(x: &mut Fx, draw: u32, scale: f32) {
    x.fild(draw as i32);
    x.fmul(scale);
}

/// The step when the second limit is above the first (`d016a`..`d01d9`).
fn step_up(k: &Constants, t: f32, draw: u32) -> f32 {
    let mut x = Fx::new();
    load_draw(&mut x, draw, k.draw_scale);
    x.fld(t);
    x.fmul(k.step_a);
    x.fsub(k.step_b);
    x.fmulp();
    x.fsub(k.step_a);
    x.fstp_f32()
}

/// The step otherwise (`d01db`..`d0245`).
fn step_down(k: &Constants, t: f32, draw: u32) -> f32 {
    let mut x = Fx::new();
    x.fld(t);
    x.fmul(k.step_b);
    load_draw(&mut x, draw, k.draw_scale);
    x.fld(k.step_a);
    x.sub_st(2);
    x.fmulp();
    x.add_st(1);
    let step = x.fstp_f32();
    x.fstp_st(0);
    step
}

/// The binary32 sine and cosine of the binary32 yaw, each its own `fld`.
fn sin_cos(yaw: f32) -> (f32, f32) {
    let mut x = Fx::new();
    x.fld(yaw);
    x.fsin();
    let sin = x.fstp_f32();
    x.fld(yaw);
    x.fcos();
    (sin, x.fstp_f32())
}

/// `v` turned about `a` by the yaw whose sine and cosine are given, in
/// retail's instruction order (`d02a7`..`d03a1`).
fn turn(s: &mut Sse, v: [f32; 3], a: [f32; 3], sin: f32, cos: f32, one: f32) -> [f32; 3] {
    let yy = s.mul(a[1], v[1]);
    let xx = s.mul(a[0], v[0]);
    let xy = s.mul(a[0], v[1]);
    let yz = s.mul(v[1], a[2]);
    let dot = s.add(xx, yy);
    let zz = s.mul(v[2], a[2]);
    let dot = s.add(dot, zz);
    let zx = s.mul(v[2], a[0]);
    let omc = s.sub(one, cos);
    let k = s.mul(dot, omc);
    let zx2 = s.mul(a[2], v[0]);
    let cross_y = s.sub(zx, zx2);
    let yx = s.mul(a[1], v[0]);
    let cross_z = s.sub(yx, xy);
    let ak = s.mul(a[0], k);
    let vc = s.mul(v[0], cos);
    let x = s.add(ak, vc);
    let zy = s.mul(v[2], a[1]);
    let cross_x = s.sub(yz, zy);
    let xs = s.mul(cross_x, sin);
    let x = s.sub(x, xs);
    let cy = s.mul(cross_y, sin);
    let vy = s.mul(v[1], cos);
    let ak = s.mul(a[1], k);
    let y = s.add(ak, vy);
    let y = s.sub(y, cy);
    let vz = s.mul(v[2], cos);
    let ak = s.mul(a[2], k);
    let z = s.add(vz, ak);
    let zs = s.mul(cross_z, sin);
    let z = s.sub(z, zs);
    [x, y, z]
}

/// `comiss a, b; jbe`: the new value replaces the limit only when the limit
/// is above it.
fn lower(s: &mut Sse, limit: f32, v: f32) -> f32 {
    if s.above(limit, v) { v } else { limit }
}

/// `d0080`: the unit's desired facing, its wander's yaw and rate, and one
/// draw of the random stream.
pub async fn seat_facing<H: UnitHost>(h: &mut H, unit: Datum) {
    let u = unit.raw();
    let actor = rec(h.table(), "seat_facing", u).unit_field(UnitPart::ACTOR);
    let steered = !actor.is_none() && h.actor_facing(unit, actor).await;
    if !steered {
        let a8 = h.vector_a8();
        rec_mut(h.table_mut(), "seat_facing", u).set_unit_field(UnitPart::DESIRED_FACING, a8);
    }
    let k = h.facing_constants();
    let mut s = Sse::new();
    let (mut first, mut second) = (k.one, k.one);
    let (yaw, rate) = {
        let r = rec(h.table(), "seat_facing", u);
        (r.unit_field(UnitPart::WANDER_YAW), r.unit_field(UnitPart::WANDER_RATE))
    };
    if steered {
        let a = s.sub(k.span, yaw);
        let b = s.add(yaw, k.span);
        let a = s.mul(a, k.span_scale);
        first = lower(&mut s, first, a);
        let b = s.mul(b, k.span_scale);
        second = lower(&mut s, second, b);
    }
    let a = s.sub(k.turn, rate);
    let b = s.add(rate, k.turn);
    let a = s.mul(a, k.rate_scale);
    first = lower(&mut s, first, a);
    let b = s.mul(b, k.rate_scale);
    second = lower(&mut s, second, b);

    let step = if s.above(second, first) {
        if s.above(k.neg_one, first) {
            k.step_b
        } else {
            let t = if s.above(k.one, first) { first } else { k.one };
            step_up(&k, t, h.random_draw())
        }
    } else if s.above(k.neg_one, second) {
        k.step_a
    } else {
        let t = if s.above(k.one, second) { second } else { k.one };
        step_down(&k, t, h.random_draw())
    };

    let rate = s.add(step, rate);
    let tick = h.tick_seconds();
    let moved = s.mul(tick, rate);
    let mut yaw = s.add(moved, yaw);
    if s.above(k.lo, yaw) {
        yaw = s.add(yaw, k.turn);
    } else if s.above(yaw, k.hi) {
        yaw = s.sub(yaw, k.turn);
    }
    {
        let r = rec_mut(h.table_mut(), "seat_facing", u);
        r.set_unit_field(UnitPart::WANDER_RATE, rate);
        r.set_unit_field(UnitPart::WANDER_YAW, yaw);
    }

    let (sin, cos) = sin_cos(yaw);
    let axis = h.vector_b0();
    let v = rec(h.table(), "seat_facing", u).unit_field(UnitPart::DESIRED_FACING);
    let facing = turn(&mut s, v, axis, sin, cos, k.one);
    rec_mut(h.table_mut(), "seat_facing", u).set_unit_field(UnitPart::DESIRED_FACING, facing);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zero_yaw_leaves_the_facing_as_it_is() {
        let (sin, cos) = sin_cos(0.0);
        assert_eq!((sin, cos), (0.0, 1.0));
        let mut s = Sse::new();
        let v = [0.5, -0.25, 1.0];
        assert_eq!(turn(&mut s, v, [0.0, 0.0, 1.0], sin, cos, 1.0), v);
    }

    #[test]
    fn a_quarter_turn_about_up_swaps_the_axes() {
        let mut s = Sse::new();
        let [x, y, z] = turn(&mut s, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], 1.0, 0.0, 1.0);
        assert_eq!((x, z), (0.0, 0.0));
        assert_eq!(y.abs(), 1.0);
    }
}
