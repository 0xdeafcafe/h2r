//! An optional cache belongs to the current destination. Publish the
//! shutter alone so the active squad keeps its original cleanup identity after the region changes.

use super::{GameLink, Pacing, Run, Sample, Shared, json};
use crate::director::expedition::publish::remove_web;
#[cfg(test)]
use agent_proto::hot::method::WORLD_REGION_SET;

impl Run {
    pub(super) fn explore(
        &mut self,
        link: &mut dyn GameLink,
        shared: &Shared,
        sample: &Sample,
    ) -> Result<(), String> {
        if !self.reward_room || sample.dead || !self.live() {
            return Ok(());
        }
        let (Some(room), Some([x, y, z])) = (&self.place.side_room, sample.pos) else {
            return Ok(());
        };
        let [dx, dy, floor] = room.door;
        let depth = dy.signum() * y;
        let exploring = self.discovery
            && !sample.in_vehicle
            && (x - dx).abs() <= 2.
            && (room.approach[1].abs()..=dy.abs()).contains(&depth)
            && (z - floor).abs() <= 1.;
        // A live award unlocks the route immediately, even away from the
        // door. The player can investigate the open room on their return.
        let reason = match self.tempo.response {
            Pacing::Reward | Pacing::Pressure => "reward",
            Pacing::Relief => "relief",
            Pacing::Hold if exploring => "discovery",
            Pacing::Hold => return Ok(()),
        };
        if !shared.lock().unwrap().active() {
            return Ok(());
        }

        // A tag or placement refusal can leave a reserved cache empty.
        // Only offer the reward once the host confirms its object.
        if !self.encounter["native"]["pickups"]
            .as_array()
            .is_some_and(|items| {
                items
                    .iter()
                    .any(|item| item["room"] == true && item["object"].is_u64())
            })
        {
            return Ok(());
        }

        // Even a lost acknowledgement may have removed the shutter. Never
        // replay the edit or replace the instance under a returning player.
        self.reward_room = false;
        self.place.report["side_room"]["release_attempted"] = json!(true);
        // Rebind collision indices while keeping the original roster generation.
        let receipt = remove_web(link, self.epoch, &room.shutter)?;
        let nonce = receipt["commit"].as_u64().ok_or("missing cache commit")?;
        let prior = self
            .ahead
            .as_ref()
            .and_then(|a| a.settled_commit)
            .unwrap_or(self.latest_commit);
        if nonce <= prior {
            return Err("stale cache commit".into());
        }
        self.latest_commit = nonce;
        if let Some(ahead) = self.ahead.as_mut() {
            ahead.settled_commit = Some(nonce);
        }
        if !receipt["live_instances"].is_u64() {
            return Err(format!("unconfirmed side room removal {}", room.shutter));
        }
        self.place.instances.retain(|i| i.id != room.shutter);
        self.place.report["side_room"]["open"] = json!(true);
        self.watch.event(sample.tick, "side_room_open");
        let mut state = shared.lock().unwrap();
        state.info["geometry"]["side_room"] = self.place.report["side_room"].clone();
        for field in ["at", "commit", "live_instances"] {
            state.info["counts"][field] = receipt[field].clone();
        }
        state.record(
            json!({"kind":"side_room_open","index":self.index,"tick":sample.tick,
            "player":sample.pos,"reason":reason,"released":room.shutter,"receipt":receipt}),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::{Config, State, place};
    use serde_json::Value;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Game {
        removals: usize,
        confirmed: bool,
    }

    impl GameLink for Game {
        fn has(&self, method: &str) -> bool {
            method == WORLD_REGION_SET
        }

        fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
            assert_eq!(method, WORLD_REGION_SET);
            assert_eq!(
                params,
                json!({"epoch":17,"remove_instances":["live.1.shutter:0"]})
            );
            self.removals += 1;
            Ok(
                json!({"removed_instances":usize::from(self.confirmed),"live_instances":148,"at":{"map_ticks":121},"commit":27}),
            )
        }
    }

    #[test]
    fn a_live_award_opens_a_stocked_room_before_the_player_finds_the_door() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            dir: dir.path().to_owned(),
            ..Default::default()
        };
        let shared = Arc::new(Mutex::new(State::new(&config).unwrap()));
        let mut run = Run::new(17, &config).unwrap();
        run.index = 1;
        run.place = place::build(1, &Default::default()).unwrap();
        run.reward_room = true;
        run.encounter = json!({"phase":"active","objective_complete":false,
            "native":{"pickups":[{"room":true,"object":null}]}});
        let mut link = Game {
            confirmed: true,
            ..Default::default()
        };
        let mut sample = Sample {
            tick: 120,
            pos: Some(run.place.side_room.as_ref().unwrap().approach),
            dead: false,
            in_vehicle: false,
        };
        // A reserved cache does not by itself entitle the player to the room.
        run.encounter["native"]["pickups"][0]["object"] = json!(53);
        run.explore(&mut link, &shared, &sample).unwrap();
        assert_eq!(link.removals, 0);
        sample.pos = Some(run.place.deck);
        run.tempo.response = Pacing::Reward;
        run.encounter["native"]["pickups"][0]["object"] = Value::Null;
        run.explore(&mut link, &shared, &sample).unwrap();
        assert_eq!(link.removals, 0);
        run.encounter["native"]["pickups"][0]["object"] = json!(53);
        run.explore(&mut link, &shared, &sample).unwrap();
        run.tempo.response = Pacing::Relief;
        run.explore(&mut link, &shared, &sample).unwrap();
        assert_eq!(link.removals, 1);
        assert_eq!(run.encounter["objective_complete"], false);
        assert_eq!(run.place.report["side_room"]["open"], true);
    }

    #[test]
    fn only_a_chosen_on_foot_discovery_releases_the_panel_once() {
        for (side, confirmed) in [(place::Side::North, true), (place::Side::South, false)] {
            let dir = tempfile::tempdir().unwrap();
            let config = Config {
                dir: dir.path().to_owned(),
                ..Default::default()
            };
            let shared = Arc::new(Mutex::new(State::new(&config).unwrap()));
            let mut run = Run::new(17, &config).unwrap();
            run.index = 1;
            run.place = place::build(
                1,
                &place::Design {
                    side,
                    ..Default::default()
                },
            )
            .unwrap();
            run.encounter = json!({"phase":"active","objective_complete":false});
            let gates = run.place.gate.clone();
            let before = run.place.instances.len();
            let [x, y, z] = run.place.side_room.as_ref().unwrap().approach;
            let sample = Sample {
                tick: 120,
                pos: Some([x, y, z]),
                dead: false,
                in_vehicle: false,
            };
            let mut link = Game {
                confirmed,
                ..Default::default()
            };
            run.explore(&mut link, &shared, &sample).unwrap();
            run.reward_room = true;
            run.discovery = true;
            run.explore(&mut link, &shared, &sample).unwrap();
            run.encounter["native"] = json!({"pickups":[{"room":true,"object":53}]});
            for other in [
                Sample {
                    dead: true,
                    ..sample
                },
                Sample {
                    in_vehicle: true,
                    ..sample
                },
                Sample {
                    pos: Some([x, -y, z]),
                    ..sample
                },
                Sample {
                    pos: Some([x, y, z + 3.]),
                    ..sample
                },
                Sample {
                    pos: Some([x, 0., z]),
                    ..sample
                },
            ] {
                run.explore(&mut link, &shared, &other).unwrap();
            }
            assert_eq!(link.removals, 0);
            assert_eq!(run.explore(&mut link, &shared, &sample).is_ok(), confirmed);
            run.explore(&mut link, &shared, &sample).unwrap();
            assert_eq!(link.removals, 1);
            assert_eq!(run.place.gate, gates);
            assert_eq!(run.encounter["objective_complete"], false);
            assert_eq!(run.place.instances.len(), before - usize::from(confirmed));
            let state = shared.lock().unwrap();
            assert_eq!(
                state.info["geometry"]["side_room"]["open"] == true,
                confirmed
            );
        }
    }
}
