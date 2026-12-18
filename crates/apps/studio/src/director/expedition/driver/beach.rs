//! A return to the landing must leave the player a way back to the road.
//! Keep the existing car, inventory and patrol. Only move the new biped.

use super::{GameLink, Value, check, handle, json, position, rows, vector, warthog};
use agent_proto::hot::{ISLAND_HALF, SEA_LEVEL};
use std::collections::BTreeMap;

/// Island-local shelter and the first exposed step around each shoulder.
/// The same two segments guide the wear in the published sand.
pub(in crate::director) const BEACH_PATHS: [[[f32; 2]; 2]; 2] =
    [[[7.75, -16.], [3., -14.75]], [[-10., -13.5], [-3., -12.5]]];

fn dry(link: &mut dyn GameLink, x: f32, y: f32) -> Result<Option<f32>, String> {
    let p = link.call("world.patch.at", json!({"at":[x,y]}))?;
    Ok(p["z"].as_f64().map(|z| z as f32).filter(|z| {
        p["solid"] == true
            && p["hole"] == false
            && z.is_finite()
            && *z > SEA_LEVEL + 0.1
            && p["normal"][2].as_f64().is_some_and(|n| n >= 0.85)
    }))
}

// A mounted gun is itself a vehicle. Its position and that of the
// Marine in it are local to the parent, not island coordinates.
fn root<'a>(objects: &'a [Value], mut object: &'a Value) -> Option<&'a Value> {
    for _ in 0..2 {
        if object["parent"].is_null() {
            return Some(object);
        }
        let parent = handle(&object["parent"])?;
        object = objects.iter().find(|o| handle(&o["id"]) == Some(parent))?;
    }
    object["parent"].is_null().then_some(object)
}

fn datum(v: &Value) -> Option<u64> {
    u32::from_str_radix(handle(v)?, 16).ok().map(u64::from)
}

// Only the original Marine aboard the original Warthog is exempt from
// the rider veto. A passenger may have moved to the mounted gun.
fn companion<'a>(
    link: &mut dyn GameLink,
    epoch: u64,
    objects: &'a [Value],
    player: &Value,
) -> Result<Option<&'a str>, String> {
    let Some(team) = player["unit"]["team"].as_u64().filter(|t| *t < 8) else {
        return Ok(None);
    };
    if !link.has("incursion.arrival.status")
        || !objects
            .iter()
            .any(|o| o["kind"] == "bipd" && !o["parent"].is_null())
    {
        return Ok(None);
    }
    let status = link.call("incursion.arrival.status", json!({"epoch":epoch}))?;
    let ride = &status["ride"];
    let crew = &ride["passenger"];
    if status["accepted"] != true || status["epoch"] != epoch || crew["team"] != team {
        return Ok(None);
    }
    for o in objects {
        if o["kind"] != "bipd"
            || o["parent"].is_null()
            || o["unit"]["team"] != team
            || !o["unit"]["player"].is_null()
            || o["vitality"]["depleted"] != false
            || !datum(&o["id"]).is_some_and(|id| crew["unit"] == id)
            || !datum(&o["unit"]["actor"]).is_some_and(|actor| crew["actor"] == actor)
        {
            continue;
        }
        let Some(car) = root(objects, o) else {
            continue;
        };
        if car["kind"] != "vehi" || !datum(&car["id"]).is_some_and(|id| ride["vehicle"] == id) {
            continue;
        }
        let direct = handle(&o["parent"]) == handle(&car["id"]);
        if o["unit"]["seat"] == if direct { 1 } else { 0 } {
            return Ok(handle(&o["id"]));
        }
    }
    Ok(None)
}

fn parked(
    link: &mut dyn GameLink,
    objects: &[Value],
    [cx, cy]: [f32; 2],
    ally: Option<&str>,
) -> Result<bool, String> {
    let tag = warthog(link)?;
    for car in objects.iter().filter(|o| o["kind"] == "vehi") {
        let Some([x, y, z]) = position(car) else {
            continue;
        };
        let Some(id) = handle(&car["id"]) else {
            continue;
        };
        let Some([vx, vy, vz]) = vector(&car["velocity"]) else {
            continue;
        };
        if car["parent"].is_null()
            && handle(&car["definition"]) == Some(tag.trim_start_matches("0x"))
            && !car["flags"]
                .as_array()
                .is_some_and(|flags| flags.iter().any(|f| f == "deleting"))
            && car["vitality"]["depleted"] == false
            && car["vitality"]["body"].as_f64().is_some_and(|v| v > 0.)
            && car["up"][2].as_f64().is_some_and(|n| n >= 0.8)
            && vx.hypot(vy).hypot(vz) <= 0.35
            && (x - cx).abs().max((y - cy).abs()) < ISLAND_HALF
            && !objects.iter().any(|o| {
                o["kind"] == "bipd"
                    && !o["parent"].is_null()
                    && !ally.is_some_and(|unit| handle(&o["id"]) == Some(unit))
                    && root(objects, o).and_then(|r| handle(&r["id"])) == Some(id)
            })
            && dry(link, x, y)?.is_some_and(|floor| (-0.1..=1.2).contains(&(z - floor)))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

// Use the full standing eye even when a guard is temporarily crouching.
fn eye_height(
    link: &mut dyn GameLink,
    epoch: u64,
    body: &Value,
    heights: &mut BTreeMap<String, f32>,
) -> Result<Option<f32>, String> {
    let (Some(tag), Some(scale)) = (body["definition"].as_str(), body["scale"].as_f64()) else {
        return Ok(None);
    };
    if !heights.contains_key(tag) {
        let field = link.call(
            "edit.get",
            json!({
                "epoch":epoch, "tag":tag, "group":"bipd", "path":"standing_camera_height"
            }),
        )?;
        let Some(h) = field["value"].as_f64() else {
            return Ok(None);
        };
        heights.insert(tag.to_owned(), h as f32);
    }
    let h = heights[tag] * scale as f32;
    Ok((h.is_finite() && h > 0.).then_some(h))
}

pub(in crate::director) fn recover_beach(
    link: &mut dyn GameLink,
    expected: u64,
    center: [f32; 2],
) -> Result<bool, String> {
    if ["edit.get", "collision.trace", "world.patch.at"]
        .iter()
        .any(|m| !link.has(m))
    {
        return Ok(false);
    }
    check(link, expected)?;
    let player = link.call("world.object", json!({"id":"player.0"}))?;
    let Some(unit) = handle(&player["object"]["unit"]) else {
        return Ok(false);
    };
    let list = link.call(
        "sim.objects",
        json!({"kinds":["vehi","bipd","bloc","scen"]}),
    )?;
    let Ok(objects) = rows(&list) else {
        return Ok(false);
    };
    let Some(body) = objects
        .iter()
        .find(|o| o["kind"] == "bipd" && handle(&o["id"]) == Some(unit))
    else {
        return Ok(false);
    };
    if !body["parent"].is_null() || body["vitality"]["depleted"] != false {
        return Ok(false);
    }
    let ally = companion(link, expected, objects, body)?;
    if !parked(link, objects, center, ally)? {
        return Ok(false);
    }
    let mut heights = BTreeMap::new();
    let Some(eye) = eye_height(link, expected, body, &mut heights)? else {
        return Ok(false);
    };
    let [cx, cy] = center;
    let side = cy.signum();
    // Inside the two dismount shoulders in landscape/island.rs. Always
    // trace back to the saddle, even when the patrol has been cleared.
    'shelter: for [[u, v], [a, b]] in BEACH_PATHS {
        let (x, y) = (cx + u, cy + side * v);
        let Some(floor) = dry(link, x, y)? else {
            continue;
        };
        let z = floor + 0.08;
        let mut eyes = vec![[cx, cy - side * 3., 2.5 + pathfind::incursion::EYE_HEIGHT]];
        for o in objects {
            if handle(&o["id"]) == Some(unit) {
                continue;
            }
            let parent = handle(&o["parent"]);
            let Some([a, b, c]) = root(objects, o).and_then(position) else {
                return Ok(false);
            };
            let d = (x - a).hypot(y - b);
            if d < 2.5 {
                continue 'shelter;
            }
            if o["kind"] != "bipd"
                || o["vitality"]["depleted"] == true
                || d > 64.
                || ally.is_some_and(|id| handle(&o["id"]) == Some(id))
            {
                continue;
            }
            // A rider's head is relative to its seat, not the chassis.
            if parent.is_some() {
                continue 'shelter;
            }
            let Some(h) = eye_height(link, expected, o, &mut heights)? else {
                return Ok(false);
            };
            eyes.push([a, b, c + h]);
        }
        let clearance = link.call(
            "collision.trace",
            json!({
                "flags":5, "start":[x,y,z+1.6], "delta":[0,0,-1.6]
            }),
        )?;
        if clearance["hit_type"] != 0 {
            continue;
        }
        for start in eyes {
            let delta = [x - start[0], y - start[1], z + eye - start[2]];
            let hit = link.call(
                "collision.trace",
                json!({"flags":5,"start":start,"delta":delta}),
            )?;
            if !matches!(hit["hit_type"].as_u64(), Some(1 | 3))
                || !hit["fraction"].as_f64().is_some_and(|f| f > 0. && f < 1.)
            {
                continue 'shelter;
            }
        }
        // Look along the clear side of the stone without moving the
        // screened spawn itself into the patrol's line of fire.
        let length = (a - u).hypot(b - v);
        let facing = [(a - u) / length, side * (b - v) / length, 0.];
        check(link, expected)?;
        let reply = link.call(
            "sim.state.set",
            json!({
                "player":"player.0", "pos":[x,y,z], "exact":true, "facing":facing
            }),
        )?;
        check(link, expected)?;
        let moved = &reply["teleport"];
        // An ambiguous write must never trigger a second teleport.
        if handle(&moved["unit"]) != Some(unit)
            || moved["faced"] != true
            || vector(&moved["pos"]).is_none_or(|p| {
                p.into_iter()
                    .zip([x, y, z])
                    .any(|(a, b)| (a - b).abs() > 0.1)
            })
        {
            return Err("unconfirmed Incursion beach recovery".into());
        }
        return Ok(true);
    }
    Ok(false)
}
