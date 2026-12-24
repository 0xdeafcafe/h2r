//! `df380 (eax object; stack: point, from, arg)`, `ret 0xc`: the biped's
//! first-person camera offset (the seat aim pull), as a kernel over a
//! [`Callout`] host, transcribed from `h2 disasm`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Biped leaves"). The
//! axes test `a74c0` ([`axes`]) and the transition function `17ca10`
//! ([`curve`]) are Rust; the arc cosine `322bd8` and the 2D camera frame
//! `de080` are guest calls at retail's `ESP` (`E-38`) and registers. The
//! arc cosine takes and leaves `st(0)`, and its answer is subtracted on the
//! x87 model (53-bit precision) as retail does.

pub mod axes;
pub mod curve;
#[cfg(test)]
mod tests;

use guest_layout::Datum;
use guest_layout::entry::{GuestCall, f80_from_f32};
use x87::abi::arith_op;

use sim_tags::generated::layout::Bipd;

use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::kinds::biped::BipedPart;
use crate::object_core::ObjectCore;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;

/// `df380`'s frame (`sub esp, 28h` and four pushes).
pub const FRAME: u32 = 0x38;

guest_layout::layout! {
    /// The frame's locals, by their offsets from `S`.
    pub struct Frame: 0x38 {
        /// The arc cosine's result, then the curve's weight.
        WEIGHT weight @ 0x10: u32,
        /// The body.
        BODY body @ 0x14: u32,
        /// The camera interpolation span.
        SPAN span @ 0x18: f32,
        /// The basis' first two components, written by `de080`.
        BASIS basis @ 0x18: [f32; 2],
        /// The basis' second row.
        ROW row @ 0x20: [f32; 2],
        /// The look target, copied over the row.
        TARGET target @ 0x20: [u32; 3],
        /// The point's z offset from the node.
        DELTA_Z delta_z @ 0x34: u32,
    }
}

/// The guest functions it still calls.
pub mod callee {
    /// `322bd8 (st0) -> st0`: the arc cosine.
    pub const ACOS: u32 = 0x0032_2bd8;
    /// `de080 (ecx, edx, esi, edi)`: the 2D camera frame (the look basis).
    pub const BASIS: u32 = 0x000d_e080;
}

/// The curve's sub-type: `mov eax, 5` before `17ca10`.
pub const CURVE_SUB: u32 = 5;

/// The guest globals and image constants.
pub mod global {
    /// The height the arc cosine starts below, -1.0.
    pub const K_HIGH: u32 = 0x0045_dbcc;
    /// The arc cosine's constant, pi/2.
    pub const K_ACOS: u32 = 0x0041_23ec;
    /// One, which the clamps read.
    pub const K_ONE: u32 = crate::damage::guest::IMAGE_ONE;
    /// Zero, which the weight must be above.
    pub const K_ZERO: u32 = crate::damage::guest::IMAGE_ZERO;
}

/// `df380`. `e` is the entry `ESP`; `point` (`E+4`) is pulled, `from`
/// (`E+8`) is the vector whose height (`+8`) picks the weight, `arg`
/// (`E+c`) is `a74c0`'s second vector and goes in `esi` to `de080`.
/// Answers the last `a74c0`'s `eax`, which no caller reads.
///
/// With `D+228` above `D+224`: the weight is `[4123ec]` at or below the
/// height `[45dbcc]`, `[4123ec]` less the arc cosine of minus the height
/// below 0, else 0; less `D+224`, over the span, clamped to 0 to 1, then
/// curved by `17ca10`. A positive weight on a unit whose byte `+3c8` is
/// set pulls `point` toward the body's targets `+3cc`..`+3d4` (the first
/// at least `D+238`) across the basis `de080` gives, by `D+22c`, `D+230`
/// and `D+234`.
///
/// Retail also runs `a74c0` on entry. That call only reads `from` and
/// `arg` and its `eax` is dead (the next read of `eax` is after `mov eax,
/// 5` or the closing `a74c0`), so it is left out. The closing call reads
/// the same two vectors after any pull.
pub async fn seat_aim<H: Callout>(h: &mut H, e: u32, object: u32, point: u32, from: u32, arg: u32) -> u32 {
    let mut s = Sse::new();
    let frame = e.wrapping_sub(FRAME);
    let at = move |off: u32| frame.wrapping_add(off);
    let body = h.body(Datum(object));
    let tag = h.field(body, ObjectCore::DEFINITION).0;
    let def = h.definition(tag);
    h.set_field(frame, Frame::BODY, body);
    let (start, end) = (Bipd::CAMERA_INTERPOLATION_START, Bipd::CAMERA_INTERPOLATION_END);
    if s.above(h.field(def, end), h.field(def, start)) {
        let span = s.sub(h.field(def, end), h.field(def, start));
        h.set_field(frame, Frame::SPAN, span);
        let z = h.f32_at(from.wrapping_add(8));
        let mut t = if !s.below(h.f32_at(global::K_HIGH), z) {
            h.f32_at(global::K_ACOS)
        } else if s.above(0.0, z) {
            let g = GuestCall::new(callee::ACOS).ebx(def).esi(from).edi(arg).st(f80_from_f32(-z));
            let r = h.call("biped seat aim acos 322bd8", g).await;
            let mut f = Fpu::new();
            f.ld_f80(r.st0.unwrap_or_else(|| panic!("biped seat aim: 322bd8 left nothing in st(0)")));
            f.op_mem(arith_op::SUBR, h.read_u32(global::K_ACOS));
            let v = f.store(true);
            h.set_field(frame, Frame::WEIGHT, v);
            f32::from_bits(v)
        } else {
            0.0
        };
        t = s.sub(t, h.field(def, start));
        t = s.div(t, span);
        let c = curve::transition(&*h, CURVE_SUB, curve::clamp_unit(&*h, t));
        let w = c.value;
        h.set_field(frame, Frame::WEIGHT, w.to_bits());
        if s.above(w, h.f32_at(global::K_ZERO)) && h.field(kind_part(body), BipedPart::LOOK_PRIMED) != 0 {
            pull(h, &mut s, at, c.eax, body, def, point, from, arg, w).await;
        }
    }
    axes::valid_axes(&*h, from, arg)
}

/// The pull from `df482`: the 2D camera frame `de080` writes at `S+18`
/// (two words) and `S+20` (three), then `point` moved.
#[allow(clippy::too_many_arguments)]
async fn pull<H: Callout>(
    h: &mut H,
    s: &mut Sse,
    at: impl Fn(u32) -> u32,
    eax: u32,
    body: u32,
    def: u32,
    point: u32,
    from: u32,
    arg: u32,
    w: f32,
) {
    let frame = at(0);
    let eax = (eax & !0xff) | u32::from(h.field(kind_part(body), BipedPart::LOOK_PRIMED));
    let g = GuestCall::new(callee::BASIS).eax(eax).ecx(at(Frame::BASIS.offset)).edx(from).ebx(def).esi(arg).edi(at(Frame::ROW.offset));
    h.call("biped seat aim basis de080", g).await;
    let pos = body.wrapping_add(i32::from(h.field(body, ObjectCore::NODES_OFFSET)) as u32).wrapping_add(0x28);
    let (u0, u1) = (h.element(frame, Frame::BASIS, 0), h.element(frame, Frame::BASIS, 1));
    let p = |i: u32| point.wrapping_add(4 * i);
    let d2 = s.sub(h.f32_at(p(2)), h.f32_at(pos.wrapping_add(8)));
    let d0 = s.sub(h.f32_at(p(0)), h.f32_at(pos));
    let d1 = s.sub(h.f32_at(p(1)), h.f32_at(pos.wrapping_add(4)));
    h.set_field(frame, Frame::DELTA_Z, d2.to_bits());
    let x4 = s.mul(u1, d1);
    let x0 = s.mul(u0, d0);
    let x4 = s.add(x4, x0);
    let (w0, w1) = (h.element(frame, Frame::ROW, 0), h.element(frame, Frame::ROW, 1));
    let x5 = s.mul(w1, d1);
    let x3 = s.mul(w0, d0);
    let x5 = s.add(x5, x3);
    let target = [0, 1, 2].map(|k| h.element(kind_part(body), BipedPart::LOOK_RESULT, k));
    for (i, v) in target.iter().enumerate() {
        h.set_element(frame, Frame::TARGET, i as u32, *v);
    }
    let mut g0 = f32::from_bits(target[0]);
    if !s.above(g0, h.field(def, Bipd::CAMERA_EXCLUSION_DISTANCE)) {
        g0 = h.field(def, Bipd::CAMERA_EXCLUSION_DISTANCE);
    }
    let x2 = s.sub(g0, x4);
    let x4 = s.sub(f32::from_bits(target[1]), x5);
    let k2 = s.mul(h.field(def, Bipd::CAMERA_FORWARD_MOVEMENT_SCALE), x2);
    let k2 = s.mul(k2, w);
    let k3 = s.mul(h.field(def, Bipd::CAMERA_SIDE_MOVEMENT_SCALE), x4);
    let k3 = s.mul(k3, w);
    let y = s.mul(w1, k3);
    let y6 = s.mul(u1, k2);
    let y = s.add(y, y6);
    let y = s.add(y, h.f32_at(p(1)));
    h.write_u32(p(1), y.to_bits());
    let z = h.f32_at(p(2));
    let x5 = s.sub(f32::from_bits(target[2]), d2);
    let k4 = s.mul(h.field(def, Bipd::CAMERA_VERTICAL_MOVEMENT_SCALE), x5);
    let k4 = s.mul(k4, w);
    let x1 = s.mul(w0, k3);
    let x7 = s.mul(u0, k2);
    let x1 = s.add(x1, x7);
    let x1 = s.add(x1, h.f32_at(p(0)));
    let z = s.add(z, k4);
    h.write_u32(p(0), x1.to_bits());
    h.write_u32(p(2), z.to_bits());
}
