//! The biped update `dd360` (docs/engine/sim-world-design.md, slice K3; the
//! `bipd` descriptor's slot `+40`), over the typed systems of [`super`]: the
//! carrier, the timer update, the action request, the animation kind, the
//! landing test, the fall update, the animation state update, the look
//! update and the action callbacks. What is not typed stays a [`BipedHost`]
//! callout: the seat updates, the movement and animation steps, the post
//! state, the entity event and the unit animation state.
//!
//! In order: the carrier (the first ancestor of the parent whose body `+4`
//! bit 26 is clear); a biped without a physics component (body `+b4` none)
//! answers false at once. The timer update starts the answer. Under a
//! vehicle: the seat update, the seat exit outside network mode 4 (the game
//! globals `+c`) and, outside it, with the vehicle's body `+34b` non-zero,
//! the seat's time (definition `+1cc`, stride `b0`, `+20`; else
//! `[45dd24]` seconds) in ticks against `+34b`, which may ask for action
//! `1e`; the answer is true. Under a biped the record's second word is
//! picked by the parent's body `+10a` bit 2, and the answer is true. Under
//! anything else nothing more runs but the look. Unparented: body `+158`
//! zeroed and `+150` normalised (`30bf0`), reset from `[4687a8]` when its
//! length is `[45dbd8]`, unless body `+10a` bit 2 is clear, `+3dc` is not 2
//! and definition `+264` bit 3 is set; the animation kind into body `+34a`;
//! body `+1b0` reset from `[4687a4]` when its squared length is below
//! `[45e02c]`; the two counters `+399`, `+39a` (up to `7f` while body
//! `+348` bit 0 or 1 is set, else cleared, which makes the answer true);
//! the facing update, the movement input, the movement vectors and the
//! movement step; by body `+3dc` state 3 the two state 3 calls, state 1 the
//! landing test then the airborne move, or the walking move with a word at
//! `+34c`, or the fall update (body `+348` bit 1); then the animation state
//! update. Then for every biped the look update; with body `+10a` bit 2 and
//! `+c1` bit 0, the post state (which clears body `+348` bits 0 and 1 when
//! false, else wakes for post and answers true); otherwise the game tick
//! into body `+bc`, the wake for post and the entity event of body `+d4`
//! (flags 4). Last the action callbacks and the unit animation state; the
//! answer is the OR of every answer.
//!
//! The record (three words: two read from the instructions at `dd3df` and
//! `dd3e7`, the second replaced under a biped parent, and zero), the
//! movement output block and two words set to none before the facing update
//! are guest frames ([`BipedHost::frame`]) at retail's offsets from the
//! frame's base, because the callees are handed their addresses.

use super::{BipedHost, NONE, actions, look, post, state};
use crate::biped_leaves::{self, KIND_ADDRESSES, KindIds};
use guest_layout::datum::layout::DATA;
use guest_layout::points;

/// `dd360`'s locals.
const FRAME: u32 = 0x16c;
/// The locals' first byte from the `esp` retail's offsets are from (`S`).
const LOCALS: u32 = 0x10;
/// `.rdata` constants: f32 at `45dd24` (seconds), `45dbd8` and `45e02c`.
const K_45DD24: u32 = 0x0045_dd24;
const K_45DBD8: u32 = 0x0045_dbd8;
const K_45E02C: u32 = 0x0045_e02c;
/// Hold pointers to the default vectors copied into body `+150` and `+1b0`.
const VECTOR_A8: u32 = 0x0046_87a8;
const VECTOR_A4: u32 = 0x0046_87a4;
/// The `imm32`s of `mov dword [esp+1c], imm` at `dd3df` and `mov dword
/// [esp+20], imm` at `dd3e7`.
const RECORD_A: u32 = 0x000d_d3e3;
const RECORD_B: u32 = 0x000d_d3eb;
/// The `imm32`s of `and eax, imm` at `dd51f` and `add eax, imm` at `dd524`.
const PARENT_AND: u32 = 0x000d_d520;
const PARENT_ADD: u32 = 0x000d_d525;
/// The action asked for when the seat's time has run out.
const SEAT_ACTION: u32 = 0x1e;
/// Network mode 4 (`[game globals + c]`), where the seat updates are
/// skipped.
const MODE_4: u8 = 4;

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn f(host: &impl BipedHost, addr: u32) -> f32 {
    f32::from_bits(host.read32(addr))
}

/// `comiss a, b; jbe` is taken: `a` is below or equal to `b`, or either is
/// not a number.
fn below_or_equal(a: f32, b: f32) -> bool {
    !(a > b)
}

fn network_mode_4(host: &impl BipedHost) -> bool {
    host.read8(at(host.read32(points::GAME_GLOBALS.base), 0xc)) == MODE_4
}

/// The names `dd300` compares an animation name with, read from the image.
fn kind_ids(host: &impl BipedHost) -> KindIds {
    let w = |i: usize| host.read32(KIND_ADDRESSES[i]) as i32;
    KindIds { a: w(0), b: w(1), c: w(2), d: w(3), e: w(4), f: w(5), g: w(6), step: host.read8(KIND_ADDRESSES[7]) as i8, i: w(8) }
}

/// One of the counters at body `+399`, `+39a`: up by one unless it is `7f`.
fn count_up(host: &mut impl BipedHost, addr: u32) {
    let n = host.read8(addr);
    if (n as i8) < 0x7f {
        host.write8(addr, n.wrapping_add(1));
    }
}

/// `n` words copied from `from` to `to`, one at a time.
fn copy_words(host: &mut impl BipedHost, from: u32, to: u32, n: u32) {
    for i in 0..n {
        let v = host.read32(at(from, 4 * i));
        host.write32(at(to, 4 * i), v);
    }
}

/// `dd360 (object: stack 0) -> al`; `ret 4`.
pub async fn update<H: BipedHost>(host: &mut H, object: u32) -> bool {
    let b = host.body(object);
    let definition = host.tag_data(host.read32(b));
    let parent = host.read32(at(b, 0x14));
    let carrier = {
        let h = &*host;
        biped_leaves::carrier(parent, |o| {
            let body = h.body(o);
            (h.read32(at(body, 4)), h.read32(at(body, 0x14)))
        })
    };
    if host.read32(at(b, 0xb4)) == NONE {
        return false;
    }
    let block = at(b, host.read16(at(b, 0x12a)) as i16 as i32 as u32);

    // Retail's locals, by their offsets from `S`.
    let base = host.frame(FRAME);
    let local = |k: u32| at(base, k - LOCALS);
    let (record, out) = (local(0x18), local(0x2c));
    let word = host.read32(RECORD_A);
    host.write32(record, word);
    let word = host.read32(RECORD_B);
    host.write32(at(record, 4), word);
    host.write32(at(record, 8), 0);

    let mut result = state::timer_update(host, object).await;
    let mut unparented = false;
    if carrier == NONE {
        unparented = true;
    } else {
        let data = host.read32(host.read32(points::OBJECTS.base).wrapping_add(DATA));
        let header = at(data, (carrier & 0xffff).wrapping_mul(12));
        let kind = host.read8(at(header, 3));
        if kind == 1 {
            let vehicle = host.read32(at(header, 8));
            host.seat_update(object).await;
            if !network_mode_4(host) {
                host.seat_exit(object).await;
            }
            if !network_mode_4(host) && host.read8(at(vehicle, 0x34b)) != 0 {
                let rate = host.read16(at(host.read32(points::GAME_TIME.base), 2)) as i16;
                let mut ticks = biped_leaves::seconds_to_ticks(rate, f(host, K_45DD24));
                let seat = host.read16(at(b, 0x1fc));
                if seat != 0xffff {
                    let seats = host.read32(at(host.tag_data(host.read32(host.body(parent))), 0x1cc));
                    let entry = at(seats, (seat as i16 as i32 as u32).wrapping_mul(0xb0));
                    let seconds = f(host, at(entry, 0x20));
                    if !below_or_equal(seconds, f(host, K_45DBD8)) {
                        ticks = biped_leaves::seconds_to_ticks(rate, seconds);
                    }
                }
                if i32::from(host.read8(at(vehicle, 0x34b))) > ticks {
                    state::action(host, object, SEAT_ACTION).await;
                }
            }
            result = true;
        } else if kind == 0 {
            let carried = host.read32(at(header, 8));
            let bit = (host.read8(at(carried, 0x10a)) >> 2) & 1 != 0;
            let mask = if bit { u32::MAX } else { 0 };
            let word = (mask & host.read32(PARENT_AND)).wrapping_add(host.read32(PARENT_ADD));
            host.write32(at(record, 4), word);
            result = true;
        }
    }

    if unparented {
        let flag = (host.read8(at(b, 0x10a)) >> 2) & 1 != 0;
        let keep = !flag && (host.read8(at(b, 0x3dc)) == 2 || (host.read32(at(definition, 0x264)) >> 3) & 1 != 0);
        if !keep {
            host.write32(at(b, 0x158), 0);
            let length = f32::from_bits(host.normalize(at(b, 0x150)).await);
            if length == f(host, K_45DBD8) {
                let vector = host.read32(VECTOR_A8);
                copy_words(host, vector, at(b, 0x150), 3);
            }
        }
        let name = host.read32(at(block, 0x7c)) as i32;
        let ids = kind_ids(host);
        host.write8(at(b, 0x34a), biped_leaves::animation_kind(name, &ids));

        let (x, y, z) = (f(host, at(b, 0x1b0)), f(host, at(b, 0x1b4)), f(host, at(b, 0x1b8)));
        if !below_or_equal(f(host, K_45E02C), (x * x + y * y) + z * z) {
            let vector = host.read32(VECTOR_A4);
            copy_words(host, vector, at(b, 0x1b0), 3);
        }
        if host.read8(at(b, 0x348)) & 1 != 0 {
            count_up(host, at(b, 0x399));
            result = true;
        } else {
            host.write8(at(b, 0x399), 0);
        }
        if (host.read8(at(b, 0x348)) >> 1) & 1 != 0 {
            count_up(host, at(b, 0x39a));
            result = true;
        } else {
            host.write8(at(b, 0x39a), 0);
        }

        host.write16(local(0x7c), 0xffff);
        host.write16(local(0x7e), 0xffff);
        let did = host.facing_update(object, record).await;
        result |= did;
        host.movement_input(object, out).await;
        host.move_vectors(out, at(b, 0x7c), at(b, 0x3dc), at(b, 0x70)).await;
        let did = host.movement_step(object, record, out).await;
        result |= did;
        match host.read8(at(b, 0x3dc)) {
            1 => {
                if post::landing_test(host, object) {
                    host.airborne_move(object, record).await;
                } else if host.read16(at(b, 0x34c)) != 0xffff {
                    host.walk_move(object, record).await;
                } else if (host.read8(at(b, 0x348)) >> 1) & 1 != 0 {
                    state::fall_update(host, object).await;
                }
                result = true;
            }
            3 => {
                let did = host.state3_step(object).await;
                result |= did;
                let did = host.state3_move(object, record, out).await;
                result |= did;
            }
            _ => {}
        }
        state::animation_state(host, object).await;
    }

    look::look_update(host, object).await;
    if (host.read8(at(b, 0x10a)) >> 2) & 1 != 0 && host.read8(at(b, 0xc1)) & 1 != 0 {
        if host.post_state(object).await {
            host.wake_for_post(object).await;
            result = true;
        } else {
            let v = host.read8(at(b, 0x348)) & 0xfc;
            host.write8(at(b, 0x348), v);
        }
    } else {
        let now = host.read32(at(host.read32(points::GAME_TIME.base), 8));
        host.write32(at(b, 0xbc), now);
        host.wake_for_post(object).await;
        // The body again: the wake may move the array.
        let entity = host.read32(at(host.body(object), 0xd4));
        result = true;
        if entity != NONE {
            host.entity_event(entity, 4).await;
        }
    }

    let did = actions::actions_update(host, object).await;
    let animated = host.unit_animation(object, record).await;
    result | did | animated
}

#[cfg(test)]
mod tests {
    use super::super::fake::{Fake, block_on};
    use super::*;

    fn biped() -> Fake {
        let mut f = Fake { body: 0x1000, ..Default::default() };
        f.put(0x1000 + 0xb4, 5);
        f.put(0x1000 + 0x14, NONE);
        // The animation state's two names, which the block's name (zero)
        // does not match.
        f.put(state::STATE_NAME_A, 0x111);
        f.put(state::STATE_NAME_B, 0x222);
        f
    }

    #[test]
    fn a_biped_without_a_component_answers_false_and_calls_nothing() {
        let mut f = biped();
        f.put(0x1000 + 0xb4, NONE);
        assert!(!block_on(update(&mut f, 1)));
        assert!(f.log.is_empty());
        assert_eq!(f.frames, 0, "no frame is taken");
    }

    #[test]
    fn an_unparented_biped_runs_the_movement_steps_in_order_and_answers_true_when_woken() {
        let mut f = biped();
        assert!(block_on(update(&mut f, 1)));
        let calls: Vec<&str> = f.log.iter().map(|l| l.split('(').next().unwrap()).collect();
        assert_eq!(
            calls,
            [
                "normalize",
                "facing_update",
                "movement_input",
                "move_vectors",
                "movement_step",
                "wake_for_post",
                "entity_event",
                "unit_animation",
            ]
        );
        assert_eq!(f.read32(0x1000 + 0xbc), 0, "the tick is stored");
        assert_eq!(f.read16(0x7000_0000 + 0x6c), 0xffff, "the frame's two none words (S+7c)");
    }

    #[test]
    fn state_1_with_nothing_to_do_still_answers_true() {
        let mut f = biped();
        f.write8(0x1000 + 0x3dc, 1);
        f.write8(0x1000 + 0x348, 0);
        f.write16(0x1000 + 0x34c, 0xffff);
        assert!(block_on(update(&mut f, 1)));
        let calls: Vec<&str> = f.log.iter().map(|l| l.split('(').next().unwrap()).collect();
        assert!(!calls.contains(&"airborne_move") && !calls.contains(&"walk_move"));
    }
}
