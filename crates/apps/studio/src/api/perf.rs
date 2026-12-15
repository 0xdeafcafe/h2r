//! `studio.perf`: the window's frame timing (`crate::perf`,
//! docs/apps/studio/agent-api/agent-api.md, "studio.perf").

use agent_proto::host_threads;
use serde_json::Value;
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::perf;

pub struct Perf;

impl Provider for Perf {
    fn methods(&self) -> Vec<MethodDef> {
        vec![def(
            m::STUDIO_PERF,
            "Frame timing over the last frames: frame ms (mean, p50, p95, max), fps, allocations per frame, the costliest stages and the redraw mode; reset starts a fresh window",
            r#"{"frames?":"integer (1..240, default every frame kept)","top?":"integer (1..64, default 10)","reset?":"boolean"}"#,
            r#"{"frames":"integer","frame_ms":{"mean":"number","p50":"number","p95":"number","max":"number"},"fps":"number|null","allocations":"{mean,max}|null","top":"[{stage,mean_ms,max_ms,frames}]","redraw":{"mode":"continuous|on-demand","drawn":"integer","skipped":"integer","reason":"string"}}"#,
            r#"{"top":10}"#,
        )]
    }

    fn call(&mut self, _app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        (method == m::STUDIO_PERF).then(|| call(&P(params)))
    }
}

fn call(p: &P<'_>) -> Reply {
    let frames = p.opt_u64("frames")?;
    if frames.is_some_and(|n| n == 0 || n > perf::WINDOW as u64) {
        return Err(err(
            code::INVALID_PARAMS,
            format!("frames is 1 to {}", perf::WINDOW),
        ));
    }
    let top = p.opt_u64("top")?.unwrap_or(perf::TOP as u64);
    if top == 0 || top > 64 {
        return Err(err(code::INVALID_PARAMS, "top is 1 to 64"));
    }
    let stats = perf::stats(frames.map(|n| n as usize), top as usize);
    let out = stats.json();
    // The summary first, then the fresh window: a before/after pair is
    // reset, act, read.
    if p.bool("reset")? {
        perf::with(perf::Recorder::reset);
    }
    Ok(out)
}

/// `studio.threads`: CPU per thread name since the last call. Studio answers
/// between frames, so the call never waits out a window: it keeps the last
/// snapshot (`agent_proto::host_threads`) and answers the change since it.
/// The first call only takes the snapshot and answers `UNAVAILABLE`.
#[derive(Default)]
pub struct Threads {
    last: Option<host_threads::Snapshot>,
}

impl Threads {
    /// The report since the snapshot kept, or `None` for the first call;
    /// `next` is kept for the call after.
    fn since_last(&mut self, next: host_threads::Snapshot) -> Option<host_threads::Report> {
        let report = self.last.as_ref().map(|prev| host_threads::Report::between(prev, &next));
        self.last = Some(next);
        report
    }
}

impl Provider for Threads {
    fn methods(&self) -> Vec<MethodDef> {
        vec![def(
            m::STUDIO_THREADS,
            "CPU per thread name since the last studio.threads call (the first call starts the window and answers UNAVAILABLE), costliest first; 100 is one core",
            "{}",
            r#"{"window_ms":"integer, since the last call","process_cpu_percent":"number|null","threads":"[{name,count,cpu_percent,cpu_ms}]"}"#,
            "{}",
        )]
    }

    fn call(&mut self, _app: &mut App, method: &str, _params: &Value) -> Option<Reply> {
        (method == m::STUDIO_THREADS).then(|| {
            let Some(next) = host_threads::snapshot() else {
                return Err(err(
                    agent_proto::code::UNAVAILABLE,
                    "this host cannot list its threads' CPU",
                ));
            };
            match self.since_last(next) {
                Some(report) => Ok(report.to_value()),
                None => Err(err(
                    agent_proto::code::UNAVAILABLE,
                    "window started; call studio.threads again for the CPU since this call",
                )),
            }
        })
    }
}
