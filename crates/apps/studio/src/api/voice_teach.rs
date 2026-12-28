//! Teaching a voice as the agent API ([`super::Provider`], registered in
//! [`super::seams`]): what it learns from and where it is (`voice.teach.*`),
//! and what it sounded like along the way (`voice.samples`).
//! docs/apps/studio/design/voice-teach.md.

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::voice::{flag, voice_error};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::voice_teach::{Board, Change, How};

/// The provider.
#[derive(Default)]
pub struct VoiceTeach;

const BOARD: &str = r#"{"voice":"string","state":"no model|choosing|learning|stopped|done","step":"integer","steps":"integer","progress":"{stage,done,total}|null","saying":"{line,of}|null","left":"string|null","failed":"string|null","off":"string|null","ready":"{lines,of,ms,needs_ms,listened}","say":"[string, 3]","asked":"{steps,every}","kept":"[{id,step,lines,ms,began,bytes,in_use}]","model":"{name,bytes,terms,here}","lines?":"[{id,name,words,ms,on,why}]"}"#;

const STATE: MethodDef = def(
    m::VOICE_TEACH_STATE,
    "What a voice is taught with and where that is: how many of its lines are ticked and how long they are against how long they have to be, the three lines it says each time, how far it is and how long it has left by its own speed, why it cannot start (`off`), and what was kept of it on this computer. `lines` lists its lines too, each with why it is left out. The sounds are listened to on a thread: `ready.listened` is how many were",
    r#"{"voice?":"string","lines?":"boolean (default false)"}"#,
    BOARD,
    r#"{"voice":"cortana","lines":true}"#,
);
const SET: MethodDef = def(
    m::VOICE_TEACH_SET,
    "Change what a voice is taught with, one step of Undo each: tick a line or leave it out, one of the three lines it says each time, how many steps it learns and how often it is heard. 0 steps, or 0 for `every`, is as many as fit the lines",
    r#"{"voice?":"string","line?":"string (an id of voice.teach.state's lines)","on?":"boolean (with line)","say?":"{n:integer (1 to 3),words:string}","steps?":"integer (50 to 5000, or 0)","every?":"integer (50 to 1000, or 0)"}"#,
    BOARD,
    r#"{"voice":"cortana","say":{"n":1,"words":"Hold on, Chief."},"steps":400}"#,
);
const FETCH: MethodDef = def(
    m::VOICE_TEACH_FETCH,
    "Fetch the voice every other starts from: F5, 701 MB, once, not for commercial use (CC BY-NC 4.0). A background job that voice.teach.stop stops and that goes on from there. `job` is null when it is here",
    r#"{"voice?":"string"}"#,
    r#"{"voice":"string","job":"integer|null"}"#,
    r#"{"voice":"cortana"}"#,
);
const START: MethodDef = def(
    m::VOICE_TEACH_START,
    "Teach a voice from its ticked lines, on this computer, as a background job after everything else it does. It says the same three lines before it begins and every few hundred steps (voice.samples). One that was stopped goes on from there; `again` starts over, and what was not kept goes. Nothing says new lines with it until voice.teach.keep. Refused with too little speech, without the voice it starts from, and while another job runs",
    r#"{"voice?":"string","again?":"boolean (default false)"}"#,
    r#"{"job":"integer","state":"running","character":"string","backend":"string","lines":"integer","minutes":"number","goes_on_from":"integer|null"}"#,
    r#"{"voice":"cortana"}"#,
);
const STOP: MethodDef = def(
    m::VOICE_TEACH_STOP,
    "Stop the learning of a voice, or what is fetched for it. What it learnt stays, and voice.teach.start goes on from there",
    r#"{"voice?":"string"}"#,
    r#"{"voice":"string","stopped":"boolean"}"#,
    r#"{"voice":"cortana"}"#,
);
const KEEP: MethodDef = def(
    m::VOICE_TEACH_KEEP,
    "Use this voice: keep what it had learnt by `step` (the newest point when not given), and say its new lines with it. `kept` says them with one that was kept before. It stays on this computer: no package, upload or publish takes it. The lines it says may go in a package",
    r#"{"voice?":"string","step?":"integer (a step of voice.samples)","kept?":"string (an id of voice.teach.state's kept)"}"#,
    BOARD,
    r#"{"voice":"cortana"}"#,
);
const REMOVE: MethodDef = def(
    m::VOICE_TEACH_REMOVE,
    "Remove one that was kept from this computer. When it is the one in use, the voice copies its lines again as before it was taught",
    r#"{"voice?":"string","kept":"string (an id of voice.teach.state's kept)"}"#,
    BOARD,
    r#"{"voice":"cortana","kept":"1766700000-00600"}"#,
);
const SAMPLES: MethodDef = def(
    m::VOICE_SAMPLES,
    "What a voice sounded like along its learning: the same three lines before it began (step 0) and after every few hundred steps, each a file, with the real line they copy. `can_keep` is false for step 0, where nothing is learnt",
    r#"{"voice?":"string"}"#,
    r#"{"voice":"string","say":"[string]","real":"{id,name,words,ms,path}|null","points":"[{step,can_keep,takes:[{path,ms}|null]}]"}"#,
    r#"{"voice":"cortana"}"#,
);
const PLAY: MethodDef = def(
    m::VOICE_SAMPLES_PLAY,
    "Play one of the three lines as it was said after `step`, with the real line before it when `real`; or play one of the lines the voice learns from",
    r#"{"voice?":"string","step?":"integer","n?":"integer (1 to 3, default 1)","real?":"boolean (default true)","line?":"string (an id of voice.teach.state's lines)"}"#,
    r#"{"playing":"boolean"}"#,
    r#"{"voice":"cortana","step":0,"n":1}"#,
);

fn refused(why: impl Into<String>) -> RpcError {
    err(code::REFUSED, why.into())
}

/// The voice of the call, else the one the window shows, as it stands.
fn board(app: &mut App, p: &P) -> Result<Board, RpcError> {
    let id = match p.opt_str("voice")? {
        Some(v) => v.to_owned(),
        None => app.voices.doc.clone().ok_or_else(|| err(code::INVALID_PARAMS, "voice: whose (voice.state lists them)"))?,
    };
    if app.voice_name(&id).is_none() {
        return Err(err(code::INVALID_PARAMS, format!("voice: {id:?} is none (voice.state lists them)")));
    }
    app.voice_board(&id).ok_or_else(|| refused(format!("{id} is not taught: another service says its lines")))
}

/// The voice `id` as it stands after a change.
fn after(app: &mut App, id: &str) -> Reply {
    app.voice_board(id).map(|b| b.json()).ok_or_else(|| refused(format!("{id} does not read")))
}

fn state(app: &mut App, p: &P) -> Reply {
    let lines = flag(p, "lines", false)?;
    let b = board(app, p)?;
    let mut v = b.json();
    if lines {
        v["lines"] = json!(b.lines_json());
    }
    Ok(v)
}

fn set(app: &mut App, p: &P) -> Reply {
    // Everything is read before anything is changed.
    let id = board(app, p)?.voice;
    let mut changes = Vec::new();
    if let Some(line) = p.opt_str("line")? {
        changes.push(Change::Tick(line.to_owned(), flag(p, "on", true)?));
    }
    if let Some(say) = p.get("say") {
        let (Some(n @ 1..=3), Some(words)) = (say["n"].as_u64(), say["words"].as_str()) else {
            return Err(err(code::INVALID_PARAMS, "say: {n: 1 to 3, words}"));
        };
        changes.push(Change::Say(n as usize - 1, words.to_owned()));
    }
    let some = |n: u64| (n > 0).then_some(n);
    changes.extend(p.opt_u64("steps")?.map(|n| Change::Steps(some(n))));
    changes.extend(p.opt_u64("every")?.map(|n| Change::Every(some(n))));
    if changes.is_empty() {
        return Err(err(code::INVALID_PARAMS, "line, say, steps or every: what to change"));
    }
    for change in changes {
        app.voice_teach_set(&id, change).map_err(voice_error)?;
    }
    after(app, &id)
}

fn fetch(app: &mut App, p: &P) -> Reply {
    let id = board(app, p)?.voice;
    let job = app.voice_teach_fetch(&id).map_err(voice_error)?;
    Ok(json!({"voice": id, "job": job}))
}

fn start(app: &mut App, p: &P) -> Reply {
    let again = flag(p, "again", false)?;
    let id = board(app, p)?.voice;
    app.voice_teach_start(&id, How { again, ..How::default() }).map_err(voice_error)
}

fn stop(app: &mut App, p: &P) -> Reply {
    let id = board(app, p)?.voice;
    let stopped = app.voice_teach_stop(&id);
    Ok(json!({"voice": id, "stopped": stopped}))
}

fn keep(app: &mut App, p: &P) -> Reply {
    let (step, kept) = (p.opt_u64("step")?, p.opt_str("kept")?);
    let b = board(app, p)?;
    match (step.or_else(|| b.newest()), kept) {
        (_, Some(id)) => app.voice_teach_use(&b.voice, id).map_err(voice_error)?,
        (Some(step), None) => app.voice_teach_keep(&b.voice, step).map_err(voice_error)?,
        (None, None) => return Err(refused(format!("{} has learnt nothing yet: voice.teach.start teaches it", b.voice))),
    };
    after(app, &b.voice)
}

fn remove(app: &mut App, p: &P) -> Reply {
    let kept = p.str("kept")?.to_owned();
    let id = board(app, p)?.voice;
    app.voice_teach_remove(&id, &kept).map_err(voice_error)?;
    after(app, &id)
}

fn samples(app: &mut App, p: &P) -> Reply {
    let b = board(app, p)?;
    Ok(json!({
        "voice": b.voice,
        "say": b.run.as_ref().map(|r| r.ask.say.clone()).unwrap_or_default(),
        "real": b.real.map(|l| json!({"id": l.id, "name": l.name, "words": l.words, "ms": l.ms, "path": l.path.display().to_string()})),
        "points": b.stops.iter().map(|s| json!({
            "step": s.step,
            "can_keep": s.learnt,
            "takes": s.takes.iter().map(|t| t.as_ref().map(|t| json!({"path": t.path.display().to_string(), "ms": t.ms}))).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    }))
}

fn play(app: &mut App, p: &P) -> Reply {
    let (step, line) = (p.opt_u64("step")?, p.opt_str("line")?);
    let (n, real) = (p.opt_u64("n")?.unwrap_or(1), flag(p, "real", true)?);
    let id = board(app, p)?.voice;
    match (step, line) {
        (_, Some(line)) => app.voice_taught_play(&id, line),
        (Some(step), None) => {
            let n = n.checked_sub(1).ok_or_else(|| err(code::INVALID_PARAMS, "n: 1 to 3"))?;
            app.voice_sample_play(&id, step, n as usize, real)
        }
        (None, None) => return Err(err(code::INVALID_PARAMS, "step: which point, or line: which line it learns from")),
    }
    .map_err(refused)?;
    Ok(json!({"playing": true}))
}

impl Provider for VoiceTeach {
    fn methods(&self) -> Vec<MethodDef> {
        vec![STATE, SET, FETCH, START, STOP, KEEP, REMOVE, SAMPLES, PLAY]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::VOICE_TEACH_STATE => state(app, &p),
            m::VOICE_TEACH_SET => set(app, &p),
            m::VOICE_TEACH_FETCH => fetch(app, &p),
            m::VOICE_TEACH_START => start(app, &p),
            m::VOICE_TEACH_STOP => stop(app, &p),
            m::VOICE_TEACH_KEEP => keep(app, &p),
            m::VOICE_TEACH_REMOVE => remove(app, &p),
            m::VOICE_SAMPLES => samples(app, &p),
            m::VOICE_SAMPLES_PLAY => play(app, &p),
            _ => return None,
        })
    }
}

/// For the table's examples: Cortana's lines read, and taught to the end by
/// the fake when `taught`, with the one point kept under the example's id.
#[cfg(test)]
pub(crate) fn test_taught(app: &mut App, taught: bool) {
    use voice_teach::{Ask, run};
    super::voice_clone::test_setup(app, true, true);
    let model = app.voice_dir("cortana").join("model");
    if !taught {
        return;
    }
    let ask = Ask { steps: 600, every: 600, lines: 2, ms: 10_500, say: voice_teach::SAY.map(str::to_owned).to_vec(), began: 1_766_700_000 };
    run::begin(&model, &ask).expect("a record");
    let tone = crate::voice::audio::write_wav(&crate::voice::fake::clone_signal(), 24_000);
    for step in [0, 600] {
        let dir = model.join(run::OUT).join("points").join(format!("{step:05}"));
        std::fs::create_dir_all(&dir).expect("a folder");
        for n in 1..=3 {
            std::fs::write(dir.join(format!("{n:02}.wav")), &tone).expect("a take");
        }
        if step > 0 {
            std::fs::write(dir.join(run::ADAPTER), b"learnt").expect("weights");
        }
    }
    std::fs::write(model.join(run::OUT).join(run::ADAPTER), b"learnt").expect("weights");
    app.voice_teach_keep("cortana", 600).expect("kept");
}

/// The same for one that was stopped, which goes on however little it has.
#[cfg(test)]
pub(crate) fn test_stopped(app: &mut App) {
    use crate::voice::dataset;
    test_taught(app, true);
    let dir = app.voice_dir("cortana");
    let model = dir.join("model");
    std::fs::rename(model.join("run"), model.join("run.part")).expect("a teaching that is not done");
    let mut lines = dataset::read_manifest(&dir.join(dataset::MANIFEST)).expect("lines");
    lines.retain(dataset::Line::usable);
    dataset::write_manifest(&model.join("train.jsonl"), &lines).expect("a manifest");
}

#[cfg(test)]
mod tests;
