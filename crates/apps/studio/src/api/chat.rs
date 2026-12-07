//! `chat.*`: the Chat panel over the agent API (`ai::session`;
//! docs/apps/studio/agent-api/agent-api-media.md, "Chat").
//!
//! A model drives Studio through its own agent API: the tools of a turn
//! are the method table ([`crate::ai::tools::chat_tools`]), and each call
//! the model makes runs through [`Api::call`] like a socket call, so it
//! is undone with `doc.undo` and shows in the Log. The model's step
//! runs on a worker thread; the calls run here, between frames, one a
//! frame ([`Api::step_chat`], run by [`Api::settle_waits`]).
//!
//! A call that writes files, exports, or starts or pairs a game asks the
//! owner first (the panel's approval row, or `chat.approve`) unless the
//! `auto` switch is on. `chat.send` answers at once; `chat.history` shows
//! how the turn goes.

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{Api, MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::ai::AiError;
use crate::ai::keys;
use crate::ai::session::{CallState, MAX_STEPS};
use crate::ai::tools;

/// The `chat.*` provider. The session lives on the app (`App::chat`),
/// shared with the panel.
pub struct ChatApi;

const SEND: &str = "chat.send";
const HISTORY: &str = "chat.history";
const STOP: &str = "chat.stop";
const APPROVE: &str = "chat.approve";

const METHODS: &[MethodDef] = &[
    def(
        SEND,
        "Say something to the Chat panel's model and answer at once: the model's turn runs between frames, as the panel's Enter does. The model drives Studio with Studio's own methods as tools, so its calls are undoable and logged; a call that writes files, exports, or starts or pairs a game waits for chat.approve (or the panel's buttons) unless `auto` is true. Refused while a turn is running. `auto` sets the panel's auto switch. Read the turn with chat.history",
        r#"{"text":"string","auto?":"boolean"}"#,
        r#"{"turn":"integer","model":"string","provider":"string"}"#,
        r#"{"text":"What documents are open?"}"#,
    ),
    def(
        HISTORY,
        "The chat: every entry (user, assistant, call with its method, args, state and result, notice) from `since`, whether a turn is running, the call waiting for approval, the streamed text so far, and the last error. `next` is the `since` that reads on from here",
        r#"{"since?":"integer"}"#,
        r#"{"running":"boolean","thinking":"boolean","auto":"boolean","provider":"string","model":"string","streaming":"string","pending":"{id,method,args,asks}|null","error":"{what,why}|null","usage":"{prompt_tokens,completion_tokens}","entries":"[{i,role:user|assistant|call|notice,...}]","next":"integer"}"#,
        "null",
    ),
    def(
        STOP,
        "Stop the turn: the model's answer is dropped, the calls not run are denied, the text streamed so far stays. `stopped` is false when no turn was running",
        "{}",
        r#"{"stopped":"boolean"}"#,
        "null",
    ),
    def(
        APPROVE,
        "Answer the call waiting for approval, as the panel's Allow and Deny do. `resolved` is false when no call waits. The call runs at the next frame",
        r#"{"allow":"boolean"}"#,
        r#"{"resolved":"boolean"}"#,
        r#"{"allow":true}"#,
    ),
];

impl Provider for ChatApi {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            SEND => send_call(app, &p),
            HISTORY => history(app, &p),
            STOP => {
                let was = app.chat.busy();
                if was {
                    app.chat.stop_now();
                }
                Ok(json!({"stopped": was}))
            }
            APPROVE => approve(app, &p),
            _ => return None,
        })
    }
}

fn bad(e: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, e)
}

/// The layer's error as an RPC error, its name in `data.error`.
fn fail(e: AiError) -> RpcError {
    let c = match e {
        AiError::NoProvider(_) | AiError::BadRequest(_) => code::INVALID_PARAMS,
        AiError::Failed(_) | AiError::Quota(_) => code::FAILED,
        _ => code::REFUSED,
    };
    let mut r = err(c, e.to_string());
    r.data = Some(json!({"error": e.code()}));
    r
}

/// Starts a send: the checks, then the words join the history and the
/// first step is due. The panel's Enter ([`Api::step_chat`]) and
/// `chat.send` both come here.
pub(super) fn send(app: &mut App, text: &str) -> Result<(), AiError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(AiError::BadRequest("text is empty".into()));
    }
    if app.chat.busy() {
        return Err(AiError::Failed("the chat is busy: chat.stop ends the turn".into()));
    }
    let provider = app.ai.chat_provider(&app.chat.provider)?;
    if let Some(service) = provider.key_service()
        && !app.ai.keys().present(service)
    {
        return Err(keys::missing(service));
    }
    app.chat.begin(text);
    Ok(())
}

fn send_call(app: &mut App, p: &P) -> Reply {
    let text = p.str("text")?.to_owned();
    if let Some(v) = p.get("auto") {
        app.chat.auto = v.as_bool().ok_or_else(|| bad("auto is true or false"))?;
    }
    send(app, &text).map_err(|e| match e {
        AiError::BadRequest(msg) => bad(msg),
        AiError::Failed(msg) => err(code::REFUSED, msg),
        e => fail(e),
    })?;
    let model = app
        .ai
        .chat_provider(&app.chat.provider)
        .map(|p| p.default_model().to_owned())
        .unwrap_or_default();
    Ok(json!({"turn": app.chat.turns, "model": model, "provider": app.chat.provider}))
}

fn history(app: &App, p: &P) -> Reply {
    let c = &app.chat;
    let since = p.opt_usize("since")?.unwrap_or(0).min(c.entries.len());
    Ok(json!({
        "running": c.busy(),
        "thinking": c.thinking(),
        "auto": c.auto,
        "provider": c.provider,
        "model": c.model,
        "streaming": c.live(),
        "pending": c.pending().map(|r| json!({
            "id": r.id, "method": r.method, "args": r.args, "asks": r.ask,
        })),
        "error": c.error.as_ref().map(|(what, why)| json!({"what": what, "why": why})),
        "usage": {
            "prompt_tokens": c.usage.prompt_tokens,
            "completion_tokens": c.usage.completion_tokens,
        },
        "entries": (since..c.entries.len()).map(|i| c.entry_json(i)).collect::<Vec<_>>(),
        "next": c.entries.len(),
    }))
}

fn approve(app: &mut App, p: &P) -> Reply {
    let allow = p
        .get("allow")
        .and_then(Value::as_bool)
        .ok_or_else(|| bad("allow is true or false"))?;
    if app.chat.pending().is_none() {
        return Ok(json!({"resolved": false}));
    }
    app.chat.decision = Some(allow);
    Ok(json!({"resolved": true}))
}

/// What the model is told of Studio each turn: how to work, the tools by
/// task with a how-to for each everyday flow ([`FLOWS`]), the getting-started
/// guide built from the repo's Studio skills ([`crate::ai::guide`]), then
/// Studio now (the scope, the front document, the view and its aim, the
/// selection and the pairing).
pub(crate) fn system_prompt(context: &str) -> String {
    format!(
        "You drive h2 Studio, the content editor, for its owner. Your tools are Studio's own \
         agent API methods (a tool `image__generate` is the method `image.generate`). Every call \
         runs as the owner's own command: it is undoable (`doc.undo`) and shows in the Log. \
         Read before you write, change what was asked and no more, and say in a line what you \
         did. A call that writes files, exports, or starts or pairs a game waits for the \
         owner's approval unless they turned auto on: say what it is for first. The tool list \
         is cut to the scope's methods; `session.methods` lists them all.\n\n\
         When a call fails its result is {{\"error\": {{code, message}}}}: read the message, \
         fix the arguments and call again once or twice. If it still fails, or the owner's ask \
         cannot be done, say so plainly in one line: what failed and why. Never claim a step \
         you did not see succeed, and never place or change something else in its stead \
         without saying so.\n\n{FLOWS}\n\n{}\n\nStudio now:\n{context}",
        crate::ai::guide::guide()
    )
}

/// The tools by task, and how the everyday asks are done.
pub(crate) const FLOWS: &str = "\
Tools by task:
- Where the owner looks: view.aim (the camera, the aim point under the view's centre and the \
selection, also under Studio now), view.camera (move or frame the view).
- Find content: tag.search (plain words: game words halo 1, 2, 3 and type words biped, weapon, \
vehicle, scenery pick the game and the group; each hit's `palette` says whether this level \
places it), tag.read (one tag's fields).
- Place: place.scatter (many at once, one undo step), scenario.list, scenario.get and \
scenario.select (what is placed), doc.undo.
- Time of day and sky: env.get, env.set (time, cloud_cover, world).
- Check and review: check.run, playtest.static (spawns, reach, sight lines, game type \
readiness), view.snapshot (a picture of the level from a camera, shown to the owner inline).

How to:
- Review player spawns (\"review player spawns\"): scenario.list {block: starting_locations}, \
playtest.static, check.run; then view.snapshot of each spawn (camera target its position \
raised 0.7, distance 3, yaw its facing, pitch 15), at most 8. Answer with the count, each \
spawn by index and position with its findings, the totals of errors and warnings, and what to \
fix first. The pictures show under your calls.
- Place things where the owner looks (\"place 10 halo 3 elites\", any count, any thing): take \
the aim point from Studio now (or view.aim). tag.search with the owner's words; pick the best \
hit whose `palette` is not null. place.scatter {item: {tag: <the hit's tag>}, area: {circle: \
{center: <aim point>, radius: r}}, count: n, spacing: 1.5}, r about 2 + 1.5 * sqrt(n) world \
units. Say how many it placed and where (its `placed`, and `short` when fewer fit). If no hit \
has a palette, say plainly that this level cannot place it yet and name the closest hit it can \
place; place nothing else unasked.
- Time of day (\"change the time to evening\"): env.set {time: \"evening\"} (words: dawn 6, \
sunrise 6.5, morning 9, noon 12, afternoon 15, sunset 17.5, evening 18.5, dusk 19.5, night 22, \
midnight 0; or hours, or 18:30). With no game paired env.set is refused unless save: true, \
which keeps it for the map and asks the owner first. Say the new time as a clock.
- Clouds (\"more cloudy\", \"clear skies\"): the cloud layer is the map's clds tag. env.get's \
cloud_cover is its cover now; env.set {cloud_cover} up or down by about 0.2 (0 clear, 1 overcast) \
edits the tag (live on a paired game); save: true also writes it to the map's source and asks \
the owner first. With cloud_cover null in env.get the map has no clds tag: say so and that \
the Environment tool's Add clouds makes one. Say the new cover.";

/// `view.aim`'s answer as context lines: the map, the camera, the aim
/// point and the selected placements.
fn view_lines(v: &Value) -> String {
    let xyz = |v: &Value| {
        let a: Vec<String> = v
            .as_array()
            .map(|a| a.iter().map(|x| format!("{:.2}", x.as_f64().unwrap_or(0.0))).collect())
            .unwrap_or_default();
        format!("[{}]", a.join(", "))
    };
    let c = &v["camera"];
    let a = &v["aim"];
    let mut lines = vec![
        format!("- map: {}", v["map"].as_str().unwrap_or("none")),
        format!(
            "- camera: eye {}, facing heading {} degrees (from +x round +z), pitch {} degrees down",
            xyz(&c["eye"]),
            c["heading"],
            c["pitch"],
        ),
        format!(
            "- aim (the point under the view's centre; place things around it): {} on {}, {} units from the eye",
            xyz(&a["point"]),
            a["on"].as_str().unwrap_or("?"),
            a["distance"],
        ),
    ];
    let items = v["selection"]["items"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if !items.is_empty() {
        let named: Vec<String> = items
            .iter()
            .map(|i| {
                let at = if i["position"].is_null() { String::new() } else { format!(" at {}", xyz(&i["position"])) };
                format!("{} {} ({}){at}", i["block"].as_str().unwrap_or("?"), i["index"], i["label"].as_str().unwrap_or(""))
            })
            .collect();
        lines.push(format!("- selected placements ({}): {}", v["selection"]["count"], named.join("; ")));
    }
    lines.join("\n")
}

impl Api {
    /// What the model is told of Studio now: the scope, the front
    /// document, the map and the view (`view.aim`), the selection and the
    /// pairing.
    fn chat_context(&mut self, app: &mut App) -> String {
        let front = app
            .front_doc()
            .map(|d| format!("{} ({})", app.doc_title(d), app.doc_id(d)))
            .unwrap_or_else(|| "none open".to_owned());
        let selection = app
            .selection()
            .map(|s| format!("{s:?}"))
            .unwrap_or_else(|| "none".to_owned());
        let pairing = match self.call(app, m::GAME_STATUS, json!({})) {
            Ok(v) => {
                let mut s = v["state"].as_str().unwrap_or("off").to_owned();
                if let Some(map) = v["map"].as_str() {
                    s.push_str(&format!(", game map {map}"));
                }
                s
            }
            Err(_) => "not paired".to_owned(),
        };
        let view = match self.call(app, m::VIEW_AIM, json!({})) {
            Ok(v) => view_lines(&v),
            Err(e) => format!("- view: no level open ({})", e.message),
        };
        format!(
            "- scope: {}\n- front document: {front}\n{view}\n- selection: {selection}\n- game pairing: {pairing}",
            app.scope().id()
        )
    }

    /// Starts one model step.
    fn launch_chat(&mut self, app: &mut App) {
        let provider = match app.ai.chat_provider(&app.chat.provider) {
            Ok(p) => p,
            Err(e) => return app.chat.fail(e),
        };
        if let Some(service) = provider.key_service()
            && !app.ai.keys().present(service)
        {
            return app.chat.fail(keys::missing(service));
        }
        let model = provider.default_model().to_owned();
        let system = system_prompt(&self.chat_context(app));
        let tools = tools::chat_tools(&self.methods(), app.scope().id());
        app.chat.launch(provider, app.ai.keys(), &model, system, tools);
    }

    /// Runs the front queued call once the owner allows it.
    fn step_chat_call(&mut self, app: &mut App) {
        let Some((call, row)) = app.chat.front().map(|(c, r)| (c.clone(), r.clone())) else {
            return;
        };
        if row.state != CallState::Waiting {
            return;
        }
        if row.ask.is_some() && !app.chat.auto {
            match app.chat.decision.take() {
                Some(true) => {}
                Some(false) => {
                    app.chat
                        .finish_call(CallState::Denied, "the owner declined this call".into());
                    return;
                }
                None => return,
            }
        } else {
            app.chat.decision = None;
        }
        let outcome = match tools::parse_call(&call) {
            Err(e) => Err(e.message()),
            Ok((method, _)) if method.starts_with("chat.") => {
                Err("the chat's own methods are not tools".to_owned())
            }
            Ok((method, _)) if tools::OWNER_ONLY.contains(&method.as_str()) => Err(format!(
                "{method} is the owner's verdict, not a tool: put the work up with review.add and \
                 tell the owner what to open"
            )),
            Ok((method, params)) => {
                app.info(format!("Chat called {method}"));
                self.call(app, &method, params).map_err(|e| {
                    json!({
                        "error": {"code": e.code, "message": e.message, "data": e.data},
                        "hint": "fix the arguments and call again, or say plainly that this step failed",
                    })
                    .to_string()
                })
            }
        };
        match outcome {
            Ok(v) => app.chat.finish_call(CallState::Done, v.to_string()),
            Err(e) => app.chat.finish_call(CallState::Failed, e),
        }
    }

    /// Drives the chat between frames: the panel's requests, the model's
    /// answer, one tool call, and the next step once every call has its
    /// result. [`Self::settle_waits`] runs it.
    pub fn step_chat(&mut self, app: &mut App) {
        if std::mem::take(&mut app.chat.stop_asked) {
            app.chat.stop_now();
        }
        if let Some(text) = app.chat.outbox.take()
            && let Err(e) = send(app, &text)
        {
            app.chat.error = Some(("The chat could not send that".to_owned(), e.message()));
        }
        if let Some(r) = app.chat.poll_model() {
            match r {
                Ok(reply) => app.chat.accept_reply(reply),
                Err(e) => app.chat.fail(e),
            }
        }
        self.step_chat_call(app);
        if app.chat.take_due() {
            if app.chat.steps() >= MAX_STEPS {
                app.chat.fail(AiError::Failed(format!(
                    "the model took {MAX_STEPS} steps without finishing: send again to go on"
                )));
            } else {
                self.launch_chat(app);
            }
        }
    }
}
