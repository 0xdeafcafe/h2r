//! Read-only script sampling for the visible Scripts pane. The control
//! connection stays free for Play. One bounded read is outstanding at a
//! time, and the UI consumes it without waiting.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use agent_proto::{At, Boundary, Client, Endpoint, discover::MapMatch, method};
use serde_json::Value;

use super::{App, script_live::{At as Place, Global, Live, Thread}};
use crate::play::{pair, world_cut::{self, Cut}};

const EVERY: Duration = Duration::from_secs(1);
const TIMEOUT: Duration = Duration::from_secs(2);
const READING: &str = "Reading scripts from the game";
const NOT_HERE: &str = "Play this level to see its script values";
const CHANGED: &str = "The game has changed level";
const PAUSED: &str = "Resume the game to read script values";

/// Invalidate on a new document even if the second level has the same
/// internal name. Cut changes when Play starts the level again.
#[derive(Clone, PartialEq, Eq)]
struct Source {
    world: u64,
    endpoint: Endpoint,
    map: String,
    cut: Cut,
    epoch: Option<u64>,
}

impl Source {
    fn current(app: &App) -> Result<(Self, bool), &'static str> {
        let (endpoint, paused) = crate::api::preview::paired(app).map_err(|_| NOT_HERE)?;
        let link = &app.pairing;
        let status = link.published.as_ref().ok_or(NOT_HERE)?;
        let map = status["map"].as_str().ok_or(NOT_HERE)?;
        if !app.session.is_open() || pair::map_match(app, Some(map)) != MapMatch::Same {
            return Err(NOT_HERE);
        }
        if link.cut.waiting() || status["phase"] == "loading" {
            return Err("Waiting for the level to open");
        }
        Ok((Source {
            world: app.session.world_rev(),
            endpoint,
            map: map.to_owned(),
            cut: link.cut.clone(),
            epoch: link.stream_map["epoch"].as_u64(),
        }, paused))
    }
}

struct Sample {
    tick: Option<u64>,
    globals_tick: Option<u64>,
    threads: Vec<Thread>,
    globals: Vec<Global>,
    /// What the calls since the last reading answered, oldest first.
    answers: Vec<Answered>,
}

/// A call's name and arguments, and what it answered.
type Answered = ((String, Vec<String>), String);

#[derive(Debug)]
struct Fault {
    note: &'static str,
    detail: String,
    discard: bool,
}

type Answer = Result<Sample, Fault>;

fn failed(detail: impl ToString) -> Fault {
    Fault { note: "Could not read the game's script values", detail: detail.to_string(), discard: false }
}

fn stamp(reply: &Value, map: &str) -> Result<At, Fault> {
    let at: At = serde_json::from_value(reply["at"].clone()).map_err(failed)?;
    if MapMatch::of(Some(map), at.map.as_deref()) != MapMatch::Same || !world_cut::in_level(&at) {
        return Err(Fault { note: CHANGED, detail: "The reading is for another map or a load".into(), discard: true });
    }
    if at.boundary != Boundary::Tick {
        return Err(failed("The game has not reached a tick boundary"));
    }
    Ok(at)
}

fn parse(map: &str, threads: Value, globals: Value) -> Answer {
    let first = stamp(&threads, map)?;
    let last = stamp(&globals, map)?;
    if first.activation != last.activation || last.map_ticks < first.map_ticks || last.ticks < first.ticks {
        return Err(Fault { note: CHANGED, detail: "The level restarted during the read".into(), discard: true });
    }
    let mut tasks = Vec::new();
    for row in threads["threads"].as_array().ok_or_else(|| failed("Missing thread list"))? {
        // Transient evaluator slots have neither a script nor a kind.
        let Some(name) = row["script"].as_str() else { continue };
        tasks.push(Thread {
            name: name.into(),
            kind: row["kind"].as_str().unwrap_or_default().into(),
            wake: row["wake"].as_i64().ok_or_else(|| failed("Missing wake tick"))?,
            slot: row["slot"].as_u64().ok_or_else(|| failed("Missing thread slot"))?,
            // A game from before it says neither.
            at: row["at"]["token"].as_u64().and_then(|token| Some(Place {
                token: u32::try_from(token).ok()?,
                within: row["at"]["within"].as_str()?.to_owned(),
            })),
            held: row["held"].as_bool().unwrap_or(false),
        });
    }
    let mut values = Vec::new();
    for row in globals["globals"].as_array().ok_or_else(|| failed("Missing global list"))? {
        let cell = &row["value"];
        let ty = row["type"].as_str().unwrap_or_default();
        let value = match ty {
            "boolean" => cell["boolean"].as_bool().map(|b| b.to_string()),
            "short" | "long" => cell["number"].as_i64().map(|n| n.to_string()),
            "real" => cell["real"].as_f64().map(|n| (n as f32).to_string()),
            _ => None,
        };
        // Non-scalar cells expose bits, not values the editor can name.
        if let (Some(name), Some(value)) = (row["name"].as_str(), value) {
            values.push(Global { name: name.into(), ty: ty.into(), value });
        }
    }
    Ok(Sample { tick: first.tick, globals_tick: last.tick, threads: tasks, globals: values, answers: Vec::new() })
}

/// What the traced calls answered, and the call to ask from next.
fn answers(reply: &Value) -> (Vec<Answered>, u64) {
    let mut out = Vec::new();
    for row in reply["calls"].as_array().into_iter().flatten() {
        let (Some(name), Some(args)) = (row["builtin"].as_str(), row["args"].as_array()) else { continue };
        let value = match &row["result"]["value"] {
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => n.to_string(),
            Value::String(s) if row["result"]["type"] != "handle" => s.clone(),
            _ => continue,
        };
        let args = args.iter().map(|a| a.as_str().map_or_else(|| a.to_string(), str::to_owned)).collect();
        out.push(((name.to_owned(), args), value));
    }
    (out, reply["next"].as_u64().unwrap_or_default())
}

fn connect(endpoint: &Endpoint) -> Result<(Client, Option<crate::play::link::LabHold>), Fault> {
    let (mut client, relay) = if matches!(endpoint, Endpoint::Lab { .. }) {
        let (client, relay) = crate::play::link::lab_client(endpoint, TIMEOUT).map_err(failed)?;
        (client, Some(relay))
    } else {
        (Client::connect_with_timeout(endpoint, Some(TIMEOUT)).map_err(failed)?, None)
    };
    client.set_timeout(Some(TIMEOUT)).map_err(failed)?;
    let methods = client.call(method::METHODS, Value::Null).map_err(failed)?;
    for method in ["hs.threads", "hs.globals"] {
        if !methods.as_array().is_some_and(|available| available.iter().any(|name| name == method)) {
            return Err(Fault { note: "This game cannot report script values", detail: format!("Missing {method}"), discard: false });
        }
    }
    Ok((client, relay))
}

/// The most calls one reading takes.
const CALLS: u32 = 512;

fn read(client: &mut Client, map: &str, since: &mut u64) -> Answer {
    let threads = client.call("hs.threads", Value::Null).map_err(failed)?;
    let globals = client.call("hs.globals", Value::Null).map_err(failed)?;
    let mut sample = parse(map, threads, globals)?;
    // The values beside the lines are extra: a game that keeps no trace
    // still says where its scripts are.
    if let Ok(calls) = client.call("hs.calls", serde_json::json!({"since": *since, "limit": CALLS})) {
        (sample.answers, *since) = answers(&calls);
    }
    Ok(sample)
}

#[derive(Default)]
pub(crate) struct Sampler {
    source: Option<Source>,
    waiting: Option<Receiver<Answer>>,
    worker: Option<Sender<Sender<Answer>>>,
    asked: Option<Instant>,
    received: Option<Instant>,
}

impl Sampler {
    /// Keep a reader while the pane is visible. The idle timeout closes
    /// the socket and any relay even if the user switches documents.
    fn request(&mut self, source: Source) -> Result<(), Fault> {
        let (tx, rx) = mpsc::channel();
        if self.worker.as_ref().is_none_or(|w| w.send(tx.clone()).is_err()) {
            let (request, more) = mpsc::channel::<Sender<Answer>>();
            std::thread::Builder::new().name("script-values".into()).spawn(move || {
                let (mut client, _relay) = match connect(&source.endpoint) {
                    Ok(pair) => pair,
                    Err(why) => {
                        let _ = tx.send(Err(why));
                        return;
                    }
                };
                let mut answer = tx;
                let mut since = 0;
                loop {
                    let result = read(&mut client, &source.map, &mut since);
                    let failed = result.is_err();
                    if answer.send(result).is_err() || failed {
                        return;
                    }
                    let Ok(next) = more.recv_timeout(Duration::from_secs(5)) else { return };
                    answer = next;
                }
            }).map_err(failed)?;
            self.worker = Some(request);
        }
        self.waiting = Some(rx);
        Ok(())
    }
}

impl Live {
    fn reset(&mut self, source: Option<Source>, note: &'static str) {
        *self = Self::default();
        self.sampler.source = source;
        self.note = note;
    }

    fn received(&mut self, answer: Answer, now: Instant) {
        self.pending = false;
        self.sampler.waiting = None;
        match answer {
            Ok(sample) => {
                // A reply may have sat in a hidden pane's queue.
                let at = self.sampler.asked.unwrap_or(now);
                self.sampler.received = Some(at);
                self.stale = now.saturating_duration_since(at) > EVERY + TIMEOUT;
                self.tick = sample.tick;
                self.globals_tick = sample.globals_tick;
                self.threads = sample.threads;
                self.globals = sample.globals;
                self.answers.extend(sample.answers);
                self.detail = None;
                self.note = "From the running game";
            }
            Err(fault) => {
                if fault.discard {
                    self.reset(None, CHANGED);
                }
                self.stale = self.sampler.received.is_some();
                self.detail = Some(fault.detail);
                self.note = fault.note;
            }
        }
    }

    /// Called only from the visible pane. Dropping the receiver on a change
    /// of source also discards a late reply from the previous game.
    pub(crate) fn update(&mut self, app: &mut App) {
        let (source, paused) = match Source::current(app) {
            Ok(pair) => pair,
            Err(note) => return self.reset(None, note),
        };
        self.update_source(app, source, paused, Instant::now());
    }

    fn update_source(&mut self, app: &mut App, source: Source, paused: bool, now: Instant) {
        if self.sampler.source.as_ref() != Some(&source) {
            self.reset(Some(source.clone()), READING);
        }
        if self.held && self.sampler.received.is_some() {
            self.sampler.waiting = None;
            self.sampler.worker = None;
            self.pending = false;
            self.sampler.asked = None;
            self.note = "Values held";
            return;
        }
        self.held = false;
        // A game a stop holds answers as it stands: that is when its values
        // are wanted most.
        let held = self.threads.iter().any(|t| t.held) || app.scripts.debug.any();
        if paused && !held {
            self.pending = false;
            self.sampler.waiting = None;
            self.sampler.worker = None;
            self.stale = self.sampler.received.is_some();
            self.note = PAUSED;
            return;
        }
        if self.sampler.received.is_some_and(|at| now.saturating_duration_since(at) > EVERY + TIMEOUT) {
            self.stale = true;
        }
        if let Some(waiting) = &self.sampler.waiting {
            let answer = match waiting.try_recv() {
                Ok(answer) => answer,
                Err(TryRecvError::Disconnected) => Err(failed("The reader stopped")),
                Err(TryRecvError::Empty) => return,
            };
            self.received(answer, now);
            return;
        }
        if self.sampler.asked.is_some_and(|asked| now.saturating_duration_since(asked) < EVERY) {
            return;
        }
        app.pairing.reads_game(now);
        self.sampler.asked = Some(now);
        if let Err(why) = self.sampler.request(source) {
            self.received(Err(why), now);
            return;
        }
        self.pending = true;
        self.note = READING;
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use super::*;

    fn replies() -> (Value, Value) {
        let at = json!({
            "tick": 100, "ticks": 146, "map_ticks": 100, "present": 101, "activation": 1,
            "map":"03a_oldmombasa", "mode":"campaign", "phase":"gameplay", "paused":false, "boundary":"tick"
        });
        let first = json!({"at":at, "threads":[
            {"slot":2,"script":"e1_main","kind":"dormant","wake":-2},
            {"slot":4,"script":null,"kind":null,"wake":0}
        ]});
        let mut last = json!({"at":at, "globals":[
            {"name":"door","type":"boolean","value":{"bits":1,"boolean":true}},
            {"name":"count","type":"short","value":{"bits":65534,"number":-2}},
            {"name":"time","type":"real","value":{"real":1.5}},
            {"name":"ref","type":"script","value":{"bits":0}}
        ]});
        last["at"]["tick"] = 101.into();
        last["at"]["map_ticks"] = 101.into();
        last["at"]["ticks"] = 147.into();
        (first, last)
    }

    #[test]
    fn only_named_threads_and_typed_scalar_values_are_shown() {
        let (first, last) = replies();
        let data = parse("03a_oldmombasa", first, last).unwrap();
        assert_eq!((data.tick, data.globals_tick), (Some(100), Some(101)));
        assert_eq!(data.threads, [Thread { name: "e1_main".into(), kind: "dormant".into(), slot: 2, wake: -2, at: None, held: false }]);
        assert_eq!(data.globals.iter().map(|g| g.value.as_str()).collect::<Vec<_>>(), ["true", "-2", "1.5"]);
    }

    #[test]
    fn a_thread_says_where_it_is_and_the_newest_answer_of_a_call_stands() {
        let (mut first, last) = replies();
        first["threads"][0]["at"] = json!({"token": 7, "line": 4, "within": "e1_wait"});
        first["threads"][0]["held"] = json!(true);
        let data = parse("03a_oldmombasa", first, last).unwrap();
        assert_eq!(data.threads[0].at, Some(Place { token: 7, within: "e1_wait".into() }));
        assert!(data.threads[0].held);
        let row = |n: i64| json!({"builtin": "ai_living_count", "args": ["reds"], "result": {"type": "short", "value": n}});
        let (all, next) = answers(&json!({"calls": [row(5), row(3), {"builtin": "wake", "args": ["b"], "result": null}], "next": 9}));
        assert_eq!((all.len(), next), (2, 9));
        let mut live = Live::default();
        live.answers.extend(all);
        let call = script_steps::calls("(script dormant a (sleep_until (<= (ai_living_count Reds) 3)))").remove(0);
        assert_eq!(live.answer(&call).as_deref(), Some("3 alive"));
    }

    #[test]
    fn a_restart_load_or_slice_cannot_supply_a_partial_reading() {
        for (field, value) in [("activation", json!(2)), ("map", json!("other")), ("phase", json!("loading")), ("boundary", json!("slice"))] {
            let (first, mut last) = replies();
            last["at"][field] = value;
            assert!(parse("03a_oldmombasa", first, last).is_err(), "{field}");
        }
    }

    #[test]
    fn held_values_survive_an_update_but_never_a_change_of_level() {
        let (first, last) = replies();
        let mut app = App::new();
        let mut live = Live::default();
        let now = Instant::now();
        let mut source = Source {
            endpoint: Endpoint::parse("tcp://127.0.0.1:8900").unwrap(),
            map: "03a_oldmombasa".into(),
            world: 1,
            epoch: Some(12),
            cut: Cut::default(),
        };
        live.reset(Some(source.clone()), READING);
        live.received(parse(&source.map, first, last), now);
        live.held = true;
        live.update_source(&mut app, source.clone(), true, now + Duration::from_secs(8));
        assert_eq!(live.tick, Some(100));
        assert!(!live.stale);
        source.world += 1;
        live.update_source(&mut app, source, true, now + Duration::from_secs(9));
        assert!(!live.held);
        assert!(live.globals.is_empty() && live.threads.is_empty() && live.tick.is_none());
    }

    #[test]
    fn late_or_failed_reads_never_look_fresh() {
        let (first, last) = replies();
        let mut live = Live::default();
        let now = Instant::now();
        live.sampler.asked = Some(now);
        live.received(parse("03a_oldmombasa", first, last), now + Duration::from_secs(8));
        assert!(live.stale);
        live.received(Err(failed("Lost connection")), now + Duration::from_secs(9));
        assert!(live.stale);
        assert_eq!(live.tick, Some(100));
        assert_eq!(live.detail.as_deref(), Some("Lost connection"));
    }
}
