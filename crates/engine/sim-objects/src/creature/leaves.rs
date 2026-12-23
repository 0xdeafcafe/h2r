//! The small functions `118700` calls for its animation and timer steps
//! (read at their addresses with `h2 disasm`; no lifted function calls
//! them): the attachments `119380`, the settle test `119bc0`, the state
//! query `119500`, the query after `1195c0` with its transition `119650`,
//! and the countdown end `11a140`. The unparented move `1197b0` is
//! [`super::unparented`].
//!
//! | Function | In | Out |
//! |---|---|---|
//! | `119380` attachments | stack: object, out (`ret 8`) | `al`; the out block (`0xc` bytes) |
//! | `119bc0` settle | `eax` object | `al` |
//! | `119500` query | `eax` object, `edx` block, stack: action (`ret 4`) | the block's `+4`; `edx` kept |
//! | `1195c0` query after | `edx` object, `ebx` block | `eax` |
//! | `119650` transition | `eax` state, `edi` first state, stack: object, value, flag (`ret c`) | `al` |
//! | `11a140` countdown end | `ebx` object; its frame `0x88` bytes | the damage record applied |
//!
//! The animation block is the body's at its signed word `+12a`. A state is
//! a string id; `0x7000101` is "none" in the attachment block's two state
//! words (`+0`, `+4`). Each kernel's `eax` is retail's where a caller can
//! read it: the full register for the typed entries, though `118700` reads
//! only `al` (or `edx`).

use super::{Crea, CreatureHost, MOVING, NONE, at, float, update_byte};

/// The "no state" string id.
pub const NO_STATE: u32 = 0x0700_0101;
/// The first argument `119380` passes `1cb710`.
const ADVANCE_TAG: u32 = 0x000b_f600;
/// The state after which `119380` marks the body (`+12c` bit 3) and the
/// block (`+6c` bit 0).
const SNAP_STATE: u32 = 0x0c00_0043;
/// The channel mask `119650` passes `1cd070`.
const INSTALL_MASK: u32 = 0x3f;
/// `.rdata`: the least rate `119650` passes `ba350`.
const RATE_FLOOR: u32 = 0x0044_54e4;
/// The state `1195c0` ends with `1ccba0` when the transition fails.
const IDLE_STATE: u32 = 0x0400_000c;
/// The states `119500` gives an unparented falling creature: fast, slow.
const FALLING_FAST: u32 = 0x0d00_003f;
const FALLING: u32 = 0x0800_001e;
/// The states `119500` gives the actions 1 to 5.
const ACTION_STATES: [u32; 5] = [0x0400_000c, 0x0a00_0017, 0x0900_0016, 0x0a00_0014, 0x0900_0015];
/// `11a140`'s frame under its entry `esp`: the damage record.
pub const COUNTDOWN_FRAME: u32 = 0x88;

fn sext16(v: u16) -> u32 {
    i32::from(v as i16) as u32
}

/// The animation block of `body`.
pub(super) fn anim_block<H: CreatureHost>(h: &H, body: u32) -> u32 {
    at(body, sext16(h.read16(at(body, 0x12a))))
}

/// `119bc0 (eax: object) -> al`. 0 when the body is held (`+10a` bit 2);
/// else 1 when the flag word `+12c` holds bit 5 or bit 4. Above `al`,
/// retail's `eax` is the header offset `(object & ffff) * 3`.
pub fn settle<H: CreatureHost>(h: &H, object: u32) -> u32 {
    let body = h.body(object);
    let upper = (object & 0xffff).wrapping_mul(3) & !0xff;
    if (h.read8(at(body, 0x10a)) >> 2) & 1 != 0 {
        return upper;
    }
    let flags = h.read8(at(body, 0x12c));
    upper | u32::from((flags >> 5) & 1 != 0 || (flags >> 4) & 1 != 0)
}

/// `119500 (eax: object, edx: block; action: stack 0)`; `ret 4`. Nothing
/// when the block's byte `+8` is 0. A body with `+12c` bit 5, state byte
/// `+17c` 1 or 3 and no parent falls: the block's `+4` is
/// [`FALLING_FAST`] when its `+90` is above `[45dbd8]`, else [`FALLING`].
/// Otherwise the actions 1 to 5 name a state ([`ACTION_STATES`]), others
/// none. Retail's `eax`: the object, the body, or the action less one.
pub fn query<H: CreatureHost>(h: &mut H, object: u32, block: u32, action: u32) -> u32 {
    if h.read8(at(block, 8)) == 0 {
        return object;
    }
    let body = h.body(object);
    if (h.read8(at(body, 0x12c)) >> 5) & 1 != 0 {
        let state = h.read8(at(body, 0x17c));
        if (state == 1 || state == 3) && h.read32(at(body, 0x14)) == NONE {
            let fast = float(h, at(body, 0x90)) > float(h, MOVING);
            h.write32(at(block, 4), if fast { FALLING_FAST } else { FALLING });
            return body;
        }
    }
    let index = action.wrapping_sub(1);
    if index <= 4 {
        h.write32(at(block, 4), ACTION_STATES[index as usize]);
    }
    index
}

/// `119380 (object, out: stack) -> al`; `ret 8`. The out block is two
/// "none" states and a cleared word. With an animation (block word `+0`
/// and half `+6` not none) it is advanced (`1cb710`); one that ran (block
/// `+12` bit 0, `+11` bit 1 and not bits 0 or 3) answers 1, marks the body
/// and block after [`SNAP_STATE`], and a body with `+12c` bit 1 and not
/// bit 2 loses bit 1, sets the out byte `+b` and, with `+134` set, passes
/// the block's two states on (`2116c0`). Unless the body is held
/// (`+10a` bit 2) the out block then takes the body's two states
/// (`+13c`, `+140`) and one of three flag bytes, and the answer is 1.
///
/// Retail also stores a 0 byte over its own `out` argument (the answer
/// of the paths that do not run); the typed entry does that.
pub async fn attachments<H: CreatureHost>(h: &mut H, object: u32, out: u32) -> u8 {
    let body = h.body(object);
    let anim = anim_block(h, body);
    for i in [0, 4, 8] {
        h.write32(at(out, i), 0);
    }
    h.write32(out, NO_STATE);
    h.write32(at(out, 4), NO_STATE);
    let mut ran = 0;
    if h.read32(anim) != NONE && h.read16(at(anim, 6)) != 0xffff {
        let state = h.read32(at(anim, 0x7c));
        let args = [
            ADVANCE_TAG,
            object,
            sext16(h.read16(at(body, 0x110))) >> 5,
            at(body, sext16(h.read16(at(body, 0x10e)))),
            at(body, sext16(h.read16(at(body, 0x112)))),
        ];
        h.advance(anim, args).await;
        let (done, kind) = (h.read8(at(anim, 0x12)), h.read8(at(anim, 0x11)));
        if done & 1 != 0 && kind & 9 == 0 && kind & 2 != 0 {
            if state == SNAP_STATE {
                update_byte(h, at(body, 0x12c), |f| f | 8);
                update_byte(h, at(anim, 0x6c), |f| f | 1);
            }
            let flags = h.read8(at(body, 0x12c));
            if (flags >> 1) & 1 != 0 && (flags >> 2) & 1 == 0 {
                update_byte(h, at(body, 0x12c), |f| f & 0xfd);
                h.write8(at(out, 0xb), 1);
                if h.read32(at(body, 0x134)) != NONE {
                    let (first, second) = (h.read32(at(anim, 0x70)), h.read32(at(anim, 0x7c)));
                    h.pending(object, first, second).await;
                }
            }
            ran = 1;
        }
    }
    if (h.read8(at(body, 0x10a)) >> 2) & 1 != 0 {
        return ran;
    }
    let first = h.read32(at(body, 0x13c));
    h.write32(out, first);
    let second = h.read32(at(body, 0x140));
    h.write32(at(out, 4), second);
    let action = h.read8(at(body, 0x144));
    if action & 1 != 0 {
        h.write8(at(out, 9), 1);
        let v = (h.read8(at(body, 0x144)) >> 1) & 1;
        h.write8(at(out, 0xa), v);
        update_byte(h, at(body, 0x12c), |f| f | 2);
    } else if (h.read8(at(body, 0x12c)) >> 1) & 1 != 0 && action & 4 == 0 {
        let state = h.read32(at(anim, 0x7c));
        h.write32(at(out, 4), state);
    } else {
        h.write8(at(out, 8), 1);
    }
    1
}

/// `119650 (eax: state, edi: first; object, value, flag: stack) -> al`;
/// `ret c`. Both states none answers 1 at once; else `1cd070` installs
/// them (the answer; 0 ends it). Then, when either state differs from the
/// block's (`+70`, `+7c`) and is not none, the rate `ba350` is the floor
/// `[4454e4]` when that is above `value`, else `value` when above
/// `[45dbd8]`, else none is set. The flag byte retail stores over its
/// own argument is dead (`1195c0`'s only call passes 0).
async fn transition<H: CreatureHost>(h: &mut H, object: u32, state: u32, first: u32, value: u32, flag: u32) -> u32 {
    let body = h.body(object);
    let anim = anim_block(h, body);
    let (old_first, old_state) = (h.read32(at(anim, 0x70)), h.read32(at(anim, 0x7c)));
    let (eax, installed) = if first == NO_STATE && state == first {
        ((body & !0xff) | 1, 1)
    } else {
        let r = h.install(state, anim, [first, NO_STATE, NO_STATE, flag, INSTALL_MASK]).await;
        if r & 0xff == 0 {
            return r;
        }
        (r, r as u8)
    };
    let first_moved = old_first != first && first != NO_STATE;
    let state_moved = old_state != state && state != NO_STATE;
    if !first_moved && !state_moved {
        return eax;
    }
    let floor = h.read32(RATE_FLOOR);
    let rate = if f32::from_bits(floor) > f32::from_bits(value) {
        floor
    } else if f32::from_bits(value) > float(h, MOVING) {
        value
    } else {
        return eax;
    };
    let r = h.rate(object, rate).await;
    (r & !0xff) | u32::from(installed)
}

/// `1195c0 (edx: object, ebx: block) -> eax`. When the block's two states
/// match the animation's (or are none), its byte `+b` is 0 and the
/// animation is set, nothing: `eax` the block's `+4`. Otherwise the
/// transition `119650` (value 0, flag 0); a failed one to [`IDLE_STATE`]
/// ends with `1ccba0` (retail's tail jump), its `eax`.
pub async fn query_after<H: CreatureHost>(h: &mut H, object: u32, block: u32) -> u32 {
    let body = h.body(object);
    let anim = anim_block(h, body);
    let old_first = h.read32(at(anim, 0x70));
    let first = h.read32(block);
    let mut changed = first != old_first && first != NO_STATE;
    let state = h.read32(at(block, 4));
    if state != h.read32(at(anim, 0x7c)) && state != NO_STATE {
        changed = true;
    }
    if h.read8(at(block, 0xb)) == 0 && h.read32(anim) != NONE && h.read16(at(anim, 6)) != 0xffff && !changed {
        return state;
    }
    let r = transition(h, object, state, first, 0, 0).await;
    if r & 0xff != 0 || h.read32(at(block, 4)) != IDLE_STATE {
        return r;
    }
    h.transition_end(anim).await
}

/// `11a140 (ebx: object)`. The definition's damage link `+16c` (or `+174`
/// when set and the parent's `+f0` is above `[45dbd8]`); none ends it.
/// Otherwise the record is built in the frame at `entry - 0x88` (`d6660`,
/// its word `+7c` none first; `d66d0`; the body's position `+30` copied
/// to `+24` and `+30`) and applied to the parent (`d7b80`). `entry` is
/// the function's entry `esp` (the return address's slot).
pub async fn countdown_end<H: CreatureHost>(h: &mut H, entry: u32, object: u32) {
    let record = entry.wrapping_sub(COUNTDOWN_FRAME);
    let body = h.body(object);
    let definition = h.definition(body);
    let parent = h.body(h.read32(at(body, 0x14)));
    let mut link = h.read32(definition.addr_of(Crea::IMPACT_DAMAGE));
    if float(h, at(parent, 0xf0)) > float(h, MOVING) {
        let alt = h.read32(definition.addr_of(Crea::IMPACT_SHIELD_DAMAGE));
        if alt != NONE {
            link = alt;
        }
    }
    if link == NONE {
        return;
    }
    // The callees' frames lie under the record.
    h.reserve(h.frame().wrapping_sub(record));
    h.write16(at(record, 0x7c), 0xffff);
    h.damage_record(record, link).await;
    h.damage_fill(object, at(record, 8)).await;
    for i in 0..3 {
        let v = h.read32(at(body, 0x30 + 4 * i));
        h.write32(at(record, 0x30 + 4 * i), v);
        h.write32(at(record, 0x24 + 4 * i), v);
    }
    let child = h.read32(at(body, 0x14));
    // `11a207` holds the target in eax, the record in ecx and the body in esi.
    h.child_apply(child, record, body, [record, child, NONE, NONE, NONE, 0]).await;
    h.reserve(0);
}
