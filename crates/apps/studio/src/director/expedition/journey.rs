//! Solo Falls Road orders. The host supplies map ticks and confirms deaths.
//! A missing player sample is not evidence of a death. A banked outcome
//! never changes, even if the player returns to the same marker.

use serde::Serialize;
use serde_json::{Value, json};

const HZ: u64 = 30;
const RACE_TICKS: u64 = 30 * HZ;
const RETRIES: u8 = 2;
const START: [f32; 3] = [-4.5, 0.0, 1.0];

struct Place {
    id: &'static str,
    order: &'static str,
    // Mouth of the place, with one unit of clearance for a respawn.
    entry: [f32; 3],
    objective: [f32; 2],
    exit: [f32; 2],
    hold_seconds: u64,
}

// The exits are on the near side of the connectors. Leave enough road
// ahead to stop at a closed gate even if the next place is still forming.
const PLACES: [Place; 5] = [
    Place {
        id: "canyon",
        order: "BEAT THE DROP",
        entry: [54.0, -12.0, 6.4],
        objective: [208.0, -8.0],
        exit: [208.0, -8.0],
        hold_seconds: 0,
    },
    Place {
        id: "cliff_base",
        order: "FREE THE FREIGHT",
        entry: [256.0, 0.0, 8.0],
        objective: [364.0, 18.8],
        exit: [392.0, -2.0],
        hold_seconds: 20,
    },
    Place {
        id: "island",
        order: "LINK THE ISLANDS",
        entry: [512.0, 0.0, 5.0],
        objective: [662.0, 8.0],
        exit: [712.0, -4.0],
        hold_seconds: 15,
    },
    Place {
        id: "raised_coast",
        order: "BREAK THE BLOCKADE",
        entry: [768.0, -12.0, 5.0],
        objective: [944.0, -10.0],
        exit: [944.0, -10.0],
        hold_seconds: 0,
    },
    Place {
        id: "forest",
        order: "CARRY THE LIGHT",
        entry: [1088.0, 0.0, 9.0],
        objective: [1262.0, -4.0],
        exit: [1262.0, -4.0],
        hold_seconds: 0,
    },
];

#[derive(Clone, Debug, Serialize)]
struct Outcome {
    place: &'static str,
    result: &'static str,
    route: &'static str,
    elapsed_ticks: u64,
    in_vehicle: bool,
}

#[derive(Clone, Debug, Default)]
struct Attempt {
    entered: Option<u64>,
    holding: Option<u64>,
    activated: bool,
    route: Option<&'static str>,
}

#[derive(Clone, Debug, Default)]
pub struct Journey {
    outcomes: Vec<Outcome>,
    attempt: Attempt,
    last_tick: Option<u64>,
    deaths: u8,
    dead: bool,
    in_vehicle: bool,
}

impl Journey {
    pub fn stage(&self) -> usize {
        self.outcomes.len().min(PLACES.len() - 1)
    }

    pub fn checkpoint(&self) -> [f32; 3] {
        match self.stage() {
            0 => START,
            n => PLACES[n].entry,
        }
    }

    pub fn finished(&self) -> bool {
        self.deaths > RETRIES || self.outcomes.len() == PLACES.len()
    }

    pub fn outcome(&self, stage: usize) -> Option<&'static str> {
        self.outcomes.get(stage).map(|o| o.result)
    }

    pub fn race_won(&self) -> Option<bool> {
        self.outcome(0).map(|result| result == "won")
    }

    /// Accept at most one observation per game tick. A new map epoch needs
    /// a new Journey. Sample at least once every three seconds for holds.
    pub fn update(&mut self, tick: u64, pos: Option<[f32; 3]>, in_vehicle: bool, dead: bool) {
        if self.finished() || self.last_tick.is_some_and(|prev| tick <= prev) {
            return;
        }
        if self.last_tick.is_some_and(|prev| tick - prev > 3 * HZ) {
            self.attempt.holding = None;
        }
        self.last_tick = Some(tick);
        if dead {
            if !self.dead {
                self.deaths += 1;
                self.dead = true;
                self.in_vehicle = false;
                self.attempt = Attempt::default();
            }
            return;
        }
        let Some([x, y, z]) = pos.filter(|p| p.iter().all(|v| v.is_finite())) else {
            self.attempt.holding = None;
            return;
        };
        // Exclude a fall into the void or a camera well above the course.
        if !(-2.0..=40.0).contains(&z) {
            self.attempt.holding = None;
            return;
        }
        self.dead = false;
        self.in_vehicle = in_vehicle;
        let stage = self.stage();
        let place = &PLACES[stage];
        let a = &mut self.attempt;
        let Some(entered) = a.entered else {
            // The start of each road is wide enough to sample at speed.
            // Landing directly at an exit cannot advance an unseen place.
            let [ex, ey, _] = place.entry;
            if (-12.0..=40.0).contains(&(x - ex)) && (y - ey).abs() <= 18.0 {
                a.entered = Some(tick);
            }
            return;
        };

        let [ox, oy] = place.objective;
        if !a.activated && place.hold_seconds > 0 {
            let on_target = if stage == 1 {
                (x - ox).abs() <= 1.6 && (y - oy).abs() <= 1.2 && (6.0..=9.0).contains(&z)
            } else {
                // The pylon itself occupies the centre of the deck.
                (x - ox).hypot(y - oy) <= 3.0 && (10.0..=25.0).contains(&z)
            };
            if on_target && !in_vehicle {
                let start = *a.holding.get_or_insert(tick);
                a.activated = tick - start >= place.hold_seconds * HZ;
            } else {
                a.holding = None;
            }
        }

        // Record the chosen line before it rejoins. A missed observation
        // leaves the route unknown, without cancelling a legitimate finish.
        match stage {
            0 if (100.0..180.0).contains(&x) => {
                a.route = Some(if y > -10.0 { "rim" } else { "riverbed" });
            }
            3 if (880.0..944.0).contains(&x) => {
                a.route = Some(if y > -24.0 { "viaduct" } else { "flats" });
            }
            4 if (1150.0..1230.0).contains(&x) => {
                a.route = Some(if y > 0.0 { "high_trail" } else { "ford" });
            }
            _ => {}
        }

        let [ex, ey] = place.exit;
        let reached = match stage {
            0 => (204.0..=256.0).contains(&x) && (y - ey).abs() <= 10.0,
            1 | 2 => (ex - 4.0..=ex + 48.0).contains(&x) && (y - ey).abs() <= 14.0,
            3 => (944.0..=1000.0).contains(&x) && (-55.0..=-2.0).contains(&y),
            _ => (x - ex).abs() <= 2.0 && (y - ey).abs() <= 2.0 && (1.0..=5.0).contains(&z),
        };
        if !reached {
            return;
        }
        let elapsed_ticks = tick - entered;
        let route = a.route.unwrap_or("unknown");
        let (result, route) = match stage {
            0 => (
                if elapsed_ticks < RACE_TICKS {
                    "won"
                } else {
                    "lost"
                },
                route,
            ),
            1 if a.activated => ("freed", "high_deck"),
            1 => ("skipped", "haul_road"),
            2 if a.activated => ("linked", "beach"),
            2 => ("low_road", "low_road"),
            3 => {
                // After the slip roads rejoin, use the last known approach.
                let line = if x >= 964.0 && route != "unknown" {
                    route
                } else if y > -24.0 {
                    "viaduct"
                } else {
                    "flats"
                };
                (line, line)
            }
            _ => ("extracted", route),
        };
        self.outcomes.push(Outcome {
            place: place.id,
            result,
            route,
            elapsed_ticks,
            in_vehicle,
        });
        self.attempt = Attempt::default();
    }

    pub fn report(&self) -> Value {
        let stage = self.stage();
        let place = &PLACES[stage];
        let [x, y, _] = place.entry;
        let a = &self.attempt;
        let tick = self.last_tick.unwrap_or(0);
        let elapsed = a.entered.map_or(0, |start| tick - start);
        let held = if a.activated {
            place.hold_seconds * HZ
        } else {
            a.holding.map_or(0, |start| tick - start)
        };
        let phase = if self.deaths > RETRIES {
            "failed"
        } else if self.finished() {
            "extracted"
        } else if self.dead {
            "respawn"
        } else if a.entered.is_none() {
            "approach"
        } else {
            "active"
        };
        let target = if self.finished() {
            None
        } else if a.entered.is_none() {
            Some([x, y])
        } else if a.activated {
            Some(place.exit)
        } else {
            Some(place.objective)
        };
        json!({
            "stage": stage, "phase": phase, "place": place.id, "order": place.order,
            "tick": self.last_tick, "elapsed_ticks": elapsed, "route": a.route,
            "checkpoint": self.checkpoint(), "retries": RETRIES.saturating_sub(self.deaths),
            "result": self.outcomes.last().map(|o| o.result), "outcomes": self.outcomes,
            "race_won": self.race_won(),
            "race": (stage == 0).then(|| json!({
                "kind": "time_benchmark", "limit_ticks": RACE_TICKS,
                "remaining_ticks": RACE_TICKS.saturating_sub(elapsed)
            })),
            "hold": (place.hold_seconds > 0).then(|| json!({
                "required_ticks": place.hold_seconds * HZ, "held_ticks": held,
                "activated": a.activated, "on_foot": true, "optional": true
            })),
            "target": target,
            "targets": { "approach": [x, y], "objective": place.objective, "exit": place.exit },
            "next": PLACES.get(stage + 1).filter(|_| !self.finished()).map(|p| p.id),
            "beacon": if self.outcomes.len() == PLACES.len() { "banked" } else if self.dead {
                "checkpoint"
            } else if self.in_vehicle { "vehicle" } else { "on_foot" },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive(j: &mut Journey, tick: u64, pos: [f32; 3]) {
        j.update(tick, Some(pos), true, false);
    }

    fn enter(j: &mut Journey, tick: u64) {
        let entry = PLACES[j.stage()].entry;
        drive(j, tick, entry);
        assert_eq!(j.report()["phase"], "active");
    }

    #[test]
    fn orders_and_holds_match_the_map() {
        let map: Value = serde_json::from_str(include_str!(
            "../../../../../../content/incursion/maps/falls-road.json"
        ))
        .unwrap();
        for (index, place) in PLACES.iter().enumerate() {
            assert_eq!(map["run"]["places"][index], place.id);
            let order = &map["places"][index]["order"];
            assert_eq!(order["text"], place.order);
            if place.hold_seconds > 0 {
                assert!(
                    order["win"]
                        .as_str()
                        .unwrap()
                        .ends_with(&format!("{} s", place.hold_seconds))
                );
            }
        }
    }

    #[test]
    fn race_starts_at_the_approach_and_ties_lose() {
        for (duration, won) in [(RACE_TICKS - 1, true), (RACE_TICKS, false)] {
            let mut j = Journey::default();
            assert_eq!(j.report()["race"]["kind"], "time_benchmark");
            drive(&mut j, 1, [208.0, -8.0, 7.0]);
            drive(&mut j, 2, [54.0, -12.0, f32::NAN]);
            assert_eq!(j.report()["phase"], "approach");
            enter(&mut j, 500);
            drive(&mut j, 500, [208.0, -8.0, 7.0]);
            drive(&mut j, 499, [208.0, -8.0, 7.0]);
            assert_eq!(j.race_won(), None);
            drive(&mut j, 800, [130.0, -18.0, 3.0]);
            // A slow observation catches the car already braking at the cliff.
            drive(&mut j, 500 + duration, [227.0, -8.0, 7.0]);
            assert_eq!(j.race_won(), Some(won));
            assert_eq!(j.report()["outcomes"][0]["route"], "riverbed");
            assert_eq!(j.stage(), 1);
            assert_eq!(j.checkpoint(), PLACES[1].entry);
            drive(&mut j, 1500, [208.0, -8.0, 7.0]);
            drive(&mut j, 1600, [392.0, -2.0, 6.0]);
            assert_eq!(j.report()["outcomes"].as_array().unwrap().len(), 1);
        }
    }

    #[test]
    fn low_roads_and_on_foot_extraction_are_always_available() {
        let mut j = Journey::default();
        for (stage, exit) in [[208.0, -8.0, 7.0], [416.0, 0.0, 5.0], [736.0, -4.0, 4.0]]
            .into_iter()
            .enumerate()
        {
            let tick = stage as u64 * 2000;
            enter(&mut j, tick);
            drive(&mut j, tick + 1200, exit);
            assert_eq!(j.stage(), stage + 1);
        }
        assert_eq!(j.race_won(), Some(false));
        assert_eq!(j.outcome(1), Some("skipped"));
        assert_eq!(j.outcome(2), Some("low_road"));
        enter(&mut j, 6000);
        drive(&mut j, 6600, [920.0, -40.0, 1.0]);
        drive(&mut j, 6800, [970.0, -12.0, 9.0]);
        assert_eq!(j.outcome(3), Some("flats"));
        enter(&mut j, 8000);
        assert_eq!(j.report()["beacon"], "vehicle");
        j.update(8600, Some([1170.0, -4.0, 4.0]), false, false);
        assert_eq!(j.report()["beacon"], "on_foot");
        j.update(9100, Some([1262.0, -4.0, -8.0]), false, false);
        assert!(!j.finished());
        j.update(9200, Some([1262.0, -4.0, 2.2]), false, false);
        assert!(j.finished());
        assert_eq!(j.stage(), 4);
        let report = j.report();
        assert_eq!(report["phase"], "extracted");
        assert_eq!(report["beacon"], "banked");
        assert_eq!(report["outcomes"][4]["route"], "ford");
        assert!(report["target"].is_null());
        j.update(9300, None, false, true);
        assert_eq!(j.report(), report);
    }

    #[test]
    fn only_observed_uninterrupted_holds_on_foot_activate_the_decks() {
        let mut j = Journey::default();
        enter(&mut j, 0);
        drive(&mut j, 600, [208.0, -8.0, 7.0]);
        enter(&mut j, 800);
        let winch = Some([364.0, 18.8, 7.0]);
        for second in 0..=20 {
            j.update(1200 + second * HZ, winch, true, false);
        }
        assert_eq!(j.report()["hold"]["held_ticks"], 0);
        j.update(1900, winch, false, false);
        j.update(2500, winch, false, false);
        assert_eq!(j.report()["hold"]["held_ticks"], 0);
        j.update(2530, winch, false, false);
        assert_eq!(j.report()["hold"]["held_ticks"], HZ);
        j.update(2560, None, false, false);
        assert_eq!(j.report()["hold"]["held_ticks"], 0);
        for second in 0..=20 {
            j.update(2600 + second * HZ, winch, false, false);
            assert_eq!(j.report()["hold"]["activated"], second == 20);
        }
        j.update(3400, None, false, false);
        assert_eq!(j.report()["hold"]["held_ticks"], 600);
        drive(&mut j, 3600, [392.0, -2.0, 6.0]);
        assert_eq!(j.outcome(1), Some("freed"));
        enter(&mut j, 4000);
        for second in 0..=15 {
            j.update(4600 + second * HZ, Some([660.0, 8.0, 18.0]), false, false);
            assert_eq!(j.report()["hold"]["activated"], second == 15);
        }
        drive(&mut j, 5400, [712.0, -4.0, 5.0]);
        assert_eq!(j.outcome(2), Some("linked"));
        enter(&mut j, 5600);
        drive(&mut j, 6200, [944.0, -10.0, 8.0]);
        assert_eq!(j.outcome(3), Some("viaduct"));
        enter(&mut j, 6800);
        drive(&mut j, 7400, [1262.0, -4.0, 3.0]);
        assert_eq!(j.outcome(4), Some("extracted"));
        assert_eq!(j.report()["outcomes"][4]["in_vehicle"], true);
    }

    #[test]
    fn confirmed_death_rewinds_only_the_attempt_and_spends_one_retry() {
        let mut j = Journey::default();
        enter(&mut j, 1);
        drive(&mut j, 600, [208.0, -8.0, 7.0]);
        let checkpoint = j.checkpoint();
        enter(&mut j, 800);
        for second in 0..=20 {
            j.update(1200 + second * HZ, Some([364.0, 18.8, 7.0]), false, false);
        }
        assert_eq!(j.report()["hold"]["activated"], true);
        for tick in [1900, 1901, 1902] {
            j.update(tick, None, false, true);
        }
        j.update(1903, None, false, false);
        j.update(1904, None, false, true);
        assert_eq!(j.report()["phase"], "respawn");
        assert_eq!(j.report()["retries"], 1);
        assert_eq!(j.report()["hold"]["activated"], false);
        assert_eq!(j.race_won(), Some(true));
        assert_eq!(j.checkpoint(), checkpoint);
        enter(&mut j, 2000);
        j.update(2100, None, false, true);
        assert_eq!(j.report()["retries"], 0);
        assert!(!j.finished());
        enter(&mut j, 2200);
        j.update(2300, None, false, true);
        assert!(j.finished());
        assert_eq!(j.report()["phase"], "failed");
        assert_eq!(j.outcome(1), None);
    }
}
