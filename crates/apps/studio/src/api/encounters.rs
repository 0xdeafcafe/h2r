//! `encounters.*`: a campaign level's squads, starting locations, zones,
//! areas, firing positions and orders, read and edited through the
//! Encounters editor's commands (`app::encounters`,
//! docs/apps/studio/encounters.md), so an agent's edit is the same undo
//! step and the same saved bytes as the window's. `ai.*` is the AI
//! generators' layer; these are the scenario's encounter blocks.

use agent_proto::RpcError;
use scenario_edit::encounters::{self as enc, AreaSet, EncounterState, Target, Ty, Val, fields};
use serde_json::{Map, Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::encounters::{EncounterAction, FillSource, Refusal, fresh_name};
use crate::app::encounters_live::paired_endpoint;

const LIST: MethodDef = def(
    m::ENCOUNTERS_LIST,
    "The open level's encounters: squad groups, squads with their starting locations (each with its character and weapon, its own or the squad's), zones with their areas and firing positions, orders with the areas they send squads to, the character and weapon palettes, the selection and the armed place tool. search keeps the squads whose name, character or weapon has every word, and the zones whose name or an area's has. error says why the blocks did not read; a multiplayer map has none",
    r#"{"search?":"string"}"#,
    r#"{"groups":"[{index,name,parent,squads:[integer]}]","squads":"[{index,name,group,team,character,weapon,secondary,normal,legendary,zone,order,starts:[{index,name,position,facing,character,weapon,own_character,own_weapon}]}]","zones":"[{index,name,areas:[{index,name,mean,positions:[integer]}],positions:[{index,position,area}]}]","orders":"[{index,name,primary:[{kind,zone,area}],secondary:[{kind,zone,area}]}]","characters":"[{index,tag}]","weapons":"[{index,tag}]","selected":"target|null","placing":"squad|start|position|null","unsaved":"boolean","error?":"string"}"#,
    "{}",
);

const SELECT: MethodDef = def(
    m::ENCOUNTERS_SELECT,
    "Select an element of the squads (the picture's handles and the Squad pane follow it), or clear the selection with target null, and read its fields: each with its value (angles in radians), whether it sits under More, and whether it is read-only",
    r#"{"target":"target|null"}"#,
    r#"{"target":"target|null","fields?":"[{name,label,value,folded,read_only,help}]"}"#,
    r#"{"target":{"kind":"squad","index":0}}"#,
);

const EDIT: MethodDef = def(
    m::ENCOUNTERS_EDIT,
    "Edit the encounters as one undo step of the map. op set: fields of target ({name: value}; angles in radians, vectors [x,y,z], names as text; character and weapon are palette indices, -1 none). op add: kind character (tag: existing char path on this map, returns its palette index character), start (squad, position, facing?), position (zone, area, position), squad (name?; with a position, its first starting location is there, facing?, and it is of the character tag? or like the selected squad), zone (name?: with one area) or area (zone, name?). op remove: target (a squad, starting location or firing position; the map's own squads stay, and on a map with scripts its own starting locations). op fill: firing positions round area (zone, area, count? 8, spacing? 1.5, seed?, source? auto: on the pathfinding's floor sectors when the level has them round the area, else the ground; sectors; ground). op order: an order's area sets (order, set? primary|secondary, then add {zone, area, kind? 0 default, 1 search, 2 goal} or remove: the entry's index); a set that outgrows the map's room grows as other blocks do. op bind: every firing position (of zone?, else every zone) gets the pathfinding sector it stands on; answers bound, kept and missed (positions on no sector). An added, filled or moved firing position is bound in its own step. Growing a block past the map's room is refused while Edit > Allow growing full blocks is off. Answers the element made or edited, and what was added",
    r#"{"op":"set|add|remove|fill|bind|order","order?":"integer","set?":"primary|secondary","add?":"{zone,area,kind?}","remove?":"integer","target?":"target","fields?":"object","kind?":"start|position|squad|zone|area|character","tag?":"string","squad?":"integer","zone?":"integer","area?":"integer","position?":"[x,y,z]","facing?":"number (radians)","name?":"string","count?":"integer","spacing?":"number","seed?":"integer","source?":"auto|sectors|ground"}"#,
    r#"{"target":"target|null","added?":"[target]","character?":"integer","bound?":"integer","kept?":"integer","missed?":"[target]","unsaved":"boolean"}"#,
    r#"{"op":"set","target":{"kind":"squad","index":0},"fields":{"normal_count":3}}"#,
);

const CHECK: MethodDef = def(
    m::ENCOUNTERS_CHECK,
    "Check the open level's encounters against themselves and its AI pathfinding, as the World's Problems view of its squads does: squads with no spawns, zone or order, spawns with no character or off the pathfinding, zones with no areas, areas with no or few firing positions, firing positions off the pathfinding, not bound to their sector (bindable: encounters.edit op bind fixes it) or on sectors no link joins to their squad's spawns (unreachable; a jump or climb hint may join them in the game), orders with no or missing areas, and a level with no pathfinding. Errors first. severity keeps one level and up (error, warning, info); code keeps one code",
    r#"{"severity?":"error|warning|info","code?":"string"}"#,
    r#"{"findings":"[{code,severity,target:target|null,message,at:[x,y,z]|null,bindable}]","counts":"{error,warning,info}","pathfinding":"{sectors,islands}"}"#,
    "{}",
);

const LIVE: MethodDef = def(
    m::ENCOUNTERS_LIVE,
    "The paired game's AI as the World's Squads pane shows it In the game: each actor's squad (index and name), team, behaviour, combat status, position, the object its attention is on and where that is, and its pathfinding sector, read from the game's world.ai and world.query twice a second on a thread of ick's own. on true starts the reads (REFUSED with no paired game: Play first), on false stops them; with no on it answers the last read. squads counts the living actors of each squad the read names",
    r#"{"on?":"boolean"}"#,
    r#"{"on":"boolean","age_ms":"integer|null","at":"object|null","globals":"{on,initialised}|null","error":"string|null","actors":"[{datum,unit,squad,squad_name,team,behavior,combat_status,position,focus,focus_position,sector}]","squads":"[{squad,name,alive}]"}"#,
    "{}",
);

/// The Encounters editor's provider.
pub struct Encounters;

impl Provider for Encounters {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIST, SELECT, EDIT, CHECK, LIVE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::ENCOUNTERS_LIST => Some(list(app, &P(params))),
            m::ENCOUNTERS_SELECT => Some(select(app, &P(params))),
            m::ENCOUNTERS_EDIT => Some(edit(app, &P(params))),
            m::ENCOUNTERS_CHECK => Some(check(app, &P(params))),
            m::ENCOUNTERS_LIVE => Some(live(app, &P(params))),
            _ => None,
        }
    }
}

pub(super) fn refusal(r: Refusal) -> RpcError {
    match r {
        Refusal::Params(why) => err(code::INVALID_PARAMS, why),
        Refusal::Refused(why) => err(code::REFUSED, why),
    }
}

fn state(app: &App) -> Result<&EncounterState, RpcError> {
    app.session.encounters().ok_or_else(|| err(code::NO_DOCUMENT, "open a map to see its encounters"))
}

/// A target as the API writes it.
pub fn target_json(t: Target) -> Value {
    match t {
        Target::Start(s, i) => json!({"kind": "start", "squad": s, "index": i}),
        Target::Area(z, i) | Target::Position(z, i) => json!({"kind": t.kind(), "zone": z, "index": i}),
        Target::Group(i) | Target::Squad(i) | Target::Zone(i) | Target::Order(i) => {
            json!({"kind": t.kind(), "index": i})
        }
    }
}

fn target_of(v: &Value) -> Result<Target, RpcError> {
    let p = P(v);
    let index = p.usize("index")?;
    Ok(match p.str("kind")? {
        "group" => Target::Group(index),
        "squad" => Target::Squad(index),
        "start" => Target::Start(p.usize("squad")?, index),
        "zone" => Target::Zone(index),
        "area" => Target::Area(p.usize("zone")?, index),
        "position" => Target::Position(p.usize("zone")?, index),
        "order" => Target::Order(index),
        k => return Err(err(code::INVALID_PARAMS, format!("kind: no kind {k:?} (group, squad, start, zone, area, position, order)"))),
    })
}

fn val_json(v: &Val) -> Value {
    match v {
        Val::Int(i) => json!(i),
        Val::Float(f) => json!(f),
        Val::Vec3(v) => json!(v),
        Val::Text(t) => json!(t),
    }
}

/// `value` as field `name` of `target` takes it.
fn val_of(target: Target, name: &str, value: &Value) -> Result<Val, RpcError> {
    let field = fields(target)
        .iter()
        .find(|f| f.name == name)
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("fields: a {} has no field {name:?}", target.kind())))?;
    let bad = || err(code::INVALID_PARAMS, format!("fields.{name}: not a value of its kind ({value})"));
    Ok(match field.ty {
        Ty::I16 | Ty::U16 | Ty::U32 | Ty::StringId => Val::Int(value.as_i64().ok_or_else(bad)?),
        Ty::F32 | Ty::Angle => Val::Float(value.as_f64().ok_or_else(bad)? as f32),
        Ty::Vec3 => Val::Vec3(super::params::vec3(name, value)?),
        Ty::Name => Val::Text(value.as_str().ok_or_else(bad)?.to_owned()),
    })
}

fn tag_name(app: &App, r: scenario_edit::TagRef) -> Value {
    if r.is_none() {
        return Value::Null;
    }
    let name = app.session.scenario().and_then(|s| s.tags.get(&r.id)).and_then(|t| t.name.clone());
    json!(name.unwrap_or_else(|| format!("{}:{:#010x}", r.group, r.id.0)))
}

/// The fields of `target`.
pub fn fields_json(state: &EncounterState, target: Target) -> Value {
    let Some(raw) = state.now.raw(target) else {
        return Value::Null;
    };
    json!(fields(target)
        .iter()
        .map(|f| json!({
            "name": f.name,
            "label": f.label,
            "value": val_json(&f.read(raw)),
            "folded": f.folded,
            "read_only": f.read_only,
            "help": f.help,
        }))
        .collect::<Vec<_>>())
}

/// Every word of `query` is in `hay` (no case).
pub fn matches(query: &str, hay: &str) -> bool {
    let hay = hay.to_lowercase();
    query.split_whitespace().all(|w| hay.contains(&w.to_lowercase()))
}

fn list(app: &mut App, p: &P) -> Reply {
    let state = state(app)?;
    let search = p.opt_str("search")?.unwrap_or("");
    let e = &state.now;
    let weapons = app
        .session
        .scenario()
        .map(|s| s.block(scenario_edit::BlockKind::Weapons).palette.clone())
        .unwrap_or_default();
    let character = |i: i16| usize::try_from(i).ok().and_then(|i| state.now.characters.get(i)).map(|r| tag_name(app, *r));
    let weapon = |i: i16| usize::try_from(i).ok().and_then(|i| weapons.get(i)).map(|r| tag_name(app, *r));
    let mut out = Map::new();
    if let Some(why) = &state.error {
        out.insert("error".into(), json!(why));
    }
    let groups: Vec<Value> = e
        .groups
        .iter()
        .enumerate()
        .map(|(i, g)| {
            json!({
                "index": i,
                "name": enc::name32(g, 0),
                "parent": tags::bytes::i16_at(g, 0x20),
                "squads": e.squads.iter().enumerate().filter(|(_, s)| s.group() as i64 == i as i64).map(|(k, _)| k).collect::<Vec<_>>(),
            })
        })
        .collect();
    let mut squads = Vec::new();
    for (i, s) in e.squads.iter().enumerate() {
        let hay = format!(
            "{} {} {}",
            s.name(),
            character(s.character()).and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default(),
            weapon(s.weapon()).and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
        );
        if !matches(search, &hay) {
            continue;
        }
        let get = |name: &str| val_json(&e.get(Target::Squad(i), name).unwrap_or(Val::Int(-1)));
        let starts: Vec<Value> = s
            .starts
            .iter()
            .enumerate()
            .map(|(k, r)| {
                let (own_c, own_w) = (enc::start_character(r), enc::start_weapon(r));
                let c = if own_c >= 0 { own_c } else { s.character() };
                let w = if own_w >= 0 { own_w } else { s.weapon() };
                json!({
                    "index": k,
                    "name": state.start_name(r),
                    "position": enc::start_position(r),
                    "facing": enc::start_facing(r)[0],
                    "character": character(c),
                    "weapon": weapon(w),
                    "own_character": own_c >= 0,
                    "own_weapon": own_w >= 0,
                })
            })
            .collect();
        squads.push(json!({
            "index": i,
            "name": s.name(),
            "group": s.group(),
            "team": get("team"),
            "character": character(s.character()),
            "weapon": weapon(s.weapon()),
            "secondary": get("initial_secondary_weapon"),
            "normal": get("normal_count"),
            "legendary": get("legendary_count"),
            "zone": s.zone(),
            "order": s.order(),
            "starts": starts,
        }));
    }
    let mut zones = Vec::new();
    for (i, z) in e.zones.iter().enumerate() {
        let names = (0..z.areas.len()).filter_map(|a| z.area_name(a)).collect::<Vec<_>>().join(" ");
        if !matches(search, &format!("{} {names}", z.name())) {
            continue;
        }
        zones.push(json!({
            "index": i,
            "name": z.name(),
            "areas": (0..z.areas.len()).map(|a| json!({
                "index": a,
                "name": z.area_name(a),
                "mean": z.area_mean(a),
                "positions": z.area_positions(a),
            })).collect::<Vec<_>>(),
            "positions": z.positions.iter().enumerate().map(|(k, r)| json!({
                "index": k,
                "position": enc::position_at(r),
                "area": enc::position_area(r),
            })).collect::<Vec<_>>(),
        }));
    }
    let refs = |rs: &[enc::AreaRef]| {
        rs.iter().map(|r| json!({"kind": r.kind, "zone": r.zone, "area": r.area})).collect::<Vec<_>>()
    };
    let orders: Vec<Value> = e
        .orders
        .iter()
        .enumerate()
        .map(|(i, o)| json!({"index": i, "name": o.name(), "primary": refs(&o.primary), "secondary": refs(&o.secondary)}))
        .collect();
    out.insert("groups".into(), json!(groups));
    out.insert("squads".into(), json!(squads));
    out.insert("zones".into(), json!(zones));
    out.insert("orders".into(), json!(orders));
    out.insert(
        "characters".into(),
        json!(state.now.characters.iter().enumerate().map(|(i, r)| json!({"index": i, "tag": tag_name(app, *r)})).collect::<Vec<_>>()),
    );
    out.insert(
        "weapons".into(),
        json!(weapons.iter().enumerate().map(|(i, r)| json!({"index": i, "tag": tag_name(app, *r)})).collect::<Vec<_>>()),
    );
    out.insert("selected".into(), app.desk().encounter_selected().map_or(Value::Null, target_json));
    out.insert(
        "placing".into(),
        json!(app.encounters.placing.map(crate::app::encounters::Placing::name)),
    );
    out.insert("unsaved".into(), json!(state.is_modified()));
    Ok(Value::Object(out))
}

fn select(app: &mut App, p: &P) -> Reply {
    state(app)?;
    let target = match p.get("target") {
        None => None,
        Some(v) => Some(target_of(v)?),
    };
    app.encounter_apply(EncounterAction::Select(target)).map_err(refusal)?;
    let mut out = json!({"target": target.map_or(Value::Null, target_json)});
    if let Some(t) = target {
        out["fields"] = fields_json(state(app)?, t);
    }
    Ok(out)
}

fn edit(app: &mut App, p: &P) -> Reply {
    let names = {
        let e = &state(app)?.now;
        (
            e.ai_names().collect::<Vec<_>>(),
            e.zones.iter().map(|z| z.name()).collect::<Vec<_>>(),
        )
    };
    let named = |prefix: &str, taken: &[String]| -> Result<String, RpcError> {
        Ok(match p.opt_str("name")? {
            Some(n) => n.to_owned(),
            None => fresh_name(prefix, taken.iter().cloned()),
        })
    };
    let action = match p.str("op")? {
        "set" => {
            let target = target_of(p.get("target").ok_or_else(|| err(code::INVALID_PARAMS, "target is required"))?)?;
            let given = p
                .get("fields")
                .and_then(Value::as_object)
                .ok_or_else(|| err(code::INVALID_PARAMS, "fields: expected an object of {name: value}"))?;
            let fields = given
                .iter()
                .map(|(k, v)| Ok((k.clone(), val_of(target, k, v)?)))
                .collect::<Result<Vec<_>, RpcError>>()?;
            EncounterAction::Set { target, fields }
        }
        "add" => match p.str("kind")? {
            "character" => {
                let index = app.session.add_encounter_character(p.str("tag")?, None).map_err(|e| refusal(e.into()))?;
                return Ok(json!({"target": null, "character": index, "unsaved": state(app)?.is_modified()}));
            }
            "start" => EncounterAction::AddStart {
                squad: p.usize("squad")?,
                at: p.vec3("position")?,
                yaw: p.opt_f32("facing")?.unwrap_or(0.0),
            },
            "position" => EncounterAction::AddPosition {
                zone: p.usize("zone")?,
                area: p.usize("area")?,
                at: p.vec3("position")?,
            },
            "squad" if p.get("position").is_some() => EncounterAction::PlaceSquad {
                name: p.opt_str("name")?.map(str::to_owned),
                character: p.opt_str("tag")?.map(str::to_owned),
                at: p.vec3("position")?,
                yaw: p.opt_f32("facing")?.unwrap_or(0.0),
            },
            "squad" => EncounterAction::AddSquad { name: named("squad", &names.0)? },
            "zone" => EncounterAction::AddZone { name: named("zone", &names.1)? },
            "area" => {
                let zone = p.usize("zone")?;
                let taken: Vec<String> = state(app)?
                    .now
                    .zones
                    .get(zone)
                    .map(|z| (0..z.areas.len()).filter_map(|a| z.area_name(a)).collect())
                    .unwrap_or_default();
                EncounterAction::AddArea { zone, name: named("area", &taken)? }
            }
            k => return Err(err(code::INVALID_PARAMS, format!("kind: nothing of kind {k:?} is added (start, position, squad, zone, area, character)"))),
        },
        "remove" => EncounterAction::Remove(target_of(
            p.get("target").ok_or_else(|| err(code::INVALID_PARAMS, "target is required"))?,
        )?),
        "fill" => {
            let fill = &mut app.encounters.fill;
            if let Some(n) = p.opt_usize("count")? {
                fill.count = n;
            }
            if let Some(s) = p.opt_f32("spacing")? {
                fill.spacing = s;
            }
            if let Some(s) = p.opt_u64("seed")? {
                fill.seed = s;
            }
            if let Some(s) = p.opt_str("source")? {
                fill.source = FillSource::parse(s)
                    .ok_or_else(|| err(code::INVALID_PARAMS, format!("source: {s:?} is not auto, sectors or ground")))?;
            }
            EncounterAction::Fill { zone: p.usize("zone")?, area: p.usize("area")? }
        }
        "order" => {
            let order = p.usize("order")?;
            let set = match p.opt_str("set")?.unwrap_or("primary") {
                "primary" => AreaSet::Primary,
                "secondary" => AreaSet::Secondary,
                s => return Err(err(code::INVALID_PARAMS, format!("set: {s:?} is not primary or secondary"))),
            };
            match (p.get("add"), p.opt_usize("remove")?) {
                (Some(a), None) => {
                    let a = P(a);
                    let kind = match a.opt_u64("kind")? {
                        None => 0,
                        Some(k) if k <= 2 => k as u16,
                        Some(k) => return Err(err(code::INVALID_PARAMS, format!("add.kind: {k} is not 0 default, 1 search or 2 goal"))),
                    };
                    EncounterAction::AddOrderArea { order, set, zone: a.usize("zone")?, area: a.usize("area")?, kind }
                }
                (None, Some(index)) => EncounterAction::RemoveOrderArea { order, set, index },
                _ => return Err(err(code::INVALID_PARAMS, "order: give add {zone, area, kind?} or remove (an index), one of them")),
            }
        }
        "bind" => {
            state(app)?;
            let zone = p.opt_usize("zone")?;
            let r = app.session.bind_firing_positions(zone, None).map_err(|e| refusal(e.into()))?;
            app.encounters.selected = app.encounters.selected.or(zone.map(Target::Zone));
            return Ok(json!({
                "target": zone.map_or(Value::Null, |z| target_json(Target::Zone(z))),
                "bound": r.bound,
                "kept": r.kept,
                "missed": r.missed.iter().map(|&(z, p)| target_json(Target::Position(z, p))).collect::<Vec<_>>(),
                "unsaved": state(app)?.is_modified(),
            }));
        }
        op => return Err(err(code::INVALID_PARAMS, format!("op: no op {op:?} (set, add, remove, fill, bind, order)"))),
    };
    let before = match &action {
        EncounterAction::Fill { zone, area } => state(app)?.now.zones.get(*zone).map(|z| z.area_positions(*area).len()),
        _ => None,
    };
    let made = app.encounter_apply(action).map_err(refusal)?;
    let mut out = json!({
        "target": made.map_or(Value::Null, target_json),
        "unsaved": state(app)?.is_modified(),
    });
    if let (Some(n), Some(Target::Position(z, _))) = (before, made) {
        let run = state(app)?.now.zones[z].area_positions(p.usize("area").unwrap_or_default());
        out["added"] = json!(run[n.min(run.len())..].iter().map(|&k| target_json(Target::Position(z, k))).collect::<Vec<_>>());
    }
    Ok(out)
}

/// A finding as the API writes it.
pub fn finding_json(f: &enc::Finding) -> Value {
    json!({
        "code": f.code,
        "severity": f.severity.name(),
        "target": f.target.map_or(Value::Null, target_json),
        "message": f.message,
        "at": f.at,
        "bindable": f.bindable,
    })
}

fn check(app: &mut App, p: &P) -> Reply {
    if let Some(why) = &state(app)?.error {
        return Err(err(code::REFUSED, format!("the encounters do not read: {why}")));
    }
    let floor = match p.opt_str("severity")? {
        None | Some("info") => enc::Severity::Info,
        Some("warning") => enc::Severity::Warning,
        Some("error") => enc::Severity::Error,
        Some(s) => return Err(err(code::INVALID_PARAMS, format!("severity: {s:?} is not error, warning or info"))),
    };
    let only = p.opt_str("code")?.map(str::to_owned);
    let all = app.encounter_findings().to_vec();
    let mut counts = json!({"error": 0, "warning": 0, "info": 0});
    for f in &all {
        counts[f.severity.name()] = json!(counts[f.severity.name()].as_u64().unwrap_or(0) + 1);
    }
    let findings: Vec<Value> = all
        .iter()
        .filter(|f| f.severity <= floor && only.as_deref().is_none_or(|c| c == f.code))
        .map(finding_json)
        .collect();
    let (sectors, islands) = app.session.pathfinding().map_or((0, 0), |n| {
        let mut i = n.islands();
        i.sort_unstable();
        i.dedup();
        (n.sectors.len(), i.len())
    });
    Ok(json!({"findings": findings, "counts": counts, "pathfinding": {"sectors": sectors, "islands": islands}}))
}

fn live(app: &mut App, p: &P) -> Reply {
    let on = if p.has("on") { Some(p.bool("on")?) } else { None };
    match on {
        Some(true) => {
            let endpoint = paired_endpoint(app.pairing.published.as_ref()).map_err(|why| err(code::REFUSED, why))?;
            app.encounters.live.start(endpoint);
        }
        Some(false) => app.encounters.live.stop(),
        None => {}
    }
    let snap = app.encounters.live.snapshot();
    let names: Vec<String> = app.session.encounters().map(|s| s.now.squads.iter().map(|q| q.name()).collect()).unwrap_or_default();
    let mut alive = std::collections::BTreeMap::<usize, usize>::new();
    let actors: Vec<Value> = snap
        .actors
        .iter()
        .map(|a| {
            if let Some(s) = a.squad {
                *alive.entry(s).or_default() += 1;
            }
            json!({
                "datum": a.datum,
                "unit": a.unit,
                "squad": a.squad,
                "squad_name": a.squad.and_then(|s| names.get(s)),
                "team": a.team,
                "behavior": a.behavior,
                "combat_status": a.combat_status,
                "position": a.position,
                "focus": a.focus,
                "focus_position": a.focus_position,
                "sector": a.sector,
            })
        })
        .collect();
    let squads: Vec<Value> =
        alive.into_iter().map(|(s, n)| json!({"squad": s, "name": names.get(s), "alive": n})).collect();
    Ok(json!({
        "on": app.encounters.live.is_on(),
        "age_ms": snap.when.map(|w| w.elapsed().as_millis() as u64),
        "at": if snap.at.is_null() { Value::Null } else { snap.at },
        "globals": snap.globals,
        "error": snap.error,
        "actors": actors,
        "squads": squads,
    }))
}

/// `check.run`'s encounters area: [`check`]'s findings as content
/// findings (`encounters.<code>`, the target as `squad:0`,
/// `position:0/3`, `level`). Skipped with no map or no encounters.
pub fn content_check(app: &mut App, target: Option<&str>) -> Result<Vec<super::checks::Finding>, String> {
    use super::checks::{Finding, Severity};
    let state = app.session.encounters().ok_or("no map is open")?;
    if let Some(why) = &state.error {
        return Err(format!("the encounters do not read: {why}"));
    }
    if state.is_empty() {
        return Err("the level has no encounters".into());
    }
    let name = |t: Option<Target>| match t {
        None => "level".to_owned(),
        Some(Target::Start(s, i)) => format!("start:{s}/{i}"),
        Some(Target::Area(z, i)) => format!("area:{z}/{i}"),
        Some(Target::Position(z, i)) => format!("position:{z}/{i}"),
        Some(t @ (Target::Group(i) | Target::Squad(i) | Target::Zone(i) | Target::Order(i))) => format!("{}:{i}", t.kind()),
    };
    Ok(app
        .encounter_findings()
        .iter()
        .map(|f| Finding {
            area: "encounters",
            code: format!("encounters.{}", f.code),
            severity: match f.severity {
                enc::Severity::Error => Severity::Error,
                enc::Severity::Warning => Severity::Warning,
                enc::Severity::Info => Severity::Note,
            },
            message: f.message.clone(),
            target: name(f.target),
            path: None,
        })
        .filter(|f| target.is_none_or(|t| f.target.starts_with(t)))
        .collect())
}
