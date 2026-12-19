//! Falls Road is a solo expedition on a paired Incursion game. Studio owns
//! the run and samples game time. The game owns each atomic world edit.
pub(super) mod crossing;
mod journey;
mod layout;
mod road;
pub(super) use incursion_live::director::expedition::{driver, publish};

use super::obs::{ClientLink, GameLink};
use agent_proto::Endpoint;
use serde_json::{Value, json};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

pub fn check() -> Result<Value, String> {
    Ok(road::build()?.report)
}

#[derive(Default)]
struct State {
    stop: AtomicBool,
    report: Mutex<Value>,
}
impl State {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
    fn set(&self, report: Value) {
        *self.report.lock().unwrap_or_else(|e| e.into_inner()) = report;
    }
    fn observe(&self) -> Value {
        self.report
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

#[derive(Default)]
pub struct Handle {
    state: Arc<State>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Handle {
    pub fn start(&mut self, endpoint: Endpoint) -> Result<Value, String> {
        if self.worker.as_ref().is_some_and(|w| !w.is_finished()) {
            return Err("A Falls Road run is still active".to_owned());
        }
        let state = Arc::new(State::default());
        state.set(json!({"state":"building","patches":0,"instances":0}));
        let task = state.clone();
        let worker = thread::Builder::new()
            .name("falls-road".into())
            .spawn(move || {
                let result = road::build().and_then(|road| {
                    if task.stopped() {
                        return Ok(());
                    }
                    let mut link = ClientLink::connect(&endpoint)?;
                    drive(&mut link, &task, road)
                });
                let mut report = task.observe();
                if task.stopped() {
                    report["state"] = json!("stopped")
                } else if let Err(e) = result {
                    report["state"] = json!("failed");
                    report["error"] = json!(e);
                }
                task.set(report);
            })
            .map_err(|e| e.to_string())?;
        self.state = state;
        self.worker = Some(worker);
        Ok(self.status())
    }
    pub fn status(&self) -> Value {
        let Some(worker) = &self.worker else {
            return json!({"state":"idle","patches":0,"instances":0});
        };
        let mut report = self.state.observe();
        if worker.is_finished() && matches!(report["state"].as_str(), Some("building" | "driving"))
        {
            report["state"] = json!("failed");
            report["error"] = json!("The Falls Road worker exited unexpectedly");
        }
        report
    }
    pub fn stop(&self) -> Value {
        self.state.stop.store(true, Ordering::Release);
        self.status()
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        self.state.stop.store(true, Ordering::Release)
    }
}

fn drive(link: &mut dyn GameLink, state: &State, road: road::Road) -> Result<(), String> {
    let epoch = driver::epoch(link)?;
    let first = driver::sample(link, epoch, None)?;
    if first.dead
        || !first
            .pos
            .is_some_and(|[x, y, z]| x.abs() <= 6.5 && y.abs() <= 6.5 && (-1.0..4.0).contains(&z))
    {
        return Err("Start Falls Road with the player alive on the Incursion pad".to_owned());
    }
    if state.stopped() {
        return Ok(());
    }
    // A restart can only happen on the pad. Retire our previous course in
    // the same transaction as installing the new approach. Never tear down
    // ground under the driver when stopping or losing the connection.
    let later = &road.regions[1..];
    let patches = later
        .iter()
        .flat_map(|r| r.patches.iter().map(|p| p.id.clone()))
        .collect::<Vec<_>>();
    let objects = later
        .iter()
        .flat_map(|r| r.instances.iter().map(|i| i.id.clone()))
        .collect::<Vec<_>>();
    let first_region = &road.regions[0];
    publish::publish(
        link,
        epoch,
        &first_region.patches,
        &first_region.instances,
        &patches,
        &objects,
    )?;
    if state.stopped() {
        return Ok(());
    }
    let second = &road.regions[1];
    let mut counts = publish::publish(link, epoch, &second.patches, &second.instances, &[], &[])?;
    if state.stopped() {
        return Ok(());
    }
    driver::start(link, epoch)?;
    let mut journey = journey::Journey::default();
    let mut after = None;
    let mut respawn = false;
    while !state.stopped() {
        let sample = driver::sample(link, epoch, after)?;
        if state.stopped() {
            break;
        }
        after = Some(sample.tick);
        if respawn && !sample.dead && sample.pos.is_some() {
            driver::restore(link, epoch, journey.checkpoint())?;
            respawn = false;
            continue;
        }
        respawn |= sample.dead;
        let stage = journey.stage();
        journey.update(sample.tick, sample.pos, sample.in_vehicle, sample.dead);
        if journey.stage() > stage {
            let mut remove = road.regions[stage].gate.clone();
            if stage == 0 && journey.race_won() == Some(true) {
                remove.extend_from_slice(&road.chicane);
            }
            // The next region already exists behind a physical gate. Only
            // remove that gate, then prepare the region beyond the next one.
            counts = publish::publish(link, epoch, &[], &[], &[], &remove)?;
            if !state.stopped()
                && let Some(next) = road.regions.get(stage + 2)
            {
                counts = publish::publish(link, epoch, &next.patches, &next.instances, &[], &[])?;
            }
        }
        let report = journey.report();
        state.set(json!({"state":if journey.finished(){report["phase"].as_str().unwrap_or("failed")}else{"driving"},
            "epoch":epoch,"journey":report,"position":sample.pos,"in_vehicle":sample.in_vehicle,
            "patches":counts["live_patches"],"instances":counts["live_instances"]}));
        if journey.finished() {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};

    #[derive(Default)]
    struct Game {
        tick: u64,
        bytes: Vec<u8>,
        changes: Vec<Value>,
        fail_at: Option<usize>,
    }

    impl GameLink for Game {
        fn has(&self, _: &str) -> bool {
            true
        }

        fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
            Ok(match method {
                "edit.map" => {
                    json!({"epoch":7,"name":"incursion","session":{"kind":"local","writes":true},"at":{"phase":"gameplay"}})
                }
                "edit.stage.put" => {
                    self.bytes
                        .extend(STANDARD.decode(params["bytes"].as_str().unwrap()).unwrap());
                    json!({"stage":1,"len":self.bytes.len()})
                }
                "world.region.set" => {
                    assert_eq!(params, json!({"epoch":7,"stage":1}));
                    if self.fail_at == Some(self.changes.len()) {
                        return Err("occupied cell".into());
                    }
                    let v: Value = serde_json::from_slice(&self.bytes).unwrap();
                    self.bytes.clear();
                    self.changes.push(v);
                    json!({"live_patches":10,"live_instances":20})
                }
                "edit.tags" => {
                    json!({"tags":[{"name":r"objects\vehicles\warthog\warthog","tag":"0x0101"}]})
                }
                "sim.spawn" => json!({"object":"0001"}),
                "session.when" => {
                    self.tick = params["until"]["map_ticks"].as_u64().unwrap();
                    json!({})
                }
                "world.object" => json!({"object":{"kind":"player","id":"player.0","unit":"abcd"}}),
                "sim.objects" => {
                    let xy = [
                        [0, 0],
                        [54, -12],
                        [208, -8],
                        [256, 0],
                        [392, -2],
                        [512, 0],
                        [712, -4],
                        [768, -12],
                        [946, -40],
                        [1088, 0],
                        [1262, -4],
                    ];
                    let [x, y] = xy[(self.tick / 6) as usize];
                    json!({"at":{"map_ticks":self.tick},"objects":[{"id":"0xabcd","kind":"bipd","position":[x,y,2]}]})
                }
                _ => panic!("unexpected game call {method}"),
            })
        }
    }

    #[test]
    fn gate_only_opens_after_its_destination_exists() {
        let road = || road::Road {
            regions: (0..5)
                .map(|i| road::Region {
                    gate: vec![format!("gate{i}")],
                    ..Default::default()
                })
                .collect(),
            chicane: vec!["chicane".into()],
            report: Value::Null,
        };
        let state = State::default();
        let mut game = Game {
            fail_at: Some(1),
            ..Default::default()
        };
        assert_eq!(
            drive(&mut game, &state, road()).unwrap_err(),
            "occupied cell"
        );
        assert_eq!(game.changes.len(), 1);
        assert_eq!(game.changes[0]["remove_instances"], json!([]));
        let mut game = Game::default();
        drive(&mut game, &state, road()).unwrap();
        assert_eq!(state.observe()["state"], "extracted");
        assert_eq!(game.changes.len(), 9);
        assert_eq!(
            game.changes[2]["remove_instances"],
            json!(["gate0", "chicane"])
        );
        for (idx, gate) in [(4, "gate1"), (6, "gate2"), (8, "gate3")] {
            assert_eq!(game.changes[idx]["remove_instances"], json!([gate]));
        }
    }
}
