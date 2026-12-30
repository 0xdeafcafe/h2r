//! Claude, through the owner's own Claude Code as it was installed and is
//! signed in: `claude -p` with its documented `stream-json` input and output
//! (docs/apps/studio/assistant.md, "Claude"). Studio starts the program,
//! writes messages to it and reads what it prints. It never sees the sign-in.

use std::collections::HashSet;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::conversation::Cost;
use super::pipe::Start;
use super::wire::{Answer, End, Event, Halt, Message, Wire};
use super::{MCP, Setup, ToolServer};

/// The tool of [`MCP`] it asks before it does what needs a yes.
const PERMISSION: &str = "permission";

/// The arguments of a conversation, new (`resume` is `None`) or gone on
/// with. Only the owner's own settings are read, never a project's: the
/// working folder can be a package from somebody else, whose hooks and
/// servers must not run.
fn args(setup: &Setup) -> Vec<String> {
    let mut args: Vec<String> = [
        "-p",
        "--input-format=stream-json",
        "--output-format=stream-json",
        "--verbose",
        "--include-partial-messages",
        "--permission-mode=default",
        "--strict-mcp-config",
    ]
    .map(str::to_owned)
    .into();
    if setup.quick {
        // No settings, hooks, skills or tools of its own to read: what it is
        // told is ick's alone, and its sign-in is as ever.
        args.extend(["--setting-sources=", "--tools=", "--disable-slash-commands", "--effort=low"].map(str::to_owned));
    } else {
        args.push("--setting-sources=user".to_owned());
    }
    if let Some(schema) = &setup.schema {
        // One answer with nothing to do on the way, which is no conversation.
        args.extend([format!("--json-schema={schema}"), "--tools=".to_owned(), "--no-session-persistence".to_owned()]);
    }
    if let Some(server) = &setup.tools {
        args.push(format!("--permission-prompt-tool=mcp__{MCP}__{PERMISSION}"));
        // Studio gates its own tools, so they need no second yes.
        args.push(format!("--allowedTools=mcp__{MCP}"));
        let started = |server: &ToolServer| {
            json!({
                "type": "stdio",
                "command": server.program,
                "args": server.args,
                "env": server.env.iter().cloned().collect::<std::collections::BTreeMap<_, _>>(),
            })
        };
        let mut servers = serde_json::Map::from_iter([(MCP.to_owned(), started(server))]);
        // What the owner added comes through the permission tool.
        servers.extend(setup.servers.iter().map(|(name, server)| (name.clone(), started(server))));
        args.push(format!("--mcp-config={}", json!({"mcpServers": servers})));
    }
    args.extend(setup.folders.iter().map(|f| format!("--add-dir={}", f.display())));
    if !setup.rules.is_empty() {
        let how = if setup.quick { "--system-prompt" } else { "--append-system-prompt" };
        args.push(format!("{how}={}", setup.rules));
    }
    if let Some(model) = &setup.model {
        args.push(format!("--model={model}"));
    }
    match (&setup.session, setup.known) {
        (Some(id), true) => args.push(format!("--resume={id}")),
        (Some(id), false) => args.push(format!("--session-id={id}")),
        (None, _) => {}
    }
    args
}

/// The process of a conversation.
pub(super) fn start(setup: &Setup) -> Start {
    let mut env = Vec::new();
    if let Some(key) = &setup.key {
        env.push(("ANTHROPIC_API_KEY".to_owned(), key.clone()));
        // The key is for its own requests, not for what it runs.
        env.push(("CLAUDE_CODE_SUBPROCESS_ENV_SCRUB".to_owned(), "1".to_owned()));
    }
    setup.start(args(setup), env)
}

/// Its lines.
#[derive(Default)]
pub(super) struct Claude {
    /// The message that streams now, and those that did: their text came
    /// already when the whole message does.
    now: Option<String>,
    streamed: HashSet<String>,
    /// The block of each index of the message that streams, when it is text.
    texts: HashSet<u64>,
    /// Texts of messages that did not stream.
    whole: u64,
    session: Option<String>,
    signed_out: bool,
    /// What it said in place of an answer, which the turn's end says again.
    refused: Option<String>,
    /// That is that the plan is used up for now.
    used_up: bool,
    halted: bool,
    /// Where the pictures of tools go.
    pub pictures: PathBuf,
}

impl Claude {
    pub fn new(pictures: PathBuf) -> Self {
        Self { pictures, ..Self::default() }
    }

    fn stream(&mut self, event: &Value) -> Option<Event> {
        let block = |id: &str, index: u64| format!("{id}:{index}");
        match event["type"].as_str()? {
            "message_start" => {
                let id = event["message"]["id"].as_str()?.to_owned();
                self.streamed.insert(id.clone());
                self.texts.clear();
                self.now = Some(id);
                None
            }
            "content_block_start" if event["content_block"]["type"] == "text" => {
                self.texts.insert(event["index"].as_u64()?);
                None
            }
            "content_block_delta" if event["delta"]["type"] == "text_delta" => {
                let index = event["index"].as_u64()?;
                self.texts.insert(index);
                Some(Event::More { id: block(self.now.as_ref()?, index), more: event["delta"]["text"].as_str()?.to_owned() })
            }
            _ => None,
        }
    }

    fn assistant(&mut self, line: &Value) -> Vec<Event> {
        let message = &line["message"];
        if matches!(line["error"].as_str(), Some("authentication_failed" | "oauth_org_not_allowed")) {
            self.signed_out = true;
            return Vec::new();
        }
        // A limit that is reached and its like come as a message of their
        // own and as the reason the turn ended. The reason is what shows.
        if line["error"].as_str().is_some_and(|e| e != "max_output_tokens") {
            self.used_up = line["error"] == "rate_limit";
            self.refused = Some(texts(&message["content"])).filter(|t| !t.is_empty());
            return Vec::new();
        }
        let streamed = message["id"].as_str().is_some_and(|id| self.streamed.contains(id));
        let mut out = Vec::new();
        for block in message["content"].as_array().into_iter().flatten() {
            match block["type"].as_str() {
                Some("text") if !streamed => {
                    self.whole += 1;
                    let text = block["text"].as_str().unwrap_or_default().to_owned();
                    // With the message's own name: the count begins anew with
                    // every program, and the conversation goes on.
                    let of = message["id"].as_str().unwrap_or_default();
                    out.push(Event::Said { id: format!("{of}:whole:{}", self.whole), text });
                }
                Some("tool_use") => out.push(Event::Uses {
                    id: block["id"].as_str().unwrap_or_default().to_owned(),
                    tool: block["name"].as_str().unwrap_or_default().to_owned(),
                    with: block["input"].clone(),
                }),
                _ => {}
            }
        }
        out
    }

    fn results(&self, line: &Value) -> Vec<Event> {
        let blocks = line["message"]["content"].as_array().into_iter().flatten();
        blocks
            .filter(|b| b["type"] == "tool_result")
            .map(|b| {
                let id = b["tool_use_id"].as_str().unwrap_or_default().to_owned();
                let pictures = super::pictures::keep_all(&self.pictures, &id, images(&b["content"]));
                Event::Did { ok: b["is_error"] != true, text: texts(&b["content"]), pictures, id }
            })
            .collect()
    }

    fn system(&mut self, line: &Value) -> Vec<Event> {
        match line["subtype"].as_str() {
            Some("init") => {
                let mut out = Vec::new();
                if let Some(id) = line["session_id"].as_str()
                    && self.session.as_deref() != Some(id)
                {
                    self.session = Some(id.to_owned());
                    out.push(Event::Session(id.to_owned()));
                }
                for server in line["mcp_servers"].as_array().into_iter().flatten() {
                    let (name, status) = (server["name"].as_str().unwrap_or("?"), server["status"].as_str().unwrap_or("?"));
                    if !matches!(status, "connected" | "pending") {
                        out.push(Event::Note(format!("The tools of {name} are not there: {status}")));
                    }
                }
                for bad in line["mcp_server_errors"].as_array().into_iter().flatten() {
                    let name = bad["name"].as_str().unwrap_or("this server");
                    out.push(Event::Note(format!("The tools of {name} could not start. Test the connection in Settings.")));
                }
                out
            }
            Some("api_retry") => {
                if line["error"] == "authentication_failed" {
                    return Vec::new();
                }
                let (n, of) = (line["attempt"].as_u64().unwrap_or(1), line["max_retries"].as_u64().unwrap_or(1));
                let why = match line["error"].as_str() {
                    Some("rate_limit") => "Your limit is reached for now",
                    Some("overloaded") => "Claude is busy",
                    _ => "Claude did not answer",
                };
                vec![Event::Note(format!("{why}. Trying again, {n} of {of}"))]
            }
            Some("compact_boundary") => vec![Event::Note("The start of this conversation was summed up to make room".to_owned())],
            _ => Vec::new(),
        }
    }

    fn result(&mut self, line: &Value) -> Event {
        let refused = self.refused.take();
        let used_up = std::mem::take(&mut self.used_up);
        let silent = line["result"].as_str().unwrap_or_default().is_empty();
        let said = if silent { refused.clone().unwrap_or_default() } else { texts(&line["result"]) };
        let said = said.as_str();
        Event::Ended(if std::mem::take(&mut self.halted) {
            End::Stopped
        } else if std::mem::take(&mut self.signed_out) {
            End::SignedOut("Check your Claude connection".into())
        } else if line["is_error"] == true || line["subtype"] != "success" || refused.is_some_and(|_| silent) {
            let errors: Vec<&str> = line["errors"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            if super::connect::sign_in_error(said) || errors.iter().any(|e| super::connect::sign_in_error(e)) {
                return Event::Ended(End::SignedOut("Check your Claude connection".into()));
            }
            let why = match (said.is_empty(), errors.is_empty()) {
                (false, _) => said.to_owned(),
                (_, false) => errors.join(". "),
                _ => match line["subtype"].as_str() {
                    Some("error_max_turns") => "It stopped after the most steps it may take".to_owned(),
                    Some(other) => format!("It ended with {other}"),
                    None => "It ended with no reason given".to_owned(),
                },
            };
            if used_up { End::UsedUp(why) } else { End::failed(why) }
        } else {
            End::Done
        })
    }
}

/// What the conversation has cost so far, all of it: an estimate of Claude
/// Code's own, at the prices of the API.
fn cost(line: &Value) -> Option<Event> {
    let usd = line["total_cost_usd"].as_f64().filter(|usd| *usd > 0.0)?;
    Some(Event::Cost(Cost { usd, tokens: 0 }))
}

/// The texts of a message's content, a string or blocks.
fn texts(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// The pictures of a message's content: their type, and their bytes in base64.
fn images(content: &Value) -> Vec<(String, String)> {
    let blocks = content.as_array().into_iter().flatten().filter(|b| b["type"] == "image");
    blocks
        .filter_map(|b| Some((b["source"]["media_type"].as_str()?.to_owned(), b["source"]["data"].as_str()?.to_owned())))
        .collect()
}

impl Wire for Claude {
    fn open(&mut self) -> Vec<String> {
        Vec::new()
    }

    fn say(&mut self, message: &Message) -> Result<Vec<String>, String> {
        let mut content = vec![json!({"type": "text", "text": message.words()})];
        for picture in &message.pictures {
            let (kind, data) = super::pictures::read(picture)?;
            content.push(json!({"type": "image", "source": {"type": "base64", "media_type": kind, "data": data}}));
        }
        self.halted = false;
        Ok(vec![json!({"type": "user", "message": {"role": "user", "content": content}, "parent_tool_use_id": null}).to_string()])
    }

    /// Its documented way to end a turn: SIGINT.
    fn halt(&mut self) -> Halt {
        self.halted = true;
        Halt::Interrupt
    }

    /// It asks through Studio's own tool ([`PERMISSION`]), never on its lines.
    fn answer(&mut self, _: &str, _: &Answer) -> Vec<String> {
        Vec::new()
    }

    fn read(&mut self, line: &str) -> (Vec<Event>, Vec<String>) {
        let Ok(line) = serde_json::from_str::<Value>(line) else { return Default::default() };
        // What its helpers say is theirs: their tool calls are one line here.
        let own = line["parent_tool_use_id"].is_null();
        let events = match line["type"].as_str() {
            Some("system") => self.system(&line),
            Some("stream_event") if own => self.stream(&line["event"]).into_iter().collect(),
            Some("assistant") if own => self.assistant(&line),
            Some("user") if own => self.results(&line),
            Some("result") => cost(&line).into_iter().chain([self.result(&line)]).collect(),
            Some("rate_limit_event") => vec![Event::Used],
            _ => Vec::new(),
        };
        (events, Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::tests::setup;

    fn read(wire: &mut Claude, line: Value) -> Vec<Event> {
        wire.read(&line.to_string()).0
    }

    #[test]
    fn it_runs_the_program_as_it_is_with_only_the_owners_settings_and_studios_tools() {
        let mut setup = setup();
        setup.servers = vec![("notes".into(), setup.tools.clone().unwrap())];
        let start = start(&setup);
        let has = |arg: &str| start.args.iter().any(|a| a == arg);
        assert_eq!(start.args[0], "-p");
        for arg in ["--input-format=stream-json", "--output-format=stream-json", "--strict-mcp-config", "--setting-sources=user"] {
            assert!(has(arg), "{arg} in {:?}", start.args);
        }
        assert!(has("--permission-prompt-tool=mcp__studio__permission") && has("--permission-mode=default"));
        assert!(!start.args.iter().any(|a| a.contains("dangerously")), "it never goes past its own questions");
        let servers = start.args.iter().find_map(|a| a.strip_prefix("--mcp-config=")).unwrap();
        let servers: Value = serde_json::from_str(servers).unwrap();
        assert_eq!(servers["mcpServers"]["studio"]["env"]["H2_STUDIO"], "/tmp/chat.sock");
        let started = servers["mcpServers"].as_object().unwrap();
        assert!(started.len() == 2 && started.contains_key("notes"), "{started:?}");
        assert!(has("--allowedTools=mcp__studio"), "what the owner added is asked about");
        assert!(has("--session-id=0f1e2d3c-4b5a-4697-8877-665544332211"));
        // Without a key none is named, so its own sign-in answers.
        assert!(!start.env.iter().any(|(k, _)| k.starts_with("ANTHROPIC") || k.starts_with("CLAUDE")));

        (setup.known, setup.key) = (true, Some("sk-invented".into()));
        let start = super::start(&setup);
        assert!(start.args.contains(&"--resume=0f1e2d3c-4b5a-4697-8877-665544332211".to_owned()));
        assert!(!start.args.iter().any(|a| a.contains("sk-invented")), "a key is never on the command line");
        assert!(start.env.contains(&("ANTHROPIC_API_KEY".into(), "sk-invented".into())));
        assert!(!format!("{start:?}").contains("sk-invented"), "nor in a log");
    }

    #[test]
    fn a_quick_one_is_told_only_what_ick_tells_it() {
        let args = start(&Setup { quick: true, ..setup() }).args;
        for arg in ["--setting-sources=", "--tools=", "--disable-slash-commands", "--effort=low", "--system-prompt=Be brief.", "--strict-mcp-config"] {
            assert!(args.iter().any(|a| a == arg), "{arg} in {args:?}");
        }
        assert!(args.iter().any(|a| a.starts_with("--mcp-config=") && a.contains("chat.sock")), "it has no way to ick's guide");
        assert!(!args.iter().any(|a| a.starts_with("--append-system-prompt") || a == "--setting-sources=user"));
    }

    #[test]
    fn a_text_streams_once_and_a_tool_has_its_result() {
        let mut w = Claude::default();
        assert_eq!(read(&mut w, json!({"type": "system", "subtype": "init", "session_id": "s1", "mcp_servers": [{"name": "studio", "status": "failed"}]})), [
            Event::Session("s1".into()),
            Event::Note("The tools of studio are not there: failed".into()),
        ]);
        let stream = |event: Value| json!({"type": "stream_event", "parent_tool_use_id": null, "event": event});
        read(&mut w, stream(json!({"type": "message_start", "message": {"id": "m1"}})));
        read(&mut w, stream(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})));
        let more = |t: &str| Event::More { id: "m1:0".into(), more: t.into() };
        for t in ["Look", "ing"] {
            assert_eq!(read(&mut w, stream(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": t}}))), [more(t)]);
        }
        // The whole message repeats the text and adds the tool.
        let whole = json!({"type": "assistant", "parent_tool_use_id": null, "message": {"id": "m1", "content": [
            {"type": "text", "text": "Looking"},
            {"type": "tool_use", "id": "t1", "name": "mcp__studio__find", "input": {"text": "rifle"}},
        ]}});
        assert_eq!(read(&mut w, whole), [Event::Uses { id: "t1".into(), tool: "mcp__studio__find".into(), with: json!({"text": "rifle"}) }]);
        let did = json!({"type": "user", "parent_tool_use_id": null, "message": {"content": [
            {"type": "tool_result", "tool_use_id": "t1", "is_error": true, "content": [{"type": "text", "text": "no map"}]},
        ]}});
        assert_eq!(read(&mut w, did), [Event::Did { id: "t1".into(), ok: false, text: "no map".into(), pictures: Vec::new() }]);
        // A helper's lines are not the conversation's.
        assert!(read(&mut w, json!({"type": "assistant", "parent_tool_use_id": "t9", "message": {"id": "m2", "content": [{"type": "text", "text": "mine"}]}})).is_empty());
        // One that did not stream is whole.
        let said = read(&mut w, json!({"type": "assistant", "parent_tool_use_id": null, "message": {"id": "m3", "content": [{"type": "text", "text": "Done"}]}}));
        assert_eq!(said, [Event::Said { id: "m3:whole:1".into(), text: "Done".into() }]);
        assert_eq!(read(&mut w, json!({"type": "result", "subtype": "success", "is_error": false, "result": "Done"})), [Event::Ended(End::Done)]);
        assert!(w.read("not json").0.is_empty());
    }

    #[test]
    fn a_turn_says_what_the_conversation_cost_and_that_the_plan_was_used() {
        let mut w = Claude::default();
        let end = json!({"type": "result", "subtype": "success", "is_error": false, "result": "Done", "total_cost_usd": 0.42});
        assert_eq!(read(&mut w, end), [Event::Cost(Cost { usd: 0.42, tokens: 0 }), Event::Ended(End::Done)]);
        let used = json!({"type": "rate_limit_event", "rate_limit_info": {"status": "allowed_warning", "resetsAt": 1_798_768_800, "utilization": 0.84}});
        assert_eq!(read(&mut w, used), [Event::Used]);
    }

    #[test]
    fn a_limit_that_is_reached_is_said_once() {
        let limit = "You have reached your limit. It resets at 3pm";
        let message = json!({"type": "assistant", "parent_tool_use_id": null, "error": "rate_limit", "message": {"id": "m1", "content": [{"type": "text", "text": limit}]}});
        let mut w = Claude::default();
        assert!(read(&mut w, message.clone()).is_empty());
        let end = json!({"type": "result", "subtype": "success", "is_error": true, "result": limit});
        assert_eq!(read(&mut w, end), [Event::Ended(End::UsedUp(limit.into()))]);
        // An end that does not say why has the message's own words.
        assert!(read(&mut w, message).is_empty());
        assert_eq!(read(&mut w, json!({"type": "result", "subtype": "success", "is_error": false, "result": ""})), [Event::Ended(End::UsedUp(limit.into()))]);
        // The next turn has none of it.
        assert_eq!(read(&mut w, json!({"type": "result", "subtype": "success", "is_error": false, "result": "Done"})), [Event::Ended(End::Done)]);
    }

    #[test]
    fn it_says_why_a_turn_ended() {
        let mut w = Claude::default();
        let failed = json!({"type": "result", "subtype": "success", "is_error": true, "result": "Credit balance is too low"});
        assert_eq!(read(&mut w, failed.clone()), [Event::Ended(End::Failed("Credit balance is too low".into()))]);
        read(&mut w, json!({"type": "assistant", "parent_tool_use_id": null, "error": "authentication_failed", "message": {"id": "m", "content": [{"type": "text", "text": "Not logged in"}]}}));
        assert_eq!(read(&mut w, failed), [Event::Ended(End::SignedOut("Check your Claude connection".into()))]);
        assert!(matches!(w.halt(), Halt::Interrupt));
        assert_eq!(read(&mut w, json!({"type": "result", "subtype": "error_during_execution", "is_error": true})), [Event::Ended(End::Stopped)]);
        let busy = json!({"type": "system", "subtype": "api_retry", "attempt": 2, "max_retries": 10, "error": "overloaded"});
        assert_eq!(read(&mut w, busy), [Event::Note("Claude is busy. Trying again, 2 of 10".into())]);
        let gone = "API Error: Connection error.";
        assert_eq!(read(&mut w, json!({"type": "result", "subtype": "success", "is_error": true, "result": gone})), [Event::Ended(End::Lost(gone.into()))]);
    }

    #[test]
    fn a_message_is_one_line_with_its_pictures_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let picture = dir.path().join("a.png");
        std::fs::write(&picture, b"\x89PNG\r\n\x1a\nrest").unwrap();
        let mut message = Message::text("what is\nthis");
        message.pictures.push(picture);
        let lines = Claude::default().say(&message).unwrap();
        assert_eq!(lines.len(), 1);
        assert!(!lines[0].contains('\n'));
        let line: Value = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!(line["message"]["content"][0]["text"], "what is\nthis");
        assert_eq!(line["message"]["content"][1]["source"]["media_type"], "image/png");
        message.pictures.push(dir.path().join("gone.png"));
        assert!(Claude::default().say(&message).unwrap_err().contains("gone.png"));
    }
}
