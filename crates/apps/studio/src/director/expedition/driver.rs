//! Local solo player observations and recovery, through the paired game.
//! A seated biped's position is relative to its parent. Use the chassis
//! from the same object list for both position and observation time.

use crate::director::obs::GameLink;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

mod beach;
pub(in crate::director) use beach::{BEACH_PATHS, recover_beach};

const HOG: &str = r"objects\vehicles\warthog\warthog";
const PAD: [f32; 3] = [2.0, 0.0, 0.8];
const WAIT_TIMEOUT: &str = "session.when: timed out before the condition held";

#[derive(Debug)]
pub(in crate::director) struct Sample {
    pub tick: u64,
    pub pos: Option<[f32; 3]>,
    pub in_vehicle: bool,
    pub dead: bool,
}

#[derive(Clone, Copy, Debug, serde::Deserialize, serde::Serialize)]
pub(in crate::director) struct Vitality {
    pub body: f32,
    pub shield: f32,
}

pub(in crate::director) fn epoch(link: &mut dyn GameLink) -> Result<u64, String> {
    let map = link.call("edit.map", json!({}))?;
    let epoch = identity(&map)?;
    require_gameplay(&map)?;
    Ok(epoch)
}

fn require_gameplay(map: &Value) -> Result<(), String> {
    if map["at"]["phase"] != "gameplay" {
        return Err(format!(
            "Incursion needs gameplay, got {} at tick {} (epoch {})",
            map["at"]["phase"], map["at"]["map_ticks"], map["epoch"]
        ));
    }
    Ok(())
}

fn identity(map: &Value) -> Result<u64, String> {
    let name = map["name"]
        .as_str()
        .unwrap_or_default()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    if !(name.eq_ignore_ascii_case("incursion") || name.eq_ignore_ascii_case("incursion.map")) {
        return Err(format!(
            "Expected Incursion, got {} (epoch {})",
            map["name"], map["epoch"]
        ));
    }
    // The host attests that the only remote seats are local Phantom bots.
    let solo = (map["session"]["kind"] == "local"
        && map["incursion_local"] != false
        && map["session"]["peers"].as_u64().is_none_or(|n| n <= 1))
        || (map["session"]["kind"] == "mp_host" && map["incursion_local"] == true);
    if !solo || map["session"]["writes"] != true {
        return Err("Incursion needs a writable solo game".into());
    }
    map["epoch"]
        .as_u64()
        .ok_or_else(|| "edit.map returned no epoch".into())
}

fn check(link: &mut dyn GameLink, expected: u64) -> Result<(), String> {
    let map = check_identity(link, expected)?;
    if map["at"]["phase"] == "loading" {
        // A slow frame also reports loading. Only resume on a new tick
        // after checking the authoritative map, epoch and session again.
        let target = map_tick(&map)?.saturating_add(1);
        let deadline = Instant::now() + Duration::from_secs(5);
        return wait_until_playable(link, expected, target, || Instant::now() < deadline)?
            .then_some(())
            .ok_or_else(|| WAIT_TIMEOUT.into());
    }
    require_gameplay(&map)
}

fn map_tick(reply: &Value) -> Result<u64, String> {
    reply["at"]["map_ticks"]
        .as_u64()
        .ok_or_else(|| "Incursion reply has no map tick".into())
}

fn check_identity(link: &mut dyn GameLink, expected: u64) -> Result<Value, String> {
    let map = link.call("edit.map", json!({}))?;
    let current = identity(&map)?;
    if current != expected {
        return Err(format!(
            "Incursion changed epoch from {expected} to {current}"
        ));
    }
    Ok(map)
}

/// A region commits at a tick boundary, before its first rendered frame.
/// The agent reports a loading slice if that frame takes over 500 ms.
/// Wait through the next frame before starting a vehicle or encounter.
pub(in crate::director) fn after_publish(
    link: &mut dyn GameLink,
    expected: u64,
    receipt: &Value,
    active: impl Fn() -> bool,
) -> Result<bool, String> {
    // Anchor to the commit, not the beginning of each wait. Slow frames
    // may only advance the simulation one tick per wall-clock deadline.
    wait_until_playable(link, expected, map_tick(receipt)?.saturating_add(3), active)
}

fn wait_until_playable(
    link: &mut dyn GameLink,
    expected: u64,
    target: u64,
    active: impl Fn() -> bool,
) -> Result<bool, String> {
    while active() {
        let result = link.call(
            "session.when",
            json!({
                "until":{"map_ticks":target,"phase":"gameplay","paused":false},"timeout_ms":1500
            }),
        );
        if !active() {
            return Ok(false);
        }
        if let Err(e) = result
            && e != WAIT_TIMEOUT
        {
            return Err(e);
        }
        let map = check_identity(link, expected)?;
        if map["at"]["phase"] == "loading" || map["at"]["paused"] == true {
            continue;
        }
        require_gameplay(&map)?;
        if map_tick(&map)? >= target {
            return Ok(active());
        }
    }
    Ok(false)
}

fn handle(v: &Value) -> Option<&str> {
    let id = v
        .as_str()?
        .trim_start_matches("vehicle.")
        .trim_start_matches("0x");
    (!id.is_empty() && id != "ffffffff").then_some(id)
}

fn position(row: &Value) -> Option<[f32; 3]> {
    vector(&row["position"])
}

fn vector(value: &Value) -> Option<[f32; 3]> {
    let xyz = <[f32; 3]>::deserialize(value).ok()?;
    xyz.iter().all(|v| v.is_finite()).then_some(xyz)
}

fn rows(reply: &Value) -> Result<&[Value], String> {
    if reply["truncated"] == true {
        return Err("sim.objects returned an incomplete list of vehicles and players".into());
    }
    reply["objects"]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| "sim.objects returned no list".into())
}

fn observe(player: &Value, objects: &Value) -> Result<(Sample, Option<Vitality>), String> {
    let rows = rows(objects)?;
    let mut sample = Sample {
        tick: objects["at"]["map_ticks"]
            .as_u64()
            .ok_or("sim.objects returned no map tick")?,
        pos: None,
        in_vehicle: false,
        dead: false,
    };
    let player = &player["object"];
    if player["id"] != "player.0" || player["kind"] != "player" {
        return Err("world.object did not return player.0".into());
    }
    let Some(id) = handle(&player["unit"]) else {
        // The game's player record remains present between lives with its
        // unit cleared. An absent row in the later list alone proves nothing.
        sample.dead = player["unit"].is_null();
        return Ok((sample, None));
    };
    let Some(body) = rows
        .iter()
        .find(|o| o["kind"] == "bipd" && handle(&o["id"]) == Some(id))
    else {
        return Ok((sample, None));
    };
    if body["vitality"]["depleted"] == true {
        sample.dead = true;
        return Ok((sample, None));
    }
    // Prefer the later attachment state, including an explicit dismount.
    let parent = body.get("parent").unwrap_or(&player["vehicle"]);
    if let Some(vehicle) = handle(parent) {
        sample.in_vehicle = true;
        sample.pos = rows
            .iter()
            .find(|o| {
                o["kind"] == "vehi" && handle(&o["id"]) == Some(vehicle) && o["parent"].is_null()
            })
            .and_then(position);
    } else {
        sample.pos = position(body);
    }
    // Keep the biped's vitality even when the chassis supplies position.
    // A missing reading is no evidence for either distress or success.
    let vitality = Vitality::deserialize(&body["vitality"])
        .ok()
        .filter(|v| v.body.is_finite() && v.body > 0. && v.shield.is_finite() && v.shield >= 0.);
    Ok((sample, vitality))
}

/// A wait deadline is not a new game sample. Return control to the run
/// so a pause keeps the current encounter intact and Stop still works.
pub(in crate::director) fn next_live(
    link: &mut dyn GameLink,
    expected: u64,
    tick: u64,
) -> Result<Option<(Sample, Option<Vitality>)>, String> {
    match reading(link, expected, Some(tick)) {
        Err(error) if error == WAIT_TIMEOUT => {
            check_identity(link, expected)?;
            Ok(None)
        }
        result => result.map(Some),
    }
}

pub(in crate::director) fn sample(
    link: &mut dyn GameLink,
    expected: u64,
    after: Option<u64>,
) -> Result<Sample, String> {
    reading(link, expected, after).map(|(sample, _)| sample)
}

fn reading(
    link: &mut dyn GameLink,
    expected: u64,
    after: Option<u64>,
) -> Result<(Sample, Option<Vitality>), String> {
    if let Some(tick) = after {
        link.call(
            "session.when",
            json!({
                "until": {"map_ticks": tick.saturating_add(6), "paused":false}, "timeout_ms": 5000
            }),
        )?;
    }
    let player = link.call("world.object", json!({"id": "player.0"}))?;
    let objects = link.call("sim.objects", json!({"kinds": ["bipd", "vehi"]}))?;
    // Detect a reload during the wait or between the two snapshots.
    check(link, expected)?;
    let (sample, vitality) = observe(&player, &objects)?;
    if after.is_some_and(|previous| sample.tick <= previous) {
        return Err("Incursion map ticks did not advance".into());
    }
    Ok((sample, vitality))
}

pub(in crate::director) fn start(link: &mut dyn GameLink, expected: u64) -> Result<(), String> {
    start_seeded(link, expected, None)
}

fn ride_flight(seed: u32) -> bool {
    seed & 0x14 == 0x14
}

pub(in crate::director) fn start_seeded(
    link: &mut dyn GameLink,
    expected: u64,
    seed: Option<u32>,
) -> Result<(), String> {
    check(link, expected)?;
    let flight = seed.filter(|s| ride_flight(*s)).map(|s| RideFlight {
        dir: if s & 8 == 0 { 1 } else { -1 },
        passenger: s & 32 != 0,
    });
    if ensure_ride(link, expected, PAD, flight)? {
        Ok(())
    } else {
        Err("both Incursion vehicle bays are obstructed".into())
    }
}

/// One optional weapon after the ride is secured. The grid's pad
/// extends to ±6.5. Keep both Warthog bays on y=0, the Ghost on the
/// north shoulder, and the scenario's own rifle at (0, -4.5) clear.
pub(in crate::director) fn starter_supply(
    link: &mut dyn GameLink,
    expected: u64,
    choices: &[&str],
    seed: u32,
    active: impl Fn() -> bool,
) -> Result<Value, String> {
    let catalogue = link.call("edit.tags", json!({"group":"weap","limit":128}))?;
    let weapons = catalogue["tags"].as_array().ok_or("missing weapon catalogue")?;
    let weapon = choices.iter().find_map(|&path| {
        weapons.iter().find(|row| {
            row["group"] == "weap" && row["name"] == path
                && handle(&row["tag"]).is_some_and(|s| u32::from_str_radix(s, 16).is_ok_and(|v| v != u32::MAX))
                && handle(&row["address"]).is_some_and(|s| u32::from_str_radix(s, 16).is_ok_and(|v| v != 0))
                && row["size"].as_u64().is_some_and(|n| n > 0)
        })
    }).ok_or("no matching loaded weapon")?;
    let objects = link.call("sim.objects", json!({"kinds":["vehi","bipd","weap","eqip","bloc","scen"]}))?;
    let mut spots = [[5.25_f32, -4.25_f32], [2.25, -4.25]];
    if seed & 2 != 0 {
        spots.reverse();
    }
    let mut clear = [true; 2];
    for row in rows(&objects)? {
        if !row["parent"].is_null() {
            continue;
        }
        let [x, y, z] = position(row).ok_or("unreadable object on launch pad")?;
        if z.abs() > 3. {
            continue;
        }
        let radius = if row["kind"] == "vehi" { 3. } else { 1.5 };
        for (free, [a, b]) in clear.iter_mut().zip(spots) {
            *free &= (x - a).hypot(y - b) >= radius;
        }
    }
    let xy = spots.into_iter().zip(clear).find_map(|(xy, free)| free.then_some(xy))
        .ok_or("supply shoulder occupied")?;
    let patch = link.call("world.patch.at", json!({"at":xy}))?;
    let z = patch["z"].as_f64().filter(|z| z.abs() < 0.2).ok_or("missing launch pad floor")?;
    if patch["solid"] != true || patch["hole"] != false
        || !patch["id"].as_str().is_some_and(|id| id.starts_with("live.0.ground."))
    {
        return Err("unavailable launch pad floor".into());
    }
    let pos = [xy[0], xy[1], z as f32 + 0.12];
    // A changed epoch, pause or stop skips optional work. No retries on
    // ambiguous replies: the game may already have placed the weapon.
    let check_active = |link: &mut dyn GameLink| -> Result<(), String> {
        let map = check_identity(link, expected)?;
        require_gameplay(&map)?;
        if map["at"]["paused"] == true || !active() {
            return Err("arrival no longer active".into());
        }
        Ok(())
    };
    check_active(link)?;
    let mut pickup = json!({"weapon":weapon["name"],"pos":pos});
    if seed & 4 != 0 && !ride_flight(seed) && link.has("incursion.arrival") {
        let dir: i8 = if seed & 8 == 0 { 1 } else { -1 };
        let delivery = link.call("incursion.arrival", json!({
            "epoch":expected, "weapon":weapon["name"], "rear":xy[0] == 2.25, "dir":dir
        }))?;
        // A duplicate is also an acceptance. Only an explicit preflight
        // refusal leaves Studio responsible for the weapon.
        let accepted = delivery["accepted"].as_bool().ok_or("ambiguous arrival reply")?;
        pickup["delivery"] = delivery;
        if accepted {
            return Ok(pickup);
        }
        check_active(link)?;
    }
    if !link.has("sim.spawn") {
        return Err("missing sim.spawn".into());
    }
    let reply = link.call("sim.spawn", json!({"tag":weapon["tag"],"pos":pos,"yaw":90}))?;
    handle(&reply["object"]).ok_or("missing starter weapon handle")?;
    if epoch(link)? != expected {
        return Err("map changed during arrival".into());
    }
    pickup["object"] = reply["object"].clone();
    Ok(pickup)
}

/// False means the player recovered safely, but both vehicle bays were
/// obstructed. Leave wrecks in place and continue on foot.
pub(in crate::director) fn restore(
    link: &mut dyn GameLink,
    expected: u64,
    at: [f32; 3],
) -> Result<bool, String> {
    check(link, expected)?;
    let [x, y, _] = at;
    let pad = x < 0.0;
    let (player, car) = if pad {
        (at, PAD)
    } else {
        // Use the published surface, including the join's actual grade.
        let ground = |link: &mut dyn GameLink, x: f32| -> Result<[f32; 3], String> {
            let patch = link.call("world.patch.at", json!({"at": [x, y]}))?;
            if patch["solid"] != true || patch["hole"] != false {
                return Err(format!(
                    "Incursion checkpoint at {x}, {y} has no solid road"
                ));
            }
            let z = patch["z"]
                .as_f64()
                .ok_or("world.patch.at returned no height")?;
            Ok([x, y, z as f32 + 0.8])
        };
        (ground(link, x)?, ground(link, x + 5.0)?)
    };
    check(link, expected)?;
    link.call(
        "sim.state.set",
        json!({
            "player": "player.0", "pos": player, "exact": true, "facing": [1, 0, 0]
        }),
    )?;
    ensure_ride(link, expected, car, None)
}

fn warthog(link: &mut dyn GameLink) -> Result<String, String> {
    let tags = link.call("edit.tags", json!({"group": "vehi", "name": "warthog"}))?;
    tags["tags"]
        .as_array()
        .and_then(|tags| tags.iter().find(|t| t["name"] == HOG))
        .and_then(|t| t["tag"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| "Incursion has no Warthog definition".into())
}

struct RideFlight {
    dir: i8,
    passenger: bool,
}

fn ensure_ride(
    link: &mut dyn GameLink,
    expected: u64,
    at: [f32; 3],
    flight: Option<RideFlight>,
) -> Result<bool, String> {
    let tag = warthog(link)?;
    let objects = link.call("sim.objects", json!({"kinds": ["vehi", "bipd"]}))?;
    // The pad and each entrance have room for another bay a car length
    // ahead if a wreck or the player is still in the first one.
    let mut bays = vec![at, [at[0] + 3.5, at[1], at[2]]];
    for row in rows(&objects)? {
        if !row["parent"].is_null() {
            continue;
        }
        let [x, y, z] = position(row).ok_or("unreadable object position at checkpoint")?;
        let distance = (x - at[0]).hypot(y - at[1]);
        if (z - at[2]).abs() > 2.5 {
            continue;
        }
        if row["kind"] == "vehi"
            && handle(&row["definition"]) == Some(tag.trim_start_matches("0x"))
            && distance < 7.0
            && row["vitality"]["depleted"] == false
            && row["up"][2].as_f64().is_some_and(|z| z > 0.5)
        {
            check(link, expected)?;
            return Ok(true);
        }
        bays.retain(|bay| (x - bay[0]).hypot(y - bay[1]) >= 2.5);
    }
    let Some(at) = bays.first() else {
        check(link, expected)?;
        return Ok(false);
    };
    // Let the host choose between both bays only when the near one
    // is free for diversion. Acceptance hands off the single vehicle.
    if let Some(flight) = flight
        && *at == PAD
        && link.has("incursion.arrival")
    {
        check(link, expected)?;
        let mut request = json!({
            "epoch":expected, "vehicle":true, "rear":false, "dir":flight.dir
        });
        if flight.passenger {
            request["passenger"] = json!(true);
        }
        let reply = link.call("incursion.arrival", request)?;
        if reply["accepted"].as_bool().ok_or("ambiguous vehicle delivery reply")? {
            if !reply["ride"].is_object() {
                return Err("missing vehicle reservation".into());
            }
            check(link, expected)?;
            return Ok(true);
        }
    }
    // sim.spawn and sim.state.set don't accept an epoch. Check immediately
    // before the write as well as after it.
    check(link, expected)?;
    let reply = link.call("sim.spawn", json!({"tag": tag, "pos": at, "yaw": 0}))?;
    handle(&reply["object"]).ok_or("sim.spawn returned no Warthog handle")?;
    check(link, expected)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Link {
        player: Value,
        objects: Vec<Value>,
        map: Value,
        spawn_count: usize,
        restored: Option<Value>,
    }

    impl Default for Link {
        fn default() -> Self {
            Self {
                player: json!({"id":"player.0", "kind":"player", "unit":"e0010001"}),
                objects: vec![json!({
                    "id":"0xe0010001", "kind":"bipd", "position":[-4,2,0], "parent": null,
                    "vitality":{"depleted":false}
                })],
                map: json!({"name":"incursion", "epoch":1, "at":{"phase":"gameplay"},
                    "session":{"kind":"local", "writes":true}}),
                spawn_count: 0,
                restored: None,
            }
        }
    }

    impl GameLink for Link {
        fn has(&self, _: &str) -> bool {
            true
        }

        fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
            Ok(match method {
                "edit.map" => self.map.clone(),
                "edit.tags" => json!({"tags":[{"name": HOG, "tag": "0xe1230004"}]}),
                "world.patch.at" => json!({"solid":true, "hole":false, "z":7.0}),
                "session.when" => {
                    assert_eq!(params["until"]["map_ticks"], 106);
                    assert_eq!(params["until"]["paused"], false);
                    if self.map["at"]["paused"] == true {
                        return Err("session.when: timed out before the condition held".into());
                    }
                    json!({})
                }
                "world.object" => json!({"object":self.player}),
                "sim.objects" => json!({"objects":self.objects,"truncated":false,
                    "at":{"map_ticks":108}}),
                "sim.state.set" => {
                    assert_eq!(params["exact"], true);
                    self.restored = Some(params["pos"].clone());
                    json!({})
                }
                "sim.spawn" => {
                    self.spawn_count += 1;
                    self.objects.push(json!({
                        "id":"0xe0020002", "kind":"vehi", "definition":params["tag"],
                        "position":params["pos"], "up":[0,0,1], "vitality":{"depleted":false}
                    }));
                    json!({"object":"e0020002"})
                }
                _ => panic!("unexpected method {method}"),
            })
        }
    }

    struct Beach {
        game: Link,
        side: f32,
        reads: Vec<String>,
        exposed: bool,
        water: bool,
        blocked: bool,
    }

    impl Beach {
        fn new(side: f32) -> Self {
            let mut game = Link::default();
            game.objects[0]["definition"] = json!("0xe0010011");
            game.objects[0]["scale"] = json!(1.);
            game.objects.push(json!({
                "id":"0xe0020002","kind":"vehi","definition":"0xe1230004",
                "position":[608.,side*380.,2.8],"up":[0,0,1],"velocity":[0,0,0],
                "vitality":{"depleted":false,"body":1.}
            }));
            for (id, x) in [("0xe0030003", 604.), ("0xe0040004", 612.)] {
                game.objects.push(json!({
                    "id":id,"kind":"bipd","definition":"0xe0020022","scale":1.5,
                    "position":[x,side*382.,2.5],"vitality":{"depleted":false}
                }));
            }
            game.objects
                .push(json!({"kind":"bipd","position":[607.,0.,4.]}));
            Self {
                game,
                side,
                reads: vec![],
                exposed: false,
                water: false,
                blocked: false,
            }
        }

        fn recover(&mut self) -> Result<bool, String> {
            let center = [608., self.side * 384.];
            recover_beach(self, 1, center)
        }
    }

    impl GameLink for Beach {
        fn has(&self, _: &str) -> bool {
            true
        }
        fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
            Ok(match method {
                "incursion.arrival.status" => {
                    assert_eq!(params["epoch"], 1);
                    json!({"accepted":true,"epoch":1, "ride":{
                        "vehicle":0xe0020002u32,
                        "passenger":{"team":0,"unit":0xe0050005u32,"actor":0xe3610000u32}
                    }})
                }
                "edit.get" => {
                    assert_eq!(params["epoch"], 1);
                    assert_eq!(params["path"], "standing_camera_height");
                    self.reads.push(params["tag"].as_str().unwrap().to_owned());
                    json!({"value":if params["tag"] == "0xe0010011" {0.6} else {0.5}})
                }
                "world.patch.at" => {
                    let z = if params["at"][0] == 608. {
                        2.5
                    } else if self.water {
                        0.
                    } else {
                        1.6
                    };
                    json!({"solid":true,"hole":false,"normal":[0,0,1],"z":z})
                }
                "collision.trace" => {
                    assert_eq!(params["flags"], 5);
                    let [x, _, z] = vector(&params["start"]).unwrap();
                    let [dx, dy, dz] = vector(&params["delta"]).unwrap();
                    if dx == 0. && dy == 0. {
                        json!({"hit_type":u8::from(self.blocked)})
                    } else {
                        assert!((z + dz - 2.28).abs() < 0.001);
                        if x != 608. {
                            assert_eq!(z, 3.25)
                        }
                        if self.exposed && x == 612. {
                            json!({"hit_type":0,"fraction":1.})
                        } else {
                            json!({"hit_type":1,"fraction":0.7})
                        }
                    }
                }
                "sim.state.set" => {
                    assert_eq!(params["exact"], true);
                    let [x, y, _] = vector(&params["pos"]).unwrap();
                    let [dx, dy, dz] = vector(&params["facing"]).unwrap();
                    let (u, v) = if x > 608. {
                        (611., 369.25)
                    } else {
                        (605., 371.5)
                    };
                    let len = (u - x).hypot(self.side * v - y);
                    assert!((x + dx * len - u).abs() < 0.001);
                    assert!((y + dy * len - self.side * v).abs() < 0.001);
                    assert_eq!(dz, 0.);
                    self.game.restored = Some(params["pos"].clone());
                    json!({"teleport":{"faced":true,"pos":params["pos"],"unit":"e0010001"}})
                }
                _ => return self.game.call(method, params),
            })
        }
    }

    #[test]
    fn beach_return_screens_each_guard_and_reuses_the_parked_car() {
        for side in [1., -1.] {
            let mut east = Beach::new(side);
            assert!(east.recover().unwrap());
            assert_eq!(east.game.restored.unwrap()[0], 615.75);
            let mut link = Beach::new(side);
            link.game
                .objects
                .push(json!({"kind":"bloc","position":[615.75,side*368.,1.6]}));
            assert!(link.recover().unwrap());
            assert_eq!(link.reads, ["0xe0010011", "0xe0020022"]);
            let p = vector(link.game.restored.as_ref().unwrap()).unwrap();
            assert_eq!([p[0], p[1]], [598., side * 370.5]);
            assert_eq!(link.game.spawn_count, 0);
        }
    }

    #[test]
    fn beach_return_recognises_only_the_delivered_crew_and_an_open_driver_seat() {
        for side in [-1., 1.] {
            for gun in [false, true] {
                for case in 0..7 {
                    let mut link = Beach::new(side);
                    let car = "0xe0020002";
                    let turret = "0xe0060006";
                    link.game.objects[0]["unit"] = json!({"team":0});
                    link.game.objects.push(json!({
                        "id":turret, "parent":car, "kind":"vehi", "position":[-0.5,0,0]
                    }));
                    let mut marine = json!({
                        "kind":"bipd","id":"0xe0050005","position":[0,0,0],
                        "parent":if gun { turret } else { car },
                        "unit":{"team":0,"actor":"0xe3610000","seat":i32::from(!gun)},
                        "vitality":{"depleted":false}
                    });
                    match case {
                        0 => {}
                        1 => marine["unit"]["actor"] = json!("0xe3620000"),
                        2 => marine["id"] = json!("0xe0060005"),
                        3 => marine["unit"]["team"] = json!(1),
                        4 => marine["unit"]["seat"] = json!(i32::from(gun)),
                        5 => link.exposed = true,
                        _ => link.game.objects.push(json!({
                            "kind":"bipd","parent":car,"id":"0xe0070007","unit":{"seat":0}
                        })),
                    }
                    link.game.objects.push(marine);
                    assert_eq!(link.recover().unwrap(), case == 0, "gun={gun}, case={case}");
                    assert_eq!(link.game.spawn_count, 0);
                }
            }
        }
    }

    #[test]
    fn unsafe_beaches_leave_the_respawn_untouched() {
        for scenario in 0..9 {
            let mut link = Beach::new(1.);
            match scenario {
                0 => link.game.objects[1]["vitality"]["depleted"] = json!(true),
                1 => link.game.objects[1]["velocity"] = json!([2, 0, 0]),
                2 => link.game.objects[1]["up"] = json!([0, 0, -1]),
                3 => link.game.objects[1]["position"] = json!([608., 0., 2.8]),
                4 => link.game.objects[2]["parent"] = json!("0xe0020002"),
                5 => link.water = true,
                6 => link.exposed = true,
                7 => link.game.objects[1]["flags"] = json!(["deleting"]),
                _ => link.blocked = true,
            }
            assert!(!link.recover().unwrap(), "scenario {scenario}");
            assert!(link.game.restored.is_none());
            assert_eq!(link.game.spawn_count, 0);
        }
    }

    struct Arrival {
        game: Link,
        floor: Value,
        delivery: Option<Result<Value, String>>,
        requested: Option<Value>,
        reload: bool,
    }

    impl Default for Arrival {
        fn default() -> Self {
            Self {
                game: Link::default(),
                floor: json!({"solid":true,"hole":false,"id":"live.0.ground.0.-1","z":0.03125}),
                delivery: None,
                requested: None,
                reload: false,
            }
        }
    }

    impl GameLink for Arrival {
        fn has(&self, method: &str) -> bool {
            method != "incursion.arrival" || self.delivery.is_some()
        }

        fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
            match method {
                "edit.tags" if params["group"] == "weap" => Ok(json!({"tags":[
                    {"name":"unloaded","group":"weap","tag":"0x0001","address":"0x00000000","size":320},
                    {"name":"smg","group":"weap","tag":"0x0002","address":"0x80000000","size":320}
                ]})),
                "world.patch.at" => Ok(self.floor.clone()),
                "incursion.arrival" => {
                    assert!(self.requested.replace(params).is_none());
                    if self.reload {
                        self.game.map["epoch"] = json!(2);
                    }
                    self.delivery.take().expect("unadvertised delivery")
                }
                _ => self.game.call(method, params),
            }
        }
    }

    #[test]
    fn ride_flights_reserve_one_bay_and_never_request_a_second_flight() {
        assert_eq!((0..256).filter(|s| ride_flight(*s)).count(), 64);
        let mut paired = Arrival {
            delivery: Some(Ok(json!({"accepted":true,"ride":{"phase":"reserved"}}))),
            ..Arrival::default()
        };
        start_seeded(&mut paired, 1, Some(52)).unwrap();
        assert_eq!(paired.requested.unwrap()["passenger"], true);
        assert_eq!(paired.game.spawn_count, 0);
        for (seed, dir) in [(20, 1), (28, -1)] {
            let mut link = Arrival {
                delivery: Some(Ok(json!({"accepted":true,"ride":{"phase":"reserved"}}))),
                ..Arrival::default()
            };
            start_seeded(&mut link, 1, Some(seed)).unwrap();
            assert_eq!(link.requested, Some(json!({"epoch":1,"vehicle":true,"dir":dir,"rear":false})));
            assert_eq!(link.game.spawn_count, 0);
            link.delivery = Some(Err("no second flight".into()));
            starter_supply(&mut link, 1, &["smg"], seed, || true).unwrap();
            assert_eq!(link.game.spawn_count, 1);
        }
        let mut declined = Arrival {
            delivery: Some(Ok(json!({"accepted":false}))),
            ..Arrival::default()
        };
        start_seeded(&mut declined, 1, Some(20)).unwrap();
        assert_eq!(declined.game.spawn_count, 1);
        let mut lost = Arrival {
            delivery: Some(Err("reply lost".into())),
            ..Arrival::default()
        };
        assert!(start_seeded(&mut lost, 1, Some(20)).is_err());
        assert_eq!(lost.game.spawn_count, 0);
        let mut missing = Arrival {
            delivery: Some(Ok(json!({"accepted":true,"ride":null}))),
            ..Arrival::default()
        };
        assert!(start_seeded(&mut missing, 1, Some(20)).is_err());
        assert_eq!(missing.game.spawn_count, 0);
    }

    #[test]
    fn arrival_preserves_the_ride_and_checks_the_shoulder_before_spawning() {
        let mut link = Arrival::default();
        start(&mut link, 1).unwrap();
        let ride = link.game.objects[1].clone();
        let kit = ["absent", "unloaded", "smg"];
        assert!(starter_supply(&mut link, 1, &kit[..2], 4, || true).is_err());
        assert!(starter_supply(&mut link, 7, &kit, 4, || true).is_err());
        assert!(starter_supply(&mut link, 1, &kit, 4, || false).is_err());
        link.floor["hole"] = json!(true);
        assert!(starter_supply(&mut link, 1, &kit, 4, || true).is_err());
        link.floor["hole"] = json!(false);
        assert_eq!(link.game.spawn_count, 1);
        link.game.objects.push(json!({"kind":"bipd","position":[5.25,-4.25,0.]}));
        let item = starter_supply(&mut link, 1, &kit, 4, || true).unwrap();
        assert!(link.requested.is_none());
        assert_eq!(item["weapon"], "smg");
        assert_eq!(item["pos"][0], 2.25);
        assert_eq!(item["pos"][1], -4.25);
        assert_eq!(link.game.objects[1], ride);
        assert_eq!(link.game.objects.last().unwrap()["definition"], "0x0002");
        assert!(starter_supply(&mut link, 1, &kit, 4, || true).is_err());
        assert_eq!(link.game.spawn_count, 2);
    }

    #[test]
    fn arrival_delivery_uses_the_checked_shoulder_and_never_duplicates_a_weapon() {
        for seed in 0..16 {
            let reply = json!({"accepted":true,"duplicate":seed & 1 != 0,"ticket":42});
            let mut link = Arrival { delivery: Some(Ok(reply.clone())), ..Default::default() };
            if seed & 1 != 0 {
                link.game.objects.push(json!({"kind":"bloc","position":[5.25,-4.25,0.]}));
            }
            let item = starter_supply(&mut link, 1, &["unloaded", "smg"], seed, || true).unwrap();
            if seed & 4 == 0 {
                assert!(link.requested.is_none());
                assert_eq!(link.game.spawn_count, 1);
                continue;
            }
            let rear = seed & 3 != 0;
            assert_eq!(link.requested.unwrap(), json!({
                "epoch":1, "weapon":"smg", "rear":rear, "dir":if seed & 8 == 0 {1} else {-1}
            }));
            assert_eq!(item["pos"][0], if rear { 2.25 } else { 5.25 });
            assert_eq!(item["delivery"], reply);
            assert!(item.get("object").is_none());
            assert_eq!(link.game.spawn_count, 0);
        }
    }

    #[test]
    fn arrival_only_falls_back_on_a_live_explicit_decline() {
        use std::cell::Cell;
        let decline = Ok(json!({"accepted":false,"reason":"busy"}));
        for (result, reload, stop, spawn) in [
            (decline.clone(), false, false, true),
            (decline.clone(), true, false, false),
            (decline, false, true, false),
            (Err("timeout".to_owned()), false, false, false),
            (Ok(json!({})), false, false, false),
            (Ok(json!({"accepted":"false"})), false, false, false),
        ] {
            let mut link = Arrival { delivery: Some(result), reload, ..Default::default() };
            let active = Cell::new(true);
            let item = starter_supply(&mut link, 1, &["smg"], 6, || active.replace(!stop));
            assert!(link.requested.is_some());
            assert_eq!(link.game.spawn_count, usize::from(spawn));
            assert_eq!(item.is_ok(), spawn);
            if let Ok(item) = item {
                assert_eq!(item["delivery"]["reason"], "busy");
                assert_eq!(item["object"], "e0020002");
                assert_eq!(item["pos"][0], 2.25);
            }
        }
    }

    #[test]
    fn seated_player_tracks_chassis_and_then_dismounts() {
        let mut link = Link::default();
        start(&mut link, 1).unwrap();
        link.objects[0]["parent"] = json!("0xe0020002");
        link.objects[0]["vitality"] = json!({"depleted":false,"body":0.8,"shield":0.1});
        link.objects[1]["vitality"]["shield"] = json!(1.);
        let (seat, vitality) = next_live(&mut link, 1, 100).unwrap().unwrap();
        assert_eq!(vitality.unwrap().shield, 0.1);
        assert_eq!(seat.tick, 108);
        assert!(seat.in_vehicle);
        assert_eq!(seat.pos, Some(PAD));
        link.player["vehicle"] = json!("vehicle.e0020002");
        link.objects[0]["parent"] = Value::Null;
        let foot = sample(&mut link, 1, None).unwrap();
        assert!(!foot.in_vehicle);
        assert_eq!(foot.pos, Some([-4.0, 2.0, 0.0]));
    }

    #[test]
    fn a_missing_biped_in_the_second_read_is_not_a_death() {
        let mut link = Link::default();
        link.objects[0]["vitality"]["depleted"] = json!(true);
        assert!(sample(&mut link, 1, None).unwrap().dead);
        link.objects.clear();
        let missing = sample(&mut link, 1, None).unwrap();
        assert!(!missing.dead);
        assert_eq!(missing.pos, None);
        link.player.as_object_mut().unwrap().remove("unit");
        assert!(sample(&mut link, 1, None).unwrap().dead);
    }

    #[test]
    fn recovery_reuses_the_pad_car_and_reads_the_published_grade() {
        let mut link = Link::default();
        start(&mut link, 1).unwrap();
        restore(&mut link, 1, [-4.5, 0.0, 1.0]).unwrap();
        assert_eq!(link.spawn_count, 1);
        restore(&mut link, 1, [256.0, 0.0, 8.0]).unwrap();
        assert_eq!(link.spawn_count, 2);
        assert_eq!(link.restored, Some(json!([256.0, 0.0, 7.8_f32])));
    }

    #[test]
    fn a_wreck_frees_no_seat_and_cannot_be_spawned_through() {
        let mut link = Link::default();
        start(&mut link, 1).unwrap();
        link.objects[1]["vitality"]["depleted"] = json!(true);
        start(&mut link, 1).unwrap();
        assert_eq!(link.objects[2]["position"], json!([5.5, 0.0, 0.8_f32]));
        start(&mut link, 1).unwrap();
        assert_eq!(link.spawn_count, 2);
    }

    #[test]
    fn slow_first_frame_is_not_a_map_change_but_reloads_and_host_loss_are() {
        struct FirstFrame {
            waits: u32,
            epoch: u64,
            private: bool,
        }
        impl GameLink for FirstFrame {
            fn has(&self, _: &str) -> bool {
                true
            }
            fn call(&mut self, method: &str, p: Value) -> Result<Value, String> {
                match method {
                    "session.when" => {
                        self.waits += 1;
                        assert_eq!(p["until"]["phase"], "gameplay");
                        assert_eq!(p["until"]["map_ticks"], 330);
                        assert!(p["until"].get("ticks").is_none());
                        assert!(self.waits <= 6);
                        if self.waits <= 4 {
                            return Err("session.when: timed out before the condition held".into());
                        }
                        Ok(json!({}))
                    }
                    "edit.map" => Ok(json!({
                        "epoch":self.epoch,"name":"incursion",
                        "incursion_local":self.private,"session":{"kind":"mp_host","writes":true},
                        // The fifth wait succeeded, but another long frame
                        // raced edit.map before the next write.
                        "at":{"phase":if self.waits==6 || self.waits==1 || self.waits==2 {"gameplay"} else {"loading"},
                              "map_ticks":if self.waits<5 {329} else {330}}
                    })),
                    _ => panic!("unexpected {method}"),
                }
            }
        }
        let mut game = FirstFrame {
            waits: 0,
            epoch: 3,
            private: true,
        };
        let receipt = json!({"at":{"map_ticks":327}});
        assert!(after_publish(&mut game, 3, &receipt, || true).unwrap());
        assert_eq!(game.waits, 6);
        game.waits = 0;
        check(&mut game, 3).unwrap();
        assert_eq!(game.waits, 6);
        game.waits = 0;
        assert!(after_publish(&mut game, 4, &receipt, || true).is_err());
        assert_eq!(game.waits, 1);
        game.waits = 0;
        game.private = false;
        assert!(after_publish(&mut game, 3, &receipt, || true).is_err());
        assert_eq!(game.waits, 1);
        assert!(!after_publish(&mut game, 3, &receipt, || false).unwrap());
        assert_eq!(game.waits, 1);
    }

    #[test]
    fn paused_game_preserves_epoch_checks_and_resumes_from_the_same_sample() {
        let mut link = Link::default();
        link.map["name"] = json!(r"levels\solo/INCURSION.map");
        link.map["at"]["paused"] = json!(true);
        assert!(next_live(&mut link, 1, 100).unwrap().is_none());
        assert!(next_live(&mut link, 2, 100).is_err());
        link.map["at"]["paused"] = json!(false);
        let (sample, vitality) = next_live(&mut link, 1, 100).unwrap().unwrap();
        assert_eq!(sample.tick, 108);
        assert!(vitality.is_none());
        link.map["name"] = json!("levels/nonincursion.map");
        assert!(epoch(&mut link).is_err());
    }

    #[test]
    fn a_wreck_across_both_bays_leaves_the_recovered_player_on_foot() {
        let mut link = Link::default();
        link.objects
            .push(json!({"kind":"vehi","position":[3.75,0.,0.8],"up":[0,0,-1]}));
        assert!(!restore(&mut link, 1, [-4.5, 0., 1.]).unwrap());
        assert_eq!(link.restored, Some(json!([-4.5, 0., 1.])));
        assert_eq!(link.spawn_count, 0);
    }

    #[test]
    fn only_the_game_can_attest_a_solo_loopback_host() {
        let mut link = Link::default();
        link.map["session"]["kind"] = json!("mp_host");
        link.map["session"]["peers"] = json!(3);
        assert!(epoch(&mut link).is_err());
        link.map["incursion_local"] = json!(true);
        assert_eq!(epoch(&mut link), Ok(1));
        link.map["incursion_local"] = json!(false);
        assert!(epoch(&mut link).is_err());
    }

    #[test]
    fn a_reload_or_wrong_session_stops_the_expedition() {
        let mut link = Link::default();
        assert!(sample(&mut link, 2, None).is_err());
        assert!(restore(&mut link, 2, PAD).is_err());
        assert!(link.restored.is_none());
        link.map["session"]["writes"] = json!(false);
        assert!(start(&mut link, 1).is_err());
        link.map["session"]["writes"] = json!(true);
        link.map["name"] = json!("another-map");
        assert!(start(&mut link, 1).is_err());
        assert_eq!(link.spawn_count, 0);
    }
}
