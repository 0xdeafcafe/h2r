//! `globals.*` and `limits.*`: the globals by what each value does
//! (`app/globals.rs`), and how near the open level is to what a game holds
//! (`app/limits.rs`; docs/apps/studio/globals-editor.md).
use game_values::areas::{self, Area, Body, Home, List, Row};
use game_values::difficulty;
use game_values::limits::{Near, PLAYING, Unit};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::limits::{Count, Measured};

/// The provider of `globals.*`.
#[derive(Default)]
pub struct Globals;

/// The provider of `limits.*`.
#[derive(Default)]
pub struct Limits;

const AREAS: MethodDef = def(
    m::GLOBALS_AREAS,
    "The areas of the Globals page by what they do, in its order: each with the values of it that are changed (`changed`), and the `lists` whose elements have the same rows",
    r#"{}"#,
    r#"{"areas":"[{part,id,name,body,changed,lists:[{id,name,path}]}]"}"#,
    r#"{}"#,
);

const READ: MethodDef = def(
    m::GLOBALS_READ,
    "The values of one area in the page's words. `home` is the tag that holds a value: globals, multiplayer, biped (the jump), model (the shield) or fall. A multiplayer level has two bodies, the Chief's and the Elite's: the first is read and globals.set writes both. `was` is what a changed value was, with `level` when it is this level's own and `disc` when `was` is the disc's; null for one that is not changed. `element` is which of each list's elements to read, the first by default. `why` says what is not in this level's file. `show` turns the open Globals page to the area",
    r#"{"area":"string (a globals.areas id)","element?":"integer","show?":"boolean (false)"}"#,
    r#"{"area":"string","name":"string","rows":"[{group,name,does,home,path,part,unit,value,why,was}]"}"#,
    r#"{"area":"movement"}"#,
);

const SET: MethodDef = def(
    m::GLOBALS_SET,
    "Set one value of the Globals page, as one undo step. It is for what tag.level.choose says, this level alone at first. How fast a landing hurts or kills (falling_damage[0].harmful_falling_velocity, .maximum_falling_velocity) writes the drop it comes to with it",
    r#"{"home?":"globals|multiplayer|biped|model|fall (globals)","path":"string","part?":"integer (of a value of two numbers)","value":"any (as tag.set takes it)"}"#,
    r#"{"home":"string","path":"string","part":"integer|null","value":"any","was":"{value,level,disc}|null"}"#,
    r#"{"path":"player_information[0].run_forward","value":3.0}"#,
);

const BACK: MethodDef = def(
    m::GLOBALS_BACK,
    "Put a value of the Globals page back, as one undo step: as it is everywhere when it is this level's own, else as the disc has it",
    r#"{"home?":"globals|multiplayer|biped|model|fall (globals)","path":"string","part?":"integer"}"#,
    r#"{"home":"string","path":"string","part":"integer|null","value":"any","was":"{value,level,disc}|null"}"#,
    r#"{"path":"player_information[0].run_forward"}"#,
);

const LIST: MethodDef = def(
    m::LIMITS_LIST,
    "What the open level has of everything a game has only so much room for, beside what the original Xbox and this game keep. `now` is null for one not read, `near` is room, close (from nine in ten) or over, and `places` whether limits.pick picks things. `playing` is what a running game fills: `now` and `most` are null until limits.measure has read them, `here` is what this build keeps until the game has said what it runs at, `raised` whether that is more than the original, and `measured` is never, waiting, reading, read or why it failed",
    r#"{}"#,
    r#"{"limits":"[{id,name,unit,now,xbox,here,near,places,counted,over,change,source}]","playing":"[{id,name,unit,now,most,xbox,here,raised,counted,source}]","measured":"string"}"#,
    r#"{}"#,
);

const PICK: MethodDef = def(
    m::LIMITS_PICK,
    "Pick what uses a limit in the level, all of it or the last `last` placed: with what is over, those are the ones to take out. Opens the Limits pane on it. `users` are what uses it, the most of a kind first",
    r#"{"id":"string (a limits.list id)","last?":"integer"}"#,
    r#"{"id":"string","picked":"integer","users":"[{name,count}]"}"#,
    r#"{"id":"scenery"}"#,
);

const MEASURE: MethodDef = def(
    m::LIMITS_MEASURE,
    "Read what the running game ick started fills. It answers at once: limits.list has the numbers when `measured` is read. Refused when no such game runs; game.play starts one",
    r#"{}"#,
    r#"{"measured":"string"}"#,
    r#"{}"#,
);

fn refused(e: String) -> agent_proto::RpcError {
    err(code::REFUSED, e)
}

const HOMES: [(&str, Home); 5] = [
    ("globals", Home::Globals),
    ("multiplayer", Home::Multiplayer),
    ("biped", Home::Biped),
    ("model", Home::Model),
    ("fall", Home::Fall),
];

fn home_word(home: Home) -> &'static str {
    HOMES.iter().find(|(_, h)| *h == home).map_or("globals", |(word, _)| *word)
}

fn home_of(p: &P) -> Result<Home, agent_proto::RpcError> {
    let Some(word) = p.opt_str("home")? else { return Ok(Home::Globals) };
    HOMES
        .iter()
        .find(|(w, _)| *w == word)
        .map(|(_, home)| *home)
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("home: globals, multiplayer, biped, model or fall, not {word:?}")))
}

fn whole(p: &P, key: &str) -> Result<Option<usize>, agent_proto::RpcError> {
    match &p.0[key] {
        Value::Null => Ok(None),
        v => v.as_u64().map(|n| Some(n as usize)).ok_or_else(|| err(code::INVALID_PARAMS, format!("{key}: a whole number"))),
    }
}

fn part_of(p: &P) -> Result<Option<u8>, agent_proto::RpcError> {
    match whole(p, "part")? {
        None => Ok(None),
        Some(n) => u8::try_from(n).map(Some).map_err(|_| err(code::INVALID_PARAMS, "part: 0 or 1")),
    }
}

impl Provider for Globals {
    fn methods(&self) -> Vec<MethodDef> {
        vec![AREAS, READ, SET, BACK]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::GLOBALS_AREAS => Ok(all_areas(app)),
            m::GLOBALS_READ => read(app, &p),
            m::GLOBALS_SET => set(app, &p),
            m::GLOBALS_BACK => back(app, &p),
            _ => return None,
        })
    }
}

fn body_word(body: Body) -> &'static str {
    match body {
        Body::Rows => "rows",
        Body::Difficulty => "difficulty",
        Body::Armour => "armour",
    }
}

fn all_areas(app: &mut App) -> Value {
    let mut out = Vec::new();
    for part in areas::PARTS {
        for area in part.areas {
            let lists: Vec<Value> = area.lists.iter().map(|l| json!({"id": l.id, "name": l.name, "path": l.path})).collect();
            out.push(json!({
                "part": part.name,
                "id": area.id,
                "name": area.name,
                "body": body_word(area.body),
                "changed": app.globals_changed(area),
                "lists": lists,
            }));
        }
    }
    json!({ "areas": out })
}

/// One value as [`READ`] answers it.
fn value_json(app: &mut App, home: Home, path: &str, part: Option<u8>) -> Value {
    let (value, why) = match app.globals_value(home, path, part) {
        Ok(value) => (value, None),
        Err(why) => (Value::Null, Some(why)),
    };
    let was = app.globals_was(home, path, part).map(|w| json!({"value": w.value, "level": w.level, "disc": w.disc}));
    json!({"home": home_word(home), "path": path, "part": part, "value": value, "why": why, "was": was})
}

fn row_json(app: &mut App, group: &str, home: Home, row: &Row, path: &str) -> Value {
    let mut out = value_json(app, home, path, row.part);
    out["group"] = json!(group);
    out["name"] = json!(row.name);
    out["does"] = json!(row.does);
    out["unit"] = json!(row.unit);
    out
}

/// The rows of element `n` of a list.
fn list_rows(app: &mut App, list: &List, n: usize, out: &mut Vec<Value>) {
    if n >= app.globals_count(list.home, list.path) {
        return;
    }
    let title = app.globals_title(list, n);
    for row in list.rows {
        out.push(row_json(app, &title, list.home, row, &format!("{}[{n}].{}", list.path, row.path)));
    }
}

fn difficulty_rows(app: &mut App, out: &mut Vec<Value>) {
    for group in difficulty::GROUPS {
        for row in group.rows {
            for (n, (name, _)) in difficulty::FOUR.iter().enumerate() {
                let mut cell = value_json(app, Home::Globals, &row.path(n), None);
                cell["group"] = json!(group.name);
                cell["name"] = json!(format!("{}, {}", row.name, name.to_lowercase()));
                cell["does"] = json!(row.does);
                cell["unit"] = json!("");
                out.push(cell);
            }
        }
    }
}

/// What each armour takes of damage `n`.
fn armour_rows(app: &mut App, n: usize, out: &mut Vec<Value>) {
    let damage = format!("{}[{n}]", areas::DAMAGES);
    let armours = format!("{damage}.{}", areas::ARMOURS);
    let name = |app: &App, at: &str| app.globals_value(Home::Globals, &format!("{at}.{}", areas::DAMAGE_NAME), None).unwrap_or(Value::Null);
    let kind = name(app, &damage);
    for k in 0..app.globals_count(Home::Globals, &armours) {
        let at = format!("{armours}[{k}]");
        let armour = name(app, &at);
        let mut row = value_json(app, Home::Globals, &format!("{at}.{}", areas::ARMOUR_TIMES), None);
        row["group"] = kind.clone();
        row["name"] = armour;
        row["does"] = json!("Times the damage's own harm to this armour");
        row["unit"] = json!("\u{d7}");
        out.push(row);
    }
}

fn read(app: &mut App, p: &P) -> Reply {
    let id = p.str("area")?;
    let area: &'static Area =
        areas::by_id(id).ok_or_else(|| err(code::INVALID_PARAMS, format!("no area {id:?}: globals.areas has them")))?;
    app.globals_tag().map_err(refused)?;
    if p.bool("show")? {
        app.globals.area = Some(area.id);
    }
    let n = whole(p, "element")?.unwrap_or(0);
    let mut rows = Vec::new();
    match area.body {
        Body::Difficulty => difficulty_rows(app, &mut rows),
        Body::Armour => armour_rows(app, n, &mut rows),
        Body::Rows => {
            for group in area.groups {
                for row in group.rows {
                    rows.push(row_json(app, group.name, group.home, row, row.path));
                }
            }
            for list in area.lists {
                list_rows(app, list, n, &mut rows);
            }
        }
    }
    Ok(json!({"area": area.id, "name": area.name, "rows": rows}))
}

fn set(app: &mut App, p: &P) -> Reply {
    let (home, path, part) = (home_of(p)?, p.str("path")?, part_of(p)?);
    let value = p.0.get("value").ok_or_else(|| err(code::INVALID_PARAMS, "value: what to set it to"))?;
    app.globals_set(home, path, part, value).map_err(refused)?;
    Ok(value_json(app, home, path, part))
}

fn back(app: &mut App, p: &P) -> Reply {
    let (home, path, part) = (home_of(p)?, p.str("path")?, part_of(p)?);
    app.globals_back(home, path, part).map_err(refused)?;
    Ok(value_json(app, home, path, part))
}

impl Provider for Limits {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIST, PICK, MEASURE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::LIMITS_LIST => limits(app),
            m::LIMITS_PICK => pick(app, &p),
            m::LIMITS_MEASURE => match app.measure_off() {
                Some(why) => Err(refused(why)),
                None => {
                    app.measure();
                    Ok(json!({ "measured": measured_word(&app.limits.measured()) }))
                }
            },
            _ => return None,
        })
    }
}

fn unit_word(unit: Unit) -> &'static str {
    match unit {
        Unit::Bytes => "bytes",
        Unit::Count => "count",
    }
}

fn near_word(near: Near) -> &'static str {
    match near {
        Near::Room => "room",
        Near::Close => "close",
        Near::Over => "over",
    }
}

fn measured_word(measured: &Measured) -> &str {
    match measured {
        Measured::Never => "never",
        Measured::Waiting => "waiting",
        Measured::Reading => "reading",
        Measured::Read(_) => "read",
        Measured::Failed(why) => why,
    }
}

fn count_json(app: &App, count: &Count) -> Value {
    let l = &count.limit;
    json!({
        "id": l.id,
        "name": l.name,
        "unit": unit_word(l.unit),
        "now": count.now,
        "xbox": l.xbox,
        "here": l.here,
        "near": near_word(count.near()),
        "places": app.limit_places(l.id).is_some(),
        "counted": l.counted,
        "over": l.over,
        "change": l.change,
        "source": l.source,
    })
}

fn limits(app: &mut App) -> Reply {
    let counts = app.limit_counts();
    if counts.is_empty() {
        return Err(err(code::NO_DOCUMENT, "open a level first"));
    }
    let measured = app.limits.measured();
    let seen = |id: &str| match &measured {
        Measured::Read(all) => all.iter().find(|(k, _)| *k == id).map(|(_, seen)| *seen),
        _ => None,
    };
    let playing: Vec<Value> = PLAYING
        .iter()
        .map(|l| {
            let s = seen(l.id);
            json!({
                "id": l.id,
                "name": l.name,
                "unit": unit_word(l.unit),
                "now": s.map(|s| s.now),
                "most": s.map(|s| s.most),
                "xbox": l.xbox,
                "here": s.map_or(l.here, |s| s.here),
                "raised": l.raised(),
                "counted": l.counted,
                "source": l.source,
            })
        })
        .collect();
    let rows: Vec<Value> = counts.iter().map(|c| count_json(app, c)).collect();
    Ok(json!({"limits": rows, "playing": playing, "measured": measured_word(&measured)}))
}

fn pick(app: &mut App, p: &P) -> Reply {
    let (id, last) = (p.str("id")?, whole(p, "last")?);
    let Some(block) = app.limit_places(id) else {
        return Err(refused(format!("{id:?} counts nothing that is placed in the open level")));
    };
    app.pick_limit(Some(id)).map_err(refused)?;
    app.frame.drawer = Some(crate::app::frame::Drawer::Limits);
    let picked = match last {
        Some(n) => app.pick_last(n).map_err(refused)?,
        None => app.session.scenario().map_or(0, |s| s.block(block).len()),
    };
    let count = app.picked_limit();
    let users: Vec<Value> = count
        .map(|c| app.limit_users(c.limit.what))
        .unwrap_or_default()
        .iter()
        .map(|u| json!({"name": u.name, "count": u.at.len()}))
        .collect();
    Ok(json!({"id": id, "picked": picked, "users": users}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::shell_tests::{Temp, level_app};

    #[test]
    fn a_home_is_known_by_its_word() {
        for home in Home::ALL {
            let params = json!({"home": home_word(home)});
            assert_eq!(home_of(&P(&params)).unwrap(), home);
        }
        assert_eq!(home_of(&P(&json!({}))).unwrap(), Home::Globals);
        assert!(home_of(&P(&json!({"home": "sky"}))).is_err());
        assert!(part_of(&P(&json!({"part": "one"}))).is_err());
    }

    #[test]
    fn the_areas_are_told_with_no_level_open() {
        let told = Globals.call(&mut App::new(), m::GLOBALS_AREAS, &json!({})).unwrap().unwrap();
        assert_eq!(told["areas"].as_array().unwrap().len(), areas::all().count());
        assert!(Globals.call(&mut App::new(), m::GLOBALS_READ, &json!({"area": "nothing"})).unwrap().is_err());
    }

    #[test]
    fn a_limit_picks_the_last_of_what_uses_it() {
        let t = Temp::new("limits-api");
        let mut app = level_app(&t.0);
        let told = Limits.call(&mut app, m::LIMITS_LIST, &json!({})).unwrap().unwrap();
        assert_eq!(told["measured"], "never");
        let lights = told["playing"].as_array().unwrap().iter().find(|r| r["id"] == "lights").unwrap();
        assert_eq!((&lights["now"], &lights["raised"]), (&Value::Null, &json!(true)));
        assert!(lights["here"].as_u64() > lights["xbox"].as_u64());
        let rows = told["limits"].as_array().unwrap();
        let row = rows.iter().find(|r| r["places"] == true && r["now"].as_u64() > Some(0)).expect("a placement in the test level");
        let picked = Limits.call(&mut app, m::LIMITS_PICK, &json!({"id": row["id"], "last": 1})).unwrap().unwrap();
        assert_eq!(picked["picked"], 1);
        assert_eq!(app.session.selection().len(), 1);
        assert!(Limits.call(&mut app, m::LIMITS_PICK, &json!({"id": "file"})).unwrap().is_err());
    }
}
