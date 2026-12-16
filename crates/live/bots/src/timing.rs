//! What the bots cost per tick, stage by stage: the recorder behind the
//! agent's `bots.timing` (docs/extensions/agent/agent-api-sim.md, "Bot
//! timing").
//!
//! A [`span`] times one stage of one bot's sample (or one nav query, one
//! render frame's roster upkeep) from its creation to its drop. Each stage
//! keeps two histograms: the time of each call, and the sum of its calls
//! within one simulation tick. A stage's tick is the tick its span was
//! opened for ([`span_at`]); a nested [`span`] takes the tick of the
//! innermost [`span_at`] on its thread. Spans are inclusive: a nested
//! stage's time is in its parent's too.
//!
//! Spans record from any thread (the thinks run on workers, §5.5). The
//! histograms sit behind one lock, taken once per finished span. With
//! [`set_enabled`] off a span reads one relaxed atomic and nothing else.
//!
//! Allocations are counted with the global allocator's per-thread count
//! (`timeline::allocs`); a binary without a counting allocator (a test)
//! reports none.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use timeline::host_clock::Instant;

/// A stage of the bots' per-tick work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Stage {
    /// Every nanosecond the game thread spends sampling phantom pads: the
    /// read, think and conclude that run on it and the waits for workers
    /// (`think::GameThreadTimer`). One call per gather that samples.
    GameThread,
    /// The phantom gather hook for one slot (`Phantoms::slot_action`),
    /// whole: seat checks, the sample, the private action build.
    Gather,
    /// The retail action build for one slot in its private executor.
    Build,
    /// One bot's read phase (`PadSource::observe`), game thread.
    Read,
    /// Its guest perception read (`guest::perception_into`).
    ReadGuest,
    /// The shared object-table walk (`arms::ground_for`), once per tick.
    ReadGround,
    /// Firefight's or a campaign's actors joining the enemies.
    ReadActors,
    /// Vehicles in sight and the shots heard.
    ReadVehicles,
    /// The sight filter: rays against the BSP (`perceive::observe_for_brain`).
    ReadSight,
    /// The radio: the board advanced, pruned and heard (`Brain::listen`).
    ReadRadio,
    /// One bot's think (`PadSource::think`), any thread.
    Think,
    /// The mind's step (`Mind::step_observed`, or an order's navigation).
    ThinkMind,
    /// The target and goal choice (`Mind::decide`).
    ThinkDecide,
    /// The weapon plan (`arms::plan_with_personality`).
    ThinkArms,
    /// Vehicles: riding, and the plan to mount one.
    ThinkVehicle,
    /// The activity choice and its movement (`Mind::choose_activity`).
    ThinkActivity,
    /// The rest of the mind's step: where to look and walk, the fight's
    /// trigger, aim and grenades, the pad's buttons.
    ThinkAct,
    /// The human-input controller turning intent into a pad.
    ThinkController,
    /// One foot path query (`nav::Nav::route` and its kin), any caller.
    NavQuery,
    /// One bot's conclude (`PadSource::conclude`): its radio calls.
    Conclude,
    /// The render frame's roster upkeep (`Phantoms::tick`); its tick is
    /// the frame.
    Maintenance,
}

impl Stage {
    pub const ALL: [Stage; 21] = [
        Stage::GameThread,
        Stage::Gather,
        Stage::Build,
        Stage::Read,
        Stage::ReadGuest,
        Stage::ReadGround,
        Stage::ReadActors,
        Stage::ReadVehicles,
        Stage::ReadSight,
        Stage::ReadRadio,
        Stage::Think,
        Stage::ThinkMind,
        Stage::ThinkDecide,
        Stage::ThinkArms,
        Stage::ThinkVehicle,
        Stage::ThinkActivity,
        Stage::ThinkAct,
        Stage::ThinkController,
        Stage::NavQuery,
        Stage::Conclude,
        Stage::Maintenance,
    ];

    /// The name `bots.timing` gives it.
    pub fn name(self) -> &'static str {
        match self {
            Stage::GameThread => "game_thread",
            Stage::Gather => "gather",
            Stage::Build => "build",
            Stage::Read => "read",
            Stage::ReadGuest => "read.guest",
            Stage::ReadGround => "read.ground",
            Stage::ReadActors => "read.actors",
            Stage::ReadVehicles => "read.vehicles",
            Stage::ReadSight => "read.sight",
            Stage::ReadRadio => "read.radio",
            Stage::Think => "think",
            Stage::ThinkMind => "think.mind",
            Stage::ThinkDecide => "think.decide",
            Stage::ThinkArms => "think.arms",
            Stage::ThinkVehicle => "think.vehicle",
            Stage::ThinkActivity => "think.activity",
            Stage::ThinkAct => "think.act",
            Stage::ThinkController => "think.controller",
            Stage::NavQuery => "nav.query",
            Stage::Conclude => "conclude",
            Stage::Maintenance => "maintenance",
        }
    }

    pub fn from_name(name: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|s| s.name() == name)
    }
}

const STAGES: usize = Stage::ALL.len();
/// Sub-buckets per power of two: about 4% between bucket edges.
const SUB: usize = 16;
/// Powers of two of nanoseconds covered: up to about 18 minutes.
const OCTAVES: usize = 40;
const BUCKETS: usize = SUB * OCTAVES;

fn bucket(ns: u64) -> usize {
    if ns < SUB as u64 {
        return ns as usize;
    }
    let octave = 63 - ns.leading_zeros() as usize; // >= 4
    let sub = ((ns >> (octave - 4)) & (SUB as u64 - 1)) as usize;
    ((octave - 3) * SUB + sub).min(BUCKETS - 1)
}

/// The smallest time in a bucket.
fn bucket_floor(i: usize) -> u64 {
    if i < SUB {
        return i as u64;
    }
    let octave = i / SUB + 3;
    let sub = (i % SUB) as u64;
    (SUB as u64 + sub) << (octave - 4)
}

/// A bucket's middle, as a quantile reads it.
fn bucket_mid(i: usize) -> u64 {
    let lo = bucket_floor(i);
    let hi = if i + 1 < BUCKETS {
        bucket_floor(i + 1)
    } else {
        lo
    };
    lo + (hi.saturating_sub(lo)) / 2
}

#[derive(Clone)]
struct Histogram {
    counts: [u32; BUCKETS],
    n: u64,
    sum: u64,
    max: u64,
}

impl Histogram {
    const fn new() -> Self {
        Histogram {
            counts: [0; BUCKETS],
            n: 0,
            sum: 0,
            max: 0,
        }
    }

    fn add(&mut self, ns: u64) {
        let b = &mut self.counts[bucket(ns)];
        *b = b.saturating_add(1);
        self.n += 1;
        self.sum = self.sum.saturating_add(ns);
        self.max = self.max.max(ns);
    }

    /// The `q` quantile in nanoseconds, to a bucket's width.
    fn quantile(&self, q: f64) -> u64 {
        if self.n == 0 {
            return 0;
        }
        let rank = ((q * self.n as f64).ceil() as u64).clamp(1, self.n);
        let mut seen = 0u64;
        for (i, &c) in self.counts.iter().enumerate() {
            seen += u64::from(c);
            if seen >= rank {
                return bucket_mid(i).min(self.max);
            }
        }
        self.max
    }

    fn summary(&self) -> Summary {
        let us = |ns: u64| ns as f64 / 1000.0;
        Summary {
            n: self.n,
            mean_us: if self.n == 0 {
                0.0
            } else {
                us(self.sum) / self.n as f64
            },
            p50_us: us(self.quantile(0.50)),
            p95_us: us(self.quantile(0.95)),
            p99_us: us(self.quantile(0.99)),
            max_us: us(self.max),
            total_ms: self.sum as f64 / 1e6,
        }
    }
}

#[derive(Clone)]
struct Row {
    calls: Histogram,
    ticks: Histogram,
    /// The tick being summed and its calls so far.
    open: Option<(u64, u64)>,
    open_ns: u64,
    allocations: u64,
    /// Calls whose allocations were counted.
    counted: u64,
    max_calls_in_tick: u64,
}

impl Row {
    const fn new() -> Self {
        Row {
            calls: Histogram::new(),
            ticks: Histogram::new(),
            open: None,
            open_ns: 0,
            allocations: 0,
            counted: 0,
            max_calls_in_tick: 0,
        }
    }

    fn close_tick(&mut self) {
        if let Some((_, calls)) = self.open.take() {
            self.ticks.add(self.open_ns);
            self.max_calls_in_tick = self.max_calls_in_tick.max(calls);
            self.open_ns = 0;
        }
    }

    fn add(&mut self, tick: u64, ns: u64, allocations: Option<u64>) {
        self.calls.add(ns);
        if let Some(a) = allocations {
            self.allocations += a;
            self.counted += 1;
        }
        match &mut self.open {
            Some((t, calls)) if *t == tick => {
                *calls += 1;
                self.open_ns = self.open_ns.saturating_add(ns);
            }
            // A late call for an older tick (a pipelined think finishing
            // after the next tick's first read) joins the tick open now.
            Some((t, calls)) if tick < *t => {
                *calls += 1;
                self.open_ns = self.open_ns.saturating_add(ns);
            }
            _ => {
                self.close_tick();
                self.open = Some((tick, 1));
                self.open_ns = ns;
            }
        }
    }
}

struct Table {
    rows: [Row; STAGES],
    since: Option<Instant>,
}

static TABLE: Mutex<Table> = Mutex::new(Table {
    rows: [const { Row::new() }; STAGES],
    since: None,
});

static ENABLED: AtomicBool = AtomicBool::new(true);

thread_local! {
    /// The tick of the innermost open [`span_at`] on this thread.
    static TICK: Cell<Option<u64>> = const { Cell::new(None) };
}

fn table() -> std::sync::MutexGuard<'static, Table> {
    TABLE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Switches recording on or off. On by default.
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Times one stage from now to its drop.
#[must_use]
pub struct Span {
    open: Option<Open>,
}

struct Open {
    stage: Stage,
    tick: u64,
    outer_tick: Option<u64>,
    start: Instant,
    allocations: u64,
}

/// A span for `stage` at `tick`; nested spans on this thread take the tick.
pub fn span_at(stage: Stage, tick: u64) -> Span {
    if !enabled() {
        return Span { open: None };
    }
    let outer_tick = TICK.with(|t| t.replace(Some(tick)));
    Span {
        open: Some(Open {
            stage,
            tick,
            outer_tick,
            start: Instant::now(),
            allocations: timeline::allocs::thread(),
        }),
    }
}

/// A span for `stage` at the tick of the innermost [`span_at`] on this
/// thread; none outside one (a nav query of the nav worker's build is no
/// bot's).
pub fn span(stage: Stage) -> Span {
    match TICK.with(Cell::get) {
        Some(tick) => span_at(stage, tick),
        None => Span { open: None },
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        let Some(o) = self.open.take() else {
            return;
        };
        let ns = u64::try_from(o.start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        let allocations = timeline::allocs::counting()
            .then(|| timeline::allocs::thread().wrapping_sub(o.allocations));
        TICK.with(|t| t.set(o.outer_tick));
        record(o.stage, o.tick, ns, allocations);
    }
}

/// Adds one call of `stage` at `tick` from `start` to now, allocations
/// not counted: for a stage that can suspend across an await.
pub fn record_since(stage: Stage, tick: u32, start: Instant) {
    if enabled() {
        let ns = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        record(stage, u64::from(tick), ns, None);
    }
}

/// Adds one call of `stage` at `tick` that took `ns`.
pub fn record(stage: Stage, tick: u64, ns: u64, allocations: Option<u64>) {
    let mut t = table();
    t.since.get_or_insert_with(Instant::now);
    t.rows[stage as usize].add(tick, ns, allocations);
}

/// One histogram's numbers, in microseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
pub struct Summary {
    pub n: u64,
    pub mean_us: f64,
    pub p50_us: f64,
    pub p95_us: f64,
    pub p99_us: f64,
    pub max_us: f64,
    pub total_ms: f64,
}

/// One stage's numbers since the last reset.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct StageView {
    pub stage: &'static str,
    /// Each call: one bot's stage for read, think and conclude rows, one
    /// query for `nav.query`, one gather for `gather` and `game_thread`.
    pub per_call: Summary,
    /// The calls of one tick summed; the tick still open is left out.
    pub per_tick: Summary,
    /// Mean and most calls in one tick.
    pub calls_per_tick: f64,
    pub max_calls_in_tick: u64,
    /// Mean heap allocations per call, when the allocator counts them.
    pub allocations_per_call: Option<f64>,
}

/// Every stage that has a call, in [`Stage::ALL`]'s order.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct View {
    pub enabled: bool,
    /// Wall seconds since the first call after the last reset.
    pub seconds: f64,
    pub stages: Vec<StageView>,
}

/// The numbers since the last reset; `reset` starts a new window after
/// reading.
pub fn view(reset: bool) -> View {
    let mut t = table();
    let seconds = t.since.map_or(0.0, |s| s.elapsed().as_secs_f64());
    let stages = Stage::ALL
        .into_iter()
        .zip(t.rows.iter())
        .filter(|(_, r)| r.calls.n > 0)
        .map(|(stage, r)| StageView {
            stage: stage.name(),
            per_call: r.calls.summary(),
            per_tick: r.ticks.summary(),
            calls_per_tick: if r.ticks.n == 0 {
                0.0
            } else {
                // Calls of closed ticks over closed ticks.
                let open = r.open.map_or(0, |(_, c)| c);
                (r.calls.n - open) as f64 / r.ticks.n as f64
            },
            max_calls_in_tick: r.max_calls_in_tick.max(r.open.map_or(0, |(_, c)| c)),
            allocations_per_call: (r.counted > 0).then(|| r.allocations as f64 / r.counted as f64),
        })
        .collect();
    if reset {
        for r in &mut t.rows {
            *r = Row::new();
        }
        t.since = None;
    }
    View {
        enabled: enabled(),
        seconds,
        stages,
    }
}

#[cfg(test)]
mod tests;
