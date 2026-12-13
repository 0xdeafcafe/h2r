//! Tick sequences through the same entry point as the verifier's seat.

use super::*;
use crate::bounce_model::MONSTER_VZ;
use crate::superbounce_flight as flight;
use crate::superbounce_verify::{plan, summary};
use agent_proto::superbounce::VerifyParams;

fn strip(x: f32) -> Spot {
    Spot {
        stand: [x, 0.0, 0.0],
        edge: [[x, -0.5, 0.0], [x, 0.5, 0.0]],
        need: 4.0,
        ..Spot::default()
    }
}

fn sample(x: f32, z: f32, vz: f32) -> Read {
    Read {
        pos: Some([x, 0.0, z]),
        vel: Some([0.0, 0.0, vz]),
        airborne: vz != 0.0,
        word: Some(PRIMED),
        ..Read::default()
    }
}

struct Seat {
    run: Run,
    targets: Vec<Target>,
    unit: u32,
}

impl Seat {
    fn new(chain: u32, spots: &[Spot], prime: plan::Prime, fall: u32) -> Self {
        Self::with_replay(chain, spots, prime, fall, false)
    }

    fn with_replay(
        chain: u32,
        spots: &[Spot],
        prime: plan::Prime,
        fall: u32,
        follow_rise: bool,
    ) -> Self {
        let mut p = plan::plan(
            &VerifyParams {
                kind: "drop".into(),
                chain: Some(chain),
                carry: Some(0.0),
                follow_rise,
                fall_ticks: Some(fall),
                settle_ticks: Some(1),
                across: Some(vec![0.0]),
                heights: Some(vec![2.0]),
                ..Default::default()
            },
            spots,
        )
        .unwrap();
        p.config.prime = prime;
        let mut seat = Self {
            run: Run::new(0, p.trials[0], p.targets[0].spot, &p.config),
            targets: p.targets,
            unit: 27,
        };
        let rest = sample(0.0, 0.0, 0.0);
        let place = seat.step(rest);
        assert!(place.rest && place.teleport.is_some());
        seat.run.teleported(Ok(()));
        seat.step(rest);
        let lift = seat.step(rest);
        assert!(!lift.rest && lift.teleport.is_some());
        seat.run.teleported(Ok(()));
        seat
    }

    fn released(chain: u32, spots: &[Spot]) -> Self {
        let mut seat = Self::new(chain, spots, plan::Prime::Set, 300);
        seat.step(sample(0.0, 2.0, -0.1));
        seat
    }

    fn step(&mut self, r: Read) -> Act {
        assert!(!self.run.done(), "{:?}", self.run.outcome());
        let in_flight = matches!(self.run.phase, Phase::After(_) | Phase::Fall(_));
        let returning = matches!(self.run.phase, Phase::After(_)) || self.run.drop.launched();
        let act = self
            .run
            .step_on(&r, self.unit, &self.targets, &Ground::open());
        if in_flight {
            assert!(act.teleport.is_none() && !act.rest);
        }
        if returning || matches!(self.run.phase, Phase::After(_)) {
            assert_eq!(act.word, None);
            assert!(!act.pad.jump && !act.pad.crouch);
        }
        act
    }

    /// A delayed launch. The contact row itself has no upward speed.
    fn contact(&mut self, x: f32, launch: f32) -> Act {
        self.step(sample(x, 0.0, 0.0));
        let mut act = Act::default();
        for n in 1..=plan::AFTER_TICKS {
            let vz = (launch - (n - 1) as f32 * flight::GRAVITY * flight::TICK).max(0.0);
            act = self.step(sample(x, vz * n as f32 * flight::TICK, vz));
        }
        act
    }

    fn first(&mut self) -> Act {
        self.step(sample(0.0, 0.15, -6.0));
        self.contact(0.0, 8.0)
    }
}

#[test]
fn steering_reaches_another_strip_and_records_the_real_return() {
    let mut seat = Seat::released(2, &[strip(0.0), strip(50.0), strip(1.5)]);
    let mut act = seat.first();
    assert!(act.pad.walk[0] > 0.0);
    // Follow the actual stick returned on every row until the next contact.
    let mut vz = 8.0 - 2.0 * flight::GRAVITY * flight::TICK;
    let (mut x, mut z, mut v) = (0.0, vz * 3.0 * flight::TICK, [0.0; 2]);
    for _ in 0..flight::MAX_TICKS {
        vz -= flight::GRAVITY * flight::TICK;
        if z + vz * flight::TICK <= 0.0 {
            break;
        }
        z += vz * flight::TICK;
        v = flight::air_step(v, act.pad.walk);
        x += v[0] * flight::TICK;
        act = seat.step(Read {
            vel: Some([v[0], v[1], vz]),
            airborne: true,
            ..sample(x, z, vz)
        });
    }
    assert!((x - 1.5).abs() < superbounce::CATCH, "landed at {x}");
    assert!(seat.contact(x, MONSTER_VZ + 0.1).done);
    let out = seat.run.outcome();
    assert!(out.ok);
    assert_eq!(out.stop.as_deref(), Some("complete"));
    assert_eq!(out.launches.len(), 2);
    assert_eq!(out.contact_tick, Some(out.launches[0].tick));
    assert_eq!(out.landed_at, Some([0.0, 0.0, 0.15]));
    assert_eq!(out.vz_out, Some(8.0));
    assert!(!out.launches[0].monster);
    assert!(out.launches[1].monster);
    assert_eq!(out.launches[1].at, [x, 0.0, z]);
    assert!(out.launches[1].tick > out.launches[0].tick);
}

#[test]
fn same_spot_fallback_can_complete_six_and_monster_is_strict() {
    let mut seat = Seat::released(6, &[strip(0.0), strip(50.0)]);
    seat.first();
    let steer = seat.step(sample(0.75, 1.0, -3.0));
    assert!(steer.pad.walk[0] < 0.0);
    for n in 2..=6 {
        seat.step(sample(0.0, 0.2, -7.0));
        let speed = if n == 6 { MONSTER_VZ } else { 8.0 };
        assert_eq!(seat.contact(0.0, speed).done, n == 6);
    }
    let out = seat.run.outcome();
    assert_eq!(out.launches.len(), 6);
    assert!(!out.launches[5].monster);
}

#[test]
fn another_strip_an_off_slot_launch_and_a_floor_above_do_not_prove_the_target() {
    for (x, z) in [(0.08, 0.15), (0.3, 0.15), (0.0, 1.0)] {
        let mut seat = Seat::released(2, &[strip(0.0), strip(0.08)]);
        seat.step(sample(x, z, -6.0));
        assert!(seat.contact(x, 8.0).done);
        let out = seat.run.outcome();
        assert!(!out.ok && out.launches.is_empty());
        assert_eq!(out.landing.as_deref(), Some("missed"));
    }
}

#[test]
fn a_control_or_an_unobserved_prime_cannot_prove_a_launch() {
    for (prime, word) in [
        (plan::Prime::None, Some(0)),
        (plan::Prime::Set, None),
        (plan::Prime::Set, Some(0)),
        (plan::Prime::Keep, Some(0)),
    ] {
        let mut seat = Seat::new(2, &[strip(0.0)], prime, 120);
        seat.step(sample(0.0, 2.0, -0.1));
        seat.step(Read {
            word,
            ..sample(0.0, 0.1, -6.0)
        });
        seat.contact(0.0, 8.0);
        let out = seat.run.outcome();
        assert!(!out.ok && out.launches.is_empty());
        let why = summary::reason(TrialKind::Drop, &out);
        assert_eq!(
            why.as_deref(),
            Some(if prime == plan::Prime::Set {
                "setup"
            } else {
                "not_primed"
            })
        );
    }
}

#[test]
fn a_bad_lift_or_an_interrupted_launch_window_is_setup_failure() {
    for moved in [false, true] {
        let mut seat = Seat::new(2, &[strip(0.0)], plan::Prime::Set, 120);
        if moved {
            seat.step(sample(0.0, 2.0, -0.1));
            seat.step(sample(0.0, 0.1, -6.0));
            seat.step(sample(0.0, 0.0, 10.0));
            seat.unit += 1;
        }
        assert!(seat.step(sample(0.0, 0.1, 9.0)).done);
        let out = seat.run.outcome();
        assert!(!out.ok && out.launches.is_empty());
        assert_eq!(
            summary::reason(TrialKind::Drop, &out).as_deref(),
            Some("setup")
        );
    }
}

#[test]
fn a_miss_grounding_replacement_or_lost_prime_preserves_the_first_launch() {
    for why in [
        "no_bounce",
        "grounded",
        "unit_changed",
        "not_primed",
        "through",
    ] {
        let mut seat = Seat::released(2, &[strip(0.0)]);
        seat.first();
        let act = match why {
            "grounded" => seat.step(sample(0.0, 0.75, 0.0)),
            "unit_changed" => {
                seat.unit += 1;
                seat.step(sample(0.0, 1.0, 7.0))
            }
            "through" => {
                seat.step(sample(0.0, 0.1, -7.0));
                seat.step(sample(0.0, -0.4, -7.2))
            }
            _ => {
                let lost = why == "not_primed";
                seat.step(Read {
                    word: Some(if lost { 0 } else { PRIMED }),
                    ..sample(0.0, 0.1, -7.0)
                });
                seat.contact(0.0, if lost { 12.0 } else { 0.0 })
            }
        };
        assert!(act.done);
        let out = seat.run.outcome();
        assert!(out.ok && out.launches.len() == 1);
        assert_eq!(out.landing.as_deref(), Some("bounce"));
        assert_eq!(out.stop.as_deref(), Some(why));
    }
}

#[test]
fn a_flight_without_contact_times_out_even_if_it_stays_airborne() {
    let mut seat = Seat::new(2, &[strip(0.0)], plan::Prime::Set, 4);
    seat.step(sample(0.0, 2.0, -0.1));
    seat.first();
    for n in 1..=4 {
        let act = seat.step(sample(0.0, 1.0, 7.0));
        assert_eq!(act.done, n == 4);
    }
    let out = seat.run.outcome();
    assert_eq!(out.stop.as_deref(), Some("timeout"));
    assert_eq!(out.launches.len(), 1);
}

#[test]
fn a_monster_waits_for_the_return_to_enter_the_flight_models_horizon() {
    let mut seat = Seat::released(2, &[strip(0.0), strip(1.5)]);
    seat.step(sample(0.0, 0.1, -6.0));
    let speed = MONSTER_VZ + 1.0;
    let act = seat.contact(0.0, speed);
    assert_eq!(act.pad.walk, [0.0; 2]);
    let mut vz = speed - 2.0 * flight::GRAVITY * flight::TICK;
    let mut z = vz * 3.0 * flight::TICK;
    for _ in 0..flight::MAX_TICKS {
        vz -= flight::GRAVITY * flight::TICK;
        z += vz * flight::TICK;
        let act = seat.step(Read {
            word: None,
            airborne: true,
            ..sample(0.0, z, vz)
        });
        if act.pad.walk[0] > 0.0 {
            assert!(seat.run.outcome().launches[0].monster);
            return;
        }
    }
    panic!("no steering once the other strip became reachable");
}

#[test]
fn the_final_ascent_records_real_samples_without_steering_or_a_second_award() {
    let mut seat = Seat::with_replay(1, &[strip(0.0)], plan::Prime::Set, 120, true);
    seat.step(sample(0.0, 2.0, -0.1));
    assert!(!seat.first().done);
    assert_eq!(seat.run.phase(), "rise");
    let act = seat.step(sample(0.0, 1.1, 6.0));
    assert_eq!(act, Act::default());
    assert!(seat.step(sample(0.0, 1.2, 0.0)).done);
    assert_eq!(seat.run.path.last(), Some(&[0.0, 0.0, 1.2]));
    assert_eq!(seat.run.outcome().launches.len(), 1);
}

#[test]
fn a_return_builds_sideways_speed_before_touchdown_using_only_the_stick() {
    // Measured Ascension return. The first launch has carried the player
    // back behind the strip, with almost no horizontal speed left.
    for dir in [-1.0, 1.0] {
        let mut spot = strip(0.0);
        spot.drift = [dir, 0.0];
        let mut seat = Seat::released(2, &[spot]);
        seat.first();
        let mut v = [0.0; 2];
        let mut x = -0.099 * dir;
        let (mut z, mut vz) = (11.332, -9.486);
        // Continue the ascent in steps small enough to preserve continuity.
        for i in 1..=11 {
            seat.step(sample(x, 0.75 + i as f32, 1.0));
        }
        loop {
            let act = seat.step(Read {
                vel: Some([v[0], v[1], vz]),
                ..sample(x, z, vz)
            });
            assert!(act.carry.is_none() && act.word.is_none() && act.teleport.is_none());
            vz -= flight::GRAVITY * flight::TICK;
            if z + vz * flight::TICK <= 0.0 {
                break;
            }
            v = flight::air_step(v, act.pad.walk);
            x += v[0] * flight::TICK;
            z += vz * flight::TICK;
        }
        assert!(x.abs() < 0.06, "return x={x}");
        assert!(v[0] * dir >= 0.3, "drift {v:?}");
        assert_eq!(
            seat.run.outcome().launches.len(),
            1,
            "no award before contact"
        );
    }
}
