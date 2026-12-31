//! One answer from a program that is a list of lines. No test here starts a
//! real one.

use std::collections::VecDeque;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::super::connect::Links;
use super::super::pipe::Start;
use super::super::tests::{done, init, sent_text, text, uses};
use super::*;

/// What a program says to a line it is told: which start of it this is, and
/// the line.
pub(crate) type Reply = Arc<dyn Fn(usize, &Value) -> Vec<Value> + Send + Sync>;

#[derive(Default)]
struct Seen {
    started: Vec<Start>,
    told: Vec<(usize, Value)>,
}

/// The programs an App starts, in the place of real ones.
#[derive(Clone, Default)]
pub(crate) struct Programs {
    seen: Arc<Mutex<Seen>>,
    interrupted: Arc<AtomicUsize>,
}

struct Scripted {
    n: usize,
    reply: Reply,
    programs: Programs,
    says: VecDeque<Came>,
}

impl Pipe for Scripted {
    fn write(&mut self, line: &str) -> Result<(), String> {
        let line: Value = serde_json::from_str(line).unwrap();
        self.says.extend((self.reply)(self.n, &line).into_iter().map(|l| Came::Line(l.to_string())));
        self.programs.seen.lock().unwrap().told.push((self.n, line));
        Ok(())
    }
    fn read(&mut self) -> Option<Came> {
        self.says.pop_front()
    }
    fn interrupt(&mut self) {
        self.programs.interrupted.fetch_add(1, Ordering::Relaxed);
    }
}

impl Programs {
    /// Every program `app` starts from now on answers with `reply`.
    pub fn install(app: &mut App, reply: Reply) -> Programs {
        let programs = Programs::default();
        let theirs = programs.clone();
        app.assistant.links = Links::with(Machine {
            start: Arc::new(move |start| {
                let mut seen = theirs.seen.lock().unwrap();
                seen.started.push(start.clone());
                let n = seen.started.len() - 1;
                Ok(Box::new(Scripted { n, reply: reply.clone(), programs: theirs.clone(), says: VecDeque::new() }) as Box<dyn Pipe>)
            }),
            ..Machine::signed_in_stand_in()
        });
        programs
    }

    pub fn started(&self) -> Vec<Start> {
        self.seen.lock().unwrap().started.clone()
    }

    /// The lines start `n` was told.
    pub fn told(&self, n: usize) -> Vec<Value> {
        self.seen.lock().unwrap().told.iter().filter(|(of, _)| *of == n).map(|(_, line)| line.clone()).collect()
    }
}

/// An answer as Claude gives one that has a shape.
pub(crate) fn shaped(answer: &Value) -> Vec<Value> {
    vec![init("s1"), uses("t1", SHAPED, answer.clone()), done()]
}

fn bench(reply: Reply) -> (App, Programs, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new();
    app.set_data_root(dir.path().to_owned());
    let programs = Programs::install(&mut app, reply);
    (app, programs, dir)
}

/// An even number is what is wanted.
fn even(text: &str) -> Result<u64, String> {
    let n = serde_json::from_str::<Value>(text).ok().and_then(|v| v["n"].as_u64()).ok_or("It is no number")?;
    if n % 2 == 0 { Ok(n) } else { Err(format!("{n} is odd")) }
}

fn ask(once: &Once, stop: &AtomicBool) -> Result<u64, Over> {
    once.ask(&Message::text("An even number"), even, |why| format!("No: {why}"), stop)
}

#[test]
fn an_answer_is_asked_for_with_its_shape_and_no_tools() {
    let (mut app, programs, _dir) = bench(Arc::new(|_, _| shaped(&json!({"n": 4}))));
    let once = app.once(Choice::default(), json!({"type": "object"})).unwrap();
    assert_eq!(ask(&once, &AtomicBool::new(false)), Ok(4));
    let args = &programs.started()[0].args;
    for arg in [r#"--json-schema={"type":"object"}"#, "--tools=", "--no-session-persistence"] {
        assert!(args.iter().any(|a| a == arg), "{arg} in {args:?}");
    }
    let never = ["--resume", "--session-id", "--mcp-config", "--allowedTools"];
    assert!(!args.iter().any(|a| never.iter().any(|n| a.starts_with(n))), "{args:?}");
    assert!(app.assistant.list.is_empty(), "it is no conversation");
}

#[test]
fn an_answer_that_is_refused_is_asked_for_once_more_with_why() {
    let reply: Reply = Arc::new(|n, line| {
        let is_again = sent_text(line).starts_with("No: 3 is odd");
        let number = if is_again && n == 0 { 6 } else { 3 };
        // As text, as a program gives it that has no tool for it.
        vec![init("s1"), text("m1", &json!({"n": number}).to_string()), done()]
    });
    let (mut app, programs, _dir) = bench(reply);
    let once = app.once(Choice::default(), json!({})).unwrap();
    assert_eq!(ask(&once, &AtomicBool::new(false)), Ok(6));
    assert_eq!((programs.started().len(), programs.told(0).len()), (1, 2), "the same program is told why");
    // No third time.
    assert_eq!(ask(&once, &AtomicBool::new(false)), Err(Over::Failed("3 is odd".into())));
    assert_eq!(programs.told(1).len(), 2);
}

#[test]
fn a_stop_ends_it() {
    let (mut app, programs, _dir) = bench(Arc::new(|_, _| Vec::new()));
    let once = app.once(Choice::default(), json!({})).unwrap();
    assert_eq!(ask(&once, &AtomicBool::new(true)), Err(Over::Stopped));
    assert!(programs.started().is_empty(), "what was stopped before it began is not started");
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        let asked = s.spawn(|| ask(&once, &stop));
        while programs.started().is_empty() {
            std::thread::sleep(LOOK);
        }
        std::thread::sleep(3 * LOOK);
        stop.store(true, Ordering::Relaxed);
        assert_eq!(asked.join().unwrap(), Err(Over::Stopped));
    });
    assert_eq!(programs.interrupted.load(Ordering::Relaxed), 1);
}

#[test]
fn a_program_that_is_signed_out_says_where_to_go() {
    let refused = json!({"type": "assistant", "parent_tool_use_id": null, "error": "authentication_failed", "message": {"id": "m1", "content": []}});
    let (mut app, _, _dir) = bench(Arc::new(move |_, _| vec![refused.clone(), done()]));
    let once = app.once(Choice::default(), json!({})).unwrap();
    assert_eq!(ask(&once, &AtomicBool::new(false)), Err(Over::Failed("Claude is signed out. See Connections".into())));
}

#[test]
fn codex_answers_in_a_thread_that_is_not_kept() {
    let reply: Reply = Arc::new(|_, line| match line["method"].as_str() {
        Some("initialize") => vec![json!({"id": line["id"], "result": {}})],
        Some("thread/start") => vec![json!({"id": line["id"], "result": {"thread": {"id": "th1"}}})],
        Some("turn/start") => vec![
            json!({"id": line["id"], "result": {"turn": {"id": "tu1"}}}),
            json!({"method": "item/completed", "params": {"threadId": "th1", "item": {"type": "agentMessage", "id": "i1", "text": "{\"n\":2}"}}}),
            json!({"method": "turn/completed", "params": {"threadId": "th1", "turn": {"id": "tu1", "status": "completed"}}}),
        ],
        _ => Vec::new(),
    });
    let (mut app, programs, _dir) = bench(reply);
    let once = app.once(Choice::of("codex").unwrap(), json!({"type": "object"})).unwrap();
    assert_eq!(ask(&once, &AtomicBool::new(false)), Ok(2));
    let told = programs.told(0);
    let of = |method: &str| told.iter().find(|l| l["method"] == method).unwrap()["params"].clone();
    let thread = of("thread/start");
    assert_eq!((thread["sandbox"].as_str(), thread["approvalPolicy"].as_str()), (Some("read-only"), Some("never")));
    assert_eq!(thread["ephemeral"], true);
    assert_eq!(of("turn/start")["outputSchema"], json!({"type": "object"}));
}

#[test]
fn only_ollama_is_given_no_picture() {
    assert!(no_pictures(Choice::OLLAMA).is_some());
    assert!(Choice::ALL.into_iter().filter(|c| no_pictures(*c).is_none()).count() == 4);
}
