//! `render.target`'s source (docs/extensions/agent/agent-api-render-checks.md,
//! "render.target") and `render.reflection_probe`'s
//! (docs/extensions/agent/agent-api-render.md, "render.reflection_probe"):
//! the params become a `native_render::target_tap` request the next
//! walking frame answers.

use crate::render_agent::{ReflectionProbeSource, TargetImage, TargetSource};
use agent_proto_render::{RenderReflectionProbeParams, RenderTargetParams};
use native_render::target_tap::{self, TapRequest, TapSource};

/// Registers the sources with the agent.
pub fn install() {
    crate::render_agent::set_target_source(TargetSource { arm, take });
    crate::render_agent::set_reflection_probe_source(ReflectionProbeSource { arm: arm_probe, take });
}

/// The request `render.reflection_probe`'s `p` makes: the view's probe at
/// the frame's end.
fn probe_request(p: &RenderReflectionProbeParams) -> TapRequest {
    TapRequest { source: TapSource::Probe(p.view), after_stage: None }
}

fn arm_probe(p: &RenderReflectionProbeParams) -> Result<u64, String> {
    target_tap::arm(probe_request(p))
}

/// The request `p` makes; the error names what is wrong with it.
fn request(p: &RenderTargetParams) -> Result<TapRequest, String> {
    let source = match (&p.target, p.engine_texture) {
        (Some(name), None) => TapSource::Target(target_tap::parse_target(name)?),
        (None, Some(n)) => TapSource::EngineTexture(n),
        _ => return Err("give exactly one of target and engine_texture".into()),
    };
    let after_stage = p.stage.as_ref().map(|s| (s.clone(), p.nth.unwrap_or(0)));
    Ok(TapRequest { source, after_stage })
}

fn arm(p: &RenderTargetParams) -> Result<u64, String> {
    target_tap::arm(request(p)?)
}

fn take(seq: u64) -> Option<Result<TargetImage, String>> {
    target_tap::take(seq).map(|r| r.map(|i| TargetImage { size: i.size, format: i.format, rgba: i.rgba }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(v: serde_json::Value) -> RenderTargetParams {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn the_params_become_a_request() {
        let r = request(&params(serde_json::json!({"engine_texture": 17}))).unwrap();
        assert_eq!(r, TapRequest { source: TapSource::EngineTexture(17), after_stage: None });
        let r = request(&params(serde_json::json!({"target": "game:0x13", "stage": "layers", "nth": 2}))).unwrap();
        assert_eq!(r.source, TapSource::Target(frame_types::TargetRef::Game(0x13)));
        assert_eq!(r.after_stage, Some(("layers".to_string(), 2)));
        assert!(request(&params(serde_json::json!({"target": "nope"}))).is_err());
    }

    #[test]
    fn a_probe_ask_is_read_at_the_frames_end() {
        let p = RenderReflectionProbeParams { view: 2, out: None };
        assert_eq!(probe_request(&p), TapRequest { source: TapSource::Probe(2), after_stage: None });
    }
}
