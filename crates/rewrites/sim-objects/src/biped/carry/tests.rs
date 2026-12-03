//! The carry machine against a box world (a floor at `z = 0`, a wall at
//! `x = WALL`), and a stuck plasma stepped by the real projectile step
//! beside it.

use super::*;
use crate::object_core::ObjectCore;
use crate::projectile::flags;
use crate::projectile_part::ProjectilePart as P;
use crate::projectile_step::tests::{Fake, OBJECT, block_on};
use guest_layout::Datum;

const GRUNT: u32 = 0xe123_0042;
const GEN: u16 = 0x0042;
const WALL: f32 = 2.0;
const G: f32 = 4.0;
/// The harness point above the origin, world units.
const ANCHOR: V = [0.0, 0.0, 0.25];

struct Room {
    life: std::cell::Cell<Life>,
}

impl Room {
    fn new() -> Self {
        Self {
            life: std::cell::Cell::new(Life::Alive),
        }
    }
}

impl Space for Room {
    fn life(&self, _: u32) -> Life {
        self.life.get()
    }
    fn sweep(&self, _: u32, from: V, to: V) -> Contact {
        let d = sub(to, from);
        let mut t = 1.0f32;
        let mut normal = None;
        if d[2] < 0.0 && to[2] < 0.0 {
            let tz = (0.0 - from[2]) / d[2];
            if tz < t {
                t = tz.max(0.0);
                normal = Some([0.0, 0.0, 1.0]);
            }
        }
        if d[0] > 0.0 && to[0] > WALL {
            let tx = (WALL - from[0]) / d[0];
            if tx < t {
                t = tx.max(0.0);
                normal = Some([-1.0, 0.0, 0.0]);
            }
        }
        Contact {
            at: add(from, scale(d, t)),
            normal,
        }
    }
    fn grounded(&self, _: u32) -> bool {
        true
    }
    fn gravity(&self) -> f32 {
        G
    }
}

fn held(c: &Carries) -> V {
    c.get(GRUNT).unwrap().at
}

#[test]
fn a_held_body_lags_under_the_hand_and_leaves_the_floor_only_as_it_rises() {
    let space = Room::new();
    let mut c = Carries::default();
    assert_eq!(
        c.grab(10, 0, GRUNT, GEN, ANCHOR, [0.0; 3]),
        vec![Effect::Suspend { biped: GRUNT }]
    );
    // The hand at the harness, but lower: the floor holds the feet.
    let fx = c.step(&space, &|_| Some([0.2, 0.0, 0.1]));
    assert_eq!(held(&c)[2], 0.0);
    assert!(held(&c)[0] > 0.0, "{fx:?}");
    // The hand rises: the body closes half the gap a tick.
    let hand = [0.2, 0.0, 0.25 + 0.3];
    c.step(&space, &|_| Some(hand));
    let z1 = held(&c)[2];
    assert!((z1 - 0.15).abs() < 1e-5, "{z1}");
    c.step(&space, &|_| Some(hand));
    assert!((held(&c)[2] - 0.225).abs() < 1e-5);
    // A frozen hand holds the body where it is.
    let at = held(&c);
    assert_eq!(
        c.step(&space, &|_| None),
        vec![Effect::Place {
            biped: GRUNT,
            at,
            velocity: [0.0; 3]
        }]
    );
}

#[test]
fn a_held_body_moves_at_most_one_bounded_step_a_tick() {
    let space = Room::new();
    let mut c = Carries::default();
    c.grab(0, 0, GRUNT, GEN, ANCHOR, [0.0; 3]);
    c.step(&space, &|_| Some([0.0, 0.0, 10.0]));
    assert!((length(held(&c)) - MAX_STEP).abs() < 1e-5);
}

#[test]
fn a_wall_stops_the_held_body_at_contact() {
    let space = Room::new();
    let mut c = Carries::default();
    c.grab(0, 0, GRUNT, GEN, ANCHOR, [1.8, 0.0, 0.0]);
    for _ in 0..20 {
        c.step(&space, &|_| Some([3.0, 0.0, 0.25]));
        assert!(held(&c)[0] <= WALL + 1e-5);
    }
    assert!((held(&c)[0] - WALL).abs() < 1e-5);
    // Pulling back moves it off the wall.
    c.step(&space, &|_| Some([1.0, 0.0, 0.25]));
    assert!(held(&c)[0] < WALL);
}

#[test]
fn a_release_caps_the_hand_at_four_metres_a_second_and_adds_the_carrier_once() {
    assert_eq!(throw_velocity([0.5, 0.0, 0.0], [1.0, 0.0, 0.0]), None);
    let v = throw_velocity([8.0, 0.0, 0.0], [1.0, 0.0, 0.0]).unwrap();
    assert!((v[0] - (1.0 + THROW_CAP / METRES_PER_UNIT)).abs() < 1e-6);
    let v = throw_velocity([0.0, 3.0, 0.0], [0.0; 3]).unwrap();
    assert!((v[1] - 3.0 / METRES_PER_UNIT).abs() < 1e-6);
    assert_eq!(throw_velocity([f32::NAN, 0.0, 0.0], [0.0; 3]), None);
}

/// Grab at the origin, lift to the hand at `lift`, then release with
/// `hand_v`; the effects until the actor resumes or 400 ticks pass.
fn throw(space: &Room, hand_v: V, gentle: bool) -> (Vec<Effect>, Carries) {
    let mut c = Carries::default();
    let mut fx = c.grab(0, 0, GRUNT, GEN, ANCHOR, [0.0; 3]);
    for _ in 0..6 {
        fx.extend(c.step(space, &|_| Some([0.0, 0.0, 0.25 + 0.5])));
    }
    assert_eq!(c.release(0, hand_v, [0.0; 3], gentle), Some(GRUNT));
    for _ in 0..400 {
        fx.extend(c.step(space, &|_| None));
        if c.is_empty() {
            break;
        }
    }
    (fx, c)
}

fn count(fx: &[Effect], f: impl Fn(&Effect) -> bool) -> usize {
    fx.iter().filter(|e| f(e)).count()
}

#[test]
fn a_throw_flies_lands_through_the_impact_once_and_resumes_on_ground() {
    let space = Room::new();
    let (fx, c) = throw(&space, [3.0, 0.0, 2.0], false);
    assert!(c.is_empty());
    assert_eq!(count(&fx, |e| matches!(e, Effect::Land { .. })), 1);
    assert_eq!(fx.last(), Some(&Effect::Resume { biped: GRUNT }));
    let Some(Effect::Land { at, .. }) = fx.iter().find(|e| matches!(e, Effect::Land { .. })) else {
        unreachable!()
    };
    assert_eq!(at[2], 0.0);
    assert!(at[0] > 0.3, "it travelled: {at:?}");
}

#[test]
fn a_slow_release_lowers_the_body_from_its_last_clear_pose() {
    let space = Room::new();
    let (fx, _) = throw(&space, [0.3, 0.0, 0.0], false);
    let Some(Effect::Land { at, .. }) = fx.iter().find(|e| matches!(e, Effect::Land { .. })) else {
        unreachable!()
    };
    assert!(
        at[0].abs() < 1e-6 && at[1].abs() < 1e-6,
        "dropped straight down: {at:?}"
    );
    // A tracking loss lowers it gently too, whatever the hand did.
    let (fx, _) = throw(&space, [30.0, 0.0, 0.0], true);
    let Some(Effect::Land { at, .. }) = fx.iter().find(|e| matches!(e, Effect::Land { .. })) else {
        unreachable!()
    };
    assert!(at[0].abs() < 1e-6);
}

#[test]
fn a_thrown_body_meets_a_wall_and_falls_along_it() {
    let space = Room::new();
    let mut c = Carries::default();
    c.grab(0, 0, GRUNT, GEN, ANCHOR, [1.5, 0.0, 0.0]);
    for _ in 0..6 {
        c.step(&space, &|_| Some([1.5, 0.0, 1.0]));
    }
    c.release(0, [8.0, 1.0, 0.0], [0.0; 3], false);
    let mut fx = Vec::new();
    for _ in 0..200 {
        fx.extend(c.step(&space, &|_| None));
        if let Some(Carry { at, .. }) = c.get(GRUNT) {
            assert!(at[0] <= WALL + 1e-5);
        }
    }
    let Some(Effect::Land { at, velocity, .. }) = fx
        .iter()
        .find(|e| matches!(e, Effect::Land { .. }))
        .copied()
    else {
        panic!("{fx:?}")
    };
    assert!((at[0] - WALL).abs() < 1e-5);
    assert_eq!(velocity[0], 0.0, "the part into the wall is gone");
    assert!(velocity[1] > 0.0, "the part along it stays");
}

#[test]
fn a_death_in_flight_hands_the_body_to_the_corpse_path() {
    let space = Room::new();
    let mut c = Carries::default();
    c.grab(0, 0, GRUNT, GEN, ANCHOR, [0.0; 3]);
    for _ in 0..6 {
        c.step(&space, &|_| Some([0.0, 0.0, 1.5]));
    }
    c.release(0, [2.0, 0.0, 3.0], [0.0; 3], false);
    c.step(&space, &|_| None);
    space.life.set(Life::Dead);
    let fx = c.step(&space, &|_| None);
    assert_eq!(fx, vec![Effect::Corpse { biped: GRUNT }]);
    assert!(c.is_empty());
    assert!(
        c.step(&space, &|_| None).is_empty(),
        "no landing, no resume"
    );
    // Dead in the hand: the same.
    let mut c = Carries::default();
    space.life.set(Life::Alive);
    c.grab(0, 0, GRUNT, GEN, ANCHOR, [0.0; 3]);
    space.life.set(Life::Gone);
    assert_eq!(
        c.step(&space, &|_| Some([0.0; 3])),
        vec![Effect::Gone { biped: GRUNT }]
    );
}

#[test]
fn one_hand_one_body_and_one_body_one_hand() {
    let mut c = Carries::default();
    assert!(!c.grab(0, 0, GRUNT, GEN, ANCHOR, [0.0; 3]).is_empty());
    assert!(c.grab(1, 1, GRUNT, GEN, ANCHOR, [0.0; 3]).is_empty());
    assert!(c.grab(1, 0, GRUNT + 1, GEN, ANCHOR, [0.0; 3]).is_empty());
    assert_eq!(c.release(1, [0.0; 3], [0.0; 3], false), None);
    assert_eq!(c.drop_seat(0), Some(GRUNT));
    assert_eq!(c.held_by(0), None);
}

/// A scripted run: the hand's path and the release, as admitted inputs
/// would give them. Returns every tick's effects and the saved bytes.
fn run(snapshot_at: Option<usize>) -> (Vec<Vec<Effect>>, Vec<Vec<u8>>) {
    let space = Room::new();
    let mut c = Carries::default();
    let mut trace = vec![c.grab(0, 0, GRUNT, GEN, ANCHOR, [0.1, 0.0, 0.0])];
    let mut saves = Vec::new();
    for t in 0..120usize {
        if Some(t) == snapshot_at {
            c = Carries::load(&c.save()).expect("round trip");
        }
        if t == 12 {
            c.release(0, [2.5, 0.7, 1.9], [0.1, 0.0, 0.0], false);
        }
        let hand = [
            0.1 + 0.03 * t as f32,
            0.01 * t as f32,
            0.25 + 0.04 * t as f32,
        ];
        trace.push(c.step(&space, &|_| Some(hand)));
        saves.push(c.save());
    }
    (trace, saves)
}

#[test]
fn identical_inputs_give_identical_traces_through_a_snapshot() {
    let a = run(None);
    assert_eq!(a, run(None));
    assert!(
        a.0.iter()
            .flatten()
            .any(|e| matches!(e, Effect::Resume { .. }))
    );
    // A save and load in the hand, and in the air, changes nothing.
    assert_eq!(a, run(Some(5)));
    assert_eq!(a, run(Some(16)));
}

#[test]
fn a_save_round_trips_every_phase_and_refuses_foreign_bytes() {
    let mut c = Carries::default();
    c.grab(3, 1, GRUNT, GEN, ANCHOR, [1.0, 2.0, 3.0]);
    c.grab(4, 2, GRUNT + 1, GEN, ANCHOR, [0.0; 3]);
    c.release(2, [3.0, 0.0, 0.0], [0.0; 3], false);
    c.list.insert(
        7,
        Carry {
            biped: 7,
            generation: 1,
            anchor: ANCHOR,
            at: [0.0; 3],
            phase: Phase::Settling { ticks: 2 },
            grabbed: 9,
        },
    );
    let bytes = c.save();
    assert_eq!(Carries::load(&bytes), Some(c));
    assert_eq!(Carries::load(&bytes[..bytes.len() - 1]), None);
    assert_eq!(Carries::load(&[bytes.clone(), vec![0]].concat()), None);
}

// A plasma stuck to the carried biped, stepped each tick by the real
// projectile step (`projectile_step::step`) as the pool walk would.

/// Arms after 15 ticks, ends at age one after 45.
const ARMING_RATE: f32 = 1.0 / 15.0;
const AGE_STEP: f32 = 1.0 / 45.0;
const OWNER_PLAYER: u32 = 0xe000_0001;
const OWNER_UNIT: u32 = 0xe777_0003;

fn stuck_plasma() -> Fake {
    let mut f = Fake::new();
    let b = &mut f.body;
    b.set_field(ObjectCore::PARENT, Datum(GRUNT));
    b.set_field(ObjectCore::PARENT_NODE, 3);
    b.set_field(ObjectCore::DAMAGE_OWNER_PLAYER, Datum(OWNER_PLAYER));
    b.set_field(ObjectCore::DAMAGE_OWNER_OBJECT, Datum(OWNER_UNIT));
    b.set_projectile_field(P::FLAGS, flags::NO_ATTACHMENT | flags::ARMING_ON);
    b.set_projectile_field(P::ARMING_RATE, ARMING_RATE);
    b.set_projectile_field(P::AGE_STEP, AGE_STEP);
    f
}

/// What the plasma did each tick: armed (state 1) and detonated.
#[derive(Debug, Default, PartialEq)]
struct Fuse {
    armed: Option<usize>,
    detonated: Option<usize>,
}

/// Steps the plasma `ticks` times; `carry(t)` runs the carry's tick `t`
/// first (the pool walk's order does not matter: neither reads the other).
fn fuse(ticks: usize, mut carry: impl FnMut(usize)) -> Fuse {
    let mut p = stuck_plasma();
    let mut out = Fuse::default();
    for t in 0..ticks {
        carry(t);
        block_on(crate::projectile_step::step(&mut p, OBJECT, 0));
        let b = &p.body;
        assert_eq!(
            b.field(ObjectCore::PARENT),
            Datum(GRUNT),
            "tick {t}: the parent stays"
        );
        assert_eq!(b.field(ObjectCore::PARENT_NODE), 3);
        assert_eq!(
            b.field(ObjectCore::DAMAGE_OWNER_PLAYER),
            Datum(OWNER_PLAYER),
            "tick {t}: the owner stays"
        );
        assert_eq!(b.field(ObjectCore::DAMAGE_OWNER_OBJECT), Datum(OWNER_UNIT));
        if out.armed.is_none() && b.projectile_field(P::STATE) >= 1 {
            out.armed = Some(t);
        }
        if out.detonated.is_none() && p.log.iter().any(|l| l.starts_with("detonate")) {
            out.detonated = Some(t);
        }
    }
    out
}

#[test]
fn a_stuck_plasma_keeps_its_parent_owner_and_fuse_while_carried_and_thrown() {
    let control = fuse(60, |_| {});
    assert_eq!(control.armed, Some(14));
    assert!(control.detonated.is_some_and(|t| t > 40), "{control:?}");

    let space = Room::new();
    // Thrown at tick 20: it goes off in the air on its own clock.
    let mut c = Carries::default();
    let mut fx = Vec::new();
    let thrown = fuse(60, |t| {
        if t == 2 {
            fx.extend(c.grab(t as u64, 0, GRUNT, GEN, ANCHOR, [0.0; 3]));
        }
        if t == 20 {
            c.release(0, [3.0, 0.0, 3.5], [0.0; 3], false);
        }
        fx.extend(c.step(&space, &|_| Some([0.0, 0.0, 1.5])));
    });
    assert_eq!(thrown, control);
    let at = thrown.detonated.unwrap();
    assert!(
        fx.iter()
            .filter(|e| matches!(e, Effect::Place { .. }))
            .count()
            > at - 2,
        "the body was still being moved at the detonation: {fx:?}"
    );
    // Held the whole time: it goes off in the hand, on the same tick.
    let mut c = Carries::default();
    let held = fuse(60, |t| {
        if t == 0 {
            c.grab(0, 0, GRUNT, GEN, ANCHOR, [0.0; 3]);
        }
        c.step(&space, &|_| Some([0.3, 0.0, 1.0]));
    });
    assert_eq!(held, control);
    assert!(c.held_by(0).is_some());
}
