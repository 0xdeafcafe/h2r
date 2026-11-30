//! `sim.parity.capture`, `sim.parity.status`, `sim.parity.stop`
//! (docs/extensions/agent/agent-api-sim.md, "sim.parity"): a trace of the next N
//! Rust ticks for the parity harness (docs/rewrites/sim-rewrite.md,
//! "Verification ladder", rung 2b). The tick driver writes it
//! (`sim_bridge::parity`); these methods arm, read and end it.
//!
//! The capture is a game method so it can name the map the game has
//! loaded; status and stop read the driver's state on the connection's
//! thread.

use std::path::{Path, PathBuf};

use agent_proto::sim::method;
use agent_proto::sim::parity::{self as wire, CaptureParams, CaptureStatus};
use agent_proto::{RpcError, code, valid_log_name};
use engine::parity_trace::Header;
use serde_json::Value;

use crate::{Access, Agent};

fn reply(s: sim_bridge::parity::Status) -> CaptureStatus {
    CaptureStatus {
        active: s.active,
        name: s.name,
        path: s.path.map(|p| p.display().to_string()),
        ticks: s.ticks,
        ticks_wanted: s.ticks_wanted,
        bytes: s.bytes,
        first_tick: s.first_tick,
        error: s.error,
    }
}

fn to_value(s: CaptureStatus) -> Result<Value, RpcError> {
    serde_json::to_value(s).map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))
}

/// The trace's path under `root` and the spec the driver takes, or why
/// the request is refused.
pub fn spec(root: &Path, p: &CaptureParams, map: Option<&str>) -> Result<sim_bridge::parity::Spec, RpcError> {
    let bad = |m: String| RpcError::new(code::INVALID_PARAMS, m);
    if !valid_log_name(&p.name) {
        return Err(bad("name: 1 to 64 of a-z A-Z 0-9 . _ -, not starting with a dot".into()));
    }
    let ticks = p.ticks.unwrap_or(wire::DEFAULT_TICKS);
    if !(1..=wire::MAX_TICKS).contains(&ticks) {
        return Err(bad(format!("ticks: 1 to {}", wire::MAX_TICKS)));
    }
    let Some(map) = map else {
        return Err(RpcError::new(code::INVALID_REQUEST, "no map is loaded"));
    };
    let path: PathBuf = root.join(wire::DIR).join(format!("{}{}", p.name, wire::SUFFIX));
    if path.exists() && !p.replace {
        return Err(bad(format!("{} exists; \"replace\": true overwrites it", path.display())));
    }
    Ok(sim_bridge::parity::Spec {
        path,
        header: Header {
            map: map.to_owned(),
            scenario: p.scenario.clone().unwrap_or_default(),
            name: p.name.clone(),
            ticks_wanted: ticks,
        },
    })
}

/// Adds the three methods.
pub fn install(agent: &Agent) {
    agent.add_game_method(method::PARITY_CAPTURE, Access::Act, |v, ctx| {
        let p: CaptureParams = serde_json::from_value(v).map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))?;
        let spec = spec(&agent_proto::output_dir(), &p, ctx.at.map.as_deref())?;
        sim_bridge::parity::arm(spec).map_err(|e| RpcError::new(code::BUSY, e))?;
        to_value(reply(sim_bridge::parity::status()))
    });
    agent.add_method(method::PARITY_STATUS, Access::Read, |_| to_value(reply(sim_bridge::parity::status())));
    agent.add_method(method::PARITY_STOP, Access::Act, |_| to_value(reply(sim_bridge::parity::stop())));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(name: &str, ticks: Option<u32>) -> CaptureParams {
        CaptureParams { name: name.into(), scenario: Some("walk".into()), ticks, replace: false }
    }

    #[test]
    fn a_capture_goes_under_the_output_root_and_bad_requests_are_named() {
        let root = std::env::temp_dir().join(format!("parity-spec-{}", std::process::id()));
        let s = spec(&root, &params("walk-1", None), Some("lockout")).unwrap();
        assert_eq!(s.path, root.join("sim-parity").join("walk-1.h2pt"));
        assert_eq!(
            (s.header.map.as_str(), s.header.scenario.as_str(), s.header.ticks_wanted),
            ("lockout", "walk", wire::DEFAULT_TICKS)
        );
        assert!(spec(&root, &params(".x", None), Some("lockout")).unwrap_err().message.contains("name"));
        assert!(spec(&root, &params("a", Some(0)), Some("lockout")).unwrap_err().message.contains("ticks"));
        assert!(spec(&root, &params("a", Some(wire::MAX_TICKS + 1)), Some("lockout")).is_err());
        assert!(spec(&root, &params("a", None), None).unwrap_err().message.contains("map"));
    }
}
