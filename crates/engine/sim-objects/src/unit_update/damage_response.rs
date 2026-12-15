//! `ca0b0 (object: stack 0, report: stack 1); ret 8`: a unit's answer to a
//! damage report, as a typed kernel over a [`Callout`] host, transcribed
//! from `h2 disasm` (docs/engine/sim-bridge/lifted-to-rust-map.md, "Unit
//! callouts"). The damage report calls it for a unit
//! (`sim_damage_appliers::report` in the bridge); every callee is one guest call, in
//! retail's order.
//!
//! `E` is the entry `ESP`, `S = E - 0xc8` the `ESP` after the prologue
//! (`sub esp, b8`, four pushes); retail's locals are at `S+10`..`S+c8` and
//! the kernel keeps them there, so a word retail reads wider than it wrote
//! (the flag byte `S+20` passed as a dword, the owner's team word `S+30`
//! copied as one) carries the same stack bytes. With `R` the report and
//! `D` the definition of its tag (`R+8`):
//!
//! 1. `S+18` is `R+48 + R+44`, the amount. With bit 7 of `R+4`: body
//!    `+134` gets bit 27; in the campaign (`[[4e6948]+8]` 1) with the byte
//!    `[4f55dd]` set, the globals' effect (`+20` of the block `+104` of
//!    `[4e034c]`, `[20]` with none) is played on the unit: the damage owner
//!    triple (body `+c4`, `+c8`, the word `+c2`) to `S+28`; with its
//!    definition's `+110` effect not none, `b9dd0`, `d6660`, `ba300` and
//!    `d6c80` build and apply its area notice at `S+40`; then `176780`.
//! 2. `badc0(object; 3)` with a player (`+13c`) whose local index (`+28` of
//!    its record) is not none: `153d10`.
//! 3. With the body's `+fc + +100` above zero, the injury notice: body
//!    `+2c8` the word `D+12`, `+2ca` the tick rate times `[43ff08]`
//!    rounded, `+2cc` the larger amount, `+2d0` the report's `+10`.
//! 4. The hit's callees in order: `d0e60`, `c98a0`, `15cbf0`, `ca700`,
//!    `1147e0`, `c86e0`, then `1c95d0` or `1c9c80` (the AI's or the
//!    injury's notice), `1c9e10`, the timed value's clamp (body `+2e4`,
//!    `+2e8`) and `caa60`, each behind the report's gates.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::fistp;
use crate::callout::Callout;
use crate::sse::Sse;

/// The entry `ESP` to `S`.
pub const FRAME_BYTES: u32 = 0xc8;

/// The guest functions it calls.
pub mod addr {
    /// `eax` object, `esi` out: the object's position.
    pub const POSITION: u32 = 0x000b_9dd0;
    /// `edx` the notice; `(effect)`; `ret 4`.
    pub const NOTICE_BUILD: u32 = 0x000d_6660;
    /// `eax` the location out, `ecx` the object.
    pub const LOCATION: u32 = 0x000b_a300;
    /// `(notice, none)`; `ret 8`.
    pub const AREA: u32 = 0x000d_6c80;
    /// `edx` object, `ebx` the owner triple, `xmm0`; `(effect, 0, 0, 0)`.
    pub const EFFECT: u32 = 0x0017_6780;
    /// `eax` handle; `(mask)`; `ret 4`.
    pub const LOOKUP: u32 = 0x000b_adc0;
    pub const PLAYER_HIT: u32 = 0x0015_3d10;
    pub const HOLDER_NOTICE: u32 = 0x000d_0e60;
    pub const C98A0: u32 = 0x000c_98a0;
    pub const OWNER_HIT: u32 = 0x0015_cbf0;
    pub const CA700: u32 = 0x000c_a700;
    pub const HIT_SOUND: u32 = 0x0011_47e0;
    pub const TRIGGER_NOTICE: u32 = 0x000c_86e0;
    pub const AI_NOTICE: u32 = 0x001c_95d0;
    pub const INJURY: u32 = 0x001c_9c80;
    pub const AI_DAMAGE: u32 = 0x001c_9e10;
    pub const CAA60: u32 = 0x000c_aa60;
}
use addr::*;

/// Every guest function it calls.
pub const GUEST_CALLS: &[u32] = &[
    POSITION, NOTICE_BUILD, LOCATION, AREA, EFFECT, LOOKUP, PLAYER_HIT, HOLDER_NOTICE, C98A0, OWNER_HIT, CA700, HIT_SOUND,
    TRIGGER_NOTICE, AI_NOTICE, INJURY, AI_DAMAGE, CAA60,
];

/// The globals and constants it reads.
const TAGS: u32 = 0x004e_3b44;
const MODE_RECORD: u32 = 0x004e_6948;
const EFFECT_GATE: u32 = 0x004f_55dd;
const GLOBALS: u32 = 0x004e_034c;
const PLAYERS: u32 = 0x004e_8c24;
const TIME: u32 = 0x0051_0c54;
const ONE: u32 = 0x0045_dbc0;
const SMALL: u32 = 0x0045_dbdc;
const TICK_SCALE: u32 = 0x0043_ff08;
/// The report kinds `1d..=26` whose jump (`ca4cb`, table bytes at `ca6e8`:
/// `00 00 00 00 00 01 00 01 00 00`) goes to the top-bits test; `22` and
/// `24` skip it.
fn kind_tests_top(k: u32) -> bool {
    k <= 9 && k != 5 && k != 7
}
const NONE: u32 = u32::MAX;

/// `(flags >> n) & ffffff01`: the bit pushed with the shifted word's high
/// bits kept, as retail pushes it.
fn bit_word(flags: u32, n: u32) -> u32 {
    (flags >> n) & 0xffff_ff01
}

/// `ca0b0`. `s` is `S`, the lowest address of retail's frame.
pub async fn damage_response<H: Callout>(h: &mut H, s: u32, object: Datum, report: u32) {
    h.enter(s);
    let l = |x: u32| s.wrapping_add(x);
    let r = |x: u32| report.wrapping_add(x);
    let o = object.raw();
    let mut x = Sse::new();
    let zero = 0.0f32;

    let amount = x.add(h.f32_at(r(0x48)), h.f32_at(r(0x44)));
    let body = h.body(object);
    let def = h.definition(h.read_u32(r(8)));
    h.write_u32(l(0x10), def);
    let flags = h.read_u8(r(4));
    h.write_u8(l(0x20), flags & 1);
    h.write_u32(l(0x1c), body);
    h.put_f32(l(0x18), amount);
    // `edi` until `ca485`: the tag table, then the effect's definition.
    let mut edi = h.read_u32(TAGS);

    if flags & 0x80 != 0 {
        let f = h.read_u32(body.wrapping_add(0x134));
        h.write_u32(body.wrapping_add(0x134), f | 0x0800_0000);
        let mode = h.read_u32(MODE_RECORD);
        if h.read_u32(mode.wrapping_add(8)) == 1 && h.read_u8(EFFECT_GATE) != 0 {
            let globals = h.read_u32(GLOBALS);
            let block = if h.read_u32(globals.wrapping_add(0x100)) != 0 {
                h.read_u32(globals.wrapping_add(0x104)).wrapping_add(0x2c)
            } else {
                0
            };
            let tag = h.read_u32(block.wrapping_add(0x20));
            let b = h.body(object);
            let player = h.read_u32(b.wrapping_add(0xc4));
            edi = h.definition(tag);
            let owner = h.read_u32(b.wrapping_add(0xc8));
            let effect = h.read_u32(edi.wrapping_add(0x110));
            h.write_u32(l(0x2c), owner);
            let team = h.read_u16(b.wrapping_add(0xc2));
            h.write_u32(l(0x28), player);
            h.write_u16(l(0x30), team);
            if effect != NONE {
                h.write_u16(l(0xbc), 0xffff);
                h.call("unit damage position b9dd0", GuestCall::new(POSITION).eax(o).esi(l(0x34))).await;
                h.call("unit damage notice d6660", GuestCall::new(NOTICE_BUILD).edx(l(0x40)).args([effect])).await;
                let (a, c, d) = (h.read_u32(l(0x28)), h.read_u32(l(0x2c)), h.read_u32(l(0x30)));
                h.write_u32(l(0x48), a);
                h.write_u32(l(0x4c), c);
                h.write_u8(l(0xc4), 4);
                h.write_u32(l(0x50), d);
                let one = h.read_u32(ONE);
                h.write_u32(l(0x94), one);
                h.call("unit damage location ba300", GuestCall::new(LOCATION).eax(l(0x5c)).ecx(o)).await;
                let (px, py, pz) = (h.read_u32(l(0x34)), h.read_u32(l(0x38)), h.read_u32(l(0x3c)));
                h.write_u32(l(0x70), px);
                h.write_u32(l(0x64), px);
                h.write_u32(l(0x74), py);
                h.write_u32(l(0x78), pz);
                h.write_u32(l(0x68), py);
                h.write_u32(l(0x6c), pz);
                let c = GuestCall::new(AREA).eax(l(0x40)).args([l(0x40), NONE]);
                h.call("unit damage area d6c80", c).await;
            }
            let tag = h.read_u32(edi.wrapping_add(0x128));
            let c = GuestCall::new(EFFECT).ecx(tag).edx(o).ebx(l(0x28)).esi(body).edi(edi).xmm0(0).args([tag, 0, 0, 0]);
            h.call("unit damage effect 176780", c).await;
        }
    }

    let unit = h.call("unit damage lookup badc0", GuestCall::new(LOOKUP).eax(o).args([3])).await.eax;
    if unit != 0 && h.read_u32(unit.wrapping_add(0x13c)) != NONE {
        let unit = h.call("unit damage lookup badc0", GuestCall::new(LOOKUP).eax(o).args([3])).await.eax;
        let player = if unit != 0 { h.read_u32(unit.wrapping_add(0x13c)) } else { NONE };
        let players = h.read_u32(h.read_u32(PLAYERS).wrapping_add(0x44));
        let at = (player & 0xffff).wrapping_mul(0x21c).wrapping_add(players).wrapping_add(0x28);
        let local = i32::from(h.read_u16(at) as i16) as u32;
        if local != NONE {
            let bit = bit_word(h.read_u32(r(4)), 3);
            let (b, a, t) = (h.read_u32(r(0x38)), h.read_u32(r(0x34)), h.read_u32(r(8)));
            let c = GuestCall::new(PLAYER_HIT)
                .eax(local)
                .ecx(r(0xc))
                .edx(t)
                .ebx(o)
                .esi(body)
                .edi(edi)
                .args([local, t, r(0xc), r(0x18), a, b, bit]);
            h.call("unit damage player hit 153d10", c).await;
        }
    }

    let health = x.add(h.f32_at(body.wrapping_add(0x100)), h.f32_at(body.wrapping_add(0xfc)));
    if x.above(health, zero) {
        let word = h.read_u16(def.wrapping_add(0x12));
        let time = h.read_u32(TIME);
        h.write_u16(body.wrapping_add(0x2c8), word);
        let rate = i32::from(h.read_u16(time.wrapping_add(2)) as i16) as f32;
        let t = x.mul(rate, h.f32_at(TICK_SCALE));
        h.put_f32(l(0x24), t);
        h.write_u32(l(0x14), fistp(t) as u32);
        let ticks = h.read_u16(l(0x14));
        let kept = h.f32_at(body.wrapping_add(0x2cc));
        h.write_u16(body.wrapping_add(0x2ca), ticks);
        let larger = if x.above(kept, health) { kept } else { health };
        h.put_f32(body.wrapping_add(0x2cc), larger);
        let source = h.read_u32(r(0x10));
        if source != NONE {
            h.write_u32(body.wrapping_add(0x2d0), source);
        }
    }

    let hurt = |h: &H, x: &mut Sse| x.above(h.f32_at(r(0x44)), zero) || x.above(h.f32_at(r(0x48)), zero);
    if hurt(&*h, &mut x) {
        let a = h.read_u32(def.wrapping_add(0x30));
        let c = GuestCall::new(HOLDER_NOTICE).eax(o).ebx(o).esi(body).edi(edi).args([a, 0]);
        h.call("unit damage holder notice d0e60", c).await;
    }
    let count = h.read_u32(r(0x50));
    if (count as i32) > 0 {
        let w = u32::from(h.read_u16(r(0x3c)));
        let c = GuestCall::new(C98A0).eax(count).ecx(r(0x18)).edx(w).ebx(o).esi(body).edi(edi).args([o, count, w]);
        h.call("unit damage c98a0", c).await;
    }
    let owner = h.read_u32(r(0xc));
    let player = h.read_u32(body.wrapping_add(0x13c));
    if owner != NONE && player != NONE {
        let total = x.add(h.f32_at(r(0x48)), h.f32_at(r(0x44)));
        if x.above(total, h.f32_at(SMALL)) {
            let bit = bit_word(h.read_u32(r(4)), 4);
            let c = GuestCall::new(OWNER_HIT).eax(player).ecx(owner).edx(bit).ebx(o).esi(body).edi(edi).args([bit]);
            h.call("unit damage owner hit 15cbf0", c).await;
        }
    }
    let owner = h.read_u32(r(0xc));
    if owner != NONE || h.read_u32(r(0x10)) != NONE {
        let source = h.read_u32(r(0x10));
        let kind = u32::from(h.read_u8(r(0)));
        let w14 = u32::from(h.read_u16(r(0x14)));
        let flag = h.read_u32(l(0x20));
        let w12 = u32::from(h.read_u16(def.wrapping_add(0x12)));
        let c = GuestCall::new(CA700)
            .eax(o)
            .ecx(w12)
            .edx(flag)
            .ebx(o)
            .esi(body)
            .edi(edi)
            .xmm0(u128::from(amount.to_bits()))
            .args([w12, flag, owner, w14, source, kind]);
        h.call("unit damage ca700", c).await;
    }
    let f = h.read_u32(r(4));
    let sound = f & 0x20 == 0 && (f & 1 != 0 || hurt(&*h, &mut x));
    if sound {
        let (f4, f8) = (h.read_u32(body.wrapping_add(0xf4)), h.read_u32(body.wrapping_add(0xf8)));
        let shifted = bit_word(f, 6);
        let eax = (shifted & 0xffff_ff00) | u32::from(h.read_u8(l(0x20)));
        let tag = h.read_u32(r(8));
        let c = GuestCall::new(HIT_SOUND).eax(eax).ecx(tag).edx(f4).ebx(o).esi(body).edi(edi).args([o, shifted, f8, f4]);
        h.call("unit damage hit sound 1147e0", c).await;
    }
    if hurt(&*h, &mut x) {
        let c = GuestCall::new(TRIGGER_NOTICE).eax(o).ebx(o).esi(body).edi(edi).args([0]);
        h.call("unit damage trigger notice c86e0", c).await;
    }

    let source = h.read_u32(r(0x10));
    let found = h.call("unit damage lookup badc0", GuestCall::new(LOOKUP).eax(source).args([3])).await.eax;
    // `edi` from here: the source, then what `1c9e10` was given, then the
    // tick rate the timed value loads; `caa60` is called with it.
    let mut late_edi = source;
    let actor = h.read_u32(body.wrapping_add(0x12c));
    if actor != NONE || (found != 0 && h.read_u32(found.wrapping_add(0x12c)) != NONE) {
        let mut state = 0xffff_0000 | u32::from(h.read_u16(def.wrapping_add(0x12)));
        let kind = h.read_u8(r(0));
        let k = u32::from(kind & 0x3f).wrapping_sub(0x1d);
        if kind_tests_top(k) && kind & 0xc0 == 0xc0 {
            state = 9;
        }
        if h.read_u8(l(0x20)) != 0 {
            let total = amount.to_bits();
            let c = GuestCall::new(AI_NOTICE).eax(total).ecx(state).ebx(o).esi(body).edi(source).args([o, source, state, total]);
            h.call("unit damage ai notice 1c95d0", c).await;
        } else if (h.read_u8(body.wrapping_add(0x10a)) >> 2) & 1 == 0 {
            let total = amount.to_bits();
            let c = GuestCall::new(INJURY)
                .eax(o)
                .ecx(state)
                .edx(source)
                .ebx(o)
                .esi(body)
                .edi(source)
                .args([state, total, r(0x18), 0]);
            h.call("unit damage injury 1c9c80", c).await;
        }
    }

    let mode = h.read_u32(MODE_RECORD);
    if h.read_u8(mode.wrapping_add(0xc)) != 4 && h.read_u32(body.wrapping_add(0x12c)) != NONE && h.read_u8(r(4)) & 4 != 0 {
        let reach = h.f32_at(def.wrapping_add(0x58));
        let near = h.f32_at(r(0x4c));
        if x.above(reach, near) {
            let v = x.sub(h.f32_at(def.wrapping_add(0x58)), near);
            let v = x.div(v, h.f32_at(def.wrapping_add(0x58)));
            let span = x.sub(h.f32_at(def.wrapping_add(0x60)), h.f32_at(def.wrapping_add(0x5c)));
            let v = x.mul(v, span);
            let v = x.add(v, h.f32_at(def.wrapping_add(0x5c)));
            let c = GuestCall::new(AI_DAMAGE).eax(o).ebx(o).esi(body).edi(r(0x18)).xmm0(u128::from(v.to_bits()));
            h.call("unit damage ai damage 1c9e10", c).await;
            late_edi = r(0x18);
        }
    }

    if h.read_u32(body.wrapping_add(0x13c)) != NONE {
        let k34 = h.f32_at(def.wrapping_add(0x34));
        if x.above(k34, zero) && h.read_u32(h.read_u32(MODE_RECORD).wrapping_add(8)) == 2 {
            let block = h.read_u32(h.read_u32(GLOBALS).wrapping_add(0x134));
            let scale = h.f32_at(r(0x34));
            let mut rise = x.mul(k34, scale);
            let mut cap = x.mul(h.f32_at(def.wrapping_add(0x38)), scale);
            if x.above(zero, rise) {
                rise = zero;
            }
            if x.above(zero, cap) {
                cap = zero;
            } else {
                let one = h.f32_at(ONE);
                if !x.below(cap, one) {
                    cap = one;
                }
            }
            if x.above(cap, h.f32_at(body.wrapping_add(0x2e4))) {
                let v = x.add(h.f32_at(body.wrapping_add(0x2e4)), rise);
                h.put_f32(body.wrapping_add(0x2e4), v);
                if x.above(v, cap) {
                    h.put_f32(body.wrapping_add(0x2e4), cap);
                }
            }
            let time = h.read_u32(TIME);
            late_edi = i32::from(h.read_u16(time.wrapping_add(2)) as i16) as u32;
            let ticks = |h: &mut H, x: &mut Sse, scale: f32, slot: u32| {
                let rate = i32::from(h.read_u16(time.wrapping_add(2)) as i16) as f32;
                let v = x.mul(rate, scale);
                h.put_f32(l(0x14), v);
                h.write_u32(l(slot), fistp(v) as u32);
            };
            let step = h.f32_at(def.wrapping_add(0x3c));
            ticks(h, &mut x, step, 0x1c);
            let low = h.f32_at(block.wrapping_add(0x84));
            ticks(h, &mut x, low, 0x24);
            let high = h.f32_at(block.wrapping_add(0x88));
            ticks(h, &mut x, high, 0x18);
            let at = body.wrapping_add(0x2e8);
            let floor = h.read_u16(l(0x24)) as i16;
            if (h.read_u16(at) as i16) < floor {
                h.write_u16(at, floor as u16);
            }
            let add = h.read_u16(l(0x1c));
            let v = h.read_u16(at).wrapping_add(add);
            h.write_u16(at, v);
            let ceiling = h.read_u16(l(0x18)) as i16;
            if (h.read_u16(at) as i16) > ceiling {
                h.write_u16(at, ceiling as u16);
            }
        }
    }

    if h.read_u8(l(0x20)) != 0 {
        let bit = bit_word(h.read_u32(r(4)), 10);
        let w40 = i32::from(h.read_u16(r(0x40)) as i16) as u32;
        let c = GuestCall::new(CAA60).eax(bit).ecx(r(0x18)).edx(w40).ebx(o).esi(body).edi(late_edi).args([o, w40, r(0x18), 0, bit]);
        h.call("unit damage caa60", c).await;
    }
}
