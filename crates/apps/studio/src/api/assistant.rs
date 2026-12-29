//! `assistant.*`: the assistant's conversations (docs/apps/studio/assistant.md,
//! "The API"). `assistant.ask` is how its program asks the owner: it is held
//! until they answer. Sending, stopping and answering are the owner's
//! (`scope::OWNER_ONLY`), or a program could say yes to itself.

use serde_json::{Value, json};
use studio_proto::code;

use super::{MethodDef, P, Provider, Reply, def, err, server};
use crate::App;
use crate::assistant::conversation::{Conversation, Entry};
use crate::assistant::says;
use crate::assistant::wire::{Answer, Message, Wants};

pub struct AssistantApi;

pub(super) const ASK: &str = "assistant.ask";
const LIST: &str = "assistant.list";
const READ: &str = "assistant.read";
const SEND: &str = "assistant.send";
const STOP: &str = "assistant.stop";
const ANSWER: &str = "assistant.answer";

/// What only the owner does.
pub const OWNERS: [&str; 3] = [SEND, STOP, ANSWER];

const ONE: &str = r#"{"id":"string","name":"string","package":"string|null","map":"string|null","tag":"string|null","with":"claude|codex|rush-claude|rush-codex|ollama","used":"integer","working":"boolean","shown":"boolean","cost":"{usd,tokens}"}"#;

const METHODS: &[MethodDef] = &[
    def(
        ASK,
        "Ask the owner whether the assistant's program may use `tool` with `input`, or its question (`tool` AskUserQuestion). Held until they answer in the panel, or the turn is stopped. `text` is the JSON its permission tool returns as it is. REFUSED when no answer is under way in `conversation`",
        r#"{"conversation":"string","tool":"string","input":"object","id?":"string (the use's id)"}"#,
        r#"{"text":"string"}"#,
        r#"{"conversation":"0f1e2d3c-4b5a-4697-8877-665544332211","tool":"Bash","input":{"command":"ls"}}"#,
    ),
    def(
        LIST,
        "The assistant's conversations: those about the open package or map, or `all` of them, the latest used first. `others` counts the rest. `spark` is one Guilty Spark asked for somebody. `loading` while they are read from disk",
        r#"{"all?":"boolean"}"#,
        r#"{"conversations":"[{id,name,package,map,tag,spark,with,used,working,shown,cost}]","others":"integer","loading":"boolean"}"#,
        "{}",
    ),
    def(
        READ,
        "A conversation (`conversation`, else the one shown): what was said, each use of a tool as its one line, what waits to be sent, and the questions that wait for the owner. `cost` is what its answers came to: `usd` at the prices of the API as Claude Code estimates it, `tokens` as Codex counts them. `last` entries (default 40)",
        r#"{"conversation?":"string","last?":"integer"}"#,
        r#"{"conversation":"object","entries":"[{is: you|said|used|note, ...}]","queue":"[string]","asks":"[{id, what?, detail?, questions?}]","signed_out":"string|null"}"#,
        "{}",
    ),
    def(
        SEND,
        "The owner's Send: `text` in `conversation`, else in the one shown or a new one, with what is in front of the owner. Sent after the answer under way",
        r#"{"text":"string","conversation?":"string"}"#,
        ONE,
        r#"{"text":"Which map is this?"}"#,
    ),
    def(STOP, "The owner's Stop: ends the answer under way in `conversation`, else in the one shown", r#"{"conversation?":"string"}"#, ONE, "{}"),
    def(
        ANSWER,
        "The owner's answer to question `ask`: `answer` yes, always or no, or `picked` with what was picked for each question",
        r#"{"conversation?":"string","ask":"string","answer?":"yes|always|no","picked?":"{question id: [string]}"}"#,
        ONE,
        r#"{"ask":"ask-1","answer":"yes"}"#,
    ),
];

impl Provider for AssistantApi {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            ASK => ask(app, &p),
            LIST => list(app, &p),
            READ => read(app, &p),
            SEND => send(app, &p),
            STOP => stop(app, &p),
            ANSWER => answer(app, &p),
            _ => return None,
        })
    }
}

fn refused(why: String) -> agent_proto::RpcError {
    err(code::REFUSED, why)
}

/// The key its answer comes under. [`Held`] waits for it.
fn ask(app: &mut App, p: &P) -> Reply {
    let input = p.get("input").cloned().unwrap_or_default();
    let key = app.assistant_ask(p.str("conversation")?, p.str("tool")?, input, p.opt_str("id")?).map_err(refused)?;
    Ok(json!({"pending": key}))
}

/// A held `assistant.ask`.
pub(super) struct Held {
    call: server::Incoming,
    key: u64,
}

impl Held {
    /// `call` when it is no `assistant.ask` that waits.
    pub(super) fn take(call: server::Incoming, reply: Option<&Value>) -> Result<Held, server::Incoming> {
        match reply.and_then(|v| v["pending"].as_u64()) {
            Some(key) if call.request.method == ASK && call.request.id.is_some() => Ok(Held { call, key }),
            _ => Err(call),
        }
    }

    /// Answers it when the owner has. Whether it did.
    pub(super) fn settle(&self, app: &mut App) -> bool {
        let (Some(said), Some(id)) = (app.assistant_answered(self.key), self.call.request.id.clone()) else { return false };
        self.call.answer(Some(agent_proto::Response::ok(id, json!({"text": said.to_string()}))));
        true
    }
}

fn one(app: &App, c: &Conversation) -> Value {
    json!({
        "id": c.id, "name": c.name(), "package": c.about.package, "map": c.about.map, "tag": c.about.tag,
        "spark": c.spark, "with": c.choice.id(), "used": c.used, "working": app.assistant.working(&c.id),
        "shown": app.assistant.shown.as_ref() == Some(&c.id), "cost": c.whole_cost(),
    })
}

fn list(app: &mut App, p: &P) -> Reply {
    app.assistant_open();
    let (mine, others) = app.assistant.about(&app.assistant_about());
    let all = p.bool("all")?;
    let rows: Vec<Value> = if all { app.assistant.list.iter().map(|c| one(app, c)).collect() } else { mine.iter().map(|c| one(app, c)).collect() };
    Ok(json!({"conversations": rows, "others": if all { 0 } else { others }, "loading": app.assistant.loading()}))
}

/// The conversation a call names, else the one shown.
fn named(app: &mut App, p: &P) -> Result<String, agent_proto::RpcError> {
    app.assistant_open();
    let id = p.opt_str("conversation")?.map(str::to_owned).or_else(|| app.assistant.shown.clone());
    if id.is_none() {
        return Err(err(code::INVALID_PARAMS, "no conversation is open: assistant.list has those there are"));
    }
    id.filter(|id| app.assistant.get(id).is_some()).ok_or_else(|| err(code::INVALID_PARAMS, "no such conversation: assistant.list has them"))
}

fn read(app: &mut App, p: &P) -> Reply {
    let id = named(app, p)?;
    let last = p.opt_usize("last")?.unwrap_or(40);
    let c = app.assistant.get(&id).expect("named above");
    let entries: Vec<Value> = c.entries[c.entries.len().saturating_sub(last)..]
        .iter()
        .map(|e| {
            let mut v = serde_json::to_value(e).unwrap_or_default();
            if let Entry::Used { tool, with, .. } = e {
                v["line"] = json!(says::line(tool, with));
                // Only the owner looking at the card gets the local renders.
                if let Some(change) = v["changed"].as_object_mut() {
                    change.remove("comparison");
                }
            }
            v
        })
        .collect();
    let talk = app.assistant.talk(&id);
    let asks: Vec<Value> = talk
        .into_iter()
        .flat_map(|t| &t.asks)
        .map(|o| match &o.ask.wants {
            Wants::Leave { what, detail, always } => json!({"id": o.ask.id, "what": what, "detail": detail, "always": always}),
            Wants::Answers(questions) => json!({"id": o.ask.id, "questions": questions.iter().map(|q| json!({
                "id": q.id, "text": q.text, "several": q.several,
                "choices": q.choices.iter().map(|(label, _)| label).collect::<Vec<_>>(),
            })).collect::<Vec<_>>()}),
        })
        .collect();
    Ok(json!({
        "conversation": one(app, c),
        "entries": entries,
        "queue": talk.into_iter().flat_map(|t| &t.queue).map(|m| &m.text).collect::<Vec<_>>(),
        "asks": asks,
        "signed_out": talk.and_then(|t| t.signed_out.as_ref()),
    }))
}

fn shown(app: &App, id: &str) -> Reply {
    app.assistant.get(id).map(|c| one(app, c)).ok_or_else(|| refused("That conversation is gone".to_owned()))
}

fn send(app: &mut App, p: &P) -> Reply {
    let text = p.str("text")?.to_owned();
    let id = match p.opt_str("conversation")? {
        None => app.ask_assistant(text).map_err(refused)?,
        Some(_) => {
            let id = named(app, p)?;
            let message = Message { about: app.assistant_goes_along(), ..Message::text(text) };
            app.assistant_send(&id, message).map_err(refused)?;
            id
        }
    };
    shown(app, &id)
}

fn stop(app: &mut App, p: &P) -> Reply {
    let id = named(app, p)?;
    app.assistant_stop(&id);
    shown(app, &id)
}

fn answer(app: &mut App, p: &P) -> Reply {
    let id = named(app, p)?;
    let answer = match (p.get("picked").and_then(Value::as_object), p.opt_str("answer")?) {
        (Some(picked), _) => Answer::Told(
            picked
                .iter()
                .map(|(q, v)| (q.clone(), v.as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_owned)).collect()))
                .collect(),
        ),
        (None, Some("yes")) => Answer::Yes,
        (None, Some("always")) => Answer::Always,
        (None, Some("no")) => Answer::No,
        _ => return Err(err(code::INVALID_PARAMS, "answer: yes, always or no, or picked for a question")),
    };
    app.assistant_answer(&id, p.str("ask")?, &answer).map_err(refused)?;
    shown(app, &id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Api;
    use crate::assistant::tests::Bench;

    #[test]
    fn the_owner_sends_reads_answers_and_stops() {
        let mut b = Bench::new();
        let mut api = Api::new();
        let sent = api.call(&mut b.app, SEND, json!({"text": "hello"})).unwrap();
        let id = sent["id"].as_str().unwrap().to_owned();
        assert_eq!((sent["working"].clone(), sent["with"].clone(), sent["shown"].clone()), (json!(true), json!("claude"), json!(true)));
        let held = api.call(&mut b.app, ASK, json!({"conversation": id, "tool": "Bash", "input": {"command": "ls"}})).unwrap();
        let key = held["pending"].as_u64().unwrap();
        let read = api.call(&mut b.app, READ, json!({})).unwrap();
        assert_eq!((read["asks"][0]["what"].clone(), read["entries"][0]["is"].clone()), (json!("Run a command"), json!("you")));
        api.call(&mut b.app, ANSWER, json!({"ask": read["asks"][0]["id"], "answer": "no"})).unwrap();
        assert_eq!(b.app.assistant_answered(key).unwrap()["behavior"], "deny");
        api.call(&mut b.app, STOP, json!({})).unwrap();
        let all = api.call(&mut b.app, LIST, json!({})).unwrap();
        assert_eq!(all["conversations"].as_array().unwrap().len(), 1);
        assert!(api.call(&mut b.app, READ, json!({"conversation": "nobody"})).is_err());
    }

    #[test]
    fn its_own_program_cannot_answer_for_the_owner() {
        for method in OWNERS {
            assert!(crate::api::scope::chat_refusal(method).is_some(), "{method}");
        }
        assert!(crate::api::scope::chat_refusal(ASK).is_none());
    }

    #[test]
    fn a_step_of_the_owners_runs_as_the_owner() {
        let mut b = Bench::new();
        let mut api = Api::new();
        let id = b.asks("which");
        let args = json!({"method": "session.status"});
        let reply = json!({"refused": {"words": "Yours", "owner": {"method": "session.status", "params": {}, "words": "Do it"}}});
        b.app.assistant_ran(&json!({"conversation": id, "name": "call", "arguments": args}), &reply);
        b.says(&[json!({"type": "assistant", "message": {"id": "m", "content": [{"type": "tool_use", "id": "t", "name": "mcp__studio__call", "input": args}]}})]);
        b.app.assistant_do_yours(&id, "t");
        api.settle_waits(&mut b.app);
        assert!(b.app.assistant.errands.is_empty());
        let c = b.app.assistant.get(&id).unwrap();
        assert!(matches!(c.entries.last(), Some(Entry::Used { yours: Some(y), .. }) if y.done), "{:?}", c.entries);
    }
}
