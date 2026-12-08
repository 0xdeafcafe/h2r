//! The level's lighting kept current in the background
//! (docs/apps/studio/light-bake-background.md): the open
//! map's bake inputs are read now and then ([`App::light_bake_scan`]), what
//! changed since is a [`level_light::bake_dirty`] diff, and
//! [`level_light::bake_sched::Scheduler`] bakes what it dirtied as low
//! priority console jobs once edits settle (or on save, for a big level).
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
use std::collections::BTreeMap;

use level_light::bake_dirty::{self, Areas, Cause, Edit, Inputs, NoAreas, Piece, Reach};
use level_light::bake_sched::{Config, Mode, RunState, Runner, Scheduler};
use level_light::rebake_job::{Line, parse_line};
use serde_json::{Value, json};

use super::App;
use super::light_bake::{BakeAsk, Bsps, DEFAULT_TIER};

/// Milliseconds since the epoch: the scheduler's clock.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The foot line while a game is played with edits waiting.
const WAITING_WORDS: &str = "Lighting out of date \u{b7} waits for Stop";
/// The foot line, and the chip's words, after Stop with edits waiting.
pub const ASK_WORDS: &str = "Lighting out of date";

/// Where a BSP's bundle stands against the inputs now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bundle {
    /// A bundle of this state and its live bounce are there.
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
}

/// The background bake's state on the app.
pub struct Auto {
    /// Bake in the background (`lighting.bake.auto`).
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
    /// The scheduler is held because a game is or was played, not because
    /// the user cancelled: Stop asks before it lets go.
    play_hold: bool,
    /// The World's "Lighting out of date" chip is up after a Stop
    /// ([`App::light_bake_ask_accept`], [`App::light_bake_ask_dismiss`]).
    pub ask: bool,
}

impl Default for Auto {
    fn default() -> Self {
        Self {
            enabled: true,
            sched: None,
            map: None,
            last: None,
            seen: (u64::MAX, u64::MAX, u64::MAX),
            next_scan_ms: 0,
            scan_error: None,
            config: Config::default(),
            playing: false,
            play_hold: false,
            ask: false,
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
    pub fn observe(&mut self, map: &str, scan: Scan, areas: &dyn Areas, now_ms: u64) {
        let bsps: Vec<u16> = scan.bundles.keys().copied().collect();
        let fresh = self.map.as_deref() != Some(map) || self.sched.is_none();
        if fresh {
            let mut sched = Scheduler::new(self.config, bsps.iter().copied());
            let edits: Vec<Edit> = scan
                .bundles
                .iter()
                .filter_map(|(b, state)| match state {
                    Bundle::Current => None,
                    Bundle::Stale => Some(Edit { cause: Cause::Stale, reach: Reach::Bsp(*b) }),
                    Bundle::Missing => Some(Edit { cause: Cause::FirstBake, reach: Reach::Bsp(*b) }),
                })
                .collect();
            sched.edited(&edits, now_ms);
            self.sched = Some(sched);
            self.map = Some(map.to_owned());
        } else if let (Some(sched), Some(last)) = (self.sched.as_mut(), self.last.as_ref()) {
            sched.set_bsps(bsps);
            sched.edited(&bake_dirty::diff(Some(last), &scan.inputs, areas), now_ms);
        }
        self.last = Some(scan.inputs);
    }

    /// The foot line's words, if the level is being kept.
    pub fn words(&self, now_ms: u64) -> Option<String> {
        let s = self.sched.as_ref()?;
        Some(s.status(now_ms, &NoAreas, None).words())
    }
}

/// Runs the scheduler's pieces as console jobs.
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
            Ok(s) if s.failed => RunState::Failed(s.error.unwrap_or_else(|| "the bake failed (see the console)".into())),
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
            .filter_map(|l| l["text"].as_str())
            .find_map(|t| match parse_line(t) {
                Line::Progress { percent, .. } => Some(percent),
                _ => None,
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
        let map_checksum = tags::bake_lights::native_map_checksum(&data, &name, open.header().checksum);
        let pairs = tags::lighting::bsp_lightmaps(&mut open).map_err(|e| format!("the BSP list does not read ({e})"))?;
        let mut inputs = Inputs {
            recipe: bake_dirty::recipe_fields(&file.resolved),
            map_checksum,
            lights,
            ..Inputs::default()
        };
        let mut bundles = BTreeMap::new();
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
            let live = level_packs::live_bounce::LiveBounce::path_beside(&path);
            let state = if path.is_file() && live.is_file() {
                Bundle::Current
            } else if path.parent().is_some_and(|d| d.is_dir() && std::fs::read_dir(d).is_ok_and(|mut r| r.next().is_some())) {
                Bundle::Stale
            } else {
                Bundle::Missing
            };
            bundles.insert(bsp, state);
        }
        Ok(Scan { inputs, bundles })
    }

    /// Advances the background bake: scans when the session, the packages
    /// or the recipe changed, and ticks the scheduler. Called each frame.
    pub fn light_bake_auto_tick(&mut self, now_ms: u64) {
        // The queue owns the GPU while it runs; the background bake waits.
        if !self.light_bake.auto.enabled || self.light_bake.queue.active() {
            return;
        }
        let Some(map) = self.light_bake_map(None) else { return };
        let mut auto = std::mem::take(&mut self.light_bake.auto);
        let seen = (self.session.world_rev(), self.package_sets.rev(), self.light_bake.recipe_saves());
        if (auto.map.as_deref() != Some(map.as_str()) || auto.seen != seen) && now_ms >= auto.next_scan_ms {
            auto.seen = seen;
            auto.next_scan_ms = now_ms + 1_000;
            match self.light_bake_scan(&map) {
                Ok(scan) => {
                    auto.scan_error = None;
                    auto.observe(&map, scan, &NoAreas, now_ms);
                }
                Err(e) => auto.scan_error = Some(e),
            }
        }
        let playing = matches!(self.pairing.play_state, crate::play::warm::PlayState::Booting | crate::play::warm::PlayState::Playing);
        let running = auto.sched.as_ref().is_some_and(|s| s.status(now_ms, &NoAreas, None).running.is_some());
        if playing && !auto.playing {
            // Play: nothing starts while the game runs; a piece under way is
            // stopped and stays dirty, to come back as the chip after Stop.
            auto.ask = false;
            if let Some(s) = auto.sched.as_mut()
                && !s.held()
            {
                s.hold();
                auto.play_hold = true;
            }
            if running && let Some(job) = self.light_bake.running_job() {
                let _ = self.light_bake_stop(job);
            }
        } else if !playing && auto.playing && auto.play_hold {
            // Stop: dirty work asks; clean work lets go.
            match auto.sched.as_mut() {
                Some(s) if !s.dirty().is_clean() => auto.ask = true,
                Some(s) => {
                    s.resume();
                    auto.play_hold = false;
                }
                None => auto.play_hold = false,
            }
        }
        auto.playing = playing;
        if let Some(sched) = auto.sched.as_mut() {
            if playing && auto.play_hold {
                // `lighting.bake.auto {enabled: true}` resumes; the game still holds it.
                sched.hold();
            }
            sched.tick(now_ms, &mut JobRunner(self), &NoAreas, None);
        }
        self.light_bake.auto = auto;
    }

    /// The chip's **Bake**: the held background bake starts the dirty work.
    pub fn light_bake_ask_accept(&mut self) {
        let auto = &mut self.light_bake.auto;
        auto.ask = false;
        auto.play_hold = false;
        if let Some(s) = auto.sched.as_mut() {
            s.resume();
        }
    }

    /// The chip's Esc or ✕: nothing bakes until the user asks (Bake
    /// lightmaps, or `lighting.bake.auto {enabled: true}`).
    pub fn light_bake_ask_dismiss(&mut self) {
        self.light_bake.auto.ask = false;
    }

    /// `lighting.bake.status`: the background bake as the agent API says it.
    pub fn light_bake_auto_json(&mut self, rescan: bool, now_ms: u64) -> Value {
        if rescan {
            self.light_bake.auto.seen = (u64::MAX, u64::MAX, u64::MAX);
            self.light_bake.auto.next_scan_ms = 0;
        }
        self.light_bake_auto_tick(now_ms);
        let auto = &self.light_bake.auto;
        let mut v = match auto.scheduler() {
            Some(s) => s.status(now_ms, &NoAreas, None).json(),
            None => json!({"phase": "no_level", "words": null}),
        };
        // A game is played (or its chip waits): the bake is held for Stop.
        let held_for_play = auto.play_hold && auto.sched.as_ref().is_some_and(|s| !s.dirty().is_clean());
        if auto.playing && held_for_play {
            v["phase"] = json!("waiting_for_stop");
            v["words"] = json!(WAITING_WORDS);
        } else if auto.ask {
            v["phase"] = json!("asking");
            v["words"] = json!(ASK_WORDS);
        } else if held_for_play {
            v["phase"] = json!("held");
        }
        v["playing"] = json!(auto.playing);
        v["ask"] = json!(auto.ask);
        v["enabled"] = json!(auto.enabled);
        v["map"] = json!(auto.map);
        v["scan_error"] = json!(auto.scan_error);
        v["page_seam"] = json!(false);
        v["debounce_ms"] = json!(auto.config.debounce_ms);
        v["large_seconds"] = json!(auto.config.large_seconds);
        v
    }

    /// The foot line of the Environment tool: the bake's state in words.
    pub fn light_bake_words(&self, now_ms: u64) -> Option<String> {
        if !self.light_bake.auto.enabled {
            return None;
        }
        let auto = &self.light_bake.auto;
        let dirty = auto.play_hold && auto.sched.as_ref().is_some_and(|s| !s.dirty().is_clean());
        match (dirty, auto.playing) {
            (true, true) => Some(WAITING_WORDS.to_owned()),
            (true, false) => Some(ASK_WORDS.to_owned()),
            _ => auto.words(now_ms),
        }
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
