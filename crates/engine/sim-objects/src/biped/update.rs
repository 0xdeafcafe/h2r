//! The biped update `dd360` (docs/engine/sim-world/sim-world-design.md, slice K3; the
//! `bipd` descriptor's slot `+40`), over the typed systems of [`super`]: the
//! carrier, the timer update, the action request, the animation kind, the
//! landing test, the fall update, the animation state update, the look
//! update and the action callbacks. What is not typed stays a [`BipedHost`]
//! callout: the seat updates, the movement and animation steps, the post
//! state, the entity event and the unit animation state.
//!
//! In order: the carrier (the first ancestor of the parent whose body flags
//! (`+4`) bit 26 is clear); a biped without a physics component (the core's
//! `physics`, body `+b4`, none) answers false at once. The timer update
//! starts the answer. Under a vehicle: the seat update, the seat exit
//! outside network mode 4 (the game globals `+c`) and, outside it, with the
//! vehicle's body `+34b` non-zero, the seat's time (definition `+1cc`,
//! stride `b0`, `+20`; else `[45dd24]` seconds) in ticks against `+34b`,
//! which may ask for action `1e`; the answer is true. Under a biped the
//! record's second word is picked by the parent's damage flags bit 2, and
//! the answer is true. Under anything else nothing more runs but the look.
//! Unparented: the unit's `desired_facing` `z` zeroed and the vector
//! normalised (`30bf0`), reset from `[4687a8]` when its length is
//! `[45dbd8]`, unless the damage flags' bit 2 is clear, the state is not 2
//! and definition `+264` bit 3 is set; the animation kind; the throttle
//! (`+1b0`) reset from `[4687a4]` when its squared length is below
//! `[45e02c]`; the two counters `airborne_ticks`, `fall_ticks` (up to `7f`
//! while the flags' bit 0 or 1 is set, else cleared, which makes the answer
//! true); the facing update, the movement input, the movement vectors and
//! the movement step; by the state 3 the two state 3 calls, state 1 the
//! landing test then the airborne move, or the walking move with a landing
//! kind, or the fall update (flags bit 1); then the animation state update.
//! Then for every biped the look update; with the damage flags' bit 2 and
//! `+c1` bit 0, the post state (which clears the flags' bits 0 and 1 when
//! false, else wakes for post and answers true); otherwise the game tick
//! into body `+bc`, the wake for post and the entity event of the core's
//! `entity` (flags 4). Last the action callbacks and the unit animation
//! state; the answer is the OR of every answer.
//!
//! The record (three words: two read from the instructions at `dd3df` and
//! `dd3e7`, the second replaced under a biped parent, and zero), the
//! movement output block and two words set to none before the facing update
//! are guest frames ([`BipedHost::frame`]) at retail's offsets from the
//! frame's base, because the callees are handed their addresses.

use super::{BipedHost, NONE, actions, core, look, part, post, set_core, set_part, set_unit, state, unit};
use crate::anim_channels::block;
use crate::biped_leaves::{self, KIND_ADDRESSES, KindIds};
use crate::kinds::biped::{LATCH, tail};
use crate::{BipedPart, ObjectCore, UnitPart, unit_part};
use crate::movement::{Claim, Data, Kind, MovementModel, Route, route};
use guest_layout::points;
use sim_tags::generated::layout::{Bipd, Vehi, VehiSeats};

/// `dd360`'s locals.
const FRAME: u32 = 0x16c;
/// The locals' first byte from the `esp` retail's offsets are from (`S`).
const LOCALS: u32 = 0x10;
/// `.rdata` constants: f32 at `45dd24` (seconds), `45dbd8` and `45e02c`.
const K_45DD24: u32 = 0x0045_dd24;
const K_45DBD8: u32 = 0x0045_dbd8;
const K_45E02C: u32 = 0x0045_e02c;
/// Hold pointers to the default vectors copied into the desired facing and
/// the throttle.
const VECTOR_A8: u32 = 0x0046_87a8;
const VECTOR_A4: u32 = 0x0046_87a4;
guest_layout::layout! {
    /// The frame's locals, by their offsets from `S`.
    pub struct Frame: 0x80 {
        /// The record: the two instruction words and zero.
        RECORD record @ 0x18: [u32; 3],
        /// The movement output block.
        OUT out @ 0x2c: u32,
        /// The first of two words set to none before the facing update.
        NONE_A none_a @ 0x7c: u16,
        /// The second.
        NONE_B none_b @ 0x7e: u16,
    }
}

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

/// The gap a registered step's limp biped is: Halo 2's update runs it, so
/// its state 3 step can hand the body to the ragdoll.
const LIMP_BODY: &str = "a biped in the limp movement state (dying or dead) runs Halo 2's update: its state 3 step builds the ragdoll from the physics model (docs/games/h3/bipeds.md, \"The engine host\")";

/// A counter of the part: up by one unless it is `7f` (the signed byte's
/// compare).
fn count_up(n: u8) -> u8 {
    if (n as i8) < 0x7f { n.wrapping_add(1) } else { n }
}

/// Three words read from guest memory at `from`.
fn words(host: &impl BipedHost, from: u32) -> [u32; 3] {
    [0, 1, 2].map(|i| host.read32(at(from, 4 * i)))
}

/// `dd360 (object: stack 0) -> al`; `ret 4`.
pub async fn update<H: BipedHost>(host: &mut H, object: u32) -> bool {
    let definition = super::object_definition::<Bipd>(host, object);
    // One dispatch by the match's physics and the data the
    // definition carries (docs/games/h1/physics.md, "Which objects").
    let datum = core(host, object, ObjectCore::DEFINITION).raw();
    let model = host.movement_model();
    let steps = host.movement_steps();
    let format = host.format_of(datum);
    let claim = steps.claim(model, Kind::Biped, format);
    // "The object's numbers, else the match's": a biped lacking the model's
    // data takes the movement table the match's globals carry for it.
    let table = match (claim, steps.for_model(model)) {
        (Claim::Lacks, Some(step)) if model != MovementModel::Halo2 => host.step_match_movement(&|f| step.claims(f)),
        _ => None,
    };
    let player = !unit(host, object, UnitPart::PLAYER).is_none();
    let records = steps.for_model(model).is_some_and(|step| step.requires_records());
    let required = player && records;
    let mut record = false;
    if records && claim == Claim::Lacks && let Some(step) = steps.for_model(model) {
        host.step_tags(&mut |tags| record = step.biped_record(tags, datum));
    }
    let data = Data { claim, globals: table.is_some() || record, native: false };
    // A registered step replaces the movement step and mode moves. The
    // input and vectors also drive the animation request, so both paths
    // need them (docs/games/h1/physics.md, "Biped step").
    let registered = match route(model, Kind::Biped, data) {
        Route::Registered(model) => Some(model),
        Route::Halo2 | Route::Native(_) => None,
        Route::Gap(model) => {
            crate::movement::note_gap(model, Kind::Biped, datum);
            None
        }
    };
    let parent = core(host, object, ObjectCore::PARENT).raw();
    let carrier = {
        let h = &*host;
        biped_leaves::carrier(parent, |o| (core(h, o, ObjectCore::BODY_FLAGS), core(h, o, ObjectCore::PARENT).raw()))
    };
    if core(host, object, ObjectCore::PHYSICS) == NONE {
        return false;
    }
    let animation = usize::try_from(core(host, object, ObjectCore::ANIMATION_MANAGER))
        .unwrap_or_else(|_| panic!("biped update: the biped has no animation block"));

    // Retail's locals, by their offsets from `S`.
    let base = host.frame(FRAME);
    let local = |k: u32| at(base, k - LOCALS);
    let (record, out) = (local(Frame::RECORD.offset), local(Frame::OUT.offset));
    let word = host.read32(RECORD_A);
    host.write32(record, word);
    let word = host.read32(RECORD_B);
    host.write32(at(record, 4), word);
    host.write32(at(record, 8), 0);

    let mut result = state::timer_update(host, object).await;
    let mut unparented = false;
    if carrier != NONE || part(host, object, BipedPart::STATE) == 3 {
        if let Some(step) = steps.for_model(model) { step.suspend_biped(object); }
    }
    if carrier == NONE {
        unparented = true;
    } else {
        // The carrier's header kind: 1 a vehicle, 0 a biped.
        let kind = host.rec(carrier).kind;
        if kind == 1 {
            host.seat_update(object).await;
            if !network_mode_4(host) {
                host.seat_exit(object).await;
            }
            if !network_mode_4(host) && core(host, carrier, tail::VEHICLE_SEAT_TIMER) != 0 {
                let rate = host.read16(at(host.read32(points::GAME_TIME.base), 2)) as i16;
                let mut ticks = biped_leaves::seconds_to_ticks(rate, f(host, K_45DD24));
                let seat = unit(host, object, UnitPart::SEAT);
                if seat != -1 {
                    let vehicle = super::object_definition::<Vehi>(host, parent);
                    let seats = host.read32(vehicle.addr_of(Vehi::SEATS));
                    let entry = VehiSeats::at(at(seats, (i32::from(seat) as u32).wrapping_mul(VehiSeats::SIZE)));
                    let seconds = f(host, entry.addr_of(VehiSeats::TURNOVER_TIME));
                    if !below_or_equal(seconds, f(host, K_45DBD8)) {
                        ticks = biped_leaves::seconds_to_ticks(rate, seconds);
                    }
                }
                if i32::from(core(host, carrier, tail::VEHICLE_SEAT_TIMER)) > ticks {
                    let _ = state::action(host, object, SEAT_ACTION).await;
                }
            }
            result = true;
        } else if kind == 0 {
            let bit = (core(host, carrier, ObjectCore::DAMAGE_FLAGS) >> 2) & 1 != 0;
            let mask = if bit { u32::MAX } else { 0 };
            let word = (mask & host.read32(PARENT_AND)).wrapping_add(host.read32(PARENT_ADD));
            host.write32(at(record, 4), word);
            result = true;
        }
    }

    if unparented {
        let flag = (core(host, object, ObjectCore::DAMAGE_FLAGS) >> 2) & 1 != 0;
        let keep = !flag
            && (part(host, object, BipedPart::STATE) == 2 || (host.read32(definition.addr_of(Bipd::PHYSICS_FLAGS)) >> 3) & 1 != 0);
        if !required && !keep {
            let mut facing = unit(host, object, UnitPart::DESIRED_FACING);
            facing[2] = 0.0;
            set_unit(host, object, UnitPart::DESIRED_FACING, facing);
            let vector = at(host.body_addr(object), unit_part::BODY_OFFSET as u32 + UnitPart::DESIRED_FACING.offset);
            let length = f32::from_bits(host.normalize(vector).await);
            if length == f(host, K_45DBD8) {
                let default = words(host, host.read32(VECTOR_A8));
                set_unit(host, object, UnitPart::DESIRED_FACING, default.map(f32::from_bits));
            }
        }
        let name = host.rec(object).body_u32(animation + block::NAME_B) as i32;
        let ids = kind_ids(host);
        set_part(host, object, BipedPart::ANIMATION_KIND, biped_leaves::animation_kind(name, &ids));

        let [x, y, z] = unit(host, object, UnitPart::THROTTLE);
        if !required && !below_or_equal(f(host, K_45E02C), (x * x + y * y) + z * z) {
            let default = words(host, host.read32(VECTOR_A4));
            set_unit(host, object, UnitPart::THROTTLE, default.map(f32::from_bits));
        }
        if part(host, object, BipedPart::FLAGS) & 1 != 0 {
            let n = part(host, object, BipedPart::AIRBORNE_TICKS) as u8;
            set_part(host, object, BipedPart::AIRBORNE_TICKS, count_up(n) as i8);
            result = true;
        } else {
            set_part(host, object, BipedPart::AIRBORNE_TICKS, 0);
        }
        if (part(host, object, BipedPart::FLAGS) >> 1) & 1 != 0 {
            let n = part(host, object, BipedPart::FALL_TICKS);
            set_part(host, object, BipedPart::FALL_TICKS, count_up(n));
            result = true;
        } else {
            set_part(host, object, BipedPart::FALL_TICKS, 0);
        }

        host.write16(local(Frame::NONE_A.offset), 0xffff);
        host.write16(local(Frame::NONE_B.offset), 0xffff);
        // A step that turns the biped itself (Halo 1's orientation and
        // facing) takes the place of Halo 2's facing update too.
        let owns_facing = registered.is_some_and(|m| steps.for_model(m).is_some_and(|s| s.owns_facing(Kind::Biped)));
        if !owns_facing {
            let did = host.facing_update(object, record).await;
            result |= did;
        }
        let stepped = match registered {
            // A biped in Halo 2's state 3 (limp: dying or dead) is Halo 2's:
            // its state 3 step `e0ef0` is what puts the body set on the
            // physics model's ragdoll, and the mode moves below call it.
            // The registered step would move the corpse as a living biped
            // and skip both (the body hung in the air, frozen). A named
            // gap, listed once.
            Some(model) if part(host, object, BipedPart::STATE) == 3 => {
                logging::info_once!(target: "sim", key: "biped: limp body to halo 2", "{model} biped (definition {datum:#010x}): {LIMP_BODY}");
                super::step_host::mark_stepped(object, None);
                false
            }
            Some(model) => super::step_host::run(host, &steps, model, object, datum, table).await,
            None => false,
        };
        // Never another game's step under this physics: a player is an
        // error, an actor stands until its level is built with its record.
        let held = records && !stepped && part(host, object, BipedPart::STATE) != 3;
        if held && player {
            panic!("{model} cannot move player {datum:#010x}. Rebuild the level with its movement records");
        }
        if !stepped && owns_facing {
            // The step did not run (a named gap): Halo 2's update turns
            // the biped as it moves it.
            let did = host.facing_update(object, record).await;
            result |= did;
        }
        host.movement_input(object, out).await;
        let body = host.body_addr(object);
        host.move_vectors(
            out,
            at(body, ObjectCore::UP.offset),
            at(body, ObjectCore::SIZE as u32 + BipedPart::STATE.offset),
            at(body, ObjectCore::FORWARD.offset),
        )
        .await;
        let moved = stepped || held;
        if moved {
            // A registered step still needs the clip request (e2e90) for
            // the next tick's root motion. Only the full e24f0 moves the
            // body, and the step has already done that.
            result = true;
            host.animation_request(object, record, out).await;
        } else {
            let did = host.movement_step(object, record, out, &ids).await;
            result |= did;
        }
        // Who moved it this tick (`physics.moved_by`); one held was not moved.
        if !held && let Some(tick) = host.step_tick() {
            let mover = registered.filter(|_| stepped).unwrap_or(MovementModel::Halo2);
            crate::movers::note(object, tick, mover);
        }
        // A biped the step moved, or holds, takes none of Halo 2's mode moves.
        match if moved { 0 } else { part(host, object, BipedPart::STATE) } {
            1 => {
                if post::landing_test(host, object) {
                    super::airborne::airborne_move(host, object, record).await;
                } else if part(host, object, BipedPart::LANDING_KIND) != 0xffff {
                    super::walk::walk_move(host, object, record).await;
                } else if (part(host, object, BipedPart::FLAGS) >> 1) & 1 != 0 {
                    state::fall_update(host, object).await;
                }
                result = true;
            }
            3 => {
                let did = host.state3_step(object).await;
                result |= did;
                let did = super::state3::state3_move(host, object, record, out).await;
                result |= did;
            }
            _ => {}
        }
        state::animation_state(host, object).await;
    }

    look::look_update(host, object).await;
    if (core(host, object, ObjectCore::DAMAGE_FLAGS) >> 2) & 1 != 0 && core(host, object, LATCH) & 1 != 0 {
        if host.post_state(object).await {
            host.wake_for_post(object).await;
            result = true;
        } else {
            let v = part(host, object, BipedPart::FLAGS) & 0xfc;
            set_part(host, object, BipedPart::FLAGS, v);
        }
    } else {
        let now = host.read32(at(host.read32(points::GAME_TIME.base), 8));
        set_core(host, object, tail::TICK_STAMP, now);
        host.wake_for_post(object).await;
        // The record again: the wake may have changed it, and the host has
        // read it back.
        let entity = core(host, object, ObjectCore::ENTITY);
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
    use crate::movement::MovementModel;
    use sim_tags::formats::TagFormat;

    fn biped() -> (Fake, u32) {
        let mut f = Fake::default();
        let o = f.biped();
        set_core(&mut f, o, ObjectCore::PHYSICS, 5);
        // The animation state's two names, which the block's name (zero)
        // does not match.
        f.put(state::STATE_NAME_A, 0x111);
        f.put(state::STATE_NAME_B, 0x222);
        (f, o)
    }

    #[test]
    fn a_biped_without_a_component_answers_false_and_calls_nothing() {
        let (mut f, o) = biped();
        set_core(&mut f, o, ObjectCore::PHYSICS, NONE);
        assert!(!block_on(update(&mut f, o)));
        assert!(f.log.is_empty());
        assert_eq!(f.frames, 0, "no frame is taken");
    }

    #[test]
    fn an_unparented_biped_runs_the_movement_steps_in_order_and_answers_true_when_woken() {
        let (mut f, o) = biped();
        assert!(block_on(update(&mut f, o)));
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
        assert_eq!(core(&f, o, tail::TICK_STAMP), 0, "the tick is stored");
        assert_eq!(f.read16(0x7000_0000 + 0x6c), 0xffff, "the frame's two none words (S+7c)");
    }

    /// The calls and the memory of one update of a Halo 2 biped.
    fn run_unmarked(model: MovementModel, format: TagFormat) -> (Vec<String>, Vec<(u32, u8)>) {
        let (mut f, o) = biped();
        f.model = model;
        f.format = format;
        assert!(block_on(update(&mut f, o)));
        let mut mem: Vec<(u32, u8)> = f.mem.iter().map(|(a, b)| (*a, *b)).collect();
        mem.sort_unstable();
        (f.log, mem)
    }

    #[test]
    fn an_unmarked_biped_is_byte_equal_under_every_model() {
        let base = run_unmarked(MovementModel::Halo2, TagFormat::Halo2);
        for model in [MovementModel::Halo1, MovementModel::Halo3] {
            assert_eq!(run_unmarked(model, TagFormat::Halo2), base, "{model}");
        }
    }

    #[test]
    fn a_halo_3_biped_runs_the_halo_3_step_only_under_halo_3() {
        let (mut f, o) = biped();
        f.model = MovementModel::Halo3;
        f.format = TagFormat::Halo3;
        f.registered = Some(crate::steps::Step::Ran);
        assert!(block_on(update(&mut f, o)));
        assert_eq!(*f.step_log.lock().unwrap(), [format!("step({o:#x})")]);
        let calls: Vec<&str> = f.log.iter().map(|l| l.split('(').next().unwrap()).collect();
        assert!(calls.contains(&"facing_update"), "Halo 2's facing still runs");
        assert!(calls.contains(&"unit_animation"), "and its animation");
        assert!(!calls.contains(&"movement_step"), "Halo 2's movement step does not run for a biped the step moves");
        // Its animation request does: the input, the vectors and the
        // request half of the step, before the unit animation reads it.
        let at = |name: &str| calls.iter().position(|c| *c == name).unwrap_or_else(|| panic!("{name} runs: {calls:?}"));
        assert!(at("movement_input") < at("move_vectors"));
        assert!(at("move_vectors") < at("animation_request"));
        assert!(at("animation_request") < at("unit_animation"));
        for model in [MovementModel::Halo1, MovementModel::Halo2] {
            let (mut f, o) = biped();
            f.model = model;
            f.format = TagFormat::Halo3;
            f.registered = Some(crate::steps::Step::Ran);
            assert!(block_on(update(&mut f, o)));
            assert!(f.step_log.lock().unwrap().is_empty(), "{model}");
        }
    }

    #[test]
    fn the_engine_that_moved_the_biped_is_noted_with_the_tick() {
        for (model, answer, mover) in [
            (MovementModel::Halo3, crate::steps::Step::Ran, MovementModel::Halo3),
            (MovementModel::Halo2, crate::steps::Step::Ran, MovementModel::Halo2),
        ] {
            let (mut f, o) = biped();
            f.model = model;
            f.format = TagFormat::Halo3;
            f.registered = Some(answer);
            f.tick = Some(7001);
            assert!(block_on(update(&mut f, o)));
            assert_eq!(crate::movers::mover(o), Some((7001, mover)), "{model}");
        }
    }

    #[test]
    fn a_step_that_owns_facing_still_requests_the_next_move_clip() {
        let (mut f, o) = biped();
        f.model = MovementModel::Halo1;
        f.format = TagFormat::Halo1;
        f.turns = Some((f.model, f.format));
        f.registered = Some(crate::steps::Step::Ran);
        set_unit(&mut f, o, UnitPart::THROTTLE, [1.0, 0.0, 0.0]);
        assert!(block_on(update(&mut f, o)));
        assert_eq!(*f.step_log.lock().unwrap(), [format!("step({o:#x})")]);
        let calls: Vec<_> = f.log.iter().filter_map(|l| l.split_once('(').map(|(name, _)| name))
            .filter(|name| matches!(*name, "facing_update" | "movement_input" | "move_vectors"
                | "animation_request" | "movement_step" | "unit_animation"))
            .collect();
        assert_eq!(calls, ["movement_input", "move_vectors", "animation_request", "unit_animation"]);
    }

    #[test]
    fn a_limp_biped_runs_halo_2s_update_so_its_state_3_step_reaches_the_ragdoll() {
        let (mut f, o) = biped();
        f.model = MovementModel::Halo3;
        f.format = TagFormat::Halo3;
        f.registered = Some(crate::steps::Step::Ran);
        set_part(&mut f, o, BipedPart::STATE, 3);
        assert!(block_on(update(&mut f, o)));
        assert!(f.step_log.lock().unwrap().is_empty(), "the registered step does not move a limp biped");
        let calls: Vec<&str> = f.log.iter().map(|l| l.split('(').next().unwrap()).collect();
        for halo2 in ["movement_input", "movement_step", "state3_step"] {
            assert!(calls.contains(&halo2), "Halo 2's {halo2} runs: {calls:?}");
        }
        assert_eq!(super::super::step_host::take_stepped(o), None, "no velocity is kept from the step");
        // A living biped (state 2, ground) is still moved by the step.
        let (mut f, o) = biped();
        f.model = MovementModel::Halo3;
        f.format = TagFormat::Halo3;
        f.registered = Some(crate::steps::Step::Ran);
        set_part(&mut f, o, BipedPart::STATE, 2);
        assert!(block_on(update(&mut f, o)));
        assert_eq!(*f.step_log.lock().unwrap(), [format!("step({o:#x})")]);
    }

    #[test]
    fn an_actor_never_takes_its_own_games_step_under_the_matchs_physics() {
        use crate::steps::{MovementTable, Step};
        use guest_layout::Datum;

        let run = |model, format, actor, player, table, second: bool| {
            let (mut f, o) = biped();
            f.model = model;
            f.format = format;
            f.registered = Some(Step::Ran);
            // The default registered step leaves facing to the host.
            // The second step owns facing, so the call log distinguishes them.
            f.other_step = second.then_some((MovementModel::Halo1, TagFormat::Halo1));
            f.match_table = table;
            set_unit(&mut f, o, UnitPart::ACTOR, actor);
            set_unit(&mut f, o, UnitPart::PLAYER, player);
            assert!(block_on(update(&mut f, o)));
            let ran = !f.step_log.lock().unwrap().is_empty();
            let turned = f.log.iter().any(|s| s.starts_with("facing_update("));
            (ran, turned)
        };
        let actor = Datum(0xe3610000);
        let player = Datum(0xe4230000);
        let none = Datum::NONE;
        let (one, three) = (MovementModel::Halo1, MovementModel::Halo3);
        let (first, third) = (TagFormat::Halo1, TagFormat::Halo3);
        // The actor's own game has a step too: it is never asked.
        assert_eq!(run(one, third, actor, none, None, true), (false, true));
        assert_eq!(run(three, first, actor, none, None, true), (false, true));
        let table = Some(MovementTable::default());
        assert_eq!(run(three, first, actor, none, table, true), (true, true), "match table wins");
        assert_eq!(run(one, first, actor, none, None, true), (true, false), "matching definition");
        for (owner, control) in [(none, player), (actor, player), (none, none)] {
            assert_eq!(run(one, third, owner, control, None, true), (false, true));
        }
        assert_eq!(run(one, third, actor, none, None, false), (false, true), "no match step");
        assert_eq!(run(three, first, actor, none, None, false), (false, true), "no definition step");
        assert_eq!(run(MovementModel::Halo2, third, actor, none, None, true), (false, true));
    }

    #[test]
    fn a_biped_lacking_the_models_data_takes_the_matchs_table_when_the_globals_carry_it() {
        use crate::steps::MovementTable;
        // A Halo 2 definition under the Halo 3 model, the globals carrying the table: the step runs.
        let (mut f, o) = biped();
        f.model = MovementModel::Halo3;
        f.format = TagFormat::Halo2;
        f.registered = Some(crate::steps::Step::Ran);
        f.match_table = Some(MovementTable::default());
        assert!(block_on(update(&mut f, o)));
        assert_eq!(*f.step_log.lock().unwrap(), [format!("step({o:#x})")]);
        let calls: Vec<&str> = f.log.iter().map(|l| l.split('(').next().unwrap()).collect();
        assert!(!calls.contains(&"movement_step"), "Halo 2's movement step does not run");
        // Under Halo 2's model, or with no table in the globals, it does not.
        for (model, table) in [(MovementModel::Halo2, Some(MovementTable::default())), (MovementModel::Halo3, None)] {
            let (mut f, o) = biped();
            f.model = model;
            f.format = TagFormat::Halo2;
            f.registered = Some(crate::steps::Step::Ran);
            f.match_table = table;
            assert!(block_on(update(&mut f, o)));
            assert!(f.step_log.lock().unwrap().is_empty(), "{model} {table:?}");
        }
    }

    #[test]
    fn a_biped_lacking_the_models_data_is_a_gap_listed_once_and_runs_halo_2s_update() {
        let base = run_unmarked(MovementModel::Halo2, TagFormat::Halo2);
        let mut datum = 0;
        for _ in 0..2 {
            let (mut f, o) = biped();
            f.model = MovementModel::Halo3;
            assert!(block_on(update(&mut f, o)));
            assert_eq!(f.log, base.0, "Halo 2's update ran");
            datum = core(&f, o, ObjectCore::DEFINITION).raw();
        }
        let listed = crate::movement::gaps()
            .into_iter()
            .filter(|g| g.definition == datum && g.model == MovementModel::Halo3 && g.kind == Kind::Biped)
            .count();
        assert_eq!(listed, 1, "once per definition");
    }

    #[test]
    fn state_1_with_nothing_to_do_still_answers_true() {
        let (mut f, o) = biped();
        set_part(&mut f, o, BipedPart::STATE, 1);
        set_part(&mut f, o, BipedPart::FLAGS, 0);
        set_part(&mut f, o, BipedPart::LANDING_KIND, 0xffff);
        assert!(block_on(update(&mut f, o)));
        let calls: Vec<&str> = f.log.iter().map(|l| l.split('(').next().unwrap()).collect();
        assert!(!calls.contains(&"airborne_move") && !calls.contains(&"fall_impact"));
    }

    #[test]
    fn the_counters_count_up_while_their_flag_is_set_and_clear_otherwise() {
        let (mut f, o) = biped();
        set_part(&mut f, o, BipedPart::FLAGS, 1);
        set_part(&mut f, o, BipedPart::AIRBORNE_TICKS, 5);
        set_part(&mut f, o, BipedPart::FALL_TICKS, 9);
        block_on(update(&mut f, o));
        assert_eq!(part(&f, o, BipedPart::AIRBORNE_TICKS), 6);
        assert_eq!(part(&f, o, BipedPart::FALL_TICKS), 0, "flag bit 1 is clear");
        // A counter at 7f stays.
        set_part(&mut f, o, BipedPart::AIRBORNE_TICKS, 0x7f);
        block_on(update(&mut f, o));
        assert_eq!(part(&f, o, BipedPart::AIRBORNE_TICKS), 0x7f);
    }

    #[test]
    fn under_a_biped_parent_the_records_second_word_follows_the_parents_flag() {
        let (mut f, o) = biped();
        let carried = f.biped();
        set_core(&mut f, o, ObjectCore::PARENT, guest_layout::Datum(carried));
        f.put(PARENT_AND, 0x10);
        f.put(PARENT_ADD, 0x2);
        set_core(&mut f, carried, ObjectCore::DAMAGE_FLAGS, 1 << 2);
        assert!(block_on(update(&mut f, o)));
        assert_eq!(f.read32(0x7000_0000 + 8 + 4), 0x12, "the record's second word");
        assert!(f.log.iter().all(|l| !l.starts_with("normalize")), "a parented biped is not normalised");
    }
}
