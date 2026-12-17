//! The barrel's trigger step `102fb0` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon update callees"), read at
//! its address with `h2 disasm`.
//!
//! `102fb0 (stack: object, barrel word)`; `ret 8`. The frame is `0x1c60`
//! bytes (`_chkstk`), so `S = entry esp - 0x1c70` is the `esp` the body keeps
//! once its four registers are pushed; the locals named below are `S + n`
//! (the marker records from `S + 0x70`).
//!
//! The barrel's block is `body + 0x1a4 + 0x34 * barrel` (`+0` byte, `+4`
//! flags, `+6` word shot count, `+8` word mask, `+0xa` word cursor, `+0xc`
//! word counter, `+0x10`, `+0x14`, `+0x18`, `+0x20`, `+0x24` floats, `+0x2c`
//! word, `+0x2e` byte, `+0x30` effect instance); its definition record is
//! `[def + 0x2d4] + 0xec * barrel` (`rec`).
//!
//! 1. Marks the object changed. A block fraction `+0x24` of one or more is
//!    floored and truncated to a whole `count`, and the limit `rec+0x2a` is
//!    scaled by `count + 1`.
//! 2. Decides whether the barrel `fired` (the magazine's slot rounds against
//!    the limits, the mode gate `106030`, the holder's import fraction, the
//!    block's flags; a magazine slot that runs out installs selector 5 through
//!    `105a80`); a fired barrel marks the object again (`a7cd0`).
//! 3. A record with a pattern (`rec+0xe4` entries of `0x34` bytes at
//!    `rec+0xe8`) draws the next free cursor of the block's mask (from a
//!    random start under `rec` flag 1) and a counter between the entry's two
//!    words, then picks the effect pair of the entry (`sel_a`, `sel_b`) and
//!    the scales `S+0x20`, `S+0x28`; an unfired barrel marks the block's flags
//!    `0xc0`, a fired one rolls `alt` from the heat against `def+0x25c`.
//! 4. A fired barrel spends `count` from the block, notifies the feedback
//!    `105fa0`, heats the body (`+0x180`), runs the unit and holder notices,
//!    sets the weapon state `1058b0`, and plays its effect: the marker
//!    `b8d30`'s record (`rec` flag 12) through `176970`, otherwise the
//!    effect instance `1039a0`. Whatever the barrel did, a heated body may
//!    run `104030`.
//!
//! The `x87` sequences are `f64` arithmetic under the game's 53-bit control
//! word. `eax` leaves as the last callee's, which no caller reads.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::detach::{DRAW_SCALE, RNG};
use super::fp::{floor, ftol};
use super::{NONE, addr};
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, MODE_RECORD, ONE};

/// The entry's pushes and locals down to `S` (`esp - 0x1c70`).
pub const FRAME: u32 = 0x1c70;
/// `[510c54]`: the clock record; its dword `+8` is the game time.
pub const CLOCK: u32 = 0x0051_0c54;
/// `[4e8c24]`: the players' datum array; the data pointer is its `+0x44`.
pub const PLAYERS: u32 = 0x004e_8c24;
/// `(eax: object, ebx: source) -> al`, the game-mode gate (typed, `WEAPON_SOURCE_TEST`).
pub const MODE_GATE: u32 = 0x0010_6030;
/// `(eax: unit) -> xmm0`, the unit's import fraction (typed, `UNIT_IMPORT_FRACTION`).
pub const IMPORT_FRACTION: u32 = 0x000d_1210;
/// `(eax: selector; stack: object, slot); ret 8`, the slot installer (typed, `WEAPON_SLOT_INSTALL`).
pub const SLOT_INSTALL: u32 = 0x0010_5a80;
/// `(eax: object)`, marks the object's data changed.
pub const MARK: u32 = 0x000a_7cd0;
/// `(ebx: object; stack: code); ret 4`, the feedback (typed, `WEAPON_FEEDBACK`).
pub const FEEDBACK: u32 = 0x0010_5fa0;
/// `(eax: weapon) -> eax`, the owner (typed, `WEAPON_OWNER`).
pub const OWNER: u32 = 0x0010_1fb0;
/// `(eax: handle, cl: 1)`, the owner's notice.
pub const OWNER_NOTICE: u32 = 0x0016_28f0;
/// `(eax: holder; stack: two definition dwords); ret 8`, the holder's notice.
pub const HOLDER_NOTICE: u32 = 0x000d_0e60;
/// `(ebx: object, xmm0: float)`, the heat's cue.
pub const HEAT_CUE: u32 = 0x0010_1db0;
/// `(stack: weapon, state, force) -> al; ret 0c`, the weapon state (typed, `WEAPON_SET_STATE`).
pub const SET_STATE: u32 = 0x0010_58b0;
/// `(eax: word, ecx: holder; stack: flag); ret 4`, the holder's cue.
pub const HOLDER_CUE: u32 = 0x000b_fc30;
/// `(ecx: holder) -> eax`, the holder's unit.
pub const HOLDER_UNIT: u32 = 0x000c_7100;
/// `(edi: unit; stack: record); ret 4`, the unit's effect.
pub const UNIT_EFFECT: u32 = 0x000d_03e0;
/// `(eax: word, xmm0: float) -> xmm0`, the fade curve.
pub const FADE_CURVE: u32 = 0x0017_ca10;
/// `(eax: player slot, ebx: object; stack: 0, float); ret 8`, the player's script look. The
/// callee only saves and restores `ebx` (`push` at `1875bd`, reloaded at `1875be`), but the
/// live-in table lists it. 1037be loads the selector into ebx and 10380a copies it to eax.
pub const PLAYER_LOOK: u32 = 0x0018_7510;
/// `(eax: holder; stack: 1); ret 4`, the holder's trigger notice.
pub const TRIGGER_NOTICE: u32 = 0x000c_86e0;
/// `(esi: object)`, the heated weapon's cool-down.
pub const COOL: u32 = 0x0010_4030;
/// `(ecx: barrel, edx: weapon) -> eax`, the barrel's effect (typed, `WEAPON_BARREL_EFFECT`).
pub const BARREL_EFFECT: u32 = 0x0010_1b10;
/// `(eax: weapon) -> eax`, the weapon's holder effect (typed).
pub const HOLDER_EFFECT: u32 = 0x0010_1ec0;
/// `(cl: 0, ebx: out; stack: holder, record, 0x40) -> ax; ret 0c`, the marker transforms.
pub const MARKERS: u32 = 0x000b_8d30;
/// `(edx: 0, xmm0: scale; stack: 9 words); ret 24`, the effect spawn on a marker.
pub const MARKER_EFFECT: u32 = 0x0017_6970;
/// `(ecx: weapon, eax: effect; stack: instance, scale, extra) -> eax; ret 0c`, the effect instance (typed).
pub const EFFECT_INSTANCE: u32 = 0x0010_39a0;

fn draw<H: GuestMem + ?Sized>(h: &mut H) -> u32 {
    let cell = h.read_u32(RNG);
    let state = h.read_u32(cell).wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    h.write_u32(cell, state);
    state >> 16
}

/// `102fb0`.
pub async fn step<H: Callout>(h: &mut H, entry_esp: u32, object: u32, barrel_arg: u32) {
    let s = entry_esp.wrapping_sub(FRAME);
    h.enter(s);
    let barrel_w = barrel_arg as u16;
    let barrel = i32::from(barrel_w as i16) as u32;
    let body = h.body(Datum(object));
    let tag = h.read_u32(body);
    let off34 = barrel.wrapping_mul(0x34);
    let off_ec = barrel.wrapping_mul(0xec);
    let def = h.definition(tag);
    let rec = h.read_u32(def.wrapping_add(0x2d4)).wrapping_add(off_ec);
    // 102fe6..10302b spills these locals before any branch. The marker
    // path later reuses the first slot. The first spill precedes two pushes.
    h.write_u32(s.wrapping_add(0x4c), (object & 0xffff) * 12);
    h.write_u32(s.wrapping_add(0x48), barrel);
    h.write_u32(s.wrapping_add(0x40), off_ec);
    h.write_u32(s.wrapping_add(0x50), rec);
    let block = body.wrapping_add(off34).wrapping_add(0x1a4);
    let holder = if h.read_u8(body.wrapping_add(0x12c)) & 1 != 0 { h.read_u32(body.wrapping_add(0x154)) } else { NONE };
    let mut rounds = i32::from(h.read_u16(rec.wrapping_add(0x2a)) as i16);
    let mut count: i32 = 0;
    let mut fired = false;
    let mut alt = false;
    let (mut sel_a, mut sel_b) = (NONE, NONE);
    let (mut s20, mut s28) = (0.0f32, 0.0f32);
    let one = h.f32_at(ONE);
    h.call("barrel step mark b7360", GuestCall::new(addr::MARK_CHANGED).eax(object)).await;
    let fraction = h.f32_at(block.wrapping_add(0x24));
    // `comiss; jb`: below one, or unordered, skips.
    if fraction >= one {
        count = ftol(floor(f64::from(fraction))) as i32;
        rounds = count.wrapping_add(1).wrapping_mul(rounds);
    }
    'decide: {
        let magazine = h.read_u16(rec.wrapping_add(0x28));
        if magazine == 0xffff {
            if (h.read_u32(def.wrapping_add(0x12c)) >> 11) & 1 != 0 && h.f32_at(body.wrapping_add(0x184)) >= one {
                break 'decide;
            }
        } else {
            let index = i32::from(magazine as i16) as u32;
            let magazines = h.read_u32(def.wrapping_add(0x2c4));
            let slot = body.wrapping_add(index << 4).wrapping_add(0x224);
            let slot_word = h.read_u16(slot.wrapping_add(8));
            let mag_def = index.wrapping_mul(0x5c).wrapping_add(magazines);
            let slot_rounds = i32::from(slot_word as i16);
            if slot_rounds < rounds {
                let limit = h.read_u16(rec.wrapping_add(0x2a));
                if !((slot_word as i16) < (limit as i16)) {
                    count = 0;
                    rounds = i32::from(limit as i16);
                }
            }
            if slot_rounds < rounds && (h.read_u32(rec) >> 2) & 1 == 0 {
                break 'decide;
            }
            if (h.read_u32(def.wrapping_add(0x12c)) >> 11) & 1 != 0
                && h.f32_at(body.wrapping_add(0x184)) >= one
                && h.call("barrel step mode gate 106030", GuestCall::new(MODE_GATE).eax(object)).await.eax as u8 == 0
            {
                break 'decide;
            }
            let held = u32::from(h.read_u16(slot.wrapping_add(8)));
            if (held as u16 as i16) < (h.read_u16(rec.wrapping_add(0x2c)) as i16) {
                break 'decide;
            }
            if (h.read_u32(def.wrapping_add(0x12c)) >> 19) & 1 != 0 && holder != NONE {
                let kind = h.read_u8(h.header(Datum(holder)).wrapping_add(3));
                if (1u32 << (kind & 31)) & 2 != 0 {
                    let r = h.call("barrel step import fraction d1210", GuestCall::new(IMPORT_FRACTION).eax(holder)).await;
                    if f32::from_bits(r.xmm0 as u32) > 0.0 {
                        break 'decide;
                    }
                }
            }
            if h.read_u8(block.wrapping_add(4)) & 4 != 0 {
                break 'decide;
            }
            if (h.read_u8(body.wrapping_add(0x12c)) >> 3) & 1 != 0 {
                h.write_u16(slot.wrapping_add(8), (held as i32).wrapping_sub(rounds) as u16);
            }
            if (h.read_u16(slot.wrapping_add(8)) as i16) <= 0 {
                h.write_u16(slot.wrapping_add(8), 0);
            } else if h.read_u8(mag_def) & 2 != 0 {
                let word = u32::from(h.read_u16(rec.wrapping_add(0x28)));
                h.call("barrel step slot install 105a80", GuestCall::new(SLOT_INSTALL).eax(5).ecx(word).args([object, word])).await;
            }
        }
        fired = true;
        h.call("barrel step mark a7cd0", GuestCall::new(MARK).eax(object)).await;
    }

    if (h.read_u32(rec.wrapping_add(0xe4)) as i32) > 0 {
        if (h.read_u16(block.wrapping_add(0xc)) as i16) <= 0 {
            let start = u32::from(h.read_u16(block.wrapping_add(0xa)));
            let mut cursor = start;
            if (h.read_u32(rec) >> 1) & 1 != 0 {
                let r = draw(h);
                cursor = ((r as i32) % (h.read_u32(rec.wrapping_add(0xe4)) as i32)) as u32;
            }
            let mut rounds_taken = 0u32;
            loop {
                let n = h.read_u32(rec.wrapping_add(0xe4));
                let full = (1u32 << (n & 31)).wrapping_sub(1);
                if u32::from(h.read_u16(block.wrapping_add(8))) == full {
                    h.write_u16(block.wrapping_add(8), 0);
                }
                let mask = u32::from(h.read_u16(block.wrapping_add(8)));
                let mut steps = 0u32;
                loop {
                    let n = h.read_u32(rec.wrapping_add(0xe4)) as i32;
                    cursor = cursor.wrapping_add(1);
                    if (cursor as u16 as i16 as i32) >= n {
                        cursor = 0;
                    }
                    if mask & (1u32 << (cursor & 31)) == 0 {
                        break;
                    }
                    steps += 1;
                    assert!(steps < 0x1_0000, "barrel step 102fb0: every cursor of the mask {mask:#x} is taken (retail spins)");
                }
                let table = h.read_u32(rec.wrapping_add(0xe8));
                let signed = cursor as u16 as i16 as i32 as u32;
                let entry = table.wrapping_add(signed.wrapping_mul(0x34));
                let bit = 1u32 << (signed & 31);
                let old = u32::from(h.read_u16(block.wrapping_add(8)));
                h.write_u16(block.wrapping_add(0xa), cursor as u16);
                h.write_u16(block.wrapping_add(8), (bit | old) as u16);
                let (low, high) = (h.read_u16(entry), h.read_u16(entry.wrapping_add(2)));
                if low == high {
                    h.write_u16(block.wrapping_add(0xc), low);
                } else {
                    let r = draw(h);
                    let span = i32::from(high as i16).wrapping_sub(i32::from(low as i16));
                    let v = ((span.wrapping_mul(r as i32)) as u32 >> 16).wrapping_add(u32::from(low));
                    h.write_u16(block.wrapping_add(0xc), v as u16);
                }
                if (h.read_u16(block.wrapping_add(0xc)) as i16) > 0 || cursor as u16 == start as u16 {
                    break;
                }
                rounds_taken += 1;
                assert!(rounds_taken < 0x1_0000, "barrel step 102fb0: the pattern's counters stay at zero (retail spins)");
            }
        }
        let at = i32::from(h.read_u16(block.wrapping_add(0xa)) as i16) as u32;
        h.write_u16(block.wrapping_add(0xc), h.read_u16(block.wrapping_add(0xc)).wrapping_sub(1));
        let entry = h.read_u32(rec.wrapping_add(0xe8)).wrapping_add(at.wrapping_mul(0x34));
        let f25c = h.f32_at(def.wrapping_add(0x25c));
        if f25c > 0.0 && one > f25c && h.f32_at(body.wrapping_add(0x184)) > f25c {
            let heat = h.f32_at(body.wrapping_add(0x184));
            let r = draw(h);
            let a = (f64::from(heat) - f64::from(f25c)) * f64::from(h.f32_at(def.wrapping_add(0x260)));
            let a = a / (f64::from(one) - f64::from(f25c));
            let b = f64::from(r) * f64::from(h.f32_at(DRAW_SCALE));
            if a > b {
                alt = true;
            }
        }
        let sel: u32;
        if !fired {
            h.write_u8(block.wrapping_add(4), h.read_u8(block.wrapping_add(4)) | 0xc0);
            sel = 2;
            s28 = one;
            s20 = 0.0;
        } else {
            s28 = h.f32_at(block.wrapping_add(0x10));
            if alt {
                sel = 1;
                s20 = 0.0;
            } else {
                sel = 0;
                let d = h.f32_at(def.wrapping_add(0x154));
                s20 = if d == 0.0 { 0.0 } else { h.f32_at(body.wrapping_add(0x180)) / d };
            }
        }
        sel_a = h.read_u32(entry.wrapping_add(sel * 8).wrapping_add(8));
        sel_b = h.read_u32(entry.wrapping_add(sel * 8).wrapping_add(0x20));
    }

    if fired {
        if count != 0 {
            let v = h.f32_at(block.wrapping_add(0x24)) - count as f32;
            h.put_f32(block.wrapping_add(0x24), v);
        }
        h.write_u16(block.wrapping_add(0x2c), count as u16);
        h.write_u16(block.wrapping_add(6), h.read_u16(block.wrapping_add(6)).wrapping_add(count.wrapping_add(1) as u16));
        h.write_u8(block.wrapping_add(0x2e), h.read_u8(block.wrapping_add(0x2e)).wrapping_add(1));
        let clock = h.read_u32(CLOCK);
        h.write_u32(body.wrapping_add(0x248), h.read_u32(clock.wrapping_add(8)));
        let code = (if alt { 3 } else { 1 }) + u32::from(barrel_w != 0);
        h.call("barrel step feedback 105fa0", GuestCall::new(FEEDBACK).ebx(object).args([code])).await;
        let body2 = h.body(Datum(object));
        let def2 = h.definition(h.read_u32(body2));
        let rec2 = h.read_u32(def2.wrapping_add(0x2d4)).wrapping_add(off_ec);
        let one2 = h.f32_at(ONE);
        if h.f32_at(rec2.wrapping_add(0x9c)) > 0.0 && (h.read_u32(rec2) >> 4) & 1 == 0 {
            h.put_f32(body2.wrapping_add(off34).wrapping_add(0x1b8), one2);
        }
        if h.f32_at(rec.wrapping_add(0xa0)) > 0.0 {
            h.put_f32(body.wrapping_add(off34).wrapping_add(0x1bc), one2);
        }
        let mode_record = h.read_u32(MODE_RECORD);
        if h.read_u32(mode_record.wrapping_add(8)) == 2 {
            let owner = h.call("barrel step owner 101fb0", GuestCall::new(OWNER).eax(object)).await.eax;
            if owner != NONE {
                let notice = h.read_u32(h.body(Datum(owner)).wrapping_add(0x13c));
                if notice != NONE {
                    let call = GuestCall::new(OWNER_NOTICE).eax(notice).ecx((mode_record & !0xff) | 1);
                    h.call("barrel step owner notice 1628f0", call).await;
                }
            }
        }
        if holder != NONE && h.read_u32(h.body(Datum(holder)).wrapping_add(0x13c)) != NONE {
            let (a, b) = (h.read_u32(def.wrapping_add(0x27c)), h.read_u32(def.wrapping_add(0x280)));
            h.call("barrel step holder notice d0e60", GuestCall::new(HOLDER_NOTICE).eax(holder).args([a, b])).await;
        }
        let one3 = h.f32_at(ONE);
        let heat = h.f32_at(rec.wrapping_add(0xa4)) + h.f32_at(body.wrapping_add(0x180));
        let bit3 = (h.read_u8(body.wrapping_add(0x12c)) >> 3) & 1 != 0;
        h.put_f32(body.wrapping_add(0x180), heat);
        let mut check_one = true;
        if !bit3 {
            let cap = h.read_u32(def.wrapping_add(0x154));
            if heat > f32::from_bits(cap) {
                h.write_u32(body.wrapping_add(0x180), cap);
                check_one = false;
            }
        }
        if check_one && heat > one3 {
            h.put_f32(body.wrapping_add(0x180), one3);
        }
        if (h.read_u32(def.wrapping_add(0x12c)) >> 26) & 1 == 0 {
            let cue = h.read_u32(rec.wrapping_add(0xa8));
            h.call("barrel step heat cue 101db0", GuestCall::new(HEAT_CUE).ebx(object).xmm0(u128::from(cue))).await;
        }
        let state = 1 + u32::from(barrel_w != 0);
        h.call("barrel step set state 1058b0", GuestCall::new(SET_STATE).args([object, state, 0])).await;
        if !alt {
            h.write_u8(block.wrapping_add(4), h.read_u8(block.wrapping_add(4)) | 2);
            h.write_u8(body.wrapping_add(0x16c), h.read_u8(body.wrapping_add(0x16c)) | 1);
            let word = i32::from(h.read_u16(rec.wrapping_add(0x36)) as i16) as u32;
            h.call("barrel step holder cue bfc30", GuestCall::new(HOLDER_CUE).eax(word).ecx(holder).args([1])).await;
        }
        if holder != NONE && sel_b != NONE {
            let unit = h.call("barrel step holder unit c7100", GuestCall::new(HOLDER_UNIT).ecx(holder)).await.eax;
            let target = if unit != NONE { unit } else { holder };
            h.call("barrel step unit effect d03e0", GuestCall::new(UNIT_EFFECT).edi(target).args([sel_b])).await;
        }
        if h.read_u16(def.wrapping_add(0x292)) == 3 && barrel_w == 1 {
            h.write_u8(body.wrapping_add(0x16c), h.read_u8(body.wrapping_add(0x16c)) | 8);
        }
        if holder != NONE {
            'unit: {
                let first = h.call("barrel step typed lookup badc0", GuestCall::new(addr::GET_TYPED).eax(holder).args([3])).await.eax;
                if first == 0 || h.read_u32(first.wrapping_add(0x13c)) == NONE {
                    break 'unit;
                }
                let second = h.call("barrel step typed lookup badc0", GuestCall::new(addr::GET_TYPED).eax(holder).args([3])).await.eax;
                let player = if second == 0 { NONE } else { h.read_u32(second.wrapping_add(0x13c)) };
                let players = h.read_u32(PLAYERS);
                let array = h.read_u32(players.wrapping_add(0x44));
                let record = array.wrapping_add((player & 0xffff).wrapping_mul(0x21c));
                let selector = i32::from(h.read_u16(record.wrapping_add(0x28)) as i16);
                if selector == -1 {
                    break 'unit;
                }
                let curve = h.f32_at(block.wrapping_add(0x20));
                let word = u32::from(h.read_u16(rec.wrapping_add(0xc0)));
                let call = GuestCall::new(FADE_CURVE).eax((array & 0xffff_0000) | word).xmm0(u128::from(curve.to_bits()));
                let x = f32::from_bits(h.call("barrel step fade curve 17ca10", call).await.xmm0 as u32);
                let (from, to) = (h.f32_at(rec.wrapping_add(0xb0)), h.f32_at(rec.wrapping_add(0xb4)));
                let v = (to - from) * x + from;
                h.put_f32(s.wrapping_add(0x44), v);
                h.call("barrel step player look 187510", GuestCall::new(PLAYER_LOOK).eax(selector as u32).ebx(selector as u32).args([0, v.to_bits()])).await;
            }
            h.call("barrel step trigger notice c86e0", GuestCall::new(TRIGGER_NOTICE).eax(holder).args([1])).await;
        }
    }

    if h.f32_at(body.wrapping_add(0x180)) > h.f32_at(def.wrapping_add(0x158)) {
        let r = draw(h);
        h.write_u32(s.wrapping_add(0x40), r);
        let b = f64::from(r) * f64::from(h.f32_at(DRAW_SCALE));
        if f64::from(h.f32_at(def.wrapping_add(0x15c))) > b {
            h.call("barrel step cool 104030", GuestCall::new(COOL).esi(object)).await;
        }
    }
    h.write_u8(block, 0);
    if (h.read_u32(rec) >> 12) & 1 != 0 {
        let record = h.call("barrel step barrel effect 101b10", GuestCall::new(BARREL_EFFECT).ecx(barrel).edx(object)).await.eax;
        let first = h.call("barrel step holder effect 101ec0", GuestCall::new(HOLDER_EFFECT).eax(object)).await.eax;
        let buffer = s.wrapping_add(0x70);
        let call = GuestCall::new(MARKERS).ecx(0).ebx(buffer).args([first, record, 0x40]);
        let found = h.call("barrel step markers b8d30", call).await.eax as u16 as i16;
        if found >= 1 {
            let k = u32::from(h.read_u8(block.wrapping_add(0x2e))) % (found as u32);
            let second = h.call("barrel step holder effect 101ec0", GuestCall::new(HOLDER_EFFECT).eax(object)).await.eax;
            h.write_u32(s.wrapping_add(0x6c), record);
            let at = s.wrapping_add(k.wrapping_mul(0x70));
            for i in 0..3 {
                let v = h.read_u32(at.wrapping_add(0xd0 + 4 * i));
                h.write_u32(s.wrapping_add(0x54 + 4 * i), v);
            }
            let word = i32::from(h.read_u16(at.wrapping_add(0x70)) as i16) as u32;
            for i in 0..3 {
                let v = h.read_u32(at.wrapping_add(0xac + 4 * i));
                h.write_u32(s.wrapping_add(0x60 + 4 * i), v);
            }
            let call = GuestCall::new(MARKER_EFFECT)
                .edx(0)
                .xmm0(u128::from(s28.to_bits()))
                .args([sel_a, second, word, 1, s.wrapping_add(0x54), s20.to_bits(), 0, 0, 0]);
            h.call("barrel step marker effect 176970", call).await;
        }
    } else {
        let instance = h.read_u32(block.wrapping_add(0x30));
        let call = GuestCall::new(EFFECT_INSTANCE).eax(sel_a).ecx(object).args([instance, s28.to_bits(), s20.to_bits()]);
        let r = h.call("barrel step effect instance 1039a0", call).await;
        h.write_u32(block.wrapping_add(0x30), r.eax);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use guest_layout::Datum;
    use guest_layout::entry::{GuestCall, Regs};

    use super::*;
    use crate::damage::guest::GuestMem;

    const ENTRY: u32 = 0x0200_0000;
    const HEADERS: u32 = 0x0010_0000;
    const BODY: u32 = 0x0011_0000;
    const HOLDER_BODY: u32 = 0x0011_8000;
    const DEF: u32 = 0x0012_0000;
    const REC: u32 = 0x0013_0000;
    const TABLE: u32 = 0x0014_0000;
    const PLAYER_DATA: u32 = 0x0015_0000;
    const PLAYER_ARRAY: u32 = 0x0016_0000;
    const TYPED: u32 = 0x0017_0000;
    const OBJECT: u32 = 0xe100_0001;
    const HOLDER: u32 = 0xe100_0002;

    struct Scripted {
        bytes: HashMap<u32, u8>,
        calls: Vec<GuestCall>,
    }

    impl GuestMem for Scripted {
        fn read_u8(&self, at: u32) -> u8 {
            self.bytes.get(&at).copied().unwrap_or(0)
        }
        fn read_u16(&self, at: u32) -> u16 {
            u16::from_le_bytes([self.read_u8(at), self.read_u8(at + 1)])
        }
        fn read_u32(&self, at: u32) -> u32 {
            u32::from(self.read_u16(at)) | u32::from(self.read_u16(at + 2)) << 16
        }
        fn write_u8(&mut self, at: u32, v: u8) {
            self.bytes.insert(at, v);
        }
        fn write_u16(&mut self, at: u32, v: u16) {
            for (i, b) in v.to_le_bytes().into_iter().enumerate() {
                self.bytes.insert(at + i as u32, b);
            }
        }
        fn write_u32(&mut self, at: u32, v: u32) {
            for (i, b) in v.to_le_bytes().into_iter().enumerate() {
                self.bytes.insert(at + i as u32, b);
            }
        }
        fn header(&self, h: Datum) -> u32 {
            HEADERS + (h.0 & 0xffff) * 12
        }
        fn definition(&self, _: u32) -> u32 {
            DEF
        }
        fn info(&mut self, _: Datum) -> u32 {
            0
        }
        fn enter(&mut self, _: u32) {}
    }

    impl Callout for Scripted {
        async fn call(&mut self, _: &'static str, c: GuestCall) -> Regs {
            let eax = if c.target == addr::GET_TYPED { TYPED } else { 0 };
            self.calls.push(c);
            Regs { eax, ..Regs::default() }
        }
    }

    /// A barrel that fires (magazine word `0xffff`, no gates) with a one-entry
    /// pattern whose effect pair is set, held by a unit whose player has a
    /// script look selector of 3 and a look blend from 2.0 to 6.0.
    fn fired_barrel() -> Scripted {
        let mut s = Scripted { bytes: HashMap::new(), calls: Vec::new() };
        s.write_u32(HEADERS + 12 + 8, BODY);
        s.write_u32(HEADERS + 24 + 8, HOLDER_BODY);
        s.write_u8(BODY + 0x12c, 1);
        s.write_u32(BODY + 0x154, HOLDER);
        s.write_u32(DEF + 0x2d4, REC);
        s.write_u16(REC + 0x28, 0xffff);
        s.write_u32(REC + 0xe4, 1);
        s.write_u32(REC + 0xe8, TABLE);
        s.write_u32(TABLE + 0x20, 0x1234);
        s.put_f32(REC + 0xb0, 2.0);
        s.put_f32(REC + 0xb4, 6.0);
        s.put_f32(ONE, 1.0);
        s.write_u32(PLAYERS, PLAYER_DATA);
        s.write_u32(PLAYER_DATA + 0x44, PLAYER_ARRAY);
        s.write_u16(PLAYER_ARRAY + 0x28, 3);
        s
    }

    fn run(s: &mut Scripted) {
        let mut f = std::pin::pin!(step(s, ENTRY, OBJECT, 0));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(f.as_mut().poll(&mut cx).is_ready(), "a scripted host answers at once");
    }

    #[test]
    fn the_player_look_call_carries_the_selector_in_both_registers_and_the_blend() {
        let mut s = fired_barrel();
        run(&mut s);
        let look: Vec<&GuestCall> = s.calls.iter().filter(|c| c.target == PLAYER_LOOK).collect();
        assert_eq!(look.len(), 1, "one look call");
        let c = look[0];
        // The fade curve answers 0.0, so the blend is the record's first float.
        assert_eq!((c.eax, c.ebx), (Some(3), Some(3)));
        assert_eq!(c.args.as_slice(), [0, 2.0f32.to_bits()].as_slice());
    }
}
