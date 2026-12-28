//! The level's lighting kept current in the background
//! (docs/apps/studio/light-bake-background.md): the open
//! map's bake inputs are read now and then ([`App::light_bake_scan`]), what
//! changed since is a [`level_light::bake_dirty`] diff, and
//! [`level_light::bake_sched::Scheduler`] bakes what it dirtied as low
//! priority background jobs once edits settle (or on save, for a big level).
//! Each finished piece reloads the paired game's lighting as a bake does.
//!
//! ```text
//! frame ──> App::light_bake_auto_tick ──> scan when the session, the packages or the recipe changed
//!                 │                          └─> Auto::observe: diff ──> Scheduler::edited
//!                 └─> Scheduler::tick(JobRunner) ──> bake-lightmaps (pages: --gpu-share low, niced) ──> settle ──> reload
//! ```
//!
//! What the bake sees is the map as the bake process loads it: the saved
//! packages over the disc. The scan reads the open map's source, so a
//! scenario edit counts once it is saved ([`App::light_bake_saved`]).
//!
//! Only a level made in ick is kept (`light_bake::gate`): with any other map open
//! nothing is scanned, nothing is dirty, the chip never asks and nothing
//! starts; the status reads `not_custom` with the reason.
//!
//! A light's edit bakes the pages the light falls on ([`reach`]) and leaves
//! the rest of its BSP marked ([`Auto::rest`]): the light that bounces off
//! those pages is not on the others until the BSP bakes whole.
use std::collections::{BTreeMap, BTreeSet};

use level_light::bake_dirty::{self, Cause, Edit, Inputs, NoAreas, Piece, Reach};
use level_light::bake_sched::{Config, Mode, RunState, Runner, Scheduler};
use level_light::rebake_job::{Line, parse_line};
use serde_json::{Value, json};

use super::App;
use super::light_bake::{BakeAsk, Bsps, DEFAULT_TIER};
use kept::{Kept, Names};
use reach::{LightAreas, Surfaces};

mod changed;
mod kept;
mod reach;

/// Milliseconds since the epoch: the scheduler's clock.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The foot line while a game is played with edits waiting.
const WAITING_WORDS: &str = "Lighting out of date \u{b7} updates after you stop the game";
/// The foot line, and the chip's words, after Stop with edits waiting.
pub const ASK_WORDS: &str = "Lighting out of date";
/// The foot line once a light's edit is baked where the light falls alone.
pub const REST_WORDS: &str = "Lighting up to date where you edited \u{b7} the rest is out of date";
const UP_TO_DATE_WORDS: &str = "Lighting up to date";
/// How long after the last edit a level that bakes by itself
/// ([`Auto::enabled`]) bakes the rest: an edit sooner is then pages again,
/// not a whole BSP.
const REST_IDLE_MS: u64 = 30_000;

/// Where a BSP's bundle stands against the inputs now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bundle {
    /// A bundle of this state is there.
    Current,
    /// Bundles of other states only.
    Stale,
    Missing,
}

/// What a scan read.
#[derive(Clone, Debug)]
pub struct Scan {
    pub inputs: Inputs,
    pub bundles: BTreeMap<u16, Bundle>,
    /// The bundle each BSP's state names.
    pub names: Names,
    /// How many pages of each current bundle hold an earlier state's light.
    pub carried: BTreeMap<u16, usize>,
}

/// The background bake's state on the app.
pub struct Auto {
    /// Bake by itself in the background (`lighting.bake.auto {enabled}`):
    /// an opt-in, off by default. Off, dirty work asks (the World's chip)
    /// and nothing starts until Bake is pressed.
    pub enabled: bool,
    sched: Option<Scheduler>,
    map: Option<String>,
    last: Option<Inputs>,
    /// What the last scan was taken at: the session, the package set, the
    /// recipe saves.
    seen: (u64, u64, u64),
    next_scan_ms: u64,
    /// Why the last scan failed.
    pub scan_error: Option<String>,
    /// Bake jobs the scheduler started that [`App::light_bake_settle`] has
    /// not yet handed on.
    pub config: Config,
    /// Studio's game is being played (booting or playing): the scheduler
    /// starts nothing.
    pub playing: bool,
    /// This tick holds the scheduler (a game is played, or baking waits to
    /// be asked for), as against the user's Cancel, which holds it too.
    gate: bool,
    /// The chip's Bake was pressed: the dirty work runs, then the scheduler
    /// is held again.
    asked: bool,
    /// The chip was dismissed: it stays down until new edits or the next Play.
    dismissed: bool,
    /// When the last edit was taken in (the chip waits for it to settle).
    last_edit_ms: u64,
    /// Why the open map is not kept: it is not a level made in ick
    /// (`light_bake::gate`). Nothing is scanned or baked while set.
    pub refused: Option<String>,
    /// The pages of each BSP out of date behind a partial bake: they hold
    /// the light from before the edit. Read from the bundles, so it is
    /// there after a reopen.
    pub rest: BTreeMap<u16, usize>,
    surfaces: Surfaces,
    kept: Kept,
    /// The lights each BSP was last baked whole with.
    baked: changed::Baked,
}

impl Default for Auto {
    fn default() -> Self {
        Self {
            enabled: false,
            sched: None,
            map: None,
            last: None,
            seen: (u64::MAX, u64::MAX, u64::MAX),
            next_scan_ms: 0,
            scan_error: None,
            config: Config::default(),
            playing: false,
            gate: false,
            asked: false,
            dismissed: false,
            last_edit_ms: 0,
            refused: None,
            rest: BTreeMap::new(),
            surfaces: Surfaces::default(),
            kept: Kept::default(),
            baked: changed::Baked::default(),
        }
    }
}

impl Auto {
    pub fn scheduler(&self) -> Option<&Scheduler> {
        self.sched.as_ref()
    }

    pub fn scheduler_mut(&mut self) -> Option<&mut Scheduler> {
        self.sched.as_mut()
    }

    /// Takes a scan of `map` in at `now_ms`: a map not seen before starts
    /// the scheduler with each BSP's bundle state, one seen takes the diff
    /// since its last scan.
    pub fn observe(&mut self, map: &str, scan: Scan, now_ms: u64) {
        let bsps: Vec<u16> = scan.bundles.keys().copied().collect();
        let current = |b: &u16| scan.bundles.get(b) == Some(&Bundle::Current);
        let mut edits = Vec::new();
        let fresh = self.map.as_deref() != Some(map) || self.sched.is_none();
        if fresh {
            let mut sched = Scheduler::new(self.config, bsps.iter().copied());
            edits = scan
                .bundles
                .iter()
                .filter_map(|(b, state)| match state {
                    Bundle::Current => None,
                    Bundle::Stale => Some(Edit { cause: Cause::Stale, reach: Reach::Bsp(*b) }),
                    Bundle::Missing => Some(Edit { cause: Cause::FirstBake, reach: Reach::Bsp(*b) }),
                })
                .collect();
            sched.edited(&edits, now_ms);
            self.last_edit_ms = now_ms;
            self.dismissed = false;
            self.sched = Some(sched);
            self.map = Some(map.to_owned());
            self.rest.clear();
            self.surfaces = Surfaces::default();
            self.kept = Kept::default();
            self.baked = changed::Baked::default();
        } else if let (Some(sched), Some(last)) = (self.sched.as_mut(), self.last.as_ref()) {
            let areas = LightAreas { pages: &self.surfaces.pages, lights: [&last.lights, &scan.inputs.lights] };
            edits = bake_dirty::diff(Some(last), &scan.inputs, &areas);
            // A light that falls on no page leaves the lightmaps as they are.
            edits.retain(|e| !matches!(&e.reach, Reach::Areas { areas, .. } if areas.is_empty()));
            if edits.is_empty() {
                // Nothing changed since the last scan, so a whole bundle of
                // this state was baked since (Bake lightmaps, the queue):
                // what was marked of its BSP is mended.
                sched.set_bsps(bsps.iter().copied().filter(|b| !current(b) || scan.carried.contains_key(b)));
            } else {
                self.last_edit_ms = now_ms;
                self.dismissed = false;
            }
            sched.set_bsps(bsps.iter().copied());
            sched.edited(&edits, now_ms);
        }
        let reached = |b: u16| {
            edits.iter().any(|e| match &e.reach {
                Reach::Map => true,
                Reach::Bsp(at) | Reach::Areas { bsp: at, .. } => *at == b,
            })
        };
        self.kept.scanned(scan.names, &scan.bundles, reached);
        self.rest = (bsps.iter())
            .filter_map(|b| {
                let held = if current(b) { &scan.carried } else { &self.rest };
                Some((*b, *held.get(b).filter(|_| current(b) || self.kept.holds(*b))?))
            })
            .collect();
        let whole = bsps.iter().copied().filter(|b| current(b) && !scan.carried.contains_key(b));
        self.baked.take(whole, &scan.inputs.lights);
        self.last = Some(scan.inputs);
    }

    /// Whether the World's "Lighting out of date" chip is up: work is dirty
    /// and settled, no game is played, nothing was asked for, and the chip
    /// was not dismissed. Only when baking waits to be asked for.
    pub fn ask_up(&self, now_ms: u64) -> bool {
        !self.enabled
            && !self.playing
            && !self.asked
            && !self.dismissed
            && now_ms.saturating_sub(self.last_edit_ms) >= self.config.debounce_ms
            && self.dirty()
    }

    /// Dirty work waits.
    pub fn dirty(&self) -> bool {
        self.sched.as_ref().is_some_and(|s| !s.dirty().is_clean())
    }

    /// The BSPs whose light is out of date, each with how many of its
    /// lights changed since it was last baked, where that is known.
    pub fn out_of_date(&self) -> Vec<(u16, Option<usize>)> {
        let Some(sched) = self.sched.as_ref() else { return Vec::new() };
        let units = sched.dirty().units();
        let dirty: BTreeSet<u16> = units.whole.into_iter().chain(units.areas.into_iter().map(|(b, _)| b)).collect();
        let lights = |b: &u16| {
            let now = self.last.as_ref().filter(|_| dirty.contains(b))?;
            self.baked.changed(*b, &now.lights, &self.surfaces.pages).filter(|n| *n > 0)
        };
        let all: BTreeSet<u16> = dirty.iter().chain(self.rest.keys()).copied().collect();
        all.iter().map(|b| (*b, lights(b))).collect()
    }

    /// How many BSPs the level being kept has.
    pub fn bsps(&self) -> usize {
        self.sched.as_ref().map_or(0, |s| s.dirty().bsps().len())
    }

    /// The foot line's words, if the level is being kept.
    pub fn words(&self, now_ms: u64) -> Option<String> {
        let s = self.sched.as_ref()?;
        Some(self.clean().map_or_else(|| s.status(now_ms, &NoAreas, None).words(), |(_, words)| words.to_owned()))
    }

    /// The phase and words of a level with nothing left to bake that the
    /// scheduler does not know: the rest behind a partial bake, or none
    /// while this holds the scheduler.
    fn clean(&self) -> Option<(&'static str, &'static str)> {
        if self.sched.is_none() || self.dirty() {
            return None;
        }
        match (self.rest.is_empty(), self.gate) {
            (false, _) => Some(("rest", REST_WORDS)),
            (true, true) => Some(("up_to_date", UP_TO_DATE_WORDS)),
            (true, false) => None,
        }
    }

    /// Marks the BSPs a partial bake left out of date to bake whole.
    fn bake_rest(&mut self, now_ms: u64) {
        let edits: Vec<Edit> = self.rest.keys().map(|b| Edit { cause: Cause::Stale, reach: Reach::Bsp(*b) }).collect();
        if let Some(sched) = self.sched.as_mut() {
            sched.edited(&edits, now_ms);
            self.rest.clear();
        }
    }

    /// Reads the bundles again on the next tick: a bake ended.
    pub fn look_again(&mut self) {
        self.seen = (u64::MAX, u64::MAX, u64::MAX);
    }
}

/// Runs the scheduler's pieces as background jobs.
struct JobRunner<'a>(&'a mut App);

impl JobRunner<'_> {
    fn ask(&self, piece: &Piece) -> Option<BakeAsk> {
        let map = self.0.light_bake_map(None)?;
        let (bsps, pages) = match piece {
            Piece::Bsp(b) => (Bsps::One(*b), Vec::new()),
            Piece::Pages { bsp, pages, .. } => (Bsps::One(*bsp), pages.iter().copied().collect()),
        };
        // A whole BSP (a first bake, a stale bundle) runs at the full
        // share: low, it took 20 times as long (Coagulation BSP 0, 42 s
        // against over 20 min). An edit's pages stay low beside the editor.
        let background = matches!(piece, Piece::Pages { .. });
        Some(BakeAsk { map, bsps, tier: DEFAULT_TIER.to_owned(), pages, background, memory: None, resume: false })
    }
}

impl Runner for JobRunner<'_> {
    fn start(&mut self, piece: &Piece) -> Result<u64, String> {
        let ask = self.ask(piece).ok_or("no scenario is open")?;
        self.0.light_bake_start(ask)
    }

    fn poll(&mut self, run: u64) -> RunState {
        self.0.poll_jobs();
        match self.0.light_bake_status(run) {
            Err(e) => RunState::Failed(e),
            Ok(s) if !s.done => RunState::Running { percent: self.0.light_bake_percent(run) },
            Ok(s) if s.state == "stopped" => RunState::Stopped,
            Ok(s) if s.failed => RunState::Failed(s.error.unwrap_or_else(|| "the bake failed (see Jobs)".into())),
            Ok(s) => RunState::Done { seconds: s.seconds },
        }
    }

    fn busy(&self) -> bool {
        self.0.light_bake_running()
    }

    fn cancel(&mut self, run: u64) {
        let _ = self.0.light_bake_stop(run);
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// A level was saved: a big level's lighting bakes now.
    pub fn light_bake_saved(&mut self) {
        if let Some(s) = self.light_bake.auto.scheduler_mut() {
            s.save();
        }
    }

    /// Whether any bake of this session is running.
    pub fn light_bake_running(&self) -> bool {
        self.light_bake.running_job().is_some_and(|job| self.light_bake_status(job).is_ok_and(|s| !s.done))
    }

    /// The last progress line of bake `job`'s log, 0 to 100.
    pub fn light_bake_percent(&self, job: u64) -> u8 {
        let lines = self.jobs.log(job, 0).ok().and_then(|l| l["lines"].as_array().cloned()).unwrap_or_default();
        lines
            .iter()
            .rev()
            .find_map(|l| {
                if let (Some(done), Some(total)) = (l["step"]["done"].as_u64(), l["step"]["total"].as_u64()) {
                    return Some((done.saturating_mul(100)/total.max(1)).min(99) as u8);
                }
                match parse_line(l["text"].as_str()?) {
                    Line::Progress { percent, .. } => Some(percent),
                    Line::Starting { .. } | Line::Ended { .. } | Line::NoLightmap { .. } => Some(0),
                    _ => None,
                }
            })
            .unwrap_or(0)
    }

    /// Reads the open map's bake inputs and where each BSP's bundle stands.
    pub fn light_bake_scan(&self, map: &str) -> Result<Scan, String> {
        use level_packs::lightmap_recipe as recipe;
        let source = self.session.source().ok_or("no scenario is open")?;
        let mut open = source.open().map_err(|e| format!("reading the map: {e}"))?;
        let data = self.data_root();
        let file = self.light_bake.store.read(map, &data)?;
        let lights = tags::bake_lights::read(&mut open).map_err(|e| format!("the skies and light fixtures do not read ({e})"))?;
        let name = open.header().name.clone();
        let map_checksum = tags::bake_lights::own_map_checksum(&data, &name, open.header().checksum);
        let pairs = tags::lighting::bsp_lightmaps(&mut open).map_err(|e| format!("the BSP list does not read ({e})"))?;
        let mut inputs = Inputs {
            recipe: bake_dirty::recipe_fields(&file.resolved),
            map_checksum,
            lights,
            ..Inputs::default()
        };
        let (mut bundles, mut names, mut carried) = (BTreeMap::new(), Names::new(), BTreeMap::new());
        for (i, (bsp_tag, _)) in pairs.iter().enumerate() {
            let bsp = u16::try_from(i).map_err(|_| "BSP index past u16".to_owned())?;
            let checksum = tags::structure::StructureRender::read(&mut open, *bsp_tag)
                .map_err(|e| format!("BSP {bsp} does not read ({e})"))?
                .checksum;
            inputs.structures.insert(bsp, checksum);
            let hash = recipe::state_hash(&recipe::StateInputs {
                recipe: &file.resolved,
                map_checksum,
                structure_checksum: checksum,
                lights: &inputs.lights,
                version: recipe::BAKE_VERSION,
            });
            let path = level_packs::lightmap_bundle::path_for(&data, &name, bsp, &hash);
            let held = level_packs::lightmap_bundle::Bundle::read_manifest(&path).ok();
            let state = if let Some(held) = &held {
                if !held.carried.is_empty() {
                    carried.insert(bsp, held.carried.len());
                }
                Bundle::Current
            } else if path.parent().is_some_and(|d| d.is_dir() && std::fs::read_dir(d).is_ok_and(|mut r| r.next().is_some())) {
                Bundle::Stale
            } else {
                Bundle::Missing
            };
            bundles.insert(bsp, state);
            names.insert(bsp, (path, hash));
        }
        Ok(Scan { inputs, bundles, names, carried })
    }

    /// Advances the background bake: scans when the session, the packages
    /// or the recipe changed, and ticks the scheduler. Called each frame.
    pub fn light_bake_auto_tick(&mut self, now_ms: u64) {
        // The queue owns the GPU while it runs; the background bake waits.
        if self.light_bake.queue.active() {
            return;
        }
        let Some(map) = self.light_bake_map(None) else { return };
        if let Err(why) = self.light_bake_verdict(&map) {
            // Not a level made in ick: its shipped lighting is kept, so there is
            // nothing to scan, ask or bake. A scheduler of an earlier map
            // is dropped with what it held.
            let auto = &mut self.light_bake.auto;
            if auto.refused.as_deref() != Some(why.as_str()) {
                auto.sched = None;
                auto.map = None;
                auto.last = None;
                auto.seen = (u64::MAX, u64::MAX, u64::MAX);
                auto.asked = false;
                auto.gate = false;
                auto.rest.clear();
                auto.refused = Some(why);
            }
            return;
        }
        self.light_bake.auto.refused = None;
        let mut auto = std::mem::take(&mut self.light_bake.auto);
        let seen = (self.session.world_rev(), self.package_sets.rev(), self.light_bake.recipe_saves());
        // An edit made while the pages are read waits for them: told by its
        // pages, it is a small bake.
        let fresh = auto.map.as_deref() != Some(map.as_str());
        let reading = auto.surfaces.reading();
        if (fresh || (auto.seen != seen && !reading)) && now_ms >= auto.next_scan_ms {
            auto.seen = seen;
            auto.next_scan_ms = now_ms + 1_000;
            match self.light_bake_scan(&map) {
                Ok(scan) => {
                    auto.scan_error = None;
                    let structures = scan.inputs.structures.clone();
                    auto.observe(&map, scan, now_ms);
                    if let Some(source) = self.session.source() {
                        auto.surfaces.want(&map, &structures, source);
                    }
                }
                Err(e) => auto.scan_error = Some(e),
            }
        }
        let playing = matches!(self.pairing.play_state, crate::play::warm::PlayState::Booting | crate::play::warm::PlayState::Playing);
        if playing && !auto.playing {
            // Play: nothing starts while the game runs; a piece under way is
            // stopped and stays dirty, to come back as the chip after Stop.
            auto.asked = false;
            auto.dismissed = false;
            let running = auto.sched.as_ref().is_some_and(|s| s.status(now_ms, &NoAreas, None).running.is_some());
            if running && let Some(job) = self.light_bake.running_job() {
                let _ = self.light_bake_stop(job);
            }
        }
        auto.playing = playing;
        // Held while a game is played, and unless baking runs by itself or
        // was asked for (the chip's Bake): then the scheduler is let go.
        let want_hold = playing || !(auto.enabled || auto.asked);
        if let Err((bsp, why)) = auto.kept.step(!self.light_bake_running()) {
            auto.scan_error = Some(format!("BSP {bsp}'s bundle was not kept: {why}"));
            if let Some(sched) = auto.sched.as_mut() {
                sched.edited(&[Edit { cause: Cause::Stale, reach: Reach::Bsp(bsp) }], now_ms);
            }
        }
        if auto.enabled && !playing && !auto.dirty() && !auto.rest.is_empty() && now_ms.saturating_sub(auto.last_edit_ms) >= REST_IDLE_MS {
            auto.bake_rest(now_ms);
        }
        let moving = auto.kept.moving();
        if let Some(sched) = auto.sched.as_mut() {
            if want_hold && !sched.held() {
                sched.hold();
                auto.gate = true;
            } else if !want_hold && auto.gate {
                sched.resume();
                auto.gate = false;
            }
            let areas = LightAreas { pages: &auto.surfaces.pages, lights: [&[], &[]] };
            // A bake reads the folder a bundle is being filed in.
            if !moving {
                sched.tick(now_ms, &mut JobRunner(self), &areas, None);
            }
            // The asked-for bake is done (or failed): the next edits ask again.
            let st = sched.status(now_ms, &NoAreas, None);
            let failed = matches!(st.phase, level_light::bake_sched::Phase::Failed(_)) && !sched.held();
            if auto.asked && (failed || (sched.dirty().is_clean() && st.running.is_none())) {
                auto.asked = false;
            }
        }
        self.light_bake.auto = auto;
    }

    /// The chip's **Bake**: the dirty work runs now, whatever the game was.
    /// With none, the rest a partial bake left does.
    pub fn light_bake_ask_accept(&mut self) {
        let auto = &mut self.light_bake.auto;
        if !auto.dirty() {
            auto.bake_rest(now_ms());
        }
        // Asked for, a big level does not wait for a save.
        if let Some(s) = auto.scheduler_mut() {
            s.save();
        }
        auto.asked = true;
        auto.dismissed = false;
    }

    /// The chip's Esc or ✕: nothing bakes until asked (the chip is back
    /// after new edits or the next Stop).
    pub fn light_bake_ask_dismiss(&mut self) {
        self.light_bake.auto.dismissed = true;
    }

    /// `lighting.bake.status`: the background bake as the agent API says it.
    pub fn light_bake_auto_json(&mut self, rescan: bool, now_ms: u64) -> Value {
        if rescan {
            self.light_bake.auto.seen = (u64::MAX, u64::MAX, u64::MAX);
            self.light_bake.auto.next_scan_ms = 0;
        }
        self.light_bake_auto_tick(now_ms);
        let auto = &self.light_bake.auto;
        if let Some(why) = &auto.refused {
            return json!({
                "phase": "not_custom", "words": null, "refused": why, "playing": auto.playing, "ask": false,
                "enabled": auto.enabled, "map": self.light_bake_map(None), "scan_error": null, "page_seam": false, "page_seam_why": why, "rest": [],
                "debounce_ms": auto.config.debounce_ms, "large_seconds": auto.config.large_seconds,
            });
        }
        let areas = LightAreas { pages: &auto.surfaces.pages, lights: [&[], &[]] };
        let mut v = match auto.scheduler() {
            Some(s) => s.status(now_ms, &areas, None).json(),
            None => json!({"phase": "no_level", "words": null}),
        };
        if let Some((phase, words)) = auto.clean() {
            v["phase"] = json!(phase);
            v["words"] = json!(words);
            v["error"] = Value::Null;
        }
        // Held: a game is played (waiting for Stop), or baking waits to be asked for.
        if auto.gate && auto.dirty() {
            let (phase, words) = if auto.playing {
                ("waiting_for_stop", WAITING_WORDS)
            } else if auto.ask_up(now_ms) {
                ("asking", ASK_WORDS)
            } else if auto.dismissed {
                ("held", ASK_WORDS)
            } else {
                ("settling", ASK_WORDS)
            };
            v["phase"] = json!(phase);
            v["words"] = json!(words);
        }
        v["playing"] = json!(auto.playing);
        v["ask"] = json!(auto.ask_up(now_ms));
        v["enabled"] = json!(auto.enabled);
        v["map"] = json!(auto.map);
        v["scan_error"] = json!(auto.scan_error);
        v["refused"] = Value::Null;
        let told = auto.surfaces.told();
        v["page_seam"] = json!(told.is_ok());
        v["page_seam_why"] = json!(told.err());
        v["rest"] = auto.rest.iter().map(|(b, n)| json!({"bsp": b, "pages": n})).collect();
        v["debounce_ms"] = json!(auto.config.debounce_ms);
        v["large_seconds"] = json!(auto.config.large_seconds);
        v
    }

    /// The foot line of the Light tool: the bake's state in words.
    pub fn light_bake_words(&self, now_ms: u64) -> Option<String> {
        let auto = &self.light_bake.auto;
        if auto.refused.is_some() {
            return None;
        }
        if auto.gate && auto.dirty() {
            return Some(if auto.playing { WAITING_WORDS } else { ASK_WORDS }.to_owned());
        }
        auto.words(now_ms)
    }

    /// Pins the background bake's mode (`None`: by the level's size).
    pub fn light_bake_pin_mode(&mut self, mode: Option<Mode>) {
        if let Some(s) = self.light_bake.auto.scheduler_mut() {
            s.pin_mode(mode);
        }
    }
}

#[cfg(test)]
mod tests;
