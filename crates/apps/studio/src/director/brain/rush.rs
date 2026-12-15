//! [`RushBrain`]: the Director's model, a Rush session on the owner's
//! Claude or Codex (docs/apps/studio/director.md, "The Rush conversation").
//!
//! Every `rush` command goes through the shared [`Runner`]; nothing here
//! builds a process, opens a socket or calls a model API. The model acts
//! by calling `director.act` on the director socket; this type only sends
//! it text and learns when its turns end.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::Value;

use super::text::first_message;
use super::{Brain, BrainError, BrainEvent, Push, Word};
use crate::app::chat_session::{self, Harness, new_session_id, send_args, short_id};
use crate::app::rush_run::{
    Invocation, Runner, SessionSpec, interrupt_args, path_env, read_args, stop_args, wait_args,
};

/// The seconds one `rush session wait` waits before it reports nothing.
const WAIT_S: u64 = 30;
/// The pause after a wait that reported nothing, so a runner that answers
/// at once does not spin.
const IDLE_PAUSE: Duration = Duration::from_millis(20);
/// Codex runs in its full-access mode: Rush surfaces no permission request
/// for it in any mode, and `read-only` blocks the socket.
pub(crate) const CODEX_MODE: &str = "full-access";

/// What a run's session needs to start.
#[derive(Clone, Debug)]
pub struct StartSpec {
    pub run_id: String,
    pub agent: Harness,
    pub model: String,
    pub effort: String,
    /// The director socket (`H2_STUDIO`).
    pub socket: PathBuf,
    /// This executable (`H2_STUDIO_EDITOR`).
    pub editor: PathBuf,
    /// `<data>/studio/director`: holds `first.md` and the empty `session` folder.
    pub dir: PathBuf,
    /// The kit's catalogue as JSON.
    pub catalogue: Value,
    /// The first plan as JSON.
    pub plan: Value,
    /// The map's places, one line each (`places::line`).
    pub places: Vec<String>,
}

/// State the threads share with the brain.
#[derive(Default)]
struct Shared {
    events: Mutex<VecDeque<BrainEvent>>,
    /// The session is gone: a wait said so, or a send failed for good.
    gone: AtomicBool,
    /// Set by `stop`; the threads leave their loops.
    stopping: AtomicBool,
    /// The last send's failure, handed to the next push.
    send_error: Mutex<Option<String>>,
}

impl Shared {
    fn emit(&self, e: BrainEvent) {
        self.events.lock().unwrap().push_back(e);
    }
}

pub struct RushBrain {
    id: String,
    rush: PathBuf,
    env: Vec<(String, String)>,
    run: Runner,
    shared: Arc<Shared>,
    tx: Option<Sender<String>>,
    sender: Option<JoinHandle<()>>,
    watcher: Option<JoinHandle<()>>,
    stopped: bool,
    pub(crate) stop_confirmed: bool,
}

impl RushBrain {
    /// Writes the first message to `<dir>/first.md`, makes the empty session
    /// folder, runs `rush session start` and starts the two threads.
    pub fn start(rush: PathBuf, run: Runner, spec: StartSpec) -> Result<RushBrain, BrainError> {
        let cwd = spec.dir.join("session");
        let prompt = spec.dir.join("first.md");
        std::fs::create_dir_all(&cwd).map_err(|e| BrainError::Send(e.to_string()))?;
        std::fs::write(
            &prompt,
            first_message(&spec.catalogue, &spec.plan, &spec.places, &spec.run_id),
        )
        .map_err(|e| BrainError::Send(e.to_string()))?;

        let session = SessionSpec {
            id: new_session_id(),
            cwd,
            agent: Some(spec.agent),
            name: "Director".to_owned(),
            prompt: Some(prompt),
            meta: vec![
                "studio=director".to_owned(),
                format!("studioRun={}", spec.run_id),
            ],
            env: vec![
                ("H2_STUDIO".into(), spec.socket.display().to_string()),
                ("H2_STUDIO_EDITOR".into(), spec.editor.display().to_string()),
                ("H2_STUDIO_CHAT".into(), "director".into()),
                ("H2_DIRECTOR_RUN".into(), spec.run_id.clone()),
            ],
            model: Some(spec.model),
            effort: Some(spec.effort),
            // Claude is left unset until it is probed.
            permission_mode: match spec.agent {
                Harness::Codex => Some(CODEX_MODE.to_owned()),
                Harness::Claude => None,
            },
        };
        Self::launch(rush, run, session)
    }

    /// Shared Rush transport. Each game type supplies its own prompt,
    /// working directory, session metadata and restricted tool socket.
    pub(crate) fn launch(rush: PathBuf, run: Runner, session: SessionSpec) -> Result<Self, BrainError> {
        let id = session.id.clone();
        let env = path_env(&rush);
        match run(&Invocation::new(&rush, session.args(), &env)) {
            Ok((true, _)) => {}
            Ok((false, out)) => return Err(start_error(&out)),
            Err(e) => return Err(BrainError::Send(e.to_string())),
        }

        let shared = Arc::new(Shared::default());
        let (tx, rx) = mpsc::channel::<String>();
        let sender = {
            let (run, shared) = (run.clone(), shared.clone());
            let (rush, env, id) = (rush.clone(), env.clone(), id.clone());
            thread::spawn(move || {
                for text in rx {
                    if shared.stopping.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Err(f) = send(&run, &rush, &env, &id, text) {
                        *shared.send_error.lock().unwrap() = Some(f);
                    }
                }
            })
        };
        let watcher = {
            let (run, shared) = (run.clone(), shared.clone());
            let (rush, env, id) = (rush.clone(), env.clone(), id.clone());
            thread::spawn(move || watch(&run, &shared, &rush, &env, &id))
        };
        Ok(RushBrain {
            id,
            rush,
            env,
            run,
            shared,
            tx: Some(tx),
            sender: Some(sender),
            watcher: Some(watcher),
            stopped: false,
            stop_confirmed: false,
        })
    }

    /// The session's id as `rush` takes it.
    pub fn session(&self) -> String {
        short_id(&self.id)
    }

    /// Incursion already has a dedicated sender and a latest-only mailbox.
    /// Wait for Rush's acknowledgement there, so the trace reflects delivery.
    pub(crate) fn send_now(&self, text: String) -> Result<(), String> {
        if self.stopped || self.shared.gone.load(Ordering::SeqCst) {
            return Err("The Director session ended".into());
        }
        send(&self.run, &self.rush, &self.env, &self.id, text)
    }

    fn run_plain(&self, args: Vec<String>) {
        // A failed interrupt or stop leaves nothing to do; the run goes on
        // by policy.
        let _ = (self.run)(&Invocation::new(&self.rush, args, &self.env));
    }
}

fn send(run: &Runner, rush: &Path, env: &[(String, String)], id: &str, text: String) -> Result<(), String> {
    let mut inv = Invocation::new(rush, send_args(id), env);
    inv.input = Some(text);
    match run(&inv) {
        Ok((true, _)) => Ok(()),
        Ok((false, out)) => Err(out),
        Err(e) => Err(e.to_string()),
    }
}

/// The turn-end watcher: `wait --until turn` until the session is gone or
/// the brain stops. Exit 0 is a turn end, 2 is nothing in the time, 3 is
/// the session gone.
fn watch(run: &Runner, shared: &Shared, rush: &Path, env: &[(String, String)], id: &str) {
    let mut since = 0u64;
    // Rush keeps no conversation it can read for some harnesses (Codex):
    // the first answer that says so is reported, and no later turn asks.
    let mut readable = true;
    while !shared.stopping.load(Ordering::SeqCst) {
        let inv = Invocation::new(rush, wait_args(id, "turn", since, WAIT_S), env);
        match run(&inv) {
            Ok((true, out)) => {
                if let Some(turn) = turn_of(&out) {
                    since = turn;
                } else {
                    since += 1;
                }
                let reply = reply_of(run, rush, env, id);
                if readable {
                    let words = words_of(run, rush, env, id);
                    readable = !words.as_ref().is_err_and(|e| e.contains(NO_CONVERSATION));
                    shared.emit(BrainEvent::Words(words));
                }
                shared.emit(BrainEvent::TurnEnded { reply });
            }
            Ok((false, out)) if is_timeout(&out) => thread::sleep(IDLE_PAUSE),
            Ok((false, _)) | Err(_) => {
                shared.gone.store(true, Ordering::SeqCst);
                if !shared.stopping.load(Ordering::SeqCst) {
                    shared.emit(BrainEvent::Gone);
                }
                return;
            }
        }
    }
}

/// What `rush session read` answers for a session whose harness keeps no
/// conversation Rush can read.
const NO_CONVERSATION: &str = "no conversation rush can read";

/// `turn` of a `wait --json` answer.
fn turn_of(out: &str) -> Option<u64> {
    serde_json::from_str::<Value>(out).ok()?.get("turn")?.as_u64()
}

/// Exit 2 prints `{"error":"nothing happened in 30s"}`.
fn is_timeout(out: &str) -> bool {
    out.contains("nothing happened")
}

/// The reply's first line: `rush session info --json`, field `detail`.
/// (`wait`'s `lastReply` is empty for Codex.)
fn reply_of(run: &Runner, rush: &Path, env: &[(String, String)], id: &str) -> String {
    let inv = Invocation::new(rush, chat_session::info_args(id), env);
    let Ok((true, out)) = run(&inv) else {
        return String::new();
    };
    serde_json::from_str::<Value>(&out)
        .ok()
        .and_then(|v| v.get("detail")?.as_str().map(str::to_owned))
        .and_then(|d| d.lines().next().map(|l| l.trim().to_owned()))
        .unwrap_or_default()
}

/// `rush session read <id> --last 1 --json`: `{"entries":[{"at","who",
/// "text","tool","turn"}]}`. A failed read is the text of why.
fn words_of(
    run: &Runner,
    rush: &Path,
    env: &[(String, String)],
    id: &str,
) -> Result<Vec<Word>, String> {
    let inv = Invocation::new(rush, read_args(id, 1), env);
    let out = match run(&inv) {
        Ok((true, out)) => out,
        Ok((false, out)) => return Err(format!("rush session read: {}", out.trim())),
        Err(e) => return Err(format!("rush session read: {e}")),
    };
    parse_words(&out)
}

/// The entries of a `session read --json` answer.
pub fn parse_words(out: &str) -> Result<Vec<Word>, String> {
    let v: Value = serde_json::from_str(out).map_err(|e| format!("rush session read: {e}"))?;
    let entries = v
        .get("entries")
        .and_then(Value::as_array)
        .ok_or("rush session read: no entries")?;
    let str_of = |e: &Value, k: &str| e.get(k).and_then(Value::as_str).map(str::to_owned);
    let first = |e: &Value, ks: &[&str]| ks.iter().find_map(|k| e.get(*k).cloned());
    Ok(entries
        .iter()
        .map(|e| Word {
            at_unix_ms: str_of(e, "at").and_then(|a| iso_unix_ms(&a)),
            role: str_of(e, "who").unwrap_or_default(),
            text: str_of(e, "text"),
            tool: str_of(e, "tool"),
            args: first(e, &["args", "input"]),
            result: first(e, &["result", "output"]),
        })
        .collect())
}

/// "2026-12-14T06:35:43.713Z" as Unix milliseconds.
pub fn iso_unix_ms(s: &str) -> Option<u64> {
    let (date, time) = s.trim_end_matches('Z').split_once('T')?;
    let mut d = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut t = time.split(':');
    let h = t.next()?.parse::<u64>().ok()?;
    let mi = t.next()?.parse::<u64>().ok()?;
    let sec = t.next()?;
    let (whole, frac) = sec.split_once('.').unwrap_or((sec, ""));
    let whole = whole.parse::<u64>().ok()?;
    let ms = format!("{frac:0<3}")[..3].parse::<u64>().ok()?;
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let days = u64::try_from(days).ok()?;
    Some(((days * 24 + h) * 60 + mi) * 60_000 + whole * 1000 + ms)
}

fn start_error(out: &str) -> BrainError {
    let low = out.to_lowercase();
    if low.contains("not logged in") || low.contains("sign in") || low.contains("signed out") {
        BrainError::SignedOut
    } else {
        BrainError::Send(out.to_owned())
    }
}

impl Brain for RushBrain {
    fn push(&mut self, p: &Push) -> Result<(), BrainError> {
        if self.stopped || self.shared.gone.load(Ordering::SeqCst) {
            return Err(BrainError::Gone);
        }
        if let Some(e) = self.shared.send_error.lock().unwrap().take() {
            return Err(BrainError::Send(e));
        }
        match &self.tx {
            Some(tx) if tx.send(p.text.clone()).is_ok() => Ok(()),
            _ => Err(BrainError::Gone),
        }
    }

    fn poll(&mut self) -> Vec<BrainEvent> {
        self.shared.events.lock().unwrap().drain(..).collect()
    }

    fn interrupt(&mut self) {
        if !self.stopped {
            self.run_plain(interrupt_args(&self.id));
        }
    }

    fn stop(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        self.shared.stopping.store(true, Ordering::SeqCst);
        self.stop_confirmed = matches!(
            (self.run)(&Invocation::new(&self.rush, stop_args(&self.id), &self.env)),
            Ok((true, _))
        );
        // Closing the channel ends the sender; the stop ends a wait in flight.
        self.tx = None;
        for h in [self.sender.take(), self.watcher.take()].into_iter().flatten() {
            let _ = h.join();
        }
    }
}

impl Drop for RushBrain {
    fn drop(&mut self) {
        self.stop();
    }
}
