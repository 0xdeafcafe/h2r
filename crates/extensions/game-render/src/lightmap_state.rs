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
//! The game's process never bakes, whatever the tier or the Lightmaps row,
//! and a retail map is never rebaked: it draws the lightmaps it ships. A
//! custom BSP with no bundle or a stale one draws what
//! the loader chose; a bundle Studio bakes is drawn at the BSP's next load
//! or a `lighting.reload`.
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
        })
    }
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

    /// `lighting.state`'s answer, with `drawn`: the last frame walk's world
    /// draws of lightmapped parts by the light their lightmap stage drew.
    pub(crate) fn json_with(&self, drawn: &[(native_render::bundle_world::LightmapSource, u64)]) -> Value {
        let drawn: serde_json::Map<String, Value> = drawn.iter().map(|(s, n)| (s.name().to_owned(), json!(n))).collect();
        json!({
            "bsps": self.bsps.values().map(BspLighting::json).collect::<Vec<_>>(),
            "drawn": drawn,
        })
    }

    #[cfg(test)]
    pub(crate) fn json(&self) -> Value {
        self.json_with(&[])
    }

}

static LEDGER: Mutex<Option<Ledger>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Ledger) -> T) -> T {
    let mut guard = LEDGER.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(Ledger::default))
}

/// Records what the loader took for `map`'s BSP `bsp` and logs it once when
/// it changes. The game's process never bakes.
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
    };
    let line = match entry.source {
        Source::Bundle => format!(
            "{map} BSP {bsp}: lightmaps from the bundle of its state ({})",
            entry.tier.as_deref().unwrap_or("?")
        ),
        Source::Stale => format!("{map} BSP {bsp}: lightmaps from a stale bundle ({})", entry.why),
        Source::Retail => format!("{map} BSP {bsp}: retail lightmaps ({})", entry.why),
    };
    if with(|l| l.record(entry)) {
        logging::info!(target: "native_world", "{line}");
    }
}

/// Records whether the bundle `map`'s BSP `bsp` took is bound to its
/// world (`ProgramSet::install_bundle`): a refused bundle draws nothing,
/// whatever the Lightmaps row, and `lighting.state` says why.
pub(crate) fn installed(map: &str, bsp: u16, result: Result<(), String>) {
    with(|l| l.installed(map, bsp, result));
}

/// `lighting.state`: each loaded BSP's source and whether its bundle is
/// bound, and the last walk's world draws by lightmap source.
pub fn state() -> Value {
    let drawn = native_render::bundle_world::DRAWN.drawn();
    let mut v = with(|l| l.json_with(&drawn));
    // The rebuild at launch (`auto_rebake`, gpu-lightmaps.md "Rebuild at launch").
    v["rebuild"] = crate::auto_rebake::state();
    v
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

/// `lighting.rebuild`'s params: `pause` stops the rebuild's import under way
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
/// (the recipe as it is now) and the newest bundle of it. With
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
    let maps: Vec<String> = with(|l| l.bsps.keys().map(|(m, b)| format!("{} BSP {b}", recipe::level_key(m))).collect());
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
    /// once: the same refusal again is no change, so the log line is not
    /// repeated.
    #[test]
    fn an_outdated_bundle_is_named_once() {
        let mut l = Ledger::default();
        let mut e = entry("invented", 0, Source::Retail, None);
        e.why = "v2.h2lm: lightmap bundle version 2 is an older layout than this build's 3: bake it again".into();
        assert!(l.record(e.clone()), "the first load names it");
        assert!(!l.record(e), "the same refusal on the next load is no change");
        let v = l.json();
        assert_eq!(v["bsps"][0]["source"], "retail");
        assert!(v["bsps"][0]["why"].as_str().unwrap().contains("bake it again"));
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
        let index = include_str!("../../../../docs/extensions/agent/agent-api-methods.md");
        assert!(index.contains("| `lighting.reload` | act |"), "lighting.reload is in the method table");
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

    /// The game-side module has no queue, baker or thread, and the state
    /// carries no rebake: a retail map draws the lightmaps it ships.
    #[test]
    fn the_game_never_bakes_and_the_state_has_no_rebake() {
        let mut l = Ledger::default();
        l.record(entry("maps\\ascension.map", 0, Source::Retail, None));
        l.record(entry("maps\\ascension.map", 1, Source::Bundle, Some("final")));
        let v = l.json();
        assert!(v.get("queue").is_none(), "no queue is reported: there is none");
        assert!(v.get("rebake").is_none(), "no rebake is offered");
        assert!(v["bsps"][0].get("bake_command").is_none());
        let source = include_str!("lightmap_state.rs");
        let code = source.split("#[cfg(test)]").next().unwrap();
        for banned in ["background::spawn", "set_baker", "bake_for_game", "lightmaps_rebaked", "rebake_job"] {
            assert!(!code.contains(banned), "{banned} in the game-side lightmap state");
        }
    }
}
