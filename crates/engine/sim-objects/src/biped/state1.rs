//! The state 3 step's sub-state 1 (body `+34b`) as typed kernels
//! (docs/engine/sim-world/sim-world-design.md, slice K3), transcribed from
//! the disassembly: the entry `e16b0` that `e0ef0` makes from sub-state 0,
//! and the periodic `e1a80` and tick `e0e00` it runs each tick after. Every
//! guest callee stays one [`Callout`] with the registers and stack
//! arguments retail sets, but `e1b60`, which both `e16b0` and `e1a80` call
//! as Rust ([`super::place`]) at the `ESP` retail's call gives it; the
//! frames are retail's, so a callee handed a pointer into one reads what
//! retail wrote there.
//!
//! | Kernel | In | Out |
//! |---|---|---|
//! | [`animation_start`] (`e16b0`) | stack: object; `ret 4` | `al` |
//! | [`periodic`] (`e1a80`) | `eax` object | none |
//! | [`tick`] (`e0e00`) | `eax` object | none |
//!
//! `e16b0` takes the biped's position (`b9dd0`) plus the offset of its
//! entry in the definition's `+288` table (128 bytes an entry, indexed by
//! the byte `+3ff`), lifts the body's `+6c` and every record of its
//! `+116` list by `[45dcc8]` when the flags `+348` have bit 9, requests the
//! object (`1c3770`) and, when the unit's flags (`+4` bit 11) allow it,
//! asks `e1b60` with the position and the entry's `+2c`: its `al` is the
//! answer. With `+c0` bit 6 it calls `b8840` first and `1d1540` on the unit
//! after, setting `+c0` bit 6 again; a yes in state 3 stamps the tick in
//! `+448` and runs the tick. A live object with a `+112` word sets the
//! header bit `+4` `20000000`.
//!
//! `e1a80` (sub-state 1, a unit whose `+4` has bit 11 and whose `+18` names
//! one of its `+74` records) hands `e1b60` the record's node position
//! (`[[+70] + i * 96 + 40] + 3c] + 70`) and the weight `1d1230` answers.
//!
//! `e0e00` (state 3, the same unit bit) weighs the fade `1ec5f0` of the
//! record at `+3ec` by one of four constants (the handle's low two bits)
//! and hands the weight to `1d35d0` for each of the unit's `+80` channels.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::sse::Sse;

const NONE: u32 = u32::MAX;

/// Bytes of `e16b0`'s frame below the entry's `ESP`: `0x18` of locals and
/// three saved registers.
pub const START_FRAME_BYTES: u32 = 0x24;
/// Bytes of `e1a80`'s and `e0e00`'s frames: `0x10` or `0x14` of locals and
/// `edi`.
pub const PERIODIC_FRAME_BYTES: u32 = 0x14;
pub const TICK_FRAME_BYTES: u32 = 0x18;

/// The guest functions, globals and constants.
pub mod addr {
    pub const POSITION: u32 = 0x000b_9dd0;
    pub const F_B8840: u32 = 0x000b_8840;
    pub const REQUEST: u32 = 0x001c_3770;
    /// `e1b60 (object: edi, stack: &position, weight) -> eax`; `ret 8`: in
    /// Rust, `biped::place::place`.
    pub const PLACE: u32 = 0x000e_1b60;
    /// `1d1540 (unit: ecx)`.
    pub const UNIT_RESET: u32 = 0x001d_1540;
    /// `1d1230 (index: eax, unit: ecx) -> xmm0`.
    pub const RECORD_WEIGHT: u32 = 0x001d_1230;
    /// `1ec5f0 (record: eax) -> xmm0`.
    pub const FADE: u32 = 0x001e_c5f0;
    /// `1d35d0 (channel: eax, unit: ecx, stack: weight)`; `ret 4`.
    pub const CHANNEL_WEIGHT: u32 = 0x001d_35d0;
    /// The unit table's pointer (`+44` its rows, 160 bytes each).
    pub const UNITS: u32 = 0x0051_e9b8;
    /// The tick record's pointer; `+8` is the tick.
    pub const CLOCK: u32 = 0x0051_0c54;
    /// The lift of `+6c` and the records.
    pub const K_LIFT: u32 = 0x0045_dcc8;
    /// `1.0` and the four channel weights `e0e00` picks from.
    pub const K_ONE: u32 = 0x0045_dbc0;
    pub const K_W0: u32 = 0x0045_dc0c;
    pub const K_W2: u32 = 0x0045_e0ac;
    pub const K_W3: u32 = 0x0045_e0a8;
}
use addr::*;

/// The unit row an index word names: `[[51e9b8] + 44] + (i & ffff) * 160`.
pub(super) fn unit_row<H: GuestMem>(h: &H, index: u32) -> u32 {
    let rows = h.read_u32(h.read_u32(UNITS).wrapping_add(0x44));
    (index & 0xffff).wrapping_mul(160).wrapping_add(rows)
}

/// The body through the header offset retail keeps in a frame slot.
fn body_at<H: GuestMem>(h: &H, header_off: u32) -> u32 {
    h.read_u32(h.header(Datum(0)).wrapping_add(header_off).wrapping_add(8))
}

/// `e16b0 (object: stack 0) -> al`; `ret 4`. `entry` is the callee's `ESP`
/// at its first instruction. `A` is `ESP` after the three saved registers:
/// `A + 10` the header offset, `A + 14` the entry's `+2c`, `A + e` the
/// answer, `A + f` the `+c0` bit, `A + 18` the position.
pub async fn animation_start<H: Callout>(h: &mut H, entry: u32, object: u32) -> u8 {
    let a = entry.wrapping_sub(START_FRAME_BYTES);
    // `esi` is pushed below `A` from the position call on.
    h.enter(a.wrapping_sub(4));
    let l = move |o: u32| a.wrapping_add(o);
    let header_off = (object & 0xffff).wrapping_mul(12);
    h.write_u32(l(0x10), header_off);
    let body = body_at(h, header_off);
    let def = h.definition(h.read_u32(body));
    let table = h.read_u32(def.wrapping_add(0x288));
    let index = u32::from(h.read_u8(body.wrapping_add(0x3ff))) << 7;
    let weight = h.read_u32(index.wrapping_add(table).wrapping_add(0x2c));
    let anim = index.wrapping_add(table);
    let mut edi = unit_row(h, h.read_u32(body.wrapping_add(0xb4)));
    let bit6 = (h.read_u8(body.wrapping_add(0xc0)) >> 6) & 1;
    h.write_u32(l(0x14), weight);
    h.write_u8(l(0xf), bit6);
    h.write_u8(l(0xe), 0);
    if bit6 != 0 {
        h.call("biped animation start b8840", GuestCall::new(F_B8840).eax(object).ebx(body).edi(edi)).await;
    }
    let pos = l(0x18);
    h.call("biped animation start position b9dd0", GuestCall::new(POSITION).eax(object).esi(pos)).await;
    let mut s = Sse::new();
    for i in 0..3 {
        let at = pos.wrapping_add(4 * i);
        let v = s.add(h.f32_at(anim.wrapping_add(0x70 + 4 * i)), h.f32_at(at));
        h.put_f32(at, v);
    }
    if (u32::from(h.read_u16(body.wrapping_add(0x348))) >> 9) & 1 != 0 {
        let b = body_at(h, h.read_u32(l(0x10)));
        let bytes = h.read_u16(b.wrapping_add(0x114)) as i16 as i32 as u32;
        let lift = h.f32_at(K_LIFT);
        let list = (h.read_u16(b.wrapping_add(0x116)) as i16 as i32 as u32).wrapping_add(b);
        // `mul` by `4ec4ec4f`, then `shr edx, 4`: the byte count over 52.
        let n = ((u64::from(bytes) * 0x4ec4_ec4f) >> 36) as u32;
        let v = s.add(h.f32_at(body.wrapping_add(0x6c)), lift);
        h.put_f32(body.wrapping_add(0x6c), v);
        if n as i32 > 0 {
            let mut p = list.wrapping_add(0x30);
            for _ in 0..n {
                let v = s.add(h.f32_at(p), lift);
                h.put_f32(p, v);
                p = p.wrapping_add(0x34);
            }
        }
    }
    h.call("biped animation start request 1c3770", GuestCall::new(REQUEST).args([object, 0])).await;
    let mut al = if (h.read_u32(edi.wrapping_add(4)) >> 11) & 1 != 0 {
        let weight = h.read_u32(l(0x14));
        edi = object;
        // `e1b60`, in Rust: `push weight; push &position; call` below `A - 4`.
        // Then back at `A - 4` for `1d1540`, on a host whose lowest frame
        // can rise (one whose lowest only falls keeps it below `e1b60`'s
        // frame; `1d1540` takes no stack arguments).
        let eax = super::place::place(h, a.wrapping_sub(0x10), object, body, pos, pos, weight).await;
        h.enter(a.wrapping_sub(4));
        h.write_u8(l(0xe), eax as u8);
        eax as u8
    } else {
        h.read_u8(l(0xe))
    };
    if h.read_u8(l(0xf)) != 0 {
        let esi = body_at(h, h.read_u32(l(0x10)));
        let index = h.read_u32(esi.wrapping_add(0xb4));
        if index != NONE {
            let rows = h.read_u32(h.read_u32(UNITS).wrapping_add(0x44));
            let unit = unit_row(h, index);
            h.call("biped animation start unit 1d1540", GuestCall::new(UNIT_RESET).eax(rows).ecx(unit).ebx(body).esi(esi).edi(edi)).await;
            al = h.read_u8(l(0xe));
        }
        h.write_u8(esi.wrapping_add(0xc0), h.read_u8(esi.wrapping_add(0xc0)) | 0x40);
    }
    if al == 0 {
        return al;
    }
    if h.read_u8(body.wrapping_add(0x3dc)) == 3 {
        let now = h.read_u32(h.read_u32(CLOCK).wrapping_add(8));
        h.write_u32(body.wrapping_add(0x448), now);
        // `esi` is popped: the call's `ESP` is `A`.
        tick(h, a.wrapping_sub(4), object).await;
        al = h.read_u8(l(0xe));
    }
    if object != NONE {
        let b = body_at(h, h.read_u32(l(0x10)));
        if h.read_u16(b.wrapping_add(0x112)) != 0xffff {
            h.write_u32(b.wrapping_add(4), h.read_u32(b.wrapping_add(4)) | 0x2000_0000);
        }
    }
    al
}

/// `e1a80 (object: eax)`. `B` is `ESP` after `edi`: the weight at `B + 4`,
/// the node position at `B + 8`.
pub async fn periodic<H: Callout>(h: &mut H, entry: u32, object: u32) {
    let b = entry.wrapping_sub(PERIODIC_FRAME_BYTES);
    h.enter(b.wrapping_sub(8));
    let l = move |o: u32| b.wrapping_add(o);
    let body = h.body(Datum(object));
    if h.read_u8(body.wrapping_add(0x34b)) != 1 {
        return;
    }
    let index = h.read_u32(body.wrapping_add(0xb4));
    if index == NONE {
        return;
    }
    let unit = unit_row(h, index);
    // The unit's record byte `+18`: none when negative or past `+74`.
    let byte = h.read_u8(unit.wrapping_add(0x18)) as i8;
    let record = if byte < 0 || i32::from(byte) >= h.read_u32(unit.wrapping_add(0x74)) as i32 { NONE } else { i32::from(byte) as u32 };
    if (h.read_u32(unit.wrapping_add(4)) >> 11) & 1 == 0 || record == NONE {
        return;
    }
    let r = h.call("biped periodic weight 1d1230", GuestCall::new(RECORD_WEIGHT).eax(record).ecx(unit)).await;
    let nodes = h.read_u32(unit.wrapping_add(0x70));
    let node = h.read_u32(h.read_u32(record.wrapping_mul(96).wrapping_add(nodes).wrapping_add(0x40)).wrapping_add(0x3c));
    let (y, x) = (h.read_u32(node.wrapping_add(0x74)), h.read_u32(node.wrapping_add(0x70)));
    h.write_u32(l(4), r.xmm0 as u32);
    let z = h.read_u32(node.wrapping_add(0x78));
    let weight = h.read_u32(l(4));
    h.write_u32(l(8), x);
    h.write_u32(l(0xc), y);
    h.write_u32(l(0x10), z);
    // `e1b60`, in Rust: two pushes below `B - 8`, and the call.
    super::place::place(h, b.wrapping_sub(0x14), object, record, unit, l(8), weight).await;
}

/// `e0e00 (object: eax)`. `B` is `ESP` after `edi`: the weight at `B + 4`,
/// the four constants at `B + 8`.
pub async fn tick<H: Callout>(h: &mut H, entry: u32, object: u32) {
    let b = entry.wrapping_sub(TICK_FRAME_BYTES);
    h.enter(b.wrapping_sub(8));
    let l = move |o: u32| b.wrapping_add(o);
    let body = h.body(Datum(object));
    if h.read_u8(body.wrapping_add(0x3dc)) != 3 {
        return;
    }
    let index = h.read_u32(body.wrapping_add(0xb4));
    if index == NONE {
        return;
    }
    let unit = unit_row(h, index);
    if (h.read_u32(unit.wrapping_add(4)) >> 11) & 1 == 0 {
        return;
    }
    let one = h.f32_at(K_ONE);
    let w0 = h.read_u32(K_W0);
    h.write_u32(l(8), w0);
    let w2 = h.read_u32(K_W2);
    h.write_u32(l(0x10), w2);
    let w3 = h.read_u32(K_W3);
    h.put_f32(l(0xc), one);
    h.write_u32(l(0x14), w3);
    let r = h.call("biped tick fade 1ec5f0", GuestCall::new(FADE).eax(body.wrapping_add(0x3ec))).await;
    let count = h.read_u32(unit.wrapping_add(0x80));
    let mut s = Sse::new();
    let w = s.sub(one, f32::from_bits(r.xmm0 as u32));
    let w = s.mul(w, h.f32_at(l(8 + 4 * (object & 3))));
    let w = s.add(w, one);
    h.put_f32(l(4), w);
    if count as i32 <= 0 {
        return;
    }
    let weight = h.read_u32(l(4));
    let mut i = 0u32;
    loop {
        let c = GuestCall::new(CHANNEL_WEIGHT).eax(i).ecx(unit).ebx(weight).esi(unit).edi(i).args([weight]);
        h.call("biped tick channel 1d35d0", c).await;
        let count = h.read_u32(unit.wrapping_add(0x80));
        i = i.wrapping_add(1);
        if (i as i32) >= (count as i32) {
            break;
        }
    }
}
