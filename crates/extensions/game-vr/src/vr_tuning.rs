//! `vr.tuning` and `vr.tuning.set`: the VR tuning in force, and its live edit
//! (docs/extensions/agent/agent-api-input.md, "vr.tuning").
//!
//! The values live in `frame_types::vr_tuning`; the map loader installs the
//! `content/vr` package's item there (`game::vr_tuning_package`), and a call
//! here replaces it while the game runs, so the next frame or tick reads it.
//! An edit is refused outside a solo game for the same reason a grip edit is
//! (`vr_grip::lease`): the item is client scope, and a session of peers should
//! not differ by an edit made on one of them.

use agent_proto::{RpcError, code};
use agent_proto_vr::method;
use frame_types::vr_tuning::{self, VrTuning};
use serde::Deserialize;
use serde_json::{Value, json};

/// What `vr.tuning.set` takes: the whole tuning (a field left out keeps its
/// default, as in the item's file) or `reset`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetParams {
    #[serde(default)]
    pub tuning: Option<VrTuning>,
    #[serde(default)]
    pub reset: bool,
}

/// Puts the tuning `p` names in force, or the defaults back; answers what is
/// in force. Nothing changes on a refusal.
pub fn set(p: SetParams) -> Result<VrTuning, RpcError> {
    match (p.tuning, p.reset) {
        (Some(_), true) | (None, false) => Err(RpcError::new(
            code::INVALID_PARAMS,
            "vr.tuning.set takes either {tuning} or {reset: true}",
        )),
        (None, true) => {
            vr_tuning::reset();
            Ok(vr_tuning::get())
        }
        (Some(t), false) => {
            t.check().map_err(|e| RpcError::new(code::INVALID_PARAMS, e))?;
            vr_tuning::set(t);
            Ok(vr_tuning::get())
        }
    }
}

fn answer(t: VrTuning) -> Result<Value, RpcError> {
    serde_json::to_value(json!({ "tuning": t, "defaults": t == VrTuning::default() }))
        .map_err(|e| RpcError::new(code::UNAVAILABLE, e.to_string()))
}

/// Registers the two methods on `agent`.
pub fn install(agent: &agent::Agent) {
    agent.add_game_method(method::VR_TUNING, agent::Access::Read, |_, _| {
        answer(vr_tuning::get())
    });
    agent.add_game_method(method::VR_TUNING_SET, agent::Access::Act, |value, ctx| {
        let p: SetParams = serde_json::from_value(value)
            .map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))?;
        let (view, live) = ctx.read_guest(|m| {
            (
                crate::agent_glue::session_view(m),
                crate::agent_glue::live_edit_refusal(m),
            )
        })?;
        crate::vr_grip::lease(view, live)?;
        answer(set(p)?)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test: the tuning is a process global.
    #[test]
    fn set_puts_a_tuning_in_force_checks_it_and_reset_restores_the_default() {
        let mut t = VrTuning::default();
        t.hud.distance_m = 3.0;
        let got = set(SetParams { tuning: Some(t), reset: false }).unwrap();
        assert_eq!(got.hud.distance_m, 3.0);
        assert_eq!(vr_tuning::get().hud.distance_m, 3.0);

        let mut bad = VrTuning::default();
        bad.hud.distance_m = 0.0;
        let e = set(SetParams { tuning: Some(bad), reset: false }).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS);
        assert_eq!(vr_tuning::get().hud.distance_m, 3.0, "a refused edit changes nothing");

        assert!(set(SetParams { tuning: None, reset: false }).is_err());
        assert_eq!(set(SetParams { tuning: None, reset: true }).unwrap(), VrTuning::default());
        assert_eq!(vr_tuning::get(), VrTuning::default());
    }

    #[test]
    fn the_params_read_a_partial_tuning() {
        let p: SetParams = serde_json::from_value(json!({"tuning": {"snap": {"cone_deg": 8.0}}})).unwrap();
        let t = p.tuning.unwrap();
        assert_eq!(t.snap.cone_deg, 8.0);
        assert_eq!(t.snap.pull_gain, VrTuning::default().snap.pull_gain);
    }
}
