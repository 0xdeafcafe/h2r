//! The test, read-only (docs/apps/studio/frame.md, "The test"): a node's
//! Links column (`node.column`), the Library (`library.list`), the Live lens
//! (`bench.live`) and the Timeline (`bench.timeline`). Each reads the
//! Index, the open level or the paired game's stream (`app::places`); none
//! writes, and none refuses a node that is merely absent: it answers
//! `exists: false`.
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::nodes::index_of;
use super::{MethodDef, P, Provider, Reply, RpcError, def, err};
use crate::App;
use crate::app::frame::{self, NodeType};
use crate::app::graph::{Address, DEFAULT_LIMIT, Index};
use crate::app::places::{self, Place};

const COLUMN: MethodDef = def(
    m::NODE_COLUMN,
    "A bench's Links column (docs/apps/studio/frame.md, \"The test\"): the node's edges both ways as chips, each group an edge (`is a`, `uses`, `holds`, `used by`, `held by`, `in maps`, `placed as`, `live`, `seen in`, `names`), with its type when the edge goes to tags, its `count` and the first `limit` chips. A tag: what it uses and what uses it, the maps holding it, the placements of the open level made from it, its live objects. A placement: its tag, its live objects, the cutscenes that name it. A cutscene: the placements it names. A live object: its tag, its placement, who holds it. A node not there answers `exists: false`. Needs the Index (NOT_YET while it builds)",
    r#"{"address":"string","limit?":"integer (per group; default 50)"}"#,
    r#"{"address":"string","exists":"boolean","chip":"Chip","groups":"[{edge,type?,count,items:[Chip]}]"}"#,
    r#"{"address":"tag:weap:objects\\weapons\\rifle"}"#,
);

const LIBRARY: MethodDef = def(
    m::LIBRARY_LIST,
    "The Library (docs/apps/studio/frame.md, \"Content\"): every tag as one row by path (not one per map), in key order, each with its chip, the maps holding it (`maps`, `in_maps` as the row writes it), its `variants` (how many contents the maps hold: the catalogue's assets, else files) and `copies` (each variant with its `label`, `hash`, the `count` of maps sharing it and their names), its origin (`disc`, `map pack` or both), who changes it (`changed_by`, none until scoped patches) and, with a level open, whether that level holds it (`here`) and the actions (`open`, `peek`, `place` for a placeable group the level holds, `bring` for a tag it lacks). `text` is a case-insensitive part of the path; `type` is a mark letter (`B`) or a tag group (`bitm`); `map` keeps the tags a map holds; `origin` is `disc` or `map pack`; `changed` is `none` or `any`. `total` counts the matches, `rows` the page. Needs the Index (NOT_YET while it builds)",
    r#"{"text?":"string","type?":"string","map?":"string","origin?":"string","changed?":"string","limit?":"integer (default 100)","offset?":"integer"}"#,
    r#"{"total":"integer","all":"integer","maps":"integer","offset":"integer","here":"string|null","rows":"[{address,mark,type,name,group,path,opens_in,maps,variants,copies,in_maps,origin,changed_by,here,actions,chip}]"}"#,
    r#"{"text":"rifle","limit":10}"#,
);

const LIVE: MethodDef = def(
    m::BENCH_LIVE,
    "The Live lens: the running game's side of a node, read from the paired session's stream (the sample `mirror.objects` shows), never from memory. A placement: its object (position, velocity, speed, health, parent, who holds it). A tag: every live object of it and who holds each. A level: tick, epoch, players and objects by type. A live object (`game:object/<handle>`): itself. A cutscene: whether Studio sent it to the game and the playhead. Any other node answers `supported: false` and `needs`, the method the game's agent API would have to gain. With no game paired, or one on another level, `objects` is empty and `note` says why. The stream carries no AI state: `missing` names it. No acts in this slice (read-only)",
    r#"{"address":"string","limit?":"integer (default 200)"}"#,
    r#"{"address":"string","kind":"string","exists":"boolean","supported":"boolean","paired":"boolean","tick?":"integer","epoch?":"integer","stale?":"boolean","on_other_level?":"boolean","count":"integer","objects":"[{address,id,kind,tag,placement,position,forward,up,velocity,speed,health,parent,held_by,flags,ai,missing}]","note?":"string","needs?":"string","summary?":"{players,by_type}","playing?":"boolean","playhead?":"integer"}"#,
    r#"{"address":"map:alpha"}"#,
);

const TIMELINE: MethodDef = def(
    m::BENCH_TIMELINE,
    "The Timeline, read-only: one cutscene of the open level (`cine:<map>/<name>`) as its calls by track (control, camera, title, fade, recording, script, wait), each with its tick (30 a second), arguments and the ticks its effect takes, the camera points and titles it names, and the placements its calls name (`places`). `place` is a placement address: `lit` lists the calls that name it (the Warthog's track lit). A cutscene that is not there answers `exists: false`; the scripts that make cutscenes need the executable (`unavailable` says when they cannot be read). Scrubbing and playing stay with cinematic.scrub and cinematic.play",
    r#"{"address":"string","place?":"string (a place: address; lights the calls that name it)"}"#,
    r#"{"address":"string","exists":"boolean","name?":"string","kind?":"string","ticks?":"integer","open?":"integer","tracks?":"[{track,events:[{index,tick,call,args,ticks?,span,lit}]}]","camera_points?":"[string]","titles?":"[string]","places?":"[Chip]","lit?":"[integer]","playhead?":"integer","unavailable?":"string"}"#,
    r#"{"address":"cine:alpha/intro"}"#,
);

const ENGINE_LIVE: MethodDef = def(
    m::ENGINE_LIVE,
    "An Engine page's live read of the paired game (docs/apps/studio/frame-world.md, \"Engine pages\"): `page` is `session`, `rendering` or `objects`. A read shows the page: the game is read about once a second while the page is drawn or this method is read, one read per page at a time, on a connection of its own, keyed by the game session (a new process at the same socket is a new `session`, and nothing of the last one stays). `state` is `offline` (no game paired), `waiting`, `failed` (`error` says why) or `ready`; `age_ms` is the last answer's age, `failures` the calls of the last read that failed, `absent` the methods the game lacks. Session: `view` (map, mode, phase, tick, load, pid, window, uptime, footprint, fps, tier, build, players). Rendering: `gpu`, the `host.memory.gpu` census (its passes and timing are `bench.engine`'s). Objects: `memory` (`host.memory`; `bound` the footprint over its soft or hard limit, else its peak), `pools` (`world.pools`), `table` (one `world.query` page of at most 250 rows: `total`, `offset`, `truncated`, `empty` for a world with no objects, `no_matches` for a filter that kept none, `current` false while a changed filter waits for its read, `rows`) and `selected` (`world.object` of the selected id each read: `live`, `gone` or `waiting`). `filter` (kind words such as `weapon` go to the game as kinds, the rest as part of a tag name), `offset`, `select` (an id; null clears) and `hold` change the Objects page as its controls do: `hold` pauses the once-a-second refresh, and a changed `filter`, `offset` or `select` is still read once. Reads only; nothing is written to the game",
    r#"{"page":"session|rendering|objects","filter?":"string","offset?":"integer","select?":"string|null","hold?":"boolean"}"#,
    r#"{"page":"string","paired":"boolean","session":"integer|null","state":"offline|waiting|failed|ready","age_ms":"integer|null","in_flight":"boolean","failures":"[string]","absent":"[string]","error":"string|null","view?":"object|null","gpu?":"[{name,value}]|null","hold?":"boolean","filter?":"string","query?":"{kinds,tag,offset,page}","memory?":"object|null","pools?":"object|null","table?":"object|null","selected?":"object|null"}"#,
    r#"{"page":"objects"}"#,
);

pub struct Bench;

impl Provider for Bench {
    fn methods(&self) -> Vec<MethodDef> {
        vec![COLUMN, LIBRARY, LIVE, TIMELINE, ENGINE_LIVE, super::bench_compare::COMPARE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::NODE_COLUMN => Some(column(app, &p)),
            m::LIBRARY_LIST => Some(library(app, &p)),
            m::BENCH_LIVE => Some(live(app, &p)),
            m::BENCH_TIMELINE => Some(timeline(app, &p)),
            m::ENGINE_LIVE => Some(engine_live(app, &p)),
            m::BENCH_COMPARE => Some(super::bench_compare::call(&p)),
            _ => None,
        }
    }
}

fn address(p: &P, key: &str) -> Result<Address, RpcError> {
    Address::parse(p.str(key)?).map_err(|e| err(code::INVALID_PARAMS, e))
}

/// Whether the node is there: the Index's for tags, maps and raws, the
/// open level's and the game's for the rest.
fn exists(app: &mut App, ix: Option<&Index>, a: &Address) -> bool {
    match places::exists(app, a) {
        Some(e) => e,
        None => ix.is_some_and(|ix| ix.exists(a)),
    }
}

// ---- node.column ---------------------------------------------------------

/// The groups of a column, in the order they are drawn.
struct Groups<'a> {
    out: Vec<Value>,
    ix: Option<&'a Index>,
}

impl Groups<'_> {
    fn push(&mut self, edge: &str, ty: Option<&str>, count: usize, items: &[Address]) {
        if count == 0 {
            return;
        }
        self.out.push(json!({
            "edge": edge,
            "type": ty,
            "count": count,
            "items": items.iter().map(|a| frame::chip(a, self.ix)).collect::<Vec<_>>(),
        }));
    }
}

/// The Index's edges of a node, as groups.
fn index_groups(ix: &Index, a: &Address, limit: usize, g: &mut Groups) {
    let Some((out, inn)) = ix.links(a, limit) else {
        return;
    };
    let (out, inn) = (out.json(None), inn.json(None));
    let sides = [
        (&out, "uses", "uses"),
        (&out, "holds", "holds"),
        (&inn, "uses", "used by"),
        (&inn, "holds", "held by"),
        (&out, "in", "in maps"),
        (&inn, "in", "holds"),
    ];
    for (side, edge, label) in sides {
        let Some(types) = side[edge].as_object() else {
            continue;
        };
        for (ty, v) in types {
            let items: Vec<Address> = v["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| t.as_str().and_then(|t| Address::parse(t).ok()))
                .collect();
            g.push(label, Some(ty), v["count"].as_u64().unwrap_or(0) as usize, &items);
        }
    }
}

/// The Links column with up to `limit` items of each edge.
pub(crate) fn links_up_to(app: &mut App, a: &Address, limit: usize) -> Option<serde_json::Value> {
    let params = serde_json::json!({"address": a.to_string(), "limit": limit});
    column(app, &P(&params)).ok()
}

fn column(app: &mut App, p: &P) -> Reply {
    let a = address(p, "address")?;
    let limit = p.opt_usize("limit")?.unwrap_or(DEFAULT_LIMIT);
    let ix = index_of(app)?;
    let there = exists(app, Some(&*ix), &a);
    let mut g = Groups {
        out: Vec::new(),
        ix: Some(&*ix),
    };
    if there {
        match &a {
            Address::Other { kind, rest } if kind == "place" => {
                if let Ok(Some(place)) = places::find(app, rest) {
                    place_groups(app, &place, limit, &mut g);
                }
            }
            Address::Other { kind, rest } if kind == "cine" => {
                if let Some(row) = places::find_cine(app, rest) {
                    let named: Vec<Address> = places::placements_named(app, &row)
                        .iter()
                        .map(Place::address)
                        .collect();
                    g.push("names", None, named.len(), &named[..named.len().min(limit)]);
                }
            }
            Address::Other { kind, rest } if kind == "game" => {
                game_groups(app, rest, &mut g);
            }
            Address::Tag { key, part: None, .. } => {
                index_groups(&ix, &a, limit, &mut g);
                let placed = placed_as(app, key);
                g.push("placed as", None, placed.len(), &placed[..placed.len().min(limit)]);
                if let Some(sample) = places::shown(app) {
                    let objects: Vec<Address> = places::objects_of_tag(app, sample, key)
                        .iter()
                        .map(|o| places::game_address(o.id))
                        .collect();
                    g.push("live", None, objects.len(), &objects[..objects.len().min(limit)]);
                }
            }
            _ => index_groups(&ix, &a, limit, &mut g),
        }
    }
    let groups = g.out;
    Ok(json!({
        "address": a.to_string(),
        "exists": there,
        "chip": frame::chip(&a, Some(&*ix)),
        "groups": groups,
    }))
}

/// The placements of the open level that are made of a tag.
fn placed_as(app: &App, key: &::tags::repo::TagKey) -> Vec<Address> {
    let (Some(map), Some(s)) = (places::here_map(app), app.session.scenario()) else {
        return Vec::new();
    };
    places::places(&map, s)
        .iter()
        .filter(|p| p.tag.as_ref() == Some(key))
        .map(Place::address)
        .collect()
}

fn place_groups(app: &mut App, place: &Place, limit: usize, g: &mut Groups) {
    if let Some(tag) = &place.tag {
        g.push("is a", None, 1, &[Address::tag(tag)]);
    }
    if let Some(sample) = places::shown(app) {
        let live: Vec<Address> = places::objects_of_place(sample, place)
            .iter()
            .map(|o| places::game_address(o.id))
            .collect();
        g.push("live", None, live.len(), &live[..live.len().min(limit)]);
    }
    let seen: Vec<Address> = places::naming(app, &place.names)
        .iter()
        .map(|(name, _)| places::cine_address(&place.map, name))
        .collect();
    g.push("seen in", None, seen.len(), &seen[..seen.len().min(limit)]);
}

fn game_groups(app: &App, rest: &str, g: &mut Groups) {
    let Some(o) = places::find_object(app, rest) else {
        return;
    };
    let Some(s) = app.session.scenario() else {
        return;
    };
    if let Some(key) = o.tag.and_then(|t| tag_of(s, t)) {
        g.push("is a", None, 1, &[Address::tag(&key)]);
    }
    if let (Some(map), Some(slot)) = (places::here_map(app), o.placement) {
        let found = places::places(&map, s)
            .into_iter()
            .find(|p| p.object_type == i16::from(o.kind) && p.index == usize::from(slot));
        if let Some(p) = found {
            g.push("placed as", None, 1, &[p.address()]);
        }
    }
    if let Some(parent) = o.parent {
        g.push("held by", None, 1, &[places::game_address(parent)]);
    }
}

fn tag_of(s: &scenario_edit::Scenario, handle: u32) -> Option<::tags::repo::TagKey> {
    s.tags
        .iter()
        .find(|(id, _)| id.0 == handle)
        .and_then(|(_, i)| Some(::tags::repo::TagKey::new(i.group, i.name.as_deref()?)))
}

/// `bench.live`'s answer for the Live lens.
pub(crate) fn live_json(app: &mut App, a: &Address) -> Result<Value, String> {
    live(app, &P(&json!({"address": a.to_string()}))).map_err(|e| e.message)
}

/// One tag of the Library, for the tree: its path, group and address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TagRow {
    pub path: String,
    pub group: String,
    pub address: String,
}

/// Whether a Library row passes the text (lower case), type and origin
/// filters, as `library.list` and the tree read them.
fn row_matches(r: &crate::app::graph::LibRow, text: Option<&str>, ty: Option<&str>, origin: Option<&str>) -> bool {
    let group = ::tags::defs::fourcc_text(r.key.group);
    text.is_none_or(|t| r.key.path.to_lowercase().contains(t))
        && ty.is_none_or(|t| {
            if t.chars().count() == 1 {
                let mark = NodeType::of_group(&group).mark;
                t.chars().next().is_some_and(|c| c.eq_ignore_ascii_case(&mark))
            } else {
                t == group
            }
        })
        && match origin {
            Some("disc") => r.disc,
            Some(_) => r.pack,
            None => true,
        }
}

/// Every tag the filters pass, in key order, without `library.list`'s
/// per-row chips: the rows of the Repository's tree.
pub(crate) fn library_tags(
    app: &mut App,
    text: Option<&str>,
    ty: Option<&str>,
    origin: Option<&str>,
) -> Result<Vec<TagRow>, String> {
    let ix = index_of(app).map_err(|e| e.message)?;
    let text = text.map(str::to_lowercase);
    Ok(ix
        .library()
        .iter()
        .filter(|r| row_matches(r, text.as_deref(), ty, origin))
        .map(|r| TagRow {
            path: r.key.path.clone(),
            group: ::tags::defs::fourcc_text(r.key.group),
            address: Address::tag(&r.key).to_string(),
        })
        .collect())
}

fn library(app: &mut App, p: &P) -> Reply {
    let ix = index_of(app)?;
    let text = p.opt_str("text")?.map(str::to_lowercase);
    let ty = p.opt_str("type")?;
    let map = p.opt_str("map")?;
    let origin = p.opt_str("origin")?;
    let changed = p.opt_str("changed")?;
    if let Some(o) = origin
        && !matches!(o, "disc" | "map pack")
    {
        return Err(err(
            code::INVALID_PARAMS,
            format!("origin: {o:?} is not disc or map pack"),
        ));
    }
    if let Some(c) = changed
        && !matches!(c, "none" | "any")
    {
        return Err(err(
            code::INVALID_PARAMS,
            format!("changed: {c:?} is not none or any"),
        ));
    }
    let limit = p.opt_usize("limit")?.unwrap_or(100);
    let offset = p.opt_usize("offset")?.unwrap_or(0);
    let here = places::here_map(app);
    let all = ix.library();
    let matches: Vec<_> = all
        .iter()
        .filter(|r| {
            row_matches(r, text.as_deref(), ty, origin)
                && map.is_none_or(|m| r.maps.contains(m))
                // Nothing changes a tag until scoped patches exist.
                && changed != Some("any")
        })
        .collect();
    let rows: Vec<Value> = matches
        .iter()
        .skip(offset)
        .take(limit)
        .map(|r| {
            let a = Address::tag(&r.key);
            let group = ::tags::defs::fourcc_text(r.key.group);
            let t = NodeType::of_group(&group);
            let chip = frame::chip(&a, Some(&*ix));
            let holds = here.as_ref().map(|m| r.maps.contains(m));
            let mut actions = vec!["open", "peek"];
            match holds {
                Some(true) if frame::PLACEABLE.contains(&group.as_str()) => actions.push("place"),
                Some(false) => actions.push("bring"),
                _ => {}
            }
            let in_maps = if r.variants > 1 {
                format!(
                    "{}, {}",
                    frame::plural(r.maps.len(), "map", "maps"),
                    frame::plural(r.variants, "variant", "variants")
                )
            } else {
                frame::plural(r.maps.len(), "map", "maps")
            };
            json!({
                "address": a.to_string(),
                "mark": t.mark.to_string(),
                "type": t.name,
                "name": frame::short_name(&a),
                "group": group,
                "path": r.key.path,
                "opens_in": t.destination,
                "maps": r.maps.len(),
                "variants": r.variants,
                "copies": r
                    .copies
                    .iter()
                    .enumerate()
                    .map(|(i, c)| {
                        json!({
                            "label": frame::variant_label(i),
                            "variant": c.variant,
                            "hash": c.hash,
                            "count": c.maps.len(),
                            "maps": c.maps,
                        })
                    })
                    .collect::<Vec<_>>(),
                "in_maps": in_maps,
                "origin": chip["origin"],
                "changed_by": chip["changed_by"],
                "here": holds,
                "actions": actions,
                "chip": chip,
            })
        })
        .collect();
    Ok(json!({
        "total": matches.len(),
        "all": all.len(),
        "maps": ix.maps.len(),
        "offset": offset,
        "here": here,
        "rows": rows,
    }))
}

// ---- bench.live ----------------------------------------------------------

fn live(app: &mut App, p: &P) -> Reply {
    let a = address(p, "address")?;
    let limit = p.opt_usize("limit")?.unwrap_or(200);
    let ix = app.index().ok();
    let there = exists(app, ix.as_deref(), &a);
    let mut v = json!({
        "address": a.to_string(),
        "kind": a.kind(),
        "exists": there,
        "supported": true,
        "paired": places::shown(app).is_some(),
        "count": 0,
        "objects": [],
    });
    let o = v.as_object_mut().expect("an object");
    // The game's level, when it says (the link's published state).
    let game_map = app
        .pairing
        .published
        .as_ref()
        .and_then(|s| s["map"].as_str())
        .map(str::to_owned);
    let here = places::here_map(app);
    let Some(sample) = places::shown(app) else {
        o.insert("note".into(), json!("no game is paired (game.status says why); the Live lens reads the paired game's stream"));
        o.insert("missing".into(), json!(["ai"]));
        return finish_unpaired(app, &a, v);
    };
    let (tick, epoch, stale) = (sample.tick, sample.epoch, sample.stale);
    o.insert("tick".into(), json!(tick));
    o.insert("epoch".into(), json!(epoch));
    o.insert("stale".into(), json!(stale));
    o.insert("missing".into(), json!(["ai"]));
    let other = matches!((&game_map, &here), (Some(g), Some(h)) if g != h);
    if other {
        o.insert("on_other_level".into(), json!(true));
        o.insert(
            "note".into(),
            json!(format!(
                "the game is on {}, not {}: its objects are not this level's",
                game_map.as_deref().unwrap_or("?"),
                here.as_deref().unwrap_or("?")
            )),
        );
        unsupported(&a, o);
        return Ok(v);
    }
    let found: Vec<&agent_proto::live::Object> = match &a {
        Address::Other { kind, rest } if kind == "place" => match places::find(app, rest) {
            Ok(Some(place)) => places::objects_of_place(sample, &place),
            _ => Vec::new(),
        },
        Address::Other { kind, rest } if kind == "game" => {
            places::find_object(app, rest).into_iter().collect()
        }
        Address::Tag { key, part: None, .. } => places::objects_of_tag(app, sample, key),
        _ => Vec::new(),
    };
    let objects: Vec<Value> = found
        .iter()
        .take(limit)
        .map(|obj| places::object_json(app, sample, obj))
        .collect();
    o.insert("count".into(), json!(found.len()));
    o.insert("objects".into(), json!(objects));
    if let Address::Map(_) = &a {
        let mut by_type: std::collections::BTreeMap<String, usize> = Default::default();
        for obj in &sample.objects {
            let group = guest_layout::ObjectType::from_u8(obj.kind)
                .map_or("unknown", guest_layout::ObjectType::group);
            *by_type.entry(group.to_owned()).or_default() += 1;
        }
        o.insert("count".into(), json!(sample.objects.len()));
        o.insert(
            "summary".into(),
            json!({"players": sample.players.len(), "by_type": by_type}),
        );
    }
    if let Address::Other { kind, .. } = &a
        && kind == "cine"
    {
        o.insert("playing".into(), json!(app.cinematics.playing.is_some()));
        o.insert("playhead".into(), json!(app.cinematics.playhead));
    }
    unsupported(&a, o);
    Ok(v)
}

/// A node the lens has no row for: the method the game would need.
fn unsupported(a: &Address, o: &mut serde_json::Map<String, Value>) {
    let needs = match a {
        Address::Tag { key, .. } => match NodeType::of_group(&::tags::defs::fourcc_text(key.group)).mark {
            'B' | 'H' => Some("where it is bound this frame, GPU size and last refresh: a render method of h2 agent"),
            'S' => Some("the instances playing, gain and distance: an audio method of h2 agent"),
            'A' => Some("the objects playing it and the frame: an animation method of h2 agent"),
            _ => None,
        },
        Address::Other { kind, .. } if matches!(kind.as_str(), "pkg" | "patch" | "script" | "rules") => {
            Some("whether its patches are live or wait on a reload: a package method of h2 agent")
        }
        _ => None,
    };
    if let Some(n) = needs {
        o.insert("supported".into(), json!(false));
        o.insert("needs".into(), json!(n));
    }
}

/// The answer when no stream shows: a cutscene still says what Studio sent.
fn finish_unpaired(app: &mut App, a: &Address, mut v: Value) -> Reply {
    if let Address::Other { kind, .. } = a
        && kind == "cine"
    {
        v["playing"] = json!(app.cinematics.playing.is_some());
        v["playhead"] = json!(app.cinematics.playhead);
    }
    unsupported(a, v.as_object_mut().expect("an object"));
    Ok(v)
}

// ---- engine.live ---------------------------------------------------------

/// An Engine page's read (`play::engine::live`): the Objects page's
/// controls first, then the page as it stands; the read asks the game
/// again at the next frame when due.
fn engine_live(app: &mut App, p: &P) -> Reply {
    use crate::play::engine::live::Which;
    let name = p.str("page")?;
    let which = Which::parse(name)
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("page is session, rendering or objects, not {name:?}")))?;
    let live = &mut app.pairing.engine_live;
    if which == Which::Objects {
        if let Some(filter) = p.opt_str("filter")? {
            live.set_filter(filter);
        }
        if let Some(offset) = p.opt_u64("offset")? {
            live.set_offset(offset);
        }
        match p.0.get("select") {
            None => {}
            Some(Value::Null) => live.select(None),
            Some(Value::String(id)) => live.select(Some(id.clone())),
            Some(v) => return Err(err(code::INVALID_PARAMS, format!("select: expected an object id or null, not {v}"))),
        }
        if let Some(hold) = p.get("hold") {
            live.hold = hold
                .as_bool()
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("hold: expected true or false, not {hold}")))?;
        }
    } else if ["filter", "offset", "select", "hold"].iter().any(|k| p.0.get(*k).is_some()) {
        return Err(err(code::INVALID_PARAMS, "filter, offset, select and hold are the Objects page's"));
    }
    live.want(which);
    Ok(live.json(which, std::time::Instant::now()))
}

// ---- bench.timeline ------------------------------------------------------

fn timeline(app: &mut App, p: &P) -> Reply {
    let a = address(p, "address")?;
    let place = match p.opt_str("place")? {
        Some(t) => match Address::parse(t) {
            Ok(Address::Other { kind, rest }) if kind == "place" => Some(rest),
            _ => {
                return Err(err(
                    code::INVALID_PARAMS,
                    format!("place: {t:?} is not a place: address"),
                ));
            }
        },
        None => None,
    };
    let Address::Other { kind, rest } = &a else {
        return Err(err(
            code::INVALID_PARAMS,
            format!("{a} is not a cutscene (cine:<map>/<name>)"),
        ));
    };
    if kind != "cine" {
        return Err(err(
            code::INVALID_PARAMS,
            format!("{a} is not a cutscene (cine:<map>/<name>)"),
        ));
    }
    let mut v = json!({"address": a.to_string(), "exists": false});
    let Some(row) = places::find_cine(app, rest) else {
        if let Some(Err(why)) = app.cinematics.rows.as_ref() {
            v["unavailable"] = json!(why);
        }
        return Ok(v);
    };
    let map = places::here_map(app).unwrap_or_default();
    let lit = match place {
        Some(rest) => match places::find(app, &rest) {
            Ok(Some(pl)) => places::lit(&row, &pl.names),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    let mut tracks: Vec<(String, Vec<Value>)> = Vec::new();
    for (i, e) in row.timeline.events.iter().enumerate() {
        let name = e.track.name().to_owned();
        let mut ev = json!({
            "index": i,
            "tick": e.tick,
            "call": e.call,
            "args": e.args,
            "span": [e.span.0, e.span.1],
            "lit": lit.contains(&i),
        });
        if let Some(t) = e.ticks {
            ev["ticks"] = json!(t);
        }
        match tracks.iter_mut().find(|(t, _)| *t == name) {
            Some((_, list)) => list.push(ev),
            None => tracks.push((name, vec![ev])),
        }
    }
    let ix = app.index().ok();
    let named: Vec<Value> = places::placements_named(app, &row)
        .iter()
        .map(|pl| frame::chip(&pl.address(), ix.as_deref()))
        .collect();
    v["exists"] = json!(true);
    v["address"] = json!(places::cine_address(&map, &row.name).to_string());
    v["name"] = json!(row.name);
    v["kind"] = json!(row.kind);
    v["ticks"] = json!(row.timeline.ticks);
    v["open"] = json!(row.timeline.open);
    v["tracks"] = json!(
        tracks
            .into_iter()
            .map(|(t, events)| json!({"track": t, "events": events}))
            .collect::<Vec<_>>()
    );
    v["camera_points"] = json!(row.timeline.camera_points());
    v["titles"] = json!(row.timeline.titles());
    v["places"] = json!(named);
    v["lit"] = json!(lit);
    v["playhead"] = json!(app.cinematics.playhead);
    Ok(v)
}
