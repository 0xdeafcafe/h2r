//! Each loaded BSP's lightmap source and the game's bake queue
//! (docs/rewrites/native-render/lighting/gpu-lightmaps.md, "Install";
//! docs/extensions/agent/agent-api.md, "lighting").
//!
//! At BSP load the native world takes the BSP's state hash
//! ([`expected_state`]: the recipe of every `lightmap` item that takes the
//! map, over `content/lighting` and the user's packages, and the
//! scenario's skies and light fixtures as the loaded map holds them), the
//! loader picks a bundle by it (`relight::load_bundle`), and [`loaded`]
//! records what it took: `lighting.state` reads the record.
//!
//! When the Lightmaps row is Rebaked and the BSP drew a stale bundle or
//! retail's, the queue bakes it: Standard at once (the load and the
//! frames after it), then Final while a menu is up (the main menu is the
//! loaded map). A BSP drawing a matching bundle below Final queues Final.
//! `lighting.bake` queues the loaded BSPs at a tier and runs it now. The
//! bake runs on the renderer's device on a background thread, through the
//! [`Baker`] the process installed (`h2 play` installs
//! `cmd_live::lighting::bake_for_game`); a process with none bakes
//! nothing and says so. A finished bundle is drawn at the BSP's next load:
//! nothing is swapped into the BSP on screen.
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use content::Sha256;
use content::lightmap_recipe::{self as recipe, BakeOutput, Recipe, Tier};
use serde_json::{Value, json};

use crate::relight::{Chosen, Source};

/// The process's bake of one BSP on the renderer's device.
pub type Baker =
    Arc<dyn Fn(&Job, &wgpu::Device, &wgpu::Queue) -> Result<BakeOutput, String> + Send + Sync>;

/// One BSP to bake.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    /// The map's internal name (the cache header's).
    pub map: String,
    pub bsp: u16,
    pub tier: Tier,
    /// The data root the bundle is written under.
    pub root: PathBuf,
    /// The state the loaded map's BSP has; `None` when it was not known.
    pub expected: Option<Sha256>,
    /// Asked for by `lighting.bake`: runs whether or not a menu is up.
    pub forced: bool,
}

impl Job {
    fn json(&self) -> Value {
        json!({
            "map": self.map,
            "bsp": self.bsp,
            "tier": self.tier.name(),
            "expected": self.expected.map(|h| h.to_string()),
            "forced": self.forced,
        })
    }
}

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
        })
    }
}

/// A bake that ran, and what it gave.
#[derive(Clone, Debug)]
struct Finished {
    job: Job,
    result: Result<BakeOutput, String>,
}

/// How many finished bakes `lighting.state` keeps.
const KEEP_FINISHED: usize = 16;

/// The loaded BSPs' record and the queue, apart from the thread that runs it.
#[derive(Default)]
pub(crate) struct Ledger {
    bsps: BTreeMap<(String, u16), BspLighting>,
    jobs: VecDeque<Job>,
    running: Option<Job>,
    finished: VecDeque<Finished>,
    /// Bakes already taken this session (map, BSP, tier, state): a bake
    /// that leaves its BSP stale is not queued again.
    tried: HashSet<(String, u16, Tier, Option<Sha256>)>,
    /// A menu is up: the loaded map is the main menu.
    in_menu: bool,
}

fn key(job: &Job) -> (String, u16, Tier, Option<Sha256>) {
    (job.map.clone(), job.bsp, job.tier, job.expected)
}

impl Ledger {
    /// Records `entry` as its BSP's; a BSP of another map is no longer
    /// loaded and is dropped. True when the BSP's source or hash changed.
    pub(crate) fn record(&mut self, entry: BspLighting) -> bool {
        self.in_menu = recipe::bare_map(&entry.map) == "mainmenu";
        self.bsps.retain(|(m, _), _| m.eq_ignore_ascii_case(&entry.map));
        let k = (entry.map.clone(), entry.bsp);
        let changed = self
            .bsps
            .get(&k)
            .is_none_or(|old| old.source != entry.source || old.hash != entry.hash || old.bundle_hash != entry.bundle_hash);
        self.bsps.insert(k, entry);
        changed
    }

    /// Queues `job` unless the same bake is queued, running or was taken.
    pub(crate) fn enqueue(&mut self, job: Job) -> bool {
        let k = key(&job);
        let busy = self.jobs.iter().chain(self.running.as_ref()).any(|j| key(j) == k);
        if busy || (!job.forced && self.tried.contains(&k)) {
            return false;
        }
        self.jobs.push_back(job);
        true
    }

    /// The bakes a load asks for: a stale or retail BSP Standard then
    /// Final, a matching bundle below Final Final. None when the state is
    /// not known.
    pub(crate) fn wanted(entry: &BspLighting, root: &Path) -> Vec<Job> {
        let Ok(expected) = entry.hash.as_ref().copied() else { return Vec::new() };
        let job = |tier| Job {
            map: entry.map.clone(),
            bsp: entry.bsp,
            tier,
            root: root.to_owned(),
            expected: Some(expected),
            forced: false,
        };
        match entry.source {
            Source::Stale | Source::Retail => vec![job(Tier::Standard), job(Tier::Final)],
            Source::Bundle if Tier::rank(entry.tier.as_deref().unwrap_or("")) < Tier::rank("final") => {
                vec![job(Tier::Final)]
            }
            Source::Bundle => Vec::new(),
        }
    }

    fn runnable(&self, job: &Job) -> bool {
        job.forced || job.tier != Tier::Final || self.in_menu
    }

    /// Takes the first job that may run now.
    pub(crate) fn take_next(&mut self) -> Option<Job> {
        let at = self.jobs.iter().position(|j| self.runnable(j))?;
        let job = self.jobs.remove(at)?;
        self.tried.insert(key(&job));
        self.running = Some(job.clone());
        Some(job)
    }

    pub(crate) fn has_runnable(&self) -> bool {
        self.jobs.iter().any(|j| self.runnable(j))
    }

    pub(crate) fn finish(&mut self, job: Job, result: Result<BakeOutput, String>) {
        self.running = None;
        self.finished.push_front(Finished { job, result });
        self.finished.truncate(KEEP_FINISHED);
    }

    /// `lighting.state`'s answer.
    pub(crate) fn json(&self, baker: bool) -> Value {
        let done: Vec<Value> = self
            .finished
            .iter()
            .map(|f| {
                let mut v = f.job.json();
                match &f.result {
                    Ok(o) => {
                        v["ok"] = json!(true);
                        v["state_hash"] = json!(o.state_hash.to_string());
                        v["path"] = json!(o.path);
                        v["seconds"] = json!(o.seconds);
                        v["bytes"] = json!(o.bytes);
                        v["kept_higher"] = json!(o.kept_higher);
                        // The disc's lights differ from the loaded map's: the
                        // bundle does not match and the BSP stays stale.
                        v["matches"] = json!(f.job.expected.is_none_or(|e| e == o.state_hash));
                    }
                    Err(why) => {
                        v["ok"] = json!(false);
                        v["why"] = json!(why);
                    }
                }
                v
            })
            .collect();
        json!({
            "bsps": self.bsps.values().map(BspLighting::json).collect::<Vec<_>>(),
            "queue": {
                "baker": baker,
                "in_menu": self.in_menu,
                "running": self.running.as_ref().map(Job::json),
                "queued": self.jobs.iter().map(Job::json).collect::<Vec<_>>(),
                "done": done,
            },
        })
    }

    /// `lighting.bake`: the loaded BSPs at `tier`, forced.
    pub(crate) fn bake_loaded(&mut self, tier: Tier, root: &Path) -> Vec<Value> {
        let jobs: Vec<Job> = self
            .bsps
            .values()
            .map(|b| Job {
                map: b.map.clone(),
                bsp: b.bsp,
                tier,
                root: root.to_owned(),
                expected: b.hash.as_ref().ok().copied(),
                forced: true,
            })
            .collect();
        jobs.into_iter()
            .map(|j| {
                let v = j.json();
                let queued = self.enqueue(j);
                json!({ "job": v, "queued": queued })
            })
            .collect()
    }
}

struct Shared {
    ledger: Ledger,
    /// A thread is draining the queue.
    worker: bool,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);
static BAKER: Mutex<Option<Baker>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Shared) -> T) -> T {
    let mut guard = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(|| Shared { ledger: Ledger::default(), worker: false }))
}

fn baker() -> Option<Baker> {
    BAKER.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Installs the process's bake; the queue runs only with one.
pub fn set_baker(baker: Baker) {
    *BAKER.lock().unwrap_or_else(|e| e.into_inner()) = Some(baker);
    kick();
}

/// The BSP's state hash as the loaded map holds it, and the recipe it was
/// taken over: the recipe of `map` over `content/lighting` (under the
/// checkout, `native_map::checkout`) and the packages under the data
/// root, the scenario's skies and light fixtures, the checksums and the
/// bake's version. Recipe problems are logged once and skipped.
pub(crate) fn expected_state<R: Read + Seek>(
    map: &mut map::Map<R>,
    name: &str,
    structure_checksum: u32,
    map_checksum: u32,
) -> (Result<Sha256, String>, Option<Recipe>) {
    let checkout = game_core::native_map::checkout();
    let stack = match crate::native_map::data_root() {
        Some(root) => recipe::stack(&checkout, &root),
        None => vec![checkout.join(recipe::BUILT_IN)],
    };
    let resolved = recipe::resolve(&stack, name);
    for problem in &resolved.problems {
        logging::gap!((), "lightmap recipe: {problem}; the item is skipped");
    }
    let lights = match tags::bake_lights::read(map) {
        Ok(l) => l,
        Err(e) => return (Err(format!("the skies and light fixtures do not read ({e})")), Some(resolved.recipe)),
    };
    let hash = recipe::state_hash(&recipe::StateInputs {
        recipe: &resolved.recipe,
        map_checksum,
        structure_checksum,
        lights: &lights,
        version: recipe::BAKE_VERSION,
    });
    (Ok(hash), Some(resolved.recipe))
}

/// Records what the loader took for `map`'s BSP `bsp`, logs it once when
/// it changes, and queues the bakes it asks for when the Lightmaps row is
/// Rebaked.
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
    };
    let wanted = match crate::native_map::data_root() {
        Some(root) if native_render::options::lightmaps_rebaked() => Ledger::wanted(&entry, &root),
        _ => Vec::new(),
    };
    let line = match entry.source {
        Source::Bundle => format!(
            "{map} BSP {bsp}: lightmaps from the bundle of its state ({})",
            entry.tier.as_deref().unwrap_or("?")
        ),
        Source::Stale => format!("{map} BSP {bsp}: lightmaps from a stale bundle ({})", entry.why),
        Source::Retail => format!("{map} BSP {bsp}: retail lightmaps ({})", entry.why),
    };
    let changed = with(|s| {
        let changed = s.ledger.record(entry);
        for job in wanted {
            s.ledger.enqueue(job);
        }
        changed
    });
    if changed {
        logging::info!(target: "native_world", "{line}");
    }
    kick();
}

/// Starts the thread that drains the queue, when there is a bake to run,
/// a baker and no such thread.
fn kick() {
    let Some(baker) = baker() else { return };
    let start = with(|s| {
        let start = !s.worker && s.ledger.has_runnable();
        s.worker |= start;
        start
    });
    if start && background::spawn("lightmap bake", move || drain(baker)).is_err() {
        with(|s| s.worker = false);
        logging::gap!((), "lightmap bake: no thread for the queue; nothing is baked");
    }
}

fn drain(baker: Baker) {
    loop {
        let Some(job) = with(|s| {
            let job = s.ledger.take_next();
            s.worker = job.is_some();
            job
        }) else {
            return;
        };
        let result = match crate::native_world_glue::render_device() {
            None => Err("no renderer device".to_owned()),
            Some((device, queue)) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (baker)(&job, &device, &queue)))
                .unwrap_or_else(|_| Err("the bake panicked".to_owned())),
        };
        match &result {
            Ok(o) => logging::info!(
                target: "native_world",
                "{} BSP {}: {} lightmap bake {} in {:.1} s, {} bytes, {}",
                job.map,
                job.bsp,
                job.tier.name(),
                if o.kept_higher { "kept a higher tier" } else { "written" },
                o.seconds,
                o.bytes,
                o.path.display()
            ),
            Err(why) => logging::info!(target: "native_world", "{} BSP {}: {} lightmap bake failed ({why})", job.map, job.bsp, job.tier.name()),
        }
        with(|s| s.ledger.finish(job, result));
    }
}

/// `lighting.state`: each loaded BSP's source and the queue.
pub fn state() -> Value {
    let has_baker = baker().is_some();
    with(|s| s.ledger.json(has_baker))
}

/// Why `lighting.bake` did not start.
#[derive(Debug, PartialEq)]
pub enum Refused {
    /// A parameter is wrong.
    Params(String),
    /// No bake can run here now.
    Unavailable(String),
}

/// `lighting.bake {tier?}`: queues the loaded BSPs at `tier` (default
/// Standard) and runs them now.
pub fn bake(params: &Value) -> Result<Value, Refused> {
    let tier = bake_tier(params)?;
    if baker().is_none() {
        return Err(Refused::Unavailable("this process has no lightmap bake (h2 play installs it)".into()));
    }
    let root = crate::native_map::data_root().ok_or_else(|| Refused::Unavailable("no runtime data directory".into()))?;
    let jobs = with(|s| s.ledger.bake_loaded(tier, &root));
    if jobs.is_empty() {
        return Err(Refused::Unavailable("no BSP is loaded".into()));
    }
    kick();
    Ok(json!({ "tier": tier.name(), "jobs": jobs }))
}

/// `lighting.bake`'s tier: `draft`, `standard` (absent or null) or `final`;
/// any other field is refused.
fn bake_tier(params: &Value) -> Result<Tier, Refused> {
    if let Some(k) = params.as_object().and_then(|o| o.keys().find(|k| *k != "tier")) {
        return Err(Refused::Params(format!("unknown field {k}")));
    }
    match params.get("tier") {
        None | Some(Value::Null) => Ok(Tier::Standard),
        Some(Value::String(t)) => {
            Tier::parse(t).ok_or_else(|| Refused::Params(format!("tier {t:?}: draft, standard or final")))
        }
        Some(other) => Err(Refused::Params(format!("tier must be a string, not {other}"))),
    }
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
        }
    }

    #[test]
    fn the_bake_takes_a_tier_by_name() {
        assert_eq!(bake_tier(&json!({})), Ok(Tier::Standard));
        assert_eq!(bake_tier(&Value::Null), Ok(Tier::Standard));
        assert_eq!(bake_tier(&json!({"tier": "final"})), Ok(Tier::Final));
        assert!(matches!(bake_tier(&json!({"tier": "best"})), Err(Refused::Params(_))));
        assert!(matches!(bake_tier(&json!({"tier": 2})), Err(Refused::Params(_))));
        assert!(matches!(bake_tier(&json!({"budget": 2})), Err(Refused::Params(_))));
    }

    #[test]
    fn the_state_reports_each_source() {
        let mut l = Ledger::default();
        assert!(l.record(entry("invented", 0, Source::Bundle, Some("final"))));
        assert!(l.record(entry("invented", 1, Source::Stale, Some("standard"))));
        assert!(l.record(entry("invented", 2, Source::Retail, None)));
        assert!(!l.record(entry("invented", 2, Source::Retail, None)), "the same again is no change");
        let v = l.json(true);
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
        assert_eq!(v["queue"]["baker"], true);
        // Another map's load drops the last map's BSPs.
        l.record(entry("other", 0, Source::Retail, None));
        assert_eq!(l.json(false)["bsps"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_stale_or_retail_bsp_queues_standard_then_final_and_final_waits_for_a_menu() {
        let root = Path::new("/data");
        let tiers = |e: &BspLighting| Ledger::wanted(e, root).iter().map(|j| j.tier).collect::<Vec<_>>();
        assert_eq!(tiers(&entry("m", 0, Source::Stale, Some("final"))), [Tier::Standard, Tier::Final]);
        assert_eq!(tiers(&entry("m", 0, Source::Retail, None)), [Tier::Standard, Tier::Final]);
        assert_eq!(tiers(&entry("m", 0, Source::Bundle, Some("standard"))), [Tier::Final]);
        assert_eq!(tiers(&entry("m", 0, Source::Bundle, Some("final"))), Vec::<Tier>::new());
        let unknown = BspLighting { hash: Err("no".into()), ..entry("m", 0, Source::Stale, None) };
        assert!(Ledger::wanted(&unknown, root).is_empty(), "no state, no bake");

        let mut l = Ledger::default();
        let e = entry("ascension", 0, Source::Retail, None);
        l.record(e.clone());
        for j in Ledger::wanted(&e, root) {
            assert!(l.enqueue(j));
        }
        assert!(!l.enqueue(Ledger::wanted(&e, root)[0].clone()), "queued once");
        let first = l.take_next().unwrap();
        assert_eq!(first.tier, Tier::Standard);
        assert_eq!(l.take_next(), None, "Final waits for a menu");
        assert!(!l.has_runnable());
        l.finish(first.clone(), Err("invented".into()));
        assert!(!l.enqueue(first.clone()), "a bake taken is not queued again");
        l.record(entry("mainmenu", 0, Source::Bundle, Some("final")));
        assert_eq!(l.take_next().map(|j| j.tier), Some(Tier::Final), "a menu is up");
        // `lighting.bake` forces the loaded BSPs now.
        let jobs = l.bake_loaded(Tier::Draft, root);
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0]["queued"], true);
        let v = l.json(false);
        assert_eq!(v["queue"]["queued"][0]["forced"], true);
        assert_eq!(v["queue"]["done"][0]["ok"], false);
    }
}
