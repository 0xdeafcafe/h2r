//! Lighting Dynamic's own bake, started by the game
//! (docs/engine/native-render/lighting/dynamic-live-gi.md, "Made on its
//! own"): a BSP drawn under Dynamic with no live-bounce file has that bake
//! run beside the game, once, through the rebake (`lightmap_state::rebake`,
//! `rebake_job`). The game thread only looks up a set: [`frame`] is a lock
//! and a lookup. What it decides by and what `lighting.state` says
//! ([`status`]) are `level_light::dynamic_prep`'s.
use serde_json::{Value, json};

pub(crate) use level_light::dynamic_prep::chosen;

/// Once a walk, from the sun's frame: notes the Lighting drawn and, under
/// Dynamic, starts the bake of the active BSP when it has no live bounce
/// file and none was tried.
pub(crate) fn frame(dynamic: bool) {
    level_light::dynamic_prep::set_chosen(dynamic);
    if !dynamic {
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
    level_light::dynamic_prep::status(&job, active.as_ref())
}
