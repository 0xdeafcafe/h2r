//! New lines as the agent API ([`super::Provider`], registered in
//! [`super::seams`]): `voice.newline.voices`, `.setup`, `.cancel`, `.start`, `.write`,
//! `.offer`, `.pick`, `.generate`, `.status`, `.play`, `.keep`, `.batch`
//! and `.discard`, over `app::new_line`, so the sound editor's **New
//! line** and the Chat run one path. docs/apps/studio/agent-api/agent-api-media.md,
//! "New lines"; docs/apps/studio/voice-cloning.md.

use std::time::Duration;

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::voice::{flag, voice_error};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::new_line::{self, TAKES};
use crate::voice::sidecar::Backend;

/// The provider.
#[derive(Default)]
pub struct VoiceNewLine;

/// The longest a `wait` blocks the call.
const WAIT: Duration = Duration::from_secs(600);

const DRAFT: &str = r#"{"draft":"integer","tag":"string|null","character":"string|null","voice":"{id,name,state,detail,minutes,tuned,dataset}|null","context":"string","text":"string","variants":"[string]","ask":"{state:sending|sent|failed,why?}|null","takes":"[{take,text,state:queued|running|done|failed,why?,reference,speed,file?,cached?,duration_ms?,levels?,verdict?,waveform?}]","busy":"boolean","kept":"[{take,tag,package,file,subtitle}]"}"#;

const VOICES: MethodDef = def(
    m::VOICE_NEWLINE_VOICES,
    "The characters that can say a new line, each with its state: `not trained` (no dataset, or a dataset with no fine-tune yet), `training` (its one-time setup runs: `detail` is the progress line, `Step 3 of 4: ...`) or `ready`; its minutes of speech and whether it is fine-tuned. With `tag` (a game sound), `suggested` is the voice that sound's path maps to. Reads the data root only",
    r#"{"tag?":"string (a snd! path)"}"#,
    r#"{"voices":"[{id,name,state,detail,minutes,tuned,dataset,setup?:{step,number,of,line,why?}}]","suggested":"string|null","backend":"string","model":"installed|missing"}"#,
    "{}",
);
const SETUP: MethodDef = def(
    m::VOICE_NEWLINE_SETUP,
    "The one-time setup of a voice, all on this Mac: build its dataset from the user's disc, write out the text of the clips the Whisper must hear, install the local model, fine-tune. One chain of jobs (each ends before the next starts); `voice.newline.voices` or `status` shows its line; with `wait` the call returns when it ends. A chain that did work ends with a first line said in the new voice (`sample`: another of its dataset lines, from the clone's reference clip); voice.newline.cancel stops it. A chain that failed starts again from the top (a built dataset is kept). A failed or cancelled chain gives `reached`, the step it stopped at. `train` false stops after the model is installed; `min_minutes` lowers the least speech a fine-tune needs (default 10). Needs a disc open (source.open) for the dataset. Disc audio, datasets and weights stay under <data root>/voices and the caches dir",
    r#"{"character":"string","train?":"boolean (default true)","min_minutes?":"number","backend?":"string (f5-mlx or qwen3-tts)","wait?":"boolean (default false)"}"#,
    r#"{"character":"string","setup":"{step:queued|dataset|transcribe|install|train|ready|failed|cancelled,number,of,line,why?,reached?,sample?:{text,state:queued|running|done|failed,why?,file?,duration_ms?}}","voice":"{id,name,state,detail,minutes,tuned,dataset}"}"#,
    r#"{"character":"cortana","train":false,"wait":true}"#,
);
const CANCEL: MethodDef = def(
    m::VOICE_NEWLINE_CANCEL,
    "Cancel a voice's running one-time setup: the dataset build stops before its next map, a transcription stops before its next batch of clips (the clips already written out are kept), a fine-tune at once (its sidecar is killed; no weights are written). An install of the shared local model is not stopped and runs to its end. The chain's step becomes `cancelled` with `reached`, the step it stopped at; voice.newline.setup starts it again",
    r#"{"character":"string"}"#,
    r#"{"character":"string","cancelled":"boolean (false: no setup of it was running)","setup":"{step,number,of,line,reached?}|null"}"#,
    r#"{"character":"cortana"}"#,
);
const START: MethodDef = def(
    m::VOICE_NEWLINE_START,
    "Start a new line: a draft. `tag` is the game sound it goes beside (the character defaults to the voice its path maps to, and the kept tag sits in its folder); `character` picks the voice; `context` is the scene (what the Chat writes the line for); `text` is the line when it is already written. Returns the draft",
    r#"{"tag?":"string (a snd! path)","character?":"string (an id of voice.newline.voices)","context?":"string","text?":"string"}"#,
    DRAFT,
    r#"{"character":"cortana","text":"Hold on, Chief."}"#,
);
const WRITE: MethodDef = def(
    m::VOICE_NEWLINE_WRITE,
    "Ask the Chat (the Rush session in ick's Console) to write in-character variants for the draft: it is sent the character's name, the scene `context` and the tag's path, never a dataset line or audio. The Chat answers with voice.newline.offer; `status` shows `ask`. REFUSED when the Chat has no session yet (View > Chat). An agent that is the Chat writes the lines itself and calls voice.newline.offer",
    r#"{"draft":"integer","context?":"string (the scene; required when the draft has none)","count?":"integer (1 to 12, default 5)"}"#,
    r#"{"draft":"integer","asked":"boolean","count":"integer","prompt":"string"}"#,
    r#"{"draft":1,"context":"The player enters the hangar."}"#,
);
const OFFER: MethodDef = def(
    m::VOICE_NEWLINE_OFFER,
    "Give the draft its variants (the Chat's answer to voice.newline.write, or lines an agent wrote): 1 to 12 lines of at most 500 characters. A draft with no text takes the first as its text",
    r#"{"draft":"integer","lines":"[string]"}"#,
    DRAFT,
    r#"{"draft":1,"lines":["Hangar's hot, Chief.","Contacts inbound."]}"#,
);
const PICK: MethodDef = def(
    m::VOICE_NEWLINE_PICK,
    "Make variant `variant` (1 based) the draft's text, or set `text` directly",
    r#"{"draft":"integer","variant?":"integer","text?":"string"}"#,
    DRAFT,
    r#"{"draft":1,"text":"Contacts inbound."}"#,
);
const GENERATE: MethodDef = def(
    m::VOICE_NEWLINE_GENERATE,
    "Make takes of the draft's text with the character's clone (3 by default, each from another reference line of the dataset at its own pace; cached like voice.clone.say, brought to the character's loudness, never played). They are said one per frame; with `wait` the call returns when all are done. The character needs its dataset (voice.newline.setup); the model installs on first use. A take that fails (the model out of memory, say) fails alone with why. `retake` asks one take again, not from the cache",
    r#"{"draft":"integer","text?":"string","takes?":"integer (1 to 3, default 3)","retake?":"integer (a take to ask again)","backend?":"string (f5-mlx or qwen3-tts)","wait?":"boolean (default false)"}"#,
    DRAFT,
    r#"{"draft":1,"takes":1,"wait":true}"#,
);
const STATUS: MethodDef = def(
    m::VOICE_NEWLINE_STATUS,
    "The drafts (or one), their takes and what was kept, and the setup chains. `waveform` n (1 to 2048) adds each done take's peak envelope as n [low, high] pairs from -1 to 1, to audition by eye. Nothing is asked of the model, unless `wait`: then the queued takes and the setups run to their end first (the window's frames do this one step at a time)",
    r#"{"draft?":"integer","waveform?":"integer","wait?":"boolean (default false)"}"#,
    r#"{"drafts":"[draft]","setups":"[{character,step,number,of,line,elapsed_ms,why?}]"}"#,
    r#"{"draft":1,"waveform":8,"wait":true}"#,
);
const PLAY: MethodDef = def(
    m::VOICE_NEWLINE_PLAY,
    "Play a done take through the Sound tool's output (the audition)",
    r#"{"draft":"integer","take":"integer (1 to 3)"}"#,
    r#"{"draft":"integer","take":"integer","playing":"boolean"}"#,
    r#"{"draft":1,"take":1}"#,
);
const KEEP: MethodDef = def(
    m::VOICE_NEWLINE_KEEP,
    "Keep a take: its WAV becomes a `sound` item of `package` (default the edit target; with none, Unsorted (`scratch`)) under a new tag beside the sound the draft started from (or sound\\dialog\\<character>), and the line's subtitle is written to the package's data item dialogue/new-lines.json (tag, character, text, subtitle). `tag` and `subtitle` override the defaults (the subtitle defaults to the text said). Keeping again with the same tag updates it. The package's build encodes the WAV as import.sound does",
    r#"{"draft":"integer","take":"integer (1 to 3)","subtitle?":"string","tag?":"string (a snd! path)","package?":"string"}"#,
    r#"{"draft":"integer","take":"integer","tag":"string","package":"string","file":"string","subtitle":"string"}"#,
    r#"{"draft":1,"take":1}"#,
);
const BATCH: MethodDef = def(
    m::VOICE_NEWLINE_BATCH,
    "Many new lines at once: a draft with takes for each line. Lines come from `lines` (one per line of the text), `csv` (text, `text,tag` or `character,text[,tag]`; a header row and quoted fields allowed) or `file` (a CSV or text file of at most 1 MB). `character` is the voice of rows that name none. Everything is read before a draft is made. Takes are said one per frame; with `wait` the call returns when every take is done. Keep each with voice.newline.keep",
    r#"{"character?":"string","lines?":"string","csv?":"string","file?":"string","tag?":"string (beside this sound, for every row without its own)","context?":"string","takes?":"integer (1 to 3, default 3)","backend?":"string","wait?":"boolean (default false)"}"#,
    r#"{"drafts":"[draft]","failed":"[{line,why}]"}"#,
    r#"{"character":"cortana","lines":"Hold on, Chief.","takes":1,"wait":true}"#,
);
const DISCARD: MethodDef = def(
    m::VOICE_NEWLINE_DISCARD,
    "Drop a draft and its takes (the files stay in the cache; a kept line stays in its package)",
    r#"{"draft":"integer"}"#,
    r#"{"removed":"boolean"}"#,
    r#"{"draft":1}"#,
);

fn draft_id(p: &P) -> Result<u64, RpcError> {
    p.opt_u64("draft")?
        .ok_or_else(|| err(code::INVALID_PARAMS, "draft: the draft's id (voice.newline.start)"))
}

fn backend(app: &mut App, p: &P) -> Result<(), RpcError> {
    if let Some(b) = p.opt_str("backend")? {
        app.voices.clone.backend = Backend::parse(b).map_err(voice_error)?;
    }
    Ok(())
}

fn draft(app: &App, id: u64, wave: usize) -> Reply {
    app.new_line_json(id, wave)
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("no new line {id}")))
}

fn voice_json(app: &App, id: &str) -> Value {
    let Some(v) = app.new_line_voice(id) else {
        return Value::Null;
    };
    let mut j = json!({
        "id": v.id, "name": v.name, "state": v.state, "detail": v.detail,
        "minutes": v.minutes, "tuned": v.tuned, "dataset": v.dataset,
    });
    if let Some(s) = app.new_line_setups_json().into_iter().find(|s| s["character"] == id) {
        j["setup"] = s;
    }
    j
}

fn voices(app: &mut App, p: &P) -> Reply {
    let b = app.voices.backend();
    let suggested = p
        .opt_str("tag")?
        .and_then(crate::app::links::voice_of)
        .map(str::to_owned);
    Ok(json!({
        "voices": app.new_line_voices().iter().map(|v| voice_json(app, v.id)).collect::<Vec<_>>(),
        "suggested": suggested,
        "backend": b.id(),
        "model": if app.voices.launcher_installed() { "installed" } else { "missing" },
    }))
}

fn setup(app: &mut App, p: &P) -> Reply {
    backend(app, p)?;
    let c = p.str("character")?.to_owned();
    let train = flag(p, "train", true)?;
    let min = match p.get("min_minutes") {
        None => None,
        Some(v) => Some(v.as_f64().filter(|f| f.is_finite() && *f >= 0.0).ok_or_else(|| {
            err(code::INVALID_PARAMS, format!("min_minutes: a number of 0 or more, not {v}"))
        })?),
    };
    app.new_line_setup(&c, train, min).map_err(voice_error)?;
    if flag(p, "wait", false)? {
        app.new_line_run(WAIT);
    }
    let s = app
        .new_line_setups_json()
        .into_iter()
        .find(|s| s["character"] == c)
        .unwrap_or(Value::Null);
    Ok(json!({"character": c, "setup": s, "voice": voice_json(app, &c)}))
}

fn cancel(app: &mut App, p: &P) -> Reply {
    let c = p.str("character")?.to_owned();
    let cancelled = app.new_line_cancel(&c);
    let s = app
        .new_line_setups_json()
        .into_iter()
        .find(|s| s["character"] == c)
        .unwrap_or(Value::Null);
    Ok(json!({"character": c, "cancelled": cancelled, "setup": s}))
}

fn start(app: &mut App, p: &P) -> Reply {
    let id = app
        .new_line_start(
            p.opt_str("tag")?,
            p.opt_str("character")?,
            p.opt_str("context")?.unwrap_or(""),
            p.opt_str("text")?.unwrap_or(""),
        )
        .map_err(voice_error)?;
    draft(app, id, 0)
}

fn write(app: &mut App, p: &P) -> Reply {
    let id = draft_id(p)?;
    let count = p.opt_usize("count")?.unwrap_or(5);
    if !(1..=new_line::MAX_VARIANTS).contains(&count) {
        return Err(err(code::INVALID_PARAMS, "count: 1 to 12"));
    }
    let prompt = app
        .new_line_write(id, count, p.opt_str("context")?)
        .map_err(voice_error)?;
    Ok(json!({"draft": id, "asked": true, "count": count, "prompt": prompt}))
}

fn strings(p: &P, k: &str) -> Result<Vec<String>, RpcError> {
    let v = p
        .get(k)
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("{k}: a list of lines")))?;
    v.as_array()
        .and_then(|a| a.iter().map(|s| s.as_str().map(str::to_owned)).collect())
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("{k}: expected a list of strings, not {v}")))
}

fn offer(app: &mut App, p: &P) -> Reply {
    let id = draft_id(p)?;
    app.new_line_offer(id, &strings(p, "lines")?).map_err(voice_error)?;
    draft(app, id, 0)
}

fn pick(app: &mut App, p: &P) -> Reply {
    let id = draft_id(p)?;
    match (p.opt_usize("variant")?, p.opt_str("text")?) {
        (Some(n), _) => drop(app.new_line_pick(id, n).map_err(voice_error)?),
        (None, Some(t)) => {
            app.voices
                .new_lines
                .draft_mut(id)
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("no new line {id}")))?
                .text = t.trim().to_owned();
        }
        (None, None) => return Err(err(code::INVALID_PARAMS, "variant or text")),
    }
    draft(app, id, 0)
}

fn generate(app: &mut App, p: &P) -> Reply {
    backend(app, p)?;
    let id = draft_id(p)?;
    if let Some(n) = p.opt_usize("retake")? {
        app.new_line_retake(id, n).map_err(voice_error)?;
    } else {
        let takes = p.opt_usize("takes")?.unwrap_or(TAKES);
        if !(1..=TAKES).contains(&takes) {
            return Err(err(code::INVALID_PARAMS, "takes: 1 to 3"));
        }
        app.new_line_generate(id, p.opt_str("text")?, takes).map_err(voice_error)?;
    }
    if flag(p, "wait", false)? {
        app.new_line_run(WAIT);
    }
    draft(app, id, 0)
}

fn status(app: &mut App, p: &P) -> Reply {
    if flag(p, "wait", false)? {
        app.new_line_run(WAIT);
    }
    let wave = p.opt_usize("waveform")?.unwrap_or(0);
    if wave > 2048 {
        return Err(err(code::INVALID_PARAMS, "waveform: 1 to 2048"));
    }
    let ids: Vec<u64> = match p.opt_u64("draft")? {
        Some(id) => vec![id],
        None => app.voices.new_lines.drafts.iter().map(|d| d.id).collect(),
    };
    let drafts = ids.iter().map(|id| draft(app, *id, wave)).collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"drafts": drafts, "setups": app.new_line_setups_json()}))
}

fn take_of(p: &P) -> Result<usize, RpcError> {
    p.opt_usize("take")?
        .ok_or_else(|| err(code::INVALID_PARAMS, "take: 1 to 3"))
}

fn play(app: &mut App, p: &P) -> Reply {
    let (id, n) = (draft_id(p)?, take_of(p)?);
    app.new_line_play(id, n).map_err(|e| err(code::REFUSED, e))?;
    Ok(json!({"draft": id, "take": n, "playing": true}))
}

fn keep(app: &mut App, p: &P) -> Reply {
    let (id, n) = (draft_id(p)?, take_of(p)?);
    // With no package, Unsorted (`scratch`), as the batch save goes.
    let package = super::packages::save_target(app, p.opt_str("package")?)?;
    let k = app
        .new_line_keep(id, n, p.opt_str("subtitle")?, p.opt_str("tag")?, Some(&package))
        .map_err(|e| err(code::REFUSED, e))?;
    Ok(json!({
        "draft": id, "take": k.take, "tag": k.tag, "package": k.package,
        "file": k.file, "subtitle": k.subtitle,
    }))
}

fn batch(app: &mut App, p: &P) -> Reply {
    backend(app, p)?;
    let default = p.opt_str("character")?.map(str::to_owned);
    let tag = p.opt_str("tag")?.map(str::to_owned);
    let context = p.opt_str("context")?.unwrap_or("").to_owned();
    let takes = p.opt_usize("takes")?.unwrap_or(TAKES);
    if !(1..=TAKES).contains(&takes) {
        return Err(err(code::INVALID_PARAMS, "takes: 1 to 3"));
    }
    let mut rows: Vec<(Option<String>, String, Option<String>)> = Vec::new();
    if let Some(t) = p.opt_str("lines")? {
        rows.extend(
            t.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(|l| (None, l.to_owned(), None)),
        );
    }
    if let Some(c) = p.opt_str("csv")? {
        rows.extend(new_line::parse_csv(c).map_err(|e| err(code::INVALID_PARAMS, format!("csv: {e}")))?);
    }
    if let Some(f) = p.opt_str("file")? {
        let io = |e: std::io::Error| err(code::FAILED, format!("{f}: {e}"));
        if std::fs::metadata(f).map_err(io)?.len() > 1 << 20 {
            return Err(err(code::INVALID_PARAMS, format!("{f}: a file of at most 1 MB")));
        }
        let text = std::fs::read_to_string(f).map_err(io)?;
        rows.extend(new_line::parse_csv(&text).map_err(|e| err(code::INVALID_PARAMS, format!("{f}: {e}")))?);
    }
    if rows.is_empty() {
        return Err(err(code::INVALID_PARAMS, "lines, csv or file: at least one line"));
    }
    // Everything is read before a draft is made.
    for (i, (c, t, _)) in rows.iter().enumerate() {
        if c.is_none() && default.is_none() {
            return Err(err(code::INVALID_PARAMS, format!("line {}: no character (pass `character`)", i + 1)));
        }
        if t.chars().count() > new_line::MAX_TEXT {
            return Err(err(code::INVALID_PARAMS, format!("line {}: over {} characters", i + 1, new_line::MAX_TEXT)));
        }
    }
    if let Some(c) = &default {
        crate::voice::dataset::check_id(c).map_err(voice_error)?;
    }
    let mut ids = Vec::new();
    let mut failed = Vec::new();
    for (i, (c, t, row_tag)) in rows.iter().enumerate() {
        let id = app
            .new_line_start(
                row_tag.as_deref().or(tag.as_deref()),
                c.as_deref().or(default.as_deref()),
                &context,
                t,
            )
            .map_err(voice_error)?;
        match app.new_line_generate(id, None, takes) {
            Ok(_) => ids.push(id),
            Err(e) => {
                app.new_line_remove(id);
                failed.push(json!({"line": i + 1, "why": e.to_string()}));
            }
        }
    }
    if flag(p, "wait", false)? {
        app.new_line_run(WAIT);
    }
    let drafts = ids.iter().map(|id| draft(app, *id, 0)).collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"drafts": drafts, "failed": failed}))
}

fn discard(app: &mut App, p: &P) -> Reply {
    let id = draft_id(p)?;
    let had = app.voices.new_lines.draft(id).is_some();
    app.new_line_remove(id);
    Ok(json!({"removed": had}))
}

impl Provider for VoiceNewLine {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            VOICES, SETUP, CANCEL, START, WRITE, OFFER, PICK, GENERATE, STATUS, PLAY, KEEP, BATCH, DISCARD,
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::VOICE_NEWLINE_VOICES => voices(app, &p),
            m::VOICE_NEWLINE_SETUP => setup(app, &p),
            m::VOICE_NEWLINE_CANCEL => cancel(app, &p),
            m::VOICE_NEWLINE_START => start(app, &p),
            m::VOICE_NEWLINE_WRITE => write(app, &p),
            m::VOICE_NEWLINE_OFFER => offer(app, &p),
            m::VOICE_NEWLINE_PICK => pick(app, &p),
            m::VOICE_NEWLINE_GENERATE => generate(app, &p),
            m::VOICE_NEWLINE_STATUS => status(app, &p),
            m::VOICE_NEWLINE_PLAY => play(app, &p),
            m::VOICE_NEWLINE_KEEP => keep(app, &p),
            m::VOICE_NEWLINE_BATCH => batch(app, &p),
            m::VOICE_NEWLINE_DISCARD => discard(app, &p),
            _ => return None,
        })
    }
}

/// For the table's examples: the fake sidecar with Cortana's dataset
/// built, a Chat that takes any message, a draft 1 of hers, and with
/// `takes` its takes made and a package to keep them in.
#[cfg(test)]
pub(crate) fn test_draft(app: &mut App, takes: bool) {
    struct Null;
    impl crate::app::new_line::ChatSend for Null {
        fn send(&self, _: &str, _: &str) -> Result<(), String> {
            Ok(())
        }
    }
    super::voice_clone::test_setup(app, true, true);
    app.voices.new_lines.set_sender(std::sync::Arc::new(Null));
    app.set_chat_session(Some("0123abcd-0123-4abc-8abc-0123456789ab".into()));
    let id = app
        .new_line_start(None, Some("cortana"), "The hangar.", "Hold on, Chief.")
        .expect("a draft");
    assert_eq!(id, 1);
    if takes {
        app.new_line_generate(id, None, 1).expect("takes");
        app.new_line_run(Duration::from_secs(10));
        app.dispatch(crate::app::Action::ChooseEditTarget(crate::app::EditChoice::New(
            "Example".into(),
        )));
    }
}

#[cfg(test)]
mod tests;
