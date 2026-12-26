//! `place.scatter` and `place.launcher` (docs/apps/studio/editor-scenario.md,
//! "Scatter" and "Launchers"): the Scenario lens's Scatter and Launcher
//! sections as socket calls, the same functions the sections call
//! (`app::place_tools`). `preview` answers what a call would do and
//! changes nothing.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::place_tools::{Item, LauncherInfo, LauncherPlan};
use crate::viewport::brush::{Brush, Piece};
use crate::viewport::launch::{self, Axis};
use crate::viewport::scatter::{self, Amount, Region, Spec, Yaw};

const SCATTER: MethodDef = def(
    m::PLACE_SCATTER,
    "Scatter many entries of one palette item over an area (docs/apps/studio/editor-scenario.md, \"Scatter\"): `item` ({block, palette?, like?}: the block's palette entry, default 0, or a copy of entry `like`, which a block with no palette needs; or {tag}: `tag:<group>:<path>` of the open level, placed by the palette entry that lists it; one no palette lists gets its entry in the same undo step), or `items`, a brush of 1 to 32 things (each an item, with `weight` how often it comes against the others, default 1; `size` [least, most] scale, where the block has one; and `radius`, the room it takes across the floor at its own size, default half its model's width: two never overlap), `area` ({box: {min, max}}, {circle: {center, radius, height?}}, {volume: i} a trigger volume, {flag: i} a netgame flag's area, or {stroke: {points, radius, height?}} where a brush was drawn, reaching `height` over and under its path, default its radius and at least 2), `slope` ([least, most] degrees of the ground from flat), `height` ([lowest, highest] the ground may be), `walls` (never past a wall from where the brush was held, nor standing in one), `water` (keep out of the water the Water tool placed), `keep_clear` (world units kept from spawns, flags, netgame weapons and paths); the last three are on, `keep_clear` at 1.5, for `items` or a stroke and off otherwise, `count` or `density` (per 100 square world units of the area's floor; default count 20; at most 500), `spacing` (the least distance across the floor between two points, world units, default 1: a Poisson disc), `yaw` (\"random\", the default, or degrees), `align` (\"upright\", the default, or \"normal\": tilt to the surface), `scale_jitter` (0 to 0.9; scale 1 ± it, where the block has a scale), `ground` (default true: rest on the first surface below the area's top, a point with none left out; false: at the area's floor), `avoid` (keep this far from other placements, world units, default 0) and `seed` (default 1; the same seed repeats the points). `preview: true` answers the points and changes nothing; otherwise they are added as one undo step and selected. REFUSED when no point fits or the block cannot take them all (growth off, the engine's limit); INVALID_PARAMS for a bad item or area",
    r#"{"item?":"{block:string, palette?:integer, like?:integer} | {tag:string, block?:string}","items?":"[item + {weight?:number, size?:[least,most], radius?:number}] (instead of item)","area":"{box:{min:[x,y,z],max:[x,y,z]}}|{circle:{center:[x,y,z],radius:number,height?:number}}|{volume:integer}|{flag:integer}|{stroke:{points:[[x,y,z]],radius:number,height?:number}}","slope?":"[least,most] degrees","height?":"[lowest,highest]","walls?":"boolean","water?":"boolean","keep_clear?":"number","count?":"integer","density?":"number","spacing?":"number","yaw?":"\"random\"|number (degrees)","align?":"upright|normal","scale_jitter?":"number","ground?":"boolean","avoid?":"number","seed?":"integer","preview?":"boolean"}"#,
    r#"{"block":"string|null (null when the items go in several blocks)","points":"[{position:[x,y,z],ypr:[yaw,pitch,roll] degrees,scale,item (which of items),block}]","wanted":"integer","no_ground":"integer","crowded":"integer","steep":"integer","outside":"integer","walled":"integer","wet":"integer","kept":"integer","short":"string|null","seed":"integer","reroll":"integer (the seed Re-roll would draw next)","placed":"[integer]|null (each point's new entry in its block; null on a preview)"}"#,
    r#"{"item":{"block":"weapons","palette":0},"area":{"box":{"min":[0,0,0],"max":[10,10,4]}},"count":5,"spacing":1,"ground":false,"seed":7,"preview":true}"#,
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
        vec![SCATTER, LAUNCHER, SLIDE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::PLACE_SCATTER => Some(scatter_call(app, &p)),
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
/// How far a brush of several things, or a stroke, keeps from spawns and
/// paths unless told, world units.
const KEEP_CLEAR: f32 = 1.5;

/// What to scatter: `item`, or `items` with how often, how big and how wide
/// each is. An item is `{block, palette?, like?}`, or `{tag, block?}`, the
/// palette entry that places the tag (as a drop on the viewport places it,
/// `App::palette_slot`).
fn items_of(app: &App, p: &P) -> Result<(Vec<Item>, Vec<Piece>), agent_proto::RpcError> {
    let list = match (p.get("item"), p.get("items")) {
        (Some(v), None) => return Ok((vec![item_from(app, v, "item")?], Vec::new())),
        (None, Some(v)) => v
            .as_array()
            .filter(|a| (1..=MOST_ITEMS).contains(&a.len()))
            .ok_or_else(|| invalid(format!("items: a list of 1 to {MOST_ITEMS}")))?,
        (Some(_), Some(_)) => return Err(invalid("give item or items, not both")),
        (None, None) => return Err(invalid("item is required: {block, palette?, like?} or {tag, block?}")),
    };
    let mut items = Vec::new();
    let mut pieces = Vec::new();
    for (i, v) in list.iter().enumerate() {
        let name = format!("items[{i}]");
        let item = item_from(app, v, &name)?;
        let over = P(v);
        let scale = pair(&over, "size")?;
        if scale.is_some() && scenario_edit::layout::block(item.block).role(scenario_edit::Role::Scale).is_none() {
            return Err(invalid(format!(
                "{name}.size: a {} placement has no scale: it comes at its own size",
                super::params::block_name(item.block)
            )));
        }
        pieces.push(Piece {
            weight: over.opt_f32("weight")?.unwrap_or(1.0),
            radius: match over.opt_f32("radius")? {
                Some(r) => r,
                None => app.brush_radius(&item),
            },
            scale: scale.unwrap_or([1.0; 2]),
        });
        items.push(item);
    }
    Ok((items, pieces))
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
fn brush_of(app: &mut App, p: &P, pieces: Vec<Piece>, region: &Region) -> Result<Brush, agent_proto::RpcError> {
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
        keep: if clear > 0.0 { app.brush_keeps(clear) } else { Vec::new() },
        water: if flag(p, "water", careful)? { app.brush_water().map_err(refused)? } else { Vec::new() },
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
            let height = s.opt_f32("height")?.unwrap_or(radius.max(2.0));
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
    let (items, pieces) = items_of(app, p)?;
    let region = area_of(app, p)?;
    let spec = spec_of(p)?;
    if let Some(why) = items.iter().find_map(|item| app.scatter_item_refusal(item)) {
        return Err(invalid(why));
    }
    let brush = brush_of(app, p, pieces, &region)?;
    let made = app.brush_points(&spec, &brush, &region);
    let points: Vec<Value> = made
        .points
        .iter()
        .zip(&made.pieces)
        .map(|(pt, i)| {
            json!({
                "position": pt.at, "ypr": degrees(pt.ypr), "scale": pt.scale,
                "item": i, "block": super::params::block_name(items[*i].block),
            })
        })
        .collect();
    let placed = if p.bool("preview")? {
        None
    } else {
        if made.points.is_empty() {
            return Err(refused(made.short().unwrap_or_else(|| "no point fits in the area".into())));
        }
        let placed = app.brush_commit(&items, &made.points, &made.pieces).map_err(refused)?;
        Some(placed.into_iter().map(|(_, index)| index).collect::<Vec<_>>())
    };
    let item = items[0];
    // The window's section shows the same scatter, where it can: it has one
    // thing and no limits.
    if brush == Brush::default() {
        // An entry the scatter added is the palette's from here on.
        let added = placed.is_some();
        let tool = &mut app.place_tools.scatter;
        tool.item = Item { tag: item.tag.filter(|_| !added), ..item };
        tool.region = Some(region);
        tool.spec = spec;
        match spec.amount {
            Amount::Count(n) => (tool.count, tool.by_density) = (n, false),
            Amount::Density(d) => (tool.density, tool.by_density) = (d, true),
        }
    }
    let one = items.iter().all(|i| i.block == item.block);
    Ok(json!({
        "block": one.then(|| super::params::block_name(item.block)),
        "points": points,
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
    }))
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
