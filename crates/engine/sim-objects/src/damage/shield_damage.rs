//! The damage instance's shield step `d9110` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Damage effect
//! callouts"), transcribed from `h2 disasm`. Every callee is a
//! [`Callout`]; none runs below another kernel's frame, so each is made at
//! retail's `ESP`.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `d9110` | stack: object, damage definition, record, the instance's `0x34`-byte frame; `ret 10` | none (`eax` unread) |
//!
//! The frame: `+4` the damage information, `+1c` the amount left, `+20`
//! the shield's share, `+30` flags. The body: `+f0` the shield vitality,
//! `+104` the shield's stun ticks (`7fff` holds them), `+10a` flags. The
//! information: `+94` and `+a0` thresholds, `+98` the stun time, `+a8` the
//! effect, `+cc` a globals row. The frame below the entry `ESP` (`e`) is
//! `0x20` bytes; `d5d80` is handed the dword at `e-8` with its low byte
//! set, and retail leaves the stun time's product and its ticks in the
//! definition's and the record's argument slots (`e+8`, `e+c`).
//!
//! `188690` and `1e4a10` touch no `xmm` register, so the values retail
//! keeps in `xmm1`, `xmm4`, `xmm5` and `xmm6` across them are the kernel's.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::guest::{ONE, SMALL, unit_kind};
use super::section;
use crate::callout::Callout;
use crate::sse::Sse;

pub const NORM: u32 = 0x000d_5d80;
pub const ROW: u32 = 0x0018_8690;
pub const EFFECT_SCALE: u32 = 0x000d_5bc0;
pub const SHIELD_DEPLETED: u32 = 0x000d_6a70;
pub const RECHARGE_EFFECT: u32 = 0x0017_6780;
pub const ACTOR_DEFINITION: u32 = 0x001e_4a10;
pub const ATTACH: u32 = 0x000b_58c0;

/// The guest functions the kernel calls, for the lift's keep list.
pub const CALLS: &[u32] = &[NORM, ROW, EFFECT_SCALE, SHIELD_DEPLETED, RECHARGE_EFFECT, ACTOR_DEFINITION, ATTACH];

/// The actor table's pointer (`+44` its data, `0x888`-byte actors).
pub const ACTORS: u32 = 0x004f_55f0;
/// The frame below the entry `ESP`: `sub esp, 10` and four pushes.
pub const SHIELD_FRAME: u32 = 0x20;

/// `d9110 (object, definition, record, frame)`, entered at `e`: the
/// amount (`a`, what is left) and the shield's part (`b`) start at the
/// frame's amount; a body with bit 4 of `+10a` leaves nothing, one with
/// bit 7 the amount as it was. Otherwise the shield (`+f0`, at least 0)
/// takes `b` times the row's scale (`d5bc0`) over its norm (`d5d80`); a
/// shield taken to 0 or below gives back what it lacked and runs the
/// depleted step (`d6a70`); the effect (`176780`) and the stun ticks
/// follow the information's thresholds; then the attach (`b58c0`) and `a`
/// back into the frame.
pub async fn shield_damage<H: Callout + Send>(h: &mut H, e: u32, object: u32, def: u32, record: u32, frame: u32) {
    let s = e.wrapping_sub(SHIELD_FRAME);
    h.enter(s);
    let mut sse = Sse::new();
    let header = h.header(Datum(object));
    let body = h.read_u32(header.wrapping_add(8));
    let amount = h.f32_at(frame.wrapping_add(0x1c));
    let a = amount;
    let mut b = if amount > 0.0 { amount } else { 0.0 };
    let f0 = h.f32_at(body.wrapping_add(0xf0));
    let shield = if f0 > 0.0 { f0 } else { 0.0 };
    h.put_f32(body.wrapping_add(0xf0), shield);
    if shield == 0.0 {
        b = 0.0;
    }
    let flags = h.read_u16(body.wrapping_add(0x10a));
    let left = if (flags >> 4) & 1 != 0 {
        0.0
    } else if (flags >> 7) & 1 != 0 {
        amount
    } else {
        step(h, &mut sse, s, object, def, record, frame, body, a, b).await
    };
    let attached = h.read_u32(h.body(Datum(object)).wrapping_add(0xd4));
    if attached != u32::MAX {
        h.call("damage shield attach b58c0", GuestCall::new(ATTACH).args([attached, 0x80])).await;
    }
    h.put_f32(frame.wrapping_add(0x1c), left);
}

/// `d91a7..d9447`: the shield's part taken; `a` after it.
#[allow(clippy::too_many_arguments)]
async fn step<H: Callout + Send>(h: &mut H, sse: &mut Sse, s: u32, object: u32, def: u32, record: u32, frame: u32, body: u32, mut a: f32, b: f32) -> f32 {
    let e = s.wrapping_add(SHIELD_FRAME);
    let byte = u8::from(h.read_u16(def.wrapping_add(2)) == 1);
    let word = (h.read_u32(s.wrapping_add(0x18)) & !0xff) | u32::from(byte);
    let norm = f32::from_bits(h.call("damage shield norm d5d80", GuestCall::new(NORM).eax(object).args([word])).await.xmm0 as u32);
    let one = h.f32_at(ONE);
    let inv = if norm > 0.0 { sse.div(one, norm) } else { 0.0 };
    let info = h.read_u32(frame.wrapping_add(4));
    let index = u32::from(h.read_u16(info.wrapping_add(0xcc)));
    let row = h.call("damage shield row 188690", GuestCall::new(ROW).args([index])).await.eax;
    let mut factor = one;
    if h.read_u8(record.wrapping_add(0x68)) == 0 {
        a = sse.sub(a, b);
    }
    if b > 0.0 && row != 0 {
        let (r10, r14) = (h.read_u32(row.wrapping_add(0x10)), h.read_u32(row.wrapping_add(0x14)));
        let (ecx, edx) = (h.read_u32(def.wrapping_add(0x40)), h.read_u32(def.wrapping_add(0x44)));
        let r = h.call("damage shield effect scale d5bc0", GuestCall::new(EFFECT_SCALE).ecx(ecx).edx(edx).args([r10, r14])).await;
        factor = f32::from_bits(r.xmm0 as u32);
    }
    let part = sse.mul(factor, b);
    let share = sse.mul(inv, part);
    h.put_f32(frame.wrapping_add(0x20), share);
    let f0 = sse.sub(h.f32_at(body.wrapping_add(0xf0)), share);
    h.put_f32(body.wrapping_add(0xf0), f0);
    let kind_three = h.read_u16(def) == 3;
    if f0 > 0.0 && kind_three && h.read_u8(record.wrapping_add(0x68)) != 0 {
        h.put_f32(body.wrapping_add(0xf0), 0.0);
    }
    let f0 = h.f32_at(body.wrapping_add(0xf0));
    if !(0.0 < f0 || f0.is_nan()) {
        if 0.0 > f0 {
            let over = sse.sub(0.0, f0);
            let over = sse.mul(over, norm);
            if over > 0.0 && factor > h.f32_at(SMALL) {
                let back = sse.div(one, factor);
                let back = sse.mul(back, over);
                a = sse.add(back, a);
            }
            h.put_f32(body.wrapping_add(0xf0), 0.0);
        }
        if (h.read_u8(body.wrapping_add(0x10a)) >> 3) & 1 == 0 {
            h.call("damage shield depleted d6a70", GuestCall::new(SHIELD_DEPLETED).edi(object)).await;
            let f = h.read_u32(frame.wrapping_add(0x30)) | 8;
            h.write_u32(frame.wrapping_add(0x30), f);
        }
    }
    if (h.read_u8(body.wrapping_add(0x10a)) >> 1) & 1 == 0 {
        let info = h.read_u32(frame.wrapping_add(4));
        if h.f32_at(info.wrapping_add(0xa0)) > h.f32_at(body.wrapping_add(0xf0)) {
            let effect = h.read_u32(info.wrapping_add(0xa8));
            let c = GuestCall::new(RECHARGE_EFFECT).edx(object).ebx(record.wrapping_add(8)).xmm0(0).args([effect, 0, 0, 0]);
            h.call("damage shield effect 176780", c).await;
            let v = h.read_u8(body.wrapping_add(0x10a)) | 2;
            h.write_u8(body.wrapping_add(0x10a), v);
        }
    }
    let info = h.read_u32(frame.wrapping_add(4));
    let stun = part > h.f32_at(info.wrapping_add(0x94))
        || (h.f32_at(body.wrapping_add(0xf0)) == 0.0 && a > h.f32_at(SMALL))
        || (kind_three_now(h, def) && h.read_u8(record.wrapping_add(0x68)) != 0);
    if stun {
        let mut t = h.f32_at(info.wrapping_add(0x98));
        if unit_kind(h.read_u8(body.wrapping_add(0xaa))) {
            let actor = h.read_u32(body.wrapping_add(0x12c));
            if actor != u32::MAX {
                let data = h.read_u32(h.read_u32(ACTORS).wrapping_add(0x44));
                let ecx = h.read_u32((actor & 0xffff).wrapping_mul(0x888).wrapping_add(data).wrapping_add(0x54));
                let found = h.call("damage shield actor definition 1e4a10", GuestCall::new(ACTOR_DEFINITION).ecx(ecx)).await.eax;
                if found != 0 {
                    t = h.f32_at(found.wrapping_add(0x48));
                }
            }
        }
        if h.read_u16(body.wrapping_add(0x104)) != 0x7fff {
            let rate = i32::from(h.read_u16(h.read_u32(section::GAME_TIME).wrapping_add(2)) as i16) as f32;
            h.put_f32(e.wrapping_add(8), sse.mul(rate, t));
            let n = section::ticks(h, t);
            h.write_u32(e.wrapping_add(0x0c), n as u32);
            h.write_u16(body.wrapping_add(0x104), n as u16);
        }
    }
    a
}

/// The definition's word `+0` is 3 (read again where retail reads it).
fn kind_three_now<H: Callout>(h: &H, def: u32) -> bool {
    h.read_u16(def) == 3
}
