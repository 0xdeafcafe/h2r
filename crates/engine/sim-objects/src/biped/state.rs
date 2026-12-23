//! The biped update's state systems (docs/engine/sim-world/sim-world-design.md, slice
//! K3), each over a biped's record: the timer update `e2d80`, the action
//! request `e68c0`, the fall update `e45e0` and the animation state update
//! `e4c50`; the timer's state-two block `1faf30` is [`timer_block`].

use super::{BipedHost, NONE, core, part, set_core, set_part};
use crate::anim_channels::{Channel, block};
use crate::kinds::biped::tail;
use crate::{BipedPart, ObjectCore};
use guest_layout::{Off, points};
use sim_tags::generated::layout::Bipd;

/// `.rdata` constants: f32 at `45dc68` (a time in seconds), `45dbc0`,
/// `45dc6c`, `44ac38`.
pub const K_45DC68: u32 = 0x0045_dc68;
pub const K_45DBC0: u32 = 0x0045_dbc0;
pub const K_45DC6C: u32 = 0x0045_dc6c;
pub const K_44AC38: u32 = 0x0044_ac38;
/// The `imm32`s of the four `push imm32` at `e2e02`..`e2e11` (string IDs),
/// in push order.
pub const TIMER_PUSHES: [u32; 4] = [0x000e_2e03, 0x000e_2e08, 0x000e_2e0d, 0x000e_2e12];
/// The `imm32`s of `cmp ecx, imm32` at `e4c98` and `e4ca0` (string IDs).
pub const STATE_NAME_A: u32 = 0x000e_4c9a;
pub const STATE_NAME_B: u32 = 0x000e_4ca2;
/// The `imm32` of `push imm32` at `e465d` (a float).
pub const FALL_PUSH: u32 = 0x000e_465e;

fn f(host: &impl BipedHost, addr: u32) -> f32 {
    f32::from_bits(host.read32(addr))
}

/// `host`'s game time record (`[GAME_TIME]`): `+4` the length of a tick in
/// seconds.
fn tick_seconds(host: &impl BipedHost) -> f32 {
    f32::from_bits(host.read32(host.read32(points::GAME_TIME.base).wrapping_add(4)))
}

/// `comiss a, b; jbe` is taken: `a` is below or equal to `b`, or either is
/// not a number.
fn below_or_equal(a: f32, b: f32) -> bool {
    !(a > b)
}

/// `e68c0 (action: ecx, object: stack 0)`; `ret 4`: an eight-word request,
/// its first word the action, handed to `e6900`. Answers `e6900`'s `al`, the
/// handler's answer: `e68c0` returns it (`call e6900; ret 4`), and callers
/// such as `14f820` branch on it.
pub async fn action<H: BipedHost>(host: &mut H, object: u32, action: u32) -> u8 {
    super::request::request(host, object, [action, 0, 0, 0, 0, 0, 0, 0]).await
}

/// The image's float `[43ff08]`: ticks to timer.
pub const TIMER_SCALE: u32 = 0x0043_ff08;
/// The pointer `[4687a4]` to the vector the timer block keeps.
pub const TIMER_VECTOR: u32 = 0x0046_87a4;

/// `1faf30 (block: eax)`: the four words it leaves at the block. The first
/// is the clock's tick rate (`ticks`, a signed word) as an `f32` times
/// `scale`, stored by `fistp` (round to nearest even; a NaN or a value out
/// of 32 bits is the indefinite `0x80000000`); the others are the three words
/// of the vector.
pub fn timer_block(ticks: i16, scale: f32, vector: [u32; 3]) -> [u32; 4] {
    let r = (f32::from(ticks) * scale).round_ties_even();
    let first = if r.is_nan() || r >= 2_147_483_648.0 || r < -2_147_483_648.0 { 0x8000_0000 } else { r as i32 as u32 };
    [first, vector[0], vector[1], vector[2]]
}

/// `e5980 (object: eax)`: the timer's mode. 3 when the damage flags' bit 2
/// is set, else 1, or 2 when the definition's `+264` bit 4 is set.
pub fn timer_mode(host: &impl BipedHost, object: u32) -> u32 {
    if (core(host, object, ObjectCore::DAMAGE_FLAGS) >> 2) & 1 != 0 {
        return 3;
    }
    let definition = super::object_definition::<Bipd>(host, object);
    1 + ((host.read32(definition.addr_of(Bipd::PHYSICS_FLAGS)) >> 4) & 1)
}

/// `e5930 (object: eax)`: the movement state machine `1e54d0` takes the
/// state the timer's mode names (`e5980`): 1 in mode 1; in mode 2 state 2,
/// then the landing's kind cleared to all ones and its phase and ticks to
/// 0 (`e5750`); in mode 3 state 3, then, when the landing test `e4050`
/// holds, the forced-crouch bytes `+3f8` and `+3f9` cleared (`e5790`).
pub async fn timer_begin<H: BipedHost>(host: &mut H, object: u32) {
    match timer_mode(host, object) {
        1 => host.enter_state(object, 1).await,
        2 => {
            host.enter_state(object, 2).await;
            set_part(host, object, BipedPart::LANDING_KIND, 0xffff);
            set_part(host, object, BipedPart::LANDING_PHASE, 0);
            set_part(host, object, BipedPart::LANDING_TICKS, 0);
        }
        _ => {
            host.enter_state(object, 3).await;
            if super::post::landing_test(host, object) {
                set_core(host, object, tail::NO_DEFAULT_REACH, 0);
                set_core(host, object, tail::CROUCH_FORCED, 0);
            }
        }
    }
}

/// `e2d80 (object: stack 0) -> al`; `ret 4`. With the counter `timer_counter`
/// exactly 1, state 3, definition `+1f0` bit 10 and the core's damage flags
/// bit 2 clear: `e5930`, then `10f430` (`eax` 2, the object and six words,
/// four of them string IDs read from the image, `notice::notice`); then, with a node word at
/// `+112`, `bfa40` when the body flags bit 29 is set and that bit cleared.
/// State 2 calls `1faf30` on body `+3ec`. Last, a non-zero counter is
/// decremented and the answer is true.
pub async fn timer_update<H: BipedHost>(host: &mut H, object: u32) -> bool {
    let counter = part(host, object, BipedPart::TIMER_COUNTER);
    let ready = counter != 0 && part(host, object, BipedPart::STATE) == 3 && {
        let definition = super::object_definition::<Bipd>(host, object);
        (host.read32(definition.addr_of(Bipd::BIPD_FLAGS)) >> 10) & 1 != 0
            && (core(host, object, ObjectCore::DAMAGE_FLAGS) >> 2) & 1 == 0
            && counter == 1
    };
    if ready {
        timer_begin(host, object).await;
        let names = TIMER_PUSHES.map(|a| host.read32(a));
        super::notice::notice(host, 2, object, [names[3], names[2], names[1], names[0], 0, 0]).await;
        if object != NONE {
            // The record again: the callees changed it, and the host has
            // read it back.
            if core(host, object, tail::NODE_WORD) != 0xffff {
                if (core(host, object, ObjectCore::BODY_FLAGS) >> 29) & 1 != 0 {
                    host.timer_unwake(object).await;
                }
                let v = core(host, object, ObjectCore::BODY_FLAGS) & 0xdfff_ffff;
                set_core(host, object, ObjectCore::BODY_FLAGS, v);
            }
        }
        if part(host, object, BipedPart::STATE) == 2 {
            // `1faf30` over the body's timer block (`+3ec`).
            let ticks = host.read16(host.read32(points::GAME_TIME.base).wrapping_add(2)) as i16;
            let scale = f32::from_bits(host.read32(TIMER_SCALE));
            let source = host.read32(TIMER_VECTOR);
            let vector = [0, 4, 8].map(|o| host.read32(source.wrapping_add(o)));
            let words = timer_block(ticks, scale, vector);
            for (i, word) in words.into_iter().enumerate() {
                set_core(host, object, Off::<u32>::new(tail::TIMER_BLOCK + 4 * i as u32), word);
            }
        }
    }
    let counter = part(host, object, BipedPart::TIMER_COUNTER);
    if counter != 0 {
        set_part(host, object, BipedPart::TIMER_COUNTER, counter.wrapping_sub(1));
        return true;
    }
    false
}

/// `e45e0 (object: esi)`; `ret`. When the counter `fall_ticks` times the
/// tick length exceeds `[45dc68]`: the root velocity (`ba1d0`) and, when its
/// squared length exceeds `[45dbc0]`, `e4d90` (kind 2, a float read from the
/// image).
pub async fn fall_update<H: BipedHost>(host: &mut H, object: u32) {
    let counter = f32::from(part(host, object, BipedPart::FALL_TICKS) as i8);
    if below_or_equal(counter * tick_seconds(host), f(host, K_45DC68)) {
        return;
    }
    let [x, y, z] = host.root_velocity(object).await.map(f32::from_bits);
    let length = (z * z + y * y) + x * x;
    if below_or_equal(length, f(host, K_45DBC0)) {
        return;
    }
    let weight = host.read32(FALL_PUSH);
    host.fall_impact(object, 2, weight).await;
}

/// The body offset of the animation block (the core's `animation_manager`,
/// signed). A negative offset is a body that has none: a named stop.
pub(super) fn animation_block(host: &impl BipedHost, object: u32) -> usize {
    usize::try_from(core(host, object, ObjectCore::ANIMATION_MANAGER))
        .unwrap_or_else(|_| panic!("biped animation state: the biped has no animation block"))
}

/// `e4c50 (object: edi)`; `ret`. By the animation kind `animation_kind`: 0
/// counts `animation_ticks` up while positive and, past `[45dc68]` seconds,
/// clears it and reports; 1 sets it to 1; any other clears it. Then, when
/// the animation block's name (block `+7c`) is one of two string IDs read
/// from the image and the block is unset or its scaled `+1c` is zero (a
/// report skips both tests), the weight `[45dbc0]` (or, when reporting,
/// `impact_weight` scaled by `[44ac38]` and clamped to 0..1) goes to
/// `e4d90` (kind 3) and `impact_weight` is cleared.
pub async fn animation_state<H: BipedHost>(host: &mut H, object: u32) {
    let mut report = false;
    let kind = part(host, object, BipedPart::ANIMATION_KIND) as i8;
    match kind {
        0 => {
            let n = part(host, object, BipedPart::ANIMATION_TICKS);
            if (n as i8) > 0 {
                let n = n.wrapping_add(1);
                set_part(host, object, BipedPart::ANIMATION_TICKS, n);
                if !below_or_equal(f32::from(n as i8) * tick_seconds(host), f(host, K_45DC68)) {
                    set_part(host, object, BipedPart::ANIMATION_TICKS, 0);
                    report = true;
                }
            }
        }
        1 => set_part(host, object, BipedPart::ANIMATION_TICKS, 1),
        _ => set_part(host, object, BipedPart::ANIMATION_TICKS, 0),
    }
    // A report jumps from `e4d56` straight to `e4cd2`, past the name and
    // block tests.
    if !report {
        let at = animation_block(host, object);
        let r = host.rec(object);
        let name = r.body_u32(at + block::NAME_B);
        if name != host.read32(STATE_NAME_A) && name != host.read32(STATE_NAME_B) {
            return;
        }
        let proceed = !Channel(at + block::CHANNELS[0]).named(r)
            // `ucomiss` of the scaled `+1c` with zero: only an exact zero.
            || f32::from_bits(r.body_u32(at + 0x1c)) * f(host, K_45DC6C) == 0.0;
        if !proceed {
            return;
        }
    }
    let one = host.read32(K_45DBC0);
    let weight = if report {
        let x = f32::from(part(host, object, BipedPart::IMPACT_WEIGHT) as i8) * f(host, K_44AC38);
        if below_or_equal(0.0, x) {
            // Not below zero (or not a number): above one clamps to one.
            if below_or_equal(x, f32::from_bits(one)) { x.to_bits() } else { one }
        } else {
            0.0f32.to_bits()
        }
    } else {
        one
    };
    host.fall_impact(object, 3, weight).await;
    set_part(host, object, BipedPart::IMPACT_WEIGHT, 0);
}

#[cfg(test)]
mod tests {
    use super::super::fake::{Fake, block_on};
    use super::*;

    /// A biped in state 3 with its timer at 1 and the definition's bit 10:
    /// the tag data at `0x6000`.
    fn timer_biped() -> (Fake, u32) {
        let mut f = Fake::default();
        let o = f.biped();
        set_part(&mut f, o, BipedPart::STATE, 3);
        set_part(&mut f, o, BipedPart::TIMER_COUNTER, 1);
        set_core(&mut f, o, ObjectCore::DEFINITION, guest_layout::Datum(0));
        f.put(points::TAG_ENTRIES.base, 0x6000);
        f.put(0x6000 + 8, 0x7000);
        f.put(0x7000 + 0x1f0, 1 << 10);
        for (i, a) in TIMER_PUSHES.into_iter().enumerate() {
            f.put(a, 0x10 + i as u32);
        }
        (f, o)
    }

    #[test]
    fn the_timer_runs_its_callouts_once_and_counts_down() {
        let (mut f, o) = timer_biped();
        set_core(&mut f, o, tail::NODE_WORD, 5);
        set_core(&mut f, o, ObjectCore::BODY_FLAGS, 0xffff_ffff);
        assert!(block_on(timer_update(&mut f, o)));
        let calls: Vec<&str> = f.log.iter().map(|l| l.split('(').next().unwrap()).collect();
        assert_eq!(
            calls,
            ["enter_state", "animation_start", "channels_reset", "block_busy", "channels_update", "timer_unwake"]
        );
        assert_eq!(core(&f, o, ObjectCore::BODY_FLAGS), 0xdfff_ffff, "bit 29 cleared");
        assert_eq!(part(&f, o, BipedPart::TIMER_COUNTER), 0);
        // The counter is 0 now: no callout, no answer.
        f.log.clear();
        assert!(!block_on(timer_update(&mut f, o)));
        assert!(f.log.is_empty());
    }

    #[test]
    fn the_timer_mode_follows_the_damage_flags_and_the_definition() {
        let (mut f, o) = timer_biped();
        assert_eq!(timer_mode(&f, o), 1);
        f.put(0x7000 + 0x264, 1 << 4);
        assert_eq!(timer_mode(&f, o), 2);
        set_core(&mut f, o, ObjectCore::DAMAGE_FLAGS, 4);
        assert_eq!(timer_mode(&f, o), 3);
    }

    #[test]
    fn mode_two_resets_the_landing_after_its_state_change() {
        let (mut f, o) = timer_biped();
        f.put(0x7000 + 0x264, 1 << 4);
        set_part(&mut f, o, BipedPart::LANDING_KIND, 3);
        set_part(&mut f, o, BipedPart::LANDING_PHASE, 4);
        set_part(&mut f, o, BipedPart::LANDING_TICKS, 5);
        block_on(timer_begin(&mut f, o));
        assert_eq!(f.log, [format!("enter_state({o:#x}, 2)")]);
        assert_eq!(part(&f, o, BipedPart::LANDING_KIND), 0xffff);
        assert_eq!(part(&f, o, BipedPart::LANDING_PHASE), 0);
        assert_eq!(part(&f, o, BipedPart::LANDING_TICKS), 0);
    }

    #[test]
    fn a_timer_outside_state_3_only_counts_down_and_no_node_word_skips_the_wake() {
        let (mut f, o) = timer_biped();
        set_core(&mut f, o, tail::NODE_WORD, 0xffff);
        assert!(block_on(timer_update(&mut f, o)));
        assert!(!f.log.iter().any(|l| l.starts_with("timer_unwake")), "no node word, no wake");
        // The timer-block call sits inside the ready test, which needs state
        // 3: state 2 only counts down.
        let mut f = Fake::default();
        let o = f.biped();
        set_part(&mut f, o, BipedPart::STATE, 2);
        set_part(&mut f, o, BipedPart::TIMER_COUNTER, 3);
        assert!(block_on(timer_update(&mut f, o)));
        assert!(f.log.is_empty());
        assert_eq!(part(&f, o, BipedPart::TIMER_COUNTER), 2);
    }

    #[test]
    fn the_fall_update_needs_a_counter_and_speed() {
        let mut f = Fake::default();
        let o = f.biped();
        f.put(points::GAME_TIME.base, 0x8000);
        f.put(0x8004, 1.0f32.to_bits());
        f.put(K_45DC68, 2.0f32.to_bits());
        f.put(K_45DBC0, 1.0f32.to_bits());
        f.put(FALL_PUSH, 0x3f00_0000);
        f.velocity = [3.0f32.to_bits(), 0, 0];
        set_part(&mut f, o, BipedPart::FALL_TICKS, 2);
        block_on(fall_update(&mut f, o));
        assert!(f.log.is_empty(), "two ticks of one second is not past two");
        set_part(&mut f, o, BipedPart::FALL_TICKS, 3);
        block_on(fall_update(&mut f, o));
        assert!(f.log.iter().any(|l| l.starts_with("fall_impact") && l.contains(", 2, 0x3f000000")));
    }

    #[test]
    fn the_animation_kinds_set_their_counter() {
        let mut f = Fake::default();
        let o = f.biped();
        f.put(points::GAME_TIME.base, 0x8000);
        f.put(0x8004, 1.0f32.to_bits());
        f.put(K_45DC68, 2.0f32.to_bits());
        f.put(STATE_NAME_A, 0x111);
        f.put(STATE_NAME_B, 0x222);
        core_block(&mut f, o);
        set_part(&mut f, o, BipedPart::ANIMATION_KIND, 1);
        block_on(animation_state(&mut f, o));
        assert_eq!(part(&f, o, BipedPart::ANIMATION_TICKS), 1);
        set_part(&mut f, o, BipedPart::ANIMATION_KIND, 2);
        block_on(animation_state(&mut f, o));
        assert_eq!(part(&f, o, BipedPart::ANIMATION_TICKS), 0);
        assert!(f.log.is_empty(), "the block's name matches neither");
        // Kind 0 counting past two seconds reports, whatever the block says.
        set_part(&mut f, o, BipedPart::ANIMATION_KIND, 0);
        set_part(&mut f, o, BipedPart::ANIMATION_TICKS, 2);
        set_part(&mut f, o, BipedPart::IMPACT_WEIGHT, 4);
        f.put(K_44AC38, 0.125f32.to_bits());
        f.put(K_45DBC0, 1.0f32.to_bits());
        block_on(animation_state(&mut f, o));
        assert_eq!(part(&f, o, BipedPart::ANIMATION_TICKS), 0);
        assert!(f.log.iter().any(|l| l.starts_with("fall_impact") && l.contains(", 3, 0x3f000000")), "{:?}", f.log);
        assert_eq!(part(&f, o, BipedPart::IMPACT_WEIGHT), 0);
    }

    /// The animation block at body `+300`, its name zero.
    fn core_block(f: &mut Fake, o: u32) {
        set_core(f, o, ObjectCore::ANIMATION_MANAGER, 0x300);
    }
}
