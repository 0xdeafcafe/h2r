//! Lighting Dynamic's own bake, started by the game
//! (docs/engine/native-render/lighting/dynamic-live-gi.md, "Made on its
//! own"): Dynamic's bounce is the live-bounce file (`<state hash>.h2lb`)
//! `h2 lighting lightmaps` writes beside a bundle that has a sun. A BSP drawn
//! under Dynamic with no such file has that bake run beside the game, once,
//! through the rebake (`lightmap_state::rebake`, `rebake_job`: a niced child
//! process, progress, the world reloaded in place when it ends), when the
//! game bakes on its own (`lighting.background_rebuild`, off by default;
//! [`auto_bake`]) and the run is not held to live light only ([`live_only`]).
//! The game's `dynamic_prep::frame` starts it; this module holds what it
//! decides by and what `lighting.state` says.
//!
//! [`status`] is `lighting.state`'s `dynamic`: whether Dynamic draws its
//! live bounce and, if not, why. Studio reads it for its one line.
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

/// The last walk drew Lighting Dynamic.
static CHOSEN: AtomicBool = AtomicBool::new(false);
/// The run holds Dynamic on its live, no-bake path (`h2 play --editor
/// --editor-live-only`, `lighting.live_only`): no bounce bake is started.
static LIVE_ONLY: AtomicBool = AtomicBool::new(false);
/// The game bakes on its own: `lighting.background_rebuild`, off by
/// default, which the game's `dynamic_prep::frame` copies here each frame
/// ([`set_auto_bake`]). Off holds this bake as [`live_only`] does, with
/// its own reason; a bake asked for (`lighting.rebake`) still runs.
static AUTO_BAKE: AtomicBool = AtomicBool::new(true);
/// The BSPs a bake was started for (or found to have its file): one try each.
static TRIED: Mutex<BTreeSet<(String, u16)>> = Mutex::new(BTreeSet::new());
/// Why the last start was refused.
static REFUSED: Mutex<Option<String>> = Mutex::new(None);

/// Whether the last walk drew Lighting Dynamic.
pub fn chosen() -> bool {
    CHOSEN.load(Ordering::Relaxed)
}

/// Notes the Lighting the last walk drew.
pub fn set_chosen(dynamic: bool) {
    CHOSEN.store(dynamic, Ordering::Relaxed);
}

/// Whether the run holds Dynamic on its live, no-bake path: the live sun,
/// the sky term and any live bounce file already there, and never a bounce
/// bake.
pub fn live_only() -> bool {
    LIVE_ONLY.load(Ordering::Relaxed)
}

/// Holds Dynamic on its live, no-bake path (or lets it bake again).
pub fn set_live_only(on: bool) {
    LIVE_ONLY.store(on, Ordering::Relaxed);
}

/// Whether the game bakes on its own (`lighting.background_rebuild`).
pub fn auto_bake() -> bool {
    AUTO_BAKE.load(Ordering::Relaxed)
}

/// Notes whether the game bakes on its own (`lighting.background_rebuild`).
pub fn set_auto_bake(on: bool) {
    AUTO_BAKE.store(on, Ordering::Relaxed);
}

/// Notes that a bake was tried for `map`'s BSP `bsp`; false when one was
/// already: one try each.
pub fn try_once(map: &str, bsp: u16) -> bool {
    TRIED.lock().unwrap_or_else(|e| e.into_inner()).insert((map.to_owned(), bsp))
}

/// Whether a bake was tried for `map`'s BSP `bsp`.
pub fn tried(map: &str, bsp: u16) -> bool {
    TRIED.lock().unwrap_or_else(|e| e.into_inner()).contains(&(map.to_owned(), bsp))
}

/// Why the last start was refused (none: it started).
pub fn set_refused(why: Option<String>) {
    *REFUSED.lock().unwrap_or_else(|e| e.into_inner()) = why;
}

/// What [`decide`] reads.
pub struct Facts {
    pub chosen: bool,
    /// [`live_only`]: no bounce bake is started.
    pub live_only: bool,
    /// [`auto_bake`]: the game bakes on its own (`lighting.background_rebuild`).
    pub auto_bake: bool,
    pub running: bool,
    pub loaded: bool,
    pub file: bool,
    /// Why the file there was not taken: it is baked again.
    pub file_refused: Option<String>,
    pub solver: bool,
    pub tried: bool,
    pub refused: Option<String>,
    pub failed: Option<String>,
}

/// The state (`off`, `live_only`, `preparing`, `waiting`, `loading`,
/// `live`, `unavailable`) and why Dynamic is not live.
pub fn decide(f: &Facts) -> (&'static str, Option<String>) {
    if !f.chosen {
        return ("off", Some("Lighting is not Dynamic".into()));
    }
    // Live light only: no bake runs or is waited on; a live bounce file
    // already beside the bundle still draws (the arms below).
    if f.live_only && !(f.file && f.file_refused.is_none()) {
        return ("live_only", Some("live light only: the bounce light is not baked".into()));
    }
    if f.running {
        return ("preparing", None);
    }
    // The game bakes nothing on its own (`lighting.background_rebuild` is
    // off): no bake is started. A bake that runs (one asked for, or one
    // under way when the setting was turned off) is still reported above,
    // and a live bounce file already beside the bundle still draws.
    if !f.auto_bake && !(f.file && f.file_refused.is_none()) {
        return ("live_only", Some("the game bakes nothing on its own (Rebuild Lighting in the Background is off): the bounce light is not baked".into()));
    }
    if !f.loaded {
        return ("waiting", Some("no BSP is loaded".into()));
    }
    if f.file && f.file_refused.is_none() {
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
        let why = match &f.file_refused {
            Some(r) => format!("{r}, and baking the BSP again did not mend it"),
            None => "the bake wrote no live bounce for this BSP (its bundle has no sun)".into(),
        };
        return ("unavailable", Some(why));
    }
    if let Some(r) = &f.file_refused {
        return ("waiting", Some(format!("{r}: the BSP is baked again on the next frame")));
    }
    ("waiting", Some("the bake starts on the next frame".into()))
}

/// Which light Dynamic draws (`lighting.state`'s `dynamic.path`,
/// dynamic-live-gi.md, "No bake"), from [`decide`]'s state and the fade's
/// share while one runs: `nobake` (the sky's sun and the sky term while
/// the bake is waited on), `blending` (the bounce fading in over it),
/// `ready` (the full bounce), `failed` (no bounce is coming: the bake
/// failed, was refused or wrote none, and the no-bake path stays), and
/// `off` when Lighting is not Dynamic. Never a state that waits for ever.
pub fn path(state: &str, fading: Option<f32>) -> &'static str {
    match state {
        "off" => "off",
        "live" if fading.is_some_and(|s| s > 0.0) => "blending",
        "live" => "ready",
        "unavailable" => "failed",
        _ => "nobake",
    }
}

/// The fade's share of the no-bake look while one runs (the renderer's).
#[cfg(feature = "gpu")]
fn fading() -> Option<f32> {
    native_render::nobake::fading()
}

#[cfg(not(feature = "gpu"))]
fn fading() -> Option<f32> {
    None
}

/// The active BSP and whether its bundle has a live bounce file beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Active {
    pub map: String,
    pub bsp: u16,
    pub file: bool,
    /// Why the file (when there is one) was not taken.
    pub refused: Option<String>,
}

/// Whether the live-bounce solver runs (the renderer's).
#[cfg(feature = "gpu")]
fn solver() -> bool {
    native_render::live_bounce::status().is_some()
}

#[cfg(not(feature = "gpu"))]
fn solver() -> bool {
    false
}

/// `lighting.state`'s `dynamic`, from the rebake's `job` (`rebake_job::Job::json`) and the active BSP: `state`, `why` (when not live), whether the run is held to live light only (`live_only`) and whether the game bakes on its own (`auto_bake`), the map
/// and `percent` of the bake while it runs, and the active BSP.
pub fn status(job: &Value, active: Option<&Active>) -> Value {
    let facts = Facts {
        chosen: CHOSEN.load(Ordering::Relaxed),
        live_only: live_only(),
        auto_bake: auto_bake(),
        running: job["running"] == json!(true),
        loaded: active.is_some(),
        file: active.is_some_and(|a| a.file),
        file_refused: active.and_then(|a| a.refused.clone()),
        solver: solver(),
        tried: active.is_some_and(|a| tried(&a.map, a.bsp)),
        refused: REFUSED.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        failed: (job["state"] == json!("failed")).then(|| job["error"].as_str().unwrap_or("the bake failed").to_owned()),
    };
    let (state, why) = decide(&facts);
    let fade = fading();
    json!({
        "state": state,
        "live_only": live_only(),
        "auto_bake": facts.auto_bake,
        "why": why,
        "path": path(state, fade),
        "nobake_share": fade,
        "map": active.map(|a| a.map.clone()).or_else(|| job["map"].as_str().map(str::to_owned)),
        "bsp": active.map(|a| a.bsp),
        "percent": facts.running.then(|| job["percent"].clone()),
        "live_bounce_file": active.map(|a| a.file),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts { chosen: true, live_only: false, auto_bake: true, running: false, loaded: true, file: false, file_refused: None, solver: false, tried: false, refused: None, failed: None }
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

    /// The setting off (`lighting.background_rebuild`, its default) keeps
    /// Dynamic from waiting on or starting its bake, and says so: the state
    /// is `live_only` with the setting named. A bake that runs anyway (one
    /// asked for) is `preparing`, a live bounce file already there draws,
    /// and a refused file is not baked again.
    #[test]
    fn no_baking_on_its_own_keeps_dynamic_on_the_no_bake_path() {
        let off = Facts { auto_bake: false, ..facts() };
        let (state, why) = decide(&off);
        assert_eq!(state, "live_only");
        assert!(why.unwrap().contains("Rebuild Lighting in the Background is off"));
        assert_eq!(path(state, None), "nobake");
        assert_eq!(decide(&Facts { auto_bake: false, running: true, ..facts() }), ("preparing", None));
        assert_eq!(decide(&Facts { auto_bake: false, loaded: false, ..facts() }).0, "live_only");
        assert_eq!(decide(&Facts { auto_bake: false, file: true, solver: true, ..facts() }), ("live", None));
        let refused = decide(&Facts { auto_bake: false, file: true, file_refused: Some("another bundle's".into()), ..facts() });
        assert_eq!(refused.0, "live_only", "a refused file is not baked again");
        assert_eq!(decide(&Facts { auto_bake: false, chosen: false, ..facts() }).0, "off");
        assert_eq!(decide(&Facts { auto_bake: false, tried: true, failed: Some("x".into()), ..facts() }).0, "live_only");
        assert_eq!(decide(&Facts { auto_bake: true, tried: true, failed: Some("x".into()), ..facts() }).0, "unavailable");
    }

    /// Live light only keeps Dynamic from waiting on or running a bake: the
    /// state is `live_only` (path `nobake`), never `preparing`, `waiting` or
    /// `unavailable`; a live bounce file already there still draws.
    #[test]
    fn live_light_only_never_prepares_a_bake() {
        let only = Facts { live_only: true, ..facts() };
        assert_eq!(decide(&only).0, "live_only");
        assert_eq!(decide(&Facts { running: true, ..only }).0, "live_only", "no bake is reported as preparing");
        assert_eq!(decide(&Facts { tried: true, failed: Some("x".into()), ..facts() }).0, "unavailable");
        assert_eq!(decide(&Facts { live_only: true, tried: true, failed: Some("x".into()), ..facts() }).0, "live_only");
        assert_eq!(decide(&Facts { live_only: true, file: true, solver: true, ..facts() }), ("live", None));
        assert_eq!(decide(&Facts { live_only: true, chosen: false, ..facts() }).0, "off");
        assert_eq!(path("live_only", None), "nobake");
        set_live_only(true);
        assert!(live_only());
        set_live_only(false);
        assert!(!live_only());
    }

    /// `path` says which light draws: the no-bake path while the bake is
    /// waited on, the blend while the bounce fades in, the bounce once it
    /// has, and `failed` (still the no-bake path) when no bounce is coming.
    #[test]
    fn the_path_reports_nobake_blending_ready_and_failed() {
        let state = |f: &Facts| decide(f).0;
        assert_eq!(path(state(&facts()), None), "nobake", "waiting for the bake");
        assert_eq!(path(state(&Facts { running: true, ..facts() }), None), "nobake", "the bake runs");
        assert_eq!(path(state(&Facts { file: true, ..facts() }), None), "nobake", "the world is taking the file");
        let live = state(&Facts { file: true, solver: true, ..facts() });
        assert_eq!(path(live, Some(0.4)), "blending");
        assert_eq!(path(live, Some(0.0)), "ready");
        assert_eq!(path(live, None), "ready");
        let failed = Facts { tried: true, failed: Some("the bake failed".into()), ..facts() };
        assert_eq!(path(state(&failed), None), "failed", "a failed bake is said, never loading for ever");
        assert_eq!(path(state(&Facts { tried: true, ..facts() }), None), "failed");
        assert_eq!(path(state(&Facts { chosen: false, ..facts() }), None), "off");
    }

    /// A live bounce file the world will not take is not "loading" for
    /// ever: it is baked again, and only after that try is Dynamic
    /// unavailable, saying why.
    #[test]
    fn a_refused_file_is_baked_again_not_waited_on() {
        let refused = Some("the live bounce file does not read (version 3)".to_owned());
        let before = decide(&Facts { file: true, file_refused: refused.clone(), ..facts() });
        assert_eq!(before.0, "waiting");
        assert!(before.1.unwrap().contains("baked again"));
        let after = decide(&Facts { file: true, file_refused: refused, tried: true, ..facts() });
        assert_eq!(after.0, "unavailable");
        assert!(after.1.unwrap().contains("version 3"));
        assert_eq!(decide(&Facts { file: true, file_refused: None, ..facts() }).0, "loading", "a file taken loads");
    }
}
