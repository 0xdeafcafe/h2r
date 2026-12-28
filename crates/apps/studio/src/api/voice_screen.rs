//! The Voice screen as the agent API ([`super::Provider`], registered in
//! [`super::seams`]): how the voices stand and the steps of one
//! (`voice.state`), those steps (`voice.read`, `voice.listen`; teaching is
//! `voice.teach.*`), its lines and the ones it made (`voice.lines`,
//! `voice.line.play`, `voice.compare`, `voice.made.*`), what is set about it
//! (`voice.cast.*`) and what the window shows of it (`voice.view`). New
//! lines themselves are `voice.newline.*` ([`super::voice_newline`]).
//! docs/apps/studio/design/voice.md.

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::voice::{flag, voice_error};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::voice_cast::CastChange;
use crate::app::voice_lines::{Pick, Shown};
use crate::app::voices::Pane;

/// The provider.
#[derive(Default)]
pub struct VoiceScreen;

const SETUP: &str = r#"{"voice":"string","steps":"[{id:find|listen|teach|say,title,state:done|running|waiting|warning,words,progress,count,left,at:{name,text,duration_ms}|null,actions:[{id,words,call,off}]}]","note":"string","cast":"{name,ends,folders,language,own}","kept":"{lines,duration_ms,bytes,learnt,dir}","made_by":"string","ready":"boolean","why":"string|null"}"#;

const STATE: MethodDef = def(
    m::VOICE_STATE,
    "How the voices stand. With no `voice`, each one: its name, how many lines it has on the shown level, how many it made, and whether it is the user's own. With `voice`, its steps as the Voice screen's Set up shows them: find its lines, write down what it says, teach the voice, say something new; each with its state, its words, how far it is and the calls it offers (`off` says why one is refused); what is set about it, what it keeps on this Mac, who makes its takes (`This Mac` or `Fish Audio`) and, when it cannot say a new line, `why` in words. Asks no model and no service",
    r#"{"voice?":"string"}"#,
    r#"{"level":"string|null","voices?":"[{id,name,lines,made,own}]","setup?":"the voice's steps"}"#,
    r#"{"voice":"cortana"}"#,
);
const READ: MethodDef = def(
    m::VOICE_READ,
    "Find a voice's lines: its spoken sounds on the open level, or on every level, decoded, cut to clean speech and paired with their subtitles, as a job (`voice.state` shows it, `voice.stop` ends it between levels). Lines read before are read again; words written down before stay. The clips stay under <data root>/voices",
    r#"{"voice":"string","levels?":"open|all (default open)"}"#,
    r#"{"voice":"string","job":"integer|null (null: it was read at once)"}"#,
    r#"{"voice":"cortana","levels":"all"}"#,
);
const LISTEN: MethodDef = def(
    m::VOICE_LISTEN,
    "Write down what a voice says in its lines that have no words, on this Mac (whisper.cpp), as a job. The first time it fetches the model it listens with. `job` is null when every line has words",
    r#"{"voice":"string"}"#,
    r#"{"voice":"string","job":"integer|null"}"#,
    r#"{"voice":"cortana"}"#,
);
const STOP: MethodDef = def(
    m::VOICE_STOP,
    "Stop what the voices do: the takes that wait or are being said (`takes`; with `draft`, that line's alone), the job that finds, listens or teaches (`job`), or what plays (`sound`); all three by default. Takes that were made and words that were written down stay",
    r#"{"what?":"takes|job|sound|all (default all)","draft?":"integer"}"#,
    r#"{"takes":"integer","job":"boolean","sound":"boolean"}"#,
    r#"{"what":"takes"}"#,
);
const LINES: MethodDef = def(
    m::VOICE_LINES,
    "A voice's lines: the ones that wait to be said (`draft`), the ones it made, newest first (`made`; `from` says whether it was kept, and where), and its real ones on the shown level (`real`: words from the subtitle, or written down here). `shown` keeps one kind, `find` those whose name or words hold it. `measure` reads up to that many real lines for their length first",
    r#"{"voice?":"string (default the one the window shows)","shown?":"all|real|made|to say|no words (default all)","find?":"string","limit?":"integer (default 200)","measure?":"integer (default 0)"}"#,
    r#"{"voice":"string","level":"string|null","total":"integer","lines":"[{kind:draft|made|real,id,name,words,from,duration_ms,why}]","why":"string|null (the level's sounds do not read)"}"#,
    r#"{"voice":"cortana","shown":"real","measure":2}"#,
);
const LINE_PLAY: MethodDef = def(
    m::VOICE_LINE_PLAY,
    "Play one of a voice's lines, as `voice.lines` names it: a real one by its tag, a made one or a draft by its number",
    r#"{"voice?":"string","kind":"real|made|draft","id":"string (a tag) or integer"}"#,
    r#"{"playing":"boolean"}"#,
    r#"{"voice":"cortana","kind":"real","id":"sound\\dialog\\levels\\test_level\\mission\\l01_0010_cor"}"#,
);
const COMPARE: MethodDef = def(
    m::VOICE_COMPARE,
    "Play a real line and then a take, one after the other, to hear whether they are one voice. The real line is `line`, else the one the take copied, else the voice's first on the shown level",
    r#"{"draft":"integer","take":"integer","line?":"string (a snd! path)"}"#,
    r#"{"draft":"integer","take":"integer","line":"string"}"#,
    r#"{"draft":1,"take":1}"#,
);
const MADE_OPEN: MethodDef = def(
    m::VOICE_MADE_OPEN,
    "Open a line a voice made before: a new draft with its words and its take, to hear, keep or say again. Returns the draft",
    r#"{"voice":"string","id":"integer"}"#,
    r#"{"draft":"integer"}"#,
    r#"{"voice":"cortana","id":1}"#,
);
const MADE_REMOVE: MethodDef = def(
    m::VOICE_MADE_REMOVE,
    "Take a made line off a voice's list and delete its file. The copy a package has stays",
    r#"{"voice":"string","id":"integer"}"#,
    r#"{"removed":"boolean"}"#,
    r#"{"voice":"cortana","id":1}"#,
);
const CAST_SET: MethodDef = def(
    m::VOICE_CAST_SET,
    "Change what is set about a voice: its name, how the names of its lines end (`ends`: the letters after the last `_`), tag folders its lines are in besides (`folders`: pieces of a tag path), and the language it is heard in. What is left out stays; an empty string or list is the game's own again. Its lines are found again by voice.read",
    r#"{"voice":"string","name?":"string","ends?":"[string] (two to four letters each)","folders?":"[string]","language?":"en|fr|de|it|es|pt|ja|ko|zh"}"#,
    r#"{"voice":"string","name":"string","ends":"[string]","folders":"[string]","language":"string","own":"boolean"}"#,
    r#"{"voice":"cortana","ends":["cor"],"language":"en"}"#,
);
const CAST_ADD: MethodDef = def(
    m::VOICE_CAST_ADD,
    "Make a voice of your own: a name, and then how its lines end or the folders they are in (voice.cast.set). Its id is made of the name",
    r#"{"name":"string","ends?":"[string]","folders?":"[string]","language?":"string"}"#,
    r#"{"voice":"string","name":"string","ends":"[string]","folders":"[string]","language":"string","own":"boolean"}"#,
    r#"{"name":"Lake guide","folders":["dialog\\levels\\test_level"]}"#,
);
const CAST_REMOVE: MethodDef = def(
    m::VOICE_CAST_REMOVE,
    "Take a voice of your own off the list. The lines it read, learnt and made stay in `dir`. The game's voices cannot be removed, nor one while a step of its set-up runs",
    r#"{"voice":"string"}"#,
    r#"{"removed":"boolean","dir":"string"}"#,
    r#"{"voice":"lake_guide"}"#,
);
const VIEW: MethodDef = def(
    m::VOICE_VIEW,
    "What the Voice screen shows: the voice, its Lines or its Set up, which lines are listed, the words looked for, the row that is picked and the draft that is open. What is given is changed first; `draft` 0 closes the draft",
    r#"{"voice?":"string","pane?":"lines|setup|teach","shown?":"all|real|made|to say|no words","find?":"string","all?":"boolean (list every row)","kind?":"real|made|draft (the row to pick, with `id`)","id?":"string or integer","draft?":"integer"}"#,
    r#"{"voice":"string|null","pane":"lines|setup|teach","shown":"string","find":"string","all":"boolean","picked":"{kind,id}|null","draft":"integer|null"}"#,
    r#"{"voice":"cortana","pane":"lines"}"#,
);

fn refused(why: impl Into<String>) -> RpcError {
    err(code::REFUSED, why.into())
}

/// The voice of the call, else the one the window shows.
fn voice(app: &App, p: &P) -> Result<String, RpcError> {
    let id = match p.opt_str("voice")? {
        Some(v) => v.to_owned(),
        None => app
            .voices
            .doc
            .clone()
            .ok_or_else(|| err(code::INVALID_PARAMS, "voice: whose (voice.state lists them)"))?,
    };
    if app.voice_name(&id).is_none() {
        return Err(err(code::INVALID_PARAMS, format!("voice: {id:?} is none (voice.state lists them)")));
    }
    Ok(id)
}

fn shown(p: &P) -> Result<Option<Shown>, RpcError> {
    p.opt_str("shown")?
        .map(|s| {
            Shown::parse(s).ok_or_else(|| {
                err(code::INVALID_PARAMS, format!("shown: all, real, made, to say or no words, not {s:?}"))
            })
        })
        .transpose()
}

/// `kind` and `id` as a row.
fn pick(p: &P) -> Result<Option<Pick>, RpcError> {
    let Some(kind) = p.opt_str("kind")? else { return Ok(None) };
    let number = || p.u64("id");
    Ok(Some(match kind {
        "real" => Pick::Real(p.str("id")?.replace('/', "\\")),
        "made" => Pick::Made(number()?),
        "draft" => Pick::Draft(number()?),
        other => return Err(err(code::INVALID_PARAMS, format!("kind: real, made or draft, not {other:?}"))),
    }))
}

fn strings(p: &P, k: &str) -> Result<Option<Vec<String>>, RpcError> {
    let Some(v) = p.get(k) else { return Ok(None) };
    v.as_array()
        .and_then(|a| a.iter().map(|s| s.as_str().map(str::to_owned)).collect())
        .map(Some)
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("{k}: expected a list of strings, not {v}")))
}

fn state(app: &mut App, p: &P) -> Reply {
    let level = app.voice_level().map().map(str::to_owned);
    if p.opt_str("voice")?.is_none() {
        let people = app.voice_people();
        let rows: Vec<Value> = people
            .iter()
            .map(|v| {
                let made = app.voice_made(&v.id).map_or(0, <[_]>::len);
                json!({"id": v.id, "name": v.name, "lines": app.voices.level.count(&v.id), "made": made, "own": v.own})
            })
            .collect();
        return Ok(json!({"level": level, "voices": rows}));
    }
    let id = voice(app, p)?;
    // Looked at again, not from what the window last saw.
    app.voice_look_again(&id);
    let (Some(setup), Some(facts)) = (app.voice_setup(&id), app.voice_facts(&id)) else {
        return Err(refused(format!("{id} does not read")));
    };
    let mut v = setup.json();
    v["cast"] = app.voice_cast_json(&id).map_err(voice_error)?;
    v["kept"] = json!({
        "lines": facts.summary.as_ref().map_or(0, |s| s.lines),
        "duration_ms": facts.all_ms,
        "bytes": facts.bytes(),
        "learnt": facts.standing.learnt,
        "dir": app.voice_dir(&id).display().to_string(),
    });
    v["made_by"] = json!(host_shell::words::fixed(app.voice_maker(crate::app::voice_takes::engine_of(&id)).name()));
    v["ready"] = json!(facts.standing.say.is_ok());
    v["why"] = json!(facts.standing.say.as_ref().err());
    Ok(json!({"level": level, "setup": v}))
}

fn read(app: &mut App, p: &P) -> Reply {
    let id = voice(app, p)?;
    let every = match p.opt_str("levels")? {
        None | Some("open") => false,
        Some("all") => true,
        Some(other) => return Err(err(code::INVALID_PARAMS, format!("levels: open or all, not {other:?}"))),
    };
    let job = app.voice_read(&id, every).map_err(voice_error)?;
    Ok(json!({"voice": id, "job": job}))
}

fn listen(app: &mut App, p: &P) -> Reply {
    let id = voice(app, p)?;
    let job = app.voice_listen(&id).map_err(voice_error)?;
    Ok(json!({"voice": id, "job": job}))
}

fn stop(app: &mut App, p: &P) -> Reply {
    let draft = p.opt_u64("draft")?;
    let what = p.opt_str("what")?.unwrap_or(if draft.is_some() { "takes" } else { "all" });
    if !["takes", "job", "sound", "all"].contains(&what) {
        return Err(err(code::INVALID_PARAMS, format!("what: takes, job, sound or all, not {what:?}")));
    }
    let on = |k: &str| what == "all" || what == k;
    let takes = if on("takes") { app.new_line_stop(draft) } else { 0 };
    let job = on("job") && app.voice_stop_job();
    let sound = on("sound") && app.sound_stop();
    Ok(json!({"takes": takes, "job": job, "sound": sound}))
}

fn lines(app: &mut App, p: &P) -> Reply {
    let id = voice(app, p)?;
    let shown = shown(p)?.unwrap_or_default();
    let find = p.opt_str("find")?.unwrap_or("").to_owned();
    let limit = p.opt_usize("limit")?.unwrap_or(200);
    if let Some(n) = p.opt_usize("measure")?.filter(|n| *n > 0) {
        app.voice_measure(&id, n);
    }
    let rows = app.voice_rows(&id, shown, &find).map_err(refused)?;
    let level = app.voice_level();
    Ok(json!({
        "voice": id,
        "level": level.map(),
        "total": rows.len(),
        "lines": rows.iter().take(limit).map(App::voice_row_json).collect::<Vec<_>>(),
        "why": level.why(),
    }))
}

fn line_play(app: &mut App, p: &P) -> Reply {
    let id = voice(app, p)?;
    let line = pick(p)?.ok_or_else(|| err(code::INVALID_PARAMS, "kind: real, made or draft"))?;
    app.voice_play(&id, &line).map_err(refused)?;
    Ok(json!({"playing": true}))
}

fn compare(app: &mut App, p: &P) -> Reply {
    let (draft, take) = (p.u64("draft")?, p.usize("take")?);
    let line = app.voice_compare(draft, take, p.opt_str("line")?).map_err(refused)?;
    Ok(json!({"draft": draft, "take": take, "line": line}))
}

fn made_open(app: &mut App, p: &P) -> Reply {
    let id = voice(app, p)?;
    let draft = app.made_open(&id, p.u64("id")?).map_err(voice_error)?;
    app.new_line_json(draft, 0).ok_or_else(|| refused("the line did not open"))
}

fn made_remove(app: &mut App, p: &P) -> Reply {
    let id = voice(app, p)?;
    app.made_remove(&id, p.u64("id")?).map_err(refused)?;
    Ok(json!({"removed": true}))
}

fn change(p: &P) -> Result<CastChange, RpcError> {
    Ok(CastChange {
        name: p.opt_str("name")?.map(str::to_owned),
        ends: strings(p, "ends")?,
        folders: strings(p, "folders")?,
        language: p.opt_str("language")?.map(str::to_owned),
    })
}

fn cast_set(app: &mut App, p: &P) -> Reply {
    let id = voice(app, p)?;
    app.voice_cast_set(&id, change(p)?).map_err(voice_error)?;
    app.voice_cast_json(&id).map_err(voice_error)
}

fn cast_add(app: &mut App, p: &P) -> Reply {
    let rest = CastChange { name: None, ..change(p)? };
    let id = app.voice_cast_add(p.str("name")?).map_err(voice_error)?;
    if let Err(e) = app.voice_cast_set(&id, rest) {
        // Nothing half made is left behind.
        app.voice_cast_remove(&id).map_err(voice_error)?;
        return Err(voice_error(e));
    }
    app.voice_cast_json(&id).map_err(voice_error)
}

fn cast_remove(app: &mut App, p: &P) -> Reply {
    let id = voice(app, p)?;
    let dir = app.voice_cast_remove(&id).map_err(voice_error)?;
    Ok(json!({"removed": true, "dir": dir.display().to_string()}))
}

fn view(app: &mut App, p: &P) -> Reply {
    // Everything is read before anything is changed.
    let id = p.opt_str("voice")?.map(|_| voice(app, p)).transpose()?;
    let pane = match p.opt_str("pane")? {
        None => None,
        Some("lines") => Some(Pane::Lines),
        Some("setup") => Some(Pane::Setup),
        Some("teach") => Some(Pane::Teach),
        Some(other) => return Err(err(code::INVALID_PARAMS, format!("pane: lines, setup or teach, not {other:?}"))),
    };
    let (shown, find, picked) = (shown(p)?, p.opt_str("find")?.map(str::to_owned), pick(p)?);
    let all = p.has("all").then(|| flag(p, "all", false)).transpose()?;
    let draft = p.opt_u64("draft")?;
    if let Some(n) = draft.filter(|n| *n != 0)
        && app.voices.new_lines.draft(n).is_none()
    {
        return Err(err(code::INVALID_PARAMS, format!("no new line {n}")));
    }
    if let Some(id) = &id {
        app.open_voice(id);
    }
    if let Some(pane) = pane {
        app.voices.pane = pane;
    }
    let v = &mut app.voices.view;
    v.shown = shown.unwrap_or(v.shown);
    v.all = all.unwrap_or(v.all);
    if let Some(find) = find {
        v.find = find;
    }
    if picked.is_some() {
        v.picked = picked;
    }
    match draft {
        Some(0) => app.voices.new_lines.open = None,
        Some(n) => app.voices.new_lines.open = Some(n),
        None => {}
    }
    let v = &app.voices.view;
    Ok(json!({
        "voice": app.voices.doc,
        "pane": match app.voices.pane {
            Pane::Lines => "lines",
            Pane::Setup => "setup",
            Pane::Teach => "teach",
        },
        "shown": v.shown.id(),
        "find": v.find,
        "all": v.all,
        "picked": v.picked.as_ref().map(|p| match p {
            Pick::Real(tag) => json!({"kind": "real", "id": tag}),
            Pick::Made(id) => json!({"kind": "made", "id": id}),
            Pick::Draft(id) => json!({"kind": "draft", "id": id}),
        }),
        "draft": app.voices.new_lines.open,
    }))
}

impl Provider for VoiceScreen {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            STATE, READ, LISTEN, STOP, LINES, LINE_PLAY, COMPARE, MADE_OPEN, MADE_REMOVE, CAST_SET, CAST_ADD,
            CAST_REMOVE, VIEW,
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::VOICE_STATE => state(app, &p),
            m::VOICE_READ => read(app, &p),
            m::VOICE_LISTEN => listen(app, &p),
            m::VOICE_STOP => stop(app, &p),
            m::VOICE_LINES => lines(app, &p),
            m::VOICE_LINE_PLAY => line_play(app, &p),
            m::VOICE_COMPARE => compare(app, &p),
            m::VOICE_MADE_OPEN => made_open(app, &p),
            m::VOICE_MADE_REMOVE => made_remove(app, &p),
            m::VOICE_CAST_SET => cast_set(app, &p),
            m::VOICE_CAST_ADD => cast_add(app, &p),
            m::VOICE_CAST_REMOVE => cast_remove(app, &p),
            m::VOICE_VIEW => view(app, &p),
            _ => return None,
        })
    }
}

/// For the table's examples: a draft of Cortana's with its take made (so a
/// line on her list), and a voice of the user's own.
#[cfg(test)]
pub(crate) fn test_voice(app: &mut App, own: bool) {
    super::voice_newline::test_draft(app, true);
    if own {
        app.voice_cast_add("Lake guide").expect("a voice");
    }
}

#[cfg(test)]
mod tests;
