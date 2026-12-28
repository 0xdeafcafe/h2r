//! `game.preview`, `game.audio` and `game.result`: content put into the
//! paired game and read back from it (docs/apps/studio/agent-api/agent-api.md, "Previewing
//! content in the paired game").
//!
//! A preview is a job. `game.preview` and `game.audio` check their params,
//! start the job and answer with its id at once; `game.result` reads it.
//! A job first lets the document's pending edits reach the game through
//! the pairing's own edit path (`mirror.apply send`, [`crate::play::Apply`]):
//! the window sends them between frames, so the job waits on the
//! [`crate::play::pair::Bridge`]'s pending rows, polled when `game.result`
//! is asked. Then a thread of its own ([`run`]) opens a second connection
//! to the paired game's agent socket and makes the game calls in order:
//! `sim.give`, `sim.spawn`, `cheat.set`, `session.wait`, the reads and
//! `render.capture` (docs/extensions/agent/agent-api.md). The window never waits on
//! the game.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use agent_proto::{Endpoint, RpcError};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::bench_stage::{Need, StageView};
use crate::app::xbox::PlayAs;
use crate::app::{preview_switch::Route, rules_edit::reload_params};
use crate::play::pair::Request;

mod run;

#[cfg(all(test, unix))]
mod tests;

pub use run::{Capture, Task};

/// How long pending edits may take to reach the game.
const SEND_WAIT: Duration = Duration::from_secs(15);
/// Jobs kept for `game.result`.
const KEEP: usize = 8;

/// The preview provider: its jobs, newest last.
#[derive(Default)]
pub struct Preview {
    jobs: Vec<Job>,
    next: u64,
}

struct Job {
    id: u64,
    what: &'static str,
    target: Option<String>,
    started: Instant,
    /// The calls made so far, as `run` makes them.
    steps: Arc<Mutex<Vec<String>>>,
    edits: Value,
    state: State,
}

enum State {
    /// Waiting for the document's pending edits to reach the game.
    Sending { plan: run::Plan, deadline: Instant, stamp: crate::play::session::Stamp },
    Running { rx: mpsc::Receiver<Value> },
    Done(Value),
}

const RESULT_SHAPE: &str = r#"{"id":"integer","what":"weapon|object|animation|ui|hud|backdrop|sound|audio","target":"string|null","state":"sending|running|done|failed","why?":"string","elapsed_ms":"integer","steps":"[string]","edits":"{pending,sent,left}","applied?":"object","reads?":"object","capture?":"{path,method,tick,present,width,height,mean_luma,dark_share,black}|null","audio?":"object","editor?":"object","warnings?":"[string]"}"#;

const METHODS: &[MethodDef] = &[
    def(
        m::GAME_PREVIEW,
        "Preview the front document (or doc) in game. A variant boots ick's own game with its current record; a script reloads into ick's own game, starting it if needed. With what, run an explicit paired preview: give a weapon, spawn an object, play an animation, check the menu or HUD, capture a HUD-free backdrop of the target map, or play and sample a sound. Paired jobs answer with a game.result job id. A backdrop skips pending edits and only uses a fresh render. Other previews send pending edits by default. With as, the open level plays as this game has it, or as the original Xbox does: its exported file is made and played with what is ours switched off, by our build of the original's code and not the console itself, until as is this. screen is that picture at 640 by 480",
        r#"{"doc?":"string (tab id, without what)","what?":"weapon|object|animation|ui|hud|backdrop|sound","target?":"string","animation?":"string","player?":"integer","seconds?":"number","pos?":"[x,y,z]","distance?":"number","keep?":"boolean","ticks?":"integer","view?":"render|screen","out?":"string","edits?":"send|skip","as?":"this|xbox (without doc and what)","screen?":"boolean (640 by 480, 4:3)"}"#,
        r#"{"id?":"integer","state?":"sending|running","requested?":"boolean","as?":"this|xbox","screen?":"boolean"}"#,
        r#"{"what":"weapon","target":"objects\\weapons\\rifle\\battle_rifle\\battle_rifle"}"#,
    ),
    def(
        m::GAME_AUDIO,
        "Sample the paired game's mixer voices (audio.voices) for some seconds, after an optional game call that makes the sound: each voice's peak applied gain, the loudest, and the looping sounds playing. Answers with a job id at once; game.result has the outcome",
        r#"{"seconds?":"number","every_ms?":"integer","call?":{"method":"string","params?":"any"}}"#,
        r#"{"id":"integer","state":"running"}"#,
        r#"{"seconds":3,"call":{"method":"pogo.test","params":{"trick":"backflip"}}}"#,
    ),
    def(
        m::BENCH_STAGE,
        "The Bench stage's Draft, Game and Diff switch (docs/apps/studio/benches.md, B1). `draft` needs no game. `game` and `diff` need `preview`, the game.preview params of the bench's content, and share one capture of it: the first press for a preview starts one game.preview job (`started`), a press while it runs or after it is done starts none, and a press for other `preview` params starts one again. `diff` with `draft` (a PNG path) also compares the Draft with the capture as bench.compare does (`compare` params: `out`, `noise`, `parts`) and answers its result as `diff`. `tool` draws that tool's Draft from its open document, edits not yet saved included, and answers its PNG as `draft`; with `diff` and no `draft` that PNG is the Draft compared. A refused preview (no game paired) leaves nothing started; the next press asks again",
        r#"{"view":"draft|game|diff","preview?":"object (the game.preview params; needed for game and diff)","tool?":"vr_grip (the tool whose Draft is drawn now, with no game: a PNG under the output directory's bench/)","doc?":"string (the tool's open tab; default the first open)","out?":"string (the Draft's PNG path)","map?":"string","pogo?":"boolean","scene?":"first_person|third_person","variant?":"string","character?":"integer","biped?":"string","hands?":"boolean","size?":"[w,h] (each view)","draft?":"string (PNG path; diff compares it with the capture)","compare?":"{out?,noise?,parts?} (bench.compare's)"}"#,
        r#"{"view":"draft|game|diff","started":"boolean","draft?":"{path,width,height,covered,tool,asset} (the tool's Draft)","job?":"integer","state?":"sending|running|done|failed","capture?":"string|null","why?":"string","diff?":"object (bench.compare's answer)"}"#,
        r#"{"view":"diff","preview":{"what":"hud","target":"pogo"},"draft":"$OUT/draft.png"}"#,
    ),
    def(
        m::GAME_RESULT,
        "A game.preview or game.audio job: its state, the calls made so far and, once done, the game's answers, the capture and its brightness, and warnings",
        r#"{"id?":"integer"}"#,
        RESULT_SHAPE,
        "null",
    ),
];

impl Provider for Preview {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::GAME_PREVIEW if p.has("as") || p.has("screen") => play_as(app, &p),
            m::GAME_PREVIEW if !p.has("what") => self.document(app, &p),
            m::GAME_PREVIEW if p.has("doc") => Err(err(code::INVALID_PARAMS, "use doc or what")),
            m::GAME_PREVIEW => self.preview(app, &p),
            m::GAME_AUDIO => self.audio(app, &p),
            m::BENCH_STAGE => self.stage(app, &p),
            m::GAME_RESULT => self.result(app, &p),
            _ => return None,
        })
    }
}

/// `game.preview {as, screen}`: the World's switch between this game and the
/// original Xbox (docs/apps/studio/xbox-export.md, "Play it as the original
/// has it").
fn play_as(app: &mut App, p: &P) -> Reply {
    if p.0.as_object().is_some_and(|p| p.keys().any(|key| key != "as" && key != "screen")) {
        return Err(err(code::INVALID_PARAMS, "as and screen stand alone: leave out doc and what"));
    }
    let to = super::xbox::game(p, "as")?;
    let screen = p.has("screen").then(|| p.bool("screen")).transpose()?;
    if to == Some(PlayAs::Xbox) {
        let (_, link) = super::game_link::need_window(app)?;
        if link.game_never {
            return Err(err(code::REFUSED, crate::play::pair::GAME_NEVER));
        }
    }
    if let Some(on) = screen {
        app.set_xbox_screen(on);
    }
    if let Some(to) = to {
        app.set_plays_as(to).map_err(|why| err(code::REFUSED, why))?;
    }
    Ok(json!({"as": app.plays_as().id(), "screen": app.xbox_screen(), "requested": to.is_some()}))
}

/// The paired game's socket, from what the window published.
pub(crate) fn paired(app: &App) -> Result<(Endpoint, bool), RpcError> {
    let s = app.pairing.published.as_ref().ok_or_else(|| {
        err(
            code::REFUSED,
            "previews run in the editor window or h2studio --serve: pair with a game first",
        )
    })?;
    if s["state"] != "connected" {
        return Err(err(
            code::REFUSED,
            "not paired with a game (game.list, game.connect)",
        ));
    }
    let socket = s["socket"]
        .as_str()
        .ok_or_else(|| err(code::REFUSED, "the pairing has no socket"))?;
    let endpoint = Endpoint::parse(socket).map_err(|e| err(code::REFUSED, e))?;
    // The game's own session pause: an unmounted (Edit) game, or one paused
    // in place, still services calls, so only this holds them back.
    let paused = s["session_paused"].as_bool().unwrap_or(s["paused"] == true);
    Ok((endpoint, paused))
}

/// Studio's own measure of the `snd!` tag a sound preview plays
/// (`sound.measure`): its levels and verdict, or why there are none.
fn editor_measure(app: &mut App, sound: &str) -> Value {
    let tag = if sound.contains(':') || sound.starts_with("0x") {
        sound.to_owned()
    } else {
        format!("snd!:{sound}")
    };
    match super::sound_measure::measure(app, &P(&json!({"tag": tag}))) {
        Ok(v) => v,
        Err(e) => json!({"why": e.message}),
    }
}

/// Rows of Pending the game has not taken yet and will (a conflict, a
/// refused write or one that needs a reload stays until someone acts).
fn waiting(app: &App) -> usize {
    app.pairing
        .pending
        .iter()
        .filter(|row| {
            row["conflict"] != true
                && row["refused"] != true
                && !crate::play::tag_sync::Effect::is_reload(row)
        })
        .count()
}

impl Preview {
    fn document(&mut self, app: &mut App, p: &P) -> Reply {
        if p.0.as_object().is_some_and(|p| p.keys().any(|key| key != "doc")) {
            return Err(err(code::INVALID_PARAMS, "explicit preview options need what"));
        }
        let doc = if p.has("doc") {
            super::shell::doc_param(app, p)?
        } else {
            app.sync_tabs();
            app.front_doc().ok_or_else(|| err(code::REFUSED, "no document is open to preview"))?
        };
        app.in_game_available(doc).map_err(|why| err(code::REFUSED, why))?;
        self.advance(app);
        let result = match app.preview_route(doc).map_err(|why| err(code::REFUSED, why))? {
            Route::Paired(plan) => self.preview(app, &P(&plan.params())),
            Route::Rules => {
                let (params, hash) = reload_params(&app.rules.text, app.rules.mode)
                    .map_err(|why| err(code::REFUSED, why))?;
                let carrier = if app.pairing.link.as_ref().is_some_and(|l| l.own.is_some()) {
                    None
                } else {
                    let (ir, _) = rules::build(&app.rules.text)
                        .map_err(|e| err(code::REFUSED, e.to_string()))?;
                    let variant = variants::portable::settings_record(&ir)
                        .map_err(|e| err(code::REFUSED, e.to_string()))?;
                    Some(variants::portable::export(&variant))
                };
                let queued = super::game_link::enqueue(app, Request::PreviewRules { params, hash: hash.clone(), carrier })?;
                let text = app.rules.text.clone();
                app.rules.live.sent(&text);
                app.rules.reload = crate::app::rules_edit::ReloadState::Sending(hash);
                Ok(queued)
            }
        }?;
        // A script's match runs in the pane beside it.
        if std::mem::take(&mut app.preview.beside) {
            app.rules.ask_pane = Some("game");
        } else {
            app.preview.focus_game = true;
        }
        app.preview.last_job = result["id"].as_u64();
        app.preview.sound_job = match doc {
            crate::app::shell::Doc::Sound(id) => Some((id, app.session.world_rev())),
            _ => None,
        };
        app.preview.report = app.preview.last_job.map(|_| result.clone());
        app.info(format!("Preview in game: {}", app.doc_title(doc)));
        Ok(result)
    }

    fn preview(&mut self, app: &mut App, p: &P) -> Reply {
        let what = p.str("what")?;
        let target = p.opt_str("target")?.map(str::to_owned);
        let player = p.opt_u64("player")?.unwrap_or(0);
        if player > 15 {
            return Err(err(code::INVALID_PARAMS, "player is a player index, 0 to 15"));
        }
        let need_target = |what: &str| {
            target.clone().filter(|t| !t.is_empty()).ok_or_else(|| {
                err(
                    code::INVALID_PARAMS,
                    format!("a {what} preview needs a target: the tag's name or datum, as tag.list or the game's edit.tags lists it"),
                )
            })
        };
        let mut editor = None;
        let (task, what, settle) = match what {
            "weapon" => (
                Task::Weapon {
                    weapon: need_target("weapon")?,
                    keep: p.bool("keep")?,
                },
                "weapon",
                30,
            ),
            "object" => {
                let pos = p.opt_vec3("pos")?.map(|v| v.map(f64::from));
                let distance = p.opt_f32("distance")?.unwrap_or(3.0);
                if !(0.0..=100.0).contains(&distance) {
                    return Err(err(code::INVALID_PARAMS, "distance is 0 to 100 world units"));
                }
                (
                    Task::Object {
                        tag: need_target("object")?,
                        pos,
                        distance: f64::from(distance),
                    },
                    "object",
                    30,
                )
            }
            "animation" => {
                let pos = p.opt_vec3("pos")?.map(|v| v.map(f64::from));
                let distance = p.opt_f32("distance")?.unwrap_or(3.0);
                if !(0.0..=100.0).contains(&distance) {
                    return Err(err(code::INVALID_PARAMS, "distance is 0 to 100 world units"));
                }
                let animation = p.str("animation")?.to_owned();
                if animation.is_empty() {
                    return Err(err(
                        code::INVALID_PARAMS,
                        "animation is a name in the object's graph (anim.list lists them)",
                    ));
                }
                (
                    Task::Animation {
                        tag: need_target("animation")?,
                        animation,
                        pos,
                        distance: f64::from(distance),
                    },
                    "animation",
                    30,
                )
            }
            "ui" => (Task::Ui { screen: target.clone() }, "ui", 0),
            "hud" => (Task::Hud { state: target.clone() }, "hud", 30),
            "backdrop" => {
                let map = target.clone().filter(|s| !s.is_empty())
                    .ok_or_else(|| err(code::INVALID_PARAMS, "a backdrop needs the map name as target"))?;
                if p.opt_str("view")?.is_some_and(|v| v != "render")
                    || p.opt_str("edits")?.is_some_and(|v| v != "skip")
                    || p.has("ticks")
                {
                    return Err(err(code::INVALID_PARAMS, "a backdrop takes the next clean render, skipping edits and choosing its own wait"));
                }
                (Task::Backdrop { map }, "backdrop", 2)
            }
            "sound" => {
                let sound = need_target("sound")?;
                let seconds = f64::from(p.opt_f32("seconds")?.unwrap_or(2.0));
                if !(0.1..=30.0).contains(&seconds) {
                    return Err(err(code::INVALID_PARAMS, "seconds is 0.1 to 30"));
                }
                let distance = p.opt_f32("distance")?.map(f64::from);
                if distance.is_some_and(|d| !(0.0..=1000.0).contains(&d)) {
                    return Err(err(code::INVALID_PARAMS, "distance is 0 to 1000 world units"));
                }
                editor = Some(editor_measure(app, &sound));
                (Task::Sound { sound, seconds, distance }, "sound", 0)
            }
            _ => {
                return Err(err(
                    code::INVALID_PARAMS,
                    "what is weapon, object, animation, ui, hud, backdrop or sound",
                ));
            }
        };
        let ticks = p.opt_u64("ticks")?.unwrap_or(settle);
        if ticks > 600 {
            return Err(err(code::INVALID_PARAMS, "ticks is 0 to 600"));
        }
        let capture = match p.opt_str("view")? {
            None | Some("render") => Capture::Render,
            Some("screen") => Capture::Screen,
            Some(_) => return Err(err(code::INVALID_PARAMS, "view is render or screen")),
        };
        // A sound has no picture.
        let capture = if what == "sound" { Capture::None } else { capture };
        let out = p.opt_str("out")?.map(PathBuf::from);
        let send = match p.opt_str("edits")? {
            None | Some("send") => true,
            Some("skip") => false,
            Some(_) => return Err(err(code::INVALID_PARAMS, "edits is send or skip")),
        };
        let (endpoint, paused) = paired(app)?;
        if paused && what != "ui" {
            return Err(err(
                code::REFUSED,
                "the paired game is paused: resume it (game.control) to preview",
            ));
        }
        let plan = run::Plan {
            endpoint,
            player,
            task,
            ticks,
            capture,
            out,
            editor,
        };
        self.start(app, what, target, plan, send && what != "backdrop")
    }

    fn audio(&mut self, app: &mut App, p: &P) -> Reply {
        let seconds = f64::from(p.opt_f32("seconds")?.unwrap_or(3.0));
        if !(0.1..=30.0).contains(&seconds) {
            return Err(err(code::INVALID_PARAMS, "seconds is 0.1 to 30"));
        }
        let every_ms = p.opt_u64("every_ms")?.unwrap_or(100);
        if !(20..=1000).contains(&every_ms) {
            return Err(err(code::INVALID_PARAMS, "every_ms is 20 to 1000"));
        }
        let call = match p.get("call") {
            None => None,
            Some(c) => {
                let method = c["method"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| err(code::INVALID_PARAMS, "call.method is a game method's name"))?;
                Some((method.to_owned(), c.get("params").cloned().unwrap_or(Value::Null)))
            }
        };
        let (endpoint, paused) = paired(app)?;
        if paused {
            return Err(err(
                code::REFUSED,
                "the paired game is paused: resume it (game.control) to hear it",
            ));
        }
        let plan = run::Plan {
            endpoint,
            player: 0,
            task: Task::Audio {
                seconds,
                every: Duration::from_millis(every_ms),
                call,
            },
            ticks: 0,
            capture: Capture::None,
            out: None,
            editor: None,
        };
        self.start(app, "audio", None, plan, false)
    }

    fn start(
        &mut self,
        app: &mut App,
        what: &'static str,
        target: Option<String>,
        plan: run::Plan,
        send: bool,
    ) -> Reply {
        if let Some(busy) = self
            .jobs
            .iter()
            .find(|j| !matches!(j.state, State::Done(_)))
        {
            return Err(err(
                code::REFUSED,
                format!(
                    "preview {} is still {}: read it with game.result first",
                    busy.id,
                    busy.state_name()
                ),
            ));
        }
        let pending = app.pairing.pending.len();
        let waiting = waiting(app);
        let mut sent = false;
        if send && waiting > 0 {
            let published = app.pairing.published.as_ref().unwrap_or(&Value::Null);
            if published["live_edits"] != true {
                if let Some(why) = published["edit_refusal"].as_str() {
                    return Err(err(
                        code::REFUSED,
                        format!("{waiting} pending edits cannot reach the game: {why} (or preview with edits: skip)"),
                    ));
                }
                app.pairing
                    .requests
                    .push(Request::Apply(crate::play::Apply::Send));
            }
            sent = true;
        }
        self.next += 1;
        let id = self.next;
        let steps = Arc::new(Mutex::new(Vec::new()));
        let state = if sent {
            State::Sending {
                plan,
                deadline: Instant::now() + SEND_WAIT,
                stamp: app
                    .pairing
                    .resolver
                    .stamp()
                    .ok_or_else(|| err(code::REFUSED, "there is no game session (game.start, game.connect)"))?,
            }
        } else {
            State::Running {
                rx: run::spawn(plan, Arc::clone(&steps)),
            }
        };
        let job = Job {
            id,
            what,
            target,
            started: Instant::now(),
            steps,
            edits: json!({"pending": pending, "sent": sent, "left": []}),
            state,
        };
        let state_name = job.state_name();
        self.jobs.push(job);
        if self.jobs.len() > KEEP {
            self.jobs.remove(0);
        }
        Ok(json!({"id": id, "state": state_name}))
    }

    /// `bench.stage`: selects the view; Game and Diff share one capture
    /// ([`crate::app::bench_stage`]), one job for each preview asked.
    fn stage(&mut self, app: &mut App, p: &P) -> Reply {
        let view = StageView::parse(p.str("view")?)
            .ok_or_else(|| err(code::INVALID_PARAMS, "view: draft, game or diff"))?;
        let preview = p.get("preview").filter(|v| !v.is_null()).cloned();
        // A tool's own Draft needs no game: its picture is written now, for
        // Draft, and made as the diff's draft when Diff names no `draft`.
        // (`Api::call` drew it before this: `_made` is its answer.)
        let made = p.get("_made").cloned();
        if view != StageView::Draft && !preview.as_ref().is_some_and(|v| v.is_object()) {
            return Err(err(
                code::INVALID_PARAMS,
                "game and diff need preview: the game.preview params of the bench's content",
            ));
        }
        let key = preview.as_ref().map(Value::to_string).unwrap_or_default();
        let mut started = false;
        if app.bench_stage.select(view, &key) == Need::Job {
            let started_job = self.preview(app, &P(preview.as_ref().expect("checked above")))?;
            let id = started_job["id"]
                .as_u64()
                .ok_or_else(|| err(code::FAILED, "game.preview answered no job id"))?;
            app.bench_stage.started(id);
            started = true;
        }
        let mut out = json!({"view": view.id(), "started": started});
        if let Some(draft) = &made {
            out["draft"] = draft.clone();
        }
        if let Some(id) = app.bench_stage.job {
            // The job's end, if it has come.
            let report = self.result(app, &P(&json!({"id": id}))).ok();
            out["job"] = json!(id);
            match report {
                Some(r) if r["state"] == "done" || r["state"] == "failed" => {
                    let capture = r["capture"]["path"].as_str().map(PathBuf::from);
                    if capture.is_none() {
                        out["why"] = r["why"].clone();
                    }
                    out["state"] = r["state"].clone();
                    app.bench_stage.finished(id, capture);
                }
                Some(r) => out["state"] = r["state"].clone(),
                None => {
                    out["state"] = json!("failed");
                    out["why"] = json!("the job is no longer kept (the last few are)");
                    app.bench_stage.finished(id, None);
                }
            }
        }
        if view != StageView::Draft {
            out["capture"] = json!(app.bench_stage.capture.as_ref().map(|c| c.display().to_string()));
        }
        if let (StageView::Diff, Some(draft), Some(capture)) =
            (
                view,
                p.opt_str("draft")?
                    .or_else(|| made.as_ref().and_then(|d| d["path"].as_str())),
                app.bench_stage.capture.clone(),
            )
        {
            let mut params = p.get("compare").cloned().filter(Value::is_object).unwrap_or_else(|| json!({}));
            params["draft"] = json!(draft);
            params["game"] = json!(capture.display().to_string());
            out["diff"] = super::bench_compare::call(&P(&params))?;
        }
        Ok(out)
    }

    fn result(&mut self, app: &mut App, p: &P) -> Reply {
        self.advance(app);
        let job = match p.opt_u64("id")? {
            Some(id) => self
                .jobs
                .iter()
                .find(|j| j.id == id)
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("no preview {id} (the last {KEEP} are kept)")))?,
            None => self
                .jobs
                .last()
                .ok_or_else(|| err(code::REFUSED, "no preview has run: game.preview or game.audio starts one"))?,
        };
        Ok(job.report())
    }

    /// Moves each job on: a send that has landed starts its run, a run
    /// that has finished is kept.
    fn advance(&mut self, app: &App) {
        for job in &mut self.jobs {
            match &job.state {
                State::Done(_) => {}
                State::Running { rx } => {
                    let done = match rx.try_recv() {
                        Ok(report) => Some(report),
                        Err(mpsc::TryRecvError::Empty) => None,
                        Err(mpsc::TryRecvError::Disconnected) => Some(json!({
                            "state": "failed",
                            "why": "the preview's thread stopped without an answer",
                        })),
                    };
                    if let Some(report) = done {
                        job.state = State::Done(report);
                    }
                }
                State::Sending { stamp, .. } if !app.pairing.resolver.admits(*stamp) => {
                    // A preview belongs to the session it was asked of: a
                    // reconnect to another process cannot receive it.
                    job.edits["left"] = json!(app.pairing.pending.as_slice());
                    job.state = State::Done(json!({
                        "state": "failed",
                        "why": "the game session changed before the pending edits landed; ask again",
                    }));
                }
                State::Sending { deadline, .. } => {
                    let left = waiting(app);
                    let asked = app
                        .pairing
                        .requests
                        .contains(&Request::Apply(crate::play::Apply::Send));
                    let landed = left == 0 && !asked;
                    if !landed && Instant::now() < *deadline {
                        continue;
                    }
                    job.edits["left"] = json!(app.pairing.pending.as_slice());
                    let State::Sending { plan, .. } =
                        std::mem::replace(&mut job.state, State::Done(Value::Null))
                    else {
                        unreachable!("matched above")
                    };
                    job.state = if landed {
                        State::Running {
                            rx: run::spawn(plan, Arc::clone(&job.steps)),
                        }
                    } else {
                        State::Done(json!({
                            "state": "failed",
                            "why": format!(
                                "{left} pending edits did not reach the game in {} s (mirror.pending)",
                                SEND_WAIT.as_secs()
                            ),
                        }))
                    };
                }
            }
        }
    }
}

impl Job {
    fn state_name(&self) -> &'static str {
        match &self.state {
            State::Sending { .. } => "sending",
            State::Running { .. } => "running",
            State::Done(v) if v["state"] == "failed" => "failed",
            State::Done(_) => "done",
        }
    }

    fn report(&self) -> Value {
        let mut out = match &self.state {
            State::Done(report) => report.clone(),
            _ => json!({}),
        };
        out["id"] = json!(self.id);
        out["what"] = json!(self.what);
        out["target"] = json!(self.target);
        out["state"] = json!(self.state_name());
        out["elapsed_ms"] = json!(self.started.elapsed().as_millis() as u64);
        out["steps"] = json!(*self.steps.lock().unwrap_or_else(|e| e.into_inner()));
        out["edits"] = self.edits.clone();
        let left = self.edits["left"].as_array().map_or(0, Vec::len);
        if left > 0 {
            let mut warnings = out["warnings"].as_array().cloned().unwrap_or_default();
            warnings.push(json!(format!(
                "{left} edits are not in the game: a conflict, a refused write or one that needs a reload (mirror.pending, mirror.apply)"
            )));
            out["warnings"] = json!(warnings);
        }
        out
    }
}
