//! The damage instance's body step `d8cb0` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Damage effect
//! callouts"), transcribed from `h2 disasm`, with its two callees inline:
//! the amount taken `d9020` and the section share `db090`, which only
//! `d8cb0` calls. The section amount `daaa0` they reach is the Rust
//! [`section::amount`]; the other callees are [`Callout`]s.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `d8cb0` | `edi` the instance's `0x34`-byte frame; stack: object, damage definition, record; `ret 0c` | none (`eax` unread) |
//! | `d9020` | `eax` object, `ecx` frame, `ebx` damage definition; stack: record; `ret 4` | `xmm0` |
//! | `db090` | `ecx` information, `edx` the frame's `+0`; stack: object, owner, amount, scale, frame; `ret 14` | `xmm0` |
//!
//! The frame: `+0` a pointer whose word `+6` names a section, `+4` the
//! damage information, `+1c` the amount left, `+28` the body's share,
//! `+30` flags. The body: `+e4` the maximum vitality, `+ec` the vitality,
//! `+106` the stun ticks, `+10a` flags.
//!
//! `d8cb0`'s frame is `0x18` bytes below the entry `ESP` (`e`); it hands
//! `d5d20` the dword at `e-8` with its low byte set, the high bytes what
//! the stack held there, and leaves the stun time's product in the
//! definition's argument slot (`e+8`). Its callees are made below the lowest frame
//! entered: `d5bc0` below `d8cb0`'s frame (retail's `d9020` frame is
//! `0xc` deeper), and the calls after `daaa0` below `daaa0`'s.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::guest::{MODE_RECORD, ONE, SMALL, ZERO, unit_kind};
use super::section;
use crate::callout::Callout;
use crate::sse::Sse;

pub const NORM: u32 = 0x000d_5d20;
pub const EFFECT_SCALE: u32 = 0x000d_5bc0;
pub const ATTACH: u32 = 0x000b_58c0;
pub const TEAM_RATE: u32 = 0x001e_9720;
pub const OBJECT_TEST: u32 = 0x000d_b110;
pub const DEPLETE: u32 = 0x000d_6800;
pub const ACTOR_DEFINITION: u32 = 0x001e_4a10;
pub const RECHARGE_EFFECT: u32 = 0x0017_6780;

/// The guest functions the kernel calls (with `daaa0`'s), for the lift's
/// keep list.
pub const CALLS: &[u32] = &[NORM, EFFECT_SCALE, ATTACH, TEAM_RATE, OBJECT_TEST, DEPLETE, ACTOR_DEFINITION, RECHARGE_EFFECT];

/// The globals tag's pointer: `+150` the count and `+154` the rows
/// (`0xb4` bytes) the record's word `+7c` names.
pub const GLOBALS: u32 = 0x004e_034c;
/// The actor table's pointer (`+44` its data, `0x888`-byte actors).
pub const ACTORS: u32 = 0x004f_55f0;
/// `[0x45dc00]`: the amount above which an unshielded biped's effect
/// starts.
pub const EFFECT_FLOOR: u32 = 0x0045_dc00;
/// The frame below the entry `ESP`: `sub esp, 0c` and three pushes.
pub const BODY_FRAME: u32 = 0x18;

fn sx16(v: u16) -> i32 {
    i32::from(v as i16)
}

/// `d8cb0 (edi: frame; stack: object, definition, record)`, entered at
/// `e`.
pub async fn body_damage<H: Callout + Send>(h: &mut H, e: u32, frame: u32, object: u32, def: u32, record: u32) {
    let s = e.wrapping_sub(BODY_FRAME);
    h.enter(s);
    let mut sse = Sse::new();
    let info = h.read_u32(frame.wrapping_add(4));
    if info == 0 {
        // Retail reads addresses 0 and 8 here, which the guest image does not
        // define for us; the effect is skipped.
        return logging::gap!((), "damage body d8cb0: the frame has no damage information (object {object:#x}); effect skipped");
    }
    let body = h.body(Datum(object));
    let mut amount = taken(h, frame, object, def, record).await;
    if amount > h.f32_at(ZERO) {
        let byte = u8::from(h.read_u16(def.wrapping_add(2)) == 1);
        let word = (h.read_u32(s.wrapping_add(0x10)) & !0xff) | u32::from(byte);
        let norm = f32::from_bits(h.call("damage body norm d5d20", GuestCall::new(NORM).eax(object).args([word])).await.xmm0 as u32);
        let scale = if norm > 0.0 { sse.div(h.f32_at(ONE), norm) } else { 0.0 };
        if spared(h, frame, info, object, body, def) {
            let b = (h.read_u8(record.wrapping_add(0x84)) & 0x3f) | 0x40;
            h.write_u8(record.wrapping_add(0x84), b);
            h.put_f32(body.wrapping_add(0xec), 0.0);
            let f = h.read_u32(frame.wrapping_add(0x30)) | 0x1c0;
            h.write_u32(frame.wrapping_add(0x30), f);
        }
        let first = h.read_u32(frame);
        let e1 = s.wrapping_sub(0x18);
        amount = share(h, e1, info, first, object, record.wrapping_add(8), amount, scale, frame).await;
        let part = sse.mul(scale, amount);
        let v = sse.sub(h.f32_at(body.wrapping_add(0xec)), part);
        h.put_f32(body.wrapping_add(0xec), v);
        if (h.read_u8(info) as i8) < 0 || (h.read_u16(body.wrapping_add(0x10a)) >> 14) & 1 != 0 {
            let small = h.f32_at(SMALL);
            if small > v {
                h.put_f32(body.wrapping_add(0xec), small);
            }
        }
        let attached = h.read_u32(h.body(Datum(object)).wrapping_add(0xd4));
        if attached != u32::MAX {
            h.call("damage body attach b58c0", GuestCall::new(ATTACH).args([attached, 0x40])).await;
        }
        h.put_f32(frame.wrapping_add(0x28), part);
    }
    let now = h.body(Datum(object));
    let kind = h.read_u8(now.wrapping_add(0xaa));
    let vitality = h.f32_at(now.wrapping_add(0xec));
    let mut x = h.f32_at(now.wrapping_add(0xe4));
    if unit_kind(kind) {
        let team = sx16(h.read_u16(now.wrapping_add(0x138))) as u32;
        let r = h.call("damage body team rate 1e9720", GuestCall::new(TEAM_RATE).eax(1).ecx(team)).await;
        x = sse.mul(f32::from_bits(r.xmm0 as u32), x);
    }
    // Retail keeps it in the definition's argument slot.
    h.put_f32(e.wrapping_add(8), x);
    x = sse.mul(x, vitality);
    if x <= 0.0 {
        let c = GuestCall::new(OBJECT_TEST).args([object, 0, 0]);
        if h.call("damage body object test db110", c).await.eax & 0xff != 0 {
            let b = h.read_u8(body.wrapping_add(0x10b)) | 0x10;
            h.write_u8(body.wrapping_add(0x10b), b);
        } else if (h.read_u8(body.wrapping_add(0x10a)) >> 2) & 1 == 0 {
            let flags = (h.read_u32(frame.wrapping_add(0x30)) >> 10) & 0xffff_ff01;
            let c = GuestCall::new(DEPLETE).args([object, record.wrapping_add(8), 1, flags]);
            h.call("damage body deplete d6800", c).await;
            let f = h.read_u32(frame.wrapping_add(0x30)) | 1;
            h.write_u32(frame.wrapping_add(0x30), f);
        }
    }
    let info = h.read_u32(frame.wrapping_add(4));
    if amount > h.f32_at(info.wrapping_add(0x2c)) {
        let mut t = h.f32_at(info.wrapping_add(0x30));
        if unit_kind(h.read_u8(body.wrapping_add(0xaa))) {
            let actor = h.read_u32(body.wrapping_add(0x12c));
            if actor != u32::MAX {
                let data = h.read_u32(h.read_u32(ACTORS).wrapping_add(0x44));
                let ecx = h.read_u32((actor & 0xffff).wrapping_mul(0x888).wrapping_add(data).wrapping_add(0x54));
                let found = h.call("damage body actor definition 1e4a10", GuestCall::new(ACTOR_DEFINITION).ecx(ecx)).await.eax;
                if found != 0 {
                    t = h.f32_at(found.wrapping_add(0x40));
                }
            }
        }
        let rate = sx16(h.read_u16(h.read_u32(section::GAME_TIME).wrapping_add(2))) as f32;
        h.put_f32(e.wrapping_add(8), sse.mul(rate, t));
        let n = section::ticks(h, t);
        h.write_u16(body.wrapping_add(0x106), n as u16);
    }
    if h.read_u8(record.wrapping_add(4)) & 1 != 0 && h.read_u8(body.wrapping_add(0xaa)) == 0 {
        let effect = h.read_u32(h.definition(h.read_u32(body)).wrapping_add(0x260));
        if effect != u32::MAX {
            let quick = (h.read_u8(body.wrapping_add(0x10a)) >> 2) & 1 == 0 && amount > h.f32_at(EFFECT_FLOOR);
            if quick || h.read_u8(frame.wrapping_add(0x30)) & 0x41 != 0 {
                let c = GuestCall::new(RECHARGE_EFFECT).edx(object).ebx(record.wrapping_add(8)).xmm0(0).args([effect, 0, 0, 0]);
                h.call("damage body effect 176780", c).await;
            }
        }
    }
    let left = sse.sub(h.f32_at(frame.wrapping_add(0x1c)), amount);
    h.put_f32(frame.wrapping_add(0x1c), left);
}

/// Whether the body is spared the hit's vitality (`d8d3e..d8da7`): the
/// frame's section (its `+0`'s word `+6`, under the information's count
/// `+bc`) has bit 7 of its byte `+4`, the definition bit 1 of `+4`, and
/// not a player's biped in game type 1.
fn spared<H: Callout>(h: &H, frame: u32, info: u32, object: u32, body: u32, def: u32) -> bool {
    let first = h.read_u32(frame);
    if info == 0 || first == 0 {
        return false;
    }
    let index = sx16(h.read_u16(first.wrapping_add(6)));
    if index < 0 || index >= h.read_u32(info.wrapping_add(0xbc)) as i32 {
        return false;
    }
    let sections = h.read_u32(info.wrapping_add(0xc0));
    if h.read_u8((index as u32).wrapping_mul(0x38).wrapping_add(sections).wrapping_add(4)) & 0x80 == 0 {
        return false;
    }
    if h.read_u8(def.wrapping_add(4)) & 2 == 0 {
        return false;
    }
    let game_type = h.read_u32(h.read_u32(MODE_RECORD).wrapping_add(8));
    if game_type == 1 && h.read_u8(body.wrapping_add(0xaa)) == 0 {
        return h.read_u32(h.body(Datum(object)).wrapping_add(0x13c)) == u32::MAX;
    }
    true
}

/// `d9020 (eax: object, ecx: frame, ebx: definition; stack: record) ->
/// xmm0`: the frame's amount `+1c`, 0 for a body with bit 7 of `+10a` or
/// an information with bit 5 of `+0` the definition lacks (bit 5 of
/// `+4`); times `d5bc0(definition +40, +44; row +10, +14)` when the
/// record's word `+7c` names a globals row.
async fn taken<H: Callout + Send>(h: &mut H, frame: u32, object: u32, def: u32, record: u32) -> f32 {
    let mut x = h.f32_at(frame.wrapping_add(0x1c));
    let body = h.body(Datum(object));
    if (h.read_u8(body.wrapping_add(0x10a)) >> 7) & 1 != 0 {
        x = 0.0;
    }
    let info = h.read_u32(frame.wrapping_add(4));
    if h.read_u8(info) & 0x20 != 0 && h.read_u8(def.wrapping_add(4)) & 0x20 == 0 {
        x = 0.0;
    }
    let row = h.read_u16(record.wrapping_add(0x7c)) as i16;
    if row < 0 {
        return x;
    }
    let globals = h.read_u32(GLOBALS);
    if i32::from(row) >= h.read_u32(globals.wrapping_add(0x150)) as i32 {
        return x;
    }
    let at = h.read_u32(globals.wrapping_add(0x154)).wrapping_add((row as u32).wrapping_mul(0xb4));
    if at == 0 {
        return x;
    }
    let (a, b) = (h.read_u32(at.wrapping_add(0x10)), h.read_u32(at.wrapping_add(0x14)));
    let (ecx, edx) = (h.read_u32(def.wrapping_add(0x40)), h.read_u32(def.wrapping_add(0x44)));
    let r = h.call("damage body effect scale d5bc0", GuestCall::new(EFFECT_SCALE).ecx(ecx).edx(edx).args([a, b])).await;
    Sse::new().mul(f32::from_bits(r.xmm0 as u32), x)
}

/// `db090 (ecx: information, edx: first; stack: object, owner, amount,
/// scale, frame) -> xmm0`, entered at `e1`: the section the information's
/// word `+8` names (or `first`'s word `+6`), when under the count, takes
/// `amount * scale` over its `+8` through `daaa0` when that is above 0;
/// the answer is `amount`, or 0 for a section with bit 0 of `+4`.
#[allow(clippy::too_many_arguments)]
async fn share<H: Callout + Send>(h: &mut H, e1: u32, info: u32, first: u32, object: u32, owner: u32, amount: f32, scale: f32, frame: u32) -> f32 {
    let mut index = sx16(h.read_u16(info.wrapping_add(8)));
    if first != 0 {
        index = sx16(h.read_u16(first.wrapping_add(6)));
    }
    if index < 0 || index >= h.read_u32(info.wrapping_add(0xbc)) as i32 {
        return amount;
    }
    let section = (index as u32).wrapping_mul(0x38).wrapping_add(h.read_u32(info.wrapping_add(0xc0)));
    let level = h.f32_at(section.wrapping_add(8));
    if level > h.f32_at(ZERO) {
        let mut sse = Sse::new();
        let a = sse.mul(amount, scale);
        let a = sse.div(a, level);
        section::amount(h, e1.wrapping_sub(0x20), info, object, owner, index as u32, a, frame).await;
    }
    if h.read_u8(section.wrapping_add(4)) & 1 != 0 { 0.0 } else { amount }
}

#[cfg(test)]
mod tests {
    use guest_layout::entry::Regs;

    use super::*;
    use crate::damage::guest::GuestMem;
    use crate::damage::guest::fake::{Mem, delegate_guest_mem};
    use crate::lights::block_on;

    struct S {
        m: Mem,
        calls: usize,
    }

    delegate_guest_mem!(S, m);

    impl Callout for S {
        async fn call(&mut self, _: &'static str, _: GuestCall) -> Regs {
            self.calls += 1;
            Regs::default()
        }
    }

    /// A frame whose information pointer is 0 (retail reads addresses 0
    /// and 8 there) is a gap that skips the effect: no guest call, and the
    /// frame's amount is left as it was.
    #[test]
    fn a_frame_without_information_is_a_gap_not_a_fault() {
        let mut m = Mem::new();
        let object = m.object(1, 0, 5);
        let (frame, record, def) = (0x8000u32, 0x8100u32, 0x8200u32);
        m.put_f32(frame + 0x1c, 2.0);
        m.write_u32(frame + 4, 0);
        let mut s = S { m, calls: 0 };
        let done = logging::gap::probe(|| block_on(body_damage(&mut s, 0x9_0000, frame, object.raw(), def, record)));
        if done.is_some() {
            assert_eq!(s.calls, 0);
            assert_eq!(s.m.f32_at(frame + 0x1c), 2.0);
        }
    }
}
