//! The carry's tick over admitted inputs, a fake sim (a floor at `z = 0`)
//! and the real authority and carry machine.

use super::*;
use input_hands::hand_admit::{Admission, Sample};
use input_hands::hands::{Hand, Pose};

const GRUNT: u32 = 0x0042_0007;
const MARINE: u32 = 0x0043_0008;
const GRUNT_ANCHOR: V = [-0.06, 0.0, 0.32];
/// The rig faces +x; the camera stands at the origin, 0.6 wu up.
const CAMERA: V = [0.0, 0.0, 0.6];

fn hand(p: [f32; 3]) -> Hand {
    let at = Pose {
        q: [0.0, 0.0, 0.0, 1.0],
        p,
    };
    Hand {
        grip: at,
        aim: at,
        v: [0.0; 3],
        w: [0.0; 3],
        ok: 3,
    }
}

fn sample(id: u64, right: [f32; 3], grip: bool) -> Sample {
    Sample {
        epoch: 1,
        id,
        head: Some(([0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0])),
        hands: Some([hand([0.3, -0.3, -0.3]), hand(right)]),
        left_grip: false,
        right_grip: grip,
        rx: Some(0.0),
    }
}

/// The LOCAL point (metres) whose world point is `w` through the rig at
/// heading 0 and [`CAMERA`]: LOCAL x is world -y, LOCAL -z world +x.
fn local_of(w: V) -> [f32; 3] {
    let d = [0, 1, 2].map(|i| (w[i] - CAMERA[i]) * carry::METRES_PER_UNIT);
    [-d[1], d[2], -d[0]]
}

fn grunt(at: V) -> Candidate {
    Candidate {
        datum: GRUNT,
        generation: 0x0042,
        at,
        anchor: Some(GRUNT_ANCHOR),
        team: 3,
        alive: true,
        parented: false,
        actor: true,
    }
}

struct Floor {
    life: Life,
}

impl Space for Floor {
    fn life(&self, _: u32) -> Life {
        self.life
    }
    fn sweep(&self, _: u32, from: V, to: V) -> Contact {
        if to[2] >= 0.0 {
            return Contact {
                at: to,
                normal: None,
            };
        }
        let t = if from[2] - to[2] > 0.0 {
            from[2] / (from[2] - to[2])
        } else {
            0.0
        };
        Contact {
            at: [0, 1, 2].map(|i| from[i] + (to[i] - from[i]) * t),
            normal: Some([0.0, 0.0, 1.0]),
        }
    }
    fn grounded(&self, _: u32) -> bool {
        true
    }
    fn gravity(&self) -> f32 {
        4.0
    }
}

/// One scripted session: each tick's right grip and world point; returns
/// the plans. `campaign` false is multiplayer.
struct Run {
    admission: Admission,
    state: State,
    campaign: bool,
    on_foot: bool,
    cands: Vec<Candidate>,
}

impl Run {
    fn new(cands: Vec<Candidate>) -> Self {
        Run {
            admission: Admission::default(),
            state: State::default(),
            campaign: true,
            on_foot: true,
            cands,
        }
    }

    fn tick(&mut self, tick: u64, at: V, grip: bool) -> Plan {
        self.tick_batch(tick, at, &[grip])
    }

    /// A tick that admits one sample per entry of `grips`, in order.
    fn tick_batch(&mut self, tick: u64, at: V, grips: &[bool]) -> Plan {
        let batch = grips
            .iter()
            .enumerate()
            .map(|(i, &g)| sample(tick * 10 + i as u64, local_of(at), g))
            .collect();
        let adm = self.admission.step_masked(
            tick,
            batch,
            self.state.authority.owned(0),
        );
        let admit = Admit {
            tick,
            adm,
            rig: Some(0.0),
            camera: Some(CAMERA),
        };
        // The candidates follow the carried body, as the sim's would.
        for c in &mut self.cands {
            if let Some(k) = self.state.carries.get(c.datum) {
                c.at = k.at;
            }
        }
        let clear = |_: V| true;
        let world = SimWorld {
            campaign: self.campaign,
            team: 1,
            rig: 0.0,
            camera: CAMERA,
            candidates: &self.cands,
            clear: &clear,
        };
        tick_once(
            &mut self.state,
            &admit,
            &world,
            &Floor { life: Life::Alive },
            [0.0; 3],
            self.on_foot,
            &GruntThrow::default(),
        )
    }
}

fn harness(c: &Candidate) -> V {
    c.harness().unwrap()
}

#[test]
fn a_proposal_is_the_nearest_eligible_harness_in_reach() {
    let g = grunt([0.3, 0.0, 0.0]);
    let h = harness(&g);
    let near = [h[0] + 0.01, h[1], h[2]];
    assert_eq!(
        propose(&[g], 1, near),
        Some(Target {
            datum: GRUNT,
            generation: 0x42
        })
    );
    assert_eq!(
        propose(&[g], 1, [h[0] + 2.0 * GRAB_RADIUS, h[1], h[2]]),
        None,
        "too far"
    );
    for c in [
        Candidate { team: 1, ..g },
        Candidate { alive: false, ..g },
        Candidate {
            parented: true,
            ..g
        },
        Candidate { actor: false, ..g },
        Candidate { anchor: None, ..g },
    ] {
        assert_eq!(propose(&[c], 1, near), None, "{c:?}");
    }
    let marine = Candidate { datum: MARINE, generation: 0x43, ..g };
    assert_eq!(propose(&[marine, g], 1, h).map(|t| t.datum), Some(GRUNT), "a tie goes to the lower datum");
    let nearer = Candidate { at: [0.305, 0.0, 0.0], ..marine };
    assert_eq!(propose(&[g, nearer], 1, harness(&nearer)).map(|t| t.datum), Some(MARINE), "the nearest wins");
}

#[test]
fn the_tag_table_names_the_grunt_and_nothing_else() {
    assert_eq!(
        anchor_of("objects\\characters\\grunt\\grunt"),
        Some(GRUNT_ANCHOR)
    );
    assert_eq!(anchor_of("objects\\characters\\jackal\\jackal"), None);
}

#[test]
fn a_hand_point_rides_the_rig_at_the_gameplay_scale() {
    let w = hand_world(0.0, CAMERA, [0.0, 0.0, -3.048]);
    assert!(
        (w[0] - 1.0).abs() < 1e-5 && w[1].abs() < 1e-6 && (w[2] - 0.6).abs() < 1e-6,
        "{w:?}"
    );
    let w = hand_world(std::f32::consts::FRAC_PI_2, CAMERA, [0.0, 0.0, -3.048]);
    assert!(w[0].abs() < 1e-5 && (w[1] - 1.0).abs() < 1e-5, "{w:?}");
}

/// Grab at tick 1, lift for ten ticks, swing forward and let go.
fn session(r: &mut Run, swing: f32) -> Vec<Plan> {
    let h = harness(&r.cands[0]);
    let mut plans = vec![r.tick(0, h, false), r.tick(1, h, true)];
    for t in 2..12u64 {
        plans.push(r.tick(t, [h[0], h[1], h[2] + 0.02 * t as f32], true));
    }
    let top = [h[0], h[1], h[2] + 0.24];
    for t in 12..15u64 {
        plans.push(r.tick(t, [top[0] + swing * (t - 11) as f32, top[1], top[2]], true));
    }
    let last = [top[0] + swing * 3.0, top[1], top[2]];
    for t in 15..120u64 {
        plans.push(r.tick(t, last, t < 15));
    }
    plans
}

fn effects(plans: &[Plan]) -> Vec<Effect> {
    plans
        .iter()
        .flat_map(|p| p.effects.iter().copied())
        .collect()
}

#[test]
fn grab_carry_and_throw_suspend_the_actor_until_it_lands_and_settles() {
    let mut r = Run::new(vec![grunt([0.3, 0.0, 0.0])]);
    let plans = session(&mut r, 0.1);
    let fx = effects(&plans);
    assert_eq!(fx[0], Effect::Suspend { biped: GRUNT });
    assert!(plans[0].grunt_grip);
    assert!(plans[1].suspended.contains(&GRUNT));
    assert!(plans[1].grunt_held);
    assert!(!plans[15].grunt_held);
    assert_eq!(r.state.authority.owned(0), [false, false], "released");
    assert_eq!(
        fx.iter()
            .filter(|e| matches!(e, Effect::Land { .. }))
            .count(),
        1
    );
    assert!(fx.contains(&Effect::Resume { biped: GRUNT }));
    assert!(plans.last().unwrap().suspended.is_empty());
    // A fast swing (0.1 wu a tick, 9 m/s at its peak) leaves at the fit of
    // the last five poses (the raise before it and the pause at the release
    // count): between 5 m/s and the cap. The release tick's place is the
    // flight's first.
    let flight = plans[15].effects.iter().find_map(|e| match e {
        Effect::Place { velocity, .. } => Some(*velocity),
        _ => None,
    });
    let v = flight.expect("a throw");
    let mps = v[0] * carry::METRES_PER_UNIT;
    assert!(mps > 5.0 && mps <= carry::THROW_CAP, "{v:?}");
}

fn hostile(at: V) -> Candidate {
    Candidate {
        datum: 0xe123_0099,
        generation: 1,
        at,
        anchor: None,
        team: 5,
        alive: true,
        parented: false,
        actor: true,
    }
}

fn first_flight(plans: &[Plan]) -> V {
    plans[15]
        .effects
        .iter()
        .find_map(|e| match e {
            Effect::Place { velocity, .. } => Some(*velocity),
            _ => None,
        })
        .expect("a throw")
}

#[test]
fn a_hostile_near_the_throw_line_bends_it_a_few_degrees_toward_it_and_no_more() {
    let swing = 0.1;
    let plain = first_flight(&session(&mut Run::new(vec![grunt([0.3, 0.0, 0.0])]), swing));
    let mut r = Run::new(vec![grunt([0.3, 0.0, 0.0]), hostile([6.0, 0.4, -0.2])]);
    let bent = first_flight(&session(&mut r, swing));
    assert!(plain[1].abs() < 1e-3, "{plain:?}");
    assert!(bent[1] > 0.0, "toward the hostile: {bent:?}");
    let angle = (bent[1] / (bent[0] * bent[0] + bent[1] * bent[1]).sqrt()).asin().to_degrees();
    assert!(angle <= 6.0 + 1e-3, "the maximum holds: {angle}");
    // A hostile far off the line, or a friend, bends nothing.
    let mut r = Run::new(vec![grunt([0.3, 0.0, 0.0]), hostile([4.0, 3.0, 0.0])]);
    assert!(first_flight(&session(&mut r, swing))[1].abs() < 1e-3);
    let friend = Candidate { team: 1, ..hostile([6.0, 0.4, -0.2]) };
    let mut r = Run::new(vec![grunt([0.3, 0.0, 0.0]), friend]);
    assert!(first_flight(&session(&mut r, swing))[1].abs() < 1e-3);
}

#[test]
fn the_hand_pulses_at_the_grab_and_at_the_release() {
    let mut r = Run::new(vec![grunt([0.3, 0.0, 0.0])]);
    let plans = session(&mut r, 0.1);
    let t = GruntThrow::default();
    assert_eq!(plans[0].pulse, None);
    assert_eq!(plans[1].pulse, Some((t.pulse_grab, t.pulse_ticks)));
    assert_eq!(plans[2].pulse, None);
    assert_eq!(plans[15].pulse, Some((t.pulse_release, t.pulse_ticks)));
    assert_eq!(plans.iter().filter(|p| p.pulse.is_some()).count(), 2);
}

#[test]
fn a_squeeze_released_between_ticks_still_claims_the_grunt_once() {
    let mut r = Run::new(vec![grunt([0.3, 0.0, 0.0])]);
    let at = harness(&r.cands[0]);
    r.tick(1, at, false);
    let claim = r.tick_batch(2, at, &[true, false]);
    assert!(effects(&[claim]).contains(&Effect::Suspend { biped: GRUNT }));
    assert_ne!(r.state.authority.owned(0), [false, false], "claimed on the tick");
    r.tick(3, at, false);
    assert_eq!(r.state.authority.owned(0), [false, false], "its release follows");
}

#[test]
fn a_slow_release_sets_the_grunt_down() {
    let mut r = Run::new(vec![grunt([0.3, 0.0, 0.0])]);
    let fx = effects(&session(&mut r, 0.001));
    let land = fx.iter().find_map(|e| match e {
        Effect::Land { at, .. } => Some(*at),
        _ => None,
    });
    assert!(
        land.is_some_and(|at| (at[0] - 0.3).abs() < 0.01),
        "{land:?}"
    );
}

#[test]
fn outside_a_campaign_the_grab_is_refused() {
    let mut r = Run::new(vec![grunt([0.3, 0.0, 0.0])]);
    r.campaign = false;
    let fx = effects(&session(&mut r, 0.1));
    assert!(fx.is_empty(), "{fx:?}");
    assert!(
        r.state
            .authority
            .log()
            .iter()
            .any(|l| l.outcome == Outcome::Rejected(input_hands::hand_command::Reason::Illegal))
    );
}

#[test]
fn the_carrier_leaving_its_feet_drops_the_grunt() {
    let mut r = Run::new(vec![grunt([0.3, 0.0, 0.0])]);
    let h = harness(&r.cands[0]);
    r.tick(0, h, false);
    r.tick(1, h, true);
    r.tick(2, [h[0], h[1], h[2] + 0.1], true);
    assert!(r.state.carries.held_by(0).is_some());
    r.on_foot = false;
    r.tick(3, h, true);
    assert!(r.state.carries.held_by(0).is_none());
    assert_eq!(r.state.authority.owned(0), [false, false]);
}

#[test]
fn identical_inputs_give_identical_plans_through_a_snapshot() {
    let run = |cut: Option<u64>| {
        let mut r = Run::new(vec![grunt([0.3, 0.0, 0.0])]);
        let h = harness(&r.cands[0]);
        let mut plans = Vec::new();
        for t in 0..90u64 {
            if Some(t) == cut {
                // The section's bytes, through the saved form.
                let saved = Saved {
                    commands: r.state.commands,
                    authority: r.state.authority.clone(),
                    suspended: r.state.suspended.iter().copied().collect(),
                    carries: r.state.carries.save(),
                };
                let bytes = serde_json::to_vec(&saved).unwrap();
                let back: Saved = serde_json::from_slice(&bytes).unwrap();
                r.state.commands = back.commands;
                r.state.authority = back.authority;
                r.state.suspended = back.suspended.into_iter().collect();
                r.state.carries = Carries::load(&back.carries).unwrap();
            }
            let at = [
                h[0] + 0.03 * t.min(20) as f32,
                h[1],
                h[2] + 0.02 * t.min(10) as f32,
            ];
            plans.push(r.tick(t, at, (1..20).contains(&t)));
        }
        plans
    };
    let a = run(None);
    assert!(
        effects(&a)
            .iter()
            .any(|e| matches!(e, Effect::Resume { .. }))
    );
    assert_eq!(a, run(None));
    assert_eq!(a, run(Some(8)));
    assert_eq!(a, run(Some(22)));
}
