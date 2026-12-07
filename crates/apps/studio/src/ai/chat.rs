//! The text model provider: a model that answers in text (and may call
//! tools), with the answer streamed. [`OpenAiChat`] speaks OpenAI's chat
//! completions; the transport is a trait so tests never touch the network.
//! The script editor's Ask AI edit (`ui/script_ai.rs`) is built on
//! [`ChatProvider`] (docs/apps/studio/agent-api/agent-api-media.md, "AI jobs").
//! Studio's Chat is a Rush session, not this (docs/apps/studio/studio-chat.md).

use std::io::{BufRead, BufReader};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use super::AiError;
use super::keys::{self, KeyStore, Secret};
use super::provider::Privacy;

/// The provider the script editor's Ask AI edit uses.
pub const SCRIPT_PROVIDER: &str = "openai";

pub const OPENAI_CHAT_URL: &str = "https://api.openai.com/v1/chat/completions";
/// The model the chat uses unless [`MODEL_VAR`] names another.
pub const DEFAULT_CHAT_MODEL: &str = "gpt-6.2-sol";
/// The switch that names the chat model (docs/runtime/switches.md).
pub const MODEL_VAR: &str = "H2_CHAT_MODEL";

/// The chat model: `H2_CHAT_MODEL` when set and not blank, else
/// [`DEFAULT_CHAT_MODEL`].
pub fn chat_model() -> String {
    model_from(std::env::var(MODEL_VAR).ok().as_deref())
}

/// [`chat_model`] for a given value of the switch.
pub fn model_from(value: Option<&str>) -> String {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        Some(m) => m.to_owned(),
        None => DEFAULT_CHAT_MODEL.to_owned(),
    }
}

/// A function the model may call.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    /// JSON Schema of the arguments.
    pub parameters: Value,
}

/// A call the model made. `arguments` is the JSON text the model wrote.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    System(String),
    User(String),
    Assistant { text: String, calls: Vec<ToolCall> },
    ToolResult { call_id: String, content: String },
}

#[derive(Clone, Debug)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolDef>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

/// What the stream shows while it is read.
#[derive(Clone, Debug, PartialEq)]
pub enum ChatEvent {
    /// A piece of the answer's text.
    Text(String),
    /// The model began a tool call.
    ToolCall { index: usize, name: String },
}

/// A whole answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatReply {
    pub text: String,
    pub calls: Vec<ToolCall>,
    pub usage: Usage,
    /// `stop`, `tool_calls`, `length`...
    pub finish: String,
}

/// What a chat is given: the keys and the cancel flag.
pub struct ChatCtx {
    pub keys: Arc<dyn KeyStore>,
    pub cancel: Arc<AtomicBool>,
}

pub trait ChatProvider: Send + Sync {
    fn id(&self) -> &str;
    fn privacy(&self) -> Privacy {
        Privacy::Cloud
    }
    fn key_service(&self) -> Option<&str> {
        None
    }
    fn default_model(&self) -> &str;
    /// Streams the answer through `on_event` and returns it whole.
    fn chat(
        &self,
        req: &ChatRequest,
        ctx: &ChatCtx,
        on_event: &mut dyn FnMut(ChatEvent),
    ) -> Result<ChatReply, AiError>;
}

/// The request body for OpenAI's chat completions.
pub fn request_json(req: &ChatRequest) -> Value {
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|m| match m {
            Message::System(t) => json!({"role": "system", "content": t}),
            Message::User(t) => json!({"role": "user", "content": t}),
            Message::Assistant { text, calls } => {
                let mut v = json!({
                    "role": "assistant",
                    "content": if text.is_empty() { Value::Null } else { json!(text) },
                });
                if !calls.is_empty() {
                    v["tool_calls"] = calls
                        .iter()
                        .map(|c| {
                            json!({
                                "id": c.id,
                                "type": "function",
                                "function": {"name": c.name, "arguments": c.arguments},
                            })
                        })
                        .collect();
                }
                v
            }
            Message::ToolResult { call_id, content } => {
                json!({"role": "tool", "tool_call_id": call_id, "content": content})
            }
        })
        .collect();
    let mut body = json!({
        "model": req.model,
        "messages": messages,
        "stream": true,
        "stream_options": {"include_usage": true},
    });
    if !req.tools.is_empty() {
        body["tools"] = req
            .tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters,
                    },
                })
            })
            .collect();
    }
    body
}

/// Reads a server-sent-event stream of chat completion chunks, a line at a
/// time, into a [`ChatReply`].
#[derive(Default)]
pub struct Accumulator {
    reply: ChatReply,
    done: bool,
}

impl Accumulator {
    /// Whether the stream said `[DONE]`.
    pub fn done(&self) -> bool {
        self.done
    }

    pub fn finish(self) -> ChatReply {
        self.reply
    }

    pub fn line(&mut self, line: &str, on_event: &mut dyn FnMut(ChatEvent)) -> Result<(), AiError> {
        let Some(data) = line.trim().strip_prefix("data:") else {
            return Ok(());
        };
        let data = data.trim();
        if data.is_empty() {
            return Ok(());
        }
        if data == "[DONE]" {
            self.done = true;
            return Ok(());
        }
        let chunk: Value = serde_json::from_str(data)
            .map_err(|_| AiError::Failed("chat stream: a chunk was not JSON".into()))?;
        if chunk.get("error").is_some() {
            return Err(AiError::Failed("chat stream: the service sent an error".into()));
        }
        if let Some(u) = chunk.get("usage").filter(|u| u.is_object()) {
            self.reply.usage = Usage {
                prompt_tokens: u["prompt_tokens"].as_u64().unwrap_or(0),
                completion_tokens: u["completion_tokens"].as_u64().unwrap_or(0),
            };
        }
        let Some(choice) = chunk["choices"].get(0) else {
            return Ok(());
        };
        if let Some(f) = choice["finish_reason"].as_str() {
            self.reply.finish = f.to_owned();
        }
        let delta = &choice["delta"];
        if let Some(t) = delta["content"].as_str() {
            if !t.is_empty() {
                self.reply.text.push_str(t);
                on_event(ChatEvent::Text(t.to_owned()));
            }
        }
        if let Some(calls) = delta["tool_calls"].as_array() {
            for c in calls {
                let index = c["index"].as_u64().unwrap_or(0) as usize;
                if index > 63 {
                    return Err(AiError::Failed("chat stream: too many tool calls".into()));
                }
                while self.reply.calls.len() <= index {
                    self.reply.calls.push(ToolCall::default());
                }
                let call = &mut self.reply.calls[index];
                if let Some(id) = c["id"].as_str() {
                    call.id = id.to_owned();
                }
                if let Some(name) = c["function"]["name"].as_str() {
                    let first = call.name.is_empty();
                    call.name.push_str(name);
                    if first && !call.name.is_empty() {
                        on_event(ChatEvent::ToolCall {
                            index,
                            name: call.name.clone(),
                        });
                    }
                }
                if let Some(a) = c["function"]["arguments"].as_str() {
                    call.arguments.push_str(a);
                }
            }
        }
        Ok(())
    }
}

/// Posts a chat request and hands the stream's lines over.
pub trait ChatTransport: Send + Sync {
    /// `on_line` returns false to stop reading.
    fn stream(
        &self,
        body: &str,
        key: &Secret,
        on_line: &mut dyn FnMut(&str) -> bool,
    ) -> Result<(), AiError>;
}

fn status_error(code: u16) -> AiError {
    let message = format!("OpenAI chat returned HTTP {code}");
    match code {
        401 | 403 => AiError::Unauthenticated(message),
        429 => AiError::Quota(message),
        _ => AiError::Failed(message),
    }
}

/// HTTPS to OpenAI. Only this sees the bearer header, and neither the
/// service's error text nor the transport's diagnostics are passed on.
pub struct Https;

impl ChatTransport for Https {
    fn stream(
        &self,
        body: &str,
        key: &Secret,
        on_line: &mut dyn FnMut(&str) -> bool,
    ) -> Result<(), AiError> {
        let client = ureq::AgentBuilder::new().redirects(0).build();
        let response = client
            .post(OPENAI_CHAT_URL)
            .timeout(Duration::from_secs(600))
            .set("Content-Type", "application/json")
            .set("Authorization", &format!("Bearer {}", key.expose()))
            .send_string(body);
        let response = match response {
            Ok(r) if r.status() == 200 => r,
            Ok(r) => return Err(status_error(r.status())),
            Err(ureq::Error::Status(status, _)) => return Err(status_error(status)),
            Err(ureq::Error::Transport(_)) => {
                return Err(AiError::Failed("OpenAI chat connection failed".into()));
            }
        };
        for line in BufReader::new(response.into_reader()).lines() {
            let line =
                line.map_err(|_| AiError::Failed("OpenAI chat response interrupted".into()))?;
            if !on_line(&line) {
                break;
            }
        }
        Ok(())
    }
}

/// OpenAI's chat completions with function tools.
pub struct OpenAiChat {
    model: String,
    transport: Box<dyn ChatTransport>,
}

impl Default for OpenAiChat {
    fn default() -> Self {
        OpenAiChat::with_transport(&chat_model(), Box::new(Https))
    }
}

impl OpenAiChat {
    pub fn with_transport(model: &str, transport: Box<dyn ChatTransport>) -> OpenAiChat {
        OpenAiChat {
            model: model.to_owned(),
            transport,
        }
    }
}

impl ChatProvider for OpenAiChat {
    fn id(&self) -> &str {
        "openai"
    }

    fn key_service(&self) -> Option<&str> {
        Some(keys::OPENAI)
    }

    fn default_model(&self) -> &str {
        &self.model
    }

    fn chat(
        &self,
        req: &ChatRequest,
        ctx: &ChatCtx,
        on_event: &mut dyn FnMut(ChatEvent),
    ) -> Result<ChatReply, AiError> {
        let key = ctx.keys.get(keys::OPENAI)?;
        let body = request_json(req).to_string();
        let mut acc = Accumulator::default();
        let mut failure: Option<AiError> = None;
        self.transport.stream(&body, &key, &mut |line| {
            if ctx.cancel.load(Ordering::Relaxed) {
                return false;
            }
            if let Err(e) = acc.line(line, on_event) {
                failure = Some(e);
                return false;
            }
            !acc.done()
        })?;
        if ctx.cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        if let Some(e) = failure {
            return Err(e);
        }
        let reply = acc.finish();
        if reply.finish.is_empty() && reply.text.is_empty() && reply.calls.is_empty() {
            return Err(AiError::Failed("OpenAI chat sent no answer".into()));
        }
        Ok(reply)
    }
}
