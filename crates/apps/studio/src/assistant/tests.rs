use super::*;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use connect::{Keys, Machine};

pub fn setup() -> Setup {
    Setup {
        program: "/apps/it".into(),
        prefix: Vec::new(),
        env: Vec::new(),
        cwd: "/work".into(),
        tools: Some(ToolServer {
            program: "/apps/h2studio".into(),
            args: vec!["mcp".into(), "--asks".into()],
            env: vec![("H2_STUDIO".into(), "/tmp/chat.sock".into())],
        }),
        servers: Vec::new(),
        folders: Vec::new(),
        strange: true,
        rules: "Be brief.".into(),
        model: None,
        session: Some("0f1e2d3c-4b5a-4697-8877-665544332211".into()),
        known: false,
        back_to: None,
        key: None,
        schema: None,
        quick: false,
        pictures: std::env::temp_dir(),
    }
}

/// A program that says what the test puts in, and keeps what it is told.
#[derive(Default)]
struct Fake {
    started: Vec<Start>,
    told: Vec<Value>,
    says: VecDeque<Came>,
    interrupted: usize,
}

type Shared = Arc<Mutex<Fake>>;

struct FakePipe(Shared);

impl Pipe for FakePipe {
    fn write(&mut self, line: &str) -> Result<(), String> {
        self.0.lock().unwrap().told.push(serde_json::from_str(line).unwrap());
        Ok(())
    }
    fn read(&mut self) -> Option<Came> {
        self.0.lock().unwrap().says.pop_front()
    }
    fn interrupt(&mut self) {
        self.0.lock().unwrap().interrupted += 1;
    }
}

#[derive(Default)]
struct FakeKeys(Mutex<HashMap<Harness, String>>, Mutex<HashMap<(String, String), String>>);

impl Keys for FakeKeys {
    fn get(&self, of: Harness) -> Option<String> {
        self.0.lock().unwrap().get(&of).cloned()
    }
    fn set(&self, of: Harness, key: &str) -> Result<(), String> {
        let mut all = self.0.lock().unwrap();
        match key {
            "" => all.remove(&of),
            key => all.insert(of, key.to_owned()),
        };
        Ok(())
    }
    fn secret(&self, server: &str, key: &str) -> Option<String> {
        self.1.lock().unwrap().get(&(server.to_owned(), key.to_owned())).cloned()
    }
    fn set_secret(&self, server: &str, key: &str, value: &str) -> Result<(), String> {
        let mut all = self.1.lock().unwrap();
        let of = (server.to_owned(), key.to_owned());
        match value {
            "" => all.remove(&of),
            value => all.insert(of, value.to_owned()),
        };
        Ok(())
    }
}

/// The programs of an App, all [`Fake`].
pub(crate) struct Fakes(Shared);

impl Fakes {
    pub fn install(app: &mut App) -> Self {
        let fake = Shared::default();
        let theirs = fake.clone();
        app.set_chat_socket(Some("/tmp/chat.sock".into()));
        app.assistant.links = Links::with(Machine {
            start: Arc::new(move |start| {
                theirs.lock().unwrap().started.push(start.clone());
                Ok(Box::new(FakePipe(theirs.clone())) as Box<dyn Pipe>)
            }),
            open: Arc::new(|_| Ok(())),
            keys: Arc::new(FakeKeys::default()),
            ..Machine::signed_in_stand_in()
        });
        Self(fake)
    }

    /// The program says `lines` at the next look.
    pub fn say(&self, lines: &[Value]) {
        self.0.lock().unwrap().says.extend(lines.iter().map(|l| Came::Line(l.to_string())));
    }

    /// How many programs were started.
    pub fn started(&self) -> usize {
        self.0.lock().unwrap().started.len()
    }

    /// The texts they were sent, with what went along.
    pub fn sent(&self) -> Vec<String> {
        let told = &self.0.lock().unwrap().told;
        told.iter().filter(|l| l["type"] == "user").map(|l| sent_text(l).to_owned()).collect()
    }
}

/// An App with [`Fakes`] and its own data.
pub(crate) struct Bench {
    pub app: App,
    fake: Shared,
    _dir: tempfile::TempDir,
}

impl Bench {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(dir.path().to_owned());
        let Fakes(fake) = Fakes::install(&mut app);
        Self { app, fake, _dir: dir }
    }

    /// The program says `lines`, and Studio takes them.
    pub fn says(&mut self, lines: &[Value]) {
        self.fake.lock().unwrap().says.extend(lines.iter().map(|l| Came::Line(l.to_string())));
        self.app.poll_assistant();
    }

    fn ends(&mut self, why: &str) {
        self.fake.lock().unwrap().says.push_back(Came::End(why.to_owned()));
        self.app.poll_assistant();
    }

    pub fn started(&self) -> Vec<Start> {
        self.fake.lock().unwrap().started.clone()
    }

    fn told(&self) -> Vec<Value> {
        self.fake.lock().unwrap().told.clone()
    }

    fn entries(&self, id: &str) -> Vec<Entry> {
        self.app.assistant.get(id).unwrap().entries.clone()
    }

    /// A conversation in which the owner said `text`.
    pub fn asks(&mut self, text: &str) -> String {
        let id = self.app.assistant_new();
        self.app.assistant_send(&id, Message::text(text)).unwrap();
        id
    }
}

pub(crate) fn init(session: &str) -> Value {
    json!({"type": "system", "subtype": "init", "session_id": session})
}

pub(crate) fn done() -> Value {
    json!({"type": "result", "subtype": "success", "is_error": false, "result": ""})
}

pub(crate) fn text(id: &str, text: &str) -> Value {
    json!({"type": "assistant", "parent_tool_use_id": null, "message": {"id": id, "content": [{"type": "text", "text": text}]}})
}

pub(crate) fn uses(id: &str, tool: &str, input: Value) -> Value {
    json!({"type": "assistant", "parent_tool_use_id": null, "message": {"id": format!("m{id}"), "content": [{"type": "tool_use", "id": id, "name": tool, "input": input}]}})
}

pub(crate) fn sent_text(line: &Value) -> &str {
    line["message"]["content"][0]["text"].as_str().unwrap()
}

#[test]
fn a_message_is_answered_and_the_next_waits_its_turn() {
    let mut b = Bench::new();
    let id = b.asks("one");
    assert!(b.app.assistant.working(&id));
    b.app.assistant_send(&id, Message::text("two")).unwrap();
    assert_eq!(b.app.assistant.talk(&id).unwrap().queue.len(), 1);
    b.says(&[init("s1"), text("a", "Hello")]);
    assert_eq!(b.told().len(), 1, "the second waits");
    b.says(&[done()]);
    let told = b.told();
    assert_eq!((told.len(), sent_text(&told[1])), (2, "two"));
    assert_eq!(b.started().len(), 1, "one program holds the conversation");
    let entries = b.entries(&id);
    assert!(matches!(&entries[..], [Entry::You { .. }, Entry::Said { text, .. }, Entry::You { .. }] if text == "Hello"), "{entries:?}");
}

#[test]
fn it_is_kept_and_goes_on_with_the_programs_own_record() {
    let mut b = Bench::new();
    let id = b.asks("one");
    let session = b.started()[0].args.iter().find_map(|a| a.strip_prefix("--session-id=").map(str::to_owned)).unwrap();
    b.says(&[init(&session), done()]);
    b.ends("");
    b.app.assistant_send(&id, Message::text("two")).unwrap();
    assert!(b.started()[1].args.contains(&format!("--resume={session}")));
    let kept = Store(b.app.data_root().join("studio/assistant")).all();
    assert_eq!((kept.len(), kept[0].entries.len(), kept[0].known), (1, 2, true));
}

#[test]
fn a_stop_interrupts_and_what_waits_is_held() {
    let mut b = Bench::new();
    let id = b.asks("one");
    b.app.assistant_send(&id, Message::text("two")).unwrap();
    b.app.assistant_stop(&id);
    assert_eq!(b.fake.lock().unwrap().interrupted, 1);
    b.says(&[init("s"), done()]);
    let talk = b.app.assistant.talk(&id).unwrap();
    assert!(!talk.working() && talk.held);
    assert_eq!(b.told().len(), 1);
    b.app.assistant_go_on(&id);
    assert_eq!(sent_text(&b.told()[1]), "two");
}

#[test]
fn a_program_that_forgot_the_conversation_is_told_it() {
    let mut b = Bench::new();
    let id = b.asks("one");
    b.says(&[init("s"), text("a", "Hello"), done()]);
    b.ends("");
    b.app.assistant_send(&id, Message::text("two")).unwrap();
    b.ends("No conversation found");
    let (told, started) = (b.told(), b.started());
    assert_eq!(started.len(), 3);
    assert!(started[2].args.iter().any(|a| a.starts_with("--session-id=")), "it begins again");
    let last = sent_text(&told[2]);
    assert!(last.contains("Owner: one") && last.contains("Assistant: Hello") && last.ends_with("two"), "{last}");
    b.ends("Broken");
    let talk = b.app.assistant.talk(&id).unwrap();
    assert!(!talk.working(), "it does not try for ever");
    assert!(matches!(b.entries(&id).last(), Some(Entry::Note { text, bad: true }) if text == "Broken"));
}

#[test]
fn signed_out_the_message_waits_for_the_sign_in() {
    let mut b = Bench::new();
    let id = b.asks("one");
    let out = json!({"type": "assistant", "error": "authentication_failed", "message": {"content": [{"type": "text", "text": "Please run /login"}]}});
    b.says(&[init("s"), out, json!({"type": "result", "subtype": "success", "is_error": true, "result": "Please run /login"})]);
    let talk = b.app.assistant.talk(&id).unwrap();
    assert_eq!((talk.signed_out(), talk.queue.len()), (Some("Check your Claude connection"), 0));
    assert!(matches!(&b.entries(&id)[..], [Entry::You { message, .. }] if message.text == "one"), "it stands in the conversation");
    b.app.poll_assistant();
    assert_eq!(b.told().len(), 1, "nothing goes before they sign in");
    b.app.assistant_sign_in_for(&id).unwrap();
    b.app.assistant_send(&id, Message::text("two")).unwrap();
    assert_eq!(b.app.assistant.talk(&id).unwrap().queue.len(), 1, "the next one is behind it");
    b.app.assistant_go_on(&id);
    assert_eq!(b.told().len(), 2);
    assert_eq!(sent_text(&b.told()[1]), "one");
    assert_eq!(b.entries(&id).len(), 1, "it is there once");
}

/// The end of a turn that failed with `why`.
fn failed(why: &str) -> Value {
    json!({"type": "result", "subtype": "success", "is_error": true, "result": why})
}

const GONE: &str = "API Error: Connection error.";

#[test]
fn a_lost_connection_keeps_the_message_and_is_tried_again_by_itself() {
    let mut b = Bench::new();
    let id = b.asks("one");
    for n in 1..=broke::TRIES {
        b.says(&[init("s"), failed(GONE)]);
        let talk = b.app.assistant.talk(&id).unwrap();
        assert!(matches!(&talk.broke, Some(Broke::Lost { again: Some(again), .. }) if again.n == n), "try {n}");
        assert!(matches!(&b.entries(&id)[..], [Entry::You { message, .. }] if message.text == "one"));
        // As its time comes, and as Try now does it.
        b.app.assistant_go_on(&id);
        assert_eq!(sent_text(b.told().last().unwrap()), "one");
    }
    b.says(&[failed(GONE)]);
    let talk = b.app.assistant.talk(&id).unwrap();
    assert!(matches!(&talk.broke, Some(Broke::Lost { again: None, .. })), "it gives up");
    assert_eq!(talk.tries, broke::TRIES + 1);
    // The next message has the first one go before it.
    b.app.assistant_send(&id, Message::text("two")).unwrap();
    assert_eq!(sent_text(b.told().last().unwrap()), "one");
    b.says(&[init("s"), text("a", "Yes"), done()]);
    assert_eq!(sent_text(b.told().last().unwrap()), "two");
    assert_eq!(b.app.assistant.talk(&id).unwrap().tries, 0, "an answer starts the count again");
}

#[test]
fn an_answer_the_connection_broke_off_is_gone_on_with() {
    let mut b = Bench::new();
    let id = b.asks("one");
    b.says(&[init("s"), text("a", "Half"), failed(GONE)]);
    b.app.assistant_stop_trying(&id);
    assert!(!b.app.assistant.talk(&id).unwrap().broke.as_ref().unwrap().by_itself());
    b.app.assistant_go_on(&id);
    assert_eq!(sent_text(b.told().last().unwrap()), "Go on from where you stopped.");
    b.says(&[text("b", "Whole"), done()]);
    assert_eq!(b.entries(&id).len(), 3, "the words that had it go on are not shown: {:?}", b.entries(&id));
}

#[test]
fn a_refusal_is_never_sent_again_by_itself() {
    let mut b = Bench::new();
    let id = b.asks("one");
    b.says(&[init("s"), failed("Credit balance is too low")]);
    assert!(matches!(b.app.assistant.talk(&id).unwrap().broke, Some(Broke::Failed)));
    assert!(matches!(b.entries(&id).last(), Some(Entry::Note { bad: true, .. })));
}

#[test]
fn used_up_nothing_changes_program_without_a_press() {
    let mut b = Bench::new();
    let id = b.asks("one");
    let limit = "You have reached your limit";
    let refusal = json!({"type": "assistant", "parent_tool_use_id": null, "error": "rate_limit", "message": {"id": "m", "content": [{"type": "text", "text": limit}]}});
    b.says(&[init("s"), refusal, failed(limit)]);
    assert!(matches!(&b.app.assistant.talk(&id).unwrap().broke, Some(Broke::UsedUp { said, sends: None }) if said == limit));
    b.app.poll_assistant();
    assert_eq!((b.told().len(), b.app.assistant.get(&id).unwrap().choice), (1, Choice::ALL[0]));
    b.app.assistant_go_on_with(&id, Choice::ALL[1]).unwrap();
    assert_eq!(b.app.assistant.get(&id).unwrap().choice, Choice::ALL[1]);
    assert!(b.app.assistant.working(&id) && b.started().last().unwrap().args.contains(&"app-server".to_owned()));
}

#[test]
fn a_stopped_answer_goes_on_and_an_answer_is_asked_for_again() {
    let mut b = Bench::new();
    let id = b.asks("one");
    b.says(&[init("s"), text("a", "Half")]);
    b.app.assistant_stop(&id);
    b.says(&[done()]);
    assert!(b.app.assistant.get(&id).unwrap().stopped());
    assert_eq!(b.app.assistant_keeps(&id, 0), Some("This answer changed nothing"));
    b.app.assistant_go_on(&id);
    assert_eq!(sent_text(b.told().last().unwrap()), "Go on from where you stopped.");
    b.says(&[init("s"), text("b", "Whole"), done()]);
    b.app.assistant_ask_again(&id, 0).unwrap();
    assert_eq!(sent_text(b.told().last().unwrap()).lines().next(), Some("one"), "what is in front now goes along again");
    assert!(b.app.assistant_ask_again(&id, 1).is_err(), "an answer is not a question");
    assert_eq!(b.entries(&id).iter().filter(|e| matches!(e, Entry::You { .. })).count(), 2, "nothing said since is lost");
}

#[test]
fn a_held_ask_is_the_owners_to_answer() {
    let mut b = Bench::new();
    let id = b.asks("run it");
    let input = json!({"command": "ls"});
    let key = b.app.assistant_ask(&id, "Bash", input.clone(), Some("t1")).unwrap();
    assert_eq!(b.app.assistant_answered(key), None);
    let asks: Vec<Ask> = b.app.assistant.talk(&id).unwrap().asks.iter().map(|o| o.ask.clone()).collect();
    assert_eq!(asks, [Ask { id: "t1".into(), wants: Wants::Leave { what: "Run a command".into(), detail: "ls".into(), always: false } }]);
    b.app.assistant_answer(&id, "t1", &Answer::Yes).unwrap();
    assert_eq!(b.app.assistant_answered(key), Some(allow(&input)));
    assert_eq!(b.app.assistant_answered(key), None, "once");

    let write = json!({"file_path": "a", "content": "b"});
    let key = b.app.assistant_ask(&id, "Write", write.clone(), None).unwrap();
    let ask = b.app.assistant.talk(&id).unwrap().asks[0].ask.id.clone();
    b.app.assistant_answer(&id, &ask, &Answer::Always).unwrap();
    b.app.assistant_answered(key).unwrap();
    let key = b.app.assistant_ask(&id, "Write", write.clone(), None).unwrap();
    assert_eq!(b.app.assistant_answered(key), Some(allow(&write)), "always needs no second yes");

    let key = b.app.assistant_ask(&id, "Bash", input, None).unwrap();
    b.app.assistant_stop(&id);
    assert_eq!(b.app.assistant_answered(key).unwrap()["behavior"], "deny", "a stop leaves nothing held");
    assert!(b.app.assistant_ask(&id, "Bash", json!({}), None).is_err(), "nothing is asked of one that is stopping");
}

#[test]
fn a_question_is_answered_with_what_was_picked() {
    let input = json!({"questions": [
        {"question": "Which sky?", "header": "Sky", "options": [{"label": "Night", "description": "Dark"}], "multiSelect": false},
        {"question": "Which maps?", "header": "Maps", "options": [], "multiSelect": true},
    ]});
    let wants = wants("AskUserQuestion", &input);
    let told = Answer::Told(vec![("Which sky?".into(), vec!["Night".into()]), ("Which maps?".into(), vec!["A".into(), "B".into()])]);
    let reply = reply_to(&input, &wants, &told);
    assert_eq!(reply["updatedInput"]["answers"], json!({"Which sky?": "Night", "Which maps?": ["A", "B"]}));
    assert_eq!(reply["updatedInput"]["questions"], input["questions"]);
    assert_eq!(reply_to(&input, &wants, &Answer::No)["behavior"], "deny");
}

#[test]
fn what_is_typed_answers_the_question_that_waits() {
    let mut b = Bench::new();
    let id = b.asks("harder");
    b.app.assistant.draft.text = "the roof, and only that ".into();
    assert!(b.app.assistant_answer_in_words(&id).is_none(), "nothing is asked");
    let ask = json!({"questions": [{"question": "Which way in?", "header": "", "multiSelect": false, "options": [{"label": "The door", "description": ""}]}]});
    b.app.assistant_ask(&id, "AskUserQuestion", ask, Some("q1")).unwrap();
    b.app.assistant_answer_in_words(&id).expect("a question waits").unwrap();
    assert!(b.app.assistant.talk(&id).unwrap().asks.is_empty() && b.app.assistant.draft.is_empty());
    let reply = b.app.assistant.answers.values().next().expect("the program hears it");
    assert_eq!(reply["updatedInput"]["answers"], json!({"Which way in?": "the roof, and only that"}));
}

#[test]
fn a_change_is_a_card_whichever_comes_first() {
    let mut b = Bench::new();
    let id = b.asks("slower");
    let args = json!({"label": "Slow it", "edits": [{"id": "x"}]});
    let reply = json!({"text": "1 changed", "data": {"subject": "weap:rifle", "step": 7, "rows": [{"id": "x", "path": "rate", "was": 10, "now": 5}]}});
    // The call ran before its line was read.
    b.app.assistant_ran(&json!({"conversation": id, "name": "change", "arguments": args}), &reply);
    b.says(&[uses("t1", "mcp__studio__change", args)]);
    let Some(Entry::Used { changed: Some(c), .. }) = b.entries(&id).last().cloned() else { panic!("no card") };
    assert_eq!((c.subject.as_str(), c.step, c.rows[0].was.as_str(), c.rows[0].now.as_str()), ("weap:rifle", Some(7), "10", "5"));
    assert!(b.app.assistant_undo(&id, "t1").is_err(), "no such step is there");
    b.app.assistant_keep(&id, "t1").unwrap();

    let args = json!({"method": "review.accept", "params": {"id": 3}});
    let reply = json!({"text": "The owner's", "refused": {"why": "verdict", "words": "Accepting is yours", "owner": {"method": "review.accept", "params": {"id": 3}, "words": "Accept it"}}});
    b.says(&[uses("t2", "mcp__studio__call", args.clone())]);
    b.app.assistant_ran(&json!({"conversation": id, "name": "call", "arguments": args}), &reply);
    b.says(&[json!({"type": "user", "parent_tool_use_id": null, "message": {"content": [{"type": "tool_result", "tool_use_id": "t2", "content": "The owner's"}]}})]);
    let Some(Entry::Used { went: Went::Refused, yours: Some(y), .. }) = b.entries(&id).last().cloned() else { panic!("no button") };
    assert_eq!((y.words.as_str(), y.method.as_str()), ("Accept it", "review.accept"));
    b.app.assistant_do_yours(&id, "t2");
    let errand = b.app.assistant.errands.pop().unwrap();
    b.app.assistant_errand_done(&errand, Ok(()));
    b.app.assistant_do_yours(&id, "t2");
    assert!(b.app.assistant.errands.is_empty(), "it is done once");
}

#[test]
fn codex_answers_the_same_way() {
    let mut b = Bench::new();
    let id = b.app.assistant_new();
    b.app.assistant_choose(&id, Choice::ALL[1], Some("gpt-6.2-sol".into())).unwrap();
    b.app.assistant_send(&id, Message::text("hello")).unwrap();
    let start = b.started().pop().unwrap();
    assert_eq!((start.program, start.args), (PathBuf::from("/apps/codex"), vec!["app-server".to_owned()]));
    b.says(&[json!({"id": 1, "result": {}})]);
    b.says(&[json!({"id": 2, "result": {"thread": {"id": "th"}}})]);
    let told = b.told();
    assert!(!told.iter().any(|l| l["method"] == "account/read"));
    let thread = told.iter().find(|l| l["method"] == "thread/start").unwrap();
    assert_eq!(thread["params"]["model"], "gpt-6.2-sol");
    assert_eq!(told.last().unwrap()["method"], "turn/start");
    b.says(&[json!({"id": 3, "result": {"turn": {"id": "tu"}}}), json!({"method": "item/agentMessage/delta", "params": {"threadId": "th", "itemId": "a", "delta": "Hi"}})]);
    b.says(&[json!({"id": 9, "method": "item/commandExecution/requestApproval", "params": {"threadId": "th", "command": "ls"}})]);
    b.app.assistant_answer(&id, "9", &Answer::No).unwrap();
    assert_eq!(b.told().last().unwrap()["result"]["decision"], "decline");
    b.says(&[json!({"method": "turn/completed", "params": {"threadId": "th", "turn": {"id": "tu", "status": "completed"}}})]);
    assert!(!b.app.assistant.working(&id));
    assert!(matches!(&b.entries(&id)[0], Entry::You { turn: Some(t), .. } if t == "tu"));
    assert_eq!(b.app.assistant.settings().choice, Choice::ALL[1], "the next conversation is with the same");
}

#[test]
fn rush_runs_the_same_program_on_its_account() {
    let mut b = Bench::new();
    let id = b.app.assistant_new();
    b.app.assistant_choose(&id, Choice::ALL[2], None).unwrap();
    b.app.assistant_key(Harness::Claude, "sk-invented").unwrap();
    b.app.assistant_send(&id, Message::text("hello")).unwrap();
    let start = b.started().pop().unwrap();
    assert_eq!((start.program, &start.args[..3]), (PathBuf::from("/apps/rush"), &["spawn".to_owned(), "claude".to_owned(), "-p".to_owned()][..]));
    assert!(!start.env.iter().any(|(_, v)| v == "sk-invented"), "the account is Rush's to pick");
}

#[test]
fn picking_a_default_changes_only_new_conversations() {
    let mut b = Bench::new();
    let empty = b.app.assistant_new();
    let [claude, codex, ..] = Choice::ALL;
    b.app.pick_default_assistant(codex).unwrap();
    assert_eq!(b.app.assistant.get(&empty).unwrap().choice, codex);
    b.app.assistant_send(&empty, Message::text("one")).unwrap();
    b.app.pick_default_assistant(claude).unwrap();
    assert_eq!(b.app.assistant.get(&empty).unwrap().choice, codex);
    let next = b.app.assistant_new();
    assert_eq!(b.app.assistant.get(&next).unwrap().choice, claude);
}

#[test]
fn a_key_is_used_and_kept_nowhere_but_the_keychain() {
    let mut b = Bench::new();
    b.app.assistant_key(Harness::Claude, " sk-invented \n").unwrap();
    let id = b.asks("hello");
    b.says(&[init("s"), text("a", "Hi"), done()]);
    let start = b.started().pop().unwrap();
    assert!(start.env.iter().any(|(_, v)| v == "sk-invented"));
    assert!(!format!("{start:?}").contains("sk-invented"));
    let mut files = vec![b.app.data_root()];
    let mut read = 0;
    while let Some(at) = files.pop() {
        if at.is_dir() {
            files.extend(std::fs::read_dir(at).unwrap().map(|e| e.unwrap().path()));
        } else {
            read += 1;
            assert!(!String::from_utf8_lossy(&std::fs::read(&at).unwrap()).contains("sk-invented"), "{}", at.display());
        }
    }
    assert!(read >= 2, "the settings and the conversation");
    assert!(!b.app.log().iter().any(|l| l.status.text().contains("sk-invented")));
    b.app.assistant_key(Harness::Claude, "").unwrap();
    assert!(!b.app.assistant.settings().claude_key);
    assert!(b.app.assistant.get(&id).is_some());
}

#[test]
fn a_changed_message_goes_back_and_the_rest_is_gone() {
    let mut b = Bench::new();
    let id = b.asks("one");
    b.says(&[init("s"), text("a", "Hello"), done()]);
    b.app.assistant_send(&id, Message::text("two")).unwrap();
    assert!(b.app.assistant_edit(&id, 2).is_err(), "not while it works");
    b.says(&[text("b", "Yes"), done()]);
    b.app.assistant_edit(&id, 2).unwrap();
    assert_eq!(b.app.assistant.draft.text, "two");
    assert_eq!(b.entries(&id).len(), 2);
    b.app.assistant_send(&id, Message::text("three")).unwrap();
    let last = b.told().pop().unwrap();
    assert!(sent_text(&last).contains("Assistant: Hello") && sent_text(&last).ends_with("three"));
}

#[test]
fn a_package_shows_its_own_conversations_first() {
    let mut a = Assistant::default();
    let c = |id: &str, package: Option<&str>, map: Option<&str>| Conversation {
        id: id.into(),
        about: About { package: package.map(str::to_owned), map: map.map(str::to_owned), tag: None },
        ..Conversation::default()
    };
    a.list = vec![c("1", Some("p"), Some("m")), c("2", Some("q"), Some("m")), c("3", None, Some("m")), c("4", None, Some("n"))];
    let now = About { package: Some("p".into()), map: Some("m".into()), tag: None };
    let (mine, others) = a.about(&now);
    assert_eq!((mine.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), others), (vec!["1", "3"], 2));
}

#[test]
fn a_label_taken_off_is_back_once_it_says_something_else() {
    let mut a = Assistant::default();
    let label = |short: &str| Label { kind: "Map", short: short.into(), long: short.into() };
    a.leave_out(label("A"));
    assert!(a.labels_left(vec![label("A")]).is_empty());
    assert_eq!(a.labels_left(vec![label("B")]).len(), 1);
}

#[test]
fn what_is_dropped_on_the_box_goes_along_once_and_comes_back_with_the_message() {
    let mut b = Bench::new();
    b.app.assistant_point_at("Tag (vehi): warthog".into());
    b.app.assistant_point_at("Tag (vehi): warthog".into());
    b.app.assistant.draft.text = "heavier".into();
    b.app.assistant_send_draft().unwrap();
    let id = b.app.assistant.shown.clone().unwrap();
    b.says(&[init("s"), done()]);
    let line = "The owner points at: Tag (vehi): warthog";
    assert_eq!(sent_text(b.told().last().unwrap()).matches(line).count(), 1);
    b.app.assistant_edit(&id, 0).unwrap();
    assert_eq!((b.app.assistant.draft.text.as_str(), b.app.assistant.draft.about.as_slice()), ("heavier", &[line.to_owned()][..]));
}
