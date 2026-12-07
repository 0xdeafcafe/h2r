//! The chat session behind the Chat panel and `chat.*`
//! (docs/apps/studio/agent-api/agent-api-media.md, "Chat"): the history, the one model
//! turn in flight, the tool calls it asked for and the approval they wait
//! on.
//!
//! The session owns no `App`. A model step runs on a worker thread
//! ([`ChatSession::launch`]) and only sends events back; everything that
//! touches Studio, the tool calls included, runs between frames in
//! `api/chat.rs` through [`crate::api::Api::call`], one call a frame.
//! The panel and `chat.*` leave their requests here ([`ChatSession::outbox`],
//! [`ChatSession::decision`], [`ChatSession::stop_asked`]) and the same
//! driver answers them.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use serde_json::{Value, json};

use super::AiError;
use super::chat::{
    ChatCtx, ChatEvent, ChatProvider, ChatReply, ChatRequest, Message, ToolCall, ToolDef, Usage,
};
use super::keys::KeyStore;

/// The most model steps one send may take: a model that keeps calling
/// tools stops here.
pub const MAX_STEPS: usize = 24;

/// The longest tool result handed back to the model, in characters.
pub const MAX_RESULT: usize = 6000;

/// Where a tool call is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallState {
    /// Not run yet: queued, or asking the owner.
    Waiting,
    Done,
    Failed,
    /// The owner said no, or stopped the turn.
    Denied,
}

impl CallState {
    pub fn id(self) -> &'static str {
        match self {
            CallState::Waiting => "waiting",
            CallState::Done => "done",
            CallState::Failed => "failed",
            CallState::Denied => "denied",
        }
    }
}

/// One tool call as the panel lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct CallRow {
    pub id: String,
    /// The agent API method (`image.generate`), not the tool's name.
    pub method: String,
    /// The arguments as the model wrote them.
    pub args: String,
    pub state: CallState,
    pub result: Option<String>,
    /// Why it asks first, when it does.
    pub ask: Option<&'static str>,
    /// The pictures its result names (PNG and JPEG files that exist),
    /// shown inline under the row ([`images_in`]).
    pub images: Vec<PathBuf>,
}

impl CallRow {
    /// What went wrong, in a line: the API error's message, else the
    /// result as it is. `None` unless the call failed.
    pub fn failure(&self) -> Option<String> {
        if self.state != CallState::Failed {
            return None;
        }
        let result = self.result.as_deref().unwrap_or("");
        let said = serde_json::from_str::<Value>(result)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_owned));
        Some(said.unwrap_or_else(|| result.to_owned()))
    }
}

/// The most pictures one call shows.
pub const MAX_IMAGES: usize = 8;

/// The picture files a result names: every string of its JSON that is
/// the path of a PNG or JPEG file that exists, in order, at most
/// [`MAX_IMAGES`].
pub fn images_in(result: &str) -> Vec<PathBuf> {
    fn walk(v: &Value, out: &mut Vec<PathBuf>) {
        match v {
            Value::String(s) => {
                let lower = s.to_ascii_lowercase();
                let picture = [".png", ".jpg", ".jpeg"].iter().any(|e| lower.ends_with(e));
                let path = Path::new(s);
                if picture && path.is_absolute() && path.is_file() && !out.iter().any(|p| p == path) {
                    out.push(path.to_owned());
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(o) => o.values().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    if let Ok(v) = serde_json::from_str::<Value>(result) {
        walk(&v, &mut out);
    }
    out.truncate(MAX_IMAGES);
    out
}

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    User(String),
    Assistant(String),
    Call(CallRow),
    /// A line from Studio itself: "Stopped".
    Notice(String),
}

/// Why a call asks first, or `None` when it runs at once: writing files,
/// exporting, and starting or pairing a game ask.
pub fn approval_reason(method: &str) -> Option<&'static str> {
    const FILES: &[&str] = &[
        "save", "save_as", "export", "extract", "write", "build", "accept", "generate", "install",
        "golden", "dump",
    ];
    const GAME: &[&str] = &[
        "start", "play", "connect", "preview", "audio", "run", "shoot", "listen", "launch",
        "reload", "playtest",
    ];
    let last = method.rsplit('.').next().unwrap_or(method);
    // `check.run` reads the open map against its rules: it starts nothing.
    if method.starts_with("chat.") || method == "check.run" {
        return None;
    }
    // game.edit and game.control act on a game already paired. A
    // `preview` outside game and pair draws a picture (shader.preview,
    // bitmap.preview) and may write it.
    let paired = method.starts_with("game.") || method.starts_with("pair.");
    let picture = last == "preview" && !paired;
    let game = (GAME.contains(&last) && !picture) || (method.starts_with("pair.") && last == "spawn");
    if picture {
        Some("writes files")
    } else if game {
        Some("starts or pairs a game")
    } else if FILES.contains(&last) {
        Some("writes files")
    } else {
        None
    }
}

/// [`approval_reason`] for a call with its arguments: a call that only
/// saves when asked (`env.set {save: true}`) writes files then.
pub fn approval_for(method: &str, args: &str) -> Option<&'static str> {
    approval_reason(method).or_else(|| {
        let saves = serde_json::from_str::<Value>(args)
            .ok()
            .is_some_and(|v| v.get("save").and_then(Value::as_bool) == Some(true));
        (saves && !method.starts_with("chat.")).then_some("writes files")
    })
}

fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('\u{2026}');
    out
}

enum Msg {
    Event(ChatEvent),
    Done(Result<ChatReply, AiError>),
}

struct Running {
    rx: Receiver<Msg>,
    cancel: Arc<AtomicBool>,
}

/// A chat: what was said, what runs now and what waits.
pub struct ChatSession {
    pub entries: Vec<Entry>,
    messages: Vec<Message>,
    running: Option<Running>,
    /// The text the model has streamed in the step running now.
    live: String,
    /// The calls of the last answer not run yet, with the entry each is.
    todo: VecDeque<(ToolCall, usize)>,
    /// A step answered with calls: once they are all run, the next step
    /// starts.
    resume: bool,
    /// A send began: the first step starts at the next turn of the driver.
    start_due: bool,
    steps: usize,
    pub usage: Usage,
    /// Runs every call without asking.
    pub auto: bool,
    /// The chat provider's id.
    pub provider: String,
    /// The model of the last step.
    pub model: String,
    /// What the last send failed on: what, and why.
    pub error: Option<(String, String)>,
    /// Text the panel left to send.
    pub outbox: Option<String>,
    /// The owner's answer to the call that asks.
    pub decision: Option<bool>,
    /// The Stop button.
    pub stop_asked: bool,
    /// How many sends there have been.
    pub turns: u64,
}

impl Default for ChatSession {
    fn default() -> Self {
        ChatSession {
            entries: Vec::new(),
            messages: Vec::new(),
            running: None,
            live: String::new(),
            todo: VecDeque::new(),
            resume: false,
            start_due: false,
            steps: 0,
            usage: Usage::default(),
            auto: false,
            provider: "openai".to_owned(),
            model: String::new(),
            error: None,
            outbox: None,
            decision: None,
            stop_asked: false,
            turns: 0,
        }
    }
}

impl ChatSession {
    /// Whether a turn is under way: the model is answering, calls are
    /// queued, or the next step is due.
    pub fn busy(&self) -> bool {
        self.running.is_some() || !self.todo.is_empty() || self.resume || self.start_due
    }

    /// Whether the model is answering.
    pub fn thinking(&self) -> bool {
        self.running.is_some()
    }

    /// The text streamed so far in the step running.
    pub fn live(&self) -> &str {
        &self.live
    }

    /// The step number of this send, from 1.
    pub fn steps(&self) -> usize {
        self.steps
    }

    /// The call that waits for the owner's answer, if the front one asks.
    pub fn pending(&self) -> Option<&CallRow> {
        let (_, at) = self.todo.front()?;
        match &self.entries[*at] {
            Entry::Call(row) if row.ask.is_some() && row.state == CallState::Waiting => Some(row),
            _ => None,
        }
    }

    /// Forgets the history. Refused while busy.
    pub fn clear(&mut self) -> bool {
        if self.busy() {
            return false;
        }
        self.entries.clear();
        self.messages.clear();
        self.error = None;
        self.usage = Usage::default();
        true
    }

    /// Starts a send: the owner's words join the history.
    pub fn begin(&mut self, text: &str) {
        self.error = None;
        self.steps = 0;
        self.turns += 1;
        self.entries.push(Entry::User(text.to_owned()));
        self.messages.push(Message::User(text.to_owned()));
        self.start_due = true;
    }

    /// Whether a model step is due: a send just began, or every call of
    /// the last answer has its result. Takes the flag.
    pub fn take_due(&mut self) -> bool {
        if std::mem::take(&mut self.start_due) {
            return true;
        }
        self.take_resume()
    }

    /// Starts one model step on a worker thread: the history under
    /// `system`, with `tools`.
    pub fn launch(
        &mut self,
        provider: Arc<dyn ChatProvider>,
        keys: Arc<dyn KeyStore>,
        model: &str,
        system: String,
        tools: Vec<ToolDef>,
    ) {
        let mut messages = vec![Message::System(system)];
        messages.extend(self.messages.iter().cloned());
        let req = ChatRequest {
            model: model.to_owned(),
            messages,
            tools,
        };
        self.model = model.to_owned();
        self.live.clear();
        self.resume = false;
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let ctx = ChatCtx {
            keys,
            cancel: Arc::clone(&cancel),
        };
        self.running = Some(Running { rx, cancel });
        let spawned = std::thread::Builder::new()
            .name("studio-chat".to_owned())
            .spawn(move || {
                let events = tx.clone();
                let r = provider.chat(&req, &ctx, &mut |e| {
                    let _ = events.send(Msg::Event(e));
                });
                let _ = tx.send(Msg::Done(r));
            });
        if spawned.is_err() {
            self.running = None;
            self.fail(AiError::Failed("the chat thread did not start".into()));
        }
    }

    /// Reads what the worker sent. The finished answer, once.
    pub fn poll_model(&mut self) -> Option<Result<ChatReply, AiError>> {
        let running = self.running.as_ref()?;
        loop {
            match running.rx.try_recv() {
                Ok(Msg::Event(ChatEvent::Text(t))) => self.live.push_str(&t),
                Ok(Msg::Event(ChatEvent::ToolCall { .. })) => {}
                Ok(Msg::Done(r)) => {
                    self.running = None;
                    return Some(r);
                }
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    self.running = None;
                    return Some(Err(AiError::Failed("the chat thread ended".into())));
                }
            }
        }
    }

    /// Takes a finished answer into the history and queues its calls.
    pub fn accept_reply(&mut self, mut reply: ChatReply) {
        self.steps += 1;
        self.usage.prompt_tokens += reply.usage.prompt_tokens;
        self.usage.completion_tokens += reply.usage.completion_tokens;
        self.live.clear();
        for (i, c) in reply.calls.iter_mut().enumerate() {
            if c.id.is_empty() {
                c.id = format!("call_{}_{}_{i}", self.turns, self.steps);
            }
        }
        if !reply.text.trim().is_empty() {
            self.entries.push(Entry::Assistant(reply.text.clone()));
        }
        self.messages.push(Message::Assistant {
            text: reply.text.clone(),
            calls: reply.calls.clone(),
        });
        for c in &reply.calls {
            let method = super::tools::method_name(&c.name);
            self.entries.push(Entry::Call(CallRow {
                id: c.id.clone(),
                ask: approval_for(&method, &c.arguments),
                method,
                args: c.arguments.clone(),
                state: CallState::Waiting,
                result: None,
                images: Vec::new(),
            }));
            self.todo.push_back((c.clone(), self.entries.len() - 1));
        }
        if reply.calls.is_empty() {
            if reply.finish == "length" {
                self.entries
                    .push(Entry::Notice("The answer was cut off at the model's length limit".into()));
            }
        } else {
            self.resume = true;
        }
    }

    /// The call to run or ask about next: its tool call and its row.
    pub fn front(&self) -> Option<(&ToolCall, &CallRow)> {
        let (call, at) = self.todo.front()?;
        match &self.entries[*at] {
            Entry::Call(row) => Some((call, row)),
            _ => None,
        }
    }

    /// Ends the front call with `state` and `result`: the model gets the
    /// result (cut to [`MAX_RESULT`]) at its next step.
    pub fn finish_call(&mut self, state: CallState, result: String) {
        let Some((call, at)) = self.todo.pop_front() else {
            return;
        };
        // The pictures are read from the whole result: a cut one may
        // have lost its end.
        let images = if state == CallState::Done { images_in(&result) } else { Vec::new() };
        let result = cut(&result, MAX_RESULT);
        if let Entry::Call(row) = &mut self.entries[at] {
            row.state = state;
            row.result = Some(result.clone());
            row.images = images;
        }
        self.messages.push(Message::ToolResult {
            call_id: call.id,
            content: result,
        });
    }

    fn take_resume(&mut self) -> bool {
        if self.resume && self.todo.is_empty() && self.running.is_none() {
            self.resume = false;
            return true;
        }
        false
    }

    /// Ends the turn on a failure. A cancel is a notice, not an error.
    pub fn fail(&mut self, e: AiError) {
        self.resume = false;
        self.start_due = false;
        self.live.clear();
        self.skip_calls("the turn ended before this call ran");
        match e {
            AiError::Cancelled => self.entries.push(Entry::Notice("Stopped".into())),
            e => {
                let what = match &e {
                    AiError::Unauthenticated(_) => "The chat has no key",
                    AiError::Quota(_) => "The chat hit its limit",
                    AiError::BadRequest(_) => "The chat could not send that",
                    _ => "The chat failed",
                };
                self.error = Some((what.to_owned(), e.message()));
            }
        }
    }

    /// Stops the turn: the model's answer is dropped, the calls not run
    /// are denied. The partial text stays.
    pub fn stop_now(&mut self) {
        if let Some(r) = self.running.take() {
            r.cancel.store(true, Ordering::Relaxed);
        }
        self.decision = None;
        self.resume = false;
        self.start_due = false;
        if !self.live.trim().is_empty() {
            let text = std::mem::take(&mut self.live);
            self.entries.push(Entry::Assistant(text));
        }
        self.live.clear();
        self.skip_calls("stopped by the owner");
        if !matches!(self.entries.last(), Some(Entry::Notice(_))) {
            self.entries.push(Entry::Notice("Stopped".into()));
        }
    }

    /// Denies every call still queued, so the history stays well formed.
    fn skip_calls(&mut self, why: &str) {
        while !self.todo.is_empty() {
            self.finish_call(CallState::Denied, why.to_owned());
        }
    }

    /// One entry as `chat.history` shows it.
    pub fn entry_json(&self, i: usize) -> Value {
        match &self.entries[i] {
            Entry::User(t) => json!({"i": i, "role": "user", "text": t}),
            Entry::Assistant(t) => json!({"i": i, "role": "assistant", "text": t}),
            Entry::Notice(t) => json!({"i": i, "role": "notice", "text": t}),
            Entry::Call(c) => json!({
                "i": i,
                "role": "call",
                "id": c.id,
                "method": c.method,
                "args": c.args,
                "state": c.state.id(),
                "result": c.result,
                "asks": c.ask,
                "failure": c.failure(),
                "images": c.images,
            }),
        }
    }
}
