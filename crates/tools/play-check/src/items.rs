use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::{
    CheckResult, Group, Status,
    checks::{Checks, Fault, FaultKind, fault_result, player, player_index, point, verdict},
};

const WEAPONS: Group = Group::Weapons;
const GRENADES: Group = Group::Grenades;

pub(crate) fn weapons<E>(run: &mut Checks<'_, E>) -> Result<(), E> {
    let list = match run.call("world.query", json!({"kind":["weapon"],"limit":500})) {
        Ok(v) => v,
        Err(fault) => return run.fail(WEAPONS, "weapons", &fault),
    };
    let Some(weapons) = list["objects"].as_array().filter(|v| !v.is_empty()) else {
        return run.emit(CheckResult::new(
            WEAPONS,
            "weapons",
            Status::NotRun,
            "The game listed no loose weapons.",
        ));
    };
    if list["more"] == true {
        run.emit(CheckResult::new(
            WEAPONS,
            "weapons.coverage",
            Status::NotRun,
            "Only the first 500 loose weapons were listed.",
        ))?;
    }
    let tags: Vec<&str> = weapons.iter().filter_map(|w| w["tag"].as_str()).collect();
    let mut start = None;
    // The kinds fired already. Each copy is picked up, one is fired: firing
    // them all outlasts a match, which then starts over.
    let mut fired = BTreeSet::new();
    let mut copies = BTreeMap::new();
    for weapon in weapons {
        if !weapon["id"].as_str().is_some_and(|id| id.starts_with("weapon.")) {
            continue;
        }
        let name = weapon["tag_name"]
            .as_str()
            .or_else(|| weapon["tag"].as_str())
            .unwrap_or("weapon");
        let authored = weapon["placement"].as_u64().map(|n| format!("weapons:{n}"));
        let occurrence = copies.entry(name).or_insert(0_u32);
        *occurrence += 1;
        let key = authored
            .clone()
            .unwrap_or_else(|| format!("{name}.{occurrence}"));
        // A trial can end the player, who is waited for: a body lost once
        // is not the fault of every weapon after it.
        let (index, unit) = match living(run) {
            Ok(v) => v,
            Err(fault) => return run.fail(WEAPONS, &format!("weapons.{key}.player"), &fault),
        };
        if start.is_none() {
            start = player(run).ok().and_then(|p| point(&p["pos"]));
        }
        let own = weapon["tag"].as_str();
        let same = weapons
            .iter()
            .filter(|w| w["tag"].as_str() == own)
            .filter_map(|w| w["id"].as_str()?.strip_prefix("weapon."))
            .collect();
        let trial = Weapon {
            name,
            key,
            authored,
            pos: point(&weapon["pos"]),
            index,
            unit: &unit,
            start,
            same,
            other: tags.iter().copied().find(|t| Some(*t) != own),
            fires: !fired.contains(name),
            picked: Cell::new(false),
        };
        trial.check(run)?;
        if trial.picked.get() {
            fired.insert(name);
        }
    }
    Ok(())
}

struct Weapon<'a> {
    name: &'a str,
    key: String,
    authored: Option<String>,
    pos: Option<[f64; 3]>,
    index: u32,
    unit: &'a str,
    /// Where the player began, to fire from: a weapon can lie over a drop.
    start: Option<[f64; 3]>,
    /// The level's weapons of this kind: two often lie side by side, and
    /// either is a fair pick.
    same: Vec<&'a str>,
    /// Another weapon of the level, held while this one is picked up.
    other: Option<&'a str>,
    /// Whether to fire it once it is held.
    fires: bool,
    picked: Cell<bool>,
}

/// Where the player stands to pick a weapon up, from it: a wall or a ledge
/// is often on one side.
const BESIDE: [[f64; 2]; 4] = [[-0.3, 0.0], [0.3, 0.0], [0.0, -0.3], [0.0, 0.3]];

/// The ways a target is stood from where the player began.
const SIDES: [[f64; 2]; 4] = [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]];

/// How many damage reports a `probe.hit` answer holds.
fn damaged(answer: &Value) -> usize {
    answer["damage"].as_array().map_or(0, Vec::len)
}

/// How often a player between lives is asked for, thirty ticks apart.
const RESPAWN_ASKS: u32 = 20;

/// Player one's index and unit, waited for while it is between lives.
fn living<E>(run: &mut Checks<'_, E>) -> Result<(u32, String), Fault> {
    let mut asked = 0;
    loop {
        match player(run) {
            Ok(p) => {
                return player_index(&p)
                    .zip(p["unit"].as_str().map(str::to_owned))
                    .ok_or_else(|| Fault::new(FaultKind::Refused, "No live local unit was identified."));
            }
            Err(fault) if fault.kind != FaultKind::Refused || asked == RESPAWN_ASKS => return Err(fault),
            Err(_) => asked += 1,
        }
        run.wait_ticks(30)?;
    }
}

impl Weapon<'_> {
    fn emit<E>(&self, run: &mut Checks<'_, E>, row: CheckResult) -> Result<(), E> {
        run.emit(row.at(run.tick, self.pos, self.authored.clone()))
    }

    fn key(&self, action: &str) -> String {
        format!("weapons.{}.{action}", self.key)
    }

    fn check<E>(&self, run: &mut Checks<'_, E>) -> Result<(), E> {
        let key = self.key("pickup");
        let Some([x, y, z]) = self.pos else {
            return self.emit(
                run,
                CheckResult::new(
                    WEAPONS,
                    &key,
                    Status::NotRun,
                    format!("{} has no world position.", self.name),
                ),
            );
        };
        let pickup = (|| {
            // Of a weapon already carried only the ammunition is taken.
            if let Some(other) = self.other {
                run.call(
                    "sim.give",
                    json!({"player":format!("player.{}",self.index),"weapon":other}),
                )?;
            }
            for [dx, dy] in BESIDE {
                let at = [x + dx, y + dy, z];
                run.call(
                    "sim.state.set",
                    json!({"player":format!("player.{}",self.index),"pos":at,"facing":[-dx,-dy,0.0]}),
                )?;
                run.wait_ticks(5)?;
                run.call(
                    "input.pad",
                    json!({"player":0,"steps":[{"ticks":14,"buttons":["x"]}]}),
                )?;
                run.wait_ticks(20)?;
                let scan = run.call("sim.objects", json!({"kinds":["bipd"]}))?;
                let held = unit_row(&scan, self.unit).and_then(|u| u["unit"]["held"].as_str());
                if let Some(held) = held.map(|held| held.trim_start_matches("0x"))
                    && self.same.contains(&held)
                {
                    return Ok::<_, Fault>(Some(held.to_owned()));
                }
            }
            Ok(None)
        })();
        let _ = run.call("input.release", json!({"player":0}));
        let held = match pickup {
            Ok(held) => {
                let picked = held.is_some();
                self.emit(
                    run,
                    CheckResult::new(
                        WEAPONS,
                        key,
                        verdict(picked),
                        if picked {
                            format!("Player one picked up {}.", self.name)
                        } else {
                            format!(
                                "Player one did not pick up {} after pressing X beside it.",
                                self.name
                            )
                        },
                    ),
                )?;
                let Some(held) = held else {
                    return Ok(());
                };
                self.picked.set(true);
                held
            }
            Err(fault) => return self.emit(run, fault_result(WEAPONS, &key, &fault)),
        };
        if let Some(start) = self.start {
            let _ = run.call(
                "sim.state.set",
                json!({"player":format!("player.{}",self.index),"pos":start}),
            );
        }
        if !self.fires || self.name.contains(r"\melee\") {
            return Ok(());
        }
        run.wait_ticks(20).ok();
        let key = self.key("fire");
        let capture = run.call(
            "probe.weapon",
            json!({"player":self.index,"object":held,"ticks":60,
            "steps":[{"ticks":45,"rt":1.0},{"ticks":15}]}),
        );
        let capture = match capture {
            Ok(capture) => capture,
            Err(fault) => return self.emit(run, fault_result(WEAPONS, &key, &fault)),
        };
        let shots = capture["ticks"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|tick| tick["shots"].as_array().into_iter().flatten())
            .collect::<Vec<_>>();
        let count = shots.len();
        self.emit(
            run,
            CheckResult::new(
                WEAPONS,
                key,
                verdict(count > 0),
                format!("{} fired {count} barrel events over 60 ticks.", self.name),
            )
            .number("barrel_events", count as f64),
        )?;

        let key = self.key("reload");
        let remaining = capture["ticks"].as_array().and_then(|rows| rows.last());
        let loaded = remaining.and_then(|r| r["loaded"].as_i64()).unwrap_or(0);
        let reserve = remaining.and_then(|r| r["reserve"].as_i64()).unwrap_or(0);
        if reserve > 0 && loaded < capture["initial"]["loaded"].as_i64().unwrap_or(0) {
            let result = run.call(
                "probe.weapon",
                json!({"player":self.index,"object":held,"ticks":180,
                "steps":[{"ticks":10,"buttons":["x"]},{"ticks":170}]}),
            );
            let row = match result {
                Ok(reload) => {
                    let max = reload["ticks"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|row| row["loaded"].as_i64())
                        .max()
                        .unwrap_or(loaded);
                    CheckResult::new(
                        WEAPONS,
                        key,
                        verdict(max > loaded),
                        format!(
                            "{} had {loaded} rounds before reloading and reached {max} rounds.",
                            self.name
                        ),
                    )
                    .number("rounds_before", loaded as f64)
                    .number("rounds_after", max as f64)
                }
                Err(fault) => fault_result(WEAPONS, &key, &fault),
            };
            self.emit(run, row)?;
        } else {
            self.emit(
                run,
                CheckResult::new(
                    WEAPONS,
                    &key,
                    Status::NotRun,
                    format!(
                        "{} had no depleted magazine with reserve rounds.",
                        self.name
                    ),
                )
                .number("rounds_loaded", loaded as f64)
                .number("reserve", reserve as f64),
            )?;
        }
        let projectile = shots
            .iter()
            .flat_map(|shot| shot["projectiles"].as_array().into_iter().flatten())
            .find_map(|shot| shot["definition"].as_u64());
        self.hit(run, projectile, self.start.unwrap_or([x, y, z]))
    }

    fn hit<E>(
        &self,
        run: &mut Checks<'_, E>,
        projectile: Option<u64>,
        [x, y, z]: [f64; 3],
    ) -> Result<(), E> {
        let key = self.key("hit");
        let Some(projectile) = projectile else {
            return self.emit(
                run,
                CheckResult::new(
                    WEAPONS,
                    &key,
                    Status::NotRun,
                    format!(
                        "{} did not report a projectile definition for a controlled hit.",
                        self.name
                    ),
                ),
            );
        };
        let result = (|| {
            let tags = run.call("edit.tags", json!({"group":"vehi","limit":1}))?;
            let definition = tags["tags"][0]["tag"].as_str().ok_or_else(|| {
                Fault::new(
                    FaultKind::Unavailable,
                    "A loaded vehicle definition for the controlled target was unavailable.",
                )
            })?;
            // The open side is not known: a target can land in a wall.
            let mut answer = Err(Fault::new(FaultKind::Refused, "No side was tried."));
            for [dx, dy] in SIDES {
                let target_at = [x + dx * 2.5, y + dy * 2.5, z + 0.15];
                let spawned = run.call("sim.spawn", json!({"tag":definition,"pos":target_at}))?;
                let target = spawned["object"].as_str().ok_or_else(|| {
                    Fault::new(
                        FaultKind::Refused,
                        "The game gave no handle for the hit target.",
                    )
                })?;
                answer = run.call("probe.hit", json!({
                    "target":target.trim_start_matches("0x"),"projectile":format!("0x{projectile:08x}"),
                    "from":[x+dx*0.8,y+dy*0.8,z+0.5],"to":[target_at[0],target_at[1],target_at[2]+0.35],"ticks":45
                }));
                let _ = run.call(
                    "world.object.delete",
                    json!({"id":format!("vehicle.{}",target.trim_start_matches("0x"))}),
                );
                if answer.as_ref().is_ok_and(|a| damaged(a) > 0) {
                    break;
                }
            }
            answer
        })();
        let row = match result {
            Ok(answer) => {
                let hits = damaged(&answer);
                CheckResult::new(
                    WEAPONS,
                    key,
                    verdict(hits > 0),
                    format!(
                        "{} produced {hits} damage events on the controlled target.",
                        self.name
                    ),
                )
                .number("damage_events", hits as f64)
            }
            Err(fault) => fault_result(WEAPONS, &key, &fault),
        };
        self.emit(run, row)
    }
}

fn unit_row<'a>(scan: &'a Value, unit: &str) -> Option<&'a Value> {
    let id = format!("0x{}", unit.trim_start_matches("0x"));
    scan["objects"]
        .as_array()?
        .iter()
        .find(|row| row["id"] == id)
}

pub(crate) fn grenades<E>(run: &mut Checks<'_, E>) -> Result<(), E> {
    let key = "grenades.throw";
    let measured = (|| {
        let player = player(run)?;
        let index = player_index(&player)
            .ok_or_else(|| Fault::new(FaultKind::Refused, "Player one has no index."))?;
        let scan = run.call("sim.objects", json!({"kinds":["bipd"]}))?;
        let unit = player["unit"].as_str().unwrap_or("");
        let unit = unit_row(&scan, unit).ok_or_else(|| {
            Fault::new(
                FaultKind::Unavailable,
                "Player one's biped could not be read.",
            )
        })?;
        let weapon = unit["unit"]["held"].as_str().ok_or_else(|| {
            Fault::new(
                FaultKind::Unavailable,
                "The throw probe requires a held weapon.",
            )
        })?;
        let report = run.call(
            "probe.weapon",
            json!({"player":index,"object":weapon.trim_start_matches("0x"),"ticks":60,
            "steps":[{"ticks":9,"lt":1.0},{"ticks":51}]}),
        )?;
        Ok::<_, Fault>((report, point(&player["pos"])))
    })();
    let row = match measured {
        Ok((report, pos)) => {
            let count = |row: &Value| {
                row["grenades"]["counts"].as_array().map(|counts| {
                    counts
                        .iter()
                        .filter_map(Value::as_i64)
                        .filter(|n| *n >= 0)
                        .sum::<i64>()
                })
            };
            let initial = count(&report["initial"]);
            let final_count = report["ticks"]
                .as_array()
                .and_then(|v| v.last())
                .and_then(count);
            let row = match initial.zip(final_count) {
                Some((before, after)) if before > 0 => CheckResult::new(GRENADES, key, verdict(after < before),
                    format!("Player one had {before} grenades before the throw input and {after} afterwards."))
                    .number("before", before as f64).number("after", after as f64),
                _ => CheckResult::new(GRENADES, key, Status::NotRun, "The throw probe did not observe a grenade in the player's starting inventory."),
            };
            row.at(run.tick, pos, None)
        }
        Err(fault) => fault_result(GRENADES, key, &fault),
    };
    run.emit(row)?;
    run.emit(CheckResult::new(
        GRENADES,
        "grenades.damage",
        Status::NotRun,
        "Damage and coverage of each grenade type require a controlled grenade target.",
    ))
}
