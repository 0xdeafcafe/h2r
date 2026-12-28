//! `mix.*`: the sounds open on the Sound screen, read and changed through
//! the commands the screen has (`app::mixes`, docs/tools/sound-edit/
//! sound-editor.md, "The agent API"), so a call is the same step of undo and
//! the same sound as a person's.

mod editing;
mod game;
mod recording;
mod rich;

use std::path::Path;

use agent_proto::RpcError;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use sound_edit::{Looping, Target};
use sound_edit::envelope::{Point, Shape};
use sound_edit::fx::Effect;
use sound_edit::fx::presets::{self, Voice};
use sound_edit::project::{Change, Edge, Loop, On, Ripple, Selection};
use sound_edit::spectrogram::Scale;
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::mixes::{Saved, ClipSet, Edit, EffectOp, LineOp, Lines, PlaySpeed, SoundPage, TrackSet, Whose, heard_at};

use recording::{RECORD, record};

/// The most columns `mix.measure` answers.
const MAX_BINS: usize = 4096;

const OPEN: MethodDef = def(
    m::MIX_OPEN,
    "Open a sound on the Sound screen, in front: file (a WAV, a FLAC or a saved .mix.yaml), a sound of a package (package and source), a take of a sound of the open level (tag, range, permutation) or a track of a looping one (an lsnd: tag, track, alternate for what a script turns it to, permutation), its start, its loop and its end one after the other with the loop marked, which opens on the tracks it was last made with when the package has them (an lsnd: path the level does not have is a looping sound of the package Studio saves to, on its tracks), the one sound of its alternate's way_out, or that of its detail, heard now and then, or with none of these a new sound with nothing in it. One that is open comes to the front. Files are read in the background: reading counts them, and wait holds the answer until they are read. The other mix methods are on the sound in front unless mix names one",
    r#"{"file?":"string (a path)","package?":"string","source?":"string (a file of the package)","tag?":"string (a snd! or lsnd: path)","range?":"integer","permutation?":"integer","track?":"integer (of a looping sound)","alternate?":"boolean","way_out?":"boolean","detail?":"integer","wait?":"boolean"}"#,
    r#"{"mix":"integer","revision":"integer","rate":"integer","frames":"integer","reading":"integer"}"#,
    r#"{"file":"$OUT/clip.wav","wait":true}"#,
);

const READ: MethodDef = def(
    m::MIX_READ,
    "A sound as it is: project is its document (sources, tracks of clips by id, effects, loop, target). Every time is a whole frame at rate. A clip plays len frames of source from from, and starts at at on its track. undo names the steps that can be undone, the last one last. reading counts the files still being read and behind the parts that are heard as they were until a change is worked out. stretch, clips and track are what is picked on the screen, head the playhead, away the distance it is heard from. open lists every open sound",
    r#"{"mix?":"integer"}"#,
    r#"{"mix":"integer","title":"string","revision":"integer","rate":"integer","frames":"integer","project":"object","file":"string|null","unsaved":"boolean","undo":"[string]","redo":"boolean","reading":"integer","behind":"integer","playing":"boolean","head":"integer","stretch":"{from,to,tracks}|null","clips":"[integer]","track":"integer|null","repeat":"boolean","away":"number|null","open":"[{mix,title,unsaved}]"}"#,
    "{}",
);

const SAVE: MethodDef = def(
    m::MIX_SAVE,
    "Save a sound into a package (default: the one it came from, else the one Studio saves to): the finished take as a WAV the build reads, the document as <name>-<take>.mix.yaml and the files it plays beside it. A target the open level has is saved over, that take alone. Any other is a new sound of the package. One that goes into a looping sound is cut at its loop, and the start, the loop and the end are each saved over the sound that has it, or as a new sound of the package that the looping sound is then told of (<path>_start, <path>_loop and <path>_end). A looping sound that no level has is made new. Any is given more by a save into what it does not have: the next track up to three, a track's alternate, the way out of that, the next detail, or a take. clipped counts the samples that were too loud for the file. The package is in front from then on: the next game.play or game.start builds it into the open level, so the game has the sound. While the game's tags are still being read, a sound that goes into sound\\ is saved, and the call answered, once they are",
    r#"{"mix?":"integer","package?":"string"}"#,
    r#"{"package":"string","tag":"string","file":"string (the document)","duration_ms":"integer","clipped":"integer"}"#,
    r#"{"package":"mine"}"#,
);

const SOURCE: MethodDef = def(
    m::MIX_SOURCE,
    "Bring a sound in as a new clip: file (a WAV or a FLAC of any rate and width, mixed to one or two channels) or tag (the first take of a sound of the open level). It goes on track, else on a track of its own, at at (default the playhead). The first sound of an empty one gives it its rate. Read in the background: reading counts what is not there yet, and wait holds the answer until it is. One undo step, once it is read",
    r#"{"mix?":"integer","revision?":"integer","file?":"string (a path)","tag?":"string (a snd! path)","track?":"integer (its id)","at?":"integer (a frame)","wait?":"boolean"}"#,
    r#"{"mix":"integer","revision":"integer","changed":"boolean","reading":"integer"}"#,
    r#"{"file":"$OUT/clip.wav","at":640,"wait":true}"#,
);

const UNDO: MethodDef = def(
    m::MIX_UNDO,
    "Undo or redo steps of a sound, a person's among them: undone names them. One that took a take or a part out of a sound puts the package's files back, or takes it out again, and is refused when one of them was written since. stopped is why it went no further, null when it did all of steps or there were no more. REFUSED when it did none",
    r#"{"mix?":"integer","op?":"undo|redo","steps?":"integer (default 1)"}"#,
    r#"{"mix":"integer","revision":"integer","undone":"[string]","stopped":"string|null"}"#,
    r#"{"op":"undo"}"#,
);

const PLAY: MethodDef = def(
    m::MIX_PLAY,
    "Play a sound in Studio, at once: what is behind is heard as it was. from and to are the part, else it is the picked stretch or from the playhead. repeat plays the part of mix.mark over and over, else the stretch, else all of it; with to it plays once. join plays the end of the loop into its start over and over, as it is saved. away turns it down as the game does at that many world units (null is close up); heard_db is by how much, null close up, where it is silent and with no open level to say how far the sound goes. To hear it in the game, save it, start the level with game.play, and game.preview takes doc mix:<id>",
    r#"{"mix?":"integer","from?":"integer","to?":"integer","repeat?":"boolean","join?":"boolean","away?":"number|null","game_variation?":"boolean"}"#,
    r#"{"mix":"integer","playing":"boolean","behind":"integer","heard_db":"number|null","variation":"[pitch_st,gain_db]|null"}"#,
    r#"{"from":0,"to":320}"#,
);

const STOP: MethodDef = def(
    m::MIX_STOP,
    "Stop the sound that plays. The playhead goes back to where it began, or with stay is left where the sound had got to",
    r#"{"stay?":"boolean"}"#,
    r#"{"stopped":"boolean"}"#,
    "{}",
);

const PICK: MethodDef = def(
    m::MIX_PICK,
    "Pick on the screen, as a drag or a press does: a stretch (from and to, on tracks or on all), clips, or neither, the track a paste goes on, and the playhead. A change that names nothing is on what is picked",
    r#"{"mix?":"integer","from?":"integer","to?":"integer","tracks?":"[integer]","clips?":"[integer]","track?":"integer","head?":"integer"}"#,
    r#"{"mix":"integer","stretch":"{from,to,tracks}|null","clips":"[integer]","track":"integer|null","head":"integer"}"#,
    r#"{"from":100,"to":300}"#,
);

const LOOK: MethodDef = def(
    m::MIX_LOOK,
    "Set the sound page, pencil, zoom, snap and audition speed. Visiting Record leaves the microphone off. lines shows volume automation. spectrograms names tracks that show pitches; with_wave shows both. scale sets the frequency axis. Leave everything out to read the settings. No undo step",
    r#"{"mix?":"integer","page?":"edit|record|game","pencil?":"boolean","zoom?":"number (0 to 100)","snap?":"boolean","speed?":"0.5|0.75|1|1.5|2","lines?":"none|clips|tracks","spectrograms?":"[integer] (track ids)","with_wave?":"[integer] (track ids)","scale?":"mel|octaves|even"}"#,
    r#"{"mix":"integer","page":"string","pencil":"boolean","snap":"boolean","speed":"number","lines":"string","spectrograms":"[integer]","with_wave":"[integer]","scale":"string"}"#,
    r#"{"lines":"clips","scale":"octaves"}"#,
);

const CLIP: MethodDef = def(
    m::MIX_CLIP,
    "Change clips by id. set gives clips a name, gain_db, pan (-1 left, 1 right), mute, and fade_in and fade_out as {len, shape}. move takes clips by frames and rows tracks down. trim puts an edge of clip at the frame to, showing more or less of its file. split cuts clips, or every clip there, at at. take turns to clip of several recorded takes, and leaves out the others under it. ripple is what moves along: off, tracks (what is later on those tracks) or all. One undo step",
    r#"{"mix?":"integer","revision?":"integer","op":"set|move|trim|split|take","clips?":"[integer]","clip?":"integer","name?":"string","gain_db?":"number","pan?":"number","mute?":"boolean","fade_in?":"{len,shape}","fade_out?":"{len,shape}","by?":"integer","rows?":"integer","edge?":"start|end","to?":"integer","at?":"integer","ripple?":"off|tracks|all"}"#,
    r#"{"mix":"integer","revision":"integer","changed":"boolean","clips":"[integer]"}"#,
    r#"{"op":"split","at":320}"#,
);

const RANGE: MethodDef = def(
    m::MIX_RANGE,
    "Cut and paste. It is on a stretch (from and to, on tracks or on all), else on clips, else on what is picked. cut takes it out, closes the gap and holds it, copy only holds it, delete takes it out (ripple tracks closes the gap, off leaves it), silence leaves the gap, keep takes everything else off those tracks, and double puts a copy straight after it. paste puts what is held at at (default the playhead, or over the picked stretch) on track: ripple off plays it with what is there, tracks moves what is later along. What is held goes into another open sound too. One undo step",
    r#"{"mix?":"integer","revision?":"integer","op":"cut|copy|delete|silence|keep|double|paste","from?":"integer","to?":"integer","tracks?":"[integer]","clips?":"[integer]","at?":"integer","track?":"integer","ripple?":"off|tracks|all"}"#,
    r#"{"mix":"integer","revision":"integer","changed":"boolean","clips":"[integer]"}"#,
    r#"{"op":"silence","from":100,"to":200}"#,
);

const CHANGE: MethodDef = def(
    m::MIX_CHANGE,
    "Change how a stretch or clips sound (named as mix.range has it, else what is picked, else every clip). volume adds amount dB. fade_in and fade_out go from and to silence across it, by shape. fade_across turns clips that meet or overlap into one another over the stretch, or over frames (default 20 ms). level brings the loudest point of each clip to amount dBFS (default -1). pitch is amount semitones higher at the same length. stretch is amount percent of the length at the same pitch. reverse plays it backwards. A clip partly in the stretch is cut at its edges first. finished_volume sets the volume of the whole finished sound to amount dB. One undo step",
    r#"{"mix?":"integer","revision?":"integer","op":"volume|fade_in|fade_out|fade_across|level|pitch|stretch|reverse|finished_volume","amount?":"number","shape?":"linear|equal_power|smooth|slow|fast","frames?":"integer","from?":"integer","to?":"integer","tracks?":"[integer]","clips?":"[integer]"}"#,
    r#"{"mix":"integer","revision":"integer","changed":"boolean","clips":"[integer]"}"#,
    r#"{"op":"volume","amount":-6,"from":0,"to":320}"#,
);

const TRACK: MethodDef = def(
    m::MIX_TRACK,
    "Add a track, remove one with its clips, move it to the place to (0 is the top), or set its name, gain_db, pan, mute and solo (while one is solo only those that are play). track is its id. One undo step",
    r#"{"mix?":"integer","revision?":"integer","op":"add|remove|move|set","track?":"integer","to?":"integer","name?":"string","gain_db?":"number","pan?":"number","mute?":"boolean","solo?":"boolean"}"#,
    r#"{"mix":"integer","revision":"integer","changed":"boolean","track":"integer|null"}"#,
    r#"{"op":"add","name":"Hum"}"#,
);

const EFFECT: MethodDef = def(
    m::MIX_EFFECT,
    "Change the effects on a clip, a track or the finished sound (on: {clip}, {track} or {finished: true}), which it goes through in order. add puts effect at the place at (default last), set changes the one at index or turns it on or off, move takes from to to, remove takes index away, and voice adds the ready made radio or helmet. catalog lists starting settings for the additional effects. presets lists saved stacks in this project, preset_save saves the selected stack by name, preset_load appends it, and preset_remove removes the saved entry. An effect is an object by kind: gain {db}, normalise_peak {dbfs}, normalise_loudness {lufs, ceiling_dbfs?}, eq {bands: [{shape?: peak, low_shelf or high_shelf, hz, gain_db, q?}]}, high_pass and low_pass {hz, slope?: 12, 24, 36 or 48}, compressor {threshold_db, ratio, attack_ms, release_ms, knee_db?, makeup_db?}, limiter {ceiling_dbfs?, release_ms}, echo {delay_ms, feedback, mix}, reverb {decay_s, pre_delay_ms?, damping, mix}, drive {db, mix}, pitch {semitones}, speed {factor}, reverse, noise_removal {sample: {source, from, len}, reduce_db, sensitivity_db, smooth_bins}. automation takes points [{at,effect}] with settings of one block effect. One undo step for a document change",
    r#"{"mix?":"integer","revision?":"integer","on?":"{clip|track|finished}","op":"add|set|move|remove|voice|catalog|presets|preset_save|preset_load|preset_remove","effect?":"object","index?":"integer","enabled?":"boolean","at?":"integer","from?":"integer","to?":"integer","name?":"string"}"#,
    r#"{"mix":"integer","revision":"integer","changed?":"boolean","effects?":"[{on?,name?,effect}]","presets?":"[{name,effects}]"}"#,
    r#"{"on":{"finished":true},"op":"add","effect":{"kind":"high_pass","hz":120}}"#,
);

const LINE: MethodDef = def(
    m::MIX_LINE,
    "Change the volume line of a clip, a track or the finished sound (on: {clip}, {track} or {finished: true}), which is on top of its gain: points of at (a frame, from the start of a clip or of the sound) and db, straight between them and level outside them. add puts a point at at, in place of one there, at db (-96 and under is silence, default where the line is). move takes the point at index to at or db or both, no further than the next point. remove takes index away, and clear all of them. points is the line after it. One undo step",
    r#"{"mix?":"integer","revision?":"integer","on":"{clip|track|finished}","op":"add|move|remove|clear","at?":"integer","db?":"number","index?":"integer"}"#,
    r#"{"mix":"integer","revision":"integer","changed":"boolean","points":"[{at,db}]"}"#,
    r#"{"on":{"finished":true},"op":"add","at":100,"db":-6}"#,
);

const MARK: MethodDef = def(
    m::MIX_MARK,
    "Mark the part of a sound that repeats, from from up to to, or take the mark away with op unloop. blend is how many ms of its end turn into its start, so the jump back is not heard. Saved as a looping sound, what is before it is the start and what is after it the end, and the loop is brought to whole blocks of 64 frames. One undo step",
    r#"{"mix?":"integer","revision?":"integer","op":"loop|unloop|blend","from?":"integer","to?":"integer","ms?":"number"}"#,
    r#"{"mix":"integer","revision":"integer","changed":"boolean","loop":"{from,to}|null","blend_ms":"number"}"#,
    r#"{"op":"loop","from":100,"to":500}"#,
);

const TARGET: MethodDef = def(
    m::MIX_TARGET,
    "Set the sound of the game a sound goes into: tag (a snd! path, one of the level's or a new one), permutation (which of its takes, or the number after its last for one more), range (which pitch range, of a sound of the level that has several), class (what kind of sound it is, by name or number), distance ([near, far] in world units: as loud as it gets up to the first, silent past the second) and pitch_cents ([lower, higher], how far each playing may differ). A field left out stays, and one that is null is as the game's sound has it. Another tag starts with all of them so. looping says tag is a looping sound, an lsnd: path, and what of it: {track, alternate}, {track, alternate: true, way_out: true} for the one sound played as the alternate goes back to what the track usually plays, or {detail} for a sound heard now and then; one the level does not have is a new one of the package. places lists what it has and has room for. every ([shortest, longest] in seconds) and when (always, usual or alternate) are how often a detail is heard and while which. remove takes the part of a looping sound it goes into out of it, in the package, and the target away: a detail, the way out of an alternate, an alternate with its way out, or a track that was added, after which the tracks behind it are one less. remove_take does so with the take, one that was added to the sound: the takes behind it are one less, in their files and in every document that goes into them. own is how many takes the sound had before any was added, and removable whether remove has something to take out. clear takes the target away. reach is the distances in effect, null with no level open to say, and takes how many the sound has in that pitch range with those the package adds, 0 for one that is not saved yet. One undo step, which for what is taken out puts the package's files and the other open sounds back too",
    r#"{"mix?":"integer","revision?":"integer","tag?":"string","permutation?":"integer","range?":"integer","looping?":"{track,alternate?,way_out?}|{detail}|null","every?":"[number,number]|null","when?":"always|usual|alternate|null","class?":"string|null","distance?":"[number,number]|null","pitch_cents?":"[integer,integer]|null","volume_db?":"[number,number]|null","format?":"{rate,channels}|null","clear?":"boolean","remove?":"boolean","remove_take?":"boolean"}"#,
    r#"{"mix":"integer","revision":"integer","changed":"boolean","target":"object|null","in_level":"boolean","takes":"integer","own":"integer","removable":"boolean","places":"[{looping,name}]","every":"[number,number]|null","when":"string|null","reach":"[number,number]|null"}"#,
    r#"{"tag":"sounds\\clip","class":"ui","distance":[2,30]}"#,
);

const MEASURE: MethodDef = def(
    m::MIX_MEASURE,
    "How loud a sound is once everything is worked out: peak_db of its loudest point (0 is the most a file can hold, null is silence) and over, how many samples are past that and would be cut off. With clip, peaks are the lowest and highest of bins columns of it as it is heard, from from to to of its own frames. With join, join is how the end of the loop meets its start: jump is the step from the last sample to the first, usual the largest step in the 5 ms on either side, clicks whether that is heard, and start_ms, loop_ms and end_ms how long the parts are as they are saved. NOT_YET while it is being worked out: wait holds the answer until it is",
    r#"{"mix?":"integer","clip?":"integer","from?":"integer","to?":"integer","bins?":"integer (default 64)","join?":"boolean","wait?":"boolean"}"#,
    r#"{"mix":"integer","revision":"integer","peak_db":"number|null","over":"integer","peaks":"[[low,high]]|null","join":"{jump,usual,clicks,start_ms,loop_ms,end_ms}|null"}"#,
    r#"{"wait":true}"#,
);

/// The Sound screen's provider.
pub struct Mix;

impl Provider for Mix {
    fn methods(&self) -> Vec<MethodDef> {
        vec![OPEN, READ, SAVE, SOURCE, UNDO, PLAY, STOP, PICK, LOOK, CLIP, RANGE, CHANGE, TRACK, EFFECT, LINE, MARK, TARGET, RECORD, MEASURE, editing::LABELS, editing::EDITING, game::GAME, rich::GENERATE, rich::COMPARE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = &P(params);
        Some(match method {
            m::MIX_OPEN => open(app, p),
            m::MIX_READ => read(app, p),
            m::MIX_SAVE => save(app, p),
            m::MIX_SOURCE => source(app, p),
            m::MIX_UNDO => undo(app, p),
            m::MIX_PLAY => play(app, p),
            m::MIX_STOP => p.bool("stay").map(|stay| json!({"stopped": app.mix_stop(stay)})),
            m::MIX_PICK => pick(app, p),
            m::MIX_LOOK => look(app, p),
            m::MIX_CLIP => clip(app, p),
            m::MIX_RANGE => range(app, p),
            m::MIX_CHANGE => change(app, p),
            m::MIX_TRACK => track(app, p),
            m::MIX_EFFECT => effect(app, p),
            m::MIX_LINE => line(app, p),
            m::MIX_MARK => mark(app, p),
            m::MIX_TARGET => target(app, p),
            m::MIX_RECORD => record(app, p),
            m::MIX_MEASURE => measure(app, p),
            m::MIX_LABELS => editing::labels(app, p),
            m::MIX_EDITING => editing::editing(app, p),
            m::MIX_GAME => game::game(app, p),
            m::MIX_GENERATE => rich::generate(app, p),
            m::MIX_COMPARE => rich::compare(app, p),
            _ => return None,
        })
    }
}

fn refused(why: impl Into<String>) -> RpcError {
    err(code::REFUSED, why)
}

fn invalid(why: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, why)
}

/// The sound `mix` names, else the one in front.
fn named(app: &App, p: &P) -> Result<u64, RpcError> {
    match p.opt_u64("mix")? {
        Some(id) => app.mixes.get(id).map(|m| m.id).map_err(|_| err(code::NO_DOCUMENT, format!("mix: no open sound {id} (mix.read lists them)"))),
        None => app.front_mix().ok_or_else(|| err(code::NO_DOCUMENT, "no sound is in front: mix.open opens one")),
    }
}

/// The same for a change: refused if the sound has moved on from
/// `revision`.
fn mine(app: &App, p: &P) -> Result<u64, RpcError> {
    let id = named(app, p)?;
    let now = app.mixes.get(id).map_err(refused)?.revision;
    match p.opt_u64("revision")? {
        Some(was) if was != now => Err(refused(format!("the sound is at revision {now}, not {was}: read it again"))),
        _ => Ok(id),
    }
}

fn revision(app: &App, id: u64) -> u64 {
    app.mixes.get(id).map_or(0, |m| m.revision)
}

/// Makes `edit`, and answers with `extra` of what came of it.
fn edit(app: &mut App, id: u64, edit: Edit, extra: impl FnOnce(&mut App, Vec<u64>) -> Value) -> Reply {
    let was = revision(app, id);
    let ids = app.mix_edit(id, edit, None).map_err(refused)?;
    let mut out = extra(app, ids);
    out["mix"] = json!(id);
    out["revision"] = json!(revision(app, id));
    out["changed"] = json!(revision(app, id) != was);
    Ok(out)
}

fn clips(_: &mut App, ids: Vec<u64>) -> Value {
    json!({ "clips": ids })
}

/// Param `k` as a `T` of the document's own.
fn of<T: DeserializeOwned>(k: &str, v: &Value) -> Result<T, RpcError> {
    serde_json::from_value(v.clone()).map_err(|e| invalid(format!("{k}: {e}")))
}

/// The settings among `keys` that were given, as a `T`.
fn set<T: DeserializeOwned>(p: &P, keys: &[&str]) -> Result<T, RpcError> {
    let given: Map<String, Value> = keys.iter().filter_map(|k| Some(((*k).to_owned(), p.get(k)?.clone()))).collect();
    if given.is_empty() {
        return Err(invalid(format!("nothing to set: one of {}", keys.join(", "))));
    }
    of("set", &Value::Object(given))
}

fn ids(p: &P, k: &str) -> Result<Option<Vec<u64>>, RpcError> {
    p.get(k).map(|v| of(k, v)).transpose()
}

fn number(p: &P, k: &str) -> Result<Option<f64>, RpcError> {
    p.get(k).map(|v| v.as_f64().filter(|n| n.is_finite()).ok_or_else(|| invalid(format!("{k}: expected a number, not {v}")))).transpose()
}

fn needed(p: &P, k: &str) -> Result<f64, RpcError> {
    number(p, k)?.ok_or_else(|| invalid(format!("{k} is required")))
}

fn ripple(p: &P, usual: Ripple) -> Result<Ripple, RpcError> {
    Ok(match p.opt_str("ripple")? {
        None => usual,
        Some("off") => Ripple::Off,
        Some("tracks") => Ripple::Tracks,
        Some("all") => Ripple::All,
        Some(other) => return Err(invalid(format!("ripple: {other:?} is not off, tracks or all"))),
    })
}

fn shape(p: &P, usual: Shape) -> Result<Shape, RpcError> {
    p.get("shape").map_or(Ok(usual), |v| of("shape", v))
}

/// The stretch `from` and `to` name, on `tracks` or on all of them.
fn stretch(app: &App, id: u64, p: &P) -> Result<Option<Selection>, RpcError> {
    let (from, to, tracks) = (p.opt_u64("from")?, p.opt_u64("to")?, ids(p, "tracks")?);
    let (from, to) = match (from, to) {
        (Some(from), Some(to)) => (from, to),
        (None, None) if tracks.is_none() => return Ok(None),
        _ => return Err(invalid("a stretch needs both from and to")),
    };
    if from >= to {
        return Err(invalid(format!("from {from} to {to}: the start is before the end")));
    }
    let project = app.mixes.get(id).map_err(refused)?.project();
    let tracks = tracks.unwrap_or_else(|| project.tracks.iter().map(|t| t.id).collect());
    if let Some(gone) = tracks.iter().find(|t| project.track(**t).is_err()) {
        return Err(refused(format!("no track {gone}")));
    }
    Ok(Some(Selection { from, to, tracks }))
}

/// What a change is on: a stretch, clips, or `None` for what is picked.
fn on(app: &App, id: u64, p: &P) -> Result<Option<On>, RpcError> {
    match (stretch(app, id, p)?, ids(p, "clips")?) {
        (Some(_), Some(_)) => Err(invalid("a stretch or clips, not both")),
        (Some(s), None) => Ok(Some(On::Range(s))),
        (None, clips) => Ok(clips.map(On::Clips)),
    }
}

/// Reads what is being read, when the call waits for it.
fn wait(app: &mut App, id: u64, p: &P) -> Result<(), RpcError> {
    if p.bool("wait")? { app.mix_finish(id).map_err(|e| err(code::FAILED, e)) } else { Ok(()) }
}

fn open(app: &mut App, p: &P) -> Reply {
    p.bool("wait")?;
    let failed = |e: String| err(code::FAILED, e);
    let id = match (p.opt_str("file")?, p.opt_str("source")?, p.has("tag")) {
        (Some(file), None, false) => app.mix_open(Path::new(file)).map_err(failed)?,
        (None, Some(source), false) => app.mix_open_item(p.str("package")?, source).map_err(failed)?,
        (None, None, true) => {
            let (range, permutation) = (p.opt_usize("range")?.unwrap_or(0), p.opt_usize("permutation")?.unwrap_or(0));
            let into = match p.opt_usize("detail")? {
                Some(n) => Looping::detail(n),
                None if p.bool("way_out")? => Looping::way_out(p.opt_usize("track")?.unwrap_or(0)),
                None => Looping::track(p.opt_usize("track")?.unwrap_or(0), p.bool("alternate")?),
            };
            // A looping sound of the package's own is no tag of the level's,
            // which are read by then.
            app.sync_tags();
            let own = p.opt_str("tag")?.and_then(|t| t.strip_prefix("lsnd:")).filter(|t| !app.has_loop(t));
            if let Some(path) = own {
                let id = app.mix_open_new_loop(path, into, permutation).map_err(failed)?;
                return opened(app, id, p);
            }
            let tag = super::tag_fields::resolve(app, p)?;
            if app.shown_tags().tag(tag).is_some_and(|t| t.group.0 == *b"lsnd") {
                app.mix_open_loop(tag, into, permutation).map_err(failed)?
            } else {
                app.mix_open_sound(tag, range, permutation).map_err(failed)?
            }
        }
        (None, None, false) if p.has("package") => return Err(invalid("package needs source, the sound's file in it")),
        (None, None, false) => {
            app.dispatch(crate::app::Action::Mix(crate::app::mixes::MixAction::New));
            app.front_mix().ok_or_else(|| failed("the new sound did not open".into()))?
        }
        _ => return Err(invalid("one of file, source or tag")),
    };
    opened(app, id, p)
}

/// The answer of a call that opened sound `id`.
fn opened(app: &mut App, id: u64, p: &P) -> Reply {
    wait(app, id, p)?;
    let mix = app.mixes.get(id).map_err(|e| err(code::FAILED, e))?;
    Ok(json!({"mix": id, "revision": mix.revision, "rate": mix.rate(), "frames": mix.end(), "reading": mix.reading()}))
}

fn picked(app: &App, id: u64) -> Result<Value, RpcError> {
    let mix = app.mixes.get(id).map_err(refused)?;
    let stretch = mix.stretch.as_ref().map(|s| json!({"from": s.from, "to": s.to, "tracks": s.tracks}));
    Ok(json!({"mix": id, "stretch": stretch, "clips": mix.picked, "track": mix.lane, "head": app.mix_head(id)}))
}

fn read(app: &mut App, p: &P) -> Reply {
    let id = named(app, p)?;
    let mut out = picked(app, id)?;
    let mix = app.mixes.get(id).map_err(refused)?;
    let open: Vec<Value> = app.mixes.all().iter().map(|m| json!({"mix": m.id, "title": m.title(), "unsaved": m.is_changed()})).collect();
    let rest = json!({
        "title": mix.title(),
        "revision": mix.revision,
        "rate": mix.rate(),
        "frames": mix.end(),
        "project": mix.project(),
        "file": mix.path,
        "unsaved": mix.is_changed(),
        "undo": mix.steps().collect::<Vec<_>>(),
        "redo": mix.can().1,
        "reading": mix.reading(),
        "behind": mix.behind(),
        "playing": app.mix_playing() == Some(id),
        "microphone": app.mix_recorder(id).is_some(),
        "repeat": mix.repeat,
        "away": mix.away,
        "open": open,
    });
    if let (Value::Object(out), Value::Object(rest)) = (&mut out, rest) {
        out.extend(rest);
    }
    Ok(out)
}

fn save(app: &mut App, p: &P) -> Reply {
    let package = p.opt_str("package")?;
    let id = named(app, p)?;
    match app.mix_save_when_read(id, package, true) {
        // Its answer is held until it is saved ([`super::Api::settle_waits`]).
        Ok(None) => Ok(json!({"waits": true, "mix": id})),
        Ok(Some(saved)) => saved_answer(Ok(saved)),
        Err(why) => saved_answer(Err(why)),
    }
}

/// How a save went, now or later.
pub(super) fn saved_answer(saved: Result<Saved, String>) -> Reply {
    let saved = saved.map_err(refused)?;
    Ok(json!({"package": saved.package, "tag": saved.tag, "file": saved.path, "duration_ms": saved.duration_ms, "clipped": saved.clipped}))
}

fn source(app: &mut App, p: &P) -> Reply {
    p.bool("wait")?;
    let id = mine(app, p)?;
    let (track, at) = (p.opt_u64("track")?, p.opt_u64("at")?);
    let was = revision(app, id);
    let mix = app.mixes.get(id).map_err(refused)?;
    let at = at.unwrap_or(mix.head);
    if let Some(track) = track {
        mix.project().track(track).map_err(refused)?;
    }
    match (p.opt_str("file")?, p.opt_str("tag")?) {
        (Some(file), None) => app.mix_import(id, Path::new(file), track, at),
        (None, Some(tag)) => app.mix_take(id, tag.strip_prefix("snd!:").unwrap_or(tag), track, at),
        _ => return Err(invalid("one of file or tag")),
    }
    .map_err(|e| err(code::FAILED, e))?;
    wait(app, id, p)?;
    let now = revision(app, id);
    let reading = app.mixes.get(id).map_or(0, |m| m.reading());
    Ok(json!({"mix": id, "revision": now, "changed": now != was, "reading": reading}))
}

fn undo(app: &mut App, p: &P) -> Reply {
    let back = match p.opt_str("op")? {
        None | Some("undo") => true,
        Some("redo") => false,
        Some(other) => return Err(invalid(format!("op: {other:?} is not undo or redo"))),
    };
    let steps = p.opt_usize("steps")?.unwrap_or(1);
    if steps == 0 {
        return Err(invalid("steps: 1 or more"));
    }
    let id = named(app, p)?;
    let (mut undone, mut stopped) = (Vec::new(), None);
    while undone.len() < steps && stopped.is_none() {
        match app.mix_undo_redo(id, back) {
            Ok(Some(name)) => undone.push(name),
            Ok(None) => break,
            Err(why) => stopped = Some(why),
        }
    }
    if undone.is_empty() {
        let nothing = if back { "there is nothing to undo" } else { "there is nothing to redo" };
        return Err(refused(stopped.unwrap_or_else(|| nothing.to_owned())));
    }
    Ok(json!({"mix": id, "revision": revision(app, id), "undone": undone, "stopped": stopped}))
}

/// How much quieter the game plays sound `id` at the distance it is heard
/// from, dB.
fn heard(app: &mut App, id: u64) -> Option<f64> {
    let away = app.mixes.get(id).ok()?.away?;
    let gain = heard_at(app.mix_reach(id)?, away);
    // A silent one has no number.
    (gain > 0.0).then(|| 20.0 * gain.log10())
}

fn play(app: &mut App, p: &P) -> Reply {
    let (from, to) = (p.opt_u64("from")?, p.opt_u64("to")?);
    let (join, varied) = (p.bool("join")?, p.bool("game_variation")?);
    if varied && (join || from.is_some() || to.is_some()) {
        return Err(invalid("Game variation plays the picked stretch or from the playhead"));
    }
    let away = p.0.get("away").map(|_| number(p, "away")).transpose()?;
    if let Some(Some(away)) = away
        && away < 0.0
    {
        return Err(invalid("away: 0 or more"));
    }
    let repeat = p.has("repeat").then(|| p.bool("repeat")).transpose()?;
    let id = named(app, p)?;
    let mix = app.mixes.get_mut(id).map_err(refused)?;
    mix.away = away.unwrap_or(mix.away);
    mix.repeat = repeat.unwrap_or(mix.repeat);
    if join {
        if from.is_some() || to.is_some() {
            return Err(invalid("join plays the loop's own end and start: from and to go without it"));
        }
        // What it is cut from is worked out first.
        app.mix_finish(id).map_err(|e| err(code::FAILED, e))?;
        app.mix_join(id).map_err(refused)?;
    } else if varied {
        app.mix_game_audition(id).map_err(refused)?;
    } else {
        app.mix_play_part(id, from, to).map_err(refused)?;
    }
    let heard = heard(app, id);
    let behind = app.mixes.get(id).map_or(0, |m| m.behind());
    Ok(json!({"mix": id, "playing": app.mix_playing() == Some(id), "behind": behind, "heard_db": heard, "variation": app.mix_game_variation(id)}))
}

fn pick(app: &mut App, p: &P) -> Reply {
    let id = named(app, p)?;
    let on = on(app, id, p)?;
    let (track, head) = (p.opt_u64("track")?, p.opt_u64("head")?);
    let project = app.mixes.get(id).map_err(refused)?.project();
    if let Some(On::Clips(clips)) = &on {
        clips.iter().try_for_each(|c| project.clip(*c).map(drop)).map_err(refused)?;
    }
    if let Some(track) = track {
        project.track(track).map_err(refused)?;
    }
    let mix = app.mixes.get_mut(id).map_err(refused)?;
    (mix.stretch, mix.picked) = match on {
        Some(On::Range(s)) => (Some(s), Vec::new()),
        Some(On::Clips(clips)) => (None, clips),
        None => (None, Vec::new()),
    };
    // As a press on the screen has it: the track of what is picked.
    let theirs = mix.picked.first().and_then(|c| mix.track_of(*c)).or(mix.stretch.as_ref().and_then(|s| s.tracks.first().copied()));
    mix.lane = track.or(theirs).or(mix.lane);
    if let Some(head) = head {
        app.mix_seek(id, head, false).map_err(refused)?;
    }
    app.mix_follow(id);
    picked(app, id)
}

/// The one of `all` that param `k` names, and what they are called.
fn one_of<T: Copy, const N: usize>(p: &P, k: &str, all: [(&str, T); N]) -> Result<Option<T>, RpcError> {
    let Some(name) = p.opt_str(k)? else { return Ok(None) };
    let names = || all.map(|a| a.0).join(", ");
    all.iter().find(|a| a.0 == name).map(|a| Some(a.1)).ok_or_else(|| invalid(format!("{k}: {name:?} is not one of {}", names())))
}

fn look(app: &mut App, p: &P) -> Reply {
    const LINES: [(&str, Lines); 3] = [("none", Lines::None), ("clips", Lines::Clips), ("tracks", Lines::Tracks)];
    const SCALES: [(&str, Scale); 3] = [("mel", Scale::Mel), ("octaves", Scale::Log), ("even", Scale::Linear)];
    let id = named(app, p)?;
    let (lines, scale, tracks) = (one_of(p, "lines", LINES)?, one_of(p, "scale", SCALES)?, ids(p, "spectrograms")?);
    let both = ids(p, "with_wave")?;
    let page = p.get("page").map(|v| of::<SoundPage>("page", v)).transpose()?;
    if page.is_some_and(|page| page != SoundPage::Record) && app.mix_recorder(id).is_some_and(|r| r.is_taking()) {
        return Err(refused("Stop the recording before leaving this page"));
    }
    let zoom = p.opt_f32("zoom")?;
    if zoom.is_some_and(|zoom| !(0.0..=100.0).contains(&zoom)) {
        return Err(invalid("Zoom is from 0 to 100"));
    }
    let speed = number(p, "speed")?.map(|speed| {
        PlaySpeed::ALL.into_iter().find(|value| value.factor() == speed).ok_or_else(|| invalid("Choose a playback speed of 0.5, 0.75, 1, 1.5 or 2"))
    }).transpose()?;
    let (pencil, snap) = (p.has("pencil").then(|| p.bool("pencil")).transpose()?, p.has("snap").then(|| p.bool("snap")).transpose()?);
    let mix = app.mixes.get_mut(id).map_err(refused)?;
    for track in tracks.iter().flatten().chain(both.iter().flatten()) {
        mix.project().track(*track).map_err(refused)?;
    }
    if let Some(speed) = speed {
        app.mix_speed(id, speed).map_err(refused)?;
    }
    let mix = app.mixes.get_mut(id).map_err(refused)?;
    let look = &mut mix.look;
    look.page = page.unwrap_or(look.page);
    look.pencil = pencil.unwrap_or(look.pencil);
    look.free = snap.map_or(look.free, |snap| !snap);
    look.zoom_request = zoom.or(look.zoom_request);
    look.lines = lines.unwrap_or(look.lines);
    look.scale = scale.unwrap_or(look.scale);
    if let Some(tracks) = tracks {
        look.spectrograms = tracks.into_iter().collect();
        look.spectrogram_with_wave.retain(|t| look.spectrograms.contains(t));
    }
    if let Some(both) = both {
        look.spectrograms.extend(&both);
        look.spectrogram_with_wave = both.into_iter().collect();
    }
    let lines = LINES.iter().find(|l| l.1 == look.lines).map(|l| l.0);
    let scale = SCALES.iter().find(|s| s.1 == look.scale).map(|s| s.0);
    Ok(json!({"mix": id, "page": look.page, "pencil": look.pencil, "snap": !look.free, "speed": look.speed.factor(), "lines": lines, "spectrograms": look.spectrograms, "with_wave": look.spectrogram_with_wave, "scale": scale}))
}

fn clip(app: &mut App, p: &P) -> Reply {
    let id = mine(app, p)?;
    let some = || ids(p, "clips")?.ok_or_else(|| invalid("clips is required"));
    let one = match p.str("op")? {
        "set" => Edit::Clips { clips: some()?, set: set::<ClipSet>(p, &["name", "gain_db", "pan", "mute", "fade_in", "fade_out"])? },
        "move" => {
            let by = if p.has("by") { p.i64("by")? } else { 0 };
            let rows = if p.has("rows") { p.i64("rows")? } else { 0 };
            Edit::Move { clips: some()?, by, rows, ripple: ripple(p, Ripple::Off)? }
        }
        "trim" => {
            let edge = match p.str("edge")? {
                "start" => Edge::Start,
                "end" => Edge::End,
                other => return Err(invalid(format!("edge: {other:?} is not start or end"))),
            };
            Edit::Trim { clip: p.u64("clip")?, edge, to: p.u64("to")?, ripple: ripple(p, Ripple::Off)? }
        }
        "split" => Edit::Split { clips: ids(p, "clips")?, at: p.opt_u64("at")? },
        "take" => Edit::UseTake(p.u64("clip")?),
        other => return Err(invalid(format!("op: {other:?} is not set, move, trim, split or take"))),
    };
    edit(app, id, one, clips)
}

fn range(app: &mut App, p: &P) -> Reply {
    let id = mine(app, p)?;
    let on = on(app, id, p)?;
    let one = match p.str("op")? {
        "cut" => Edit::Cut(on),
        "copy" => Edit::Copy(on),
        "delete" => Edit::Remove { on, ripple: ripple(p, Ripple::Tracks)? },
        "silence" => Edit::Remove { on, ripple: Ripple::Off },
        "keep" => match on {
            Some(On::Clips(_)) => return Err(invalid("keep takes a stretch: from and to")),
            Some(On::Range(s)) => Edit::Keep(Some(s)),
            None => Edit::Keep(None),
        },
        "double" => Edit::Double(on),
        "paste" => Edit::Paste { at: p.opt_u64("at")?, track: p.opt_u64("track")?, ripple: ripple(p, Ripple::Off)? },
        other => return Err(invalid(format!("op: {other:?} is not cut, copy, delete, silence, keep, double or paste"))),
    };
    edit(app, id, one, clips)
}

fn change(app: &mut App, p: &P) -> Reply {
    let id = mine(app, p)?;
    let on = on(app, id, p)?;
    let to = |change| Edit::Change { on: on.clone(), change };
    let one = match p.str("op")? {
        "volume" => to(Change::Volume { db: needed(p, "amount")? }),
        "fade_in" => to(Change::FadeIn { shape: shape(p, Shape::Linear)? }),
        "fade_out" => to(Change::FadeOut { shape: shape(p, Shape::Linear)? }),
        "fade_across" => Edit::Across { on: on.clone(), frames: p.opt_u64("frames")?, shape: shape(p, Shape::EqualPower)? },
        "level" => to(Change::Level { dbfs: number(p, "amount")?.unwrap_or(-1.0) }),
        "pitch" => to(Change::Pitch { semitones: needed(p, "amount")? }),
        "stretch" => to(Change::Stretch { percent: needed(p, "amount")? }),
        "reverse" => to(Change::Reverse),
        "finished_volume" => Edit::Volume(needed(p, "amount")?),
        other => return Err(invalid(format!("op: {other:?} is not one of mix.change's"))),
    };
    edit(app, id, one, clips)
}

fn track(app: &mut App, p: &P) -> Reply {
    let id = mine(app, p)?;
    let one = match p.str("op")? {
        "add" => Edit::AddTrack { name: p.opt_str("name")?.map(str::to_owned) },
        "remove" => Edit::RemoveTrack(p.u64("track")?),
        "move" => Edit::MoveTrack { track: p.u64("track")?, to: p.usize("to")? },
        "set" => Edit::Track { track: p.u64("track")?, set: set::<TrackSet>(p, &["name", "gain_db", "pan", "mute", "solo"])? },
        other => return Err(invalid(format!("op: {other:?} is not add, remove, move or set"))),
    };
    edit(app, id, one, |_, ids| json!({ "track": ids.first() }))
}

/// The clip, the track or the finished sound that `on` names.
fn whose(p: &P) -> Result<Whose, RpcError> {
    let v = p.get("on").ok_or_else(|| invalid("on is required"))?;
    match (v["clip"].as_u64(), v["track"].as_u64(), v["finished"].as_bool()) {
        (Some(clip), None, None) => Ok(Whose::Clip(clip)),
        (None, Some(track), None) => Ok(Whose::Track(track)),
        (None, None, Some(true)) => Ok(Whose::Mix),
        _ => Err(invalid(format!("on: expected {{clip}}, {{track}} or {{finished: true}}, not {v}"))),
    }
}

fn line(app: &mut App, p: &P) -> Reply {
    let id = mine(app, p)?;
    let on = whose(p)?;
    let (at, db) = (p.opt_u64("at")?, number(p, "db")?);
    let op = match p.str("op")? {
        "add" => LineOp::Add { at: at.ok_or_else(|| invalid("at is required"))?, db },
        "move" => {
            let index = p.usize("index")?;
            let project = app.mixes.get(id).map_err(refused)?.project();
            let was = on.line(project).and_then(|l| l.points().get(index)).ok_or_else(|| refused(format!("no point {index} there")))?;
            if at.is_none() && db.is_none() {
                return Err(invalid("move takes at, db or both"));
            }
            LineOp::Move(vec![(index, Point { at: at.unwrap_or(was.at), db: db.unwrap_or(was.db) })])
        }
        "remove" => LineOp::Remove(vec![p.usize("index")?]),
        "clear" => LineOp::Clear,
        other => return Err(invalid(format!("op: {other:?} is not add, move, remove or clear"))),
    };
    edit(app, id, Edit::Line(vec![(on, op)]), |app, _| {
        let points = app.mixes.get(id).ok().and_then(|m| on.line(m.project())).map(|l| l.points().to_vec());
        json!({ "points": points.unwrap_or_default() })
    })
}

fn effect(app: &mut App, p: &P) -> Reply {
    let op = p.str("op")?;
    if op == "catalog" {
        return Ok(json!({"effects": presets::additional().into_iter()
            .map(|(name, effect)| json!({"name": name, "effect": effect})).collect::<Vec<_>>()}));
    }
    let id = mine(app, p)?;
    if op == "presets" {
        let project = app.mixes.get(id).map_err(refused)?.project();
        return Ok(json!({"mix": id, "revision": revision(app, id),
            "presets": project.presets.iter().map(|(name, effects)|
                json!({"name": name, "effects": effects})).collect::<Vec<_>>() }));
    }
    let on = if op == "preset_remove" { Whose::Mix } else { whose(p)? };
    let made = || p.get("effect").map(|v| of::<Effect>("effect", v)).transpose();
    let op = match op {
        "add" => EffectOp::Add { effect: made()?.ok_or_else(|| invalid("effect is required"))?, at: p.opt_usize("at")? },
        "set" => EffectOp::Set { index: p.usize("index")?, effect: made()?, on: p.has("enabled").then(|| p.bool("enabled")).transpose()? },
        "move" => EffectOp::Move { from: p.usize("from")?, to: p.usize("to")? },
        "remove" => EffectOp::Remove(p.usize("index")?),
        "voice" => {
            let name = p.str("name")?;
            let voice = Voice::ALL.into_iter().find(|v| v.name() == name).ok_or_else(|| invalid(format!("name: {name:?} is not radio or helmet")))?;
            EffectOp::Lay(voice.chain())
        }
        "preset_save" => EffectOp::SavePreset(p.str("name")?.to_owned()),
        "preset_load" => EffectOp::LoadPreset(p.str("name")?.to_owned()),
        "preset_remove" => EffectOp::RemovePreset(p.str("name")?.to_owned()),
        other => return Err(invalid(format!("Unknown effect action {other:?}"))),
    };
    edit(app, id, Edit::Effect { on, op }, |app, _| {
        let chain = app.mixes.get(id).ok().and_then(|m| {
            let project = m.project();
            Some(match on {
                Whose::Clip(clip) => project.clip(clip).ok()?.effects.clone(),
                Whose::Track(track) => project.track(track).ok()?.effects.clone(),
                Whose::Mix => project.effects.clone(),
            })
        });
        let slots = chain.unwrap_or_default().slots;
        json!({ "effects": slots.iter().map(|s| json!({"on": s.on, "effect": s.effect})).collect::<Vec<_>>() })
    })
}

fn mark(app: &mut App, p: &P) -> Reply {
    let id = mine(app, p)?;
    let marked = |app: &mut App, _: Vec<u64>| {
        let project = app.mixes.get(id).ok().map(|m| m.project());
        json!({ "loop": project.and_then(|p| p.loop_points), "blend_ms": project.map_or(0.0, |p| p.seam_ms) })
    };
    let part = match p.str("op")? {
        "blend" => return edit(app, id, Edit::Seam(needed(p, "ms")?), marked),
        "loop" => Some(Loop { from: p.u64("from")?, to: p.u64("to")? }),
        "unloop" => None,
        other => return Err(invalid(format!("op: {other:?} is not loop, unloop or blend"))),
    };
    if part.is_some_and(|l| l.from >= l.to) {
        return Err(invalid("from is before to"));
    }
    edit(app, id, Edit::Repeat(part), marked)
}

fn target(app: &mut App, p: &P) -> Reply {
    const KEYS: [&str; 11] = ["tag", "permutation", "range", "looping", "class", "distance", "pitch_cents", "volume_db", "format", "every", "when"];
    let id = mine(app, p)?;
    let (part, take) = (p.bool("remove")?, p.bool("remove_take")?);
    if part && take {
        return Err(invalid("remove or remove_take, not both"));
    }
    if part || take {
        let done = if part { app.mix_loop_out(id) } else { app.mix_take_out(id) };
        done.map_err(refused)?;
        let mut out = goes(app, id);
        out["mix"] = json!(id);
        out["revision"] = json!(revision(app, id));
        out["changed"] = json!(true);
        return Ok(out);
    }
    let to = if p.bool("clear")? {
        None
    } else {
        let was = app.mixes.get(id).map_err(refused)?.project().target.clone();
        let tag = p.opt_str("tag")?.map(|t| t.strip_prefix("snd!:").or(t.strip_prefix("lsnd:")).unwrap_or(t));
        // An lsnd: path is of a looping sound with nothing more said, and a
        // snd! path of none.
        let looping = p.opt_str("tag")?.map(|t| t.starts_with("lsnd:"));
        let start = match (was, tag) {
            (Some(was), None) => was,
            (Some(was), Some(tag)) if was.tag == tag && looping.is_none_or(|l| l == was.looping.is_some()) => was,
            (_, Some(tag)) => Target { looping: looping.filter(|l| *l).map(|_| Looping::default()), ..Target::new(tag) },
            (None, None) => return Err(invalid("tag is required: the sound goes into none yet")),
        };
        // Null is told from left out: it is as the game's sound has it.
        let mut v = json!(start);
        for key in &KEYS[1..] {
            if let Some(given) = p.0.get(*key) {
                v[*key] = given.clone();
            }
        }
        Some(of::<Target>("target", &v)?)
    };
    edit(app, id, Edit::Target(to), |app, _| goes(app, id))
}

/// Where sound `id` goes, and what is there.
fn goes(app: &mut App, id: u64) -> Value {
    let target = app.mixes.get(id).ok().and_then(|m| m.project().target.clone());
    let takes = app.mix_takes(id);
    let places: Vec<Value> = takes.places.iter().map(|(looping, name)| json!({"looping": looping, "name": name})).collect();
    let detail = target.as_ref().filter(|t| t.looping.is_some_and(|l| l.detail.is_some()));
    let every = detail.map(|t| t.every.unwrap_or(takes.every));
    let when = detail.map(|t| t.when.unwrap_or(takes.when));
    json!({
        "target": target, "in_level": app.mix_own(id).is_some(), "takes": takes.count, "own": takes.own, "removable": takes.part, "places": places, "every": every, "when": when,
        "reach": app.mix_reach(id),
    })
}

fn measure(app: &mut App, p: &P) -> Reply {
    let id = named(app, p)?;
    let clip = p.opt_u64("clip")?;
    let bins = p.opt_usize("bins")?.unwrap_or(64);
    if !(1..=MAX_BINS).contains(&bins) {
        return Err(invalid(format!("bins: 1 to {MAX_BINS}")));
    }
    let (from, to) = (p.opt_u64("from")?, p.opt_u64("to")?);
    let part = match clip {
        Some(clip) => {
            let frames = app.mixes.get(id).map_err(refused)?.project().clip(clip).map_err(refused)?.frames();
            let (from, to) = (from.unwrap_or(0), to.unwrap_or(frames).min(frames));
            if from >= to {
                return Err(invalid(format!("from {from} to {to}: the start is before the end, inside the clip's {frames} frames")));
            }
            Some((clip, from as f64, to as f64))
        }
        None => None,
    };
    // Asking for a waveform is what has it worked out.
    let columns = |app: &mut App| part.and_then(|(clip, from, to)| Some(app.mixes.get_mut(id).ok()?.columns(clip, from, to, bins)));
    columns(app);
    wait(app, id, p)?;
    let joined = p.bool("join")?;
    let mix = app.mixes.get_mut(id).map_err(refused)?;
    if mix.is_busy() {
        return Err(err(code::NOT_YET, "the sound is still being worked out: ask again, or with wait"));
    }
    let (level, revision) = (mix.level(), mix.revision);
    let join = if joined {
        let parts = mix.parts().ok_or_else(|| refused("no part of it is marked to go round: mix.mark"))?;
        let join = parts.join(5.0);
        let ms = |w: &Option<sound_edit::Wave>| w.as_ref().map_or(0, |w| w.duration_ms());
        json!({"jump": join.jump, "usual": join.usual, "clicks": join.clicks(), "start_ms": ms(&parts.start), "loop_ms": parts.body.duration_ms(), "end_ms": ms(&parts.end)})
    } else {
        Value::Null
    };
    let peak = level.map(|l| f64::from(l.peak)).filter(|peak| *peak > 0.0).map(|peak| 20.0 * peak.log10());
    Ok(json!({"mix": id, "revision": revision, "peak_db": peak, "over": level.map_or(0, |l| l.over), "peaks": columns(app), "join": join}))
}
