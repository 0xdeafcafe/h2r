//! The bake queue behind "Generate lightmaps..." (docs/apps/studio/light-lens.md,
//! "Generate lightmaps"): a list of maps baked one after another through
//! the same background job as `lighting.bake` (`app::light_bake`), each item's
//! state read from its job's log. Cancel stops the running job and drops
//! the rest; a failed map does not stop the queue. The background bake
//! (`light_bake_auto`) waits while the queue has work.
//!
//! The queue takes levels made in ick only (`light_bake::gate`): the dialog lists
//! them alone, `All custom` is every level made in ick under the data root, and a
//! queue naming any other map is refused whole before anything starts.
//!
//! ```text
//! Dialog / lighting.bake {maps} ──> Plan ──> Queue [map, map, ...]
//! frame / lighting.bake.queue ──> App::light_queue_tick
//!      ├─ running item: its job's log ──> Obs ──> Queue::observe (percent, done, kept, failed)
//!      └─ none running: Queue::next ──> light_bake_start (one job at a time) ──> Queue::begin
//! ```
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::App;
use super::level_catalog::What;
use super::light_bake::{BakeAsk, BakeStatus, Bsps, DEFAULT_TIER, TIERS};

/// The memory profiles `h2 lighting lightmaps --memory` takes.
pub const MEMORIES: [&str; 3] = ["low", "balanced", "high"];
/// The profile the dialog starts on.
pub const DEFAULT_MEMORY: &str = "balanced";
/// What the summary line takes a BSP to cost at standard, seconds.
pub const SECONDS_PER_BSP: f64 = 6.0;
/// The BSPs a map is taken to have until its count is known (only the
/// open level's is read).
pub const ASSUMED_BSPS: usize = 2;
/// The longest `lighting.bake.queue {wait_ms}` holds the call.
pub const MAX_WAIT_MS: u64 = 60_000;

/// Where one map of the queue stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemState {
    Queued,
    Running,
    /// Baked (at least one BSP written).
    Done,
    /// Every BSP was already up to date.
    Kept,
    Failed(String),
    /// Stopped by Cancel, or dropped before it started.
    Cancelled,
}

impl ItemState {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Done => "done",
            Self::Kept => "kept",
            Self::Failed(_) => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn terminal(&self) -> bool {
        !matches!(self, Self::Queued | Self::Running)
    }
}

/// One map of the queue.
#[derive(Clone, Debug)]
pub struct Item {
    pub map: String,
    pub bsps: Bsps,
    pub state: ItemState,
    /// 0 to 100.
    pub percent: u8,
    /// The background job, once started.
    pub job: Option<u64>,
    /// BSPs the log has ended (baked, kept, none or failed).
    pub finished: usize,
    /// Of those, BSPs that were already up to date (or have no lightmap).
    pub kept: usize,
    /// BSPs the map is expected to have: 1 for a picked BSP, else the
    /// count read, else [`ASSUMED_BSPS`].
    pub total: usize,
    pub seconds: f64,
}

/// What the queue is asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub maps: Vec<String>,
    pub bsps: Bsps,
    pub tier: String,
    pub memory: String,
    /// Keep a bundle of the same tier (the verb's `--resume`); off rebakes
    /// every BSP that no bundle of a higher tier stands for.
    pub skip_up_to_date: bool,
}

/// What a job's log said at one look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Obs {
    pub done: bool,
    pub failed: bool,
    /// The job's state: `running`, `success`, `failed`, `stopped`.
    pub state: String,
    pub error: Option<String>,
    pub finished: usize,
    pub kept: usize,
    pub baked: usize,
    pub seconds: f64,
    /// The last `progress P%` line of a paced bake, else 0.
    pub progress: u8,
}

impl Obs {
    pub fn of(s: &BakeStatus, progress: u8) -> Self {
        let ended = |b: &&super::light_bake::BspOutcome| b.state != "running";
        Self {
            done: s.done,
            failed: s.failed,
            state: s.state.clone(),
            error: s.error.clone(),
            finished: s.bsps.iter().filter(ended).count(),
            kept: s.bsps.iter().filter(|b| matches!(b.state.as_str(), "kept" | "none")).count(),
            baked: s.bsps.iter().filter(|b| b.state == "baked").count(),
            seconds: s.seconds,
            progress,
        }
    }
}

/// A running item's percent: the paced bake's own, else the BSPs ended of
/// those expected, never 100 before the job ends.
pub fn item_percent(progress: u8, finished: usize, total: usize) -> u8 {
    let of = total.max(finished + 1);
    ((finished * 100 + usize::from(progress.min(99))) / of).min(99) as u8
}

/// "12 levels, 31 BSPs, about 3 min".
pub fn summary(maps: usize, bsps: usize, seconds: f64) -> String {
    let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let time = duration(seconds);
    format!("{}, {}, about {time}", plural(maps, "level", "levels"), plural(bsps, "BSP", "BSPs"))
}

fn duration(seconds: f64) -> String {
    if seconds < 90.0 { format!("{:.0} s", seconds.max(1.0)) } else { format!("{:.0} min", (seconds / 60.0).ceil()) }
}

/// The maps of a bake, one by one.
#[derive(Clone, Debug, Default)]
pub struct Queue {
    pub items: Vec<Item>,
    pub tier: String,
    pub memory: String,
    pub skip_up_to_date: bool,
    /// Cancel was pressed: nothing more starts.
    stopped: bool,
}

impl Queue {
    /// A queue of `plan`'s maps; `count` is a map's BSP count where known.
    pub fn new(plan: &Plan, count: impl Fn(&str) -> Option<usize>) -> Self {
        let items = plan
            .maps
            .iter()
            .map(|map| Item {
                map: map.clone(),
                bsps: plan.bsps,
                state: ItemState::Queued,
                percent: 0,
                job: None,
                finished: 0,
                kept: 0,
                total: match plan.bsps {
                    Bsps::One(_) => 1,
                    Bsps::All => count(map).unwrap_or(ASSUMED_BSPS).max(1),
                },
                seconds: 0.0,
            })
            .collect();
        Self { items, tier: plan.tier.clone(), memory: plan.memory.clone(), skip_up_to_date: plan.skip_up_to_date, stopped: false }
    }

    /// Whether any map is still to run (queued or running).
    pub fn active(&self) -> bool {
        self.items.iter().any(|i| !i.state.terminal())
    }

    pub fn running(&self) -> Option<usize> {
        self.items.iter().position(|i| i.state == ItemState::Running)
    }

    /// The next map to start: none while one runs or after Cancel.
    pub fn next(&self) -> Option<usize> {
        if self.stopped || self.running().is_some() {
            return None;
        }
        self.items.iter().position(|i| i.state == ItemState::Queued)
    }

    /// Item `i` started as background job `job`.
    pub fn begin(&mut self, i: usize, job: u64) {
        let it = &mut self.items[i];
        it.state = ItemState::Running;
        it.job = Some(job);
    }

    /// Item `i` could not run (or its job was lost); the rest go on.
    pub fn fail(&mut self, i: usize, why: String) {
        let it = &mut self.items[i];
        it.state = ItemState::Failed(why);
        it.percent = 100;
    }

    /// Takes in what item `i`'s job's log says now.
    pub fn observe(&mut self, i: usize, o: &Obs) {
        let stopped = self.stopped;
        let it = &mut self.items[i];
        it.finished = o.finished;
        it.kept = o.kept;
        it.seconds = o.seconds;
        if !o.done {
            it.percent = item_percent(o.progress, o.finished, it.total);
            return;
        }
        // One that was stopped stays at how far it got.
        if o.state == "stopped" || (stopped && o.failed) {
            it.state = ItemState::Cancelled;
            return;
        }
        it.percent = 100;
        it.state = if o.failed {
            ItemState::Failed(o.error.clone().unwrap_or_else(|| "the bake failed (see Jobs)".into()))
        } else if o.finished > 0 && o.baked == 0 {
            ItemState::Kept
        } else {
            ItemState::Done
        };
    }

    /// Cancel: nothing more starts and the maps waiting are dropped. The
    /// running map's job, to stop; its item reads cancelled once the job
    /// ends.
    pub fn cancel(&mut self) -> Option<u64> {
        self.stopped = true;
        for it in self.items.iter_mut().filter(|i| i.state == ItemState::Queued) {
            it.state = ItemState::Cancelled;
        }
        self.running().and_then(|i| self.items[i].job)
    }

    /// Maps dropped by Cancel before they started.
    pub fn dropped(&self) -> usize {
        self.items.iter().filter(|i| i.state == ItemState::Cancelled && i.job.is_none()).count()
    }

    /// The whole queue's progress, 0 to 100, weighted by each map's BSPs. What
    /// was stopped counts for as far as it got.
    pub fn percent(&self) -> u8 {
        let weight: f64 = self.items.iter().map(|i| i.total as f64).sum();
        if weight == 0.0 {
            return 0;
        }
        let done: f64 = self
            .items
            .iter()
            .map(|i| i.total as f64 * if i.state.terminal() && i.state != ItemState::Cancelled { 100.0 } else { f64::from(i.percent) })
            .sum();
        (done / weight).round().clamp(0.0, 100.0) as u8
    }

    /// Seconds the maps still to run take at [`SECONDS_PER_BSP`].
    pub fn estimate_seconds(&self) -> f64 {
        self.items.iter().filter(|i| !i.state.terminal()).map(|i| i.total as f64 * SECONDS_PER_BSP).sum()
    }

    /// Items in each state: queued, running, done, kept, failed, cancelled.
    pub fn counts(&self) -> [usize; 6] {
        let mut n = [0; 6];
        for it in &self.items {
            n[match it.state {
                ItemState::Queued => 0,
                ItemState::Running => 1,
                ItemState::Done => 2,
                ItemState::Kept => 3,
                ItemState::Failed(_) => 4,
                ItemState::Cancelled => 5,
            }] += 1;
        }
        n
    }

    /// The bake item `i` is asked as.
    pub fn ask(&self, i: usize) -> BakeAsk {
        let it = &self.items[i];
        BakeAsk {
            map: it.map.clone(),
            bsps: it.bsps,
            tier: self.tier.clone(),
            pages: Vec::new(),
            background: false,
            memory: Some(self.memory.clone()),
            resume: self.skip_up_to_date,
        }
    }

    /// `idle` (nothing queued yet), `running`, `done`, `cancelled`.
    pub fn state_name(&self) -> &'static str {
        if self.items.is_empty() {
            "idle"
        } else if self.active() {
            "running"
        } else if self.stopped {
            "cancelled"
        } else {
            "done"
        }
    }

    pub fn json(&self) -> Value {
        let c = self.counts();
        json!({
            "state": self.state_name(),
            "active": self.active(),
            "tier": self.tier,
            "memory": self.memory,
            "skip_up_to_date": self.skip_up_to_date,
            "percent": self.percent(),
            "counts": {"queued": c[0], "running": c[1], "done": c[2], "kept": c[3], "failed": c[4], "cancelled": c[5]},
            "estimate_seconds": self.estimate_seconds(),
            "summary": (!self.items.is_empty()).then(|| {
                summary(self.items.len(), self.items.iter().map(|i| i.total).sum(), self.items.iter().map(|i| i.total as f64 * SECONDS_PER_BSP).sum())
            }),
            "items": self.items.iter().map(|it| json!({
                "map": it.map,
                "bsp": match it.bsps { Bsps::One(n) => json!(n), Bsps::All => Value::Null },
                "all": it.bsps == Bsps::All,
                "state": it.state.name(),
                "percent": it.percent,
                "job": it.job,
                "bsps_done": it.finished,
                "bsps_kept": it.kept,
                "bsps_expected": it.total,
                "seconds": (it.seconds * 10.0).round() / 10.0,
                "error": match &it.state { ItemState::Failed(why) => json!(why), _ => Value::Null },
            })).collect::<Vec<_>>(),
        })
    }
}

/// Which maps the dialog bakes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    /// The open level (or the paired game's map).
    #[default]
    Current,
    /// The maps ticked in the list.
    Maps,
    /// Every map `--all` picks.
    All,
}

/// One section of the dialog's map list: a game's group of maps, as the
/// level picker groups them.
#[derive(Clone, Debug)]
pub struct Section {
    pub label: String,
    /// `(file stem, title)`.
    pub maps: Vec<(String, String)>,
}

/// The dialog's own state.
#[derive(Clone, Debug)]
pub struct Dialog {
    /// Area requested by the selected Output step, independent of the next bake.
    pub inspect: Option<(String, Option<u16>, Option<usize>)>,
    pub open: bool,
    /// Show the setup form even though a queue was run (New bake).
    pub setup: bool,
    pub scope: Scope,
    /// Current map: every BSP, else the one in `bsp`.
    pub all_bsps: bool,
    pub bsp: i32,
    /// The ticked maps, by file stem.
    pub picked: BTreeSet<String>,
    pub query: String,
    /// Index into [`TIERS`] and [`MEMORIES`].
    pub tier: usize,
    pub memory: usize,
    pub skip_up_to_date: bool,
    pub note: Option<String>,
    /// BSP counts read so far (the open level's).
    pub counts: BTreeMap<String, usize>,
    counted: Option<String>,
}

impl Default for Dialog {
    fn default() -> Self {
        Self {
            inspect: None,
            open: false,
            setup: false,
            scope: Scope::Current,
            all_bsps: true,
            bsp: 0,
            picked: BTreeSet::new(),
            query: String::new(),
            tier: TIERS.iter().position(|t| *t == DEFAULT_TIER).unwrap_or(1),
            memory: MEMORIES.iter().position(|m| *m == DEFAULT_MEMORY).unwrap_or(1),
            skip_up_to_date: true,
            note: None,
            counts: BTreeMap::new(),
            counted: None,
        }
    }
}

impl Dialog {
    /// What the dialog asks for: `current` is the open map, `all` the maps
    /// `All custom` takes.
    pub fn plan(&self, current: Option<&str>, all: &[String]) -> Result<Plan, String> {
        let (maps, bsps) = match self.scope {
            Scope::Current => {
                let map = current.ok_or("Open a custom level or choose Pick levels.")?;
                let bsps = if self.all_bsps { Bsps::All } else { Bsps::One(self.bsp.clamp(0, i32::from(u16::MAX)) as u16) };
                (vec![map.to_owned()], bsps)
            }
            Scope::Maps => (self.picked.iter().cloned().collect(), Bsps::All),
            Scope::All => (all.to_vec(), Bsps::All),
        };
        if maps.is_empty() {
            return Err(match self.scope {
                Scope::Maps => "Tick at least one level.".into(),
                _ => "Create a custom level with File > New to bake its lighting.".into(),
            });
        }
        Ok(Plan {
            maps,
            bsps,
            tier: TIERS[self.tier.min(TIERS.len() - 1)].to_owned(),
            memory: MEMORIES[self.memory.min(MEMORIES.len() - 1)].to_owned(),
            skip_up_to_date: self.skip_up_to_date,
        })
    }

    /// The dialog's summary line for `plan`.
    pub fn summary_of(&self, plan: &Plan) -> String {
        let bsps: usize = plan
            .maps
            .iter()
            .map(|m| match plan.bsps {
                Bsps::One(_) => 1,
                Bsps::All => self.counts.get(m).copied().unwrap_or(ASSUMED_BSPS),
            })
            .sum();
        let levels = super::frame::plural(plan.maps.len(), "level", "levels");
        let areas = super::frame::plural(bsps, "area", "areas");
        let time = duration(bsps as f64 * SECONDS_PER_BSP);
        format!("{levels}, {areas}, about {time}")
    }
}

impl App {
    /// The maps `All custom` and `maps: "all"` take: every level made in ick under
    /// the data root (`light_bake::gate`).
    pub fn light_queue_all_maps(&self) -> Vec<String> {
        self.light_bake_custom_maps()
    }

    /// The dialog's map list: the levels made in ick among each game's groups of
    /// maps that open, the way the level picker sections them, `query`
    /// (lower case) narrowing.
    pub fn light_queue_sections(&self, query: &str) -> Vec<Section> {
        let custom: BTreeMap<_, _> = self.light_bake_custom_maps().into_iter()
            .map(|m| (m.to_ascii_lowercase(), m)).collect();
        let catalog = self.level_catalog(query);
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for tab in &catalog.tabs {
            for group in &tab.groups {
                let maps: Vec<(String, String)> = group
                    .entries
                    .iter()
                    .filter(|e| matches!(e.what, What::Open(_) | What::Package(_)) && !e.stem.is_empty())
                    .filter_map(|e| {
                        let key = level_packs::lightmap_recipe::level_key(&e.stem).to_ascii_lowercase();
                        let name = custom.get(&key)?;
                        seen.insert(key).then(|| (name.clone(), e.title.clone()))
                    })
                    .collect();
                if !maps.is_empty() {
                    out.push(Section { label: format!("{} \u{b7} {}", tab.label, group.label), maps });
                }
            }
        }
        let maps: Vec<_> = custom.into_iter().filter(|(key, _)| !seen.contains(key) && key.contains(query))
            .map(|(_, m)| (m.clone(), m)).collect();
        if !maps.is_empty() { out.push(Section { label: "Custom levels".into(), maps }); }
        out
    }

    /// Reads the open level's BSP count once, for the dialog's summary.
    pub fn light_queue_count_current(&mut self) {
        let Some(map) = self.light_bake_map(None) else { return };
        if self.light_bake.dialog.counted.as_deref() == Some(map.as_str()) {
            return;
        }
        self.light_bake.dialog.counted = Some(map.clone());
        let n = self.session.source().and_then(|s| s.open().ok()).and_then(|mut open| tags::lighting::bsp_lightmaps(&mut open).ok()).map(|p| p.len());
        if let Some(n) = n.filter(|n| *n > 0) {
            self.light_bake.dialog.counts.insert(map, n);
        }
    }

    /// Starts the queue for `plan`; the number of maps. REFUSED while a
    /// queue or a bake runs, and when any map is not a custom one.
    pub fn light_queue_start(&mut self, mut plan: Plan) -> Result<usize, String> {
        if !TIERS.contains(&plan.tier.as_str()) {
            return Err(format!("tier is draft, standard or final, not {:?}", plan.tier));
        }
        if !MEMORIES.contains(&plan.memory.as_str()) {
            return Err(format!("memory is low, balanced or high, not {:?}", plan.memory));
        }
        let mut seen = BTreeSet::new();
        plan.maps = plan
            .maps
            .iter()
            .map(|m| level_packs::lightmap_recipe::level_key(m))
            .filter(|m| !m.trim().is_empty() && seen.insert(m.to_ascii_lowercase()))
            .collect();
        if plan.maps.is_empty() {
            return Err("no levels to bake".into());
        }
        let kept: Vec<String> = plan.maps.iter().filter_map(|m| self.light_bake_verdict(m).err()).collect();
        if let Some(first) = kept.first() {
            return Err(if kept.len() == 1 { first.clone() } else { format!("{} levels were not made in ick: {first}", kept.len()) });
        }
        self.poll_jobs();
        if self.light_bake.queue.active() {
            return Err("a bake queue is running: cancel it or wait for it".into());
        }
        if self.light_bake_running() {
            return Err("a bake is running: cancel it or wait for it".into());
        }
        let counts = self.light_bake.dialog.counts.clone();
        self.light_bake.queue = Queue::new(&plan, |m| counts.get(m).copied());
        self.light_bake.dialog.setup = false;
        self.light_queue_tick();
        Ok(plan.maps.len())
    }

    /// Reads the running map's job and starts the next one when it ended.
    /// A map that cannot start fails and the queue goes on. Called each
    /// frame and by the queue's API.
    pub fn light_queue_tick(&mut self) {
        if crate::api::tour_state::baking() || !self.light_bake.queue.active() {
            return;
        }
        self.poll_jobs();
        if let Some(i) = self.light_bake.queue.running() {
            let job = self.light_bake.queue.items[i].job.unwrap_or(0);
            match self.light_bake_status(job) {
                Ok(s) => {
                    let obs = Obs::of(&s, self.light_bake_percent(job));
                    self.light_bake.queue.observe(i, &obs);
                }
                Err(why) => self.light_bake.queue.fail(i, why),
            }
            // Each finished map reloads the paired game's lightmaps.
            self.light_bake_settle();
        }
        while let Some(i) = self.light_bake.queue.next() {
            if self.light_bake_running() {
                break;
            }
            let ask = self.light_bake.queue.ask(i);
            match self.light_bake_start(ask) {
                Ok(job) => {
                    self.light_bake.queue.begin(i, job);
                    break;
                }
                Err(why) => self.light_bake.queue.fail(i, why),
            }
        }
    }

    /// Cancel: stops the running job and drops the maps waiting; how many
    /// were dropped.
    pub fn light_queue_cancel(&mut self) -> Result<usize, String> {
        if !self.light_bake.queue.active() {
            return Err("no bake queue is running".into());
        }
        self.light_bake_hold_auto();
        if let Some(job) = self.light_bake.queue.cancel() {
            // A job that ended on its own is read as it ended.
            let _ = self.jobs.stop(job);
        }
        self.light_queue_tick();
        Ok(self.light_bake.queue.dropped())
    }
}

#[cfg(test)]
mod tests;
