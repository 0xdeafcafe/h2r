//! Each loaded BSP's lightmap source
//! (docs/engine/native-render/lighting/gpu-lightmaps.md, "Install";
//! docs/extensions/agent/agent-api.md, "lighting").
//!
//! At BSP load the native world takes the BSP's state hash
//! ([`expected_state`]: the recipe of every `lightmap` item that takes the
//! map, over `content/lighting` and the user's packages, and the
//! scenario's skies and light fixtures as the loaded map holds them), the
//! loader picks a bundle by it (`relight::level_bake`), and [`loaded`]
//! records what it took: `lighting.state` reads the record.
//!
//! The game's process never bakes, whatever the tier or the Lightmaps row:
//! this module holds no bake. A BSP with no bundle or a stale one draws
//! what the loader chose, and [`loaded`] logs once the command that bakes
//! it ([`bake_command`]). `lighting.rebake` ([`rebake`]) runs that command
//! as a child process beside the game (`rebake_job`) and [`reload`]s the
//! active BSP's world when it ends; any other finished bundle is drawn at
//! the BSP's next load or a `lighting.reload`.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use content_hash::Sha256;
use level_packs::lightmap_recipe::{self as recipe, Recipe};
use serde_json::{Value, json};

use crate::relight::{Chosen, Source};

/// What the loader took for one loaded BSP.
#[derive(Clone, Debug)]
pub(crate) struct BspLighting {
    pub map: String,
    pub bsp: u16,
    pub source: Source,
    /// Why it is stale or retail; empty for a matching bundle.
    pub why: String,
    /// The BSP's state hash, or why it could not be taken.
    pub hash: Result<Sha256, String>,
    /// The drawn bundle's state hash, tier, file and bytes.
    pub bundle_hash: Option<Sha256>,
    pub tier: Option<String>,
    pub path: Option<PathBuf>,
    pub bytes: u64,
    pub recipe: Option<Recipe>,
    /// Whether the taken bundle was bound to the world's batches
    /// (`ProgramSet::install_bundle`), or why it was refused; `None` with
    /// no bundle taken or before the BSP's upload says.
    pub installed: Option<Result<(), String>>,
    /// Why the live bounce file beside the bundle (`.h2lb`) was not taken:
    /// it did not read, it is another bundle's, or the bundle names no
    /// sun. `None` when it was taken, or there is none.
    pub live_refused: Option<String>,
}

impl BspLighting {
    pub(crate) fn json(&self) -> Value {
        json!({
            "map": self.map,
            "bsp": self.bsp,
            "source": self.source.name(),
            "why": self.why,
            "hash": self.hash.as_ref().ok().map(ToString::to_string),
            "hash_error": self.hash.as_ref().err(),
            "bundle_hash": self.bundle_hash.map(|h| h.to_string()),
            "tier": self.tier,
            "path": self.path,
            "bytes": self.bytes,
            "recipe": self.recipe.as_ref().and_then(|r| serde_json::to_value(r).ok()),
            "installed": self.installed.as_ref().map(Result::is_ok),
            "refused": self.installed.as_ref().and_then(|r| r.as_ref().err()),
            "live_bounce_refused": self.live_refused,
            "bake_command": (self.source != Source::Bundle).then(|| bake_command(&self.map, self.bsp)),
        })
    }
}

/// The command that bakes `map`'s BSP `bsp` with the game closed
/// (`h2 lighting lightmaps`; `h2 lab bake --map <map>` runs it on the lab Mac).
pub(crate) fn bake_command(map: &str, bsp: u16) -> String {
    format!("h2 lighting lightmaps {} --bsp {bsp}", recipe::bare_map(map))
}

/// The loaded BSPs' record.
#[derive(Default)]
pub(crate) struct Ledger {
    bsps: BTreeMap<(String, u16), BspLighting>,
    /// The BSP loaded last: the one the world draws.
    active: Option<(String, u16)>,
}

impl Ledger {
    /// Records `entry` as its BSP's; a BSP of another map is no longer
    /// loaded and is dropped. True when the BSP's source or hash changed.
    pub(crate) fn record(&mut self, entry: BspLighting) -> bool {
        self.bsps.retain(|(m, _), _| m.eq_ignore_ascii_case(&entry.map));
        let k = (entry.map.clone(), entry.bsp);
        self.active = Some(k.clone());
        let changed = self
            .bsps
            .get(&k)
            .is_none_or(|old| old.source != entry.source || old.hash != entry.hash || old.bundle_hash != entry.bundle_hash);
        self.bsps.insert(k, entry);
        changed
    }

    /// Records whether the bundle `map`'s BSP `bsp` took was bound; false
    /// when the BSP is not recorded.
    pub(crate) fn installed(&mut self, map: &str, bsp: u16, result: Result<(), String>) -> bool {
        match self.bsps.get_mut(&(map.to_owned(), bsp)) {
            Some(entry) => {
                entry.installed = Some(result);
                true
            }
            None => false,
        }
    }

    /// Records why the live bounce beside `map`'s BSP `bsp`'s bundle was
    /// not taken (`None`: taken, or none there); false when the BSP is
    /// not recorded.
    pub(crate) fn live_refused(&mut self, map: &str, bsp: u16, why: Option<String>) -> bool {
        match self.bsps.get_mut(&(map.to_owned(), bsp)) {
            Some(entry) => {
                entry.live_refused = why;
                true
            }
            None => false,
        }
    }

    /// `lighting.state`'s answer, with `drawn`: the last frame walk's world
    /// draws of lightmapped parts by the light their lightmap stage drew.
    pub(crate) fn json_with(&self, drawn: &[(native_render::bundle_world::LightmapSource, u64)]) -> Value {
        let drawn: serde_json::Map<String, Value> = drawn.iter().map(|(s, n)| (s.name().to_owned(), json!(n))).collect();
        let offered = agent_proto::rebake::offered();
        // The live light of the BSP drawn under Evolved or Dynamic
        // (docs/engine/native-render/lighting/live-bounce.md, "The live sun's bounce").
        let live_bounce = native_render::live_bounce::status().map(|s| {
            json!({
                "surfels": s.surfels,
                "links": s.links,
                "pages": s.pages,
                "reference": if s.live { "solved" } else { "solving" },
                "settled": s.settled,
                "mode": match s.mode {
                    level_packs::live_bounce::Mode::Live => "live",
                    level_packs::live_bounce::Mode::Drawn => "drawn",
                    level_packs::live_bounce::Mode::Alone => "alone",
                    level_packs::live_bounce::Mode::Off => "off",
                },
                "phase": s.stage.name(),
                "passes": s.passes,
                "lamps": s.lamps,
                "lamp_taps": s.taps,
                "clusters": s.clusters,
                "sun_maps": s.maps,
                "attached": s.attached,
            })
        });
        // Dynamic's froxel grid in the last walk
        // (docs/engine/native-render/lighting/dynamic-live-gi.md, "Haze and shafts").
        let volumes = native_render::volumes::status().map(|s| {
            json!({
                "grid": s.grid,
                "grids": s.grids,
                "lights": s.lights,
                "history": s.history,
                "sun": s.sun,
                "far_map": s.far_map,
                "aerial": s.aerial,
                "cloud_shadow": s.cloud_shadow,
                "vr": s.vr,
            })
        });
        json!({
            "bsps": self.bsps.values().map(BspLighting::json).collect::<Vec<_>>(),
            "drawn": drawn,
            "live_bounce": live_bounce,
            "volumes": volumes,
            "rebake": rebake_json(agent_proto::rebake::env().is_some(), offered, crate::rebake_job::state()),
        })
    }

    #[cfg(test)]
    pub(crate) fn json(&self) -> Value {
        self.json_with(&[])
    }

    /// What `lighting.rebake` hands `h2 play`: the loaded map, and the BSPs
    /// `p` asks for (by default the ones not drawing a bundle of their
    /// state). An error says why there is nothing to bake.
    pub(crate) fn plan(&self, p: &agent_proto::rebake::RebakeParams) -> Result<agent_proto::rebake::Handoff, String> {
        let map = self
            .bsps
            .keys()
            .next()
            .map(|(m, _)| recipe::bare_map(m))
            .ok_or("no BSP is loaded: start a level first")?;
        let bsps: Vec<u16> = match p.bsp {
            Some(b) => vec![b],
            None => self
                .bsps
                .values()
                .filter(|e| p.all || e.source != Source::Bundle)
                .map(|e| e.bsp)
                .collect(),
        };
        if bsps.is_empty() {
            return Err("every loaded BSP draws the bundle of its state; all: true bakes them again".into());
        }
        Ok(agent_proto::rebake::Handoff { map, bsps, difficulty: p.difficulty.clone() })
    }
}

static LEDGER: Mutex<Option<Ledger>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Ledger) -> T) -> T {
    let mut guard = LEDGER.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(Ledger::default))
}

/// Records what the loader took for `map`'s BSP `bsp` and logs it once when
/// it changes. A BSP with no bundle or a stale one also logs the command
/// that bakes it; the game's process never bakes. A rebake waiting on the
/// BSP's world reload is done (`rebake_job::loaded`).
pub(crate) fn loaded(
    map: &str,
    bsp: u16,
    chosen: &Chosen,
    hash: Result<Sha256, String>,
    recipe: Option<Recipe>,
) {
    let manifest = chosen.bundle.as_ref().map(|b| &b.manifest);
    let entry = BspLighting {
        map: map.to_owned(),
        bsp,
        source: chosen.source,
        why: chosen.why.clone(),
        hash,
        bundle_hash: manifest.map(|m| m.state_hash),
        tier: manifest.map(|m| m.tier.clone()),
        path: chosen.path.clone(),
        bytes: chosen.bytes,
        recipe,
        installed: None,
        live_refused: None,
    };
    let line = match entry.source {
        Source::Bundle => format!(
            "{map} BSP {bsp}: lightmaps from the bundle of its state ({})",
            entry.tier.as_deref().unwrap_or("?")
        ),
        Source::Stale => format!(
            "{map} BSP {bsp}: lightmaps from a stale bundle ({}); bake it with `{}` or lighting.rebake",
            entry.why,
            bake_command(map, bsp)
        ),
        Source::Retail if entry.why == crate::rebake_job::BAKING_WHY => {
            format!("{map} BSP {bsp}: retail lightmaps while its rebake runs")
        }
        Source::Retail => format!(
            "{map} BSP {bsp}: retail lightmaps ({}); bake it with `{}` or lighting.rebake",
            entry.why,
            bake_command(map, bsp)
        ),
    };
    if with(|l| l.record(entry)) {
        logging::info!(target: "native_world", "{line}");
    }
    crate::rebake_job::loaded(map, bsp);
}

/// Records whether the bundle `map`'s BSP `bsp` took is bound to its
/// world (`ProgramSet::install_bundle`): a refused bundle draws nothing,
/// whatever the Lightmaps row, and `lighting.state` says why.
pub(crate) fn installed(map: &str, bsp: u16, result: Result<(), String>) {
    with(|l| l.installed(map, bsp, result));
}

/// Records why the active load did not take the live bounce beside its
/// bundle ([`Ledger::live_refused`]): `dynamic_prep` bakes such a BSP
/// again rather than wait on a file the world will never take.
pub(crate) fn live_refused(map: &str, bsp: u16, why: Option<String>) {
    with(|l| l.live_refused(map, bsp, why));
}

/// `lighting.state`: each loaded BSP's source and whether its bundle is
/// bound, and the last walk's world draws by lightmap source.
pub fn state() -> Value {
    let drawn = native_render::bundle_world::DRAWN.drawn();
    let mut v = with(|l| l.json_with(&drawn));
    mark_baking(&mut v, crate::rebake_job::holds_retail);
    // Whether Dynamic draws its live bounce, and why not (`dynamic_prep`).
    v["dynamic"] = crate::dynamic_prep::status();
    // The rebuild at launch (`auto_rebake`, gpu-lightmaps.md "Rebuild at launch").
    v["rebuild"] = crate::auto_rebake::state();
    v
}

/// `lighting.state`'s `rebake`: whether a bake can run beside the game
/// (`ok`, with this start's `BakeEnv`), whether the restart fallback can
/// (`restart`), and the bake's state (`rebake_job::Job::json`).
fn rebake_json(env: bool, offered: bool, job: Value) -> Value {
    use agent_proto::rebake::{NO_ENV, NOT_OFFERED};
    let mut v = json!({
        "ok": env,
        "why": (!env).then_some(NO_ENV),
        "restart": { "ok": offered, "why": (!offered).then_some(NOT_OFFERED) },
    });
    if let (Some(v), Value::Object(job)) = (v.as_object_mut(), job) {
        v.extend(job);
    }
    v
}

/// Marks each BSP the running rebake holds on retail lightmaps with
/// `baking: true` and the reason, whether or not its world has reloaded.
fn mark_baking(v: &mut Value, holds: impl Fn(&str, u16) -> bool) {
    let Some(bsps) = v["bsps"].as_array_mut() else { return };
    for b in bsps {
        let (Some(map), Some(bsp)) = (b["map"].as_str(), b["bsp"].as_u64()) else { continue };
        if holds(map, bsp as u16) {
            b["baking"] = json!(true);
            b["why"] = json!(crate::rebake_job::BAKING_WHY);
        }
    }
}

/// The active BSP and whether its bundle has a live bounce file beside it
/// (`dynamic_prep`).
pub(crate) use level_light::dynamic_prep::Active as ActiveLive;

pub(crate) fn active_live() -> Option<ActiveLive> {
    with(|l| {
        let k = l.active.clone()?;
        let file = l
            .bsps
            .get(&k)
            .and_then(|e| e.path.as_deref())
            .is_some_and(|p| level_packs::live_bounce::LiveBounce::path_beside(p).is_file());
        let refused = l.bsps.get(&k).and_then(|e| e.live_refused.clone());
        Some(ActiveLive { map: recipe::bare_map(&k.0), bsp: k.1, file, refused })
    })
}

/// The BSP the world draws: the one loaded last.
pub(crate) fn active() -> Option<(String, u16)> {
    with(|l| l.active.clone())
}

/// Reloads the active BSP's world for its newest bundle: the map stays
/// loaded, the load takes the BSP's bundle again, and the world drawn now
/// (old lightmaps and all) keeps drawing until the new one is complete,
/// then the new one draws from the next frame
/// (`native_map_work::reload_bsp_swap`).
pub(crate) fn reload_active() {
    render_bridge::native_map_work::reload_bsp_swap();
}

/// `lighting.rebake` (docs/engine/native-render/lighting/gpu-lightmaps.md,
/// "Rebake from the game"): plans the bake and starts it beside the game
/// (`rebake_job`): `h2 lighting lightmaps` in a background child process,
/// the BSPs it bakes on retail lightmaps until it ends, then the new
/// bundle swapped in by a world reload. With `restart: true`, the
/// fallback: the plan is handed to `h2 play` (`agent_proto::rebake`) and
/// the window closes as `host.quit` does; `h2 play` bakes with the game
/// gone and starts it again on the same level.
pub fn rebake(params: Value) -> Result<Value, agent_proto::RpcError> {
    use agent_proto::rebake::{self as handoff, RebakeParams, RebakeReply};
    use agent_proto::{RpcError, code};
    let p: RebakeParams = if params.is_null() {
        RebakeParams::default()
    } else {
        serde_json::from_value(params).map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))?
    };
    let plan = with(|l| l.plan(&p)).map_err(|e| RpcError::new(code::UNAVAILABLE, e))?;
    if !p.restart {
        let Some(env) = handoff::env() else {
            return Err(RpcError::new(
                code::UNAVAILABLE,
                format!("{}: {}", handoff::NO_ENV, plan.commands().join("; ")),
            ));
        };
        let hooks = crate::rebake_job::Hooks { active, reload: reload_active };
        crate::rebake_job::start(plan.clone(), env, hooks).map_err(|e| RpcError::new(code::BUSY, e))?;
        let reply = RebakeReply { closing: false, started: true, commands: plan.commands(), map: plan.map, bsps: plan.bsps };
        return serde_json::to_value(reply).map_err(|e| RpcError::new(code::UNAVAILABLE, e.to_string()));
    }
    if !handoff::offered() {
        return Err(RpcError::new(
            code::UNAVAILABLE,
            format!("{}: {}", handoff::NOT_OFFERED, plan.commands().join("; ")),
        ));
    }
    handoff::request(plan.clone());
    if let Err(e) = agent_proto::host_quit::hub().quit() {
        handoff::cancel();
        return Err(e);
    }
    logging::info!(target: "native_world", "rebake: closing the game for {}", plan.commands().join("; "));
    let reply = RebakeReply { closing: true, started: false, commands: plan.commands(), map: plan.map, bsps: plan.bsps };
    serde_json::to_value(reply).map_err(|e| RpcError::new(code::UNAVAILABLE, e.to_string()))
}

/// `lighting.rebake.cancel` (no params): stops the running bake; its BSPs
/// go back to what they drew before. The answer is `lighting.state`'s
/// `rebake` with `cancelling: true`; it refuses when no bake runs.
pub fn rebake_cancel(params: Value) -> Result<Value, agent_proto::RpcError> {
    use agent_proto::{RpcError, code};
    if !params.is_null() && !params.as_object().is_some_and(|o| o.is_empty()) {
        return Err(RpcError::new(code::INVALID_PARAMS, "lighting.rebake.cancel takes no params"));
    }
    crate::rebake_job::cancel().map_err(|e| RpcError::new(code::UNAVAILABLE, e))
}

/// `lighting.rebuild`'s params: `pause` stops the rebuild's bake under way
/// (`true`) or carries on (`false`); none reads the state.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RebuildParams {
    pause: Option<bool>,
}

/// `lighting.rebuild` (gpu-lightmaps.md, "Rebuild at launch"): pauses or
/// resumes the rebuild at launch; the answer is `lighting.state`'s
/// `rebuild`. Refused when no rebuild runs.
pub fn rebuild(params: Value) -> Result<Value, agent_proto::RpcError> {
    use agent_proto::{RpcError, code};
    let p: RebuildParams = if params.is_null() {
        RebuildParams::default()
    } else {
        serde_json::from_value(params).map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))?
    };
    if let Some(pause) = p.pause {
        crate::auto_rebake::set_paused(pause).map_err(|e| RpcError::new(code::UNAVAILABLE, e))?;
    }
    Ok(crate::auto_rebake::state())
}

/// `lighting.reload`'s params: none (the active BSP), or the BSPs a bake
/// wrote (`bsp` one, `bsps` several).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ReloadParams {
    bsp: Option<u16>,
    bsps: Option<Vec<u16>>,
    /// Lightmap pages of the BSP that were rewritten: a page-at-a-time
    /// update. The seam is the params and the answer's `pages`; today the
    /// active BSP's world reloads whole whatever pages are named, and the
    /// file contract that lets a page swap alone comes with the baker's
    /// progressive pages.
    pages: Option<Vec<u32>>,
}

impl ReloadParams {
    /// The BSPs asked for, or `None` for the active one whatever it is.
    fn asked(&self) -> Option<Vec<u16>> {
        match (self.bsp, &self.bsps) {
            (None, None) => None,
            (b, list) => Some(b.into_iter().chain(list.iter().flatten().copied()).collect()),
        }
    }
}

/// Whether the active BSP's world reloads for `asked` (`None`: always),
/// and the BSPs asked that take their bundle at their next load instead.
fn reload_plan(active: Option<u16>, asked: Option<&[u16]>) -> (bool, Vec<u16>) {
    match asked {
        None => (true, Vec::new()),
        Some(asked) => {
            let reload = active.is_some_and(|a| asked.contains(&a));
            let later = asked.iter().copied().filter(|b| Some(*b) != active).collect();
            (reload, later)
        }
    }
}

/// `lighting.reload` (docs/extensions/agent/agent-api.md, "lighting"):
/// rereads `<data>/lightmaps` for the loaded BSPs after a bake with the
/// game open. The active BSP's world reloads as a BSP switch does
/// (`native_map_work::reload_bsp`): the map stays loaded and the game
/// keeps running, and the world's load takes the BSP's state hash again
/// (the recipe as it is now) and the newest bundle of it, the live bounce
/// (`.h2lb`) beside it read again from disk, and a new live-bounce state
/// whose schedule starts with a burst (`native_world_glue`'s BSP load:
/// `live_bounce::retire`, then `install_bundle`'s `LiveBounce::new`). With
/// `bsp` or `bsps`, only when the active BSP is one of them; the others
/// take their bundle at their next load (`next_load`). The answer is
/// `lighting.state` as it was when asked, with `reloading`; the BSP's new
/// record replaces it when its world publishes. The game bakes nothing.
pub fn reload(params: Value) -> Result<Value, agent_proto::RpcError> {
    use agent_proto::{RpcError, code};
    let p: ReloadParams = if params.is_null() {
        ReloadParams::default()
    } else {
        serde_json::from_value(params)
            .map_err(|e| RpcError::new(code::INVALID_PARAMS, format!("lighting.reload takes {{bsp?, bsps?, pages?}}: {e}")))?
    };
    let maps: Vec<String> = with(|l| l.bsps.keys().map(|(m, b)| format!("{} BSP {b}", recipe::bare_map(m))).collect());
    if maps.is_empty() {
        return Err(RpcError::new(code::UNAVAILABLE, "no BSP is loaded: start a level first"));
    }
    let asked = p.asked();
    let (reloading, next_load) = reload_plan(active().map(|(_, b)| b), asked.as_deref());
    if reloading {
        reload_active();
        logging::info!(target: "native_world", "lighting.reload: reloading the world of {} for its lightmaps", maps.join(", "));
    }
    let mut v = state();
    v["reloading"] = json!(reloading);
    if asked.is_some() {
        v["next_load"] = json!(next_load);
    }
    if let Some(pages) = &p.pages {
        v["pages"] = json!(pages);
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(map: &str, bsp: u16, source: Source, tier: Option<&str>) -> BspLighting {
        BspLighting {
            map: map.into(),
            bsp,
            source,
            why: if source == Source::Bundle { String::new() } else { format!("{} why", source.name()) },
            hash: Ok(Sha256::of(map.as_bytes())),
            bundle_hash: tier.map(|_| Sha256::of(b"bundle")),
            tier: tier.map(str::to_owned),
            path: tier.map(|_| PathBuf::from("lightmaps/x.h2lm")),
            bytes: if tier.is_some() { 1234 } else { 0 },
            recipe: Some(Recipe::default()),
            installed: None,
            live_refused: None,
        }
    }

    #[test]
    fn the_state_reports_each_source() {
        let mut l = Ledger::default();
        assert!(l.record(entry("invented", 0, Source::Bundle, Some("final"))));
        assert!(l.record(entry("invented", 1, Source::Stale, Some("standard"))));
        assert!(l.record(entry("invented", 2, Source::Retail, None)));
        assert!(!l.record(entry("invented", 2, Source::Retail, None)), "the same again is no change");
        let v = l.json();
        let bsps = v["bsps"].as_array().unwrap();
        let sources: Vec<&str> = bsps.iter().map(|b| b["source"].as_str().unwrap()).collect();
        assert_eq!(sources, ["bundle", "stale", "retail"]);
        assert_eq!(bsps[0]["tier"], "final");
        assert_eq!(bsps[0]["bytes"], 1234);
        assert_eq!(bsps[0]["why"], "");
        assert_eq!(bsps[1]["why"], "stale why");
        assert_eq!(bsps[2]["bundle_hash"], Value::Null);
        assert_eq!(bsps[2]["hash"], Sha256::of(b"invented").to_string());
        assert_eq!(bsps[0]["recipe"]["density"], 2);
        assert_eq!(bsps[0]["installed"], Value::Null, "no upload has said yet");
        // Another map's load drops the last map's BSPs.
        l.record(entry("other", 0, Source::Retail, None));
        assert_eq!(l.json()["bsps"].as_array().unwrap().len(), 1);
    }

    /// A BSP whose bundle is of an older layout draws retail and is named
    /// once: the same refusal again is no change, so the log line (which
    /// carries the bake command) is not repeated.
    #[test]
    fn an_outdated_bundle_is_named_once() {
        let mut l = Ledger::default();
        let mut e = entry("invented", 0, Source::Retail, None);
        e.why = "v2.h2lm: lightmap bundle version 2 is an older layout than this build's 3: bake it again".into();
        assert!(l.record(e.clone()), "the first load names it");
        assert!(!l.record(e), "the same refusal on the next load is no change");
        let v = l.json();
        assert_eq!(v["bsps"][0]["source"], "retail");
        assert_eq!(v["bsps"][0]["bake_command"], "h2 lighting lightmaps invented --bsp 0");
        assert!(v["bsps"][0]["why"].as_str().unwrap().contains("bake it again"));
    }

    #[test]
    fn a_rebake_plans_the_stale_bsps_or_every_one_or_says_why_not() {
        use agent_proto::rebake::RebakeParams;
        let mut l = Ledger::default();
        assert!(l.plan(&RebakeParams::default()).unwrap_err().contains("no BSP"));
        l.record(entry("maps\\ascension.map", 0, Source::Bundle, Some("final")));
        assert!(l.plan(&RebakeParams::default()).unwrap_err().contains("all: true"));
        l.record(entry("maps\\ascension.map", 1, Source::Stale, Some("standard")));
        l.record(entry("maps\\ascension.map", 2, Source::Retail, None));
        let plan = l.plan(&RebakeParams::default()).unwrap();
        assert_eq!((plan.map.as_str(), plan.bsps.as_slice()), ("ascension", &[1, 2][..]));
        let all = l.plan(&RebakeParams { all: true, ..RebakeParams::default() }).unwrap();
        assert_eq!(all.bsps, [0, 1, 2]);
        let one = l.plan(&RebakeParams { bsp: Some(0), difficulty: Some("heroic".into()), ..RebakeParams::default() }).unwrap();
        assert_eq!((one.bsps, one.difficulty.as_deref()), (vec![0], Some("heroic")));
        assert_eq!(l.json()["rebake"]["ok"].is_boolean(), true);
    }

    /// A taken bundle the world refused to bind reads `installed: false`
    /// with the reason; a BSP reloaded is unsaid again until its upload.
    #[test]
    fn the_state_says_whether_the_bundle_is_bound() {
        use native_render::bundle_world::LightmapSource;
        let mut l = Ledger::default();
        l.record(entry("invented", 0, Source::Bundle, Some("standard")));
        l.record(entry("invented", 2, Source::Bundle, Some("standard")));
        assert!(l.installed("invented", 0, Err("a world material that samples the lightmap is not a bundle program".into())));
        assert!(l.installed("invented", 2, Ok(())));
        assert!(!l.installed("invented", 5, Ok(())), "an unrecorded BSP is not made up");
        let v = l.json_with(&[(LightmapSource::Bundle, 40), (LightmapSource::Retail, 3)]);
        let bsps = v["bsps"].as_array().unwrap();
        assert_eq!(bsps[0]["installed"], json!(false));
        assert_eq!(bsps[0]["refused"], json!("a world material that samples the lightmap is not a bundle program"));
        assert_eq!((&bsps[1]["installed"], &bsps[1]["refused"]), (&json!(true), &Value::Null));
        assert_eq!(v["drawn"], json!({"bundle": 40, "retail": 3}));
        l.record(entry("invented", 0, Source::Bundle, Some("standard")));
        assert_eq!(l.json()["bsps"][0]["installed"], Value::Null);
    }

    /// `lighting.reload` takes no params, refuses with no BSP loaded (it
    /// reloads nothing then), is registered as an act method and is in the
    /// agent API's doc.
    #[test]
    fn a_reload_is_registered_documented_and_refuses_with_no_bsp() {
        use agent_proto::code;
        let e = reload(json!({"now": 0})).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS);
        *LEDGER.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let e = reload(Value::Null).unwrap_err();
        assert_eq!(e.code, code::UNAVAILABLE);
        assert!(e.message.contains("no BSP is loaded"), "{}", e.message);
        assert_eq!(agent_proto::method::LIGHTING_RELOAD, "lighting.reload");
        let methods = include_str!("../../game/src/agent_methods.rs");
        assert!(
            methods.contains("agent.add_method(method::LIGHTING_RELOAD, Access::Act, crate::lightmap_state::reload)"),
            "lighting.reload is registered"
        );
        let doc = include_str!("../../../../docs/extensions/agent/agent-api.md");
        assert!(doc.contains("| `lighting.reload` | act |"), "lighting.reload is in the method table");
        assert!(doc.contains("`lighting.reload` (act, `{bsp?, bsps?, pages?}`)"), "lighting.reload is described");
    }

    /// No params reloads the active BSP whatever it is (Studio's call);
    /// `bsp`/`bsps` only when the active one is asked for.
    #[test]
    fn a_reload_of_named_bsps_reloads_only_the_active_one() {
        assert_eq!(reload_plan(Some(1), None), (true, vec![]));
        assert_eq!(reload_plan(None, None), (true, vec![]));
        assert_eq!(reload_plan(Some(1), Some(&[1, 2])), (true, vec![2]));
        assert_eq!(reload_plan(Some(0), Some(&[1, 2])), (false, vec![1, 2]));
        assert_eq!(reload_plan(None, Some(&[1])), (false, vec![1]));
        let p: ReloadParams = serde_json::from_value(json!({"bsp": 1, "bsps": [2, 3]})).unwrap();
        assert_eq!(p.asked(), Some(vec![1, 2, 3]));
        assert_eq!(ReloadParams::default().asked(), None);
        let p: ReloadParams = serde_json::from_value(json!({})).unwrap();
        assert_eq!(p.asked(), None, "an empty object is no params");
        let p: ReloadParams = serde_json::from_value(json!({"bsp": 0, "pages": [3, 4]})).unwrap();
        assert_eq!(p.pages, Some(vec![3, 4]), "a page-at-a-time update is accepted");
    }

    /// The last BSP loaded is the active one.
    #[test]
    fn the_ledger_knows_the_active_bsp() {
        let mut l = Ledger::default();
        assert_eq!(l.active, None);
        l.record(entry("ascension", 0, Source::Bundle, Some("final")));
        l.record(entry("ascension", 2, Source::Stale, Some("final")));
        assert_eq!(l.active, Some(("ascension".to_owned(), 2)));
    }

    /// `lighting.state`'s `rebake`: in-game bake, restart fallback and the
    /// job's fields side by side; a held BSP says it is baking.
    #[test]
    fn the_state_says_the_rebake_and_which_bsps_bake_on_retail() {
        let v = rebake_json(false, true, json!({"state": "running", "percent": 40}));
        assert_eq!(v["ok"], false);
        assert_eq!(v["why"], agent_proto::rebake::NO_ENV);
        assert_eq!(v["restart"]["ok"], true);
        assert_eq!((&v["state"], &v["percent"]), (&json!("running"), &json!(40)));
        let v = rebake_json(true, false, json!({"state": "idle"}));
        assert_eq!((&v["ok"], &v["why"]), (&json!(true), &Value::Null));
        assert!(v["restart"]["why"].as_str().unwrap().contains("h2 play"));

        let mut l = Ledger::default();
        l.record(entry("ascension", 0, Source::Bundle, Some("final")));
        l.record(entry("ascension", 1, Source::Bundle, Some("final")));
        let mut v = l.json();
        mark_baking(&mut v, |m, b| m == "ascension" && b == 1);
        assert_eq!(v["bsps"][0]["baking"], Value::Null);
        assert_eq!(v["bsps"][1]["baking"], true);
        assert_eq!(v["bsps"][1]["why"], crate::rebake_job::BAKING_WHY);
    }

    /// The game-side module has no queue, baker or thread: a stale or retail
    /// BSP is recorded with the command that bakes it with the game closed,
    /// and nothing else happens.
    #[test]
    fn the_game_never_bakes_a_stale_or_retail_bsp_it_names_the_command() {
        let mut l = Ledger::default();
        l.record(entry("maps\\ascension.map", 0, Source::Retail, None));
        l.record(entry("maps\\ascension.map", 1, Source::Stale, Some("standard")));
        l.record(entry("maps\\ascension.map", 2, Source::Bundle, Some("final")));
        let v = l.json();
        let bsps = v["bsps"].as_array().unwrap();
        assert_eq!(bsps[0]["bake_command"], "h2 lighting lightmaps ascension --bsp 0");
        assert_eq!(bsps[1]["bake_command"], "h2 lighting lightmaps ascension --bsp 1");
        assert_eq!(bsps[2]["bake_command"], Value::Null);
        assert!(v.get("queue").is_none(), "no queue is reported: there is none");
        // The Rebaked row changes what is drawn, never whether a bake runs:
        // `loaded` takes no row, and the module installs no baker.
        let source = include_str!("lightmap_state.rs");
        let code = source.split("#[cfg(test)]").next().unwrap();
        for banned in ["background::spawn", "set_baker", "bake_for_game", "lightmaps_rebaked"] {
            assert!(!code.contains(banned), "{banned} in the game-side lightmap state");
        }
    }
}
