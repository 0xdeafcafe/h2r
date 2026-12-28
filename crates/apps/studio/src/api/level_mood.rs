//! `level_mood.*` (docs/apps/studio/level-mood.md, "By an agent"): one pick
//! for the whole look of the open level, by the functions the Mood tab calls
//! (`app::mood`).

use level_mood::{Ask, Mood, Row, USUAL_SHARE};
use serde_json::{Value, json};
use sky_light::grade::Grade;
use studio_proto::{code, method as m};

use super::level_sky::{level, written};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::mood::{Done, PICK_FIRST};

const STATE_RESULT: &str = r#"{"map":"string","mood":"string|null","name":"string|null","strong":"number|null","mix":"{mood,share}|null","rows":"[{row,label,says,locked,changed,off,xbox}]","locked":"[string]","wash":"{tint,temperature,brightness}","contrast":"number","colour":"number","off":"string|null","notes":"[string]"}"#;

const LIST: MethodDef = def(
    m::LEVEL_MOOD_LIST,
    "The moods a level can be given, in the order of their cards: each with the name the other calls take, what it is called and what it looks like",
    "{}",
    r#"{"moods":"[{mood,name,about}]","rows":"[{row,label,xbox}]"}"#,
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
    "Give the open level a mood, all of it as one step of Undo: hour, sun, sky light, clouds, fog, weather, wind, water, sound and how the picture is drawn. The level's own sky is kept and only tinted. `mood` is a name of level_mood.list, or null to take the mood off, `strong` how much of it, above 0 to 1 (0.85 with none given), and `mix` a second mood with `share` of it, 0 to 1. Without `mood` the one the level has takes the other values, and keeps what was changed by hand. `locked` names the rows this call and later ones leave alone, and [] lets them all go. The mood and the locks are kept with the level. INVALID_PARAMS for a mood or a row there is not, REFUSED on a level with no mood to change or whose fog has nowhere to be kept",
    r#"{"mood?":"string|null","strong?":"number","mix?":"string|null","share?":"number","locked?":"[hour|tint|temperature|brightness|clouds|sun|light|fog|falls|wind|water|sound|picture|contrast|colour]"}"#,
    STATE_RESULT,
    r#"{"mood":"golden-hour","strong":0.8,"locked":["wind"]}"#,
);

const WORDS: MethodDef = def(
    m::LEVEL_MOOD_WORDS,
    "Give the open level the mood that words ask for, with an hour, a weather or a water beside it, as one step of Undo: \"moody at dusk with a rough sea\". `notes` names the words that mean nothing. INVALID_PARAMS when none of them means anything, and nothing is changed then",
    r#"{"words":"string"}"#,
    STATE_RESULT,
    r#"{"words":"moody at dusk"}"#,
);

const ADJUST: MethodDef = def(
    m::LEVEL_MOOD_ADJUST,
    "Change by hand how the level's mood treats its own sky and its picture, as one step of Undo. `tint` is three numbers the sky is multiplied by, 0 to 2, `temperature` -100 cold to 100 warm, `brightness` 0.05 to 3, `contrast` 0 to 0.5 and `colour`, how strong colours are, 0.5 to 1.3. What is not given stays. REFUSED on a level with no mood",
    r#"{"tint?":"[r,g,b]","temperature?":"number","brightness?":"number","contrast?":"number","colour?":"number"}"#,
    STATE_RESULT,
    r#"{"temperature":10}"#,
);

pub struct LevelMoodApi;

impl Provider for LevelMoodApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIST, STATE, SET, WORDS, ADJUST]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        let run: fn(&mut App, &P) -> Reply = match method {
            m::LEVEL_MOOD_LIST => return Some(Ok(list())),
            m::LEVEL_MOOD_STATE => |app, _| Ok(state(app, Vec::new())),
            m::LEVEL_MOOD_SET => set,
            m::LEVEL_MOOD_WORDS => words,
            m::LEVEL_MOOD_ADJUST => adjust,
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

fn list() -> Value {
    json!({
        "moods": Mood::ALL.map(|mood| json!({"mood": mood.key(), "name": mood.name(), "about": mood.about()})),
        "rows": Row::ALL.map(|row| json!({"row": row.key(), "label": row.label(), "xbox": xbox(row)})),
    })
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
        "mood": ask.map(|ask| ask.mood.key()),
        "name": app.mood_said(),
        "strong": ask.map(|ask| ask.strong),
        "mix": ask.and_then(|ask| ask.mix).map(|(mood, share)| json!({"mood": mood.key(), "share": share})),
        "rows": rows,
        "locked": app.mood_locked().iter().map(|row| row.key()).collect::<Vec<_>>(),
        "wash": {"tint": wash.tint, "temperature": wash.warmth, "brightness": wash.bright},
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

fn mood(name: &str) -> Result<Mood, agent_proto::RpcError> {
    Mood::named(name).ok_or_else(|| invalid(format!("mood {name:?}: one of {}", Mood::ALL.map(Mood::key).join(", "))))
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
    let picked = p.opt_str("mood")?.map(mood).transpose()?;
    let other = p.opt_str("mix")?.map(mood).transpose()?;
    let named = |key: &str| p.get(key).is_some();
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
    let had = start.mix.filter(|_| !(named("mix") && other.is_none()));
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
    if said.is_empty() {
        return Err(invalid(said.problem().unwrap_or_else(|| "words: say a mood, an hour or a water".into())));
    }
    let done = app.mood_words(words);
    did(app, done)
}

fn adjust(app: &mut App, p: &P) -> Reply {
    let tint = match p.get("tint") {
        None | Some(Value::Null) => None,
        Some(tint) => {
            let parts: Vec<f32> = tint.as_array().into_iter().flatten().filter_map(Value::as_f64).map(|v| v as f32).collect();
            let tint: [f32; 3] = parts.try_into().map_err(|_| invalid("tint: three numbers"))?;
            if !tint.iter().all(|v| (0.0..=2.0).contains(v)) {
                return Err(invalid("tint: each is 0 to 2"));
            }
            Some(tint)
        }
    };
    let warmth = within(p, "temperature", [-100.0, 100.0])?;
    let bright = within(p, "brightness", [0.05, 3.0])?;
    let contrast = within(p, "contrast", sky_light::grade::CONTRAST)?;
    let colour = within(p, "colour", sky_light::grade::COLOUR)?;
    let (wash, grade) = (tint.is_some() || warmth.is_some() || bright.is_some(), contrast.is_some() || colour.is_some());
    if !wash && !grade {
        return Err(invalid("a tint, a temperature, a brightness, a contrast or a colour"));
    }
    if app.mood_now().is_none() {
        return Err(refused(PICK_FIRST.into()));
    }
    if wash {
        let had = app.mood_wash_now();
        let next = sky_edit::Wash { tint: tint.unwrap_or(had.tint), warmth: warmth.unwrap_or(had.warmth), bright: bright.unwrap_or(had.bright) };
        app.mood_wash(next, true).map_err(refused)?;
    }
    if grade {
        let had = app.pairing.environment.draft.grade;
        let next = Grade { contrast: contrast.unwrap_or(had.contrast), colour: colour.unwrap_or(had.colour) };
        // With a tint it is one step.
        app.mood_grade(next, !wash).map_err(refused)?;
    }
    written(app);
    Ok(state(app, Vec::new()))
}
