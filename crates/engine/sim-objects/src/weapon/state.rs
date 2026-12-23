//! `fdfb0..fe5ff`: the frame and the weapon-wide state, in order (field
//! names L, from what the code does with them):
//!
//! 1. `101690(object)`: `first`, a byte.
//! 2. `d1490` with body `+154` when body `+12c` bit 0 (else none) and the
//!    object: the charge, a float; the blend is the charge, or 1.0 or 0.0
//!    (on `first`) when definition `+12c` bit 27 is set.
//! 3. The owner: `101fb0(object)`, and when it answers, that object's
//!    `+13c`, the holder. Body `+194` (a handle) is checked with `badc0(-1)`
//!    and cleared to none when it no longer resolves.
//! 4. `105e80(object)`: the result byte so far.
//! 5. The animation block at body `+12a` (an offset into the body, none for
//!    `ffff`): `1daea0` on its graph, `1cb710(bf600, object, 0, 0, 0)`, then
//!    `105740` or `105800` by the block's flags, and the result set when
//!    the block is still playing.
//! 6. The countdown at body `+19e` unless body `+16c` bit 5; at zero (or
//!    below) it sets that bit.
//! 7. `10d4e0(object)` when definition `+12c` bit 10, no parent and in the
//!    world; `105840(object)` when body `+16e` bit 7.
//! 8. The value at body `+18c` moves toward body `+190` (toggled between
//!    0 and 1 when body `+16e` bit 0) by definition `+2d8` or `+2dc` ×
//!    the tick, with `1039a0` the first time (body `+16c` bit 4) when
//!    definition `+248` or `+250` is set, which it takes in `eax`.
//! 9. The heat at body `+180`: above zero and at or over definition `+154`
//!    it starts overheating (`101f20`, `c86e0` when that answers, `105fa0(0e)`
//!    unless definition `+292` is 3 with `+16c` bit 3, which is cleared); it
//!    cools by definition `+160` or `+168` × the tick (scaled by
//!    `1 - body +184 × definition +254` when that is positive) while body
//!    `+188` is zero, and `1685a6` decides when the overheat ends
//!    (`105fa0(0f)`).
//! 10. The effect at body `+244` follows body `+16c` bit 1 against body
//!     `+12c` bit 1 (`103a60` makes it, `177610` or `177260` ends it) when
//!     definition `+170` is set.
//! 11. Body `+188` cleared, the rounds at body `+17c` counted down, the
//!     body `+16e` bits copied to the frame bytes `[S+1c..+21]`, and
//!     `[S+16]` set (with body `+174` cleared) when the weapon is not
//!     ready (body `+16e` bit 5, `+17c` positive, or `+16c` bit 1).
//! 12. `fdd50(object, i)` for each of the definition's `+2c0` entries,
//!     OR-ed into the result.

use super::*;
use crate::scenery::AnimationBlock;

/// The frame count of an animation graph's answer (`+14`, signed 16 bits).
const FRAME_COUNT: u32 = 0x14;
/// The states `105fa0` is given: the overheat begins, the overheat ends.
const OVERHEAT_BEGIN: u32 = 0x0e;
const OVERHEAT_END: u32 = 0x0f;

/// What the state group leaves for the groups after it.
pub(super) struct Run {
    /// `[S+30]`: the owner's holder, none when it has none.
    pub holder: u32,
    /// `[S+38]`: the blend.
    pub blend: f32,
}

pub(super) async fn run<H: WeaponHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    frame: &mut Frame,
    object: u32,
    def: &Definition,
    k: &Constants,
) -> Run {
    use self::body::*;
    let first = host.first(body, object).await;
    let handle = if body.b8(FLAGS) & 1 != 0 { body.b32(HOLDER) } else { NONE };
    let charge = host.charge(body, handle, object).await;
    frame.set(Frame::NOT_READY, 0);
    let mut holder = NONE;
    let mut blend = charge;
    if def.flags_12c >> 27 & 1 != 0 {
        blend = if first != 0 { 1.0 } else { 0.0 };
    }

    let owner = host.owner(body, object).await;
    if owner != NONE {
        let h = host.holder_of(owner);
        if h != NONE {
            holder = h;
        }
    }
    let link = body.b32(LINK);
    if link != NONE && host.lookup(body, link).await == 0 {
        body.put32(LINK, NONE);
    }

    let ready = host.ready(body, object).await;
    frame.set(Frame::RESULT, ready);
    animation(host, body, frame, object).await;

    // `fe167`: the countdown.
    if body.b8(STATE_FLAGS) >> 5 & 1 == 0 {
        let left = body.b16(COUNTDOWN).wrapping_sub(1);
        body.put16(COUNTDOWN, left);
        if (left as i16) <= 0 {
            body.put8(STATE_FLAGS, body.b8(STATE_FLAGS) | 0x20);
        }
        frame.set(Frame::RESULT, 1);
    }
    let in_world = body.field(ObjectCore::BODY_FLAGS) >> 8 & 1 != 0;
    if def.flags_12c >> 10 & 1 != 0 && body.field(ObjectCore::PARENT).raw() == NONE && in_world {
        host.detached(body, object).await;
    }
    if body.b8(SHOT_FLAGS) >> 7 & 1 != 0 {
        host.flagged(body, object).await;
    }

    value(host, body, frame, object, def, k).await;
    heat(host, body, frame, object, def, k).await;
    effect(host, body, object, def).await;

    // `fe517`.
    body.putf(HEAT_HOLD, 0.0);
    let rounds = body.b16(BUSY_TICKS);
    if (rounds as i16) > 0 {
        body.put16(BUSY_TICKS, rounds.wrapping_sub(1));
        frame.set(Frame::RESULT, 1);
    }
    // `fe53e`: the body `+16e` bits into the frame bytes.
    let flags = body.b16(SHOT_FLAGS);
    frame.set(Frame::INPUTS + 4, (flags >> 3) as u8 & 1);
    frame.set(Frame::INPUTS + 5, (flags >> 4) as u8 & 1);
    frame.set(Frame::INPUTS + 2, (flags >> 8) as u8 & 1);
    frame.set(Frame::INPUTS, (flags >> 1) as u8 & 1);
    frame.set(Frame::INPUTS + 1, (flags >> 2) as u8 & 1);
    frame.set(Frame::INPUTS + 6, 0);
    let busy = body.b8(SHOT_FLAGS) >> 5 & 1 != 0;
    if busy || (body.b16(BUSY_TICKS) as i16) > 0 || body.b8(STATE_FLAGS) >> 1 & 1 != 0 {
        body.put8(INPUT_COUNT, 0);
        frame.set(Frame::NOT_READY, 1);
        frame.set(Frame::RESULT, 1);
    }

    // `fe5c8`: the definition's entries; the index is `movsx`-ed each turn.
    if def.entries > 0 {
        let mut i = 0u32;
        loop {
            let r = host.entry(body, object, i).await;
            frame.set(Frame::RESULT, frame.get(Frame::RESULT) | r);
            i = i.wrapping_add(1);
            if (i as u16 as i16 as i32) >= def.entries {
                break;
            }
        }
    }
    Run { holder, blend }
}

/// `fe0ab..fe167`: the animation block.
async fn animation<H: WeaponHost>(host: &mut H, body: &mut ObjectRecord, frame: &mut Frame, object: u32) {
    use self::body::*;
    if body.b16(ANIMATION) == 0xffff {
        return;
    }
    let at = i32::from(body.b16(ANIMATION) as i16) as u32;
    let mut graph = 0;
    if body.b16(at.wrapping_add(AnimationBlock::INDEX.offset)) != 0xffff {
        let (datum, arg) = (body.b32(at.wrapping_add(AnimationBlock::TAG.offset)), body.b32(at.wrapping_add(AnimationBlock::KEY_LOW.offset)));
        graph = host.graph(body, datum, arg).await;
    }
    host.animate(body, object, at).await;
    if body.b8(at.wrapping_add(AnimationBlock::PLAYING.offset)) & 1 != 0 {
        host.playing(body, object).await;
    } else if body.b8(at.wrapping_add(AnimationBlock::PHASE.offset)) & 2 != 0 || (graph != 0 && host.read16(graph.wrapping_add(FRAME_COUNT)) == 1) {
        host.stopped(body, object).await;
    }
    // `fe142`: the block still plays.
    if body.b32(at.wrapping_add(AnimationBlock::TAG.offset)) != NONE
        && body.b16(at.wrapping_add(AnimationBlock::INDEX.offset)) != 0xffff
        && body.b8(at.wrapping_add(AnimationBlock::ACTIVE.offset)) & 1 != 0
        && body.b8(at.wrapping_add(AnimationBlock::PHASE.offset)) & 9 == 0
        && graph != 0
        && (host.read16(graph.wrapping_add(FRAME_COUNT)) as i16) > 1
    {
        frame.set(Frame::RESULT, 1);
    }
}

/// `fe1dc..fe2f6`: the value toward its target.
async fn value<H: WeaponHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    frame: &mut Frame,
    object: u32,
    def: &Definition,
    k: &Constants,
) {
    use self::body::*;
    if body.b8(SHOT_FLAGS) & 1 != 0 {
        // The target toggles between 0 and 1.
        let target = body.bf(VALUE_GOAL);
        body.put8(STATE_FLAGS, body.b8(STATE_FLAGS) & 0xef);
        body.putf(VALUE_GOAL, if target == 0.0 { 1.0 } else { 0.0 });
    }
    let (current, target) = (body.bf(VALUE), body.bf(VALUE_GOAL));
    // Equal (and neither a NaN): nothing moves.
    if current == target {
        return;
    }
    let rising = target > current;
    if body.b8(STATE_FLAGS) >> 4 & 1 == 0 {
        let start = if rising { def.value_up_start } else { def.value_down_start };
        if start != NONE {
            // `fe252..fe26f`: `eax` still holds the start at the call.
            host.value_started(body, start, object).await;
        }
        body.put8(STATE_FLAGS, body.b8(STATE_FLAGS) | 0x10);
    }
    let (current, target) = (body.bf(VALUE), body.bf(VALUE_GOAL));
    let moved = if rising {
        let x = def.value_rise * k.tick + current;
        if x > target { target } else { x }
    } else {
        let x = current - def.value_fall * k.tick;
        if x > target { x } else { target }
    };
    body.putf(VALUE, moved);
    frame.set(Frame::RESULT, 1);
}

/// `fe2f6..fe4a7`: the heat and its overheat.
async fn heat<H: WeaponHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    frame: &mut Frame,
    object: u32,
    def: &Definition,
    k: &Constants,
) {
    use self::body::*;
    if below_or_equal(body.bf(HEAT), 0.0) {
        return;
    }
    let overheated = |b: &ObjectRecord| b.b8(STATE_FLAGS) >> 1 & 1 != 0;
    // A registered step's latch (docs/games/h3/weapons.md, "The heat
    // latch"): at the limit, a game's rule may defer the overheat and the
    // cooling.
    let mut latched = false;
    if !below(body.bf(HEAT), def.heat_limit) {
        let rule = super::registered::heat(host, body, object, def);
        latched = rule.latched;
        if !latched && !overheated(body) {
            body.put8(STATE_FLAGS, body.b8(STATE_FLAGS) | 2);
            let handle = host.overheat_owner(body, object).await;
            if handle != NONE {
                host.overheat_notify(body, handle).await;
            }
            if (def.kind == 3 || rule.clears_hold) && body.b8(STATE_FLAGS) >> 3 & 1 != 0 {
                body.put8(STATE_FLAGS, body.b8(STATE_FLAGS) & 0xf7);
            } else {
                host.overheat_state(body, object, OVERHEAT_BEGIN).await;
            }
        }
    }
    // `fe36a`: cooling, while the heat is not frozen.
    if body.bf(HEAT_HOLD) == 0.0 && !latched {
        let hot = overheated(body);
        let bits = body.b8(STATE_FLAGS);
        let rate = if hot && def.cool_overheated > 0.0 { def.cool_overheated } else { def.cool };
        let mut cool = k.tick * rate;
        if def.cool_scale > 0.0 {
            cool *= 1.0 - body.bf(AGE) * def.cool_scale;
        }
        let heat = body.bf(HEAT) - cool;
        body.putf(HEAT, if 0.0 > heat { 0.0 } else { heat });
        if hot && bits >> 2 & 1 == 0 {
            let ticks = host.overheat_ticks(body, object).await;
            let ticks = if (ticks as u16 as i16) <= 1 { 1 } else { ticks };
            let ratio = (body.bf(HEAT) - def.heat_floor) / cool;
            if !below(f32::from(ticks as u16 as i16), ratio) {
                body.put8(STATE_FLAGS, body.b8(STATE_FLAGS) | 4);
                host.overheat_state(body, object, OVERHEAT_END).await;
            }
        }
    }
    // `fe475`.
    if overheated(body) && def.heat_floor > body.bf(HEAT) {
        body.put8(STATE_FLAGS, body.b8(STATE_FLAGS) & 0xf9);
    }
    frame.set(Frame::RESULT, 1);
}

/// `fe4a7..fe517`: the effect follows the body's bit against the
/// definition's.
async fn effect<H: WeaponHost>(host: &mut H, body: &mut ObjectRecord, object: u32, def: &Definition) {
    use self::body::*;
    if def.effect == NONE {
        return;
    }
    let owner_bit = body.b8(FLAGS) >> 1 & 1 != 0;
    let on = body.b8(STATE_FLAGS) >> 1 & 1 != 0;
    let want = on && !owner_bit;
    let have = body.b32(EFFECT) != NONE;
    if want == have {
        return;
    }
    if want {
        let made = host.effect_new(body, object, def.effect).await;
        body.put32(EFFECT, made);
    } else {
        let effect = body.b32(EFFECT);
        if owner_bit {
            host.effect_stop(body, effect).await;
        } else {
            host.effect_end(body, effect).await;
        }
        body.put32(EFFECT, NONE);
    }
}
