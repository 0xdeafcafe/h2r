//! Package cinematics through the agent API (docs/apps/studio/cinematics.md,
//! "Package cinematics"): `cine.new` from a template, camera points,
//! cutscene flags and titles added, set and removed, a camera animation
//! shot from a JMA file, the timeline read and changed (`cine.timeline`,
//! `cine.edit`), and `cine.save` to the edit target. Each edit is one undo
//! step of the cinematic's history (`app::cinematics::authored`), the same
//! call the screen and World make.

use std::path::PathBuf;

use agent_proto::RpcError;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use ::workspace::cinematic::{Change, timeline::Kind, walk::Mouth};
use studio_proto::{code, method as m};

use super::cinematics::refusal;
use super::{MethodDef, P, Reply, def, err};
use crate::App;
use crate::app::cinematics::authored::{self, Edit, Pick, Template};
use crate::app::cinematics::line;
use crate::app::cinematics::told::Ray;
use crate::app::cinematics::troupe::Acted;

const NEW: MethodDef = def(
    m::CINE_NEW,
    "A package cinematic for the open map from a template: empty, establishing (a camera point at the World view, held three seconds), two-shot (the view, then a cut to a second angle on what it looks at) or orbit (a flag where the view looks and four points round it, the camera travelling between). Its script is named after the title (a number added when a script or another cinematic has the name). It is shown on the Cinematics page, is one undo step, and stays unsaved (a row of the unsaved-edits list) until cine.save writes it to the edit target as cinematics/<map>/<script>.cine.yaml",
    r#"{"title":"string","template?":"empty|establishing|two-shot|orbit (default establishing)","map?":"string (the open map)"}"#,
    r#"{"name":"string (the script)","cinematic":"{name,title,map,source,package,saved,ticks,points,flags,titles,shots}"}"#,
    r#"{"title":"The arrival","template":"two-shot"}"#,
);

const SAVE: MethodDef = def(
    m::CINE_SAVE,
    "Write a package cinematic to the edit target (with none, Unsorted (`scratch`)) as package source: cinematics/<map>/<script>.cine.yaml, an item of kind cinematic scoped to its map. Its row leaves the unsaved-edits list",
    r#"{"name?":"string (default the shown one)"}"#,
    r#"{"name":"string","package":"string","source":"string","saved":true,"cinematic":"cine.new's"}"#,
    r#"{"name":"the_arrival"}"#,
);

const SHOT_IMPORT: MethodDef = def(
    m::CINE_SHOT_IMPORT,
    "A camera animation shot from a JMA file, read with the camera track import's reader (jma::camera_track::camera_frames): the camera node (node, else the one named for the camera, else the only node), in marker's frame when one is named, one key a tick at 30 a second, put after shot after (else at the end). With anchor (a cutscene flag of the cinematic) the keys are in that flag's frame. One undo step",
    r#"{"name?":"string (default the shown one)","file":"path to a .jma","node?":"string","marker?":"string","anchor?":"string (a flag)","after?":"integer (a shot)"}"#,
    r#"{"shot":"integer","ticks":"integer","source":"string","anchor":"string|null","frames":"integer","frame_rate":"integer","node":"string","marker":"string|null","conjugated":"boolean","cinematic":"cine.new's"}"#,
    r#"{"name":"the_arrival","file":"$OUT/dolly.jma"}"#,
);

const POINT_ADD: MethodDef = def(
    m::CINEMATIC_POINT_ADD,
    "Add a camera point to a package cinematic, at position and orientation, or at the World view (the default). One undo step; it is picked on the page and takes the World gizmo",
    r#"{"cinematic?":"string (default the shown one)","name?":"string (default cam_<n>)","position?":"[x,y,z]","orientation?":"[yaw,pitch,roll] radians"}"#,
    r#"{"index":"integer","cinematic":"cine.new's"}"#,
    r#"{"cinematic":"the_arrival","name":"close","position":[1,2,3],"orientation":[0,0,0]}"#,
);

const POINT_REMOVE: MethodDef = def(
    m::CINEMATIC_POINT_REMOVE,
    "Remove a camera point from a package cinematic. REFUSED while a cut shot names it. One undo step",
    r#"{"cinematic?":"string","index?":"integer","name?":"string (one of index or name)"}"#,
    r#"{"index":"integer","cinematic":"cine.new's"}"#,
    r#"{"cinematic":"the_arrival","name":"close"}"#,
);

const FLAG_ADD: MethodDef = def(
    m::CINEMATIC_FLAG_ADD,
    "Add a cutscene flag to a package cinematic, at position and facing, or where the World view stands and faces (the default). One undo step",
    r#"{"cinematic?":"string","name?":"string (default flag_<n>)","position?":"[x,y,z]","facing?":"[yaw,pitch] radians"}"#,
    r#"{"index":"integer","cinematic":"cine.new's"}"#,
    r#"{"cinematic":"the_arrival","name":"mark","position":[4,0,0],"facing":[0,0]}"#,
);

const FLAG_SET: MethodDef = def(
    m::CINEMATIC_FLAG_SET,
    "Move or turn a package cinematic's cutscene flag. One undo step",
    r#"{"cinematic?":"string","index?":"integer","name?":"string (one of index or name)","position?":"[x,y,z]","facing?":"[yaw,pitch] radians"}"#,
    r#"{"index":"integer","cinematic":"cine.new's"}"#,
    r#"{"cinematic":"the_arrival","name":"mark","position":[5,0,0]}"#,
);

const FLAG_REMOVE: MethodDef = def(
    m::CINEMATIC_FLAG_REMOVE,
    "Remove a cutscene flag from a package cinematic. REFUSED while an animation shot is anchored at it. One undo step",
    r#"{"cinematic?":"string","index?":"integer","name?":"string (one of index or name)"}"#,
    r#"{"index":"integer","cinematic":"cine.new's"}"#,
    r#"{"cinematic":"the_arrival","name":"mark"}"#,
);

const TITLE_SET: MethodDef = def(
    m::CINEMATIC_TITLE_SET,
    "Add a cutscene title to a package cinematic (no index), or edit one: its name, text, the tick it goes up at (inside the cinematic) and its fade in, up and fade out seconds (default 0.5, 2, 0.5). The compiled script calls cinematic_set_title at its tick. One undo step",
    r#"{"cinematic?":"string","index?":"integer (none adds)","name?":"string","text?":"string","tick?":"integer","seconds?":"[in,up,out]"}"#,
    r#"{"index":"integer","cinematic":"cine.new's"}"#,
    r#"{"cinematic":"the_arrival","text":"Chapter one","tick":0}"#,
);

const TITLE_REMOVE: MethodDef = def(
    m::CINEMATIC_TITLE_REMOVE,
    "Remove a cutscene title from a package cinematic. One undo step",
    r#"{"cinematic?":"string","index":"integer"}"#,
    r#"{"index":"integer","cinematic":"cine.new's"}"#,
    r#"{"cinematic":"the_arrival","index":0}"#,
);

const TIMELINE: MethodDef = def(
    m::CINE_TIMELINE,
    "A package cinematic's timeline as cine.edit changes it: the cast, and the main sequence's tracks of clips with their ids. A clip's times are ticks, 30 a second; its keys are in its content's own time (from + (tick - at) * speed). limits is what the game plays another way than the editor shows it, or not at all (lost), and world the calls that change the level, which keep it out of a networked match",
    r#"{"cinematic?":"string (default the shown one)"}"#,
    r#"{"name":"string","ticks":"integer","timeline":"{cast,main:{length,tracks,marks,work},sequences}","limits":"[{clip,kind,lost,why}]","world":"[{tick,call}]"}"#,
    r#"{"cinematic":"the_arrival"}"#,
);

const EDIT: MethodDef = def(
    m::CINE_EDIT,
    "Change a package cinematic's timeline. changes are made in order as one undo step, all or none. Each is {do, ...}: add_track {kind, name?, within?, actor?}, set_track {track, name?, mute?, solo?, lock?}, move_track {track, within?, above?}, remove_track {track}, add_actor {actor}, set_actor {actor, to}, remove_actor {actor}, add_clip {track?, actor?, name?, at, len, fade_in?, fade_out?, ripple?, what} (without a track, the first of its kind, or a new one), set_clip {clip, name?, mute?, fade_in?, fade_out?, what?}, remove_clips {clips, ripple?}, move_clips {clips, by, to?, ripple?}, trim {clip, edge: start|end, to, ripple?}, roll {left, right, to} (the line between two clips that meet), split {clip, at}, duplicate {clips}, speed {clip, speed, ripple?}, set_prop {clip, prop, at, value: [number], key?, ease?}, move_key {clip, prop, from, to, value?}, remove_key {clip, prop, at}, length {ticks?}, add_mark {from, to?, text}, set_mark {mark, from?, to?, text?}, remove_mark {mark}, work {range?}. Times are ticks of the cinematic, ripple off|tracks|all. what is a clip's content as cine.timeline shows it. made is the ids of what was made, in order",
    r#"{"cinematic?":"string (default the shown one)","changes":"[{do,...}]"}"#,
    r#"{"made":"[integer]","cinematic":"cine.new's"}"#,
    r#"{"cinematic":"the_arrival","changes":[{"do":"add_clip","at":0,"len":45,"what":{"kind":"title","title":"lake","text":"The lake"}}]}"#,
);

const ABOUT: MethodDef = def(
    m::CINE_ABOUT,
    "A package cinematic's title, what starts it in a built map (event: an event of the match, or a script that calls it by name; level: the level as it starts; script: the end of one of the level's own scripts), what becomes of the player meanwhile (free, still: seen and can't move, hidden: neither) and the black bars. The player and the bars are put back at the end. still and hidden change the level, so a networked match refuses the cinematic. One undo step",
    r#"{"cinematic?":"string (default the shown one)","title?":"string","start?":"{on: event|level} | {on: script, script}","player?":"free|still|hidden","bars?":"boolean"}"#,
    r#"{"cinematic":"cine.new's"}"#,
    r#"{"cinematic":"the_arrival","player":"hidden","bars":true}"#,
);

const FILL: MethodDef = def(
    m::CINE_FILL,
    "Start a package cinematic nothing happens in as cine.new's templates do, from the World view. REFUSED once it has a shot, somebody in it or a title. One undo step",
    r#"{"cinematic?":"string (default the shown one)","template":"establishing|two-shot|orbit"}"#,
    r#"{"cinematic":"cine.new's"}"#,
    r#"{"cinematic":"the_arrival","template":"two-shot"}"#,
);

const PICK: MethodDef = def(
    m::CINE_PICK,
    "Pick a clip, a track, a camera point or a flag of the shown package cinematic, as a click does: the properties pane and the stage's gizmo take it. Nothing given picks nothing",
    r#"{"clip?":"integer (an id)","track?":"integer (an id)","point?":"integer (an index)","flag?":"integer (an index)"}"#,
    r#"{"picked":"{clip|track|point|flag} | null"}"#,
    r#"{"point":0}"#,
);

const MINE: MethodDef = def(
    m::CINE_MINE,
    "Make it mine: copy one of the level's own cutscenes into the package as a cinematic whose every part can change, and show it. A shot that stands on one of the level's camera points stands on a copy of it; a call the timeline has no clip for stays a script call at its tick. The level's own stays as it is. One undo step, unsaved until cine.save",
    r#"{"name?":"string (default the shown cutscene)"}"#,
    r#"{"name":"string (the script)","cinematic":"cine.new's"}"#,
    r#"{"name":"intro"}"#,
);

const SHOT_HERE: MethodDef = def(
    m::CINE_SHOT_HERE,
    "A shot from the World view at a tick, picked (C on the Cinematic screen): it takes over from there to the end of the shot it lands in, goes in before a shot that starts there, or fills up to the next. One undo step",
    r#"{"cinematic?":"string (default the shown one)","tick?":"integer (default the playhead)"}"#,
    r#"{"clip":"integer (its id)","cinematic":"cine.new's"}"#,
    r#"{"cinematic":"the_arrival","tick":30}"#,
);

const MOUTH: MethodDef = def(
    m::CINE_MOUTH,
    "Shape a mouth by what is said (Shift L on the Cinematic screen). clip is a line (dialogue), whose speaker gets a face clip as long as it, or a face clip, which takes every line of its actor's under it. The shapes are the words' where they are said: the subtitle, or what the level's strings say for the sound. by_sound names the lines nothing has the words of, whose shapes follow the sound. The build lays them over the animation the Body track plays. REFUSED when nobody says the line, nothing is said under the face, or a sound can't be decoded. One undo step, and the face clip is picked",
    r#"{"cinematic?":"string (default the shown one)","clip":"integer (an id)"}"#,
    r#"{"clip":"integer (the face clip)","actor":"string","by_sound":"[string]","cinematic":"cine.new's"}"#,
    r#"{"cinematic":"the_arrival","clip":4}"#,
);

const PEOPLE: MethodDef = def(
    m::CINE_PEOPLE,
    "The cast of the shown cinematic at a tick, as Studio's picture draws them (in one of the level's own, those who are there then, with the light its script has on): where each is, whether it has a pose to draw, and what moves its mouth. by is face (a Face clip), sound (the mouth the sound of a line has, which opens the jaw alone) or shut; clip is that line. notes is what the picture has not got of somebody, and why. Models are read in the background: reading is true until they are in",
    r#"{"tick?":"integer (default the one shown)"}"#,
    r#"{"tick":"integer","reading":"boolean","people":"[{actor,object,position,drawn,mouth:{by,clip?,sound?,shapes:{name: 0 to 1}},notes}]","light":"{primary,secondary: {towards,colour}, ambient}, or null","notes":"[string]"}"#,
    r#"{"tick":30}"#,
);

pub(super) const METHODS: [MethodDef; 19] = [
    NEW, SAVE, SHOT_IMPORT, POINT_ADD, POINT_REMOVE, FLAG_ADD, FLAG_SET, FLAG_REMOVE, TITLE_SET, TITLE_REMOVE, TIMELINE, EDIT, ABOUT,
    FILL, PICK, MINE, SHOT_HERE, MOUTH, PEOPLE,
];

pub(super) fn call(app: &mut App, method: &str, params: &Value) -> Option<Reply> {
    let p = &P(params);
    Some(match method {
        m::CINE_NEW => new(app, p),
        m::CINE_SAVE => save(app, p),
        m::CINE_SHOT_IMPORT => shot_import(app, p),
        m::CINEMATIC_POINT_ADD => point_add(app, p),
        m::CINEMATIC_POINT_REMOVE => remove(app, p, Block::Point),
        m::CINEMATIC_FLAG_ADD => flag_add(app, p),
        m::CINEMATIC_FLAG_SET => flag_set(app, p),
        m::CINEMATIC_FLAG_REMOVE => remove(app, p, Block::Flag),
        m::CINEMATIC_TITLE_SET => title_set(app, p),
        m::CINEMATIC_TITLE_REMOVE => remove(app, p, Block::Title),
        m::CINE_TIMELINE => timeline(app, p),
        m::CINE_EDIT => change(app, p),
        m::CINE_ABOUT => about(app, p),
        m::CINE_FILL => fill(app, p),
        m::CINE_PICK => pick(app, p),
        m::CINE_MINE => mine(app, p),
        m::CINE_SHOT_HERE => shot_here(app, p),
        m::CINE_MOUTH => mouth(app, p),
        m::CINE_PEOPLE => people(app, p),
        _ => return None,
    })
}

fn open(app: &mut App) -> Result<(), RpcError> {
    app.sync_cinematics();
    if app.session.is_open() { Ok(()) } else { Err(err(code::NO_DOCUMENT, "open a map to author its cinematics")) }
}

/// The package cinematic `key` names, else the shown one: its script name.
fn named(app: &mut App, p: &P, key: &str) -> Result<String, RpcError> {
    open(app)?;
    let a = &app.cinematics.authored;
    match p.opt_str(key)? {
        Some(n) => a.doc(n).map(|d| d.script.clone()).ok_or_else(|| {
            err(code::INVALID_PARAMS, format!("{key}: no package cinematic {n:?} (cinematic.list names them under authored)"))
        }),
        None => app
            .cinematics
            .shown_authored()
            .map(|i| app.cinematics.authored.docs[i].script.clone())
            .ok_or_else(|| err(code::REFUSED, "the shown cutscene is not a package cinematic: name one, or cine.new makes one")),
    }
}

/// `extra` with the cinematic `name` as it is now.
fn answer(app: &App, name: &str, mut extra: Value) -> Reply {
    let a = &app.cinematics.authored;
    let doc = a.doc(name).ok_or_else(|| err(code::FAILED, format!("{name} is gone")))?;
    extra["cinematic"] = authored::doc_json(a, doc);
    Ok(extra)
}

fn edit(app: &mut App, name: &str, e: Edit) -> Reply {
    let index = app.cinematic_author(Some(name), e).map_err(refusal)?;
    answer(app, name, json!({"index": index}))
}

fn pair(p: &P, k: &str) -> Result<Option<[f32; 2]>, RpcError> {
    let Some(v) = p.get(k) else {
        return Ok(None);
    };
    let bad = || err(code::INVALID_PARAMS, format!("{k}: expected [yaw, pitch], not {v}"));
    let a = v.as_array().filter(|a| a.len() == 2).ok_or_else(bad)?;
    let f = |x: &Value| x.as_f64().filter(|f| f.is_finite()).map(|f| f as f32).ok_or_else(bad);
    Ok(Some([f(&a[0])?, f(&a[1])?]))
}

fn tick(p: &P, k: &str) -> Result<Option<u32>, RpcError> {
    p.opt_u64(k)?
        .map(|v| u32::try_from(v).ok().filter(|&t| t <= 1_000_000).ok_or_else(|| err(code::INVALID_PARAMS, format!("{k}: {v} ticks is past any cutscene"))))
        .transpose()
}

/// The World view: where it stands and its yaw, pitch and roll.
fn view(app: &App) -> ([f32; 3], [f32; 3]) {
    let c = *app.session.camera();
    (c.eye(), authored::look_at([0.0; 3], c.forward()))
}

fn new(app: &mut App, p: &P) -> Reply {
    let title = p.str("title")?.to_owned();
    let template = match p.opt_str("template")? {
        None => Template::default(),
        Some(t) => Template::parse(t)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("template: {t:?} is not empty, establishing, two-shot or orbit")))?,
    };
    let map = p.opt_str("map")?.map(str::to_owned);
    open(app)?;
    let name = app.cinematic_new(&title, template, map.as_deref()).map_err(refusal)?;
    answer(app, &name, json!({"name": name}))
}

fn save(app: &mut App, p: &P) -> Reply {
    let name = named(app, p, "name")?;
    let v = app.cinematic_save(Some(&name)).map_err(refusal)?;
    answer(app, &name, v)
}

fn shot_import(app: &mut App, p: &P) -> Reply {
    let file = PathBuf::from(p.str("file")?);
    let (node, marker, anchor) = (
        p.opt_str("node")?.map(str::to_owned),
        p.opt_str("marker")?.map(str::to_owned),
        p.opt_str("anchor")?.map(str::to_owned),
    );
    let after = p.opt_usize("after")?;
    let name = named(app, p, "name")?;
    let v = app.cinematic_shot_import(Some(&name), &file, node, marker, anchor, after).map_err(refusal)?;
    answer(app, &name, v)
}

fn point_add(app: &mut App, p: &P) -> Reply {
    let point = p.opt_str("name")?.map(str::to_owned);
    let (position, orientation) = (p.opt_vec3("position")?, p.opt_vec3("orientation")?);
    let name = named(app, p, "cinematic")?;
    let (eye, look) = view(app);
    let e = Edit::PointAdd { name: point, position: position.unwrap_or(eye), orientation: orientation.unwrap_or(look) };
    edit(app, &name, e)
}

fn flag_add(app: &mut App, p: &P) -> Reply {
    let flag = p.opt_str("name")?.map(str::to_owned);
    let (position, facing) = (p.opt_vec3("position")?, pair(p, "facing")?);
    let name = named(app, p, "cinematic")?;
    let (eye, look) = view(app);
    let e = Edit::FlagAdd { name: flag, position: position.unwrap_or(eye), facing: facing.unwrap_or([look[0], look[1]]) };
    edit(app, &name, e)
}

#[derive(Clone, Copy)]
enum Block {
    Point,
    Flag,
    Title,
}

/// The index of the point, flag or title `index` or `name` names.
fn index_of(app: &App, name: &str, p: &P, block: Block) -> Result<usize, RpcError> {
    let doc = app.cinematics.authored.doc(name).ok_or_else(|| err(code::FAILED, format!("{name} is gone")))?;
    let names: Vec<&str> = match block {
        Block::Point => doc.points.iter().map(|x| x.name.as_str()).collect(),
        Block::Flag => doc.flags.iter().map(|x| x.name.as_str()).collect(),
        Block::Title => match &doc.timeline {
            Some(l) => line::clips(l, Kind::Title).iter().map(|c| c.name.as_str()).collect(),
            None => doc.titles.iter().map(|x| x.name.as_str()).collect(),
        },
    };
    match (p.opt_usize("index")?, p.opt_str("name")?) {
        (Some(i), None) => Ok(i),
        (None, Some(n)) => names
            .iter()
            .position(|x| x.eq_ignore_ascii_case(n))
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("no {n:?} in {name}"))),
        _ => Err(err(code::INVALID_PARAMS, "one of index or name")),
    }
}

fn remove(app: &mut App, p: &P, block: Block) -> Reply {
    let name = named(app, p, "cinematic")?;
    let i = index_of(app, &name, p, block)?;
    let e = match block {
        Block::Point => Edit::PointRemove(i),
        Block::Flag => Edit::FlagRemove(i),
        Block::Title => Edit::TitleRemove(i),
    };
    edit(app, &name, e)
}

fn flag_set(app: &mut App, p: &P) -> Reply {
    let (position, facing) = (p.opt_vec3("position")?, pair(p, "facing")?);
    if position.is_none() && facing.is_none() {
        return Err(err(code::INVALID_PARAMS, "position or facing: nothing to set"));
    }
    let name = named(app, p, "cinematic")?;
    let index = index_of(app, &name, p, Block::Flag)?;
    edit(app, &name, Edit::FlagSet { index, position, facing })
}

fn title_set(app: &mut App, p: &P) -> Reply {
    let index = p.opt_usize("index")?;
    let title = p.opt_str("name")?.map(str::to_owned);
    let text = p.opt_str("text")?.map(str::to_owned);
    let (at, seconds) = (tick(p, "tick")?, p.opt_vec3("seconds")?);
    let name = named(app, p, "cinematic")?;
    edit(app, &name, Edit::TitleSet { index, name: title, text, tick: at, seconds })
}

/// `key` read as a `T`, with what is wrong with it.
fn read<T: DeserializeOwned>(p: &P, key: &str) -> Result<Option<T>, RpcError> {
    p.get(key)
        .filter(|v| !v.is_null())
        .map(|v| serde_json::from_value(v.clone()).map_err(|e| err(code::INVALID_PARAMS, format!("{key}: {e}"))))
        .transpose()
}

fn timeline(app: &mut App, p: &P) -> Reply {
    let name = named(app, p, "cinematic")?;
    let doc = app.cinematics.authored.doc(&name).ok_or_else(|| err(code::FAILED, format!("{name} is gone")))?;
    let compiled = doc.compiled();
    let limits: Vec<Value> = compiled
        .limits
        .iter()
        .map(|l| json!({"clip": l.clip, "kind": l.kind, "lost": l.lost, "why": l.why}))
        .collect();
    let world: Vec<Value> = compiled.world.iter().map(|(tick, call)| json!({"tick": tick, "call": call})).collect();
    Ok(json!({"name": doc.script, "ticks": doc.ticks(), "timeline": doc.to_timeline(), "limits": limits, "world": world}))
}

fn change(app: &mut App, p: &P) -> Reply {
    let changes: Vec<Change> = read(p, "changes")?
        .filter(|c: &Vec<Change>| !c.is_empty())
        .ok_or_else(|| err(code::INVALID_PARAMS, "changes: nothing to change"))?;
    let name = named(app, p, "cinematic")?;
    let made = app.cinematic_line(Some(&name), &changes).map_err(refusal)?;
    answer(app, &name, json!({"made": made}))
}

fn about(app: &mut App, p: &P) -> Reply {
    let title = p.opt_str("title")?.map(str::to_owned);
    let (start, player, bars) = (read(p, "start")?, read(p, "player")?, read(p, "bars")?);
    let name = named(app, p, "cinematic")?;
    let doc = app.cinematics.authored.doc(&name).ok_or_else(|| err(code::FAILED, format!("{name} is gone")))?;
    let mut watching = doc.watching;
    watching.player = player.unwrap_or(watching.player);
    watching.bars = bars.unwrap_or(watching.bars);
    let e = Edit::About { title, start, watching: Some(watching) };
    app.cinematic_author(Some(&name), e).map_err(refusal)?;
    answer(app, &name, json!({}))
}

fn fill(app: &mut App, p: &P) -> Reply {
    let t = p.str("template")?;
    let template = Template::parse(t)
        .filter(|t| *t != Template::Empty)
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("template: {t:?} is not establishing, two-shot or orbit")))?;
    let name = named(app, p, "cinematic")?;
    let camera = *app.session.camera();
    let e = Edit::Fill { template, eye: camera.eye(), forward: camera.forward() };
    app.cinematic_author(Some(&name), e).map_err(refusal)?;
    answer(app, &name, json!({}))
}

fn pick(app: &mut App, p: &P) -> Reply {
    let asked = [
        p.opt_u64("clip")?.map(Pick::Clip),
        p.opt_u64("track")?.map(Pick::Track),
        p.opt_usize("point")?.map(Pick::Point),
        p.opt_usize("flag")?.map(Pick::Flag),
    ];
    let mut asked = asked.into_iter().flatten();
    let pick = asked.next();
    if asked.next().is_some() {
        return Err(err(code::INVALID_PARAMS, "one of clip, track, point or flag"));
    }
    let name = named(app, p, "cinematic")?;
    let doc = app.cinematics.authored.doc(&name).ok_or_else(|| err(code::FAILED, format!("{name} is gone")))?;
    if let Some(pick) = pick
        && !authored::holds(doc, pick)
    {
        return Err(err(code::INVALID_PARAMS, format!("{name} has nothing by that number (cine.timeline has the clips and tracks)")));
    }
    app.cinematics.authored.picked = pick;
    Ok(json!({"picked": pick.map(|p| match p {
        Pick::Clip(id) => json!({"clip": id}),
        Pick::Track(id) => json!({"track": id}),
        Pick::Point(i) => json!({"point": i}),
        Pick::Flag(i) => json!({"flag": i}),
        Pick::Title(i) => json!({"title": i}),
        Pick::Shot(i) => json!({"shot": i}),
    })}))
}

fn mine(app: &mut App, p: &P) -> Reply {
    let from = p.opt_str("name")?.map(str::to_owned);
    open(app)?;
    let name = app.cinematic_mine(from.as_deref()).map_err(refusal)?;
    answer(app, &name, json!({"name": name}))
}

fn shot_here(app: &mut App, p: &P) -> Reply {
    let at = tick(p, "tick")?;
    let name = named(app, p, "cinematic")?;
    let at = at.unwrap_or(app.cinematics.playhead);
    let clip = app.cinematic_shot_here(Some(&name), at).map_err(refusal)?;
    answer(app, &name, json!({"clip": clip}))
}

fn mouth(app: &mut App, p: &P) -> Reply {
    let clip = p.opt_u64("clip")?.ok_or_else(|| err(code::INVALID_PARAMS, "clip: the id of a line or a face (cine.timeline has them)"))?;
    let name = named(app, p, "cinematic")?;
    let made = app.cinematic_mouth(Some(&name), clip).map_err(refusal)?;
    answer(app, &name, json!({"clip": made.clip, "actor": made.actor, "by_sound": made.by_sound}))
}

fn people(app: &mut App, p: &P) -> Reply {
    let tick = tick(p, "tick")?;
    open(app)?;
    if app.cinematics.row().is_none() {
        return Err(err(code::REFUSED, "no cutscene is shown: cinematic.scrub or cine.read with a name shows one"));
    }
    let tick = tick.unwrap_or_else(|| app.cinematics.shown_tick());
    let people = app.cinematic_people(tick);
    let mouth = |him: &Acted| {
        let shapes: Value = him.amounts.iter().map(|(shape, by)| (shape.name().to_owned(), json!(by))).collect::<serde_json::Map<_, _>>().into();
        match &him.mouth {
            Mouth::Shut => json!({"by": "shut", "shapes": shapes}),
            Mouth::Shapes(_) => json!({"by": "face", "shapes": shapes}),
            Mouth::Sound { line, sound, .. } => json!({"by": "sound", "clip": line, "sound": sound, "shapes": shapes}),
        }
    };
    let cast: Vec<Value> = people
        .cast
        .iter()
        .map(|him| {
            json!({
                "actor": him.actor,
                "object": him.object,
                "position": him.position,
                "drawn": him.piece.is_some(),
                "mouth": mouth(him),
                "notes": him.notes,
            })
        })
        .collect();
    let ray = |r: Ray| json!({"towards": r.towards, "colour": r.colour});
    let light = people.light.map(|l| json!({"primary": l.primary.map(ray), "secondary": l.secondary.map(ray), "ambient": l.ambient}));
    Ok(json!({"tick": tick, "reading": people.reading, "people": cast, "light": light, "notes": people.notes}))
}

/// `cinematic.point.set` on the shown package cinematic's point (`index`
/// or `name`, or any with `cinematic` named): `None` leaves the call to
/// the map's camera points.
pub(super) fn point_set(app: &mut App, p: &P) -> Option<Reply> {
    if !p.has("cinematic") && app.cinematics.shown_authored().is_none() {
        return None;
    }
    Some(point_set_on(app, p))
}

fn point_set_on(app: &mut App, p: &P) -> Reply {
    let (position, orientation) = (p.opt_vec3("position")?, p.opt_vec3("orientation")?);
    if position.is_none() && orientation.is_none() {
        return Err(err(code::INVALID_PARAMS, "position or orientation: nothing to set"));
    }
    let name = named(app, p, "cinematic")?;
    let index = index_of(app, &name, p, Block::Point)?;
    edit(app, &name, Edit::PointSet { index, position, orientation })
}

/// `cinematic.undo` while a package cinematic is shown: its document's
/// last edit. `None` leaves the call to the map's camera points.
pub(super) fn undo(app: &mut App, redo: bool) -> Option<Reply> {
    app.cinematics.shown_authored()?;
    Some(app.cinematic_authored_step(redo).map(|changed| json!({"changed": changed})).map_err(refusal))
}
