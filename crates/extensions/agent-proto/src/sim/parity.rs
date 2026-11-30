//! `sim.parity.capture`, `sim.parity.status`, `sim.parity.stop`: a trace
//! of the machine's RAM at the entry and exit of the next N Rust ticks, for
//! the tick-by-tick parity harness against the lifted original
//! (docs/rewrites/sim-rewrite.md, "Verification ladder", rung 2b;
//! docs/extensions/agent/agent-api-sim.md, "sim.parity").

use serde::{Deserialize, Serialize};

/// The most ticks one capture takes (a minute at 30 Hz).
pub const MAX_TICKS: u32 = 1800;
/// Ticks when the request gives none.
pub const DEFAULT_TICKS: u32 = 90;
/// The directory under the agent output root the traces go in.
pub const DIR: &str = "sim-parity";
/// A trace's file suffix.
pub const SUFFIX: &str = ".h2pt";

/// `sim.parity.capture`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureParams {
    /// The trace's file name, less `.h2pt` (input-log name rules).
    pub name: String,
    /// The scenario it shows, from `scripts/sim-parity-scenarios.tsv`.
    #[serde(default)]
    pub scenario: Option<String>,
    /// Ticks to capture, 1 to [`MAX_TICKS`] (default [`DEFAULT_TICKS`]).
    #[serde(default)]
    pub ticks: Option<u32>,
    /// Overwrite a trace of that name.
    #[serde(default)]
    pub replace: bool,
}

/// What `sim.parity.capture`, `status` and `stop` answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureStatus {
    /// A capture is armed or running.
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The trace file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Whole ticks written.
    pub ticks: u32,
    pub ticks_wanted: u32,
    /// Page bytes written.
    pub bytes: u64,
    /// The game tick count of the trace's first tick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_tick: Option<u32>,
    /// Why the capture stopped short.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::method;

    #[test]
    fn the_methods_are_sim_methods_and_the_params_default() {
        for m in [method::PARITY_CAPTURE, method::PARITY_STATUS, method::PARITY_STOP] {
            assert!(method::ALL.contains(&m), "{m}");
        }
        let p: CaptureParams = serde_json::from_str(r#"{"name":"walk-1"}"#).unwrap();
        assert_eq!((p.ticks, p.scenario, p.replace), (None, None, false));
        assert!(serde_json::from_str::<CaptureParams>(r#"{"name":"a","tick":3}"#).is_err());
    }
}
