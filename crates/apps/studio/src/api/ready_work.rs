//! `ready.*`: what is made of the disc in the background, as the Getting
//! ready page has it (docs/apps/studio/agent-api/agent-api-workspace.md,
//! "Getting things ready").

use paced_work::Mode;
use serde_json::Value;
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;

pub struct ReadyApi;

const STATUS: &str = r#"{"line":"how fast it goes and why, or empty with nothing left","paused":"boolean","when":"automatic|quiet|asked","work":[{"key":"disc|tags|palettes|pictures|plans|building-pieces|structures","name":"string","state":"running|waiting|after|done|failed","done":"integer","total":"integer, 0 until counted","now":"what it is at","left_out":"units that did not work out","why":"string|null","first":"put in front by hand","wanted":"a page waits for it"}]}"#;

impl Provider for ReadyApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::READY_STATUS,
                "What ick makes of the disc before it is asked for: each kind, how far it is, and how fast it goes and why. In the order it goes.",
                "{}",
                STATUS,
                "{}",
            ),
            def(
                m::READY_PAUSE,
                "Pause that work after the units under way, or let it go on. What is made is kept.",
                r#"{"on":"boolean, false to go on"}"#,
                STATUS,
                r#"{"on":false}"#,
            ),
            def(
                m::READY_FIRST,
                "Do one kind of it before the rest, with what it needs. With no key each has its own place again. A kind that is done is REFUSED.",
                r#"{"key?":"a key of ready.status"}"#,
                STATUS,
                "{}",
            ),
            def(
                m::READY_WHEN,
                "Choose when it is done with nobody asking: automatically at a pace that keeps out of the way, only when the computer is quiet, or only what a page or ready.first asks for. Kept as the person's setting.",
                r#"{"when":"automatic|quiet|asked"}"#,
                STATUS,
                r#"{"when":"automatic"}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        matches!(method, m::READY_STATUS | m::READY_PAUSE | m::READY_FIRST | m::READY_WHEN).then(|| call(app, method, &P(params)))
    }
}

fn call(app: &mut App, method: &str, p: &P<'_>) -> Reply {
    let refused = |why: String| err(code::REFUSED, why);
    match method {
        m::READY_PAUSE => {
            if !p.has("on") {
                return Err(err(code::INVALID_PARAMS, "on is required: true holds the work, false lets it go on"));
            }
            app.ready_work.pause(p.bool("on")?);
        }
        m::READY_FIRST => app.ready_work.put_first(p.opt_str("key")?).map_err(refused)?,
        m::READY_WHEN => {
            let when = p.str("when")?;
            let mode = Mode::of(when)
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("when is automatic, quiet or asked, not {when}")))?;
            app.ready_work.set_mode(mode).map_err(refused)?;
        }
        _ => {}
    }
    Ok(app.ready_json())
}
