//! A line and the mouth that says it, as the Lips screen has them:
//! `lips.view`, `lips.do` and `lips.lines` go through the same state as a
//! press does (`app::lips`, docs/apps/studio/lips.md). `lipsync.*` works on
//! a curve alone.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use sound_edit::{lipsync, words};
use studio_proto::{code, method as m};
use tags::localization::Language;

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::lips::{Act, FaceTrack, Front, HZ, Showing, language};

const VIEW: MethodDef = def(
    m::LIPS_VIEW,
    "What the Lips screen shows of a line, and what it is told to show: the sound, which take of it, the playhead, the part that repeats, what is picked and where the face is seen from. The answer has the words where they are said, the mouth shape of each part of them, and the keys of the curve the game plays. A take that came without a mouth has a shut one until something draws it; a sound the game would move no mouth to is refused, with why. Nothing in the line changes. Words, shapes and keys are in ticks, 30 a second; at, length and repeat are seconds",
    r#"{"tag?":"string (a snd!; default the one shown last)","range?":"integer","permutation?":"integer (default the first take with a mouth, else the first that can be given one)","at?":"number (seconds)","play?":"boolean","speed?":"0.25|0.5|1|2|4","curves?":"boolean","loop?":"boolean","repeat?":"[from,to]|null (seconds)","word?":"integer|null","piece?":"integer|null (of the word)","keys?":"[integer] (ticks that have a key)","face_keys?":"[[brows|blinks,tick]] (keys to pick)","seen?":"{yaw?:number,pitch?:number,zoom?:number} (degrees; yaw 0 is the front)","show?":"{words?:boolean,open?:boolean} (over the face)"}"#,
    r#"{"tag":"string","range":"integer","permutation":"integer","takes":"[[range,permutation]]","ticks":"integer","hz":30,"length":"number","why":"string|null (it cannot be changed)","unheard":"string|null (it cannot be played)","text":"string","words":"[{text,from,to,heard,pieces:[{letters,shape:closed|open|round|teeth|wide,much,from,to}]}]","by":"sound|missing|loudness|words|hand|face (missing: no mouth yet)","gain":"number","softer":"number","between":"linear|smooth","keys":"[{tick,value}]","edited":"boolean","face":"{brows:{keys,value},blinks:{keys,value},picked}","given":"boolean (it came without a mouth: Save puts what is drawn in the package)","copied":"boolean (its mouth is in a shared cache: Save puts what is drawn in the package, in a copy of the sound's mouths)","shown":"{<language>:string} (what the level writes on the screen)","speaker":"{tag,source}|null","at":"number","open":"number (0 to 1, at the playhead)","playing":"boolean","speed":"number","curves":"boolean","loop":"boolean","repeat":"[from,to]|null","here":"integer|null (the word at the playhead)","word":"integer|null (picked)","piece":"integer|null (picked)","picked":"[integer] (keys, by tick)","seen":"{yaw,pitch,zoom}","show":"{words,open}","said":"string|null"}"#,
    r#"{"tag":"snd!:objects\\test\\blaster","at":0.5}"#,
);

const DO: MethodDef = def(
    m::LIPS_DO,
    "Do what a press on the Lips screen does, to the line lips.view shows, or to the tag, range and permutation given. One step of Undo. `do` is from_words (the shapes the words need); from_sound {file? (WAV or FLAC)|line? (a row of the Voices batch that was said)} (as far open as it is loud); fit (put the words where they are said again); revert (the curve the sound came with, or the one saved for it; the words stay); match_sound {lines?} (move the mouth to its sound by as far as it runs behind it or ahead of it, worked out from the two; refused when they already match. With lines, every mouth of each of them, each by its own distance, as one step of Undo); words {text}; word {word,from?,to?}; shape {word,piece,shape?,much?,from?,to?}; open {open,at?} (a key; default at the playhead); keys {keys} (all of them); between {shape:linear|smooth} (how the mouth keys join); face_key {track:brows|blinks,at?,value}; face_keys {track:brows|blinks,keys} (all keys on one portrait track); paste_keys {mouth?,brows?,blinks?} (merge keys at their absolute ticks); unkey (the keys lips.view picked); finish {gain? (0 to 4),softer? (0 to 0.95)}; speaker {who?} (a biped, or none for the one the sound names). From and to are ticks, 30 a second",
    r#"{"do":"string","tag?":"string","range?":"integer","permutation?":"integer","text?":"string","word?":"integer","piece?":"integer","shape?":"closed|open|round|teeth|wide or linear|smooth for between","much?":"number (0 to 1)","from?":"number","to?":"number","track?":"brows|blinks","value?":"number (0 to 1)","at?":"integer (a tick)","open?":"number (0 to 1)","keys?":"[{tick,value}]","mouth?":"[{tick,value}]","brows?":"[{tick,value}]","blinks?":"[{tick,value}]","gain?":"number","softer?":"number","file?":"string","line?":"integer","lines?":"[string] (snd! tags, for match_sound)","who?":"string"}"#,
    r#"{"did":"string","by":"sound|missing|loudness|words|hand|face","gain":"number","softer":"number","words":"integer","unheard":"integer (words nothing was found for)","keys":"integer","edited":"boolean"}"#,
    r#"{"tag":"snd!:objects\\test\\blaster","do":"from_sound"}"#,
);

const LINES: MethodDef = def(
    m::LIPS_LINES,
    "The lines somebody says in the level, as the Lines pane lists them: the scene and who says each, by their names, how long it is and what the level writes for it. `find` keeps those with it in their name, in who says them or in what is said in any language",
    r#"{"find?":"string","limit?":"integer (default 200)"}"#,
    r#"{"lines":"[{tag,name,scene,who,seconds,text:string|null}]","found":"integer (of them all)"}"#,
    "{}",
);

/// How many lines are answered unless more are asked for.
const LIMIT: usize = 200;

fn invalid(message: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, message)
}

/// `value` read as a `T`, or what is wrong with it.
fn read<T: DeserializeOwned>(name: &str, value: &Value) -> Result<T, agent_proto::RpcError> {
    serde_json::from_value(value.clone()).map_err(|e| invalid(if name.is_empty() { e.to_string() } else { format!("{name}: {e}") }))
}

fn flag(p: &P, name: &str) -> Result<Option<bool>, agent_proto::RpcError> {
    p.get(name).map(|v| read(name, v)).transpose()
}

/// Put the line the call is about on the bench.
fn follow(app: &mut App, p: &P) -> Result<Arc<Showing>, agent_proto::RpcError> {
    let id = match p.has("tag") {
        true => super::tag_fields::resolve(app, p)?,
        false => app.lips_sound().ok_or_else(|| invalid("tag: no line is shown yet"))?,
    };
    if !app.shown_tags().tag(id).is_some_and(|t| t.group.0 == *b"snd!") {
        return Err(invalid("tag: a snd! of the level"));
    }
    app.lips_follow(id);
    let (range, permutation) = (p.opt_usize("range")?, p.opt_usize("permutation")?);
    if range.is_some() || permutation.is_some() {
        app.lips.show((range.unwrap_or(0), permutation.unwrap_or(0)));
    }
    match app.lips_front() {
        Front::Here(s) => Ok(s),
        Front::Silent(why) => Err(err(code::REFUSED, why)),
        Front::Unread(why) => Err(err(code::FAILED, why)),
    }
}

fn view(app: &mut App, p: &P) -> Reply {
    let s = follow(app, p)?;
    pick(app, p, &s)?;
    let bench = &mut app.lips;
    if let Some(repeat) = p.0.get("repeat") {
        bench.range = match read::<Option<[f32; 2]>>("repeat", repeat)? {
            Some([from, to]) if from >= 0.0 && to <= s.length && to - from >= 1.0 / HZ => Some([from, to]),
            Some(_) => return Err(invalid(format!("repeat: from and to, a tick apart or more, in 0 to {:.2}", s.length))),
            None => None,
        };
    }
    if let Some(looping) = flag(p, "loop")? {
        bench.looping = looping;
    }
    if let Some(curves) = flag(p, "curves")? {
        bench.curves = curves;
    }
    if let Some(seen) = p.get("seen") {
        let seen = seen.as_object().ok_or_else(|| invalid("seen: an object"))?;
        for (name, value) in seen {
            let value: f32 = read(name, value)?;
            match name.as_str() {
                "yaw" => bench.view.yaw = value.to_radians(),
                "pitch" => bench.view.pitch = value.to_radians().clamp(-1.4, 1.4),
                "zoom" if value > 0.0 => bench.view.zoom = value.clamp(0.2, 8.0),
                "zoom" => return Err(invalid("zoom: a number over 0")),
                _ => return Err(invalid(format!("seen: {name:?} (yaw, pitch or zoom)"))),
            }
        }
    }
    if let Some(show) = p.get("show") {
        let show = show.as_object().ok_or_else(|| invalid("show: an object"))?;
        for (name, value) in show {
            let on: bool = read(name, value)?;
            match name.as_str() {
                "words" => bench.words_shown = on,
                "open" => bench.said_shown = on,
                _ => return Err(invalid(format!("show: {name:?} (words or open)"))),
            }
        }
    }
    if let Some(at) = p.opt_f32("at")? {
        app.lips_head(at, s.length);
    }
    if let Some(speed) = p.opt_f32("speed")? {
        app.lips_speed(speed).map_err(invalid)?;
    }
    match flag(p, "play")? {
        Some(true) => app.lips_play().map_err(|e| err(code::REFUSED, e))?,
        Some(false) => app.lips_stop(true),
        None => {}
    }
    app.lips_tick();
    answer(app)
}

fn pick(app: &mut App, p: &P, s: &Showing) -> Result<(), agent_proto::RpcError> {
    if let Some(word) = p.0.get("word") {
        let word: Option<usize> = read("word", word)?;
        if word.is_some_and(|w| w >= s.sheet.words.len()) {
            return Err(invalid(format!("word: the line has {}", s.sheet.words.len())));
        }
        (app.lips.word, app.lips.piece) = (word, None);
    }
    if let Some(piece) = p.0.get("piece") {
        let piece: Option<usize> = read("piece", piece)?;
        let count = app.lips.word.and_then(|w| s.sheet.words.get(w)).map_or(0, |w| w.pieces.len());
        if piece.is_some_and(|n| n >= count) {
            return Err(invalid(format!("piece: the word picked has {count}")));
        }
        app.lips.piece = piece;
    }
    if let Some(keys) = p.get("keys") {
        let keys: BTreeSet<usize> = read("keys", keys)?;
        if let Some(none) = keys.iter().find(|t| !s.keys.iter().any(|k| k.tick == **t)) {
            return Err(invalid(format!("keys: there is none at tick {none}")));
        }
        app.lips.keys = keys;
        app.lips.face_keys.clear();
    }
    if let Some(keys) = p.get("face_keys") {
        let keys: BTreeSet<(FaceTrack, usize)> = read("face_keys", keys)?;
        for &(track, tick) in &keys {
            if !s.sheet.face_keys(track).iter().any(|key| key.tick == tick) {
                return Err(invalid(format!("{} has no key at tick {tick}", track.label())));
            }
        }
        app.lips.face_keys = keys;
    }
    Ok(())
}

fn front(app: &mut App) -> Result<Arc<Showing>, agent_proto::RpcError> {
    match app.lips_front() {
        Front::Here(s) => Ok(s),
        Front::Silent(why) => Err(err(code::REFUSED, why)),
        Front::Unread(why) => Err(err(code::FAILED, why)),
    }
}

fn answer(app: &mut App) -> Reply {
    let s = front(app)?;
    let shown: Map<String, Value> = app.lips_texts(s.name()).into_iter().map(|(l, text)| (language(l).to_owned(), json!(text))).collect();
    let speaker = app.lips_speaker().and_then(|(id, why)| {
        let tag = app.shown_tags().tag(id)?;
        Some(json!({"tag": format!("bipd:{}", tag.name), "source": why.name()}))
    });
    let playing = app.lips_playing();
    let edited = app.sound_mouth_is_edited(s.id, s.take.0, s.take.1);
    let bench = &app.lips;
    Ok(json!({
        "tag": format!("snd!:{}", s.path),
        "range": s.take.0,
        "permutation": s.take.1,
        "takes": s.takes,
        "ticks": s.ticks(),
        "hz": lipsync::HZ,
        "length": s.length,
        "why": s.why,
        "unheard": s.wave.as_ref().err(),
        "text": s.sheet.text,
        "words": s.sheet.words,
        "by": s.sheet.by,
        "gain": s.sheet.gain,
        "softer": s.sheet.softer,
        "between": s.sheet.between,
        "keys": s.keys,
        "face": {
            "brows": { "keys": s.sheet.face_keys(FaceTrack::Brows), "value": s.sheet.face_at(FaceTrack::Brows, bench.head) },
            "blinks": { "keys": s.sheet.face_keys(FaceTrack::Blinks), "value": s.sheet.face_at(FaceTrack::Blinks, bench.head) },
            "picked": bench.face_keys,
        },
        "edited": edited,
        "given": s.given,
        "copied": s.copied,
        "shown": shown,
        "speaker": speaker,
        "at": bench.head,
        "open": s.open(bench.head),
        "playing": playing,
        "speed": bench.speed,
        "curves": bench.curves,
        "loop": bench.looping,
        "repeat": bench.range,
        "here": words::at(&s.sheet.words, f64::from(bench.head * HZ)),
        "word": bench.word,
        "piece": bench.piece,
        "picked": bench.keys,
        "seen": {"yaw": bench.view.yaw.to_degrees(), "pitch": bench.view.pitch.to_degrees(), "zoom": bench.view.zoom},
        "show": {"words": bench.words_shown, "open": bench.said_shown},
        "said": bench.said.as_ref().map(|s| match s { Ok(s) | Err(s) => s }),
    }))
}

/// Move the mouths of `lines` to their sounds, as the button does with many
/// lines picked.
fn matched(app: &mut App, lines: Vec<String>) -> Reply {
    let mut ids = BTreeSet::new();
    for line in &lines {
        let id = super::tag_fields::resolve(app, &P(&json!({"tag": line})))?;
        if !app.shown_tags().tag(id).is_some_and(|t| t.group.0 == *b"snd!") {
            return Err(invalid(format!("lines: {line} is not a snd! of the level")));
        }
        ids.insert(id);
    }
    if ids.is_empty() {
        return Err(invalid("lines: name one or more"));
    }
    app.lips.said = None;
    app.lips_match(&ids);
    // A page reads the disc between two frames: the rest go as it draws.
    for _ in 0..=ids.len() {
        app.lips_match_step();
    }
    match app.lips.said.clone() {
        Some(Ok(did)) => Ok(json!({"did": did, "lines": ids.len()})),
        Some(Err(why)) => Err(err(code::REFUSED, why)),
        None => Ok(json!({"did": "The lines are still being read. lips.view's said has what came of them", "lines": ids.len()})),
    }
}

fn act(app: &mut App, p: &P) -> Reply {
    // Which line it is is not a part of what is done to it.
    let mut own = p.0.as_object().cloned().unwrap_or_default();
    for name in ["tag", "range", "permutation"] {
        own.remove(name);
    }
    let lines = own.remove("lines");
    let act: Act = read("", &Value::Object(own))?;
    if let Some(lines) = lines {
        if act != (Act::MatchSound {}) {
            return Err(invalid("lines: match_sound alone takes many"));
        }
        return matched(app, read("lines", &lines)?);
    }
    follow(app, p)?;
    let did = app.lips_act(&act).map_err(|e| err(code::REFUSED, e))?;
    let s = front(app)?;
    Ok(json!({
        "did": did,
        "by": s.sheet.by,
        "gain": s.sheet.gain,
        "softer": s.sheet.softer,
        "between": s.sheet.between,
        "words": s.sheet.words.len(),
        "unheard": s.sheet.words.iter().filter(|w| !w.heard).count(),
        "keys": s.keys.len(),
        "edited": app.sound_mouth_is_edited(s.id, s.take.0, s.take.1),
    }))
}

fn lines(app: &mut App, p: &P) -> Reply {
    let find = p.opt_str("find")?.unwrap_or_default().trim().to_lowercase();
    let limit = p.opt_usize("limit")?.unwrap_or(LIMIT);
    let all = app.lips_lines().map_err(|e| err(code::FAILED, e))?;
    let (mut found, mut out) = (0, Vec::new());
    for line in all.iter() {
        let texts = app.lips_texts(&line.name);
        let has = |words: &str| words.to_lowercase().contains(&find);
        if !(find.is_empty() || has(&line.name) || has(&line.who) || texts.iter().any(|(_, t)| has(t))) {
            continue;
        }
        found += 1;
        if out.len() < limit {
            let text = texts.iter().find(|(l, _)| *l == Language::English).map(|(_, t)| t);
            out.push(json!({"tag": format!("snd!:{}", line.path), "name": line.name, "scene": line.scene, "who": line.who, "seconds": f64::from(line.ms) / 1000.0, "text": text}));
        }
    }
    Ok(json!({"lines": out, "found": found}))
}

/// The provider: what it works on is the app's.
pub struct Lips;

impl Provider for Lips {
    fn methods(&self) -> Vec<MethodDef> {
        vec![VIEW, DO, LINES]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::LIPS_VIEW => view(app, &p),
            m::LIPS_DO => act(app, &p),
            m::LIPS_LINES => lines(app, &p),
            _ => return None,
        })
    }
}

#[cfg(test)]
#[path = "lips_tests.rs"]
mod tests;
