//! Lighting Dynamic's own bake, started by the game
//! (docs/engine/native-render/lighting/dynamic-live-gi.md, "Before the
//! bounce exists"): a BSP drawn under Dynamic with no live-bounce file has
//! that bake run beside the game, once, through the rebake
//! (`lightmap_state::rebake`, `rebake_job`), when the game bakes on its own
//! (`lighting.background_rebuild`, `crate::auto_rebake::enabled`). The game
//! thread only looks up a set: [`frame`] is a lock and a lookup. What it
//! decides by and what `lighting.state` says ([`status`]) are
//! `level_light::dynamic_prep`'s.
use serde_json::{Value, json};

pub(crate) use level_light::dynamic_prep::chosen;

/// Once a walk, from the sun's frame: notes the Lighting drawn and, under
/// Dynamic, starts the bake of the active BSP when it has no live bounce
/// file, none was tried, and the game bakes on its own.
pub(crate) fn frame(dynamic: bool) {
    level_light::dynamic_prep::set_chosen(dynamic);
    level_light::dynamic_prep::set_auto_bake(crate::auto_rebake::enabled());
    // Live light only, or the game bakes nothing on its own
    // (`lighting.background_rebuild` off, its default): Dynamic stays on
    // the no-bake path and never starts the bounce bake (a live bounce
    // file already there still draws).
    if !dynamic || level_light::dynamic_prep::live_only() || !crate::auto_rebake::enabled() {
        return;
    }
    let Some(a) = crate::lightmap_state::active_live() else { return };
    if level_light::dynamic_prep::tried(&a.map, a.bsp) || crate::rebake_job::running() {
        return;
    }
    level_light::dynamic_prep::try_once(&a.map, a.bsp);
    // A file the world took is the bounce; one it refused (an older
    // version, another bundle's, a bundle with no sun) is baked again once.
    if a.file && a.refused.is_none() {
        return;
    }
    match crate::lightmap_state::rebake(json!({"bsp": a.bsp})) {
        Ok(_) => {
            level_light::dynamic_prep::set_refused(None);
            logging::info!(target: "native_world", "{} BSP {}: Dynamic has no live bounce; baking it beside the game", a.map, a.bsp);
        }
        Err(e) => {
            logging::info!(target: "native_world", "{} BSP {}: Dynamic has no live bounce and the bake did not start ({})", a.map, a.bsp, e.message);
            level_light::dynamic_prep::set_refused(Some(e.message));
        }
    }
}

/// `lighting.state`'s `dynamic` (`level_light::dynamic_prep::status`) for the
/// rebake and the active BSP the game holds.
pub(crate) fn status() -> Value {
    let job = crate::rebake_job::state();
    let active = crate::lightmap_state::active_live();
    level_light::dynamic_prep::set_auto_bake(crate::auto_rebake::enabled());
    level_light::dynamic_prep::status(&job, active.as_ref())
}

/// `lighting.live_only`: reads whether Dynamic is held on its live, no-bake
/// path, and with `on` sets it. Turning it off lets the next Dynamic frame
/// bake as it always has; turning it on stops a bake not yet started (one
/// under way is `lighting.rebake.cancel`'s).
pub fn live_only_method(params: Value) -> Result<Value, agent_proto::RpcError> {
    use agent_proto::{RpcError, code};
    if let Some(on) = params.get("on") {
        let on = on.as_bool().ok_or_else(|| RpcError::new(code::INVALID_PARAMS, "on is true or false"))?;
        level_light::dynamic_prep::set_live_only(on);
    }
    Ok(json!({"live_only": level_light::dynamic_prep::live_only()}))
}

/// Holds Dynamic on its live, no-bake path from the start (`h2 play
/// --editor --editor-live-only`).
pub fn set_live_only(on: bool) {
    level_light::dynamic_prep::set_live_only(on);
}

#[cfg(test)]
mod tests {
    /// The gate: under live light only `frame` returns before the bake's
    /// start, so no BSP is ever marked tried.
    #[test]
    fn live_light_only_never_starts_the_bounce_bake() {
        super::set_live_only(true);
        super::frame(true);
        assert!(!level_light::dynamic_prep::tried("ascension", 0));
        let v = super::live_only_method(serde_json::json!({})).unwrap();
        assert_eq!(v["live_only"], true);
        let v = super::live_only_method(serde_json::json!({"on": false})).unwrap();
        assert_eq!(v["live_only"], false);
        assert!(super::live_only_method(serde_json::json!({"on": 3})).is_err());
    }

    /// The gate: with the setting off (`lighting.background_rebuild`, its
    /// default) `frame` returns before the bake's start, so no BSP is ever
    /// marked tried, and notes that the game bakes nothing on its own.
    #[test]
    fn the_setting_off_never_starts_the_bounce_bake() {
        super::set_live_only(false);
        crate::auto_rebake::set_enabled_for_test(false);
        super::frame(true);
        assert!(!level_light::dynamic_prep::tried("ascension", 0));
        assert!(!level_light::dynamic_prep::auto_bake());
        crate::auto_rebake::set_enabled_for_test(true);
        super::frame(true);
        assert!(level_light::dynamic_prep::auto_bake());
    }
}
