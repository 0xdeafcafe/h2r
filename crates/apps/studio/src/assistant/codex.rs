//! Codex, through the owner's own `codex app-server`: JSON lines over its
//! stdin and stdout (docs/apps/studio/assistant.md, "Codex"). One process
//! holds one conversation, a thread of Codex's.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::conversation::Cost;
use super::pipe::Start;
use super::usage;
use super::wire::{Answer, Ask, End, Event, Halt, Message, Question, Wants, Wire};
use super::{MCP, Setup};

/// Where a key goes when the owner uses one: a variable only the provider
/// below reads, and that no command it runs is given.
pub(super) const KEY_ENV: &str = "ICK_OPENAI_KEY";
const KEY_PROVIDER: &str = "ick-key";

/// The process of a conversation.
pub(super) fn start(setup: &Setup) -> Start {
    let env = setup.key.iter().map(|key| (KEY_ENV.to_owned(), key.clone())).collect();
    setup.start(vec!["app-server".to_owned()], env)
}

/// What a request of ours was for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sent {
    Initialize,
    Thread,
    Turn,
    Other,
}

/// The connection check belongs to the CLI. The app server only needs
/// to tell us if a request failed, without returning an account record.
fn signed_out(error: &Value) -> bool {
    error["codexErrorInfo"] == "unauthorized"
        || error["data"]["codexErrorInfo"] == "unauthorized"
        || error["code"] == 401
        || error["message"].as_str().is_some_and(super::connect::sign_in_error)
}

/// What kind of failure Codex says it is: `codexErrorInfo`, a word or an
/// object with that word for its key.
fn kind(error: &Value) -> Option<&str> {
    [&error["codexErrorInfo"], &error["data"]["codexErrorInfo"]]
        .into_iter()
        .find_map(|info| info.as_str().or_else(|| info.as_object()?.keys().next().map(String::as_str)))
}

fn failure(error: &Value) -> End {
    if signed_out(error) {
        return End::SignedOut("Check your Codex connection".into());
    }
    let why = error["message"].as_str().unwrap_or("Codex could not answer").to_owned();
    match kind(error) {
        Some("usageLimitExceeded") => End::UsedUp(why),
        Some("httpConnectionFailed" | "responseStreamConnectionFailed" | "responseStreamDisconnected" | "responseTooManyFailedAttempts") => End::Lost(why),
        _ => End::failed(why),
    }
}

/// Its lines.
pub(super) struct Codex {
    next: u64,
    sent: HashMap<u64, Sent>,
    /// The thread's options, of `thread/start` or `thread/resume`.
    thread_options: Value,
    /// Go on with this thread, up to this turn when only that much of it is
    /// wanted.
    resume: Option<(String, Option<String>)>,
    thread: Option<String>,
    turn: Option<String>,
    /// The turn is to be stopped as soon as it has a name.
    halt: bool,
    /// Messages until there is a thread.
    waiting: VecDeque<Value>,
    /// Its open questions, by their id as text: the id itself, and the method.
    asks: HashMap<String, (Value, String, Value)>,
    /// The shape every answer has.
    schema: Option<Value>,
    pictures: PathBuf,
}

/// The skills a folder has for Codex, each turned off.
fn skills_of(folder: &Path) -> Vec<Value> {
    let all = std::fs::read_dir(folder.join(".agents").join("skills")).into_iter().flatten().flatten();
    all.map(|e| e.path().join("SKILL.md")).filter(|f| f.is_file()).map(|f| json!({"path": f, "enabled": false})).collect()
}

/// What Codex brings along that a quick answer has no use for. Each is told to
/// the model, or started, before it answers.
const UNUSED: [&str; 14] = [
    "apps", "browser_use", "computer_use", "goals", "hooks", "image_generation", "in_app_browser", "memories", "multi_agent", "plugins",
    "shell_tool", "skill_mcp_dependency_install", "tool_suggest", "unified_exec",
];

/// What a conversation is started with.
fn options(setup: &Setup) -> Value {
    let mut config = serde_json::Map::new();
    if let Some(server) = &setup.tools {
        config.insert(
            format!("mcp_servers.{MCP}"),
            json!({
                "command": server.program,
                "args": server.args,
                "env": server.env.iter().cloned().collect::<std::collections::BTreeMap<_, _>>(),
                // Studio gates its own tools, so they need no second yes.
                "default_tools_approval_mode": "approve",
            }),
        );
        for (name, server) in &setup.servers {
            // What the owner added is asked about.
            let started = json!({"command": server.program, "args": server.args, "default_tools_approval_mode": "prompt"});
            config.insert(format!("mcp_servers.{name}"), started);
        }
    }
    if setup.quick {
        config.extend(UNUSED.map(|name| (format!("features.{name}"), json!(false))));
        config.insert("model_reasoning_effort".to_owned(), json!("low"));
        config.insert("web_search".to_owned(), json!("disabled"));
        config.insert("skills.include_instructions".to_owned(), json!(false));
    }
    if setup.strange {
        // The folder can be a package from somebody else: its AGENTS.md, its
        // `.codex` and its skills are not the owner's.
        config.insert("project_doc_max_bytes".to_owned(), json!(0));
        config.insert("projects".to_owned(), json!({(setup.cwd.display().to_string()): {"trust_level": "untrusted"}}));
        let theirs = skills_of(&setup.cwd);
        if !theirs.is_empty() {
            config.insert("skills.config".to_owned(), Value::Array(theirs));
        }
    }
    let mut options = json!({
        "cwd": setup.cwd,
        "approvalPolicy": "on-request",
        "sandbox": "workspace-write",
    });
    if setup.schema.is_some() {
        // One answer: it changes nothing, asks nothing, and is not kept.
        (options["approvalPolicy"], options["sandbox"]) = (json!("never"), json!("read-only"));
        options["ephemeral"] = json!(true);
    }
    if setup.key.is_some() {
        options["modelProvider"] = json!(KEY_PROVIDER);
        config.insert(
            format!("model_providers.{KEY_PROVIDER}"),
            json!({"name": "OpenAI", "base_url": "https://api.openai.com/v1", "env_key": KEY_ENV, "wire_api": "responses"}),
        );
        config.insert("shell_environment_policy.exclude".to_owned(), json!([KEY_ENV]));
    }
    if !config.is_empty() {
        options["config"] = Value::Object(config);
    }
    if !setup.rules.is_empty() {
        options[if setup.quick { "baseInstructions" } else { "developerInstructions" }] = json!(setup.rules);
    }
    if let Some(model) = &setup.model {
        options["model"] = json!(model);
    }
    options
}

impl Codex {
    pub fn new(setup: &Setup) -> Self {
        Self {
            next: 0,
            sent: HashMap::new(),
            thread_options: options(setup),
            resume: setup.session.clone().filter(|_| setup.known).map(|id| (id, setup.back_to.clone())),
            thread: None,
            turn: None,
            halt: false,
            waiting: VecDeque::new(),
            asks: HashMap::new(),
            schema: setup.schema.clone(),
            pictures: setup.pictures.clone(),
        }
    }

    fn request(&mut self, what: Sent, method: &str, params: Value) -> String {
        self.next += 1;
        self.sent.insert(self.next, what);
        json!({"id": self.next, "method": method, "params": params}).to_string()
    }

    fn open_thread(&mut self) -> String {
        let mut options = self.thread_options.clone();
        match self.resume.clone() {
            // A part of it is a thread of its own: the old one stays whole.
            Some((id, Some(turn))) => {
                (options["threadId"], options["lastTurnId"]) = (json!(id), json!(turn));
                self.request(Sent::Thread, "thread/fork", options)
            }
            Some((id, None)) => {
                options["threadId"] = json!(id);
                self.request(Sent::Thread, "thread/resume", options)
            }
            None => {
                options["serviceName"] = json!("ick");
                self.request(Sent::Thread, "thread/start", options)
            }
        }
    }

    fn start_turn(&mut self, input: Value) -> String {
        let thread = self.thread.clone();
        let mut turn = json!({"threadId": thread, "input": input});
        if let Some(schema) = &self.schema {
            turn["outputSchema"] = schema.clone();
        }
        self.request(Sent::Turn, "turn/start", turn)
    }

    /// Everything that waited for the thread.
    fn flush(&mut self) -> Vec<String> {
        let waiting = std::mem::take(&mut self.waiting);
        waiting.into_iter().map(|input| self.start_turn(input)).collect()
    }

    fn halt_now(&mut self) -> Vec<String> {
        let (Some(thread), Some(turn)) = (self.thread.clone(), self.turn.clone()) else {
            self.halt = true;
            return Vec::new();
        };
        self.halt = false;
        vec![self.request(Sent::Other, "turn/interrupt", json!({"threadId": thread, "turnId": turn}))]
    }

    /// The answer to a request of ours.
    fn answered(&mut self, what: Sent, line: &Value) -> (Vec<Event>, Vec<String>) {
        if !line["error"].is_null() {
            return match what {
                Sent::Other => Default::default(),
                _ => (vec![Event::Ended(failure(&line["error"]))], Vec::new()),
            };
        }
        let result = &line["result"];
        match what {
            Sent::Initialize => {
                let ready = json!({"method": "initialized", "params": {}}).to_string();
                (Vec::new(), vec![ready, self.open_thread()])
            }
            Sent::Thread => {
                let Some(id) = result["thread"]["id"].as_str() else {
                    return (vec![Event::Ended(End::Failed("Codex opened no conversation".to_owned()))], Vec::new());
                };
                self.thread = Some(id.to_owned());
                (vec![Event::Session(id.to_owned())], self.flush())
            }
            Sent::Turn => {
                let events = self.turn_is(result["turn"]["id"].as_str());
                (events, if self.halt { self.halt_now() } else { Vec::new() })
            }
            Sent::Other => Default::default(),
        }
    }

    fn turn_is(&mut self, id: Option<&str>) -> Vec<Event> {
        match id {
            Some(id) if self.turn.as_deref() != Some(id) => {
                self.turn = Some(id.to_owned());
                vec![Event::Turn(id.to_owned())]
            }
            _ => Vec::new(),
        }
    }

    /// A request of its own: a question for the owner, or one Studio has no
    /// answer to.
    fn asked(&mut self, id: &Value, method: &str, params: &Value) -> (Vec<Event>, Vec<String>) {
        let word = |key: &str| params[key].as_str().unwrap_or_default().to_owned();
        let leave = |what: &str, detail: String, always: bool| Wants::Leave { what: what.to_owned(), detail, always };
        let wants = match method {
            "item/commandExecution/requestApproval" => match params["networkApprovalContext"]["host"].as_str() {
                Some(host) => leave("Reach a server", host.to_owned(), true),
                None => leave("Run a command", reasoned(word("command"), word("reason")), true),
            },
            "item/fileChange/requestApproval" => leave("Change files", reasoned(word("grantRoot"), word("reason")), true),
            "item/permissions/requestApproval" => {
                leave("Go outside its folder", reasoned(params["permissions"].to_string(), word("reason")), true)
            }
            "mcpServer/elicitation/request" if params["mode"] == "url" => leave("Open a page", reasoned(word("url"), word("message")), false),
            // A yes to a tool of an added server: a form with no fields.
            "mcpServer/elicitation/request" if no_fields(params) => {
                let with = &params["_meta"]["tool_params"];
                let with = if with.is_null() { String::new() } else { with.to_string() };
                leave(&format!("Use a tool of {}", word("serverName")), reasoned(word("message"), with), may_last(params))
            }
            "item/tool/requestUserInput" => Wants::Answers(
                params["questions"].as_array().into_iter().flatten().map(question).collect(),
            ),
            _ => {
                let refused = match method {
                    "mcpServer/elicitation/request" => json!({"id": id, "result": {"action": "decline", "content": null}}),
                    _ => json!({"id": id, "error": {"code": -32601, "message": format!("ick has no {method}")}}),
                };
                return (Vec::new(), vec![refused.to_string()]);
            }
        };
        let name = id.to_string();
        self.asks.insert(name.clone(), (id.clone(), method.to_owned(), params.clone()));
        (vec![Event::Asks(Ask { id: name, wants })], Vec::new())
    }

    /// What it says of itself.
    fn told(&mut self, method: &str, params: &Value) -> Vec<Event> {
        let word = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        // Its helpers have threads of their own.
        if let (Some(thread), Some(of)) = (&self.thread, params["threadId"].as_str())
            && thread != of
        {
            return Vec::new();
        }
        match method {
            "item/agentMessage/delta" => vec![Event::More { id: word(&params["itemId"]), more: word(&params["delta"]) }],
            "item/started" => uses(&params["item"]).into_iter().collect(),
            "item/completed" => self.did(&params["item"]),
            "turn/started" => self.turn_is(params["turn"]["id"].as_str()),
            "turn/completed" => {
                let turn = &params["turn"];
                self.turn = None;
                self.halt = false;
                let end = match turn["status"].as_str() {
                    Some("interrupted") => End::Stopped,
                    Some("failed") => failure(&turn["error"]),
                    _ => End::Done,
                };
                vec![Event::Ended(end)]
            }
            "error" if params["willRetry"] == true && !signed_out(&params["error"]) => vec![Event::Note(format!("{}. Trying again", word(&params["error"]["message"])))],
            "serverRequest/resolved" => {
                let id = params["requestId"].to_string();
                self.asks.remove(&id).map(|_| Event::Dropped(id)).into_iter().collect()
            }
            "mcpServer/startupStatus/updated" if params["status"] == "failed" => {
                vec![Event::Note(format!("The tools of {} could not start. Test the connection in Settings.", word(&params["name"])))]
            }
            "thread/tokenUsage/updated" => {
                let tokens = params["tokenUsage"]["total"]["totalTokens"].as_u64().unwrap_or(0);
                vec![Event::Cost(Cost { usd: 0.0, tokens })]
            }
            "account/rateLimits/updated" => vec![Event::Meters(usage::codex_limit(&params["rateLimits"]))],
            "thread/compacted" => vec![Event::Note("The start of this conversation was summed up to make room".to_owned())],
            _ => Vec::new(),
        }
    }

    fn did(&self, item: &Value) -> Vec<Event> {
        let id = item["id"].as_str().unwrap_or_default().to_owned();
        let fine = item["status"] == "completed";
        match item["type"].as_str() {
            Some("agentMessage") => vec![Event::Said { id, text: item["text"].as_str().unwrap_or_default().to_owned() }],
            Some("commandExecution") => {
                let text = item["aggregatedOutput"].as_str().unwrap_or_default().to_owned();
                vec![Event::Did { id, ok: fine && item["exitCode"].as_i64().unwrap_or(0) == 0, text, pictures: Vec::new() }]
            }
            Some("fileChange") => {
                let diffs = item["changes"].as_array().into_iter().flatten().filter_map(|c| c["diff"].as_str());
                vec![Event::Did { ok: fine, text: diffs.collect::<Vec<_>>().join("\n"), pictures: Vec::new(), id }]
            }
            Some("mcpToolCall") => {
                let content = item["result"]["content"].as_array().into_iter().flatten();
                let texts: Vec<&str> = content.clone().filter_map(|c| c["text"].as_str()).collect();
                let images = content
                    .filter(|c| c["type"] == "image")
                    .filter_map(|c| Some((c["mimeType"].as_str()?.to_owned(), c["data"].as_str()?.to_owned())))
                    .collect();
                let text = item["error"]["message"].as_str().map_or_else(|| texts.join("\n"), str::to_owned);
                let pictures = super::pictures::keep_all(&self.pictures, &id, images);
                vec![Event::Did { ok: fine && item["result"]["isError"] != true, text, pictures, id }]
            }
            Some("webSearch") => vec![Event::Did { id, ok: true, text: String::new(), pictures: Vec::new() }],
            _ => Vec::new(),
        }
    }
}

/// `what`, and why it is asked for.
fn reasoned(what: String, why: String) -> String {
    match (what.is_empty(), why.is_empty()) {
        (_, true) => what,
        (true, _) => why,
        _ => format!("{what}\n{why}"),
    }
}

fn question(q: &Value) -> Question {
    let word = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let choices = q["options"].as_array().into_iter().flatten();
    Question {
        id: word(&q["id"]),
        head: word(&q["header"]),
        text: word(&q["question"]),
        choices: choices.map(|c| (word(&c["label"]), word(&c["description"]))).collect(),
        several: false,
    }
}

/// The tool an item is, under the names the panel's lines know
/// ([`super::says`]).
fn uses(item: &Value) -> Option<Event> {
    let id = item["id"].as_str()?.to_owned();
    let (tool, with) = match item["type"].as_str()? {
        "commandExecution" => ("Bash".to_owned(), json!({"command": item["command"]})),
        "fileChange" => {
            let paths: Vec<&Value> = item["changes"].as_array().into_iter().flatten().map(|c| &c["path"]).collect();
            ("Edit".to_owned(), json!({"file_path": paths.first(), "files": paths.len()}))
        }
        "mcpToolCall" => (format!("mcp__{}__{}", item["server"].as_str()?, item["tool"].as_str()?), item["arguments"].clone()),
        "webSearch" => ("WebSearch".to_owned(), json!({"query": item["query"]})),
        _ => return None,
    };
    Some(Event::Uses { id, tool, with })
}

/// Whether a server's form asks for a yes alone.
fn no_fields(params: &Value) -> bool {
    params["mode"] == "form" && params["requestedSchema"]["properties"].as_object().is_none_or(serde_json::Map::is_empty)
}

/// Whether Codex offers to keep the yes for the conversation.
fn may_last(params: &Value) -> bool {
    let offers = &params["_meta"]["persist"];
    offers == "session" || offers.as_array().is_some_and(|all| all.iter().any(|o| o == "session"))
}

impl Wire for Codex {
    fn open(&mut self) -> Vec<String> {
        let client = json!({"clientInfo": {"name": "ick", "title": "ick", "version": env!("CARGO_PKG_VERSION")}});
        vec![self.request(Sent::Initialize, "initialize", client)]
    }

    fn say(&mut self, message: &Message) -> Result<Vec<String>, String> {
        let mut input = vec![json!({"type": "text", "text": message.words()})];
        for picture in &message.pictures {
            if !picture.is_file() {
                return Err(format!("There is no {}", picture.display()));
            }
            input.push(json!({"type": "localImage", "path": picture}));
        }
        let input = Value::Array(input);
        if self.thread.is_some() {
            return Ok(vec![self.start_turn(input)]);
        }
        self.waiting.push_back(input);
        Ok(Vec::new())
    }

    fn halt(&mut self) -> Halt {
        Halt::Lines(self.halt_now())
    }

    fn answer(&mut self, id: &str, answer: &Answer) -> Vec<String> {
        let Some((id, method, params)) = self.asks.remove(id) else { return Vec::new() };
        let result = match (method.as_str(), answer) {
            ("item/tool/requestUserInput", Answer::Told(told)) => {
                let answers: serde_json::Map<String, Value> =
                    told.iter().map(|(id, picked)| (id.clone(), json!({"answers": picked}))).collect();
                json!({"answers": answers})
            }
            ("item/tool/requestUserInput", _) => json!({"answers": {}}),
            ("item/permissions/requestApproval", Answer::Yes) => json!({"permissions": params["permissions"], "scope": "turn"}),
            ("item/permissions/requestApproval", Answer::Always) => json!({"permissions": params["permissions"], "scope": "session"}),
            ("item/permissions/requestApproval", _) => json!({"permissions": {}}),
            ("mcpServer/elicitation/request", Answer::Always) if may_last(&params) => {
                json!({"action": "accept", "content": {}, "_meta": {"persist": "session"}})
            }
            ("mcpServer/elicitation/request", Answer::Yes | Answer::Always) => json!({"action": "accept", "content": {}}),
            ("mcpServer/elicitation/request", _) => json!({"action": "decline", "content": null}),
            (_, Answer::Yes) => json!({"decision": "accept"}),
            (_, Answer::Always) => json!({"decision": "acceptForSession"}),
            _ => json!({"decision": "decline"}),
        };
        vec![json!({"id": id, "result": result}).to_string()]
    }

    fn read(&mut self, line: &str) -> (Vec<Event>, Vec<String>) {
        let Ok(line) = serde_json::from_str::<Value>(line) else { return Default::default() };
        match (line["method"].as_str(), &line["id"]) {
            (Some(method), Value::Null) => (self.told(method, &line["params"]), Vec::new()),
            (Some(method), id) => self.asked(id, method, &line["params"]),
            (None, id) => match id.as_u64().and_then(|id| self.sent.remove(&id)) {
                Some(what) => self.answered(what, &line),
                None => Default::default(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::tests::setup;

    fn value(line: &str) -> Value {
        serde_json::from_str(line).unwrap()
    }

    /// Codex with a thread, and nothing said yet.
    fn ready(setup: &Setup) -> Codex {
        let mut w = Codex::new(setup);
        let hello = value(&w.open()[0]);
        assert_eq!((hello["method"].as_str(), hello["params"]["clientInfo"]["name"].as_str()), (Some("initialize"), Some("ick")));
        let (_, next) = w.read(&json!({"id": hello["id"], "result": {"userAgent": "x"}}).to_string());
        assert_eq!(value(&next[0])["method"], "initialized");
        let thread = value(&next[1]);
        assert_eq!(thread["method"], "thread/start");
        let (events, _) = w.read(&json!({"id": thread["id"], "result": {"thread": {"id": "th1"}}}).to_string());
        assert_eq!(events, [Event::Session("th1".into())]);
        w
    }

    #[test]
    fn a_quick_one_thinks_little_and_is_told_only_what_ick_tells_it() {
        let options = options(&Setup { quick: true, ..setup() });
        assert_eq!((options["baseInstructions"].as_str(), options["config"]["model_reasoning_effort"].as_str()), (Some("Be brief."), Some("low")));
        assert!(options["developerInstructions"].is_null());
        assert_eq!((&options["config"]["features.shell_tool"], &options["config"]["features.plugins"]), (&json!(false), &json!(false)));
        assert_eq!(options["config"]["mcp_servers.studio"]["env"]["H2_STUDIO"], "/tmp/chat.sock", "it has no way to ick's guide");
        let whole = super::options(&setup());
        assert!(whole["baseInstructions"].is_null() && whole["config"]["model_reasoning_effort"].is_null(), "the owner's own setting is gone");
    }

    #[test]
    fn a_conversation_starts_with_studios_tools_in_its_own_folder() {
        let mut setup = setup();
        setup.servers = vec![("notes".into(), setup.tools.clone().unwrap())];
        let options = options(&setup);
        assert_eq!(options["cwd"], "/work");
        assert_eq!((options["approvalPolicy"].as_str(), options["sandbox"].as_str()), (Some("on-request"), Some("workspace-write")));
        assert_eq!(options["config"]["mcp_servers.studio"]["env"]["H2_STUDIO"], "/tmp/chat.sock");
        assert!(options["modelProvider"].is_null());
        assert_eq!(start(&setup).args, ["app-server"]);

        assert_eq!(options["config"]["project_doc_max_bytes"], 0, "a package tells it nothing");
        assert_eq!(options["config"]["projects"]["/work"]["trust_level"], "untrusted");
        assert_eq!(options["config"]["mcp_servers.notes"]["default_tools_approval_mode"], "prompt");

        setup.key = Some("sk-invented".into());
        let options = super::options(&setup);
        assert_eq!(options["modelProvider"], KEY_PROVIDER);
        assert_eq!(options["config"]["model_providers.ick-key"]["env_key"], KEY_ENV);
        assert_eq!(options["config"]["shell_environment_policy.exclude"][0], KEY_ENV);
        assert!(!options.to_string().contains("sk-invented"));
        assert!(start(&setup).env.contains(&(KEY_ENV.into(), "sk-invented".into())));
    }

    #[test]
    fn it_says_what_the_thread_used_and_how_much_of_the_plan_is_gone() {
        let mut w = ready(&setup());
        let used = json!({"method": "thread/tokenUsage/updated", "params": {"threadId": "th1", "turnId": "t1", "tokenUsage": {"total": {"totalTokens": 12_345}, "last": {"totalTokens": 345}}}});
        assert_eq!(w.read(&used.to_string()).0, [Event::Cost(Cost { usd: 0.0, tokens: 12_345 })]);
        let limits = json!({"primary": {"usedPercent": 16, "windowDurationMins": 10_080}, "secondary": null});
        let moved = json!({"method": "account/rateLimits/updated", "params": {"rateLimits": limits}});
        let events = w.read(&moved.to_string()).0;
        let [Event::Meters(meters)] = &events[..] else { panic!("{events:?}") };
        assert_eq!(meters[0].words(), "16% of this week");
    }

    #[test]
    fn a_message_waits_for_the_thread_and_a_known_one_is_gone_on_with() {
        let mut setup = setup();
        let mut w = Codex::new(&setup);
        assert!(w.say(&Message::text("hello")).unwrap().is_empty(), "there is no thread yet");
        let _ = w.open();
        let (_, next) = w.read(r#"{"id":1,"result":{}}"#);
        assert_eq!(value(&next[1])["method"], "thread/start");
        let id = value(&next[1])["id"].clone();
        let (_, next) = w.read(&json!({"id": id, "result": {"thread": {"id": "th1"}}}).to_string());
        let turn = value(&next[0]);
        assert_eq!((turn["method"].as_str(), turn["params"]["input"][0]["text"].as_str()), (Some("turn/start"), Some("hello")));

        setup.known = true;
        assert_eq!(value(&Codex::new(&setup).open_thread())["method"], "thread/resume");
        setup.back_to = Some("turn-4".into());
        let fork = value(&Codex::new(&setup).open_thread());
        assert_eq!((fork["method"].as_str(), fork["params"]["lastTurnId"].as_str()), (Some("thread/fork"), Some("turn-4")));
    }

    #[test]
    fn a_turn_streams_uses_tools_and_ends() {
        let mut w = ready(&setup());
        let mut told = |method: &str, params: Value| w.read(&json!({"method": method, "params": params}).to_string()).0;
        assert_eq!(told("turn/started", json!({"threadId": "th1", "turn": {"id": "tu1"}})), [Event::Turn("tu1".into())]);
        assert_eq!(told("item/agentMessage/delta", json!({"threadId": "th1", "itemId": "a", "delta": "Hi"})), [Event::More { id: "a".into(), more: "Hi".into() }]);
        assert!(told("item/agentMessage/delta", json!({"threadId": "other", "itemId": "a", "delta": "Hi"})).is_empty());
        let item = json!({"type": "mcpToolCall", "id": "c", "server": "studio", "tool": "find", "arguments": {"text": "rifle"}, "status": "inProgress"});
        assert_eq!(told("item/started", json!({"threadId": "th1", "item": item})), [Event::Uses { id: "c".into(), tool: "mcp__studio__find".into(), with: json!({"text": "rifle"}) }]);
        let item = json!({"type": "mcpToolCall", "id": "c", "server": "studio", "tool": "find", "status": "completed", "result": {"content": [{"type": "text", "text": "2 tags"}]}});
        assert_eq!(told("item/completed", json!({"threadId": "th1", "item": item})), [Event::Did { id: "c".into(), ok: true, text: "2 tags".into(), pictures: Vec::new() }]);
        assert_eq!(told("item/completed", json!({"threadId": "th1", "item": {"type": "agentMessage", "id": "a", "text": "Hi you"}})), [Event::Said { id: "a".into(), text: "Hi you".into() }]);
        let ended = |status: &str, error: Value| json!({"threadId": "th1", "turn": {"id": "tu1", "status": status, "error": error}});
        assert_eq!(told("turn/completed", ended("completed", Value::Null)), [Event::Ended(End::Done)]);
        assert_eq!(told("turn/completed", ended("interrupted", Value::Null)), [Event::Ended(End::Stopped)]);
        assert_eq!(told("turn/completed", ended("failed", json!({"message": "No", "codexErrorInfo": "unauthorized"}))), [Event::Ended(End::SignedOut("Check your Codex connection".into()))]);
        let limit = ended("failed", json!({"message": "Limit reached", "codexErrorInfo": "usageLimitExceeded"}));
        assert_eq!(told("turn/completed", limit), [Event::Ended(End::UsedUp("Limit reached".into()))]);
        let gone = ended("failed", json!({"message": "No answer", "codexErrorInfo": {"responseStreamDisconnected": {"httpStatusCode": null}}}));
        assert_eq!(told("turn/completed", gone), [Event::Ended(End::Lost("No answer".into()))]);
        assert_eq!(told("turn/completed", ended("failed", json!({"message": "Not that", "codexErrorInfo": "other"}))), [Event::Ended(End::Failed("Not that".into()))]);
    }

    #[test]
    fn what_needs_a_yes_is_asked_and_answered_by_its_own_id() {
        let mut w = ready(&setup());
        let ask = json!({"id": 60, "method": "item/commandExecution/requestApproval", "params": {"threadId": "th1", "command": "ls", "reason": "to look"}});
        let (events, back) = w.read(&ask.to_string());
        assert!(back.is_empty());
        assert_eq!(events, [Event::Asks(Ask { id: "60".into(), wants: Wants::Leave { what: "Run a command".into(), detail: "ls\nto look".into(), always: true } })]);
        assert_eq!(value(&w.answer("60", &Answer::Always)[0]), json!({"id": 60, "result": {"decision": "acceptForSession"}}));
        assert!(w.answer("60", &Answer::Yes).is_empty(), "it is answered once");

        w.read(&json!({"id": "q", "method": "item/tool/requestUserInput", "params": {"questions": [{"id": "x", "header": "H", "question": "Which?", "options": [{"label": "A", "description": "a"}]}]}}).to_string());
        assert_eq!(value(&w.answer("\"q\"", &Answer::Told(vec![("x".into(), vec!["A".into()])]))[0]), json!({"id": "q", "result": {"answers": {"x": {"answers": ["A"]}}}}));

        let form = |id: u64, fields: Value| json!({"id": id, "method": "mcpServer/elicitation/request", "params": {
            "threadId": "th1", "serverName": "notes", "mode": "form", "message": "Run add?",
            "requestedSchema": {"type": "object", "properties": fields}, "_meta": {"persist": ["session"], "tool_params": {"a": 1}},
        }}).to_string();
        let (events, _) = w.read(&form(70, json!({})));
        let wants = Wants::Leave { what: "Use a tool of notes".into(), detail: "Run add?\n{\"a\":1}".into(), always: true };
        assert_eq!(events, [Event::Asks(Ask { id: "70".into(), wants })]);
        assert_eq!(value(&w.answer("70", &Answer::No)[0])["result"]["action"], "decline");
        w.read(&form(71, json!({})));
        let kept = value(&w.answer("71", &Answer::Always)[0]);
        assert_eq!((&kept["result"]["action"], &kept["result"]["_meta"]["persist"]), (&json!("accept"), &json!("session")));
        let (events, back) = w.read(&form(72, json!({"name": {"type": "string"}})));
        assert!(events.is_empty() && value(&back[0])["result"]["action"] == "decline", "a form with fields is not made up");

        w.read(&json!({"id": 61, "method": "item/fileChange/requestApproval", "params": {}}).to_string());
        assert_eq!(w.read(&json!({"method": "serverRequest/resolved", "params": {"threadId": "th1", "requestId": 61}}).to_string()).0, [Event::Dropped("61".into())]);
        let (events, back) = w.read(&json!({"id": 62, "method": "attestation/generate", "params": {}}).to_string());
        assert!(events.is_empty());
        assert_eq!(value(&back[0])["error"]["code"], -32601, "what Studio has not is refused, not left open");
    }

    #[test]
    fn a_stop_before_the_turn_has_a_name_waits_for_it() {
        let mut w = ready(&setup());
        let turn = value(&w.say(&Message::text("go")).unwrap()[0]);
        assert!(matches!(w.halt(), Halt::Lines(l) if l.is_empty()));
        let (_, back) = w.read(&json!({"id": turn["id"], "result": {"turn": {"id": "tu1"}}}).to_string());
        let stop = value(&back[0]);
        assert_eq!((stop["method"].as_str(), stop["params"]["turnId"].as_str()), (Some("turn/interrupt"), Some("tu1")));
    }

    #[test]
    fn a_rejected_thread_never_quotes_sign_in_details() {
        let mut w = Codex::new(&setup());
        let _ = (w.say(&Message::text("hello")), w.open());
        w.read(r#"{"id":1,"result":{}}"#);
        let (events, _) = w.read(r#"{"id":2,"error":{"message":"Invalid API key: private-details"}}"#);
        assert_eq!(events, [Event::Ended(End::SignedOut("Check your Codex connection".into()))]);
    }
}
