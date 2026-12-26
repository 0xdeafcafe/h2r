//! `place.*` (docs/apps/studio/editor-scenario.md, "Scatter", "The brush",
//! "From another map" and "Launchers"): the Scenario lens's Scatter and
//! Launcher sections as socket calls, the same functions the sections call
//! (`app::place_tools`, `app::place_bring`). `preview` answers what a call would do and
//! changes nothing.

use ::tags::repo::TagKey;
use ::workspace::edits::key_text;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::brush_tool::{self, KEEP_CLEAR};
use crate::app::place_bring::Thing;
use crate::app::place_tools::{AreaKind, Item, LauncherInfo, LauncherPlan};
use crate::viewport::brush::{Brush, Piece, Water};
use crate::viewport::launch::{self, Axis};
use crate::viewport::scatter::{self, Amount, Region, Spec, Yaw};

const SCATTER: MethodDef = def(
    m::PLACE_SCATTER,
    "Scatter many entries of one palette item over an area (docs/apps/studio/editor-scenario.md, \"Scatter\"): `item` ({block, palette?, like?}: the block's palette entry, default 0, or a copy of entry `like`, which a block with no palette needs; or {tag}: `tag:<group>:<path>` of the open level, placed by the palette entry that lists it; one no palette lists gets its entry in the same undo step; a decorator set's lays its plants, which go in no block, \"Plants\"), or `items`, a brush of 1 to 32 things (each an item, with `weight` how often it comes against the others, default 1; `size` [least, most] scale, where the block has one; and `radius`, the room it takes across the floor at its own size, default half its model's width: two never overlap), `area` ({box: {min, max}}, {circle: {center, radius, height?}}, {volume: i} a trigger volume, {flag: i} a netgame flag's area, or {stroke: {points, radius, height?}} where a brush was drawn, reaching `height` over and under its path, default its radius and at least 2), `slope` ([least, most] degrees of the ground from flat), `height` ([lowest, highest] the ground may be), `walls` (never past a wall from where the brush was held, nor standing in one), `water` (keep out of the level's own water and what the Water tool placed), `keep_clear` (world units kept from spawns, flags, netgame weapons and paths); the last three are on, `keep_clear` at 1.5, for `items` or a stroke and off otherwise, `count` or `density` (per 100 square world units of the area's floor; default count 20; at most 500, or 4000 when all it lays is plants), `spacing` (the least distance across the floor between two points, world units, default 1: a Poisson disc), `yaw` (\"random\", the default, or degrees), `align` (\"upright\", the default, or \"normal\": tilt to the surface), `scale_jitter` (0 to 0.9; scale 1 ± it, where the block has a scale), `ground` (default true: rest on the first surface below the area's top, a point with none left out; false: at the area's floor), `avoid` (keep this far from other placements, world units, default 0) and `seed` (default 1; the same seed repeats the points). `bring: true` lets a `tag` be one another map holds (without it that is REFUSED, naming the maps): everything it needs goes into the edit target package as one change, `brings` counts it, and the points wait (`waiting`, place.waiting) until the level is opened again with that package, when place.settle places them as one undo step; place.unbring takes it all back. `preview: true` answers the points and changes nothing; otherwise they are added as one undo step and selected. REFUSED when no point fits or the block cannot take them all (growth off, the engine's limit); INVALID_PARAMS for a bad item or area",
    r#"{"item?":"{block:string, palette?:integer, like?:integer} | {tag:string, block?:string}","items?":"[item + {weight?:number, size?:[least,most], radius?:number}] (instead of item)","area":"{box:{min:[x,y,z],max:[x,y,z]}}|{circle:{center:[x,y,z],radius:number,height?:number}}|{volume:integer}|{flag:integer}|{stroke:{points:[[x,y,z]],radius:number,height?:number}}","slope?":"[least,most] degrees","height?":"[lowest,highest]","walls?":"boolean","water?":"boolean","keep_clear?":"number","count?":"integer","density?":"number","spacing?":"number","yaw?":"\"random\"|number (degrees)","align?":"upright|normal","scale_jitter?":"number","ground?":"boolean","avoid?":"number","seed?":"integer","bring?":"boolean","preview?":"boolean"}"#,
    r#"{"block":"string|null (null when the items go in several blocks, \"plants\" for a decorator set's)","points":"[{position:[x,y,z],ypr:[yaw,pitch,roll] degrees,scale,item (which of items),block}]","plants":"integer (points that are plants)","wanted":"integer","no_ground":"integer","crowded":"integer","steep":"integer","outside":"integer","walled":"integer","wet":"integer","kept":"integer","short":"string|null","seed":"integer","reroll":"integer (the seed Re-roll would draw next)","placed":"[integer]|null (each point's new entry in its block, plants left out; null on a preview and for a stroke that waits)","brings":"[{tag,from,package,adds:integer (tags),raw_bytes:integer,ok,problems:[string]}]","waiting":"{id,map,package,changes:[string]}|null"}"#,
    r#"{"item":{"block":"weapons","palette":0},"area":{"box":{"min":[0,0,0],"max":[10,10,4]}},"count":5,"spacing":1,"ground":false,"seed":7,"preview":true}"#,
);

const BRUSH: MethodDef = def(
    m::PLACE_BRUSH,
    "Put a brush in the person's hand (docs/apps/studio/editor-scenario.md, \"Painting\"): a drag on the World viewport paints it, each stroke one undo step, with what a touch would lay shown under the pointer. It places nothing itself: place.scatter with `area.stroke` lays a stroke from here. `item` or `items` say what it lays (as place.scatter takes them, from the open level), else it keeps what it has; `radius` (0.25 to 50 world units), `density` (per 100 square world units), `slope` ([least, most] degrees) and `height` ([lowest, highest]), null for no limit. It keeps off walls, water, spawns and paths. `on: false` puts it away. `problem` says why it cannot lay as it is set",
    r#"{"item?":"as place.scatter","items?":"as place.scatter","radius?":"number","density?":"number","slope?":"[least,most]|null","height?":"[lowest,highest]|null","on?":"boolean (default true)"}"#,
    r#"{"on":"boolean","radius":"number","density":"number","slope":"[least,most]|null","height":"[lowest,highest]|null","lays":"[{block (\"plants\" for a decorator set),palette:integer|null,like:integer|null,weight,radius,size:[least,most]}]","problem":"string|null"}"#,
    r#"{"items":[{"block":"weapons","palette":0}],"radius":4,"density":10}"#,
);

const PLANTS: MethodDef = def(
    m::PLACE_PLANTS,
    "The plants laid on the open level from its decorator sets (docs/apps/studio/editor-scenario.md, \"Plants\"), besides the ones it shipped with: how many of each set, and the package their document is in. place.scatter lays them (an item whose `tag` is a decorator set), place.unplant takes them off. The game draws them once the package is built. `refusal` says why none can be laid on this level",
    "{}",
    r#"{"count":"integer","sets":"[{tag:string,count:integer}]","package":"string|null","refusal":"string|null"}"#,
    "{}",
);

const UNPLANT: MethodDef = def(
    m::PLACE_UNPLANT,
    "Take laid plants off an `area` (a box, a circle or a stroke, as place.scatter takes it), those of decorator set `tag` alone when it is given, as one undo step. The plants the level shipped with stay",
    r#"{"area":"{box:{min:[x,y,z],max:[x,y,z]}}|{circle:{center:[x,y,z],radius:number,height?:number}}|{stroke:{points:[[x,y,z]],radius:number,height?:number}}","tag?":"string"}"#,
    r#"{"taken":"integer","left":"integer"}"#,
    r#"{"area":{"circle":{"center":[0,0,0],"radius":4}}}"#,
);

const WAITING: MethodDef = def(
    m::PLACE_WAITING,
    "The strokes of other maps' things that wait for the open level (docs/apps/studio/editor-scenario.md, \"From another map\"): what each lays, the package its tags are in and the changes that brought them, its points, and `ready` once the level holds every tag",
    "{}",
    r#"{"waiting":"[{id,map,package,changes:[string],tags:[string],brought:[string],points:[{position,ypr,scale,item}],ready:boolean,lacks:[string]}]"}"#,
    "{}",
);

const SETTLE: MethodDef = def(
    m::PLACE_SETTLE,
    "Place the strokes that wait for the open level (or stroke `id`), each as one undo step. One whose tags the level still lacks waits on, and `why` says which: open the level again with the package on",
    r#"{"id?":"string"}"#,
    r#"{"settled":"[{id,placed:[{block,index}]|null,why:string|null}]","waiting":"integer (strokes still waiting)"}"#,
    "{}",
);

const UNBRING: MethodDef = def(
    m::PLACE_UNBRING,
    "Forget waiting stroke `id` and take the tags it brought back out of its package. Tags another waiting stroke needs stay until that one goes. REFUSED, with why, when a later change of the package wrote over them",
    r#"{"id":"string"}"#,
    r#"{"id":"string","package":"string","kept_for_another":"boolean","waiting":"integer"}"#,
    r#"{"id":"stroke-1"}"#,
);

const LAUNCHER: MethodDef = def(
    m::PLACE_LAUNCHER,
    "Aim a launcher (a placed gravity lift, jump pad or any object that turns) at a point (docs/apps/studio/editor-scenario.md, \"Launchers\"): solve the launch from it to `target` under the game's gravity (`gravity`, default 4.1712594 world units/s²), stepped at 30 ticks a second, with the apex `apex` world units over the higher end (default a quarter of the distance across the floor), and sweep the arc against the level. Unless `preview`, turn the launcher so its push `axis` (\"up\", the default, or \"forward\") points along the launch (one undo step), and write the speed into the phantom type its physics model's materials name (`phmo` phantom_types[i].direction_max_velocity, one tag undo step; every placement of the same object shares it, `shared` counts the others). `why` says why the speed was not written (no physics model, no phantom type, no edit target). REFUSED for a placement that cannot turn and for a flight past 10 s",
    r#"{"block?":"string (default scenery)","index":"integer","target":"[x,y,z]","apex?":"number","axis?":"up|forward","gravity?":"number","preview?":"boolean"}"#,
    r#"{"block":"string","index":"integer","from":"[x,y,z]","target":"[x,y,z]","apex":"number (height)","velocity":"[x,y,z]","speed":"number","direction":"[x,y,z]","elevation":"number (degrees)","flight":"number (seconds)","ypr":"[yaw,pitch,roll] degrees","path":"[[x,y,z]] (one a tick)","clear":"boolean","blocked_at":"[x,y,z]|null","phmo":"string|null","phantom_type":"integer|null","phantom":"{direction_acceleration,direction_max_velocity}|null","shared":"integer","written":"{rotation,speed}|null","why":"string|null","warning":"string|null"}"#,
    r#"{"block":"weapons","index":0,"target":[10,0,0],"apex":2,"preview":true}"#,
);

const SLIDE: MethodDef = def(
    m::PLACE_SLIDE,
    "Slide placements along the ground (docs/apps/studio/editor-scenario.md, \"Move along the ground\"), as the move gizmo does in slide mode: the pointer's surface (the level, and other placements' boxes, never the moved ones') takes the primary's x and y, and each placement keeps its height above the ground it stood over. Give the pointer as `to` (a point: the surface straight below it, from half a unit above, is what the pointer meets), `path` (several such points, one drag), or `screen` ([u, v], each 0 to 1 over the viewport's picture, x right, y down). `ids` ([{block, index}]) selects what moves, else the selection moves. `align` (default the `ground_align` tool option) tilts a placement that turns to the surface's normal; `grid` rounds x and y to a step. The whole call, a path included, is one undo step. REFUSED when the pointer meets nothing, or nothing is selected",
    r#"{"ids?":"[{block:string,index:integer}]","to?":"[x,y,z]","path?":"[[x,y,z]]","screen?":"[u,v]","align?":"boolean","grid?":"number > 0"}"#,
    r#"{"moved":"integer","steps":"integer","position":"[x,y,z] (the primary's)","ypr":"[yaw,pitch,roll] degrees (the primary's)","ground":"[x,y,z] (the surface the pointer last met)"}"#,
    r#"{"to":[1,0,1]}"#,
);

pub struct PlaceApi;

impl Provider for PlaceApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![SCATTER, BRUSH, PLANTS, UNPLANT, WAITING, SETTLE, UNBRING, LAUNCHER, SLIDE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::PLACE_SCATTER => Some(scatter_call(app, &p)),
            m::PLACE_BRUSH => Some(brush_call(app, &p)),
            m::PLACE_PLANTS => Some(plants_call(app)),
            m::PLACE_UNPLANT => Some(unplant_call(app, &p)),
            m::PLACE_WAITING => Some(waiting_call(app)),
            m::PLACE_SETTLE => Some(settle_call(app, &p)),
            m::PLACE_UNBRING => Some(unbring_call(app, &p)),
            m::PLACE_LAUNCHER => Some(launcher_call(app, &p)),
            m::PLACE_SLIDE => Some(slide_call(app, &p)),
            _ => None,
        }
    }
}

fn invalid(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, why)
}

fn refused(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::REFUSED, why)
}

fn degrees(v: [f32; 3]) -> Value {
    json!(v.map(f32::to_degrees))
}

/// The most things one brush lays.
const MOST_ITEMS: usize = 32;

/// What to scatter: `item`, or `items` with how often, how big and how wide
/// each is. An item is `{block, palette?, like?}`, or `{tag, block?}`, the
/// palette entry that places the tag (as a drop on the viewport places it,
/// `App::palette_slot`).
///
/// With `bring`, a `tag` another map holds is a thing too.
fn things_of(app: &App, p: &P) -> Result<(Vec<Thing>, Vec<Piece>), agent_proto::RpcError> {
    let bring = p.bool("bring")?;
    let catalogue = app.palettes.known();
    let list = match (p.get("item"), p.get("items")) {
        (Some(v), None) => return Ok((vec![thing_from(app, v, "item", bring)?], Vec::new())),
        (None, Some(v)) => v
            .as_array()
            .filter(|a| (1..=MOST_ITEMS).contains(&a.len()))
            .ok_or_else(|| invalid(format!("items: a list of 1 to {MOST_ITEMS}")))?,
        (Some(_), Some(_)) => return Err(invalid("give item or items, not both")),
        (None, None) => return Err(invalid("item is required: {block, palette?, like?} or {tag, block?}")),
    };
    let mut things = Vec::new();
    let mut pieces = Vec::new();
    for (i, v) in list.iter().enumerate() {
        let name = format!("items[{i}]");
        let thing = thing_from(app, v, &name, bring)?;
        let block = thing_block(app, &thing)?;
        let over = P(v);
        let scale = pair(&over, "size")?;
        if let Some(block) = block
            && scale.is_some()
            && scenario_edit::layout::block(block).role(scenario_edit::Role::Scale).is_none()
        {
            return Err(invalid(format!(
                "{name}.size: a {} placement has no scale: it comes at its own size",
                super::params::block_name(block)
            )));
        }
        pieces.push(Piece {
            weight: over.opt_f32("weight")?.unwrap_or(1.0),
            radius: match (over.opt_f32("radius")?, &thing) {
                (Some(r), _) => r,
                (None, Thing::Here(item)) => app.desk().brush_radius(item),
                // Its model is not read before it is in the level: the
                // disc's catalogue knows its size, where there is one.
                (None, Thing::Foreign(_)) if block.is_none() => 0.0,
                (None, Thing::Foreign(key)) => catalogue
                    .and_then(|c| c.get(&format!("tag:{}", key_text(key))))
                    .map_or(0.0, level_palettes::Entry::footprint),
            },
            scale: scale.unwrap_or([1.0; 2]),
        });
        things.push(thing);
    }
    Ok((things, pieces))
}

/// The thing `v` names: [`item_from`], or a tag only another map holds.
fn thing_from(app: &App, v: &Value, name: &str, bring: bool) -> Result<Thing, agent_proto::RpcError> {
    let params = P(v);
    let asset = if v.is_object() { params.opt_str("tag")? } else { None };
    if let Some(id) = asset.filter(|a| a.starts_with("level:")) {
        let entry = app.palettes.known().and_then(|c| c.get(id));
        return Err(refused(match (entry, entry.and_then(|e| e.recipe.as_ref())) {
            (Some(e), Some(r)) => format!(
                "{} is part of a level's own geometry, so a brush cannot lay it: it is built as the structure {}",
                e.name, r.key
            ),
            (Some(e), None) => format!("{} is a piece of its level's ground, not a loose thing", e.name),
            (None, _) => format!("no {id} in the palettes"),
        }));
    }
    let Some((key, maps)) = asset.and_then(|a| app.foreign_tag(a)) else {
        return item_from(app, v, name).map(Thing::Here);
    };
    if !bring {
        return Err(refused(format!(
            "{} is in {}, not in the open level: `bring: true` copies it, with what it needs, into {}",
            crate::app::tag_tree::leaf(&key.path),
            maps.join(", "),
            app.patch_package(None)
        )));
    }
    Ok(Thing::Foreign(key))
}

/// The block a thing goes in, or none for plants, which go in no block.
/// REFUSED for a tag no level places.
fn thing_block(app: &App, thing: &Thing) -> Result<Option<scenario_edit::BlockKind>, agent_proto::RpcError> {
    match thing {
        Thing::Here(item) if app.desk().plant_set(item).is_some() => Ok(None),
        Thing::Here(item) => Ok(Some(item.block)),
        Thing::Foreign(key) if key.group.0 == *b"DECR" => app.plants_refusal().map_or(Ok(None), |why| Err(refused(why))),
        Thing::Foreign(key) => app.placing_block(key.group).map(Some).ok_or_else(|| {
            refused(format!(
                "{} is not an object a level places: no palette takes a {} tag",
                crate::app::tag_tree::leaf(&key.path),
                tags::defs::fourcc_text(key.group)
            ))
        }),
    }
}

/// A thing's block, as an answer names it.
fn block_word(block: Option<scenario_edit::BlockKind>) -> String {
    block.map_or_else(|| "plants".into(), |b| super::params::block_name(b).to_string())
}

/// The param `name` as a least and a most.
fn pair(p: &P, name: &str) -> Result<Option<[f32; 2]>, agent_proto::RpcError> {
    let Some(v) = p.get(name) else { return Ok(None) };
    let two: Vec<f32> = v.as_array().map(|a| a.iter().filter_map(|x| x.as_f64().map(|x| x as f32)).collect()).unwrap_or_default();
    match two[..] {
        [lo, hi] if v.as_array().is_some_and(|a| a.len() == 2) => Ok(Some([lo, hi])),
        _ => Err(invalid(format!("{name}: [least, most], not {v}"))),
    }
}

/// The param `name` as true or false, `or` when it is not given.
fn flag(p: &P, name: &str, or: bool) -> Result<bool, agent_proto::RpcError> {
    p.get(name).map_or(Ok(or), |v| v.as_bool().ok_or_else(|| invalid(format!("{name}: true or false, not {v}"))))
}

/// The limits and what is kept clear. A brush of several things, or a
/// stroke, keeps out of walls and water and off spawns and paths unless
/// told; one thing over an area keeps to what it is told.
fn brush_of(
    app: &mut App,
    p: &P,
    pieces: Vec<Piece>,
    region: &Region,
    plants: bool,
) -> Result<Brush, agent_proto::RpcError> {
    let careful = !pieces.is_empty() || matches!(region, Region::Stroke { .. });
    let clear = p.opt_f32("keep_clear")?.unwrap_or(if careful { KEEP_CLEAR } else { 0.0 });
    if clear < 0.0 {
        return Err(invalid("keep_clear: 0 or more"));
    }
    let brush = Brush {
        pieces,
        slope: pair(p, "slope")?,
        height: pair(p, "height")?,
        walls: flag(p, "walls", careful)?,
        keep: if clear > 0.0 { app.desk_mut().brush_keeps(clear) } else { Vec::new() },
        water: if flag(p, "water", careful)? { app.desk_mut().brush_water().map_err(refused)? } else { Water::default() },
        plants,
    };
    brush.problem().map_or(Ok(brush), |why| Err(invalid(why)))
}

/// The item `v` names, the param `name` for what is wrong with it.
pub(super) fn item_from(app: &App, v: &Value, name: &str) -> Result<Item, agent_proto::RpcError> {
    if !v.is_object() {
        return Err(invalid(format!("{name}: expected {{block, palette?, like?}} or {{tag}}, not {v}")));
    }
    let i = P(v);
    if let Some(asset) = i.opt_str("tag")? {
        return tag_item(app, &i, asset);
    }
    let block = i.block()?;
    let like = i.opt_usize("like")?;
    let has_palette = scenario_edit::layout::block(block).role(scenario_edit::Role::PaletteIndex).is_some();
    let palette = match (i.opt_usize("palette")?, like, has_palette) {
        (Some(n), _, _) => Some(n),
        (None, None, true) => Some(0),
        _ => None,
    };
    Ok(Item { block, palette, like, tag: None })
}

/// `item.tag` (`tag:<group>:<path>`, or `<group>:<path>`) as the palette
/// entry that lists it, or the one placing it adds. REFUSED when no palette
/// takes the tag's kind, or another block than `item.block` places it.
fn tag_item(app: &App, i: &P, asset: &str) -> Result<Item, agent_proto::RpcError> {
    let t = crate::app::interact::asset_tag(&app.tags, asset).map_err(refused)?;
    let leaf = crate::app::tag_tree::leaf(&t.name).to_owned();
    if app.session.scenario().is_some_and(|s| s.plant_set(t.id).is_some()) {
        if i.has("block") {
            return Err(refused(format!("{leaf} is a decorator set: its plants go in no block")));
        }
        return app.brush_item(t.id).map_err(refused);
    }
    let Some(slot) = app.palette_slot(t.id) else {
        return Err(refused(format!(
            "{leaf} is not an object a level places: no palette takes a {} tag \
             (tag.search's `placeable` keeps the ones it can place)",
            tags::defs::fourcc_text(t.group)
        )));
    };
    let block = slot.kind;
    if let Some(name) = i.opt_str("block")?
        && super::params::block_kind(name)? != block
    {
        return Err(refused(format!(
            "{leaf} is placed from the {} palette, not {name}'s",
            super::params::block_name(block)
        )));
    }
    Ok(Item {
        block,
        palette: usize::try_from(slot.index).ok(),
        like: None,
        tag: slot.add.map(|_| t.id),
    })
}

fn area_of(app: &App, p: &P) -> Result<Region, agent_proto::RpcError> {
    let v = p.get("area").ok_or_else(|| invalid("area is required: {box}, {circle}, {volume}, {flag} or {stroke}"))?;
    let a = P(v);
    let kinds = ["box", "circle", "volume", "flag", "stroke"];
    let given: Vec<_> = kinds.iter().filter(|k| a.has(k)).collect();
    if given.len() != 1 {
        return Err(invalid(format!("area: give one of box, circle, volume, flag or stroke, not {v}")));
    }
    match *given[0] {
        "stroke" => {
            let s = P(a.get("stroke").unwrap_or(&Value::Null));
            let points: Vec<[f32; 3]> = s
                .get("points")
                .and_then(Value::as_array)
                .filter(|a| !a.is_empty())
                .ok_or_else(|| invalid("area.stroke.points: [[x, y, z], ...], at least one"))?
                .iter()
                .map(|v| super::params::vec3("area.stroke.points", v))
                .collect::<Result<_, _>>()?;
            let radius =
                s.opt_f32("radius")?.filter(|r| *r > 0.0).ok_or_else(|| invalid("area.stroke.radius: a number above 0"))?;
            let height = s.opt_f32("height")?.unwrap_or(brush_tool::reach(radius));
            if height < 0.0 {
                return Err(invalid("area.stroke.height: 0 or more"));
            }
            Ok(Region::stroke(&points, radius, height))
        }
        "box" => {
            let b = P(a.get("box").unwrap_or(&Value::Null));
            let (lo, hi) = (b.vec3("min")?, b.vec3("max")?);
            let min = std::array::from_fn(|k| lo[k].min(hi[k]));
            let max = std::array::from_fn(|k| lo[k].max(hi[k]));
            Ok(Region::Box { min, max })
        }
        "circle" => {
            let c = P(a.get("circle").unwrap_or(&Value::Null));
            let center = c.vec3("center")?;
            let radius = c.opt_f32("radius")?.filter(|r| *r > 0.0).ok_or_else(|| invalid("area.circle.radius: a number above 0"))?;
            let height = match c.opt_f32("height")? {
                Some(h) if h < 0.0 => return Err(invalid("area.circle.height: 0 or more")),
                Some(h) => h,
                None => radius.max(6.0),
            };
            Ok(Region::Circle { center, radius, height })
        }
        "volume" => {
            super::scenario::open(app)?;
            app.scatter_volume(a.usize("volume")?).map_err(invalid)
        }
        _ => {
            super::scenario::open(app)?;
            app.scatter_flag(a.usize("flag")?).map_err(invalid)
        }
    }
}

fn spec_of(p: &P) -> Result<Spec, agent_proto::RpcError> {
    let amount = match (p.opt_usize("count")?, p.opt_f32("density")?) {
        (Some(_), Some(_)) => return Err(invalid("give count or density, not both")),
        (Some(0), None) => return Err(invalid("count: 1 or more")),
        (Some(n), None) => Amount::Count(n),
        (None, Some(d)) if d <= 0.0 => return Err(invalid("density: a number above 0")),
        (None, Some(d)) => Amount::Density(d),
        (None, None) => Amount::Count(20),
    };
    let spacing = p.opt_f32("spacing")?.unwrap_or(1.0);
    if spacing < 0.0 {
        return Err(invalid("spacing: 0 or more"));
    }
    let yaw = match p.get("yaw") {
        None => Yaw::Random,
        Some(Value::String(s)) if s == "random" => Yaw::Random,
        Some(v) => {
            let degrees = v
                .as_f64()
                .filter(|f| f.is_finite())
                .ok_or_else(|| invalid(format!("yaw: \"random\" or degrees, not {v}")))?;
            Yaw::Fixed((degrees as f32).to_radians())
        }
    };
    let align = match p.opt_str("align")? {
        None | Some("upright") => false,
        Some("normal") => true,
        Some(other) => return Err(invalid(format!("align: upright or normal, not {other}"))),
    };
    let scale_jitter = p.opt_f32("scale_jitter")?.unwrap_or(0.0);
    if !(0.0..=scatter::MAX_JITTER).contains(&scale_jitter) {
        return Err(invalid(format!("scale_jitter: 0 to {}", scatter::MAX_JITTER)));
    }
    let ground = match p.get("ground") {
        None => true,
        Some(v) => v.as_bool().ok_or_else(|| invalid(format!("ground: true or false, not {v}")))?,
    };
    let avoid = p.opt_f32("avoid")?.unwrap_or(0.0);
    if avoid < 0.0 {
        return Err(invalid("avoid: 0 or more"));
    }
    let seed = p.opt_u64("seed")?.unwrap_or(1);
    Ok(Spec { amount, spacing, yaw, scale_jitter, align, ground, avoid, seed })
}

/// `place.scatter`.
fn scatter_call(app: &mut App, p: &P) -> Reply {
    super::scenario::open(app)?;
    // `item.tag` names a tag of the open map: its document is read here, not
    // left to the next frame.
    app.sync_tags();
    // A brush of other maps' things takes their sizes from the catalogue. With
    // none, each takes the room its `radius` says.
    let _ = app.palettes.catalogue();
    let (things, pieces) = things_of(app, p)?;
    let blocks = things.iter().map(|t| thing_block(app, t)).collect::<Result<Vec<_>, _>>()?;
    let region = area_of(app, p)?;
    let spec = spec_of(p)?;
    let mut items = Vec::new();
    let mut foreign: Vec<TagKey> = Vec::new();
    for thing in &things {
        match thing {
            Thing::Here(item) => items.push(*item),
            Thing::Foreign(key) if !foreign.contains(key) => foreign.push(key.clone()),
            Thing::Foreign(_) => {}
        }
    }
    if let Some(why) = items.iter().find_map(|item| app.scatter_item_refusal(item)) {
        return Err(invalid(why));
    }
    let brush = brush_of(app, p, pieces, &region, blocks.iter().all(Option::is_none))?;
    let takes = app.takes_preview(&foreign).map_err(refused)?;
    let made = app.desk().brush_points(&spec, &brush, &region);
    let points: Vec<Value> = made
        .points
        .iter()
        .zip(&made.pieces)
        .map(|(pt, i)| {
            json!({
                "position": pt.at, "ypr": degrees(pt.ypr), "scale": pt.scale,
                "item": i, "block": block_word(blocks[*i]),
            })
        })
        .collect();
    let (mut placed, mut waits) = (None, None);
    if !p.bool("preview")? {
        if made.points.is_empty() {
            return Err(refused(made.short().unwrap_or_else(|| "no point fits in the area".into())));
        }
        if takes.is_empty() {
            let new = app.brush_commit(&items, &made.points, &made.pieces).map_err(refused)?;
            placed = Some(new.into_iter().map(|(_, index)| index).collect::<Vec<_>>());
        } else {
            waits = Some(app.stroke_wait(&things, &made, &takes).map_err(refused)?);
        }
    }
    // The window's section shows the same scatter, where it can: it has one
    // thing of the open level and no limits.
    if let ([item], true, true) = (items.as_slice(), foreign.is_empty(), brush == Brush::default()) {
        let item = *item;
        // An entry the scatter added is the palette's from here on.
        let added = placed.is_some();
        let tool = &mut app.place_tools.scatter;
        tool.item = Item { tag: item.tag.filter(|_| !added), ..item };
        tool.region = Some(region);
        if tool.kind == AreaKind::Brush {
            tool.kind = AreaKind::default();
        }
        tool.spec = spec;
        match spec.amount {
            Amount::Count(n) => (tool.count, tool.by_density) = (n, false),
            Amount::Density(d) => (tool.density, tool.by_density) = (d, true),
        }
    }
    let one = blocks.first().filter(|first| blocks.iter().all(|b| b == *first));
    Ok(json!({
        "block": one.map(|b| block_word(*b)),
        "points": points,
        "plants": made.pieces.iter().filter(|i| blocks[**i].is_none()).count(),
        "wanted": made.wanted,
        "no_ground": made.no_ground,
        "crowded": made.crowded,
        "steep": made.steep,
        "outside": made.outside,
        "walled": made.walled,
        "wet": made.wet,
        "kept": made.kept,
        "short": made.short(),
        "seed": spec.seed,
        "reroll": scatter::reroll(spec.seed),
        "placed": placed,
        "brings": takes.iter().map(|t| json!({
            "tag": t.patch.tag,
            "from": t.patch.take.as_ref().map(|take| &take.from),
            "package": t.package,
            "adds": t.closure.iter().map(|(_, r)| r.added_count()).sum::<usize>(),
            "raw_bytes": t.closure.iter().map(|(_, r)| r.raw_bytes()).sum::<u64>(),
            "ok": t.ok(),
            "problems": t.problems(),
        })).collect::<Vec<_>>(),
        "waiting": waits.map(|w| json!({"id": w.id, "map": w.map, "package": w.package, "changes": w.changes})),
    }))
}

/// `place.brush`.
fn brush_call(app: &mut App, p: &P) -> Reply {
    super::scenario::open(app)?;
    app.sync_tags();
    let mut brush = app.place_tools.scatter.brush.clone();
    let mut alone = None;
    if p.has("item") || p.has("items") {
        let (things, pieces) = things_of(app, p)?;
        let items = things
            .iter()
            .map(|thing| match thing {
                Thing::Here(item) => Ok(*item),
                Thing::Foreign(key) => Err(refused(format!(
                    "{} is in another map: a brush in hand lays what the open level holds (place.scatter brings it)",
                    crate::app::tag_tree::leaf(&key.path)
                ))),
            })
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(why) = items.iter().find_map(|item| app.scatter_item_refusal(item)) {
            return Err(invalid(why));
        }
        alone = items.first().copied().filter(|_| pieces.is_empty());
        brush.pieces = items.into_iter().zip(pieces).collect();
    }
    if let Some(radius) = p.opt_f32("radius")? {
        if !(0.25..=50.0).contains(&radius) {
            return Err(invalid("radius: 0.25 to 50"));
        }
        brush.radius = radius;
    }
    let density = p.opt_f32("density")?.unwrap_or(app.place_tools.scatter.density);
    if density < 0.0 {
        return Err(invalid("density: 0 or more"));
    }
    for (name, limit) in [("slope", &mut brush.slope), ("height", &mut brush.height)] {
        match p.0.get(name) {
            None => {}
            Some(Value::Null) => *limit = None,
            Some(_) => *limit = pair(p, name)?,
        }
    }
    let limits = Brush { slope: brush.slope, height: brush.height, ..Brush::default() };
    if let Some(why) = limits.problem() {
        return Err(invalid(why));
    }
    let on = flag(p, "on", true)?;
    let tool = &mut app.place_tools.scatter;
    tool.brush = brush;
    tool.density = density;
    if let Some(item) = alone {
        tool.item = item;
    }
    if on {
        (tool.armed, tool.kind, tool.region) = (true, AreaKind::Brush, None);
    } else {
        tool.brush.put_away();
        tool.armed &= tool.kind != AreaKind::Brush;
    }
    let made = app.desk_mut().brush_lays();
    let tool = &app.place_tools.scatter;
    let lays: Vec<Value> = made
        .iter()
        .flatten()
        .map(|(item, piece)| {
            json!({
                "block": block_word(app.desk().plant_set(item).is_none().then_some(item.block)),
                "palette": item.palette,
                "like": item.like,
                "weight": piece.weight,
                "radius": piece.radius,
                "size": piece.scale,
            })
        })
        .collect();
    Ok(json!({
        "on": tool.brushing(),
        "radius": tool.brush.radius,
        "density": tool.density,
        "slope": tool.brush.slope,
        "height": tool.brush.height,
        "lays": lays,
        "problem": made.err(),
    }))
}

/// `place.plants`.
fn plants_call(app: &mut App) -> Reply {
    super::scenario::open(app)?;
    let plants = app.session.plants().cloned().unwrap_or_default();
    Ok(json!({
        "count": plants.count(),
        "sets": plants.0.iter().map(|s| json!({"tag": s.set, "count": s.plants.len()})).collect::<Vec<_>>(),
        "package": app.level_file.plants.package,
        "refusal": app.plants_refusal(),
    }))
}

/// `place.unplant`.
fn unplant_call(app: &mut App, p: &P) -> Reply {
    super::scenario::open(app)?;
    let area = area_of(app, p)?;
    let set = p.opt_str("tag")?.map(|t| t.strip_prefix("tag:").unwrap_or(t).replace('/', "\\"));
    let taken = app.plants_take(&area, set.as_deref()).map_err(invalid)?;
    Ok(json!({"taken": taken, "left": app.session.plants().map_or(0, ::content::plants_doc::Plants::count)}))
}

/// `place.waiting`.
fn waiting_call(app: &mut App) -> Reply {
    super::scenario::open(app)?;
    app.sync_tags();
    let rows: Vec<Value> = app
        .waiting()
        .into_iter()
        .map(|w| {
            let lacks: Vec<&String> =
                w.tags.iter().filter(|t| crate::app::interact::asset_tag(&app.tags, t).is_err()).collect();
            json!({
                "id": w.id,
                "map": w.map,
                "package": w.package,
                "changes": w.changes,
                "tags": w.tags,
                "brought": w.brought,
                "points": w.points.iter().map(|p| json!({
                    "position": p.at, "ypr": degrees(p.ypr), "scale": p.scale, "item": p.tag,
                })).collect::<Vec<_>>(),
                "ready": lacks.is_empty(),
                "lacks": lacks,
            })
        })
        .collect();
    Ok(json!({"waiting": rows}))
}

/// `place.settle`.
fn settle_call(app: &mut App, p: &P) -> Reply {
    super::scenario::open(app)?;
    let settled = app.settle(p.opt_str("id")?).map_err(refused)?;
    let rows: Vec<Value> = settled
        .into_iter()
        .map(|(id, placed)| match placed {
            Ok(entries) => json!({
                "id": id,
                "placed": entries.iter().map(|(block, index)| json!({
                    "block": super::params::block_name(*block), "index": index,
                })).collect::<Vec<_>>(),
                "why": null,
            }),
            Err(why) => json!({"id": id, "placed": null, "why": why}),
        })
        .collect();
    Ok(json!({"settled": rows, "waiting": app.waiting().len()}))
}

/// `place.unbring`.
fn unbring_call(app: &mut App, p: &P) -> Reply {
    super::scenario::open(app)?;
    let gone = app.unbring(p.str("id")?).map_err(refused)?;
    let kept = !gone.changes.is_empty() && app.waiting().iter().any(|w| gone.changes.iter().all(|c| w.changes.contains(c)));
    Ok(json!({"id": gone.id, "package": gone.package, "kept_for_another": kept, "waiting": app.waiting().len()}))
}

fn launch_json(info: &LauncherInfo, plan: &LauncherPlan) -> Value {
    let l = &plan.launch;
    let phantom = info.phantom();
    json!({
        "block": super::params::block_name(info.block),
        "index": info.index,
        "from": l.from,
        "target": l.to,
        "apex": l.apex,
        "velocity": l.velocity,
        "speed": l.speed,
        "direction": l.dir,
        "elevation": l.elevation,
        "flight": l.flight,
        "ypr": degrees(plan.ypr),
        "path": plan.path,
        "clear": plan.clearance.clear(),
        "blocked_at": plan.clearance.blocked.map(|(_, at)| at),
        "phmo": info.phmo_name,
        "phantom_type": phantom.map(|p| p.index),
        "phantom": phantom.map(|p| json!({
            "direction_acceleration": p.direction_acceleration,
            "direction_max_velocity": p.direction_max_velocity,
        })),
        "shared": info.shared,
    })
}

/// `place.launcher`.
fn launcher_call(app: &mut App, p: &P) -> Reply {
    super::scenario::open(app)?;
    let block = match p.opt_str("block")? {
        Some(b) => super::params::block_kind(b)?,
        None => scenario_edit::BlockKind::Scenery,
    };
    let index = p.usize("index")?;
    let target = p.vec3("target")?;
    let apex = p.opt_f32("apex")?;
    let axis = match p.opt_str("axis")? {
        None => Axis::Up,
        Some(a) => Axis::from_id(a).ok_or_else(|| invalid(format!("axis: up or forward, not {a}")))?,
    };
    let gravity = p.opt_f32("gravity")?.unwrap_or(launch::GRAVITY);
    let n = super::scenario::open(app)?.block(block).len();
    if index >= n {
        return Err(invalid(format!("{} has {n} entries; no index {index}", super::params::block_name(block))));
    }
    let info = app.launcher_info(block, index).map_err(refused)?;
    let plan = app
        .desk()
        .launcher_plan(info.position, info.ypr[0], target, apex, axis, gravity)
        .map_err(refused)?;
    let mut out = launch_json(&info, &plan);
    let tool = &mut app.place_tools.launcher;
    (tool.of, tool.target, tool.apex, tool.axis) = (Some((block, index)), Some(target), apex, axis);
    if p.bool("preview")? {
        out["written"] = Value::Null;
        out["why"] = json!(info.speed_refusal());
        out["warning"] = Value::Null;
        return Ok(out);
    }
    let written = app.launcher_write(&info, &plan).map_err(refused)?;
    out["written"] = json!({"rotation": written.rotation, "speed": written.speed});
    out["why"] = json!(written.why);
    out["warning"] = json!(written.warning);
    Ok(out)
}

/// `place.slide`: [`Action::GestureSlide`] for each pointer position, the
/// drag ended once at the end.
fn slide_call(app: &mut App, p: &P) -> Reply {
    use scenario_edit::geometry::Ray;
    use scenario_edit::session::SlideOpts;
    super::scenario::open(app)?;
    if let Some(ids) = p.get("ids") {
        let list = ids.as_array().ok_or_else(|| invalid("ids: expected [{block, index}]"))?;
        let mut entries = Vec::new();
        for v in list {
            let i = P(v);
            entries.push(i.entry(app)?);
        }
        app.session.select_many(entries);
    }
    if app.session.selection().is_empty() {
        return Err(refused("nothing is selected: give `ids` or scenario.select a placement"));
    }
    let down = |at: [f32; 3]| Ray { origin: [at[0], at[1], at[2] + scenario_edit::session::GROUND_LIFT], dir: [0.0, 0.0, -1.0] };
    let point = |v: &Value| super::params::vec3("path", v);
    let rays: Vec<Ray> = match (p.opt_vec3("to")?, p.get("path"), p.get("screen")) {
        (Some(at), None, None) => vec![down(at)],
        (None, Some(path), None) => path
            .as_array()
            .filter(|a| !a.is_empty())
            .ok_or_else(|| invalid("path: expected [[x, y, z], ...], at least one point"))?
            .iter()
            .map(|v| point(v).map(down))
            .collect::<Result<_, _>>()?,
        (None, None, Some(s)) => {
            let uv: Vec<f32> = s.as_array().map(|a| a.iter().filter_map(|x| x.as_f64().map(|x| x as f32)).collect()).unwrap_or_default();
            let [u, v] = uv[..] else {
                return Err(invalid("screen: [u, v], each 0 to 1 over the viewport's picture"));
            };
            if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                return Err(invalid("screen: [u, v], each 0 to 1 over the viewport's picture"));
            }
            let aspect = app.frame.picture_aspect.unwrap_or(16.0 / 9.0);
            vec![app.session.camera().ray(u, v, aspect)]
        }
        _ => return Err(invalid("give `to`, `path` or `screen`, one of them")),
    };
    let grid = p.opt_f32("grid")?;
    if grid.is_some_and(|g| g <= 0.0) {
        return Err(invalid("grid: expected a number above 0"));
    }
    let align = match p.get("align") {
        None => None,
        Some(v) => Some(v.as_bool().ok_or_else(|| invalid(format!("align: expected true or false, not {v}")))?),
    };
    let selection = app.session.selection();
    // Every stop must meet a surface before anything moves.
    let mut last = None;
    for ray in &rays {
        last = Some(
            app.session
                .slide_hit(ray, &selection)
                .ok_or_else(|| refused("the pointer meets nothing: slide onto the level"))?,
        );
    }
    let opts = SlideOpts { align: align.unwrap_or(app.tool_options.ground_align), grid, angle: None };
    let offsets = app.session.slide_offsets();
    for ray in &rays {
        app.perform(crate::app::Action::GestureSlide { ray: *ray, grab: [0.0; 2], offsets: offsets.clone(), opts }, false)
            .map_err(super::scenario::refused)?;
    }
    app.perform(crate::app::Action::EndGesture, false).map_err(super::scenario::refused)?;
    let at = app
        .session
        .selected_transform()
        .ok_or_else(|| refused("the selection has no position"))?;
    Ok(json!({
        "moved": selection.len(),
        "steps": rays.len(),
        "position": at.position,
        "ypr": degrees(at.ypr()),
        "ground": last.map(|h| h.point),
    }))
}
