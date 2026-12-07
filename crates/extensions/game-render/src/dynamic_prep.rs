//! Lighting Dynamic's own bake, started by the game
//! (docs/engine/native-render/lighting/dynamic-live-gi.md, "Made on its
//! own"): Dynamic's bounce is the live-bounce file (`<state hash>.h2lb`)
//! `h2 lighting lightmaps` writes beside a bundle that has a sun. A BSP drawn
//! under Dynamic with no such file has that bake run beside the game, once,
//! through the rebake (`lightmap_state::rebake`, `rebake_job`: a niced child
//! process, progress, the world reloaded in place when it ends). The game
//! thread only looks up a set: [`frame`] is a lock and a lookup.
//!
//! [`status`] is `lighting.state`'s `dynamic`: whether Dynamic draws its
//! live bounce and, if not, why. Studio reads it for its one line.
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

/// The last walk drew Lighting Dynamic.
static CHOSEN: AtomicBool = AtomicBool::new(false);
/// The BSPs a bake was started for (or found to have its file): one try each.
static TRIED: Mutex<BTreeSet<(String, u16)>> = Mutex::new(BTreeSet::new());
/// Why the last start was refused.
static REFUSED: Mutex<Option<String>> = Mutex::new(None);

/// Whether the last walk drew Lighting Dynamic.
pub(crate) fn chosen() -> bool {
    CHOSEN.load(Ordering::Relaxed)
}

/// What [`decide`] reads.
pub(crate) struct Facts {
    pub chosen: bool,
    pub running: bool,
    pub loaded: bool,
    pub file: bool,
    pub solver: bool,
    pub tried: bool,
    pub refused: Option<String>,
    pub failed: Option<String>,
}

/// The state (`off`, `preparing`, `waiting`, `loading`, `live`,
/// `unavailable`) and why Dynamic is not live.
pub(crate) fn decide(f: &Facts) -> (&'static str, Option<String>) {
    if !f.chosen {
        return ("off", Some("Lighting is not Dynamic".into()));
    }
    if f.running {
        return ("preparing", None);
    }
    if !f.loaded {
        return ("waiting", Some("no BSP is loaded".into()));
    }
    if f.file {
        return if f.solver {
            ("live", None)
        } else {
            ("loading", Some("the live bounce file is there; the world is taking it".into()))
        };
    }
    if let Some(why) = f.refused.clone().or_else(|| f.failed.clone()) {
        return ("unavailable", Some(why));
    }
    if f.tried {
        return ("unavailable", Some("the bake wrote no live bounce for this BSP (its bundle has no sun)".into()));
    }
    ("waiting", Some("the bake starts on the next frame".into()))
}

/// Once a walk, from the sun's frame: notes the Lighting drawn and, under
/// Dynamic, starts the bake of the active BSP when it has no live bounce
/// file and none was tried.
pub(crate) fn frame(dynamic: bool) {
    CHOSEN.store(dynamic, Ordering::Relaxed);
    if !dynamic {
        return;
    }
    let Some(a) = crate::lightmap_state::active_live() else { return };
    let key = (a.map.clone(), a.bsp);
    if TRIED.lock().unwrap_or_else(|e| e.into_inner()).contains(&key) || crate::rebake_job::running() {
        return;
    }
    TRIED.lock().unwrap_or_else(|e| e.into_inner()).insert(key);
    if a.file {
        return;
    }
    match crate::lightmap_state::rebake(json!({"bsp": a.bsp})) {
        Ok(_) => {
            *REFUSED.lock().unwrap_or_else(|e| e.into_inner()) = None;
            logging::info!(target: "native_world", "{} BSP {}: Dynamic has no live bounce; baking it beside the game", a.map, a.bsp);
        }
        Err(e) => {
            logging::info!(target: "native_world", "{} BSP {}: Dynamic has no live bounce and the bake did not start ({})", a.map, a.bsp, e.message);
            *REFUSED.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.message);
        }
    }
}

/// `lighting.state`'s `dynamic`: `state`, `why` (when not live), the map
/// and `percent` of the bake while it runs, and the active BSP.
pub(crate) fn status() -> Value {
    let job = crate::rebake_job::state();
    let active = crate::lightmap_state::active_live();
    let facts = Facts {
        chosen: CHOSEN.load(Ordering::Relaxed),
        running: job["running"] == json!(true),
        loaded: active.is_some(),
        file: active.as_ref().is_some_and(|a| a.file),
        solver: native_render::live_bounce::status().is_some(),
        tried: active
            .as_ref()
            .is_some_and(|a| TRIED.lock().unwrap_or_else(|e| e.into_inner()).contains(&(a.map.clone(), a.bsp))),
        refused: REFUSED.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        failed: (job["state"] == json!("failed")).then(|| job["error"].as_str().unwrap_or("the bake failed").to_owned()),
    };
    let (state, why) = decide(&facts);
    json!({
        "state": state,
        "why": why,
        "map": active.as_ref().map(|a| a.map.clone()).or_else(|| job["map"].as_str().map(str::to_owned)),
        "bsp": active.as_ref().map(|a| a.bsp),
        "percent": facts.running.then(|| job["percent"].clone()),
        "live_bounce_file": active.as_ref().map(|a| a.file),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts { chosen: true, running: false, loaded: true, file: false, solver: false, tried: false, refused: None, failed: None }
    }

    #[test]
    fn dynamic_says_why_it_is_not_live() {
        assert_eq!(decide(&Facts { chosen: false, ..facts() }).0, "off");
        assert_eq!(decide(&Facts { running: true, ..facts() }), ("preparing", None));
        assert_eq!(decide(&Facts { loaded: false, ..facts() }).0, "waiting");
        assert_eq!(decide(&Facts { file: true, solver: true, ..facts() }), ("live", None));
        assert_eq!(decide(&Facts { file: true, ..facts() }).0, "loading");
        assert_eq!(decide(&facts()).0, "waiting");
        let none = decide(&Facts { tried: true, ..facts() });
        assert_eq!(none.0, "unavailable");
        assert!(none.1.unwrap().contains("no sun"));
        let refused = decide(&Facts { tried: true, refused: Some("not started by h2".into()), ..facts() });
        assert_eq!(refused.1.as_deref(), Some("not started by h2"));
    }
}
