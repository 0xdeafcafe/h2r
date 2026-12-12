//! A drop follows the same biped from setup through the last launch.
//! Predictions drive only the stick. Only Chain can award a launch.

use agent_proto::superbounce::{VerifyLaunch, VerifyTrial};
use superbounce::{Kind, Spot, Status, Vec3};

use super::{Act, Config, Ground, LandingResult, PRIMED, Phase, Read, Run, Target, landing_name};
use crate::bounce_model::{Chain, Event, Physics, PlayerTick, TELEPORT, landing};
use crate::superbounce_assist::{Body, drift_unit, stand_near};
use crate::superbounce_flight as flight;
use crate::superbounce_second;
use crate::superbounce_verify::plan::Prime;

#[derive(Clone, Debug)]
pub(super) struct DropRun {
    prime: Prime,
    drift_stick: f32,
    fall: u32,
    goal: u32,
    follow_rise: bool,
    unit: Option<u32>,
    spots: Vec<Spot>,
    chain: Chain,
    prev: Option<PlayerTick>,
    first: Option<landing::Pending>,
    landing: Option<LandingResult>,
    launches: Vec<VerifyLaunch>,
    stop: Option<&'static str>,
    source: Option<usize>,
    aim: Option<Approach>,
}

/// On a return the body must cross the edge with sideways speed. A
/// pursuit of the contact point alone can coast in the stick dead zone
/// until there is too little time to accelerate.
#[derive(Clone, Copy, Debug)]
struct Approach {
    at: Vec3,
    drift: [f32; 2],
}

impl Approach {
    fn new(spot: &Spot, at: Vec3) -> Self {
        let drift = drift_unit(spot.drift);
        // The swept capsule crosses the edge partway through the last
        // tick. Leave a small lead on unmeasured edges.
        let back = if spot.landed { 0.0 } else { 0.03 };
        Self {
            at: [at[0] - back * drift[0], at[1] - back * drift[1], at[2]],
            drift,
        }
    }

    fn stick(self, p: Vec3, v: Vec3) -> [f32; 2] {
        let [x, y, z] = self.at;
        let [dx, dy] = self.drift;
        let Some(l) = flight::fall(p[2], v[2], z) else {
            return [0.0; 2];
        };
        if self.drift == [0.0; 2] || l.ticks > 48 {
            return flight::pursue(p, v, [x, y], |_| z).map_or([0.0; 2], |p| p.stick_now);
        }

        // A dozen steps from rest give 0.42 units/s and cover 0.091
        // units. Stage the approach that far back, braking to a stop
        // before pushing across. Re-evaluate from measured position and
        // velocity on every tick, including after a deflection.
        const PUSH: u32 = 12;
        const STEP: f32 = flight::AIR_ACCEL * flight::TICK;
        const RUN_UP: f32 = (PUSH * (PUSH + 1) / 2) as f32 * STEP * flight::TICK;
        let to = [x - p[0], y - p[1]];
        if l.ticks <= PUSH && (to[0] - dx * RUN_UP).hypot(to[1] - dy * RUN_UP) < 0.13 {
            return self.drift;
        }

        // If the run-up is out of reach, keep pursuing the strip.
        let gap = [to[0] - dx * RUN_UP, to[1] - dy * RUN_UP];
        let distance = gap[0].hypot(gap[1]);
        let time = l.ticks.saturating_sub(PUSH) as f32 * flight::TICK;
        if distance > 0.13 + flight::AIR_TOP * time {
            return flight::pursue(p, v, [x, y], |_| z).map_or([0.0; 2], |p| p.stick_now);
        }
        // Braking distance v²/(2a) limits the approach speed. Brake
        // with a released stick rather than asking for a sub-dead-zone
        // correction that the game will ignore.
        let speed = (2.0 * flight::AIR_ACCEL * distance).sqrt();
        if distance < 0.012 || v[0] * gap[0] + v[1] * gap[1] >= speed * distance {
            return [0.0; 2];
        }
        [gap[0] / distance, gap[1] / distance]
    }
}

impl DropRun {
    pub(super) fn new(c: &Config) -> Self {
        Self {
            prime: c.prime,
            drift_stick: c.drift_stick,
            fall: c.fall,
            goal: c.chain,
            follow_rise: c.follow_rise,
            unit: None,
            spots: Vec::new(),
            chain: Chain::default(),
            prev: None,
            first: None,
            landing: None,
            launches: Vec::new(),
            stop: None,
            source: None,
            aim: None,
        }
    }

    pub(super) fn bind(&mut self, unit: u32) -> bool {
        if *self.unit.get_or_insert(unit) != unit {
            self.stop = Some("unit_changed");
            return false;
        }
        true
    }

    pub(super) fn launched(&self) -> bool {
        !self.launches.is_empty()
    }

    pub(super) fn abort(&mut self) {
        let why = if self.launched() {
            "interrupted"
        } else {
            "setup"
        };
        self.stop.get_or_insert(why);
    }

    pub(super) fn report(&self, v: &mut VerifyTrial) {
        // All single-drop fields belong to the original target, even
        // when a later flight fails or launches much faster.
        v.ok = self.launched();
        v.launches.clone_from(&self.launches);
        v.stop = self.stop.map(str::to_owned);
        if let Some(p) = self.first {
            v.contact_tick = Some(p.tick);
            v.speed_in = Some(-p.vz_before);
            v.vz_out = Some(p.launch);
            v.landed_at = Some(p.at);
            v.word_before = p.word_before.map(|w| w as i32);
        }
        v.landing = self.landing.map(|r| landing_name(r).into());
        if v.landing.is_none() && v.note.is_none() {
            v.landing = Some("no_touchdown".into());
        }
    }

    fn word_for_fall(&self, word: Option<u32>) -> Option<u32> {
        let want = match self.prime {
            Prime::Set => PRIMED,
            // A mixed set can read as zero while another pair is
            // primed. Clear every pair in this negative control.
            Prime::None => return word.map(|_| 0),
            Prime::Keep => return None,
        };
        word.filter(|&w| w != want).map(|_| want)
    }

    /// Keep a chosen aim for this flight. A high launch can stay outside
    /// the flight model's horizon for a while, so defer the choice until
    /// the return is in view.
    fn steer(&mut self, now: &PlayerTick, ground: &Ground<'_>) -> [f32; 2] {
        let Some(last) = self.launches.last() else {
            return [0.0; 2];
        };
        let position = now.position;
        let velocity = now.velocity;
        if self.aim.is_none() {
            let at = last.at;
            let source = self.source.map(|i| &self.spots[i]);
            let floor = source.map_or(at[2], |s| stand_near(s, [at[0], at[1]])[2]);
            if velocity[2] > 0.0 && flight::fall(position[2], velocity[2], floor).is_none() {
                return [0.0; 2];
            }
            let body = Body {
                position,
                velocity,
                yaw: 0.0,
                airborne: now.airborne,
                stick: [0.0; 2],
            };
            let other = self
                .spots
                .iter()
                .filter(|s| s.kind == Kind::Bounce && s.status != Status::Failed)
                .filter(|s| {
                    s.arm
                        .is_none_or(|a| a.approached_from([position[0], position[1]]))
                })
                .filter(|s| source.is_none_or(|from| from.edge != s.edge))
                .filter_map(|s| superbounce_second::judge(&body, s, ground).map(|r| (s, r)))
                .min_by(|(_, a), (_, b)| a.cost.total_cmp(&b.cost));
            self.aim = Some(match other {
                Some((spot, ranked)) => Approach::new(spot, ranked.at),
                None => match source {
                    Some(spot) => Approach::new(spot, stand_near(spot, [at[0], at[1]])),
                    None => Approach {
                        at,
                        drift: [0.0; 2],
                    },
                },
            });
        }
        self.aim.unwrap().stick(position, velocity)
    }
}

impl Run {
    fn finish_drop(&mut self, why: &'static str) {
        self.drop.stop = Some(why);
        self.phase = Phase::Done;
    }

    pub(super) fn drop_step(
        &mut self,
        r: &Read,
        pos: Vec3,
        unit: u32,
        targets: &[Target],
        ground: &Ground<'_>,
        act: &mut Act,
    ) {
        let Some(velocity) = r.vel else {
            return self.abort("the seat has no velocity");
        };
        if let Phase::Settle(n) = self.phase {
            if n + 1 >= self.settle {
                if r.airborne
                    || landing::distance(velocity, [0.0; 3]) > sim_bench::drops::STILL_SPEED
                    || landing::distance(pos, self.trial.point) > landing::LANDING_RADIUS
                {
                    return self.abort("teleport: did not settle at the drop point");
                }
                self.phase = Phase::Lift(false, 0);
            } else {
                self.phase = Phase::Settle(n + 1);
            }
            act.word = self.drop.word_for_fall(r.word);
            return;
        }
        if self.t == 0 && landing::distance(pos, self.trial.start) > landing::LANDING_RADIUS {
            return self.abort("teleport: lift missed the drop start");
        }
        // A successful final contact otherwise has only three rows of
        // ascent before the seat is teleported into the next trial.
        if let Phase::Rise(n) = self.phase {
            if self
                .path
                .last()
                .is_some_and(|&prev| landing::distance(prev, pos) > TELEPORT)
            {
                return self.finish_drop("complete");
            }
            self.path.push(pos);
            self.t += 1;
            if velocity[2] <= 0.0 || n + 1 >= crate::superbounce_verify::plan::MAX_FALL {
                return self.finish_drop("complete");
            }
            self.phase = Phase::Rise(n + 1);
            return;
        }
        self.path.push(pos);
        let tick = self.t;
        self.t += 1;
        let now = PlayerTick {
            unit,
            position: pos,
            velocity,
            airborne: r.airborne,
            crouching: r.request,
            word: r.word,
        };
        let d = &mut self.drop;
        let prev = d.prev.replace(now);
        // Chain settles an interrupted window for medals. A verifier
        // needs the whole window, so reject discontinuities before step.
        if prev.is_some_and(|p| landing::distance(p.position, pos) > TELEPORT) {
            return self.abort("teleport: moved during the drop");
        }
        // Until first contact only the tested strip can end the drop.
        // Check the whole batch for attribution when a launch is confirmed.
        let spots = if d.spots.is_empty() {
            std::slice::from_ref(&self.spot)
        } else {
            &d.spots
        };
        let event = d.chain.step(Some(&now), spots);
        if d.chain.armed() {
            if !d.launched() {
                if let Phase::After(p) = self.phase {
                    d.first = Some(p);
                }
                d.landing = Some(LandingResult::Through);
            }
            return self.finish_drop("through");
        }
        if let Phase::After(mut p) = self.phase {
            if !p.see(velocity[2]) {
                self.phase = Phase::After(p);
                return;
            }
            self.close_window(p, event, targets);
        } else if let Some(p) = prev
            && d.chain
                .physics()
                .iter()
                .any(|e| matches!(e, Physics::Touchdown { .. }))
        {
            self.phase = Phase::After(landing::Pending::new(
                p.word,
                p.position,
                p.velocity[2],
                tick,
                velocity[2],
            ));
            return;
        } else if let Phase::Fall(n) = self.phase {
            if n + 1 >= d.fall {
                return self.finish_drop("timeout");
            }
            self.phase = Phase::Fall(n + 1);
            if !d.launched() {
                let [x, y] = self.trial.drift;
                act.pad.walk = [x * d.drift_stick, y * d.drift_stick];
                // Match sim-bench's controlled approach. Release the
                // horizontal carry permanently on obstruction or contact.
                if let Some([cx, cy]) = self.carry
                    && velocity[2] <= -1.0
                    && (!r.airborne
                        || (velocity[0] - cx).hypot(velocity[1] - cy)
                            > sim_bench::drops::CARRY_TOLERANCE)
                {
                    self.carry = None;
                }
                act.carry = self.carry;
                act.word = d.word_for_fall(r.word);
                return;
            }
        }
        if !self.done() && !matches!(self.phase, Phase::Rise(_)) {
            if !self.drop.chain.live() {
                return self.finish_drop("grounded");
            }
            act.pad.walk = self.drop.steer(&now, ground);
        }
    }

    fn close_window(&mut self, p: landing::Pending, event: Option<Event>, targets: &[Target]) {
        let d = &mut self.drop;
        if !d.launched() {
            // Most trials miss. Keep those independent of the batch size.
            if matches!(event, Some(Event::Bounce { .. })) {
                d.spots.extend(targets.iter().map(|t| t.spot));
            }
            if d.spots.is_empty() {
                d.spots.push(self.spot);
            }
        }
        d.source = landing::landing_spot_falling(&d.spots, p.at, p.vz_before);
        if !d.launched() {
            d.first = Some(p);
            // classify() alone accepts any fast exit. A setup error, a
            // control or a nearby seam cannot prove this strip.
            if (d.prime == Prime::Set && !p.primed())
                || (d.prime == Prime::None && p.word_before != Some(0))
            {
                return self.abort("the seat did not have the requested pair word before contact");
            }
            let result = if !p.primed() {
                LandingResult::NotPrimed
            } else if landing::slot_miss(&self.spot, [p.at[0], p.at[1]]) > 0.0
                || d.source.is_none_or(|i| d.spots[i].edge != self.spot.edge)
            {
                LandingResult::Missed
            } else {
                landing::classify(&self.spot, p.word_before, p.at, -p.vz_before, p.launch)
            };
            d.landing = Some(result);
            if result != LandingResult::Bounce {
                return self.finish_drop(landing_name(result));
            }
        }
        let Some(Event::Bounce { chain, monster, .. }) = event else {
            return self.finish_drop(if p.primed() {
                "no_bounce"
            } else {
                "not_primed"
            });
        };
        if chain != d.launches.len() as u32 + 1 {
            return self.finish_drop("grounded");
        }
        d.launches.push(VerifyLaunch {
            tick: p.tick,
            at: p.at,
            speed: p.launch,
            monster,
        });
        if chain >= d.goal {
            if d.follow_rise {
                d.stop = Some("complete");
                self.phase = Phase::Rise(0);
                return;
            }
            return self.finish_drop("complete");
        }
        d.aim = None;
        self.phase = Phase::Fall(0);
    }
}
