use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::checks::{Checks, Fault, FaultKind, distance, fault_result, player, point, verdict};
use crate::{CheckResult, Game, Group::Vehicles as GROUP, MotionSample, Status};

/// `sim.unit.enter`'s words for a seat this level's player has no pose for.
const NO_POSE: &str = "has no pose for seat";
/// The game's words for a player who died and waits to come back.
const BETWEEN_LIVES: &str = "between lives";
/// Where the player stands to get in: the game seats no one from far away.
const BESIDE: [[f64; 2]; 4] = [[0.0, 1.3], [0.0, -1.3], [1.3, 0.0], [-1.3, 0.0]];

pub(crate) fn check<E>(run: &mut Checks<'_, E>) -> Result<(), E> {
    let player = match player(run) {
        Ok(v) => v,
        Err(fault) => return run.fail(GROUP, "vehicles.player", &fault),
    };
    let Some(player_id) = player["id"].as_str() else {
        return run.fail(
            GROUP,
            "vehicles.player",
            &Fault::new(FaultKind::Refused, "The game player had no ID."),
        );
    };
    let vehicles = match live_vehicles(run) {
        Ok(vehicles) => vehicles,
        Err(fault) => return run.fail(GROUP, "vehicles.placed", &fault),
    };
    let mut copies = BTreeMap::new();
    let mut present = BTreeSet::new();
    for vehicle in &vehicles {
        let Some(id) = vehicle["id"].as_str() else {
            continue;
        };
        if let Some(tag) = vehicle["tag"].as_str() {
            present.insert(normalise_tag(tag));
        }
        let name = vehicle["tag_name"]
            .as_str()
            .or_else(|| vehicle["tag"].as_str())
            .unwrap_or("vehicle");
        let thing = vehicle["placement"]
            .as_u64()
            .map(|n| format!("vehicles:{n}"));
        let count = copies.entry(name).or_insert(0_u32);
        *count += 1;
        let key = thing.clone().unwrap_or_else(|| format!("{name}.{count}"));
        Trial {
            id,
            stand: vehicle["mounted_on"].as_str().unwrap_or(id),
            name,
            key,
            position: vehicle["mounted_on"]
                .is_null()
                .then(|| point(&vehicle["pos"]))
                .flatten(),
            thing,
            player: player_id,
        }
        .check(run)?;
    }
    loaded_tags(run, &player, &present)
}

fn live_vehicles<E>(run: &mut Checks<'_, E>) -> Result<Vec<Value>, Fault> {
    let mut vehicles = Vec::new();
    loop {
        let reply = run.call(
            "world.query",
            json!({"kind":["vehicle"],"limit":100,"offset":vehicles.len()}),
        )?;
        let page = reply["objects"].as_array().ok_or_else(|| {
            Fault::new(FaultKind::Refused, "The game did not give a vehicle list.")
        })?;
        vehicles.extend(page.iter().cloned());
        if reply["more"] != true || page.is_empty() {
            return Ok(vehicles);
        }
    }
}

fn normalise_tag(tag: &str) -> String {
    tag.trim_start_matches("0x").to_ascii_lowercase()
}

fn loaded_tags<E>(
    run: &mut Checks<'_, E>,
    player: &Value,
    present: &BTreeSet<String>,
) -> Result<(), E> {
    let reply = match run.call("edit.tags", json!({"group":"vehi","limit":4096})) {
        Ok(reply) => reply,
        Err(fault) => return run.fail(GROUP, "vehicles.sandbox", &fault),
    };
    let Some(tags) = reply["tags"].as_array() else {
        return run.fail(
            GROUP,
            "vehicles.sandbox",
            &Fault::new(
                FaultKind::Refused,
                "The game did not give a loaded vehicle tag list.",
            ),
        );
    };
    let total = reply["total"].as_u64().unwrap_or(tags.len() as u64);
    if total > tags.len() as u64 {
        run.emit(CheckResult::new(
            GROUP,
            "vehicles.sandbox.coverage",
            Status::NotRun,
            format!(
                "The game returned {} of {total} loaded vehicle definitions.",
                tags.len()
            ),
        ))?;
    }
    if tags.is_empty() && present.is_empty() {
        return run.emit(CheckResult::new(
            GROUP,
            "vehicles",
            Status::NotRun,
            "The level had no live vehicles or loaded vehicle definitions.",
        ));
    }
    let near = point(&player["pos"]);
    let player_id = player["id"].as_str().unwrap_or("player.0");
    for tag in tags {
        let Some(datum) = tag["tag"].as_str() else {
            continue;
        };
        if present.contains(&normalise_tag(datum)) {
            continue;
        }
        let name = tag["name"].as_str().unwrap_or(datum);
        let id = format!("vehicles.tag.{name}.spawn");
        let Some(origin) = near else {
            run.emit(CheckResult::new(
                GROUP,
                id,
                Status::NotRun,
                format!("No player position was available to spawn {name}."),
            ))?;
            continue;
        };
        let Some(pos) = spawn_position(run, origin) else {
            run.emit(CheckResult::new(
                GROUP,
                id,
                Status::NotRun,
                format!("No level floor with room around it was found near the player to spawn {name}."),
            ))?;
            continue;
        };
        match run.call("sim.spawn", json!({"tag":datum,"pos":pos})) {
            Ok(v) => {
                let Some(handle) = v["object"].as_str() else {
                    run.emit(CheckResult::new(
                        GROUP,
                        id,
                        Status::Failed,
                        format!("The game returned no handle when spawning {name}."),
                    ))?;
                    continue;
                };
                let vehicle = format!("vehicle.{}", normalise_tag(handle));
                // It falls the last of the way to the floor.
                let _ = run.wait_ticks(45);
                Trial {
                    id: &vehicle,
                    stand: &vehicle,
                    name,
                    key: format!("tag.{name}"),
                    position: Some(pos),
                    thing: None,
                    player: player_id,
                }
                .check(run)?;
                if let Err(fault) = run.call("world.object.delete", json!({"id":vehicle})) {
                    run.fail(GROUP, &format!("vehicles.tag.{name}.cleanup"), &fault)?;
                    break;
                }
            }
            Err(fault) => {
                run.emit(fault_result(GROUP, &id, &fault).at(run.tick, Some(pos), None))?
            }
        }
    }
    Ok(())
}

/// A floor's point under `start` when it is nearly level.
fn level_floor<E>(run: &mut Checks<'_, E>, start: [f64; 3]) -> Option<[f64; 3]> {
    let hit = trace(run, start, [0.0, 0.0, -2.5])?;
    let level = hit["plane"][2].as_f64().is_some_and(|normal| normal >= 0.95);
    level.then(|| point(&hit["position"])).flatten()
}

fn trace<E>(run: &mut Checks<'_, E>, start: [f64; 3], delta: [f64; 3]) -> Option<Value> {
    run.call("collision.trace", json!({"start":start,"delta":delta,"flags":13})).ok()
}

/// Level ground near the player with room for a vehicle: the floor holds one
/// height as far as a tank reaches, and nothing stands within that.
fn spawn_position<E>(run: &mut Checks<'_, E>, [x, y, z]: [f64; 3]) -> Option<[f64; 3]> {
    const REACH: f64 = 1.6;
    const AROUND: [[f64; 2]; 4] = [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]];
    for ring in [3.0, 4.5, 6.0, 8.0] {
        for turn in 0..8 {
            let (dy, dx) = (f64::from(turn) * std::f64::consts::FRAC_PI_4).sin_cos();
            let Some([cx, cy, floor]) = level_floor(run, [x + dx * ring, y + dy * ring, z + 1.0]) else {
                continue;
            };
            let roomy = AROUND.iter().all(|[ax, ay]| {
                let out = [ax * REACH, ay * REACH, 0.0];
                let clear = trace(run, [cx, cy, floor + 0.7], out)
                    .is_some_and(|hit| hit["fraction"].as_f64().is_some_and(|f| f >= 1.0));
                clear
                    && level_floor(run, [cx + out[0], cy + out[1], floor + 0.7])
                        .is_some_and(|[_, _, edge]| (edge - floor).abs() < 0.15)
            });
            if roomy {
                return Some([cx, cy, floor + 0.5]);
            }
        }
    }
    None
}

struct Trial<'a> {
    id: &'a str,
    /// The vehicle the player stands beside: the one a turret is on.
    stand: &'a str,
    name: &'a str,
    key: String,
    position: Option<[f64; 3]>,
    thing: Option<String>,
    player: &'a str,
}

impl Trial<'_> {
    fn emit<E>(&self, run: &mut Checks<'_, E>, mut row: CheckResult) -> Result<(), E> {
        row.subject = Some(self.name.to_owned());
        run.emit(row.at(run.tick, self.position, self.thing.clone()))
    }

    fn key(&self, check: &str) -> String {
        format!("vehicles.{}.{check}", self.key)
    }

    fn check<E>(&self, run: &mut Checks<'_, E>) -> Result<(), E> {
        let key = self.key("seats");
        let roster = match run.call("sim.vehicle.seats", json!({"vehicle":self.id})) {
            Ok(v) => v,
            Err(fault) => return self.emit(run, fault_result(GROUP, &key, &fault)),
        };
        let mobility = roster["mobility"].as_str();
        let stationary = mobility == Some("stationary");
        if !stationary && self.position.is_some() {
            self.idle(run)?;
        }
        let Some(seats) = roster["seats"].as_array().filter(|seats| !seats.is_empty()) else {
            return self.emit(
                run,
                CheckResult::new(
                    GROUP,
                    key,
                    Status::NotRun,
                    format!("{} has no seat reported by the game.", self.name),
                ),
            );
        };
        for seat in seats {
            let Some(index) = seat["index"].as_u64() else {
                continue;
            };
            if !self.enter(run, seat, index, stationary)? {
                continue;
            }
            if seat["role"] == "driver" && !stationary {
                self.drive(run, index, mobility == Some("flying"))?;
            }
            if !self.exit(run, index, stationary)? {
                break;
            }
        }
        if stationary {
            self.emit(
                run,
                CheckResult::new(
                    GROUP,
                    self.key("drive"),
                    Status::NotRun,
                    format!(
                        "{} is a stationary turret and has no driving trial.",
                        self.name
                    ),
                ),
            )?;
        }
        Ok(())
    }

    fn idle<E>(&self, run: &mut Checks<'_, E>) -> Result<(), E> {
        let key = self.key("idle");
        let result = sample(run, self.id).and_then(|before| {
            run.wait_ticks(30)?;
            let after = sample(run, self.id)?;
            Ok((before, after))
        });
        let row = match result {
            Ok((before, after)) => {
                let drift = distance(before.position, after.position);
                let up = after.up[2];
                let row = CheckResult::new(GROUP, &key, verdict(drift <= 0.6 && up > 0.0),
                    format!("{} drifted {drift:.3} world units and its up vector ended at {up:.2} Z over 30 idle ticks. Limits are 0.60 units and positive up Z.", self.name))
                    .expecting("Drift no more than 0.60 units and stay upright at rest.")
                    .with_motion([before.motion(), after.motion()].into_iter().flatten())
                    .number("drift", drift).number("height_change", after.position[2] - before.position[2]).number("up_z", up);
                observed(row, run.physics, after.mover, false)
            }
            Err(fault) => fault_result(GROUP, &key, &fault),
        };
        self.emit(run, row)
    }

    fn enter<E>(
        &self,
        run: &mut Checks<'_, E>,
        seat: &Value,
        index: u64,
        stationary: bool,
    ) -> Result<bool, E> {
        let label = seat["label"].as_str().filter(|name| !name.is_empty());
        let mut params = json!({"unit":self.player,"vehicle":self.id});
        let key = self.key(&format!("seat.{index}.enter"));
        let closed = if seat["role"] == "boarding" {
            Some("boards another seat's rider, and no one rides there")
        } else if seat["players"] == false {
            Some("is closed to players")
        } else {
            None
        };
        if let Some(why) = closed {
            self.emit(
                run,
                CheckResult::new(
                    GROUP,
                    key,
                    Status::NotRun,
                    format!("{} seat {index} {why}.", self.name),
                ),
            )?;
            return Ok(false);
        }
        if let Some(label) = label {
            params["seat"] = json!(label);
        } else if index != 0 {
            self.emit(
                run,
                CheckResult::new(
                    GROUP,
                    key,
                    Status::NotRun,
                    format!("{} seat {index} did not have a usable label.", self.name),
                ),
            )?;
            return Ok(false);
        }
        let result = self.get_in(run, &params).and_then(|entered| {
            let unit = entered["unit"].as_str().unwrap_or("");
            let raw = format!("0x{}", normalise_tag(unit));
            let sim = run.call("sim.objects", json!({"kinds":["bipd"]}))?;
            let got = sim["objects"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|row| row["id"] == raw);
            let parent = self.id.strip_prefix("vehicle.").map(|id| format!("0x{id}"));
            Ok(got.is_some_and(|row| {
                row["parent"].as_str() == parent.as_deref()
                    && row["unit"]["seat"].as_u64() == Some(index)
            }))
        });
        let entered = matches!(result, Ok(true));
        let row = match result {
            Ok(true) => CheckResult::new(
                GROUP,
                key,
                Status::Passed,
                format!("Player one entered {} seat {index}.", self.name),
            ),
            Ok(false) => CheckResult::new(
                GROUP,
                key,
                Status::Failed,
                format!(
                    "The game did not show player one in {} seat {index}.",
                    self.name
                ),
            ),
            Err(fault) => {
                let mut row = fault_result(GROUP, &key, &fault);
                // A level's disc keeps only the poses its own vehicles use.
                if fault.message.contains(NO_POSE) {
                    row.status = Status::NotRun;
                } else if fault.kind == FaultKind::Unavailable {
                    row.status = Status::Failed;
                }
                row
            }
        };
        let mover = if stationary {
            None
        } else {
            read_mover(run, self.id).ok().flatten()
        };
        self.emit(run, observed(row, run.physics, mover, false))?;
        if !entered {
            // A mismatched seat may still hold the unit.
            let p = run.call("world.object", json!({"id":self.player})).ok();
            if p.as_ref().and_then(|p| p["object"]["vehicle"].as_str()) == Some(self.id) {
                self.exit(run, index, stationary)?;
            }
        }
        Ok(entered)
    }

    /// `sim.unit.enter` from each side in turn, until one seats the player.
    fn get_in<E>(&self, run: &mut Checks<'_, E>, params: &Value) -> Result<Value, Fault> {
        let mut last = None;
        for [dx, dy] in BESIDE {
            let [x, y, z] = sample(run, self.stand)?.position;
            let to = json!({"player":self.player,"pos":[x + dx, y + dy, z + 0.3]});
            let mut stood = run.call("sim.state.set", to.clone());
            if stood.as_ref().is_err_and(|fault| fault.message.contains(BETWEEN_LIVES)) {
                run.wait_ticks(240)?;
                stood = run.call("sim.state.set", to);
            }
            let entered = stood
                .and_then(|_| run.wait_ticks(15))
                .and_then(|_| run.call("sim.unit.enter", params.clone()));
            match entered {
                Err(fault) if !fault.message.contains(NO_POSE) => last = Some(fault),
                done => return done,
            }
        }
        Err(last.expect("every side was tried"))
    }

    fn exit<E>(&self, run: &mut Checks<'_, E>, index: u64, stationary: bool) -> Result<bool, E> {
        let key = self.key(&format!("seat.{index}.exit"));
        let got = run
            .call("sim.vehicle.unload", json!({"vehicle":self.id}))
            .and_then(|_| self.out(run));
        let row = match got {
            Ok(p) => {
                let out = p["object"]["unit"].is_string() && !p["object"]["vehicle"].is_string();
                CheckResult::new(
                    GROUP,
                    key,
                    verdict(out),
                    if out {
                        format!("Player one got out of {} seat {index}.", self.name)
                    } else {
                        format!(
                            "Player one was still seated or had no living unit after unloading {} seat {index}.",
                            self.name
                        )
                    },
                )
            }
            Err(fault) => fault_result(GROUP, &key, &fault),
        };
        let left = row.status == Status::Passed;
        let mover = if stationary {
            None
        } else {
            read_mover(run, self.id).ok().flatten()
        };
        self.emit(run, observed(row, run.physics, mover, false))?;
        Ok(left)
    }

    /// The player once they are out: climbing down from a tank takes about
    /// sixty ticks.
    fn out<E>(&self, run: &mut Checks<'_, E>) -> Result<Value, Fault> {
        let mut tries = 0;
        loop {
            run.wait_ticks(30)?;
            let player = run.call("world.object", json!({"id":self.player}))?;
            tries += 1;
            if tries == 5 || !player["object"]["vehicle"].is_string() {
                return Ok(player);
            }
        }
    }

    fn drive<E>(&self, run: &mut Checks<'_, E>, index: u64, flying: bool) -> Result<(), E> {
        let mut before = sample(run, self.id);
        let mut stages = vec![
            ("forward", json!({"left":[0.0,1.0]}), 35),
            ("turn", json!({"left":[0.55,0.8],"right":[0.65,0.0]}), 30),
        ];
        if flying {
            stages.push((
                "fly",
                json!({"left":[0.0,1.0],"right":[0.0,0.65]}),
                90,
            ));
        }
        stages.push(("stop", json!({}), if flying { 90 } else { 45 }));
        for (stage, step, ticks) in stages {
            let key = self.key(&format!("seat.{index}.{stage}"));
            let mut after = if before.is_ok() {
                pad(run, step, ticks).and_then(|_| sample(run, self.id))
            } else {
                Err(Fault::new(
                    FaultKind::Unavailable,
                    format!("{} has no readable starting state for {stage}.", self.name),
                ))
            };
            // Nose against a wall it can't turn: it backs away and turns.
            if stage == "turn"
                && let (Ok(from), Ok(to)) = (&before, &after)
                && self.measure(&key, stage, from, to).status == Status::Failed
            {
                let back = json!({"left":[0.55,-0.8],"right":[0.65,0.0]});
                after = pad(run, back, 45).and_then(|_| sample(run, self.id));
            }
            let row = match (&before, &after) {
                (Ok(before), Ok(after)) => {
                    let row = self.measure(&key, stage, before, after);
                    observed(row, run.physics, after.mover, true)
                }
                (Err(fault), _) | (_, Err(fault)) => fault_result(GROUP, &key, fault),
            };
            self.emit(run, row)?;
            before = after;
        }
        let _ = run.call("input.release", json!({"player":0}));
        Ok(())
    }

    fn measure(&self, key: &str, stage: &str, before: &Sample, after: &Sample) -> CheckResult {
        let moved = distance(before.position, after.position);
        let before_yaw = before.forward[1].atan2(before.forward[0]);
        let after_yaw = after.forward[1].atan2(after.forward[0]);
        let angle = after_yaw - before_yaw;
        let yaw = angle.sin().atan2(angle.cos()).abs().to_degrees();
        let old_speed = velocity(before.velocity);
        let new_speed = velocity(after.velocity);
        let height = after.position[2] - before.position[2];
        let forward = (after.position[0] - before.position[0]) * before.forward[0]
            + (after.position[1] - before.position[1]) * before.forward[1];
        let (ok, message) = match stage {
            "forward" => (
                forward >= 0.35,
                format!(
                    "{} moved {forward:.2} world units forward. The minimum is 0.35.",
                    self.name
                ),
            ),
            "turn" => (
                yaw >= 4.0,
                format!("{} turned {yaw:.1} degrees. The minimum is 4.", self.name),
            ),
            "fly" => (
                height >= 0.35,
                format!(
                    "{} changed altitude by {height:.2} world units under flight control. The minimum climb is 0.35.",
                    self.name
                ),
            ),
            _ => (
                new_speed <= 0.35 || new_speed <= old_speed * 0.5,
                format!(
                    "{} slowed from {old_speed:.2} to {new_speed:.2} units per second. The limit is half speed or 0.35 units per second.",
                    self.name
                ),
            ),
        };
        let upright = after.up[2] > 0.0;
        let want = match stage {
            "forward" => "Move at least 0.35 units forward and stay upright.",
            "turn" => "Turn at least 4 degrees and stay upright.",
            "fly" => "Climb at least 0.35 units and stay upright.",
            _ => "Slow to half the starting speed or 0.35 units a second and stay upright.",
        };
        CheckResult::new(
            GROUP,
            key,
            verdict(ok && upright),
            format!("{message} Up Z was {:.2}.", after.up[2]),
        )
        .expecting(want)
        .with_motion([before.motion(), after.motion()].into_iter().flatten())
        .number("distance", moved)
        .number("forward_distance", forward)
        .number("turn_degrees", yaw)
        .number("height_change", height)
        .number("speed_before", old_speed)
        .number("speed_after", new_speed)
        .number("up_z", after.up[2])
    }
}

/// A fresh identity from the vehicle update, rather than a global selection
/// or a persisted store left by an earlier update.
fn observed(
    mut row: CheckResult,
    expected: Option<Game>,
    mover: Option<(Game, u64)>,
    require: bool,
) -> CheckResult {
    if let Some((game, tick)) = mover {
        row.moved_by = Some(game);
        row.moved_tick = Some(tick);
        row.message.push_str(&format!(
            " The game recorded {} moving it on tick {tick}.",
            game.name()
        ));
        if expected.is_some_and(|want| want != game) {
            row.status = Status::Failed;
        }
    } else {
        row.message
            .push_str(" No vehicle movement step was observed on the sampled tick.");
        if require {
            row.status = Status::Failed;
        }
    }
    row
}

fn pad<E>(run: &mut Checks<'_, E>, mut step: Value, ticks: u64) -> Result<(), Fault> {
    let reply = run.call("session.status", json!({}))?;
    let tick = reply["at"]["tick"].as_u64().ok_or_else(|| {
        Fault::new(
            FaultKind::Refused,
            "The game did not report a tick for the driving pad.",
        )
    })?;
    let start = tick + 10;
    step["ticks"] = json!(ticks + 2);
    let response = run.call(
        "input.pad",
        json!({"player":0,"at_tick":start,"steps":[step]}),
    )?;
    if response["open"] == false {
        return Err(Fault::new(
            FaultKind::Refused,
            "The game did not open player one's controller.",
        ));
    }
    run.call(
        "session.wait",
        json!({"until":{"tick":start+ticks},"timeout_ms":10000}),
    )?;
    Ok(())
}

struct Sample {
    tick: Option<u64>,
    position: [f64; 3],
    forward: [f64; 3],
    up: [f64; 3],
    velocity: [f64; 3],
    mover: Option<(Game, u64)>,
}

impl Sample {
    fn motion(&self) -> Option<MotionSample> {
        Some(MotionSample { tick: self.tick?, position: self.position, speed: Some(velocity(self.velocity)) })
    }
}

fn read_mover<E>(run: &mut Checks<'_, E>, id: &str) -> Result<Option<(Game, u64)>, Fault> {
    let report = run.call("world.object", json!({"id":id}))?;
    Ok(stamped_mover(&report))
}

fn stamped_mover(report: &Value) -> Option<(Game, u64)> {
    let drive = &report["object"]["drive"];
    let mover = Game::parse(drive["moved_by"].as_str()?)?;
    Some((mover, crate::checks::moved_now(&drive["moved_tick"], &report["at"]["tick"])?))
}

fn sample<E>(run: &mut Checks<'_, E>, id: &str) -> Result<Sample, Fault> {
    let mover = read_mover(run, id)?;
    let raw = id.strip_prefix("vehicle.").map(|id| format!("0x{id}"));
    let reply = run.call("sim.objects", json!({"kinds":["vehi"]}))?;
    let object = reply["objects"].as_array().and_then(|rows| {
        rows.iter()
            .find(|row| row["id"].as_str() == raw.as_deref() && raw.is_some())
    });
    let sample = object.and_then(|v| {
        Some(Sample {
            tick: reply["at"]["tick"].as_u64().or(run.tick),
            position: point(&v["position"])?,
            forward: point(&v["forward"])?,
            up: point(&v["up"])?,
            velocity: point(&v["velocity"])?,
            mover,
        })
    });
    sample.ok_or_else(|| {
        Fault::new(
            FaultKind::Refused,
            format!("{id} no longer has a readable transform and velocity."),
        )
    })
}

fn velocity(v: [f64; 3]) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_fallback_even_when_the_vehicle_moves() {
        let state =
            json!({"at":{"tick":42},"object":{"drive":{"moved_by":"halo2","moved_tick":42}}});
        let row = CheckResult::new(GROUP, "forward", Status::Passed, "The vehicle moved.");
        let verdict = observed(row, Some(Game::Halo1), stamped_mover(&state), true);
        assert_eq!(verdict.status, Status::Failed);
        assert_eq!(verdict.moved_by, Some(Game::Halo2));
        assert_eq!(verdict.moved_tick, Some(42));
    }

    #[test]
    fn an_old_update_does_not_count_as_running_the_step() {
        let state =
            json!({"at":{"tick":44},"object":{"drive":{"moved_by":"halo1","moved_tick":42}}});
        let row = CheckResult::new(GROUP, "forward", Status::Passed, "The vehicle moved.");
        assert_eq!(
            observed(row, Some(Game::Halo1), stamped_mover(&state), true).status,
            Status::Failed
        );
    }
}
