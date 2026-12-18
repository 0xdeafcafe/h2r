//! Reconsider the next safe intervention every live sample. A placement
//! receipt freezes the roster, so only a staged squad can change strength.
//! During combat a confirmed cache can open without moving anybody.
use super::{NativeActor, Pacing, Run, Sample, Shared, defenders, driver::Vitality, json};
use crate::director::live::watch::MAX_GAP;
use agent_proto::hot::{ISLAND_HALF, ISLAND_V, SHOAL_Z};
use serde_json::Value;
use std::collections::VecDeque;

const LOW_TICKS: u64 = 60;
const BURST_TICKS: u64 = 360;
const COOLDOWN: u64 = 300;

// Keep the receipt index for comparing sightings across samples. The
// Marine is already split off, so the first defender is post one.
fn garrison(defenders: &[NativeActor]) -> impl Iterator<Item = (usize, &NativeActor)> {
    defenders.iter().enumerate().filter(move |(i, _)| {
        !agent_proto::hot::incursion_in_transit(defenders.len() as u8, i + 1)
    })
}

pub(super) fn clean_win(roster: &[NativeActor]) -> bool {
    roster.split_first().is_some_and(|(crew, defenders)| {
        crew.alive && !defenders.is_empty() && garrison(defenders).all(|(_, d)| !d.alive)
    })
}

// Only the offshore component of a published walk has these posts. The
// physical site can differ from the visit number on a return.
struct Crossing {
    west: [f32; 3],
    east: [f32; 3],
    previous: Option<(u64, [f32; 3])>,
    landed: bool,
}

impl Crossing {
    fn bound(walk: &Value) -> Option<Self> {
        let index = u8::try_from(walk["index"].as_u64()?).ok()?;
        let y = i32::try_from(walk["y"].as_i64()?).ok()?;
        let posts: [[f32; 3]; 4] = serde::Deserialize::deserialize(&walk["beach"]["posts"]).ok()?;
        if posts != pathfind::incursion::beach_posts(index, y).ok()? {
            return None;
        }
        let [west, east] = pathfind::incursion::beach_quads(index, y).ok()?;
        Some(Self {
            west: west[0],
            east: east[2],
            previous: None,
            landed: false,
        })
    }

    fn observe(&mut self, sample: &Sample) {
        let previous = self.previous.take();
        let Some(p @ [x, y, z]) = sample.pos.filter(|_| !sample.dead) else {
            return;
        };
        // Require continuous travel from open water onto the dry patrol
        // strip. Apply the same speed and gap limits as motion evidence.
        let continuous = previous.filter(|&(tick, [a, b, c])| {
            let dt = sample.tick.saturating_sub(tick);
            (1..=MAX_GAP).contains(&dt)
                && (x - a).hypot(y - b).hypot(z - c) <= dt as f32 * 1.5 + 0.5
        });
        // A vehicle can cross both edges between observations. Clip its
        // path to the dry strip, including the actual floor elevation.
        let [left, near, floor] = self.west;
        let [right, far, _] = self.east;
        if !self.landed
            && let Some((_, from)) = continuous
        {
            let planes = [
                [-1., 0., 0., -left],
                [1., 0., 0., right],
                [0., -1., 0., -near],
                [0., 1., 0., far],
                [0., 0., -1., 1.5 - floor],
                [0., 0., 1., floor + 1.5],
            ];
            self.landed = pathfind::incursion::intersects(&planes, from, p, 0., 0., 0.);
        }
        let v = y * near.signum();
        let aligned = (x - (left + right) * 0.5).abs() <= ISLAND_HALF;
        if self.landed {
            // Landing still counts for pacing after leaving. Recovery lasts
            // only for the uninterrupted life that made the crossing.
            if continuous.is_some() && aligned && (v - ISLAND_V).abs() <= ISLAND_HALF && z >= 0.5 {
                self.previous = Some((sample.tick, p));
            }
            return;
        }
        let at_sea = v <= ISLAND_V - 2. * ISLAND_HALF && (z - SHOAL_Z).abs() <= 1.5;
        if (at_sea || continuous.is_some())
            && aligned
            && (ISLAND_V - 4. * ISLAND_HALF..=ISLAND_V + ISLAND_HALF).contains(&v)
            && (SHOAL_Z - 1. ..=floor + 1.5).contains(&z)
        {
            self.previous = Some((sample.tick, p));
        }
    }
}

#[derive(Default)]
pub(super) struct Tempo {
    pub(super) response: Pacing,
    crossing: Option<Crossing>,
    last_tick: Option<u64>,
    low_since: Option<u64>,
    nearby: u16,
    losses: VecDeque<u64>,
    cool_until: u64,
}

impl Tempo {
    pub(super) fn for_walk(walk: &Value) -> Self {
        Self {
            crossing: Crossing::bound(walk),
            ..Self::default()
        }
    }

    pub(super) fn travel(&mut self, sample: &Sample) {
        if let Some(crossing) = &mut self.crossing {
            crossing.observe(sample);
        }
    }

    pub(super) fn landed(&self) -> bool {
        self.crossing.as_ref().is_some_and(|c| c.landed)
    }

    // Called at the first dead sample, before travel clears the last fix.
    pub(super) fn beach_return(&self, tick: u64) -> Option<[f32; 2]> {
        let c = self.crossing.as_ref()?;
        let (last, _) = c.previous?;
        (c.landed && (1..=MAX_GAP).contains(&tick.checked_sub(last)?))
            .then_some([(c.west[0] + c.east[0]) * 0.5, c.west[1].signum() * ISLAND_V])
    }

    pub(super) fn next(
        &self,
        current: Pacing,
        died: bool,
        clean: bool,
        riding: bool,
        explored: bool,
    ) -> Pacing {
        if died || self.response == Pacing::Relief {
            return Pacing::Relief;
        }
        if self.response == Pacing::Reward {
            return Pacing::Reward;
        }
        if self.response.pressure() && !current.pressure() && !explored {
            return Pacing::Pressure;
        }
        // A driver who took the optional crossing did not rush past the
        // site. Only the ordinary combat and exploration rules grant rewards.
        current.choose(false, clean, riding && !self.landed(), explored)
    }

    pub(super) fn interrupt(&mut self) {
        self.last_tick = None;
        self.low_since = None;
        self.nearby = 0;
        self.losses.clear();
    }

    fn sample(
        &mut self,
        sample: &Sample,
        vitality: Option<Vitality>,
        roster: Option<&[NativeActor]>,
    ) -> Option<&'static str> {
        if self.response == Pacing::Relief {
            return None;
        }
        let tick = sample.tick;
        if sample.dead {
            self.response = Pacing::Relief;
            return Some("death");
        }
        let (Some([x, y, z]), Some(v)) = (sample.pos, vitality) else {
            self.interrupt();
            return None;
        };
        if self
            .last_tick
            .is_some_and(|last| tick <= last || tick - last > MAX_GAP)
        {
            self.interrupt();
        }
        self.last_tick = Some(tick);
        // Distress always takes priority, including during a reward cooldown.
        if v.shield <= 0.2 {
            if tick - *self.low_since.get_or_insert(tick) >= LOW_TICKS {
                self.response = Pacing::Relief;
                return Some("low_shield");
            }
        } else {
            self.low_since = None;
        }
        let healthy = v.shield >= 0.6 && v.body >= 0.75;
        let Some((_, defenders)) =
            roster
                .and_then(|actors| actors.split_first())
                .filter(|(crew, _)| {
                    crew.alive && healthy && tick >= self.cool_until && !self.response.pressure()
                })
        else {
            self.nearby = 0;
            self.losses.clear();
            return None;
        };
        // Compare stable slot ordinals in two verified receipts. Neither a
        // dead Marine nor distant fighting counts. We cannot assign kills.
        let mut nearby = 0;
        for (i, actor) in garrison(defenders) {
            let slot = 1u16 << i;
            let [a, b, c] = actor.position;
            if actor.alive {
                if (a - x).hypot(b - y).hypot(c - z) <= 24. {
                    nearby |= slot;
                }
            } else if self.nearby & slot != 0 {
                self.losses.push_back(tick);
            }
        }
        self.nearby = nearby;
        self.losses.retain(|t| tick - t <= BURST_TICKS);
        if self.losses.len() < 3 {
            return None;
        }
        self.response = if self.response == Pacing::Reward {
            Pacing::Pressure
        } else {
            Pacing::Reward
        };
        self.cool_until = tick.saturating_add(COOLDOWN);
        self.interrupt();
        Some("nearby_defender_losses")
    }
}

impl Run {
    pub(super) fn adapt(&mut self, shared: &Shared, sample: &Sample, vitality: Option<Vitality>) {
        let staged = self.awaiting_crew.is_some();
        if !self.native || (!staged && self.native_encounter.is_none()) {
            return;
        }
        let tick = sample.tick;
        let current = self.encounter["at"]["map_ticks"]
            .as_u64()
            .is_some_and(|t| t.abs_diff(tick) <= MAX_GAP);
        if !staged && !current {
            self.tempo.interrupt();
            return;
        }
        let roster = self
            .native_encounter
            .as_ref()
            .and_then(|e| e.roster.as_deref());
        let Some(reason) = self.tempo.sample(sample, vitality, roster) else {
            return;
        };
        let response = self.tempo.response;
        // An unstarted placement has no actors to erase. Trim the checked
        // suffix and its expected landing receipt together, before Start.
        if let (Some((owned, request)), Some(plan)) = (&mut self.awaiting_crew, &mut self.current) {
            self.pacing = Pacing::Relief;
            plan.squad_size = defenders(plan.design.scale, self.pacing);
            owned.landings.truncate(usize::from(plan.squad_size) + 1);
            request["squad_size"] = json!(plan.squad_size);
            request.as_object_mut().unwrap().remove("convoy");
            request.as_object_mut().unwrap().remove("outpost");
            request.as_object_mut().unwrap().remove("carrier");
            // Relief never garrisons the island camp.
            request.as_object_mut().unwrap().remove("island_camp");
            // Protection needs the full coastal roster. The officer is
            // still present in the retained six and uses the same deck walk.
            if request["activity"] == "protect"
                && plan.squad_size < super::activities::PROTECT_DEFENDERS
            {
                request["activity"] = json!("officer");
            }
            // Change only a scheduled pass, never enable aircraft in a ground-only run.
            if self.director.is_some() && plan.design.environment.is_some() {
                super::air_request(request, plan, self.pacing, false);
            }
        }
        self.watch.event(tick, "pacing_changed");
        let mut state = shared.lock().unwrap();
        state.info["pacing"] = json!(self.pacing);
        state.info["current"] = json!(self.current);
        state.info["response"] = json!(response);
        if let Some((_, request)) = &self.awaiting_crew {
            state.info["activity"] = request["activity"].clone();
        }
        let activity = state.info["activity"].clone();
        state.record(
            json!({"kind":"pacing_changed","index":self.index,"tick":tick,
            "reason":reason,"response":response,"vitality":vitality,"staged":staged,"activity":activity,
            "squad_size":self.current.as_ref().map(|plan| plan.squad_size)}),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Config, NativeEncounter, NativeIdentity, NativeRole, Plan};
    use super::*;
    use crate::director::live::State;
    use std::sync::{Arc, Mutex};

    fn sample(tick: u64) -> Sample {
        Sample {
            tick,
            pos: Some([0.; 3]),
            in_vehicle: false,
            dead: false,
        }
    }

    fn vitality(shield: f32) -> Option<Vitality> {
        Some(Vitality { body: 1., shield })
    }

    fn island(y: i32) -> Value {
        let posts = pathfind::incursion::beach_posts(2, y).unwrap();
        json!({"index":2, "y":y, "beach":{"posts":posts}})
    }

    fn drive(side: f32) -> impl Iterator<Item = Sample> {
        (0..=24).map(move |step| {
            let v = 308. + 3. * step as f32;
            let grade = ((v - 352.) / 24.).clamp(0., 1.);
            Sample {
                tick: step * 6,
                pos: Some([608., side * v, SHOAL_Z + (2.5 - SHOAL_Z) * grade]),
                in_vehicle: true,
                dead: false,
            }
        })
    }

    #[test]
    fn beach_return_needs_a_recent_unbroken_life_on_the_same_island() {
        for y in [56i32, -56] {
            let side = y.signum() as f32;
            let crossed = || {
                let mut tempo = Tempo::for_walk(&island(y));
                for step in drive(side) {
                    tempo.travel(&step);
                }
                tempo
            };
            let mut tempo = crossed();
            let centre = Some([608., side * ISLAND_V]);
            assert_eq!(tempo.beach_return(145), centre);
            assert_eq!(tempo.beach_return(144 + MAX_GAP + 1), None);
            let mut step = Sample {
                pos: Some([612., side * 395., 11.]),
                ..sample(158)
            };
            tempo.travel(&step);
            assert_eq!(tempo.beach_return(160), centre);
            tempo.travel(&Sample {
                dead: true,
                ..sample(160)
            });
            step.tick = 165;
            tempo.travel(&step);
            assert_eq!(tempo.beach_return(166), None);
            for pos in [
                None,
                Some([608., side * 366., 0.]),
                Some([643., side * 380., 2.5]),
            ] {
                let mut tempo = crossed();
                tempo.travel(&Sample { pos, ..sample(170) });
                assert!(tempo.landed());
                assert_eq!(tempo.beach_return(171), None);
            }
            assert_eq!(Tempo::for_walk(&island(y)).beach_return(1), None);
        }
    }

    #[test]
    fn island_landing_prevents_rush_pressure_without_granting_a_reward() {
        for y in [56i32, -56] {
            let receipt = island(y);
            let mut tempo = Tempo::for_walk(&receipt);
            for step in drive(y.signum() as f32) {
                tempo.travel(&step);
            }
            assert!(tempo.landed());
            tempo.travel(&sample(600));
            let bypass = tempo.next(Pacing::Hold, false, false, true, false);
            assert_eq!(bypass, Pacing::Hold);
            assert!(!bypass.support());
            assert_eq!(tempo.response, Pacing::Hold);
            assert_eq!(
                tempo.next(Pacing::Hold, true, false, true, false),
                Pacing::Relief
            );
            for response in [Pacing::Reward, Pacing::Pressure, Pacing::Relief] {
                tempo.response = response;
                assert_eq!(
                    tempo.next(Pacing::Hold, false, false, true, false),
                    response
                );
            }
            // A new visit can reuse the same bound walk without its pacing.
            let again = Tempo::for_walk(&receipt);
            assert!(!again.landed());
            assert_eq!(
                again.next(Pacing::Hold, false, false, true, false),
                Pacing::Pressure
            );
        }
    }

    #[test]
    fn island_fast_crossing_requires_the_dry_strip_between_samples() {
        for y in [56i32, -56] {
            let side = y.signum() as f32;
            for (dx, z, expected) in [
                (0., 2.5, true),
                (5.49, 2.5, true),
                (-5.51, 2.5, false),
                (5.51, 2.5, false),
                (0., 0.99, false),
                (0., 4.01, false),
            ] {
                let mut tempo = Tempo::for_walk(&island(y));
                for mut step in drive(side).take(23) {
                    let p = step.pos.as_mut().unwrap();
                    p[0] += dx;
                    if step.tick == 132 {
                        p[2] = z;
                    }
                    tempo.travel(&step);
                }
                assert!(!tempo.landed());
                // Last observed at |y| = 374. The next sample is beyond
                // the entire strip (378.5 through 383) on either bank.
                tempo.travel(&Sample {
                    tick: 156,
                    pos: Some([608. + dx, side * 404., z]),
                    in_vehicle: true,
                    dead: false,
                });
                assert_eq!(tempo.landed(), expected, "bank {y}, offset {dx}, z {z}");
            }
        }
    }

    #[test]
    fn island_skips_teleports_and_unbound_shores_do_not_count() {
        fn rejected(receipt: &Value, samples: impl Iterator<Item = Sample>) {
            let mut tempo = Tempo::for_walk(receipt);
            for step in samples {
                tempo.travel(&step);
            }
            assert!(!tempo.landed());
            assert_eq!(
                tempo.next(Pacing::Hold, false, false, true, false),
                Pacing::Pressure
            );
        }
        for y in [56i32, -56] {
            let side = y.signum() as f32;
            let receipt = island(y);
            rejected(&island(-y), drive(side));
            rejected(&json!({"index":2,"y":y}), drive(side));
            rejected(
                &receipt,
                drive(side).map(|mut step| {
                    step.pos.as_mut().unwrap()[0] += 12.;
                    step
                }),
            );
            rejected(
                &receipt,
                drive(side).map(|s| Sample {
                    dead: s.tick == 90,
                    ..s
                }),
            );
            // Same two readings, first separated by a telemetry gap and
            // then by a single six-tick frame with an impossible jump.
            let gap = || drive(side).filter(|s| s.tick <= 24 || s.tick == 144);
            rejected(&receipt, gap());
            rejected(
                &receipt,
                gap().map(|s| Sample {
                    tick: s.tick.min(30),
                    ..s
                }),
            );
        }
    }

    fn roster(down: usize) -> Vec<NativeActor> {
        (0..=pathfind::incursion::MAX_DEFENDERS)
            .map(|i| NativeActor {
                id: NativeIdentity {
                    role: if i == 0 {
                        NativeRole::Crew
                    } else {
                        NativeRole::Defender
                    },
                    slot: i as u8,
                    squad: i as u16,
                    actor: i as u32,
                    unit: i as u32,
                    team: 0,
                    class_row: 0,
                    character: 0,
                    opposed_to_player: i != 0,
                },
                alive: i == 0 || i > down,
                position: [10., 0., 0.],
            })
            .collect()
    }

    #[test]
    fn passing_traffic_neither_blocks_a_clean_win_nor_earns_a_drop() {
        for count in 1..=pathfind::incursion::MAX_DEFENDERS {
            let mut actors = roster(0);
            actors.truncate(count + 1);
            let mut tempo = Tempo::default();
            tempo.sample(&sample(0), vitality(1.), Some(&actors));
            for (i, actor) in actors.iter_mut().enumerate().skip(1) {
                actor.alive = !(count >= 9 && matches!(i, 4 | 8 | 9));
            }
            assert!(!clean_win(&actors));
            assert_eq!(tempo.sample(&sample(6), vitality(1.), Some(&actors)), None);
            assert_eq!(tempo.response, Pacing::Hold);
            for actor in &mut actors[1..] {
                actor.alive = !actor.alive;
            }
            assert!(clean_win(&actors));
            actors[0].alive = false;
            assert!(!clean_win(&actors));
        }
        assert!(!clean_win(&[]));
        assert!(!clean_win(&roster(0)[..1]));
    }

    #[test]
    fn fresh_nearby_losses_unlock_once_then_can_press_after_cooldown() {
        let mut tempo = Tempo::default();
        for (tick, down) in [(0, 0), (6, 1), (12, 1), (18, 2)] {
            assert_eq!(
                tempo.sample(&sample(tick), vitality(1.), Some(&roster(down))),
                None
            );
        }
        assert_eq!(
            tempo.sample(&sample(24), vitality(1.), Some(&roster(3))),
            Some("nearby_defender_losses")
        );
        assert_eq!(tempo.response, Pacing::Reward);
        // A second group falls during the cooldown. It earns no credit later.
        assert_eq!(
            tempo.sample(&sample(30), vitality(1.), Some(&roster(6))),
            None
        );
        assert_eq!(
            tempo.sample(&sample(324), vitality(1.), Some(&roster(6))),
            None
        );
        assert_eq!(
            // Posts 7, 10 and 11. Posts 8 and 9 are in transit.
            tempo.sample(&sample(330), vitality(1.), Some(&roster(11))),
            Some("nearby_defender_losses")
        );
        assert_eq!(
            tempo.next(Pacing::Hold, false, true, false, false),
            Pacing::Pressure
        );
        assert_eq!(
            tempo.next(Pacing::Pressure, false, true, false, false),
            Pacing::Reward
        );
        assert_eq!(
            tempo.next(Pacing::Hold, true, true, false, false),
            Pacing::Relief
        );
        for tick in (336..=396).step_by(6) {
            tempo.sample(&sample(tick), vitality(0.1), Some(&roster(11)));
        }
        assert_eq!(
            tempo.next(Pacing::Hold, false, true, true, true),
            Pacing::Relief
        );
    }

    #[test]
    fn no_credit_for_missing_distant_or_interrupted_contact() {
        let mut tempo = Tempo::default();
        let healthy = vitality(1.);
        let mut distant = roster(0);
        for actor in &mut distant {
            actor.position = [100., 0., 0.];
        }
        tempo.sample(&sample(0), healthy, Some(&distant));
        tempo.sample(&sample(6), healthy, Some(&roster(3)));
        tempo.sample(&sample(12), None, Some(&roster(3)));
        tempo.sample(&sample(18), healthy, Some(&roster(6)));
        tempo.sample(&sample(100), healthy, Some(&roster(9)));
        assert_eq!(tempo.response, Pacing::Hold);
        let mut no_crew = roster(0);
        no_crew[0].alive = false;
        tempo.interrupt();
        tempo.sample(&sample(110), healthy, Some(&no_crew));
        no_crew[1..]
            .iter_mut()
            .for_each(|actor| actor.alive = false);
        tempo.sample(&sample(116), healthy, Some(&no_crew));
        assert_eq!(tempo.response, Pacing::Hold);
    }

    #[test]
    fn staged_protection_becomes_an_officer_on_recovery_before_start() {
        use super::super::{MAX_INDEX, MenuOptions, activities, place};
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            dir: dir.path().to_owned(),
            ..Default::default()
        };
        let shared = Arc::new(Mutex::new(State::new(&config).unwrap()));
        let mut run = Run::new(17, &config).unwrap();
        run.native = true;
        run.index = MAX_INDEX + 1;
        let mut plan = Plan::default();
        plan.design.environment = Some(place::Environment::Island);
        plan.design.scale = place::Scale::Wide;
        plan.design.shape = Some([128; 8]);
        plan.squad_size = defenders(plan.design.scale, Pacing::Hold);
        let task = activities::select(
            MenuOptions::default(),
            run.index,
            &mut plan,
            Pacing::Hold,
            true,
            false,
        );
        assert_eq!(task, Some("protect"));
        shared.lock().unwrap().info["activity"] = json!(task);
        run.awaiting_crew = Some((
            NativeEncounter {
                index: run.index,
                site: 2,
                commit: 11,
                generation: 7,
                landings: vec![[0.; 3]; usize::from(plan.squad_size) + 1],
                placement: None,
                roster: None,
            },
            json!({"activity":task,"squad_size":plan.squad_size,"sequence":plan.sequence,
                "objective":plan.objective,"native":{"site":2,"commit":11}}),
        ));
        run.current = Some(plan);
        let mut death = sample(600);
        death.dead = true;
        run.adapt(&shared, &death, None);
        let (owned, request) = run.awaiting_crew.unwrap();
        assert_eq!(owned.landings.len(), 7);
        assert_eq!(request["native"]["site"], 2);
        assert_eq!(request["squad_size"], 6);
        assert_eq!(request["sequence"], "single");
        assert_eq!(request["objective"], "deck");
        assert_eq!(request["activity"], "officer");
        assert_eq!(shared.lock().unwrap().info["activity"], "officer");
    }

    #[test]
    fn a_bad_approach_can_trim_only_an_unstarted_garrison() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            dir: dir.path().to_owned(),
            ..Default::default()
        };
        let shared = Arc::new(Mutex::new(State::new(&config).unwrap()));
        let mut run = Run::new(17, &config).unwrap();
        run.native = true;
        run.index = 1;
        run.current = Some(Plan {
            squad_size: 10,
            ..Default::default()
        });
        run.awaiting_crew = Some((
            NativeEncounter {
                index: 1,
                site: 1,
                commit: 11,
                generation: 7,
                landings: vec![[0.; 3]; 11],
                placement: None,
                roster: None,
            },
            json!({"squad_size":10,"convoy":[[408,0,4]],"flyover_role":"none","native":{"commit":11}}),
        ));
        for tick in [0, 30, 66, 96] {
            run.adapt(&shared, &sample(tick), vitality(0.1));
        }
        assert_eq!(run.awaiting_crew.as_ref().unwrap().1["squad_size"], 10);
        run.adapt(&shared, &sample(126), vitality(0.1));
        let (owned, request) = run.awaiting_crew.unwrap();
        assert_eq!(owned.landings.len(), 7);
        assert_eq!(request["native"]["commit"], 11);
        assert_eq!(request["flyover_role"], "none");
        assert!(request.get("flyover").is_none());
        assert_eq!(request["squad_size"], 6);
        assert!(request.get("convoy").is_none());
        assert_eq!(shared.lock().unwrap().info["current"]["squad_size"], 6);
    }
}
