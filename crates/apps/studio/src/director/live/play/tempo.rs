//! Reconsider the next safe intervention every live sample. A placement
//! receipt freezes the roster, so only a staged squad can change strength.
//! During combat a confirmed cache can open without moving anybody.
use super::{NativeActor, Pacing, Run, Sample, Shared, defenders, driver::Vitality, json};
use crate::director::live::watch::MAX_GAP;
use std::collections::VecDeque;

const LOW_TICKS: u64 = 60;
const BURST_TICKS: u64 = 360;
const COOLDOWN: u64 = 300;

#[derive(Default)]
pub(super) struct Tempo {
    pub(super) response: Pacing,
    last_tick: Option<u64>,
    low_since: Option<u64>,
    nearby: u16,
    losses: VecDeque<u64>,
    cool_until: u64,
}

impl Tempo {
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
        current.choose(false, clean, riding, explored)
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
        for (i, actor) in defenders.iter().enumerate() {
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
            // The revealed task stays stable on approach. Change only a
            // scheduled pass, never enable aircraft in a ground-only run.
            if self.director.is_some() && plan.design.environment.is_some() {
                super::air_request(request, plan, self.pacing, false);
            }
        }
        self.watch.event(tick, "pacing_changed");
        let mut state = shared.lock().unwrap();
        state.info["pacing"] = json!(self.pacing);
        state.info["current"] = json!(self.current);
        state.info["response"] = json!(response);
        state.record(
            json!({"kind":"pacing_changed","index":self.index,"tick":tick,
            "reason":reason,"response":response,"vitality":vitality,"staged":staged,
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

    fn roster(down: usize) -> Vec<NativeActor> {
        (0..=10)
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
            tempo.sample(&sample(330), vitality(1.), Some(&roster(9))),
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
            tempo.sample(&sample(tick), vitality(0.1), Some(&roster(9)));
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
