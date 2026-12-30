//! `terrain.*` (docs/apps/studio/ground.md, "In the editor"): Ground and
//! Paint as socket calls, the same functions the pointer and the panes call
//! (`app::terrain`). A change is a `ground_edit::Op`, one step of Undo.

use ground_edit::sheet::MAX_BLOCKS;
use ground_edit::{Kind, Look, Op, Resize};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::terrain::caves::{self, CaveWays, End};
use crate::app::terrain::coat::{LAYERS, THINGS, material_words};
use crate::app::terrain::edges;
use crate::app::terrain::grips::Which;
use crate::app::terrain::sheet::Recipe;
use crate::app::terrain::{Along, CoatTool, Count, ShapeTool, no_sheet};
use crate::app::world_tool::WorldTool;

/// The most changes one call makes.
const MOST_OPS: usize = 64;

const STATE_PARAMS: &str = r#"{"offers?":"boolean"}"#;
const STATE_RESULT: &str = r#"{"map":"string","ground":"{at,blocks,size,of,z,water,layers,steps,last,holes,caves,cannot_climb,counted,in_map}|null","plate":"[string]","opening":"{done,of}|null","running":"{name,done,of}|null","problem":"string|null","game_refused":"string|null","built_stays":"string|null","tool":"{hand,tool,size,strength,soft,layer,things,picked}","handles":"[{handle,at}]","can_undo":"boolean","can_redo":"boolean","things?":"{copied,taken,left_out,flocks_left_out,kept,water,buildings,brushes,stays}","caves_left_out?":"[string]","offers?":"[{material,kind}]"}"#;

const STATE: MethodDef = def(
    m::TERRAIN_STATE,
    "The open level's height sheet, its painted layers and the tool in hand. `ground` is null where the level has no sheet: its ground is structure, and terrain.new lays one. `ground.at` and `size` are its south-west corner and its size in world units, `blocks` its blocks east and north, of `of` at most, `layers` what it is painted in from the bottom up, each with its share of the ground, `caves` each cave with its size, where it opens, who it `lets_in` and whether the built map has it, `cannot_climb` the share of it each vehicle or player cannot pass (null when not known), `counted` whether those shares are whole yet, `in_map` whether the built map has the ground as it is now (terrain.build puts it there). `plate` names the floor plate a ground can take the place of (terrain.take_plate). `game_refused` is why the running game does not show the ground, `built_stays` why it still draws the one its map was built with as well. `opening` and `running` say how far a file being opened, or weather and new ground, is. With `offers`, what a ground can be made of (each with its title, its kind and the level it is from), by the names Paint takes. NO_DOCUMENT with no level open. See docs/apps/studio/ground.md",
    STATE_PARAMS,
    STATE_RESULT,
    r#"{"offers":true}"#,
);

const AT: MethodDef = def(
    m::TERRAIN_AT,
    "What the ground is like at one place: its height, slope, layer and shape. `slope` is in degrees from level. `layer` is what it is painted in most. `shape` is the lowest, highest and steepest within `radius` world units (default 6), and the average height round it. INVALID_PARAMS for a place off the sheet, REFUSED with no sheet",
    r#"{"at":"[x,y]","radius?":"number"}"#,
    r#"{"z":"number","normal":"[x,y,z]","slope":"number","layer":"string","shape":"{lowest,highest,round,steepest}"}"#,
    r#"{"at":[0,0]}"#,
);

const NEW: MethodDef = def(
    m::TERRAIN_NEW,
    "Lay a level ground sheet under the open level, to shape and paint. Without parameters it goes under all of the level, at its lowest. `at` is the lattice cell of its south-west block, `blocks` how many go east and north (a block is 32 world units, 256 at most in all), `z` its height. It wears `look` (grass_and_rock unless given): rock where it is steep, sand at the water and so on, with no paint; `none` leaves it plain. With `take_plate` it takes the place of the level's floor plate: it lies where that is, the plate goes, and the starts and items on it stand on the ground. It is written at once, to the map's own package for a map made by map.new and else to the package edits go to. REFUSED when the level has a sheet, unless `replace` is true: that throws the old one away and cannot be undone; and with `take_plate` when there is no plate",
    r#"{"at?":"[integer,integer]","blocks?":"[integer,integer]","z?":"number","look?":"grass_and_rock|island|sand|desert|snow|forerunner_floor|none","replace?":"boolean","take_plate?":"boolean"}"#,
    STATE_RESULT,
    r#"{"at":[-2,-2],"blocks":[4,4],"z":0}"#,
);

const TAKE_PLATE: MethodDef = def(
    m::TERRAIN_TAKE_PLATE,
    "Take away the floor plate a new map stands on, now that it has ground. Starts and items on it are stood on the ground, as a step of the level's own Undo. The brushes go from the block-out as one step of its Undo. A running game draws the plate until the map is built. REFUSED with no plate, no ground, or while the ground is changing",
    r#"{}"#,
    r#"{"taken":"[string]"}"#,
    r#"{}"#,
);

const BUILD: MethodDef = def(
    m::TERRAIN_BUILD,
    "Build the ground into the open map: drawn, solid and lit as part of the level. The scenario stays as saved, unlike blockout.build, which starts it again from the template. Waits for the build and opens the map again. Until it is built a running game is sent the ground as live patches. NO_DOCUMENT when no map made by map.new is open, REFUSED with unsaved edits (doc.save first: starts and items the ground carried along are edits) or no ground, FAILED when the build fails, naming why",
    r#"{}"#,
    r#"{"map":"string","dir":"string","map_id":"string","scenario":"string","opened":"boolean","imported":"object|null","seconds":"number","timings":"[{stage,seconds,count}]"}"#,
    r#"{}"#,
);

const DO: MethodDef = def(
    m::TERRAIN_DO,
    "Change the ground: raise, dig, smooth, cut, paint or weather it, as one step of Undo. Each of `ops` is a change to a ground (docs/apps/studio/ground.md, \"Operations\"): stroke, ramp, stamp, mirror, slice, extrude, lock, water, paint, fill, erode, regenerate, join, unjoin, cave, uncave, resize. All of them go in or none does. `name` is what Undo calls the step, that of an erode or a regenerate too. With `things`, a mirror stands what is on the half it keeps on the other half too, in place of what stands there: placements, starts, goals, plants, flocks, the level's water, structures and buildings and the block-out, with red and blue changed over unless `swap_teams` is false, and trigger volumes and squads with `volumes` and `squads`. `things` in the reply counts them: `kept` are volumes and squads of the other half that a script may name, `stays` says what does not go along and why, as a building that is not the same on both sides does not in a mirror. `caves_left_out` names caves the other half has no room for. terrain.cave plans a cave from a path, and terrain.resize makes the land that goes with another size. An erode or a regenerate goes alone and runs a step a frame: terrain.state says how far it is, terrain.stop ends it there. INVALID_PARAMS for a change that does not read or that the ground cannot take, REFUSED with no sheet or while something else is under way",
    r#"{"ops":"[{op,...}] (1 to 64)","name?":"string","things?":"boolean","swap_teams?":"boolean","volumes?":"boolean","squads?":"boolean"}"#,
    STATE_RESULT,
    r#"{"ops":[{"op":"stroke","brush":{"raise":{"by":3}},"path":[[0,0],[8,0]],"radius":6}],"name":"Hill"}"#,
);

const CAVE: MethodDef = def(
    m::TERRAIN_CAVE,
    "Dig a cave with an opening, a tunnel and a chamber, wall or second opening. The floor, walls and roof use the ground's own rock. `path` goes from where one goes in inwards, and the cave runs level into a hillside, or down until there is ground enough for a roof, and comes out by itself where the path leaves the hill. World units: `width` 1 to 24, `height` 0.8 to 16, `room` how far a chamber's walls are from its middle, `deeper` how much further down than it has to go, `rough` how uneven the rock is, 0 to 0.6. `id` digs that cave anew; without one it gets a name. It is taken in hand, so terrain.adjust has its handles when the Cave tool is (terrain.tool). With `fill` the stretches of caves within half of `width` of `path` are filled in instead, or all of `id` without a path. `ground.caves` in the reply says how long it is, where it opens and who goes in. One step of Undo. A running game shows its rock once the ground is built (terrain.build). INVALID_PARAMS when there is no ground for it, naming why, REFUSED with no sheet or while something is under way",
    r#"{"path?":"[[x,y]] (2 to 256, left out only to fill in all of `id`)","width?":"number","height?":"number","end?":"chamber|wall|opening","room?":"number","deeper?":"number","rough?":"number","id?":"string","fill?":"boolean"}"#,
    STATE_RESULT,
    r#"{"path":[[0,-20],[0,8]],"width":3,"height":2,"end":"chamber","room":4}"#,
);

const RESIZE: MethodDef = def(
    m::TERRAIN_RESIZE,
    "Make the ground larger or smaller, as the Edge tool does. `west`, `east`, `south` and `north` are how many blocks of 32 world units to add there, and below 0 how many to take away; 256 blocks is the most a ground has. The ground there is stays as it is and where it is, and so does what stands on it. New land goes on from the edge, and where the whole ground was made from a style and a seed it is more of the same country: that runs a step a frame, terrain.state says how far it is and terrain.stop ends it. `loses` is what goes: blocks of ground, caves and building openings that were not all on what is left, by name, and how many placements would stand over nothing (they stay). With `dry_run` it only says so. One step of Undo. INVALID_PARAMS when nothing would be left or it would be too large, REFUSED with no sheet or while something is under way",
    r#"{"west?":"integer","east?":"integer","south?":"integer","north?":"integer","dry_run?":"boolean"}"#,
    r#"{"at":"[x,y]","blocks":"[integer,integer]","size":"[number,number]","loses":"{blocks,caves,openings,things}","running":"{name,done,of}|null"}"#,
    r#"{"east":1,"north":1}"#,
);

const ADJUST: MethodDef = def(
    m::TERRAIN_ADJUST,
    "Move a handle of the last ground edit and keep it as one step of Undo. `terrain.state` lists the `handles` there are and where: a ramp's `start` and `end` and their `start_height` and `end_height`, the ends and `height` of a cut, the ends of a mirror's line, the `place` and `height` of what was pulled up, the `place` and `turn` of a copy, and of a cave its `start`, its `end` and each `point_1`, `point_2` between them, its `width`, its `height`, its `depth` and the `room` of its chamber. There are some while the tool that made the last step is in hand; a cave dug before the last step has them too, and changing it is a step of its own. `to` is where the handle goes, in world units: a height and a depth only look at its z, the others at its x and y. REFUSED with no such handle, or when the ground cannot take it: then it is as it was",
    r#"{"handle":"start|end|start_height|end_height|place|turn|height|width|depth|room|point_N","to":"[x,y,z]"}"#,
    STATE_RESULT,
    r#"{"handle":"end","to":[12,4,3]}"#,
);

const AGAIN: MethodDef = def(
    m::TERRAIN_AGAIN,
    "Make the last ground edit again with another seed, in the same step of Undo. Hills, gullies or bumps keep their place and size. New ground and weather run a step a frame: terrain.state says how far, and terrain.stop with `keep` false brings the last one back. REFUSED when the last step has no seed (it takes regenerate, erode, a cave, or a noise or cliff stroke), or while something is under way",
    r#"{}"#,
    STATE_RESULT,
    r#"{}"#,
);

const LOOK: MethodDef = def(
    m::TERRAIN_LOOK,
    "Lay layers over the ground for a kind of land, of the ground and cliffs the disc's levels have there. The rules that go with it put rock where it is steep, sand by the water and so on. What was painted by hand stays. `missing` is what the look would use as well and no level has. One step of Undo",
    r#"{"look":"grass_and_rock|island|sand|desert|snow|forerunner_floor"}"#,
    r#"{"missing":"[string]","layers":"[{material,shown,share,rules}]"}"#,
    r#"{"look":"grass_and_rock"}"#,
);

const UNDO: MethodDef = def(
    m::TERRAIN_UNDO,
    "Undo the last step of the ground, or with `redo` do it again. The ground has its own steps, whatever tool is in hand. REFUSED with nothing to undo or while something is under way",
    r#"{"redo?":"boolean"}"#,
    STATE_RESULT,
    r#"{}"#,
);

const STOP: MethodDef = def(
    m::TERRAIN_STOP,
    "Stop the weather or the new ground where it is. What is done so far is one step of Undo, or with `keep` false the ground goes back to how it was. `stopped` is false when nothing was running",
    r#"{"keep?":"boolean (default true)"}"#,
    r#"{"stopped":"boolean"}"#,
    r#"{}"#,
);

const TOOL: MethodDef = def(
    m::TERRAIN_TOOL,
    "Take Ground or Paint in hand and set its brush, as the strip and the panes do. `hand` is ground, paint or none. `tool` is one of Ground's (raise, dig, cut_out, cliff, hole, cave, smooth, flatten, ramp, roughen, erode, new_land, copy, pull_up, slice, mirror, water, edge, lock) or, with Paint, brush, eraser, fill, blend, stamp or pick. `size` is in world units, `strength` and `soft` go from 0 to 1, `layer` counts from 0 at the bottom. With `things` Paint lays things from the palettes: `picked` names all of them (palettes.list ids, 32 at most) and only what the open level holds can be laid. Fields not given stay. NO_DOCUMENT with no level open, INVALID_PARAMS for a tool, a layer or a thing there is not",
    r#"{"hand?":"ground|paint|none","tool?":"string","size?":"number","strength?":"number","soft?":"number","layer?":"integer","things?":"boolean","picked?":"[string]"}"#,
    STATE_RESULT,
    r#"{"hand":"paint","tool":"brush","layer":1,"size":4}"#,
);

pub struct TerrainApi;

impl Provider for TerrainApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![STATE, AT, NEW, TAKE_PLATE, BUILD, DO, CAVE, RESIZE, ADJUST, AGAIN, LOOK, UNDO, STOP, TOOL]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        let run = match method {
            m::TERRAIN_STATE => state_call,
            m::TERRAIN_AT => at,
            m::TERRAIN_NEW => new,
            m::TERRAIN_TAKE_PLATE => take_plate,
            m::TERRAIN_BUILD => build,
            m::TERRAIN_DO => change,
            m::TERRAIN_CAVE => cave,
            m::TERRAIN_RESIZE => resize,
            m::TERRAIN_ADJUST => adjust,
            m::TERRAIN_AGAIN => again,
            m::TERRAIN_LOOK => look,
            m::TERRAIN_UNDO => undo,
            m::TERRAIN_STOP => stop,
            m::TERRAIN_TOOL => tool,
            _ => return None,
        };
        Some(level(app).and_then(|()| run(app, &p)).inspect(|_| {
            // No frame need come before the next call.
            app.terrain_along();
        }))
    }
}

fn invalid(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, why)
}

fn refused(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::REFUSED, why)
}

/// A level is open, and its ground is being read when it has one.
fn level(app: &mut App) -> Result<(), agent_proto::RpcError> {
    if !app.session.is_open() {
        return Err(err(code::NO_DOCUMENT, "Open a level first"));
    }
    app.desk_mut().terrain_tick();
    app.terrain_along();
    Ok(())
}

fn pair<T: serde::de::DeserializeOwned>(p: &P, k: &str) -> Result<Option<[T; 2]>, agent_proto::RpcError> {
    let read = |v: &Value| serde_json::from_value(v.clone()).map_err(|_| invalid(format!("{k}: expected two numbers, not {v}")));
    p.get(k).map(read).transpose()
}

/// The layers, each with its share of the ground and the rules that lay it.
fn layers(app: &App) -> Vec<Value> {
    let Some(coat) = app.coat() else { return Vec::new() };
    let shares = app.terrain.tally().paint;
    let of = |(at, material): (usize, &ground_edit::Material)| {
        let rules: Vec<_> = coat.rules.iter().filter(|r| r.material == at).collect();
        json!({"material": material.name, "shown": material.shown, "share": shares.get(at), "rules": rules})
    };
    coat.materials.iter().enumerate().map(of).collect()
}

/// The caves, and who goes in each.
fn dug(app: &App) -> Vec<Value> {
    let g = &app.terrain;
    let Some(ground) = g.sheet().map(|s| s.ground()) else { return Vec::new() };
    let (built, thin) = (g.built_caves(), ground.thin_roofs());
    let of = |d: &ground_edit::Dug| {
        let rings = d.lining.rings();
        let lets: serde_json::Map<String, Value> = g.goes_in(d).into_iter().map(|w| (w.name, json!(w.ok))).collect();
        json!({
            "id": d.cave.id,
            "width": d.cave.width,
            "height": d.cave.height,
            "room": d.cave.room,
            "length": caves::length(d),
            "openings": d.lining.mouths().iter().map(|m| rings[(m[0] + m[1]) / 2].at).collect::<Vec<_>>(),
            "lets_in": lets,
            "roof_gone": thin.iter().find(|(id, _)| *id == d.cave.id).map(|(_, at)| at),
            "in_map": built.contains(&d.cave),
        })
    };
    ground.caves().iter().map(of).collect()
}

/// The weather or new land under way.
fn running(app: &App) -> Value {
    app.terrain.running().map_or(Value::Null, |(name, done, of)| json!({"name": name, "done": done, "of": of}))
}

fn state(app: &App) -> Value {
    let g = &app.terrain;
    let ground = g.sheet().map(|sheet| {
        let (ground, recipe, tally) = (sheet.ground(), sheet.recipe(), g.tally());
        let climbs: serde_json::Map<String, Value> = tally.steep.iter().map(|(who, part)| (who.clone(), json!(part))).collect();
        json!({
            "at": ground.at().map(|c| f64::from(c) * ground_edit::sheet::SIZE),
            "blocks": ground.blocks(),
            "size": ground.size(),
            "of": MAX_BLOCKS,
            "z": recipe.z,
            "water": ground.water(),
            "layers": layers(app),
            "steps": recipe.steps.len(),
            "last": recipe.steps.last().map(|s| s.name.as_str()),
            "holes": tally.holes,
            "caves": dug(app),
            "cannot_climb": climbs,
            "counted": tally.whole,
            "in_map": g.as_built(),
        })
    });
    let hand = match app.world_tool() {
        WorldTool::Ground => Some("ground"),
        WorldTool::Paint => Some("paint"),
        _ => None,
    };
    let paints = hand == Some("paint");
    let brush = if paints { g.flow } else { g.shape };
    json!({
        "map": app.session.map_name(),
        "ground": ground,
        "plate": app.terrain_plates().iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
        "opening": g.opening().map(|(done, of)| json!({"done": done, "of": of})),
        "running": running(app),
        "problem": g.problem(),
        "game_refused": g.game_refused,
        "built_stays": g.built_stays,
        "tool": {
            "hand": hand,
            "tool": if paints { g.coat.id() } else { g.tool.id() },
            "size": brush.size,
            "strength": brush.strength,
            "soft": brush.soft,
            "layer": g.layer,
            "things": app.paints_things(),
            "picked": g.picked.ids,
        },
        "handles": g.grips().iter().map(|grip| json!({"handle": grip.which.id(), "at": grip.at})).collect::<Vec<_>>(),
        "can_undo": g.can_undo(),
        "can_redo": g.can_redo(),
    })
}

fn state_call(app: &mut App, p: &P) -> Reply {
    let offers = p.has("offers") && p.bool("offers")?;
    // A map whose block-out does not read has no plate to name.
    let _ = app.terrain_see_plates();
    let mut out = state(app);
    if offers {
        let of = |name: &String| {
            let listed = ground_edit::materials::source(name);
            let kind = listed.map(|s| s.kind).or_else(|| Kind::of(name));
            json!({"material": name, "title": material_words(name), "kind": kind.map(Kind::words), "from": listed.map(|s| s.map)})
        };
        out["offers"] = app.coat_offers().iter().map(of).collect();
    }
    Ok(out)
}

fn at(app: &mut App, p: &P) -> Reply {
    let place: [f32; 2] = pair(p, "at")?.ok_or_else(|| invalid("at: expected [x, y]"))?;
    let radius = p.opt_f32("radius")?.unwrap_or(6.0);
    if !(radius > 0.0 && radius <= ground_edit::brush::MAX_RADIUS) {
        return Err(invalid(format!("radius: above 0, {} at most", ground_edit::brush::MAX_RADIUS)));
    }
    // A level just opened reads its ground over a few frames: until then it
    // says so, not that it has none.
    if app.terrain.sheet().is_none() {
        app.desk_mut().terrain_ready().map_err(refused)?;
    }
    let Some(sheet) = app.terrain.sheet() else {
        return Err(refused(no_sheet(app.session.map_name().unwrap_or("This level"))));
    };
    let ground = sheet.ground();
    let point = ground.at_place(place).ok_or_else(|| invalid(format!("{place:?} is off the ground sheet")))?;
    let layer = ground.material_at(place).and_then(|n| ground.paint().materials.get(n)).map(|m| m.name.as_str());
    let shape = ground.relief(place, radius);
    Ok(json!({"z": point.z, "normal": point.normal, "slope": point.slope, "layer": layer, "shape": shape}))
}

fn new(app: &mut App, p: &P) -> Reply {
    let has = app.terrain.sheet().is_some() || app.terrain.opening().is_some();
    if has && !(p.has("replace") && p.bool("replace")?) {
        return Err(refused("this level has a ground sheet: `replace` throws it away, and that cannot be undone"));
    }
    if app.terrain.busy() && app.terrain.opening().is_none() {
        return Err(refused("the ground is still changing"));
    }
    let look = match p.opt_str("look")? {
        None => Some(Look::FIRST),
        Some("none") => None,
        Some(name) => Some(named(name)?),
    };
    let take = p.has("take_plate") && p.bool("take_plate")?;
    if take {
        app.terrain_see_plates().map_err(refused)?;
        if app.terrain_plates().is_empty() {
            return Err(refused("take_plate: this level has no floor plate"));
        }
    }
    let first = app.terrain_first_sheet(take);
    let recipe = Recipe {
        at: pair(p, "at")?.unwrap_or(first.at),
        blocks: pair(p, "blocks")?.unwrap_or(first.blocks),
        z: p.opt_f32("z")?.unwrap_or(first.z),
        steps: Vec::new(),
        pools: Vec::new(),
    };
    let recipe = match look {
        Some(look) => recipe.dressed(look).map_err(|e| invalid(e.to_string()))?,
        None => recipe,
    };
    app.desk_mut().terrain_lay(recipe).map_err(refused)?;
    if take {
        app.terrain_take_plates().map_err(refused)?;
    }
    // Its one step, the look, may take a frame or two to be there.
    for _ in 0..4 {
        app.desk_mut().terrain_tick();
        if app.terrain.opening().is_none() {
            break;
        }
    }
    Ok(state(app))
}

fn take_plate(app: &mut App, _p: &P) -> Reply {
    Ok(json!({"taken": app.terrain_take_plates().map_err(refused)?}))
}

fn build(app: &mut App, _p: &P) -> Reply {
    app.terrain_build().map_err(super::structure::rpc)?;
    super::structure::built(app)
}

fn change(app: &mut App, p: &P) -> Reply {
    let given = p.get("ops").and_then(Value::as_array).ok_or_else(|| invalid("ops: expected a list of changes"))?;
    if !(1..=MOST_OPS).contains(&given.len()) {
        return Err(invalid(format!("ops: 1 to {MOST_OPS}, not {}", given.len())));
    }
    let read = |(n, v): (usize, &Value)| serde_json::from_value::<Op>(v.clone()).map_err(|e| invalid(format!("ops[{n}]: {e}")));
    let ops: Vec<Op> = given.iter().enumerate().map(read).collect::<Result<_, _>>()?;
    let given_name = p.opt_str("name")?;
    if given_name.is_some_and(|n| n.trim().is_empty() || n.chars().count() > 64) {
        return Err(invalid("name: 1 to 64 characters"));
    }
    app.desk_mut().terrain_ready().map_err(refused)?;
    let runs = |op: &Op| match op {
        Op::Erode(_) => Some("Erode"),
        Op::Regenerate(_) => Some("New ground"),
        _ => None,
    };
    if let Some(plain) = ops.iter().find_map(runs) {
        let [op] = &ops[..] else {
            return Err(invalid("ops: an erode or a regenerate goes alone: it takes many frames"));
        };
        app.desk_mut().terrain_run(given_name.unwrap_or(plain), op).map_err(invalid)?;
        return Ok(state(app));
    }
    let kind = given[0]["op"].as_str().unwrap_or("change").replace('_', " ");
    let name = given_name.map_or(kind, str::to_owned);
    let asked = |k: &str| Ok::<_, agent_proto::RpcError>(p.has(k) && p.bool(k)?);
    let along = Along { swap: !p.has("swap_teams") || p.bool("swap_teams")?, volumes: asked("volumes")?, squads: asked("squads")? };
    if !asked("things")? {
        if along.volumes || along.squads {
            return Err(invalid("volumes and squads go along with `things`: give that too"));
        }
        let mirror = ops.clone();
        app.desk_mut().terrain_do(&name, ops).map_err(invalid)?;
        app.water_flooded().map_err(invalid)?;
        let caves = app.terrain.caves_left(&mirror);
        let mut out = state(app);
        if !caves.is_empty() {
            out["caves_left_out"] = json!(caves);
        }
        return Ok(out);
    }
    let mirror = ops.clone();
    let done = app.desk_mut().terrain_do_halves(&name, ops, along).map_err(invalid)?;
    let went = app.terrain_along();
    let caves = app.terrain.caves_left(&mirror);
    let mut out = state(app);
    let count = |c: Count| json!({"copied": c.copied, "taken": c.taken});
    out["things"] = json!({
        "copied": done.copied, "taken": done.taken, "left_out": done.left_out, "flocks_left_out": done.flocks_out, "kept": done.kept,
        "water": count(went.waters), "buildings": count(went.buildings), "brushes": count(went.brushes), "stays": went.stays,
    });
    if !caves.is_empty() {
        out["caves_left_out"] = json!(caves);
    }
    Ok(out)
}

fn named(name: &str) -> Result<Look, agent_proto::RpcError> {
    serde_json::from_value(json!(name))
        .map_err(|_| invalid(format!("look: grass_and_rock, island, sand, desert, snow or forerunner_floor, not {name:?}")))
}

fn look(app: &mut App, p: &P) -> Reply {
    let missing = app.coat_look(named(p.str("look")?)?).map_err(refused)?;
    Ok(json!({"missing": missing, "layers": layers(app)}))
}

/// The most places a cave's path is given by.
const MOST_PLACES: usize = 256;

fn cave(app: &mut App, p: &P) -> Reply {
    let path: Vec<[f32; 2]> = match p.get("path") {
        None => Vec::new(),
        Some(v) => serde_json::from_value(v.clone()).map_err(|_| invalid("path: expected a list of [x, y]"))?,
    };
    if path.len() > MOST_PLACES {
        return Err(invalid(format!("path: {MOST_PLACES} places at most")));
    }
    let id = p.opt_str("id")?.map(str::to_owned);
    let usual = CaveWays::default();
    let wide = p.opt_f32("width")?.unwrap_or(usual.wide);
    if p.bool("fill")? {
        if path.is_empty() && id.is_none() {
            return Err(invalid("fill: say where, by a path or the id of a cave"));
        }
        app.desk_mut().terrain_ready().map_err(refused)?;
        app.desk_mut().terrain_uncave(&path, wide, id.as_deref()).map_err(invalid)?;
        return Ok(state(app));
    }
    if path.len() < 2 {
        return Err(invalid("path: 2 places or more, from the opening inwards"));
    }
    let end = match p.opt_str("end")? {
        None => usual.end,
        Some(id) => End::from_id(id).ok_or_else(|| invalid(format!("end: chamber, wall or opening, not {id:?}")))?,
    };
    let ways = CaveWays {
        wide,
        high: p.opt_f32("height")?.unwrap_or(usual.high),
        deep: p.opt_f32("deeper")?.unwrap_or(usual.deep),
        end,
        room: p.opt_f32("room")?.unwrap_or(usual.room),
        rough: p.opt_f32("rough")?.unwrap_or(usual.rough),
    };
    app.desk_mut().terrain_ready().map_err(refused)?;
    app.desk_mut().terrain_cave(&path, ways, id).map_err(invalid)?;
    Ok(state(app))
}

fn resize(app: &mut App, p: &P) -> Reply {
    let side = |k: &str| match p.get(k) {
        None => Ok(0),
        Some(v) => v.as_i64().and_then(|n| i32::try_from(n).ok()).ok_or_else(|| invalid(format!("{k}: a whole number of blocks, not {v}"))),
    };
    let added = [[side("west")?, side("east")?], [side("south")?, side("north")?]];
    if added == [[0; 2]; 2] {
        return Err(invalid("say how many blocks to add to the west, the east, the south or the north, or below 0 to take away"));
    }
    let dry_run = p.has("dry_run") && p.bool("dry_run")?;
    app.desk_mut().terrain_ready().map_err(refused)?;
    let Some(now) = app.terrain.sheet().map(|s| Resize::of(s.ground())) else { return Err(refused("this level has no ground sheet")) };
    let to = edges::with(now, added).ok_or_else(|| invalid("nothing would be left of the ground there is"))?;
    let loses = app.desk_mut().terrain_loses(to).map_err(invalid)?;
    if !dry_run {
        app.desk_mut().terrain_resize(to).map_err(refused)?;
    }
    let [lo, hi] = to.corners();
    Ok(json!({
        "at": lo,
        "blocks": to.blocks,
        "size": [hi[0] - lo[0], hi[1] - lo[1]],
        "loses": {"blocks": loses.ground.blocks, "caves": loses.ground.caves, "openings": loses.ground.joins, "things": loses.things},
        "running": running(app),
    }))
}

fn adjust(app: &mut App, p: &P) -> Reply {
    let id = p.str("handle")?;
    let which = Which::from_id(id).ok_or_else(|| {
        let ids = Which::ALL.map(Which::id).join(", ");
        invalid(format!("handle: one of {ids} or point_N, not {id:?}"))
    })?;
    let to: [f32; 3] = p.get("to").and_then(|v| serde_json::from_value(v.clone()).ok()).ok_or_else(|| invalid("to: expected [x, y, z]"))?;
    app.desk_mut().terrain_adjust(which, to).map_err(refused)?;
    Ok(state(app))
}

fn again(app: &mut App, _p: &P) -> Reply {
    app.desk_mut().terrain_again().map_err(refused)?;
    Ok(state(app))
}

fn undo(app: &mut App, p: &P) -> Reply {
    let redo = p.has("redo") && p.bool("redo")?;
    app.desk_mut().terrain_ready().map_err(refused)?;
    if !(if redo { app.terrain.can_redo() } else { app.terrain.can_undo() }) {
        return Err(refused(if redo { "nothing to redo" } else { "nothing to undo" }));
    }
    app.desk_mut().terrain_undo_redo(!redo);
    Ok(state(app))
}

fn stop(app: &mut App, p: &P) -> Reply {
    let keep = !p.has("keep") || p.bool("keep")?;
    let mut desk = app.desk_mut();
    Ok(json!({"stopped": if keep { desk.terrain_stop() } else { desk.terrain_cancel() }}))
}

fn part(p: &P, k: &str) -> Result<Option<f32>, agent_proto::RpcError> {
    match p.opt_f32(k)? {
        Some(v) if !(0.0..=1.0).contains(&v) => Err(invalid(format!("{k}: 0 to 1, not {v}"))),
        v => Ok(v),
    }
}

fn tool(app: &mut App, p: &P) -> Reply {
    let hand = match p.opt_str("hand")? {
        None => None,
        Some("ground") => Some(WorldTool::Ground),
        Some("paint") => Some(WorldTool::Paint),
        Some("none") => Some(WorldTool::Select),
        Some(other) => return Err(invalid(format!("hand: ground, paint or none, not {other:?}"))),
    };
    // Everything is read before anything changes.
    let paints = hand.unwrap_or(app.world_tool()) == WorldTool::Paint;
    let (mut shape, mut coat) = (None, None);
    if let Some(id) = p.opt_str("tool")? {
        if paints {
            coat = Some(CoatTool::from_id(id).ok_or_else(|| invalid(format!("tool: brush, eraser, fill, blend, stamp or pick, not {id:?}")))?);
        } else {
            let ids = ShapeTool::ALL.map(ShapeTool::id).join(", ");
            shape = Some(ShapeTool::from_id(id).ok_or_else(|| invalid(format!("tool: one of {ids}, not {id:?}")))?);
        }
    }
    let size = p.opt_f32("size")?;
    let most = ground_edit::brush::MAX_RADIUS;
    if size.is_some_and(|v| !(crate::app::terrain::LEAST..=most).contains(&v)) {
        return Err(invalid(format!("size: {} to {most} world units", crate::app::terrain::LEAST)));
    }
    let (strength, soft) = (part(p, "strength")?, part(p, "soft")?);
    let layer = p.opt_usize("layer")?;
    let have = app.coat().map_or(0, |c| c.materials.len());
    if let Some(n) = layer.filter(|n| *n >= have) {
        return Err(invalid(format!("layer: there is no layer {n}, the ground has {have} (of {LAYERS} at most)")));
    }
    let things = p.has("things").then(|| p.bool("things")).transpose()?;
    let picked = match p.get("picked") {
        None => None,
        Some(v) => {
            let ids: Vec<String> = serde_json::from_value(v.clone()).map_err(|_| invalid("picked: expected a list of ids"))?;
            if ids.len() > THINGS {
                return Err(invalid(format!("picked: {THINGS} at most")));
            }
            Some(ids)
        }
    };

    if let Some(ids) = picked {
        let was = std::mem::take(&mut app.terrain.picked.ids);
        app.sync_tags();
        for id in &ids {
            if let Err(why) = app.paint_pick(id, true) {
                app.terrain.picked.ids = was;
                return Err(invalid(format!("picked: {id}: {why}")));
            }
        }
        if ids.is_empty() {
            app.paint_pick("", false).map_err(refused)?;
        }
    }
    if let Some(hand) = hand {
        app.take_world_tool(hand).map_err(refused)?;
    }
    if paints && (things.is_some() || p.has("picked")) {
        app.paint_hold(things).map_err(refused)?;
    }
    let g = &mut app.terrain;
    g.tool = shape.unwrap_or(g.tool);
    g.coat = coat.unwrap_or(g.coat);
    g.layer = layer.unwrap_or(g.layer);
    let brush = if paints { &mut g.flow } else { &mut g.shape };
    brush.size = size.unwrap_or(brush.size);
    brush.strength = strength.unwrap_or(brush.strength);
    brush.soft = soft.unwrap_or(brush.soft);
    Ok(state(app))
}
