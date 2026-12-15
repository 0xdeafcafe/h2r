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

use super::follow::{FollowHost, St, add, addr, mul, sub};

/// `[45dbc0]`, `1.0`.
const ONE: f32 = 1.0;
/// The node marker's name and flags (`b8d30`'s stack 1 and 2).
const MARKER_NAME: u32 = 0x0c00_00c1;
/// The marker's matrix in its block, and where the frame copies it.
const MARKER_MATRIX: u32 = 0x38;
const MATRIX: u32 = 0x58;

/// `10c217`.
pub(super) async fn turn<H: FollowHost>(h: &mut H, s: &mut St) {
    let (f, body, object) = (s.f, s.body, s.object);
    if h.read_u8(body.wrapping_add(0x12c)) >> 4 & 1 == 0 {
        return;
    }
    let mut marker = false;
    if h.read_u8(body.wrapping_add(0xc1)) & 1 != 0 {
        s.ebx = f + 0xcc;
        let call = GuestCall::new(addr::MARKER).ecx(0).ebx(f + 0xcc).args([object, MARKER_NAME, 1]);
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
    let up = body.wrapping_add(0x7c);
    h.call("item follow 30bf0", GuestCall::new(addr::NORMALIZE).eax(up)).await;
    let b = |h: &H, o: u32| h.f32_at(body.wrapping_add(o));
    let mut x1 = mul(b(h, 0x78), b(h, 0x80));
    let mut x0 = mul(b(h, 0x74), b(h, 0x84));
    let mut x2 = mul(b(h, 0x70), b(h, 0x84));
    let mut x3 = mul(b(h, 0x80), b(h, 0x70));
    let mut x4 = b(h, 0x7c);
    let mut x5 = b(h, 0x84);
    x1 = sub(x1, x0);
    x0 = mul(b(h, 0x78), b(h, 0x7c));
    x2 = sub(x2, x0);
    x0 = mul(b(h, 0x7c), b(h, 0x74));
    x0 = sub(x0, x3);
    x3 = mul(x1, b(h, 0x80));
    x4 = mul(x4, x2);
    x3 = sub(x3, x4);
    x4 = b(h, 0x7c);
    x5 = mul(x5, x1);
    x1 = b(h, 0x84);
    x4 = mul(x4, x0);
    x0 = mul(x0, b(h, 0x80));
    x1 = mul(x1, x2);
    x4 = sub(x4, x5);
    x1 = sub(x1, x0);
    h.put_f32(body.wrapping_add(0x70), x1);
    h.put_f32(body.wrapping_add(0x74), x4);
    h.put_f32(body.wrapping_add(0x78), x3);
    let forward = body.wrapping_add(0x70);
    s.eax = h.call("item follow 30bf0", GuestCall::new(addr::NORMALIZE).eax(forward)).await.eax;
}

/// `10c255..10c559`: the marker's matrix turned, made orthonormal and
/// handed to `b92d0`.
async fn marker_turn<H: FollowHost>(h: &mut H, s: &mut St) {
    let (f, body, object) = (s.f, s.body, s.object);
    let b = |h: &H, o: u32| h.f32_at(body.wrapping_add(o));
    let m = |h: &H, o: u32| h.f32_at(f + o);
    let mut x2 = b(h, 0x168);
    // `rep movsd`: thirteen dwords of the marker's matrix.
    for i in 0..13 {
        let w = h.read_u32(f + 0xcc + MARKER_MATRIX + 4 * i);
        h.write_u32(f + MATRIX + 4 * i, w);
    }
    let mut x1 = m(h, 0x5c);
    let mut x5 = m(h, 0x60);
    let mut x6 = m(h, 0x64);
    let mut x0 = mul(x1, b(h, 0x158));
    let mut x4 = mul(x1, b(h, 0x160));
    let mut x3 = mul(x5, b(h, 0x15c));
    x0 = add(x0, x3);
    x3 = mul(x6, b(h, 0x160));
    x0 = add(x0, x3);
    x3 = sub(ONE, x2);
    x0 = mul(x0, x3);
    x3 = mul(x6, b(h, 0x158));
    x3 = sub(x3, x4);
    x4 = mul(x1, b(h, 0x15c));
    x1 = mul(x1, x2);
    x2 = mul(x0, b(h, 0x158));
    x1 = add(x1, x2);
    let mut x7 = mul(x5, b(h, 0x158));
    x4 = sub(x4, x7);
    x7 = mul(x6, b(h, 0x15c));
    x2 = mul(x5, b(h, 0x160));
    x2 = sub(x2, x7);
    x7 = b(h, 0x164);
    x2 = mul(x2, x7);
    x1 = sub(x1, x2);
    h.put_f32(f + 0x5c, x1);
    x1 = b(h, 0x168);
    x6 = mul(x6, x1);
    x5 = mul(x5, x1);
    x2 = x0;
    x0 = mul(x0, b(h, 0x160));
    x2 = mul(x2, b(h, 0x15c));
    x4 = mul(x4, x7);
    x0 = add(x0, x6);
    x6 = m(h, 0x7c);
    x0 = sub(x0, x4);
    x4 = b(h, 0x158);
    x3 = mul(x3, x7);
    x7 = x1;
    x1 = b(h, 0x15c);
    x2 = add(x2, x5);
    x5 = m(h, 0x78);
    x1 = mul(x1, x5);
    h.put_f32(f + 0x64, x0);
    x0 = m(h, 0x74);
    x4 = mul(x4, x0);
    x4 = add(x4, x1);
    x1 = mul(b(h, 0x160), x6);
    x4 = add(x4, x1);
    x1 = sub(ONE, x7);
    x4 = mul(x4, x1);
    x1 = b(h, 0x160);
    x2 = sub(x2, x3);
    x3 = mul(b(h, 0x158), x6);
    x6 = b(h, 0x15c);
    x1 = mul(x1, x0);
    x3 = sub(x3, x1);
    x1 = mul(b(h, 0x158), x5);
    x5 = b(h, 0x158);
    x6 = mul(x6, x0);
    x6 = sub(x6, x1);
    x1 = mul(b(h, 0x160), m(h, 0x78));
    x0 = mul(x0, x7);
    x5 = mul(x5, x4);
    x5 = add(x5, x0);
    x0 = mul(b(h, 0x15c), m(h, 0x7c));
    x1 = sub(x1, x0);
    x0 = b(h, 0x164);
    x1 = mul(x1, x0);
    x5 = sub(x5, x1);
    x1 = mul(b(h, 0x15c), x4);
    x0 = x7;
    x7 = mul(m(h, 0x78), x0);
    x1 = add(x1, x7);
    x7 = b(h, 0x164);
    x3 = mul(x3, x7);
    x1 = sub(x1, x3);
    x3 = mul(b(h, 0x160), x4);
    x4 = mul(m(h, 0x7c), x0);
    x6 = mul(x6, x7);
    x7 = m(h, 0x5c);
    x3 = add(x3, x4);
    x3 = sub(x3, x6);
    x6 = m(h, 0x64);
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
    h.put_f32(f + 0x78, x1);
    h.put_f32(f + 0x70, x2);
    x6 = mul(x4, x3);
    h.put_f32(f + 0x7c, x3);
    h.put_f32(f + 0x6c, x4);
    x2 = mul(x2, x5);
    x3 = mul(x3, x0);
    x1 = mul(x1, x0);
    x4 = mul(x4, x5);
    x6 = sub(x6, x7);
    x2 = sub(x2, x3);
    x1 = sub(x1, x4);
    h.put_f32(f + 0x74, x5);
    h.put_f32(f + 0x68, x0);
    h.put_f32(f + 0x5c, x6);
    h.put_f32(f + 0x60, x2);
    h.put_f32(f + 0x64, x1);
    for at in [0x5c, 0x68, 0x74] {
        h.call("item follow 30bf0", GuestCall::new(addr::NORMALIZE).eax(f + at)).await;
    }
    let block = s.ebx;
    s.ebx = object;
    let call = GuestCall::new(addr::MARKER_PLACE).eax(block).edx(f + MATRIX).ebx(object).args([block, f + MATRIX]);
    h.call("item follow b92d0", call).await;
}

/// `10c55e..10c79a`: the body's forward and up turned in place.
fn body_turn<H: FollowHost>(h: &mut H, body: u32) {
    let b = |h: &H, o: u32| h.f32_at(body.wrapping_add(o));
    // Forward, `+70`.
    let mut x2 = mul(b(h, 0x158), b(h, 0x70));
    let mut x0 = mul(b(h, 0x74), b(h, 0x15c));
    let mut x1 = b(h, 0x168);
    let mut x3 = mul(b(h, 0x70), b(h, 0x160));
    let mut x5 = mul(b(h, 0x74), b(h, 0x158));
    let x4 = b(h, 0x164);
    x0 = add(x0, x2);
    x2 = mul(b(h, 0x160), b(h, 0x78));
    let mut x6 = b(h, 0x70);
    let mut x7 = mul(b(h, 0x78), b(h, 0x15c));
    x0 = add(x0, x2);
    x2 = sub(ONE, x1);
    x0 = mul(x0, x2);
    x2 = mul(b(h, 0x158), b(h, 0x78));
    x6 = mul(x6, x1);
    x2 = sub(x2, x3);
    x3 = mul(b(h, 0x70), b(h, 0x15c));
    x3 = sub(x3, x5);
    x5 = mul(b(h, 0x158), x0);
    x5 = add(x5, x6);
    x6 = mul(b(h, 0x74), b(h, 0x160));
    x6 = sub(x6, x7);
    x6 = mul(x6, x4);
    x5 = sub(x5, x6);
    h.put_f32(body.wrapping_add(0x70), x5);
    x5 = mul(b(h, 0x74), x1);
    x1 = mul(x1, b(h, 0x78));
    x6 = mul(x0, b(h, 0x15c));
    x5 = add(x5, x6);
    x2 = mul(x2, x4);
    x5 = sub(x5, x2);
    h.put_f32(body.wrapping_add(0x74), x5);
    x0 = mul(x0, b(h, 0x160));
    x1 = add(x1, x0);
    x3 = mul(x3, x4);
    x1 = sub(x1, x3);
    h.put_f32(body.wrapping_add(0x78), x1);

    // Up, `+7c`.
    let mut x0 = mul(b(h, 0x84), b(h, 0x160));
    let mut x1 = mul(b(h, 0x15c), b(h, 0x80));
    let x3 = b(h, 0x168);
    let mut x2 = mul(b(h, 0x7c), b(h, 0x160));
    let mut x5 = mul(b(h, 0x80), b(h, 0x158));
    let x4 = b(h, 0x164);
    x7 = b(h, 0x84);
    x0 = add(x0, x1);
    x1 = mul(b(h, 0x7c), b(h, 0x158));
    x0 = add(x0, x1);
    x1 = sub(ONE, x3);
    x0 = mul(x0, x1);
    x1 = mul(b(h, 0x84), b(h, 0x158));
    x1 = sub(x1, x2);
    x2 = mul(b(h, 0x15c), b(h, 0x7c));
    x2 = sub(x2, x5);
    x5 = mul(x3, b(h, 0x7c));
    x6 = mul(x0, b(h, 0x158));
    x5 = add(x5, x6);
    x6 = mul(b(h, 0x80), b(h, 0x160));
    x7 = mul(x7, b(h, 0x15c));
    x6 = sub(x6, x7);
    x6 = mul(x6, x4);
    x5 = sub(x5, x6);
    h.put_f32(body.wrapping_add(0x7c), x5);
    x5 = b(h, 0x15c);
    x1 = mul(x1, x4);
    x5 = mul(x5, x0);
    x6 = mul(x3, b(h, 0x80));
    x5 = add(x5, x6);
    x5 = sub(x5, x1);
    x1 = b(h, 0x84);
    h.put_f32(body.wrapping_add(0x80), x5);
    x0 = mul(x0, b(h, 0x160));
    x1 = mul(x1, x3);
    x1 = add(x1, x0);
    x2 = mul(x2, x4);
    x1 = sub(x1, x2);
    h.put_f32(body.wrapping_add(0x84), x1);
}
