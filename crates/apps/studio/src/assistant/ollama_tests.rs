use std::sync::Mutex;

use super::*;

/// Bytes that come `n` at a time.
struct Drip<'a>(&'a [u8], usize);

impl Read for Drip<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let n = self.1.min(self.0.len()).min(out.len());
        out[..n].copy_from_slice(&self.0[..n]);
        self.0 = &self.0[n..];
        Ok(n)
    }
}

const CHAT: &str = "{\"message\":{\"role\":\"assistant\",\"content\":\"Pr\u{e9}ss \"},\"done\":false}\n\n{\"message\":{\"content\":\"**Ground**.\"},\"done\":false}\n{\"message\":{\"content\":\"\"},\"done\":true,\"done_reason\":\"stop\"}";

/// An Ollama that says `chats`, one for each request, and pulls `pull`.
#[derive(Default)]
struct Fake {
    models: Option<Vec<Model>>,
    chats: Mutex<VecDeque<&'static str>>,
    pull: &'static str,
    asked: Mutex<Vec<Value>>,
}

impl Server for Fake {
    fn models(&self) -> Option<Vec<Model>> {
        self.models.clone()
    }
    fn pull(&self, _: &str, each: &mut dyn FnMut(Value) -> bool) -> Result<(), String> {
        lines(Drip(self.pull.as_bytes(), 7), each)
    }
    fn chat(&self, body: &Value, each: &mut dyn FnMut(Value) -> bool) -> Result<(), String> {
        self.asked.lock().unwrap().push(body.clone());
        lines(Drip(self.chats.lock().unwrap().pop_front().unwrap().as_bytes(), 5), each)
    }
}

fn model(name: &str, tools: bool, away: bool) -> Model {
    Model { name: name.into(), tools, away }
}

/// Sends `question` and runs the child's half in place, until nobody has a
/// line left. What the panel is told.
fn asks(wire: &mut Ollama, fake: &Fake, question: &str) -> Vec<Event> {
    let mut todo: VecDeque<String> = wire.say(&Message::text(question)).unwrap().into();
    let mut events = Vec::new();
    while let Some(line) = todo.pop_front() {
        let mut said = Vec::new();
        let mut tool = |name: &str, with: &Value| Ok(json!({"text": format!("{name} {with}"), "data": null}));
        serve(&serde_json::from_str(&line).unwrap(), fake, &mut tool, &mut |v| {
            said.push(v.to_string());
            true
        });
        for line in said {
            let (now, back) = wire.read(&line);
            events.extend(now);
            todo.extend(back);
        }
    }
    events
}

fn wire(wanted: Option<&str>) -> Ollama {
    Ollama::new(&Setup { model: wanted.map(str::to_owned), ..super::super::tests::setup() })
}

#[test]
fn an_answer_is_read_line_by_line_however_it_is_cut() {
    for n in 1..CHAT.len() + 1 {
        let mut all = Vec::new();
        lines(Drip(CHAT.as_bytes(), n), &mut |v| {
            all.push(v["message"]["content"].as_str().unwrap().to_owned());
            true
        })
        .unwrap();
        assert_eq!(all, ["Pr\u{e9}ss ", "**Ground**.", ""], "{n} bytes at a time");
    }
    let mut n = 0;
    lines(CHAT.as_bytes(), &mut |_| {
        n += 1;
        false
    })
    .unwrap();
    assert_eq!(n, 1, "it goes on after it was told to stop");
}

#[test]
fn an_error_in_the_middle_and_half_a_line_are_said() {
    let why = lines(&b"{\"done\":false}\n{\"error\":\"model requires more system memory\"}\n"[..], &mut |_| true).unwrap_err();
    assert_eq!(why, "Ollama said: model requires more system memory");
    assert!(lines(&b"{\"message\":{\"con"[..], &mut |_| true).unwrap_err().contains("broke off"));
}

#[test]
fn the_first_model_with_tools_answers_unless_the_owner_chose_one() {
    let list = json!({"models": [
        {"name": "nomic-embed-text:latest", "capabilities": ["embedding"]},
        {"name": "gpt-oss:120b-cloud", "capabilities": ["completion", "tools"], "remote_host": "https://ollama.com:443"},
        {"name": "gemma3:4b", "capabilities": ["completion", "vision"]},
        {"name": "qwen3:latest"},
        {"name": "gone:1b"},
    ]});
    let all = models(&list, |name| (name == "qwen3:latest").then(|| json!(["completion", "tools"])));
    assert_eq!(all, [model("gpt-oss:120b-cloud", true, true), model("gemma3:4b", false, false), model("qwen3:latest", true, false)]);
    let name = |wanted| pick(&all, wanted).map(|m| m.name.as_str());
    assert_eq!(name(None), Some("qwen3:latest"), "never one that runs somewhere else");
    assert_eq!(name(Some("gpt-oss:120b-cloud")), Some("gpt-oss:120b-cloud"));
    assert_eq!(name(Some("qwen3")), Some("qwen3:latest"));
    assert_eq!(name(Some("llama3.2")), None, "another one is not taken quietly");
    assert_eq!(pick(&all[..2], None), None);
}

#[test]
fn a_conversation_goes_through_the_child_and_remembers() {
    let fake = Fake { models: Some(vec![model("qwen3:8b", true, false)]), chats: Mutex::new([CHAT, CHAT].into()), ..Fake::default() };
    let mut wire = wire(None);
    let events = asks(&mut wire, &fake, "How do I make a hill?");
    let more: String = events.iter().filter_map(|e| match e { Event::More { more, .. } => Some(more.as_str()), _ => None }).collect();
    assert_eq!(more, "Pr\u{e9}ss **Ground**.");
    assert!(matches!(&events[events.len() - 2..], [Event::Said { text, .. }, Event::Ended(End::Done)] if *text == more), "{events:?}");
    asks(&mut wire, &fake, "And then?");
    let asked = fake.asked.lock().unwrap();
    assert_eq!((&asked[0]["model"], &asked[0]["stream"]), (&json!("qwen3:8b"), &json!(true)));
    let roles = |n: usize| asked[n]["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(roles(0), ["system", "user"]);
    assert_eq!(roles(1), ["system", "user", "assistant", "user"]);
}

#[test]
fn a_tool_is_run_and_its_answer_goes_back() {
    let calls = "{\"message\":{\"content\":\"\",\"tool_calls\":[{\"function\":{\"name\":\"help\",\"arguments\":{\"query\":\"hill\"}}},{\"function\":{\"name\":\"look\",\"arguments\":{\"find\":\"ground\"}}},{\"function\":{\"name\":\"change\",\"arguments\":{}}}]},\"done\":false}\n{\"message\":{\"content\":\"\"},\"done\":true}\n";
    let fake = Fake { models: Some(vec![model("qwen3:8b", true, false)]), chats: Mutex::new([calls, CHAT].into()), ..Fake::default() };
    let events = asks(&mut wire(None), &fake, "How do I make a hill?");
    let used: Vec<_> = events.iter().filter_map(|e| match e { Event::Uses { tool, with, .. } => Some((tool.as_str(), with.clone())), _ => None }).collect();
    assert_eq!(used, [
        ("mcp__studio__help", json!({"query": "hill"})),
        ("mcp__studio__call", json!({"method": "spark.look", "params": {"find": "ground"}})),
    ], "it can only read");
    assert_eq!(events.iter().filter(|e| matches!(e, Event::Did { ok: true, .. })).count(), 2);
    let ids: Vec<_> = events.iter().filter_map(|e| match e { Event::Uses { id, .. } | Event::Did { id, .. } => Some(id), _ => None }).collect();
    assert!(ids[0] == ids[2] && ids[1] == ids[3], "a result is with another use: {ids:?}");
    assert!(events.ends_with(&[Event::Ended(End::Done)]));
    let asked = fake.asked.lock().unwrap();
    let said = asked[1]["messages"].as_array().unwrap();
    assert_eq!(said[2]["tool_calls"].as_array().unwrap().len(), 3);
    let tools: Vec<_> = said[3..].iter().map(|m| (m["role"].as_str().unwrap(), m["tool_name"].as_str().unwrap())).collect();
    assert_eq!(tools, [("tool", "change"), ("tool", "help"), ("tool", "look")]);
}

#[test]
fn the_child_runs_no_other_tool_whatever_it_is_asked() {
    let mut say = Vec::new();
    for (name, with) in [("change", json!({})), ("call", json!({"method": "save.all"})), ("call", json!({}))] {
        serve(&json!({"do": "tool", "name": name, "with": with}), &Fake::default(), &mut |_, _| panic!("{name} was run"), &mut |v| {
            say.push(v);
            true
        });
    }
    assert!(say.len() == 3 && say.iter().all(|v| v["ok"] == false), "{say:?}");
}

#[test]
fn what_goes_wrong_ends_the_turn_and_the_next_one_can_work() {
    let mut wire = wire(None);
    let ended = |events: &[Event]| match events.last() {
        Some(Event::Ended(End::Failed(why))) => why.clone(),
        other => panic!("{other:?}"),
    };
    assert!(ended(&asks(&mut wire, &Fake::default(), "one")).contains("Open it"));
    let none = Fake { models: Some(Vec::new()), ..Fake::default() };
    assert!(ended(&asks(&mut wire, &none, "two")).contains("Download one"));
    let one = || Some(vec![model("qwen3:8b", true, false)]);
    let halves = Fake { models: one(), chats: Mutex::new(["{\"message\":{\"content\":\"Pre\"},\"done\":false}\n", "{\"error\":\"out of memory\"}\n"].into()), ..Fake::default() };
    assert!(ended(&asks(&mut wire, &halves, "three")).contains("before its answer did"));
    assert_eq!(ended(&asks(&mut wire, &halves, "four")), "Ollama said: out of memory");
    let works = Fake { models: one(), chats: Mutex::new([CHAT].into()), ..Fake::default() };
    assert_eq!(asks(&mut wire, &works, "five").last(), Some(&Event::Ended(End::Done)));
    let picture = Message { pictures: vec!["/a.png".into()], ..Message::text("see") };
    assert!(wire.say(&picture).unwrap_err().contains("no pictures"));
    let mut chosen = self::wire(Some("llama3.2"));
    assert!(ended(&asks(&mut chosen, &works, "six")).contains("llama3.2"));
}

#[test]
fn a_model_that_uses_no_tools_is_given_none_and_one_elsewhere_is_said_to_be() {
    let fake = Fake { models: Some(vec![model("big:cloud", false, true)]), chats: Mutex::new([CHAT].into()), ..Fake::default() };
    let events = asks(&mut wire(Some("big:cloud")), &fake, "hello");
    assert!(events.iter().any(|e| matches!(e, Event::Note(why) if why.contains("not on this computer"))));
    assert!(fake.asked.lock().unwrap()[0].get("tools").is_none());
}

const PULL: &str = "{\"status\":\"pulling manifest\"}\n{\"status\":\"pulling a\",\"digest\":\"sha256:a\",\"total\":800}\n{\"status\":\"pulling a\",\"digest\":\"sha256:a\",\"total\":800,\"completed\":300}\n{\"status\":\"pulling a\",\"digest\":\"sha256:a\",\"total\":800,\"completed\":800}\n{\"status\":\"pulling b\",\"digest\":\"sha256:b\",\"total\":200,\"completed\":100}\n";

#[test]
fn a_download_counts_all_of_its_parts_and_never_goes_back() {
    let mut count = Count { parts: BTreeMap::new(), whole: 1000 };
    let mut at = Vec::new();
    lines(Drip(PULL.as_bytes(), 3), &mut |v| {
        at.push(count.take(&v));
        true
    })
    .unwrap();
    assert_eq!(at, [[0, 1000], [0, 1000], [300, 1000], [800, 1000], [900, 1000]]);
    // More than was said beforehand.
    assert_eq!(count.take(&json!({"digest": "c", "total": 500, "completed": 100})), [1000, 1500]);
}

#[test]
fn a_download_ends_with_the_model_or_with_why_not() {
    let ends = |pull: &'static str| {
        let mut pull = Pull::start(Arc::new(Fake { pull, ..Fake::default() }), "qwen3:8b", 1000).unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let here = pull.poll();
            if here || pull.failed.is_some() {
                return (here, pull.failed.clone());
            }
            assert!(Instant::now() < until, "it never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    assert_eq!(ends("{\"status\":\"pulling manifest\"}\n{\"status\":\"success\"}\n"), (true, None));
    assert!(ends(PULL).1.unwrap().contains("early"));
    assert!(ends("{\"error\":\"no space left on device\"}\n").1.unwrap().contains("no space left"));
}

#[test]
fn the_model_offered_suits_the_memory() {
    let gib = |n: u64| Some(n << 30);
    assert_eq!(offer(gib(8)).0, "qwen3:4b");
    // Linux leaves out what the kernel holds.
    assert_eq!(offer(Some((16 << 30) - 500_000_000)).0, "qwen3:8b");
    assert_eq!(offer(gib(64)).0, "qwen3:14b");
    assert_eq!(offer(None).0, "qwen3:4b");
    assert_eq!(size(offer(gib(16)).1), "5.2 GB");
}

#[test]
fn an_answer_of_a_shape_is_asked_for_with_it_and_no_tools() {
    let schema = json!({"type": "object"});
    let setup = Setup { tools: None, schema: Some(schema.clone()), ..super::super::tests::setup() };
    let fake = Fake { models: Some(vec![model("qwen3", true, false)]), chats: Mutex::new([CHAT].into()), ..Fake::default() };
    asks(&mut Ollama::new(&setup), &fake, "Say it");
    let body = fake.asked.lock().unwrap()[0].clone();
    assert_eq!(body["format"], schema);
    assert!(body["tools"].is_null());
}

#[test]
fn a_quick_one_loads_its_model_before_it_is_asked() {
    let mut w = Ollama::new(&Setup { quick: true, ..super::super::tests::setup() });
    let first: Value = serde_json::from_str(&w.open()[0]).unwrap();
    assert_eq!(first["do"], "model");
    let (_, next) = w.read(&json!({"is": "model", "name": "qwen3:8b", "tools": true, "away": false}).to_string());
    let load: Value = serde_json::from_str(&next[0]).unwrap();
    assert_eq!((&load["do"], &load["body"]["options"]["num_predict"], &load["body"]["think"]), (&json!("load"), &json!(1), &json!(false)));
    let chat: Value = serde_json::from_str(&w.say(&Message::text("Where is the sky?")).unwrap()[0]).unwrap();
    assert_eq!(chat["do"], "chat");
    assert!(chat["body"]["options"]["num_predict"].is_null(), "its answer is cut to a word");
    // What is wrong before a question is said to the question.
    let mut w = Ollama::new(&Setup { quick: true, ..super::super::tests::setup() });
    w.open();
    assert!(w.read(&json!({"is": "failed", "why": "Ollama does not answer"}).to_string()).0.is_empty());
    assert_eq!(w.say(&Message::text("Where is the sky?")).unwrap().len(), 1, "it isn't looked for again");
}
