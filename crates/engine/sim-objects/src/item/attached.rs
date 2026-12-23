//! The item attached move `0x10d710` (`ITEM_ATTACHED_MOVE`) as a typed
//! kernel over a [`Callout`], transcribed from the disassembly
//! (docs/engine/sim-objects/object-update.md, "The item follow"): an item
//! that comes to rest on a surface, or rides its holder, takes the pose of
//! its node marker turned onto an axis and placed at a point.
//!
//! Nothing runs for a body with a parent (`+14` not none) or held by
//! physics (`+12c` bit 0), nor when the node marker `b8d30` (name
//! `0c0000c1`, the block at the frame's `+1c`) is not found. Otherwise,
//! with the marker's forward `F` (`+58`) and up `U` (`+70`) and the axis
//! `A` (`edi`):
//!
//! - `d = (A.U + 1) * 2` above `[45dbdc]` (`1e-4`): `s = sqrt d` (x87,
//!   `fsqrt` of an `f32`, stored as one), the half-turn quaternion
//!   `q = (U x A) / s`, `w = s / 2`, and `F` turned by it:
//!   `F (2w^2 - 1) + q 2(F.q) + 2w (F x q)`, each term in retail's order;
//! - otherwise (`A` opposite `U`): `A x (F x A)`.
//!
//! The result, normalized (`30bf0`), with `A` and the point (`eax`; none:
//! the marker's own position `+7c`) makes the matrix at `+8c` (`1420f0`),
//! whose scale is the body's `+a0`; the marker is placed by it (`b92d0`),
//! and the body's position `+64` goes to `out` (none: `+7c`, written back
//! to the argument slot as retail does).
//!
//! The frame is retail's, `0xc0` bytes below the entry's `ESP` (after
//! `sub esp, b4` and three pushes). Every callee is one guest call at the
//! `ESP` retail's call gives it, with the registers it has there.
//!
//! `d`'s square root is exact as `f32::sqrt`: the x87 rounds the root of
//! an `f32` to 53 or 64 bits and `fstp` to 24, and a square root rounded
//! twice from at least `2 * 24 + 2` bits is the correctly rounded one. `d`
//! is above `1e-4` there (a NaN takes the other branch), so the root is of
//! a positive number or `+inf`.

use guest_layout::entry::GuestCall;
use guest_layout::{DatumArray, ObjectHeader, points};

use super::follow::{above, add, mul, sub};
use super::ItemPart;
use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::sse::Sse;

/// The frame below the entry's `ESP`.
pub const FRAME: u32 = 0xc0;

guest_layout::layout! {
    /// The frame's slots, from `E - c0`.
    pub struct Frame: 0xc0 {
        /// `d`, then `s`, then `2w`.
        SCRATCH scratch @ 0x0c: f32,
        /// The turned forward, normalized.
        FORWARD forward @ 0x10: [f32; 3],
        /// The marker's block (`b8d30`'s `ebx`).
        BLOCK block @ 0x1c: u32,
        /// The block's forward, up and position.
        MARKER_FORWARD marker_forward @ 0x58: [f32; 3],
        MARKER_UP marker_up @ 0x70: [f32; 3],
        MARKER_POSITION marker_position @ 0x7c: [f32; 3],
        /// The matrix `1420f0` makes (scale first).
        MATRIX matrix @ 0x8c: u32,
    }
}

/// The guest functions the kernel calls.
pub mod callee {
    /// `ebx` `&block`, `ecx` (`cl` 0); `(object, name, 1)`: `ax` found.
    pub const FIND_MARKER: u32 = 0x000b_8d30;
    /// `eax` the vector: normalized.
    pub const NORMALIZE: u32 = 0x0003_0bf0;
    /// `eax` `&up`, `ecx` `&forward`, `edx` `&out`, `esi` `&position`.
    pub const MAKE_MATRIX: u32 = 0x0014_20f0;
    /// `ebx` object; `(&block, &matrix)`.
    pub const MARKER_PLACE: u32 = 0x000b_92d0;
}

pub use callee::*;

/// Every guest function the kernel calls.
pub const GUEST_CALLS: &[u32] = &[callee::FIND_MARKER, callee::NORMALIZE, callee::MAKE_MATRIX, callee::MARKER_PLACE];

const NONE: u32 = u32::MAX;
const HELD: u8 = 1;
/// `push 0C0000C1h`: the marker's name.
const MARKER_NAME: u32 = 0x0c00_00c1;
/// `[45dbc0]` `1.0`, `[45dc0c]` `2.0`, `[45dbbc]` `0.5`, `[45dbdc]` `1e-4`.
const ONE: u32 = 0x3f80_0000;
const TWO: u32 = 0x4000_0000;
const HALF: u32 = 0x3f00_0000;
const SMALL: u32 = 0x38d1_b717;

/// `0x10d710 (point: eax, axis: edi, object: stack 0, out: stack 1) ->
/// eax`; `ret 8`. `esp` is the entry's. Its `eax`: `out` when the marker
/// is placed, the marker call's `eax` when it is not found, the handle's
/// slot times 3 when nothing runs.
pub async fn attached_move<H: Callout>(h: &mut H, esp: u32, point: u32, axis: u32, object: u32, out: u32) -> u32 {
    let f = esp.wrapping_sub(FRAME);
    let headers = h.field(h.read_u32(points::OBJECTS.base), DatumArray::DATA);
    let slot3 = (object & 0xffff).wrapping_mul(3);
    let body = h.field(headers.wrapping_add(slot3 << 2), ObjectHeader::BODY);
    if h.field(body, ObjectCore::PARENT).raw() != NONE || h.field(kind_part(body), ItemPart::FLAG_BYTE) & HELD != 0 {
        return slot3;
    }
    h.enter(f);
    // `xor cl, cl`: the handle in `ecx` with its low byte cleared.
    let call = GuestCall::new(callee::FIND_MARKER)
        .ecx(object & !0xff)
        .ebx(Frame::BLOCK.at(f))
        .esi(point)
        .edi(axis)
        .args([object, MARKER_NAME, 1]);
    let r = h.call("item attached move b8d30", call).await;
    if r.eax as u16 == 0 {
        return r.eax;
    }
    let position = if point == 0 { Frame::MARKER_POSITION.at(f) } else { point };
    let out = if out == 0 {
        h.write_u32(esp.wrapping_add(8), Frame::MARKER_POSITION.at(f));
        Frame::MARKER_POSITION.at(f)
    } else {
        out
    };

    let (one, two) = (f32::from_bits(ONE), f32::from_bits(TWO));
    let a = [0, 4, 8].map(|o| h.f32_at(axis.wrapping_add(o)));
    let u = [0, 4, 8].map(|o| h.f32_at(Frame::MARKER_UP.at(f).wrapping_add(o)));
    let x0 = mul(a[1], u[1]);
    let x1 = mul(a[0], u[0]);
    let x0 = add(x0, x1);
    let x1 = mul(a[2], u[2]);
    let x0 = add(x0, x1);
    let x0 = add(x0, one);
    let d = mul(x0, two);
    let turn = above(d, f32::from_bits(SMALL));
    h.put_f32(Frame::SCRATCH.at(f), d);
    let r = if turn {
        // `fld; fsqrt; fstp dword` (see the module docs).
        let root = h.f32_at(Frame::SCRATCH.at(f)).sqrt();
        let c0 = sub(mul(a[2], u[1]), mul(a[1], u[2]));
        let c1 = sub(mul(a[0], u[2]), mul(a[2], u[0]));
        let c2 = sub(mul(a[1], u[0]), mul(a[0], u[1]));
        h.put_f32(Frame::SCRATCH.at(f), root);
        let root = h.f32_at(Frame::SCRATCH.at(f));
        let inverse = Sse::new().div(one, root);
        let t = mul(root, f32::from_bits(HALF));
        let q1 = mul(c1, inverse);
        let q0 = mul(c0, inverse);
        let q2 = mul(c2, inverse);
        let w = sub(mul(mul(t, t), two), one);
        let fw = [0, 4, 8].map(|o| h.f32_at(Frame::MARKER_FORWARD.at(f).wrapping_add(o)));
        let dot = mul(fw[2], q2);
        let dot = add(dot, mul(fw[1], q1));
        let dot = add(dot, mul(fw[0], q0));
        let k = mul(t, two);
        let dot = mul(dot, two);
        h.put_f32(Frame::SCRATCH.at(f), k);
        let k = h.f32_at(Frame::SCRATCH.at(f));
        let r0 = sub(mul(fw[2], q1), mul(fw[1], q2));
        let r0 = mul(r0, k);
        let r0 = add(r0, mul(fw[0], w));
        let r0 = add(r0, mul(dot, q0));
        h.put_f32(Frame::FORWARD.at(f), r0);
        let r1 = sub(mul(q2, fw[0]), mul(fw[2], q0));
        let r1 = mul(r1, k);
        let r1 = add(r1, mul(q1, dot));
        let r2 = sub(mul(fw[1], q0), mul(q1, fw[0]));
        let r2 = mul(r2, k);
        let r1 = add(r1, mul(fw[1], w));
        h.put_f32(Frame::FORWARD.at(f).wrapping_add(4), r1);
        let r2 = add(r2, mul(q2, dot));
        let r2 = add(r2, mul(fw[2], w));
        [r0, r1, r2]
    } else {
        // `10d950`: the forward made square to the axis.
        let fw = [0, 4, 8].map(|o| h.f32_at(Frame::MARKER_FORWARD.at(f).wrapping_add(o)));
        let p0 = sub(mul(a[1], fw[2]), mul(a[2], fw[1]));
        let p2 = sub(mul(a[0], fw[1]), mul(a[1], fw[0]));
        let p1 = sub(mul(a[2], fw[0]), mul(a[0], fw[2]));
        let r0 = sub(mul(a[2], p1), mul(a[1], p2));
        h.put_f32(Frame::FORWARD.at(f), r0);
        let r1 = sub(mul(a[0], p2), mul(a[2], p0));
        let r2 = sub(mul(a[1], p0), mul(a[0], p1));
        h.put_f32(Frame::FORWARD.at(f).wrapping_add(4), r1);
        [r0, r1, r2]
    };
    h.put_f32(Frame::FORWARD.at(f).wrapping_add(8), r[2]);

    // `10d9f4`.
    let call = GuestCall::new(callee::NORMALIZE).eax(Frame::FORWARD.at(f)).ebx(Frame::BLOCK.at(f)).esi(position).edi(axis);
    h.call("item attached move 30bf0", call).await;
    let call =
        GuestCall::new(callee::MAKE_MATRIX).eax(axis).ecx(Frame::FORWARD.at(f)).edx(Frame::MATRIX.at(f)).ebx(Frame::BLOCK.at(f)).esi(position).edi(axis);
    h.call("item attached move 1420f0", call).await;
    let scale = h.field(body, ObjectCore::SCALE).to_bits();
    h.write_u32(Frame::MATRIX.at(f), scale);
    let call = GuestCall::new(callee::MARKER_PLACE)
        .ecx(Frame::MATRIX.at(f))
        .edx(Frame::BLOCK.at(f))
        .ebx(object)
        .esi(position)
        .edi(axis)
        .xmm0(u128::from(scale))
        .args([Frame::BLOCK.at(f), Frame::MATRIX.at(f)]);
    h.call("item attached move b92d0", call).await;
    let p = [0, 4, 8].map(|o| h.read_u32(ObjectCore::POSITION.at(body).wrapping_add(o)));
    h.write_u32(out, p[0]);
    h.write_u32(out.wrapping_add(4), p[1]);
    h.write_u32(out.wrapping_add(8), p[2]);
    out
}
