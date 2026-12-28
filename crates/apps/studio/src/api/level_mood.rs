//! `level_mood.*` (docs/apps/studio/level-mood.md, "By an agent"): one pick
//! for the whole look of the open level, by the functions the Mood tab calls
//! (`app::mood`).

use level_mood::{Ask, Mood, Row, USUAL_SHARE, Which};
use serde_json::{Value, json};
use sky_light::grade::Grade;
use studio_proto::{code, method as m};

use super::level_sky::{level, written};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::mood::{Done, PICK_FIRST};

const STATE_RESULT: &str = r#"{"map":"string","mood":"string|null","name":"string|null","strong":"number|null","mix":"{mood,share}|null","waits":"string|null (the mood the level opened next gets)","rows":"[{row,label,says,locked,changed,off,xbox}]","locked":"[string]","wash":"{tint,temperature,brightness}","lamps":"[r,g,b]|null (null with none)","contrast":"number","colour":"number","off":"string|null","notes":"[string]"}"#;

const LIST: MethodDef = def(
    m::LEVEL_MOOD_LIST,
    "The moods a level can be given, in the order of their cards. Each has the name the other calls take, what it is called and what it looks like. Those a person kept (level_mood.keep) are in `own`, and the other calls take them too",
    "{}",
    LIST_RESULT,
    "{}",
);

const LIST_RESULT: &str = r#"{"moods":"[{mood,name,about}]","own":"[{mood,name}]","rows":"[{row,label,xbox}]"}"#;

const KEEP: MethodDef = def(
    m::LEVEL_MOOD_KEEP,
    "Keep how the open level looks as a mood of the person's own. It is beside the twelve on every level. `name` is what its card is called, \"My mood\" and a number with none given. It is kept in Studio's data folder and the level is not changed. Of water it has the look most of the level's own water has, and it leaves water alone when the level has none of its own. INVALID_PARAMS for a name that is taken",
    r#"{"name?":"string"}"#,
    r#"{"mood":"string","name":"string"}"#,
    r#"{"name":"Red dawn"}"#,
);

const RENAME: MethodDef = def(
    m::LEVEL_MOOD_RENAME,
    "Call a mood the person kept by another name, on every level. `mood` is its name in level_mood.list. INVALID_PARAMS for one of the twelve, one there is not, or a name that is taken",
    r#"{"mood":"string","name":"string"}"#,
    LIST_RESULT,
    r#"{"mood":"my-1","name":"Red dawn"}"#,
);

const REMOVE: MethodDef = def(
    m::LEVEL_MOOD_REMOVE,
    "Take a mood the person kept off the cards, for good: Undo does not bring it back. A level that has it keeps it. INVALID_PARAMS for one of the twelve or one there is not",
    r#"{"mood":"string"}"#,
    LIST_RESULT,
    r#"{"mood":"my-1"}"#,
);

const GIVE: MethodDef = def(
    m::LEVEL_MOOD_GIVE,
    "Have the open level's mood wait for the level that is opened next (doc.open). That one gets it as strong and with the same mix, as one step of its Undo. With `give` false it waits no more. `waits` of level_mood.state is the mood that does. REFUSED on a level with no mood",
    r#"{"give?":"boolean (true)"}"#,
    STATE_RESULT,
    "{}",
);

const STATE: MethodDef = def(
    m::LEVEL_MOOD_STATE,
    "The mood the open level has and what of the level it set. `mood` is null on a level with none. Each of `rows` is one thing a mood sets: `says` is what the level has of it, `changed` whether that was changed by hand since, `off` why it does nothing here (Retail lighting, water the level came with), and `xbox` whether an original Xbox has it the same, another way or not. NO_DOCUMENT with no level open",
    "{}",
    STATE_RESULT,
    "{}",
);

const SET: MethodDef = def(
    m::LEVEL_MOOD_SET,
    "Give the open level a mood, all of it as one step of Undo. It sets the hour, sun, sky light, clouds, fog, weather, wind, water, lamps, sound and how the picture is drawn. The level's own sky is kept and only tinted. `mood` is a name of level_mood.list, or null to take the mood off, `strong` how much of it, above 0 to 1 (0.85 with none given), and `mix` a second mood with `share` of it, 0 to 1. Without `mood` the one the level has takes the other values, and keeps what was changed by hand. `locked` names the rows this call and later ones leave alone, and [] lets them all go. The mood and the locks are kept with the level. INVALID_PARAMS for a mood or a row there is not, REFUSED on a level with no mood to change or whose fog has nowhere to be kept",
    r#"{"mood?":"string|null","strong?":"number","mix?":"string|null","share?":"number","locked?":"[hour|tint|temperature|brightness|clouds|sun|light|fog|falls|wind|water|lamps|sound|picture|contrast|colour]"}"#,
    STATE_RESULT,
    r#"{"mood":"golden-hour","strong":0.8,"locked":["wind"]}"#,
);

const WORDS: MethodDef = def(
    m::LEVEL_MOOD_WORDS,
    "Give the open level the mood that words ask for, as one step of Undo. They can name an hour, a weather or a water beside it: \"moody at dusk with a rough sea\". `notes` names the words that mean nothing. INVALID_PARAMS when none of them means anything, and nothing is changed then",
    r#"{"words":"string"}"#,
    STATE_RESULT,
    r#"{"words":"moody at dusk"}"#,
);

const ADJUST: MethodDef = def(
    m::LEVEL_MOOD_ADJUST,
    "Change by hand how the level's mood treats its own sky and its picture, as one step of Undo. `tint` is three numbers the sky is multiplied by, 0 to 2, `temperature` -100 cold to 100 warm, `brightness` 0.05 to 3, `contrast` 0 to 0.5 and `colour`, how strong colours are, 0.5 to 1.3. `lamps` is the hue the lamps go to, three numbers of 0 to 1: each stays as bright. What is not given stays. REFUSED on a level with no mood, and for `lamps` on one with no lamp whose colour can be changed",
    r#"{"lamps?":"[r,g,b]","tint?":"[r,g,b]","temperature?":"number","brightness?":"number","contrast?":"number","colour?":"number"}"#,
    STATE_RESULT,
    r#"{"temperature":10}"#,
);

pub struct LevelMoodApi;

impl Provider for LevelMoodApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIST, STATE, SET, WORDS, ADJUST, KEEP, RENAME, REMOVE, GIVE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        let run: fn(&mut App, &P) -> Reply = match method {
            // These need no level.
            m::LEVEL_MOOD_LIST => return Some(Ok(list(app))),
            m::LEVEL_MOOD_RENAME => return Some(rename(app, &p)),
            m::LEVEL_MOOD_REMOVE => return Some(remove(app, &p)),
            m::LEVEL_MOOD_STATE => |app, _| Ok(state(app, Vec::new())),
            m::LEVEL_MOOD_SET => set,
            m::LEVEL_MOOD_WORDS => words,
            m::LEVEL_MOOD_ADJUST => adjust,
            m::LEVEL_MOOD_KEEP => keep,
            m::LEVEL_MOOD_GIVE => give,
            _ => return None,
        };
        Some(level(app).and_then(|()| run(app, &p)))
    }
}

fn invalid(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, why.into())
}

fn refused(why: String) -> agent_proto::RpcError {
    err(code::REFUSED, why)
}

/// How an original Xbox has a row.
fn xbox(row: Row) -> &'static str {
    match row.on_xbox() {
        level_mood::Xbox::Same => "same",
        level_mood::Xbox::AnotherWay => "another way",
        level_mood::Xbox::LeftOut => "left out",
    }
}

fn list(app: &App) -> Value {
    json!({
        "own": app.moods_own().iter().map(|own| json!({"mood": own.key, "name": own.name})).collect::<Vec<_>>(),
        "moods": Mood::ALL.map(|mood| json!({"mood": mood.key(), "name": mood.name(), "about": mood.about()})),
        "rows": Row::ALL.map(|row| json!({"row": row.key(), "label": row.label(), "xbox": xbox(row)})),
    })
}

fn keep(app: &mut App, p: &P) -> Reply {
    let name = p.opt_str("name")?;
    if let Some(why) = app.mood_off() {
        return Err(refused(why));
    }
    let own = app.mood_keep_own(name).map_err(invalid)?;
    Ok(json!({"mood": own.key, "name": own.name}))
}

/// The key of the mood of the person's own that `mood` names.
fn own(app: &App, p: &P) -> Result<String, agent_proto::RpcError> {
    let name = p.str("mood")?;
    match app.mood_called(name) {
        Some(Which::Own(own)) => Ok(own.key),
        Some(Which::Of(_)) => Err(invalid(format!("mood {name:?} is one of the twelve, which stay as they are"))),
        None => Err(invalid(format!("mood {name:?}: no such mood (level_mood.list has them)"))),
    }
}

fn rename(app: &mut App, p: &P) -> Reply {
    let key = own(app, p)?;
    app.mood_rename(&key, p.str("name")?).map_err(invalid)?;
    Ok(list(app))
}

fn remove(app: &mut App, p: &P) -> Reply {
    let key = own(app, p)?;
    app.mood_remove(&key).map_err(refused)?;
    Ok(list(app))
}

fn give(app: &mut App, p: &P) -> Reply {
    if p.has("give") && !p.bool("give")? {
        app.mood_give_not();
    } else {
        app.mood_give().map_err(refused)?;
    }
    Ok(state(app, Vec::new()))
}

fn state(app: &mut App, notes: Vec<String>) -> Value {
    let ask = app.mood_now();
    let rows: Vec<Value> = app
        .mood_rows()
        .into_iter()
        .map(|now| {
            let row = now.row;
            json!({"row": row.key(), "label": row.label(), "says": now.says, "locked": now.locked, "changed": now.changed, "off": now.off, "xbox": xbox(row)})
        })
        .collect();
    let (wash, grade) = (app.mood_wash_now(), app.pairing.environment.draft.grade);
    json!({
        "map": crate::app::light_sets::map_of(app),
        "mood": ask.as_ref().map(|ask| ask.mood.key()),
        "waits": app.mood_giving(),
        "name": app.mood_said(),
        "strong": ask.as_ref().map(|ask| ask.strong),
        "mix": ask.as_ref().and_then(|ask| ask.mix.as_ref()).map(|(mood, share)| json!({"mood": mood.key(), "share": share})),
        "rows": rows,
        "locked": app.mood_locked().iter().map(|row| row.key()).collect::<Vec<_>>(),
        "wash": {"tint": wash.tint, "temperature": wash.warmth, "brightness": wash.bright},
        "lamps": app.mood_lamps_now(),
        "contrast": grade.contrast,
        "colour": grade.colour,
        "off": app.mood_off(),
        "notes": notes,
    })
}

fn did(app: &mut App, done: Result<Done, String>) -> Reply {
    let done = done.map_err(refused)?;
    written(app);
    Ok(state(app, done.notes))
}

fn mood(app: &App, name: &str) -> Result<Which, agent_proto::RpcError> {
    let known = || {
        let mut keys: Vec<&str> = Mood::ALL.into_iter().map(Mood::key).collect();
        keys.extend(app.moods_own().iter().map(|own| own.key.as_str()));
        keys.join(", ")
    };
    app.mood_called(name).ok_or_else(|| invalid(format!("mood {name:?}: one of {}", known())))
}

/// A number of `p` that is in its range.
fn within(p: &P, key: &str, [least, most]: [f32; 2]) -> Result<Option<f32>, agent_proto::RpcError> {
    let value = p.opt_f32(key)?;
    match value {
        Some(v) if !(least..=most).contains(&v) => Err(invalid(format!("{key}: {least} to {most}"))),
        value => Ok(value),
    }
}

fn set(app: &mut App, p: &P) -> Reply {
    let row = |row: &Value| {
        let known = row.as_str().and_then(Row::named);
        known.ok_or_else(|| invalid(format!("locked {row}: one of {}", Row::ALL.map(Row::key).join(", "))))
    };
    let locked = match p.get("locked") {
        None | Some(Value::Null) => None,
        Some(list) => {
            let list = list.as_array().ok_or_else(|| invalid("locked: a list of rows"))?;
            Some(list.iter().map(row).collect::<Result<Vec<Row>, _>>()?)
        }
    };
    let strong = within(p, "strong", [0.01, 1.0])?;
    let share = within(p, "share", [0.0, 1.0])?;
    let picked = p.opt_str("mood")?.map(|name| mood(app, name)).transpose()?;
    let other = p.opt_str("mix")?.map(|name| mood(app, name)).transpose()?;
    // Null names something too: none.
    let named = |key: &str| p.0.get(key).is_some();
    let off = named("mood") && picked.is_none();
    let is = app.mood_now();
    if off && (strong.is_some() || other.is_some() || share.is_some()) {
        return Err(invalid("mood null takes the mood off, and has no strength and no mix"));
    }
    let asks = named("mood") || named("mix") || strong.is_some() || share.is_some();
    if !asks && locked.is_none() {
        return Err(invalid("a mood, how strong, a mix, or what is locked"));
    }
    if asks && picked.is_none() && is.is_none() {
        return Err(refused(PICK_FIRST.into()));
    }
    // Locks and a mood in one call are one step.
    let put = |app: &mut App, ask: Ask| match locked.clone() {
        Some(locked) => app.mood_set_but(ask, locked),
        None => app.mood_set(ask),
    };
    if !asks {
        app.mood_lock_only(locked.clone().unwrap_or_default()).map_err(refused)?;
        written(app);
        return Ok(state(app, Vec::new()));
    }
    if off {
        let is = is.ok_or_else(|| refused("The level has no mood".into()))?;
        let done = put(app, Ask { strong: 0.0, ..is });
        return did(app, done);
    }
    let start = picked.map(Ask::of).or(is).ok_or_else(|| refused(PICK_FIRST.into()))?;
    let had = start.mix.clone().filter(|_| !(named("mix") && other.is_none()));
    let mix = match (other, had) {
        (Some(other), had) => Some((other, share.or(had.map(|(_, had)| had)).unwrap_or(USUAL_SHARE))),
        (None, Some((had, was))) => Some((had, share.unwrap_or(was))),
        (None, None) if share.is_some() => return Err(invalid("share: name the second mood in mix")),
        (None, None) => None,
    };
    let done = put(app, Ask { strong: strong.unwrap_or(start.strong), mix, ..start });
    did(app, done)
}

fn words(app: &mut App, p: &P) -> Reply {
    let words = p.opt_str("words")?.filter(|words| !words.trim().is_empty()).ok_or_else(|| invalid("words: what the level is to look like"))?;
    let said = level_mood::read(words);
    if said.is_empty() && app.mood_called(words).is_none() {
        return Err(invalid(said.problem().unwrap_or_else(|| "words: say a mood, an hour or a water".into())));
    }
    let done = app.mood_words(words);
    did(app, done)
}

/// Three numbers of `p`, each up to `most`.
fn three(p: &P, key: &str, most: f32) -> Result<Option<[f32; 3]>, agent_proto::RpcError> {
    let Some(given) = p.get(key) else { return Ok(None) };
    let parts: Vec<f32> = given.as_array().into_iter().flatten().filter_map(Value::as_f64).map(|v| v as f32).collect();
    let rgb: [f32; 3] = parts.try_into().map_err(|_| invalid(format!("{key}: three numbers")))?;
    if !rgb.iter().all(|v| (0.0..=most).contains(v)) {
        return Err(invalid(format!("{key}: each is 0 to {most}")));
    }
    Ok(Some(rgb))
}

fn adjust(app: &mut App, p: &P) -> Reply {
    let (tint, lamps) = (three(p, "tint", 2.0)?, three(p, "lamps", 1.0)?);
    let warmth = within(p, "temperature", [-100.0, 100.0])?;
    let bright = within(p, "brightness", [0.05, 3.0])?;
    let contrast = within(p, "contrast", sky_light::grade::CONTRAST)?;
    let colour = within(p, "colour", sky_light::grade::COLOUR)?;
    let (wash, grade) = (tint.is_some() || warmth.is_some() || bright.is_some(), contrast.is_some() || colour.is_some());
    if !wash && !grade && lamps.is_none() {
        return Err(invalid("a tint, a temperature, a brightness, the lamps, a contrast or a colour"));
    }
    if app.mood_now().is_none() {
        return Err(refused(PICK_FIRST.into()));
    }
    // All of it is one step, and the lamps, which can be refused, go first.
    if let Some(lamps) = lamps {
        app.mood_lamps(lamps, true).map_err(refused)?;
    }
    if wash {
        let had = app.mood_wash_now();
        let next = sky_edit::Wash { tint: tint.unwrap_or(had.tint), warmth: warmth.unwrap_or(had.warmth), bright: bright.unwrap_or(had.bright) };
        app.mood_wash(next, lamps.is_none()).map_err(refused)?;
    }
    if grade {
        let had = app.pairing.environment.draft.grade;
        let next = Grade { contrast: contrast.unwrap_or(had.contrast), colour: colour.unwrap_or(had.colour) };
        app.mood_grade(next, !wash && lamps.is_none()).map_err(refused)?;
    }
    written(app);
    Ok(state(app, Vec::new()))
}
