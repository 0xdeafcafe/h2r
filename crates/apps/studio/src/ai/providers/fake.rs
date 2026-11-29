//! A provider that makes tiny deterministic files and never leaves the
//! process, and a chat provider that answers from a script.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::Value;

use crate::ai::AiError;
use crate::ai::chat::{
    ChatCtx, ChatEvent, ChatProvider, ChatReply, ChatRequest, request_json,
};
use crate::ai::provider::{Cost, Ctx, Kind, Output, Privacy, Provider, Request};

/// Holds a run until it is opened.
#[derive(Default)]
pub struct Gate {
    open: Mutex<bool>,
    cv: Condvar,
}

impl Gate {
    pub fn open(&self) {
        *self.open.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.cv.notify_all();
    }

    fn pass(&self, ctx: &Ctx) -> Result<(), AiError> {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        while !*open {
            ctx.check()?;
            open = self
                .cv
                .wait_timeout(open, Duration::from_millis(10))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        Ok(())
    }
}

pub struct FakeProvider {
    id: String,
    privacy: Privacy,
    usd: f64,
    key_service: Option<String>,
    gate: Option<Arc<Gate>>,
    fail: Option<AiError>,
    /// Runs begun.
    pub runs: Arc<AtomicUsize>,
    /// Every request run, in order.
    pub seen: Arc<Mutex<Vec<Request>>>,
}

impl FakeProvider {
    pub fn new(id: &str, privacy: Privacy) -> FakeProvider {
        FakeProvider {
            id: id.to_owned(),
            privacy,
            usd: 0.04,
            key_service: None,
            gate: None,
            fail: None,
            runs: Arc::default(),
            seen: Arc::default(),
        }
    }

    /// Each run costs `usd` (estimated and reported).
    pub fn costing(mut self, usd: f64) -> FakeProvider {
        self.usd = usd;
        self
    }

    /// A cloud provider that needs a key in `service`.
    pub fn with_key(mut self, service: &str) -> FakeProvider {
        self.key_service = Some(service.to_owned());
        self
    }

    /// Runs wait at half progress until the returned gate is opened.
    pub fn gated(mut self) -> (FakeProvider, Arc<Gate>) {
        let gate = Arc::new(Gate::default());
        self.gate = Some(Arc::clone(&gate));
        (self, gate)
    }

    /// Every run fails with `e`.
    pub fn failing(mut self, e: AiError) -> FakeProvider {
        self.fail = Some(e);
        self
    }
}

fn extension(kind: Kind) -> &'static str {
    match kind {
        Kind::Image | Kind::Upscale => "png",
        Kind::Speech | Kind::Sfx => "wav",
        Kind::Model | Kind::Remesh => "glb",
    }
}

impl Provider for FakeProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn kinds(&self) -> &[Kind] {
        &Kind::ALL
    }

    fn privacy(&self) -> Privacy {
        self.privacy
    }

    fn key_service(&self) -> Option<&str> {
        self.key_service.as_deref()
    }

    fn default_model(&self) -> &str {
        "fake-1"
    }

    fn estimate(&self, req: &Request) -> Cost {
        let n = req.params["n"].as_u64().unwrap_or(1).max(1) as f64;
        Cost {
            usd: self.usd * n,
            seconds: 0.1,
        }
    }

    fn run(&self, req: &Request, ctx: &Ctx) -> Result<Output, AiError> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        self.seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(req.clone());
        ctx.progress(0.25, "started");
        ctx.check()?;
        ctx.progress(0.5, "working");
        if let Some(g) = &self.gate {
            g.pass(ctx)?;
        }
        ctx.check()?;
        if let Some(e) = &self.fail {
            return Err(e.clone());
        }
        let n = req.params["n"].as_u64().unwrap_or(1).clamp(1, 16) as usize;
        let mut files = Vec::new();
        for i in 0..n {
            let name = format!("out-{i}.{}", extension(req.kind));
            let body = format!(
                "fake:{}:{}:{}:{}",
                self.id,
                req.prompt,
                req.seed.unwrap_or(0),
                i
            );
            std::fs::write(ctx.dir.join(&name), body)
                .map_err(|e| AiError::Failed(format!("{name}: {e}")))?;
            files.push(name);
        }
        ctx.progress(0.9, "written");
        Ok(Output {
            files,
            model: "fake-1".to_owned(),
            version: "1".to_owned(),
            revised_prompt: Some(format!("{} (revised)", req.prompt)),
            usd: Some(self.usd * n as f64),
            licence: Some("test data".to_owned()),
        })
    }
}

/// A chat provider that answers from a script, one reply per call, and
/// keeps the requests it was sent (as the JSON body that would go out).
pub struct FakeChat {
    id: String,
    script: Mutex<VecDeque<ChatReply>>,
    pub requests: Arc<Mutex<Vec<Value>>>,
}

impl FakeChat {
    pub fn new(id: &str, script: Vec<ChatReply>) -> FakeChat {
        FakeChat {
            id: id.to_owned(),
            script: Mutex::new(script.into()),
            requests: Arc::default(),
        }
    }
}

impl ChatProvider for FakeChat {
    fn id(&self) -> &str {
        &self.id
    }

    fn default_model(&self) -> &str {
        "fake-chat"
    }

    fn chat(
        &self,
        req: &ChatRequest,
        ctx: &ChatCtx,
        on_event: &mut dyn FnMut(ChatEvent),
    ) -> Result<ChatReply, AiError> {
        self.requests
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(request_json(req));
        if ctx.cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        let reply = self
            .script
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
            .ok_or_else(|| AiError::Failed("the fake chat has no more replies".into()))?;
        if !reply.text.is_empty() {
            on_event(ChatEvent::Text(reply.text.clone()));
        }
        for (index, c) in reply.calls.iter().enumerate() {
            on_event(ChatEvent::ToolCall {
                index,
                name: c.name.clone(),
            });
        }
        Ok(reply)
    }
}
