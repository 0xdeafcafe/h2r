//! GPU time per frame-graph stage and per pass (docs/extensions/agent/agent-api-render.md,
//! "GPU time per stage"; docs/engine/native-render/post/graphics-options.md, "Slices" 2).
//!
//! Timing is armed ([`arm`], `profile.gpu`): while it is off a walk takes
//! no query slot, opens no scope and every [`pass_stamps`] is one relaxed
//! atomic load that answers "none".
//!
//! Armed, a [`StageTimer`] owns a ring of [`RING`] query sets, made on the
//! first armed walk. A walk takes one slot ([`StageTimer::begin`]). Each
//! piece of work it times opens a scope ([`ActiveFrame::open`]) under a
//! [`StageKey`]; every render or compute pass begun on that thread inside
//! the scope asks [`pass_stamps`] for its pass's first and last timestamp.
//! A stage's time is its first pass's start to its last pass's end; where
//! the adapter has `TIMESTAMP_QUERY_INSIDE_ENCODERS` a stage that encodes
//! its own passes is bounded by timestamps between commands as well.
//! The walk resolves the slot on its last encoder ([`ActiveFrame::resolve`])
//! and, once submitted, maps the readback buffer without waiting
//! ([`ActiveFrame::submitted`]). A later walk collects the slots whose map
//! has completed: the newest becomes [`StageTimer::latest`] and every one
//! goes to the process's history ([`drain`]), [`HISTORY`] frames deep, so a
//! frame is read a few frames after it was drawn and never stalls on it.
//! When every slot is still in flight the frame goes untimed and `skipped`
//! counts it.
//!
//! Where the adapter lacks `TIMESTAMP_QUERY` the timer says so by name
//! ([`Timing::NoTimestamps`]); a stage that cannot be timed carries its
//! reason, never a zero.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Query sets in the ring: a frame is read at most this many frames late.
pub const RING: usize = 8;
/// Passes timed in one frame (two queries each); later ones say so instead.
pub const MAX_PASSES: u32 = 1024;
/// Timed frames the process keeps for [`drain`]: about 2 s at 120 fps.
pub const HISTORY: usize = 256;

/// The timestamp features of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Support {
    /// `TIMESTAMP_QUERY`: a render or compute pass writes its first and
    /// last timestamp.
    pub in_passes_bounds: bool,
    /// `TIMESTAMP_QUERY_INSIDE_ENCODERS`: a timestamp between commands,
    /// which also times work outside passes (copies).
    pub in_encoders: bool,
}

impl Support {
    pub fn from_features(f: wgpu::Features) -> Self {
        Self {
            in_passes_bounds: f.contains(wgpu::Features::TIMESTAMP_QUERY),
            in_encoders: f.contains(wgpu::Features::TIMESTAMP_QUERY)
                && f.contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS),
        }
    }

    /// The features [`GfxContext`](crate::GfxContext) asks the adapter for.
    pub fn wanted_features() -> wgpu::Features {
        wgpu::Features::TIMESTAMP_QUERY
            | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
            | wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES
    }
}

/// A timed piece of a frame: the graph's view and slot, the stage's name,
/// and whether it drew under a mirrored view (a water reflection). Work of
/// the frame itself (its clear, copies, edge anti-aliasing, the present)
/// is in slot [`StageKey::FRAME`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StageKey {
    pub stage: &'static str,
    pub view: u8,
    pub slot: &'static str,
    pub mirrored: bool,
}

impl StageKey {
    /// The slot name of work that belongs to the frame, not a view.
    pub const FRAME: &'static str = "frame";

    /// The frame's own work named `stage` (`clear`, `copy`, `smaa`, `present`).
    pub const fn frame(stage: &'static str) -> Self {
        Self { stage, view: 0, slot: Self::FRAME, mirrored: false }
    }
}

/// Which walk a frame came from: the display's, or another (a stereo
/// frame's first eye, a draw hosted by Studio), kept apart from the
/// display's numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Display,
    Private,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Self::Display => "display",
            Self::Private => "private",
        }
    }
}

/// The pair of query indices a pass writes its first and last timestamp to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pair {
    pub begin: u32,
    pub end: u32,
}

/// Hands out each pass's pair of query indices, in order, up to a capacity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryRanges {
    capacity: u32,
    used: u32,
}

impl QueryRanges {
    /// Room for `pairs` pairs (`2 * pairs` queries).
    pub fn new(pairs: u32) -> Self {
        Self { capacity: pairs, used: 0 }
    }

    /// The next pair, or `None` when the capacity is used.
    pub fn take(&mut self) -> Option<Pair> {
        if self.used >= self.capacity {
            return None;
        }
        let begin = self.used * 2;
        self.used += 1;
        Some(Pair { begin, end: begin + 1 })
    }

    /// Pairs given so far.
    pub fn stages(&self) -> u32 {
        self.used
    }

    /// The queries written so far: what the frame resolves.
    pub fn queries(&self) -> Range<u32> {
        0..self.used * 2
    }

    /// Queries the whole set holds.
    pub fn capacity_queries(&self) -> u32 {
        self.capacity * 2
    }
}

/// Ticks between two timestamps as nanoseconds, or `None` when the end is
/// before the start (a counter that wrapped or a timestamp never written).
pub fn nanos(begin: u64, end: u64, period_ns: f32) -> Option<u64> {
    let ticks = end.checked_sub(begin)?;
    Some((ticks as f64 * f64::from(period_ns)).round() as u64)
}

/// A timestamp the GPU wrote: not the zero of a slot never written nor a
/// counter error (all ones).
fn written(t: u64) -> bool {
    t != 0 && t != u64::MAX
}

/// One pass of a stage: its label, its start after the frame's first
/// timestamp, its length, and its own time (see [`StageTime::own_ns`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassTime {
    pub label: &'static str,
    pub start_ns: u64,
    pub nanos: u64,
    /// The part of it after every pass begun before it had ended.
    pub own_ns: u64,
}

/// One stage's measured time, or why it has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageTime {
    pub key: StageKey,
    /// First GPU work to last: overlapping stages can sum to more than the frame.
    pub nanos: Result<u64, String>,
    /// When it began, after the frame's first timestamp.
    pub start_ns: Option<u64>,
    /// Its passes that wrote both timestamps, in the order they were begun.
    pub passes: Vec<PassTime>,
    /// What it adds to the frame: each of its passes from the later of its
    /// start and the end of every pass begun before it, to its end. A tile
    /// GPU samples a pass's start when its vertex work begins, which can be
    /// long before the passes ahead of it finish, so `nanos` overlaps them;
    /// the frame's own times do not overlap and sum to at most its span.
    pub own_ns: Option<u64>,
}

/// One frame's stage times, read `late` frames after the frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageTimes {
    /// The timed frame's number: its walk's count since the timer began.
    pub frame: u64,
    /// Walks begun since it.
    pub late: u64,
    pub source: Source,
    /// The frame's first timestamp to its last: its GPU time, gaps included.
    pub span_ns: Option<u64>,
    pub stages: Vec<StageTime>,
}

impl StageTimes {
    /// Sum of the stages that were measured.
    pub fn total_nanos(&self) -> u64 {
        self.stages.iter().filter_map(|s| s.nanos.as_ref().ok()).sum()
    }

    /// Sum of the stages' own times: the part of the span some stamped
    /// pass accounts for.
    pub fn own_nanos(&self) -> u64 {
        self.stages.iter().filter_map(|s| s.own_ns).sum()
    }

    /// The span's time some measured stage covers (the union of their
    /// intervals); the rest is work no pass stamped, or the GPU waiting.
    pub fn covered_nanos(&self) -> u64 {
        let mut spans: Vec<(u64, u64)> = self
            .stages
            .iter()
            .filter_map(|s| Some((s.start_ns?, s.start_ns? + *s.nanos.as_ref().ok()?)))
            .collect();
        spans.sort_unstable();
        let (mut covered, mut open): (u64, Option<(u64, u64)>) = (0, None);
        for (b, e) in spans {
            open = match open {
                Some((ob, oe)) if b <= oe => Some((ob, oe.max(e))),
                Some((ob, oe)) => {
                    covered += oe - ob;
                    Some((b, e))
                }
                None => Some((b, e)),
            };
        }
        covered + open.map_or(0, |(b, e)| e - b)
    }
}

/// What the timer has to say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Timing {
    /// The adapter cannot timestamp; the reason names the feature.
    NoTimestamps(String),
    /// Timing is off until something arms it ([`arm`]).
    Unarmed,
    /// No timed frame has been read back yet.
    Pending,
    Measured(StageTimes),
}

// ---- the process's arming and history ----

/// The adapter the timers run on, for `profile.gpu`.
#[derive(Clone, Debug, PartialEq)]
pub struct Adapter {
    pub name: String,
    pub backend: String,
    pub support: Support,
    /// Nanoseconds per timestamp tick.
    pub period_ns: f32,
}

/// What [`drain`] hands over.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drained {
    pub frames: Vec<StageTimes>,
    /// Timed frames the history dropped before a drain took them.
    pub dropped: u64,
    /// Armed walks that went untimed because every slot was in flight.
    pub skipped: u64,
}

struct Profile {
    /// Bumped by each [`arm`]: a frame from an earlier arming is dropped.
    epoch: u64,
    history: VecDeque<StageTimes>,
    dropped: u64,
    skipped: u64,
    adapter: Option<Adapter>,
}

static ARMED: AtomicBool = AtomicBool::new(false);
static EPOCH: AtomicU64 = AtomicU64::new(0);
static PROFILE: Mutex<Profile> =
    Mutex::new(Profile { epoch: 0, history: VecDeque::new(), dropped: 0, skipped: 0, adapter: None });

fn profile() -> MutexGuard<'static, Profile> {
    PROFILE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts timing every walk, with an empty history.
pub fn arm() {
    let mut p = profile();
    p.epoch += 1;
    p.history.clear();
    p.dropped = 0;
    p.skipped = 0;
    EPOCH.store(p.epoch, Ordering::Release);
    ARMED.store(true, Ordering::Release);
}

/// Stops timing; frames still in flight are dropped.
pub fn disarm() {
    let mut p = profile();
    p.epoch += 1;
    p.history.clear();
    EPOCH.store(p.epoch, Ordering::Release);
    ARMED.store(false, Ordering::Release);
}

pub fn armed() -> bool {
    ARMED.load(Ordering::Relaxed)
}

/// The timed frames read back since the last drain, oldest first.
pub fn drain() -> Drained {
    let mut p = profile();
    let d = Drained { frames: p.history.drain(..).collect(), dropped: p.dropped, skipped: p.skipped };
    p.dropped = 0;
    p.skipped = 0;
    d
}

/// The newest timer's adapter, or `None` before any renderer.
pub fn adapter() -> Option<Adapter> {
    profile().adapter.clone()
}

fn keep(frame: StageTimes, epoch: u64) {
    let mut p = profile();
    if p.epoch != epoch || !armed() {
        return;
    }
    if p.history.len() == HISTORY {
        p.history.pop_front();
        p.dropped += 1;
    }
    p.history.push_back(frame);
}

// ---- the timer ----

const WAITING: u8 = 0;
const MAPPED: u8 = 1;
const MAP_FAILED: u8 = 2;

enum State {
    Free,
    /// The walk is recording into it.
    Recording,
    /// Submitted; the readback map completes when `ready` is [`MAPPED`] (or
    /// [`MAP_FAILED`]).
    InFlight { ready: Arc<AtomicU8>, frame: u64 },
}

/// A stage of the frame being recorded.
struct StageRec {
    key: StageKey,
    /// Why it has no time, decided when it was recorded.
    error: Option<String>,
    /// Timestamps between commands around it (`TIMESTAMP_QUERY_INSIDE_ENCODERS`).
    outer: Option<Pair>,
    passes: Vec<(&'static str, Pair)>,
}

struct Slot {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    stages: Vec<StageRec>,
    ranges: QueryRanges,
    source: Source,
    epoch: u64,
    state: State,
}

struct Inner {
    slots: Vec<Slot>,
    next: usize,
    /// Walks begun.
    frames: u64,
    skipped: u64,
    latest: Option<StageTimes>,
}

struct Shared {
    support: Support,
    period_ns: f32,
    inner: Mutex<Inner>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The ring of query sets of one device.
pub struct StageTimer {
    shared: Arc<Shared>,
}

/// A walk's slot in the ring.
pub struct ActiveFrame {
    shared: Arc<Shared>,
    slot: usize,
    frame: u64,
}

/// Where an encoder writes a stage's first and last timestamp between
/// commands.
pub struct StageQueries {
    pub set: wgpu::QuerySet,
    pub pair: Pair,
}

impl StageTimer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let support = Support::from_features(device.features());
        Self {
            shared: Arc::new(Shared {
                support,
                period_ns: if support.in_passes_bounds { queue.get_timestamp_period() } else { 0.0 },
                inner: Mutex::new(Inner { slots: Vec::new(), next: 0, frames: 0, skipped: 0, latest: None }),
            }),
        }
    }

    /// Names this timer's adapter for `profile.gpu` ([`adapter`]).
    pub fn set_adapter(&self, info: &wgpu::AdapterInfo) {
        profile().adapter = Some(Adapter {
            name: info.name.clone(),
            backend: format!("{:?}", info.backend),
            support: self.shared.support,
            period_ns: self.shared.period_ns,
        });
    }

    pub fn support(&self) -> Support {
        self.shared.support
    }

    /// Takes the ring's next slot for a walk from `source`, after
    /// collecting the slots whose readback has completed. `None` when
    /// timing is not armed, the adapter has no timestamps or every slot is
    /// still in flight (counted in [`skipped`](Self::skipped)).
    pub fn begin(&self, device: &wgpu::Device, source: Source) -> Option<ActiveFrame> {
        if !armed() || !self.shared.support.in_passes_bounds {
            return None;
        }
        let epoch = EPOCH.load(Ordering::Acquire);
        let _ = device.poll(wgpu::PollType::Poll);
        let mut g = self.shared.lock();
        g.frames += 1;
        self.collect(&mut g);
        if g.slots.is_empty() {
            g.slots = (0..RING).map(|i| new_slot(device, i)).collect();
        }
        let frame = g.frames;
        let n = g.slots.len();
        let Some(slot) = (0..n).map(|i| (g.next + i) % n).find(|&i| matches!(g.slots[i].state, State::Free)) else {
            g.skipped += 1;
            profile().skipped += 1;
            return None;
        };
        g.next = (slot + 1) % n;
        let s = &mut g.slots[slot];
        s.state = State::Recording;
        s.stages.clear();
        s.ranges = QueryRanges::new(MAX_PASSES);
        s.source = source;
        s.epoch = epoch;
        Some(ActiveFrame { shared: Arc::clone(&self.shared), slot, frame })
    }

    /// Reads every in-flight slot whose map has completed; the newest
    /// frame read becomes `latest`, and each goes to the history.
    fn collect(&self, g: &mut Inner) {
        for i in 0..g.slots.len() {
            let State::InFlight { ready, frame } = &g.slots[i].state else { continue };
            let done = ready.load(Ordering::Acquire);
            if done == WAITING {
                continue;
            }
            let frame = *frame;
            let s = &mut g.slots[i];
            if done == MAP_FAILED {
                s.state = State::Free;
                continue;
            }
            let bytes = u64::from(s.ranges.queries().end) * 8;
            let times = {
                let view = match s.read.slice(..bytes).get_mapped_range() {
                    Ok(view) => view,
                    Err(e) => {
                        drop(e);
                        s.read.unmap();
                        s.state = State::Free;
                        continue;
                    }
                };
                let ticks: &[u64] = bytemuck::cast_slice(&view);
                read_frame(&s.stages, ticks, self.shared.period_ns, frame, s.source)
            };
            let epoch = s.epoch;
            s.read.unmap();
            s.state = State::Free;
            keep(times.clone(), epoch);
            if g.latest.as_ref().is_none_or(|l| l.frame < frame) {
                g.latest = Some(times);
            }
        }
    }

    /// The newest timed frame, or why there is none.
    pub fn latest(&self) -> Timing {
        if !self.shared.support.in_passes_bounds {
            return Timing::NoTimestamps("the adapter lacks TIMESTAMP_QUERY".into());
        }
        let g = self.shared.lock();
        match &g.latest {
            None if !armed() => Timing::Unarmed,
            None => Timing::Pending,
            Some(t) => Timing::Measured(StageTimes { late: g.frames - t.frame, ..t.clone() }),
        }
    }

    /// Armed walks that went untimed because every slot was in flight.
    pub fn skipped(&self) -> u64 {
        self.shared.lock().skipped
    }
}

/// Why a stage whose passes were all stamped has no time.
const NO_STAMPS: &str = "its passes wrote no timestamps: on Metal a render pass is sampled where its \
    vertex and fragment stages begin and end, and a pass with no draws (a clear) runs neither";

/// One frame's times from its slot's records and resolved ticks.
fn read_frame(stages: &[StageRec], ticks: &[u64], period_ns: f32, frame: u64, source: Source) -> StageTimes {
    let at = |p: Pair| {
        let (b, e) = (ticks[p.begin as usize], ticks[p.end as usize]);
        (written(b) && written(e) && e >= b).then_some((b, e))
    };
    let mut origin = u64::MAX;
    let mut last = 0u64;
    for s in stages {
        for (b, e) in s.outer.into_iter().chain(s.passes.iter().map(|(_, p)| *p)).filter_map(at) {
            origin = origin.min(b);
            last = last.max(e);
        }
    }
    let ns = |ticks: u64| (ticks as f64 * f64::from(period_ns)).round() as u64;
    // Own times: every stamped interval in the order its pair was handed
    // out (the order its pass was encoded, so the order the queue runs it),
    // each counted from the later of its start and the latest end before it.
    // A stage with passes sweeps them; one with only encoder stamps, those.
    let mut order: Vec<(u32, usize, Option<usize>)> = Vec::new();
    for (i, s) in stages.iter().enumerate() {
        let mut any = false;
        for (j, (_, p)) in s.passes.iter().enumerate() {
            if at(*p).is_some() {
                order.push((p.begin, i, Some(j)));
                any = true;
            }
        }
        if let (false, Some(p)) = (any, s.outer.filter(|p| at(*p).is_some())) {
            order.push((p.begin, i, None));
        }
    }
    order.sort_unstable();
    let mut own_pass = vec![Vec::<u64>::new(); stages.len()];
    let mut own_stage = vec![None::<u64>; stages.len()];
    for (i, s) in stages.iter().enumerate() {
        own_pass[i] = vec![0; s.passes.len()];
    }
    let mut done = 0u64;
    for (_, i, j) in order {
        let p = j.map_or_else(|| stages[i].outer.expect("pushed with its outer pair"), |j| stages[i].passes[j].1);
        let (b, e) = at(p).expect("pushed only when written");
        let own = ns(e.saturating_sub(b.max(done)));
        done = done.max(e);
        if let Some(j) = j {
            own_pass[i][j] = own;
        }
        *own_stage[i].get_or_insert(0) += own;
    }
    let stages = stages
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let passes: Vec<PassTime> = s
                .passes
                .iter()
                .enumerate()
                .filter_map(|(j, (label, p))| {
                    at(*p).map(|(b, e)| PassTime { label, start_ns: ns(b - origin), nanos: ns(e - b), own_ns: own_pass[i][j] })
                })
                .collect();
            let bounds = s.outer.and_then(at).or_else(|| {
                let b = s.passes.iter().filter_map(|(_, p)| at(*p)).map(|(b, _)| b).min()?;
                let e = s.passes.iter().filter_map(|(_, p)| at(*p)).map(|(_, e)| e).max()?;
                Some((b, e))
            });
            let (nanos, start_ns) = match (&s.error, bounds) {
                (Some(why), _) => (Err(why.clone()), None),
                (None, Some((b, e))) => (Ok(ns(e - b)), Some(ns(b - origin))),
                (None, None) => (Err(NO_STAMPS.to_owned()), None),
            };
            let own_ns = nanos.is_ok().then_some(own_stage[i]).flatten();
            StageTime { key: s.key, nanos, start_ns, passes, own_ns }
        })
        .collect();
    StageTimes { frame, late: 0, source, span_ns: (origin <= last).then(|| ns(last - origin)), stages }
}

fn new_slot(device: &wgpu::Device, i: usize) -> Slot {
    let queries = MAX_PASSES * 2;
    let bytes = u64::from(queries) * 8;
    Slot {
        set: device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some(&format!("stage timestamps {i}")),
            ty: wgpu::QueryType::Timestamp,
            count: queries,
        }),
        resolve: device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("stage timestamps resolve"),
            size: bytes,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        }),
        read: device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("stage timestamps read"),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        }),
        stages: Vec::new(),
        ranges: QueryRanges::new(MAX_PASSES),
        source: Source::Display,
        epoch: 0,
        state: State::Free,
    }
}

// ---- scopes and pass stamps ----

struct Open {
    shared: Arc<Shared>,
    slot: usize,
    stage: usize,
}

thread_local! {
    static SCOPE: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// A stage being recorded: every pass begun on this thread until it is
/// closed (or dropped) takes its stamps from it ([`pass_stamps`]).
pub struct StageScope {
    shared: Arc<Shared>,
    slot: usize,
    stage: usize,
    /// The scope it replaced, put back when it ends.
    outer: Option<Open>,
}

impl ActiveFrame {
    /// Opens `key`'s stage: passes begun on this thread take its stamps
    /// until the scope ends.
    pub fn open(&self, key: StageKey) -> StageScope {
        let stage = {
            let mut g = self.shared.lock();
            let s = &mut g.slots[self.slot];
            s.stages.push(StageRec { key, error: None, outer: None, passes: Vec::new() });
            s.stages.len() - 1
        };
        let outer = SCOPE.with(|c| {
            c.borrow_mut().replace(Open { shared: Arc::clone(&self.shared), slot: self.slot, stage })
        });
        StageScope { shared: Arc::clone(&self.shared), slot: self.slot, stage, outer }
    }

    /// Notes `key`'s work, which no timestamp can bound, and why.
    pub fn untimed(&self, key: StageKey, why: impl Into<String>) {
        let mut g = self.shared.lock();
        g.slots[self.slot].stages.push(StageRec { key, error: Some(why.into()), outer: None, passes: Vec::new() });
    }

    /// The adapter writes timestamps between commands.
    pub fn in_encoders(&self) -> bool {
        self.shared.support.in_encoders
    }

    /// Resolves the frame's queries into the slot's readback buffer on
    /// `encoder`, the last one the walk submits. Returns `false` when
    /// nothing was recorded (the slot is freed).
    pub fn resolve(&self, encoder: &mut wgpu::CommandEncoder) -> bool {
        let mut g = self.shared.lock();
        let s = &mut g.slots[self.slot];
        let range = s.ranges.queries();
        if range.is_empty() && s.stages.is_empty() {
            s.state = State::Free;
            return false;
        }
        if !range.is_empty() {
            let bytes = u64::from(range.end) * 8;
            encoder.resolve_query_set(&s.set, range, &s.resolve, 0);
            encoder.copy_buffer_to_buffer(&s.resolve, 0, &s.read, 0, bytes);
        }
        true
    }

    /// The resolve was submitted: map the readback buffer, without waiting.
    pub fn submitted(self) {
        let mut g = self.shared.lock();
        let s = &mut g.slots[self.slot];
        let ready = Arc::new(AtomicU8::new(WAITING));
        let flag = Arc::clone(&ready);
        let bytes = u64::from(s.ranges.queries().end.max(2)) * 8;
        s.read.slice(..bytes).map_async(wgpu::MapMode::Read, move |r| {
            flag.store(if r.is_ok() { MAPPED } else { MAP_FAILED }, Ordering::Release);
        });
        s.state = State::InFlight { ready, frame: self.frame };
    }

    /// The frame's number, counted from the timer's first walk.
    pub fn frame(&self) -> u64 {
        self.frame
    }
}

impl Drop for ActiveFrame {
    /// A walk that never submitted its resolve frees its slot.
    fn drop(&mut self) {
        let mut g = self.shared.lock();
        let s = &mut g.slots[self.slot];
        if matches!(s.state, State::Recording) {
            s.state = State::Free;
        }
    }
}

impl StageScope {
    /// Where an encoder writes the stage's first and last timestamp
    /// between commands, where the adapter can (`TIMESTAMP_QUERY_INSIDE_ENCODERS`).
    pub fn encoder_queries(&self) -> Option<StageQueries> {
        if !self.shared.support.in_encoders {
            return None;
        }
        let mut g = self.shared.lock();
        let s = &mut g.slots[self.slot];
        let pair = s.ranges.take()?;
        s.stages[self.stage].outer = Some(pair);
        Some(StageQueries { set: s.set.clone(), pair })
    }

    /// Ends the stage. One that stamped nothing either did no GPU work
    /// (`untimed` is `None`: it leaves no row) or says why it has no time.
    pub fn close(self, untimed: Option<String>) {
        let mut g = self.shared.lock();
        let stages = &mut g.slots[self.slot].stages;
        let last = self.stage + 1 == stages.len();
        let rec = &mut stages[self.stage];
        if rec.outer.is_none() && rec.passes.is_empty() && rec.error.is_none() {
            match untimed {
                Some(why) => rec.error = Some(why),
                // Nothing recorded after it on this slot can have moved it:
                // scopes nest, and an inner one is closed first.
                None if last => {
                    stages.pop();
                }
                None => rec.error = Some("it stamped no pass".into()),
            }
        }
    }
}

impl Drop for StageScope {
    fn drop(&mut self) {
        let outer = self.outer.take();
        SCOPE.with(|c| *c.borrow_mut() = outer);
    }
}

/// A pass's pair of timestamps in the open stage, or nothing outside one
/// (timing off, no stage open on this thread, or the set full).
pub struct PassStamps {
    set: Option<wgpu::QuerySet>,
    pair: Pair,
}

impl PassStamps {
    pub const NONE: Self = Self { set: None, pair: Pair { begin: 0, end: 0 } };

    /// For a [`wgpu::RenderPassDescriptor`]'s `timestamp_writes`.
    pub fn render(&self) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        self.set.as_ref().map(|query_set| wgpu::RenderPassTimestampWrites {
            query_set,
            beginning_of_pass_write_index: Some(self.pair.begin),
            end_of_pass_write_index: Some(self.pair.end),
        })
    }

    /// For a [`wgpu::ComputePassDescriptor`]'s `timestamp_writes`.
    pub fn compute(&self) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        self.set.as_ref().map(|query_set| wgpu::ComputePassTimestampWrites {
            query_set,
            beginning_of_pass_write_index: Some(self.pair.begin),
            end_of_pass_write_index: Some(self.pair.end),
        })
    }

    pub fn is_some(&self) -> bool {
        self.set.is_some()
    }
}

/// The stamps of a pass named `label` about to begin: every render and
/// compute pass a frame-graph stage can reach asks, as
/// `timestamp_writes: gfx::timing::pass_stamps("label").render()`. The
/// temporary lives to the end of the `begin_*_pass` statement, which is
/// all the descriptor needs. While timing is off this is one atomic load.
pub fn pass_stamps(label: &'static str) -> PassStamps {
    if !armed() {
        return PassStamps::NONE;
    }
    SCOPE.with(|c| {
        let c = c.borrow();
        let Some(open) = c.as_ref() else { return PassStamps::NONE };
        let mut g = open.shared.lock();
        let s = &mut g.slots[open.slot];
        let Some(pair) = s.ranges.take() else {
            let rec = &mut s.stages[open.stage];
            rec.error.get_or_insert_with(|| format!("more than {MAX_PASSES} passes in one frame"));
            return PassStamps::NONE;
        };
        s.stages[open.stage].passes.push((label, pair));
        PassStamps { set: Some(s.set.clone()), pair }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_pass_gets_the_next_pair_in_order() {
        let mut r = QueryRanges::new(3);
        assert_eq!(r.take(), Some(Pair { begin: 0, end: 1 }));
        assert_eq!(r.take(), Some(Pair { begin: 2, end: 3 }));
        assert_eq!(r.queries(), 0..4);
        assert_eq!(r.take(), Some(Pair { begin: 4, end: 5 }));
        assert_eq!(r.queries(), 0..6);
        assert_eq!(r.stages(), 3);
        assert_eq!(r.capacity_queries(), 6);
    }

    #[test]
    fn a_full_set_gives_no_pair_and_resolves_only_what_was_used() {
        let mut r = QueryRanges::new(1);
        assert!(r.take().is_some());
        assert_eq!(r.take(), None);
        assert_eq!(r.take(), None);
        assert_eq!(r.queries(), 0..2);
        assert_eq!(QueryRanges::new(5).queries(), 0..0);
    }

    #[test]
    fn ticks_convert_by_the_period_and_a_backwards_pair_has_no_time() {
        assert_eq!(nanos(100, 150, 2.0), Some(100));
        assert_eq!(nanos(7, 7, 41.667), Some(0));
        assert_eq!(nanos(10, 9, 1.0), None);
    }

    #[test]
    fn support_reads_the_device_features() {
        let none = Support::from_features(wgpu::Features::empty());
        assert!(!none.in_passes_bounds && !none.in_encoders);
        let q = Support::from_features(wgpu::Features::TIMESTAMP_QUERY);
        assert!(q.in_passes_bounds && !q.in_encoders);
        let all = Support::from_features(Support::wanted_features());
        assert!(all.in_passes_bounds && all.in_encoders);
        // Encoder timestamps alone are not enough without the base feature.
        let odd = Support::from_features(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);
        assert!(!odd.in_passes_bounds && !odd.in_encoders);
    }

    fn key(stage: &'static str) -> StageKey {
        StageKey { stage, view: 0, slot: "opaque", mirrored: false }
    }

    fn time(stage: &'static str, start: u64, nanos: u64) -> StageTime {
        StageTime { key: key(stage), nanos: Ok(nanos), start_ns: Some(start), passes: Vec::new(), own_ns: Some(nanos) }
    }

    #[test]
    fn the_totals_skip_the_stages_with_no_time() {
        let t = StageTimes {
            frame: 1,
            late: 2,
            source: Source::Display,
            span_ns: Some(20),
            stages: vec![
                time("a", 0, 5),
                StageTime { key: key("b"), nanos: Err("why".into()), start_ns: None, passes: Vec::new(), own_ns: None },
                time("c", 10, 7),
            ],
        };
        assert_eq!(t.total_nanos(), 12);
    }

    #[test]
    fn covered_time_is_the_union_of_the_stages_intervals() {
        let t = StageTimes {
            frame: 1,
            late: 0,
            source: Source::Display,
            span_ns: Some(100),
            // [0, 10) and [5, 20) overlap; [30, 40) stands apart.
            stages: vec![time("a", 0, 10), time("b", 5, 15), time("c", 30, 10)],
        };
        assert_eq!(t.covered_nanos(), 30);
        assert_eq!(t.total_nanos(), 35, "overlap counts twice in the sum");
    }

    fn rec(key: StageKey, error: Option<&str>, outer: Option<Pair>, passes: &[(&'static str, Pair)]) -> StageRec {
        StageRec { key, error: error.map(Into::into), outer, passes: passes.to_vec() }
    }

    #[test]
    fn a_stage_spans_its_passes_from_the_frames_first_stamp() {
        let p = |i: u32| Pair { begin: 2 * i, end: 2 * i + 1 };
        let stages = [
            rec(StageKey::frame("clear"), None, None, &[("frame clear", p(0))]),
            rec(key("post"), None, None, &[("bloom down", p(1)), ("bloom up", p(2))]),
            rec(key("hud"), None, None, &[("hud", p(3))]),
            rec(StageKey::frame("copy"), Some("a copy is no pass"), None, &[]),
        ];
        // clear 100..110, post 110..130 and 125..160, hud: never written.
        let ticks = [100, 110, 110, 130, 125, 160, 0, 0];
        let t = read_frame(&stages, &ticks, 2.0, 9, Source::Private);
        assert_eq!((t.frame, t.source, t.span_ns), (9, Source::Private, Some(120)));
        assert_eq!(t.stages[0].nanos, Ok(20));
        assert_eq!(t.stages[1].nanos, Ok(100), "first pass start to last pass end");
        assert_eq!(t.stages[1].start_ns, Some(20));
        assert_eq!(
            t.stages[1].passes,
            [
                PassTime { label: "bloom down", start_ns: 20, nanos: 40, own_ns: 40 },
                PassTime { label: "bloom up", start_ns: 50, nanos: 70, own_ns: 60 }
            ]
        );
        assert_eq!((t.stages[0].own_ns, t.stages[1].own_ns), (Some(20), Some(100)));
        assert_eq!(t.stages[2].own_ns, None);
        assert_eq!(t.own_nanos(), 120, "the own times tile the span");
        assert!(t.stages[2].nanos.as_ref().unwrap_err().contains("no timestamps"), "unwritten: never a zero");
        assert_eq!(t.stages[3].nanos, Err("a copy is no pass".into()));
    }

    #[test]
    fn a_pass_sampled_early_owns_only_what_it_adds_after_the_passes_ahead() {
        let p = |i: u32| Pair { begin: 2 * i, end: 2 * i + 1 };
        // A tile GPU starts the HUD's and the blit's vertex work while the
        // world's fragments still run: their intervals overlap the world's.
        let stages = [
            rec(key("world"), None, None, &[("world", p(0))]),
            rec(key("hud"), None, None, &[("hud a", p(1)), ("hud b", p(2))]),
            rec(StageKey::frame("present"), None, None, &[("blit", p(3))]),
        ];
        // world 0..100; hud a 5..104, hud b 6..110; blit 7..112.
        let ticks = [1000, 1100, 1005, 1104, 1006, 1110, 1007, 1112];
        let t = read_frame(&stages, &ticks, 1.0, 1, Source::Display);
        assert_eq!(t.stages[1].nanos, Ok(105), "first start to last end overlaps the world");
        let own: Vec<_> = t.stages.iter().map(|s| s.own_ns).collect();
        assert_eq!(own, [Some(100), Some(10), Some(2)]);
        assert_eq!(t.stages[1].passes.iter().map(|p| p.own_ns).collect::<Vec<_>>(), [4, 6]);
        assert_eq!(Some(t.own_nanos()), t.span_ns);
        // A gap where the GPU idled is no pass's.
        let gap = [1000, 1010, 1030, 1040, 1035, 1050, 1060, 1061];
        let t = read_frame(&stages, &gap, 1.0, 2, Source::Display);
        assert_eq!(t.stages.iter().map(|s| s.own_ns).collect::<Vec<_>>(), [Some(10), Some(20), Some(1)]);
        assert_eq!((t.own_nanos(), t.span_ns), (31, Some(61)));
    }

    #[test]
    fn encoder_stamps_bound_a_stage_when_there_are_some() {
        let stages = [rec(key("water"), None, Some(Pair { begin: 0, end: 1 }), &[("water", Pair { begin: 2, end: 3 })])];
        let t = read_frame(&stages, &[10, 50, 20, 30], 1.0, 1, Source::Display);
        assert_eq!(t.stages[0].nanos, Ok(40));
        assert_eq!(t.stages[0].passes[0].nanos, 10);
        assert_eq!(t.span_ns, Some(40));
    }

    #[test]
    fn outside_a_stage_or_unarmed_a_pass_takes_no_stamps() {
        assert!(!pass_stamps("loose").is_some());
        assert!(PassStamps::NONE.render().is_none() && PassStamps::NONE.compute().is_none());
    }
}
