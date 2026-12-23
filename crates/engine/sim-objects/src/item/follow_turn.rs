//! `0x10c217..0x10c84d`: the item follow's turn. With body `+12c` bit 4
//! the item turns by the angle whose sine and cosine are body `+164` and
//! `+168` about the axis `+158` (Rodrigues: `v cos + a (a.v)(1 - cos) +
//! (v x a) sin`, as retail orders it):
//!
//! - held by physics (`+c1` bit 0) and with its node marker (`b8d30`,
//!   the block at the frame's `+cc`): the marker's matrix (`+38`, copied
//!   to `+58`) turns, is made orthonormal (crossed, three `30bf0`) and
//!   places the item (`b92d0`);
//! - otherwise the body's forward `+70` and up `+7c` turn in place.
//!
//! Then up is normalized, forward is rebuilt from up crossed with it, and
//! normalized: the last `30bf0`'s `eax` is the function's.
//!
//! Each line is one retail instruction on the register it names; memory
//! is read where retail reads it.

use guest_layout::entry::GuestCall;

use super::{HELD_BY_PHYSICS, ItemPart};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;

use super::follow::{FollowHost, Frame, St, add, callee, mul, sub};

/// `[45dbc0]`, `1.0`.
const ONE: f32 = 1.0;
/// The `ground_point` string ID (`b8d30`'s stack 1).
const GROUND_POINT: u32 = 0x0c00_00c1;

guest_layout::layout! {
    /// One marker returned by `b8d30`. The turn copies its world matrix.
    struct Marker: 0x70 {
        MATRIX matrix @ 0x38: [u32; 13],
    }
}

guest_layout::layout! {
    /// The copied matrix reuses the query result at frame `+58`.
    struct TurnMatrix: 0x34 {
        FORWARD forward @ 0x04: [f32; 3],
        LEFT left @ 0x10: [f32; 3],
        UP up @ 0x1c: [f32; 3],
    }
}

/// `10c217`.
pub(super) async fn turn<H: FollowHost>(h: &mut H, s: &mut St) {
    let (f, body, object) = (s.f, s.body, s.object);
    if h.field(kind_part(body), ItemPart::FLAG_BYTE) & ItemPart::TURNING == 0 {
        return;
    }
    let mut marker = false;
    if h.field(body, HELD_BY_PHYSICS) & 1 != 0 {
        s.ebx = Frame::MARKER.at(f);
        let call = GuestCall::new(callee::MARKER).ecx(0).ebx(s.ebx).args([object, GROUND_POINT, 1]);
        let r = h.call("item follow b8d30", call).await;
        s.eax = r.eax;
        marker = r.eax as u16 != 0;
    }
    if marker {
        marker_turn(h, s).await;
    } else {
        body_turn(h, body);
    }
    // `10c7a2`: up normalized, forward from up crossed with it.
    let up = ObjectCore::UP.at(body);
    h.call("item follow 30bf0", GuestCall::new(callee::NORMALIZE).eax(up)).await;
    let mut x1 = mul(h.element(body, ObjectCore::FORWARD, 2), h.element(body, ObjectCore::UP, 1));
    let mut x0 = mul(h.element(body, ObjectCore::FORWARD, 1), h.element(body, ObjectCore::UP, 2));
    let mut x2 = mul(h.element(body, ObjectCore::FORWARD, 0), h.element(body, ObjectCore::UP, 2));
    let mut x3 = mul(h.element(body, ObjectCore::UP, 1), h.element(body, ObjectCore::FORWARD, 0));
    let mut x4 = h.element(body, ObjectCore::UP, 0);
    let mut x5 = h.element(body, ObjectCore::UP, 2);
    x1 = sub(x1, x0);
    x0 = mul(h.element(body, ObjectCore::FORWARD, 2), h.element(body, ObjectCore::UP, 0));
    x2 = sub(x2, x0);
    x0 = mul(h.element(body, ObjectCore::UP, 0), h.element(body, ObjectCore::FORWARD, 1));
    x0 = sub(x0, x3);
    x3 = mul(x1, h.element(body, ObjectCore::UP, 1));
    x4 = mul(x4, x2);
    x3 = sub(x3, x4);
    x4 = h.element(body, ObjectCore::UP, 0);
    x5 = mul(x5, x1);
    x1 = h.element(body, ObjectCore::UP, 2);
    x4 = mul(x4, x0);
    x0 = mul(x0, h.element(body, ObjectCore::UP, 1));
    x1 = mul(x1, x2);
    x4 = sub(x4, x5);
    x1 = sub(x1, x0);
    h.set_element(body, ObjectCore::FORWARD, 0, x1);
    h.set_element(body, ObjectCore::FORWARD, 1, x4);
    h.set_element(body, ObjectCore::FORWARD, 2, x3);
    let forward = ObjectCore::FORWARD.at(body);
    s.eax = h.call("item follow 30bf0", GuestCall::new(callee::NORMALIZE).eax(forward)).await.eax;
}

/// `10c255..10c559`: the marker's matrix turned, made orthonormal and
/// handed to `b92d0`.
async fn marker_turn<H: FollowHost>(h: &mut H, s: &mut St) {
    let (f, body, object) = (s.f, s.body, s.object);
    let matrix = Frame::RECORD.at(f);
    let source = Marker::MATRIX.at(Frame::MARKER.at(f));
    let part = kind_part(body);
    let mut x2 = h.field(part, ItemPart::TURN_COS);
    // `rep movsd`: thirteen dwords of the marker's matrix.
    for i in 0..TurnMatrix::SIZE / 4 {
        let w = h.read_u32(source.wrapping_add(4 * i));
        h.write_u32(matrix.wrapping_add(4 * i), w);
    }
    let mut x1 = h.element(matrix, TurnMatrix::FORWARD, 0);
    let mut x5 = h.element(matrix, TurnMatrix::FORWARD, 1);
    let mut x6 = h.element(matrix, TurnMatrix::FORWARD, 2);
    let mut x0 = mul(x1, h.element(part, ItemPart::AXIS, 0));
    let mut x4 = mul(x1, h.element(part, ItemPart::AXIS, 2));
    let mut x3 = mul(x5, h.element(part, ItemPart::AXIS, 1));
    x0 = add(x0, x3);
    x3 = mul(x6, h.element(part, ItemPart::AXIS, 2));
    x0 = add(x0, x3);
    x3 = sub(ONE, x2);
    x0 = mul(x0, x3);
    x3 = mul(x6, h.element(part, ItemPart::AXIS, 0));
    x3 = sub(x3, x4);
    x4 = mul(x1, h.element(part, ItemPart::AXIS, 1));
    x1 = mul(x1, x2);
    x2 = mul(x0, h.element(part, ItemPart::AXIS, 0));
    x1 = add(x1, x2);
    let mut x7 = mul(x5, h.element(part, ItemPart::AXIS, 0));
    x4 = sub(x4, x7);
    x7 = mul(x6, h.element(part, ItemPart::AXIS, 1));
    x2 = mul(x5, h.element(part, ItemPart::AXIS, 2));
    x2 = sub(x2, x7);
    x7 = h.field(part, ItemPart::TURN_SIN);
    x2 = mul(x2, x7);
    x1 = sub(x1, x2);
    h.set_element(matrix, TurnMatrix::FORWARD, 0, x1);
    x1 = h.field(part, ItemPart::TURN_COS);
    x6 = mul(x6, x1);
    x5 = mul(x5, x1);
    x2 = x0;
    x0 = mul(x0, h.element(part, ItemPart::AXIS, 2));
    x2 = mul(x2, h.element(part, ItemPart::AXIS, 1));
    x4 = mul(x4, x7);
    x0 = add(x0, x6);
    x6 = h.element(matrix, TurnMatrix::UP, 2);
    x0 = sub(x0, x4);
    x4 = h.element(part, ItemPart::AXIS, 0);
    x3 = mul(x3, x7);
    x7 = x1;
    x1 = h.element(part, ItemPart::AXIS, 1);
    x2 = add(x2, x5);
    x5 = h.element(matrix, TurnMatrix::UP, 1);
    x1 = mul(x1, x5);
    h.set_element(matrix, TurnMatrix::FORWARD, 2, x0);
    x0 = h.element(matrix, TurnMatrix::UP, 0);
    x4 = mul(x4, x0);
    x4 = add(x4, x1);
    x1 = mul(h.element(part, ItemPart::AXIS, 2), x6);
    x4 = add(x4, x1);
    x1 = sub(ONE, x7);
    x4 = mul(x4, x1);
    x1 = h.element(part, ItemPart::AXIS, 2);
    x2 = sub(x2, x3);
    x3 = mul(h.element(part, ItemPart::AXIS, 0), x6);
    x6 = h.element(part, ItemPart::AXIS, 1);
    x1 = mul(x1, x0);
    x3 = sub(x3, x1);
    x1 = mul(h.element(part, ItemPart::AXIS, 0), x5);
    x5 = h.element(part, ItemPart::AXIS, 0);
    x6 = mul(x6, x0);
    x6 = sub(x6, x1);
    x1 = mul(h.element(part, ItemPart::AXIS, 2), h.element(matrix, TurnMatrix::UP, 1));
    x0 = mul(x0, x7);
    x5 = mul(x5, x4);
    x5 = add(x5, x0);
    x0 = mul(h.element(part, ItemPart::AXIS, 1), h.element(matrix, TurnMatrix::UP, 2));
    x1 = sub(x1, x0);
    x0 = h.field(part, ItemPart::TURN_SIN);
    x1 = mul(x1, x0);
    x5 = sub(x5, x1);
    x1 = mul(h.element(part, ItemPart::AXIS, 1), x4);
    x0 = x7;
    x7 = mul(h.element(matrix, TurnMatrix::UP, 1), x0);
    x1 = add(x1, x7);
    x7 = h.field(part, ItemPart::TURN_SIN);
    x3 = mul(x3, x7);
    x1 = sub(x1, x3);
    x3 = mul(h.element(part, ItemPart::AXIS, 2), x4);
    x4 = mul(h.element(matrix, TurnMatrix::UP, 2), x0);
    x6 = mul(x6, x7);
    x7 = h.element(matrix, TurnMatrix::FORWARD, 0);
    x3 = add(x3, x4);
    x3 = sub(x3, x6);
    x6 = h.element(matrix, TurnMatrix::FORWARD, 2);
    // The turned forward (`x7`, `x2`, `x6`) and up (`x5`, `x1`, `x3`):
    // left is up crossed with forward, forward is left crossed with up.
    x0 = mul(x1, x6);
    x4 = mul(x3, x2);
    x0 = sub(x0, x4);
    x6 = mul(x6, x5);
    x4 = mul(x3, x7);
    x4 = sub(x4, x6);
    x6 = mul(x1, x7);
    x2 = mul(x2, x5);
    x2 = sub(x2, x6);
    x7 = mul(x2, x1);
    h.set_element(matrix, TurnMatrix::UP, 1, x1);
    h.set_element(matrix, TurnMatrix::LEFT, 2, x2);
    x6 = mul(x4, x3);
    h.set_element(matrix, TurnMatrix::UP, 2, x3);
    h.set_element(matrix, TurnMatrix::LEFT, 1, x4);
    x2 = mul(x2, x5);
    x3 = mul(x3, x0);
    x1 = mul(x1, x0);
    x4 = mul(x4, x5);
    x6 = sub(x6, x7);
    x2 = sub(x2, x3);
    x1 = sub(x1, x4);
    h.set_element(matrix, TurnMatrix::UP, 0, x5);
    h.set_element(matrix, TurnMatrix::LEFT, 0, x0);
    h.set_element(matrix, TurnMatrix::FORWARD, 0, x6);
    h.set_element(matrix, TurnMatrix::FORWARD, 1, x2);
    h.set_element(matrix, TurnMatrix::FORWARD, 2, x1);
    for axis in [TurnMatrix::FORWARD, TurnMatrix::LEFT, TurnMatrix::UP] {
        h.call("item follow 30bf0", GuestCall::new(callee::NORMALIZE).eax(axis.at(matrix))).await;
    }
    let block = s.ebx;
    s.ebx = object;
    let call = GuestCall::new(callee::MARKER_PLACE).eax(block).edx(matrix).ebx(object).args([block, matrix]);
    h.call("item follow b92d0", call).await;
}

/// `10c55e..10c79a`: the body's forward and up turned in place.
fn body_turn<H: FollowHost>(h: &mut H, body: u32) {
    let part = kind_part(body);
    // Forward, `+70`.
    let mut x2 = mul(h.element(part, ItemPart::AXIS, 0), h.element(body, ObjectCore::FORWARD, 0));
    let mut x0 = mul(h.element(body, ObjectCore::FORWARD, 1), h.element(part, ItemPart::AXIS, 1));
    let mut x1 = h.field(part, ItemPart::TURN_COS);
    let mut x3 = mul(h.element(body, ObjectCore::FORWARD, 0), h.element(part, ItemPart::AXIS, 2));
    let mut x5 = mul(h.element(body, ObjectCore::FORWARD, 1), h.element(part, ItemPart::AXIS, 0));
    let x4 = h.field(part, ItemPart::TURN_SIN);
    x0 = add(x0, x2);
    x2 = mul(h.element(part, ItemPart::AXIS, 2), h.element(body, ObjectCore::FORWARD, 2));
    let mut x6 = h.element(body, ObjectCore::FORWARD, 0);
    let mut x7 = mul(h.element(body, ObjectCore::FORWARD, 2), h.element(part, ItemPart::AXIS, 1));
    x0 = add(x0, x2);
    x2 = sub(ONE, x1);
    x0 = mul(x0, x2);
    x2 = mul(h.element(part, ItemPart::AXIS, 0), h.element(body, ObjectCore::FORWARD, 2));
    x6 = mul(x6, x1);
    x2 = sub(x2, x3);
    x3 = mul(h.element(body, ObjectCore::FORWARD, 0), h.element(part, ItemPart::AXIS, 1));
    x3 = sub(x3, x5);
    x5 = mul(h.element(part, ItemPart::AXIS, 0), x0);
    x5 = add(x5, x6);
    x6 = mul(h.element(body, ObjectCore::FORWARD, 1), h.element(part, ItemPart::AXIS, 2));
    x6 = sub(x6, x7);
    x6 = mul(x6, x4);
    x5 = sub(x5, x6);
    h.set_element(body, ObjectCore::FORWARD, 0, x5);
    x5 = mul(h.element(body, ObjectCore::FORWARD, 1), x1);
    x1 = mul(x1, h.element(body, ObjectCore::FORWARD, 2));
    x6 = mul(x0, h.element(part, ItemPart::AXIS, 1));
    x5 = add(x5, x6);
    x2 = mul(x2, x4);
    x5 = sub(x5, x2);
    h.set_element(body, ObjectCore::FORWARD, 1, x5);
    x0 = mul(x0, h.element(part, ItemPart::AXIS, 2));
    x1 = add(x1, x0);
    x3 = mul(x3, x4);
    x1 = sub(x1, x3);
    h.set_element(body, ObjectCore::FORWARD, 2, x1);

    // Up, `+7c`.
    let mut x0 = mul(h.element(body, ObjectCore::UP, 2), h.element(part, ItemPart::AXIS, 2));
    let mut x1 = mul(h.element(part, ItemPart::AXIS, 1), h.element(body, ObjectCore::UP, 1));
    let x3 = h.field(part, ItemPart::TURN_COS);
    let mut x2 = mul(h.element(body, ObjectCore::UP, 0), h.element(part, ItemPart::AXIS, 2));
    let mut x5 = mul(h.element(body, ObjectCore::UP, 1), h.element(part, ItemPart::AXIS, 0));
    let x4 = h.field(part, ItemPart::TURN_SIN);
    x7 = h.element(body, ObjectCore::UP, 2);
    x0 = add(x0, x1);
    x1 = mul(h.element(body, ObjectCore::UP, 0), h.element(part, ItemPart::AXIS, 0));
    x0 = add(x0, x1);
    x1 = sub(ONE, x3);
    x0 = mul(x0, x1);
    x1 = mul(h.element(body, ObjectCore::UP, 2), h.element(part, ItemPart::AXIS, 0));
    x1 = sub(x1, x2);
    x2 = mul(h.element(part, ItemPart::AXIS, 1), h.element(body, ObjectCore::UP, 0));
    x2 = sub(x2, x5);
    x5 = mul(x3, h.element(body, ObjectCore::UP, 0));
    x6 = mul(x0, h.element(part, ItemPart::AXIS, 0));
    x5 = add(x5, x6);
    x6 = mul(h.element(body, ObjectCore::UP, 1), h.element(part, ItemPart::AXIS, 2));
    x7 = mul(x7, h.element(part, ItemPart::AXIS, 1));
    x6 = sub(x6, x7);
    x6 = mul(x6, x4);
    x5 = sub(x5, x6);
    h.set_element(body, ObjectCore::UP, 0, x5);
    x5 = h.element(part, ItemPart::AXIS, 1);
    x1 = mul(x1, x4);
    x5 = mul(x5, x0);
    x6 = mul(x3, h.element(body, ObjectCore::UP, 1));
    x5 = add(x5, x6);
    x5 = sub(x5, x1);
    x1 = h.element(body, ObjectCore::UP, 2);
    h.set_element(body, ObjectCore::UP, 1, x5);
    x0 = mul(x0, h.element(part, ItemPart::AXIS, 2));
    x1 = mul(x1, x3);
    x1 = add(x1, x0);
    x2 = mul(x2, x4);
    x1 = sub(x1, x2);
    h.set_element(body, ObjectCore::UP, 2, x1);
}
