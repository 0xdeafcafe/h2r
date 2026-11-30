//! GPU time per frame-graph stage (docs/rewrites/native-render/post/graphics-options.md,
//! "Slices" 2; docs/extensions/agent/agent-api-render.md, "GPU time per stage").
//!
//! A [`StageTimer`] owns a ring of [`RING`] query sets. A walk takes one
//! slot ([`StageTimer::begin`]), gives each stage a pair of query indices
//! ([`QueryRanges`]), resolves the slot into a buffer on its last encoder
//! ([`ActiveFrame::resolve`]) and, once submitted, maps the slot's readback
//! buffer without waiting ([`ActiveFrame::submitted`]). A later walk
//! collects the slots whose map has completed, so a frame is read a few
//! frames after it was drawn and the frame never stalls on it. When every
//! slot is still in flight the frame goes untimed and `skipped` counts it.
//!
//! Where the adapter lacks `TIMESTAMP_QUERY` the timer says so by name
//! ([`Timing::NoTimestamps`]); a stage that cannot be timed carries its
//! reason, never a zero.

use std::ops::Range;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Query sets in the ring: a frame is read at most this many frames late.
pub const RING: usize = 4;
/// Stages timed in one frame; later stages say so instead.
pub const MAX_STAGES: u32 = 192;

/// The timestamp features of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Support {
    /// `TIMESTAMP_QUERY`: a render pass writes its first and last timestamp.
    pub in_passes_bounds: bool,
    /// `TIMESTAMP_QUERY_INSIDE_ENCODERS`: a timestamp between commands, which
    /// times a stage that encodes its own passes.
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

/// A timed stage: the graph's view and slot, and the stage's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageKey {
    pub stage: &'static str,
    pub view: u8,
    pub slot: &'static str,
}

/// The pair of query indices a stage writes its first and last timestamp to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pair {
    pub begin: u32,
    pub end: u32,
}

/// Hands out each stage's pair of query indices, in order, up to a
/// capacity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryRanges {
    capacity: u32,
    used: u32,
}

impl QueryRanges {
    /// Room for `stages` stages (`2 * stages` queries).
    pub fn new(stages: u32) -> Self {
        Self { capacity: stages, used: 0 }
    }

    /// The next stage's pair, or `None` when the capacity is used.
    pub fn take(&mut self) -> Option<Pair> {
        if self.used >= self.capacity {
            return None;
        }
        let begin = self.used * 2;
        self.used += 1;
        Some(Pair { begin, end: begin + 1 })
    }

    /// Stages given a pair so far.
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

/// One stage's measured time, or why it has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageTime {
    pub key: StageKey,
    pub nanos: Result<u64, String>,
}

/// One frame's stage times, read `late` frames after the frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageTimes {
    /// The timed frame's number: its walk's count since the timer began.
    pub frame: u64,
    /// Walks begun since it.
    pub late: u64,
    pub stages: Vec<StageTime>,
}

impl StageTimes {
    /// Sum of the stages that were measured.
    pub fn total_nanos(&self) -> u64 {
        self.stages.iter().filter_map(|s| s.nanos.as_ref().ok()).sum()
    }
}

/// What the timer has to say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Timing {
    /// The adapter cannot timestamp; the reason names the feature.
    NoTimestamps(String),
    /// No timed frame has been read back yet.
    Pending,
    Measured(StageTimes),
}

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

struct Slot {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    keys: Vec<(StageKey, Result<(), String>)>,
    pairs: Vec<Pair>,
    ranges: QueryRanges,
    state: State,
}

struct Inner {
    slots: Vec<Slot>,
    next: usize,
    /// Walks begun.
    frames: u64,
    skipped: u64,
    latest: Option<(u64, Vec<StageTime>)>,
}

/// The ring of query sets of one device.
pub struct StageTimer {
    support: Support,
    period_ns: f32,
    inner: Mutex<Inner>,
}

/// A walk's slot in the ring.
pub struct ActiveFrame<'t> {
    timer: &'t StageTimer,
    slot: usize,
    frame: u64,
}

/// Where a stage's timestamps go.
pub struct StageQueries {
    pub set: wgpu::QuerySet,
    pub pair: Pair,
    /// The stage may write them between commands (not only as a pass's
    /// first and last).
    pub in_encoders: bool,
}

impl StageTimer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let support = Support::from_features(device.features());
        let slots = if support.in_passes_bounds {
            (0..RING).map(|i| new_slot(device, i)).collect()
        } else {
            Vec::new()
        };
        Self {
            support,
            period_ns: if support.in_passes_bounds { queue.get_timestamp_period() } else { 0.0 },
            inner: Mutex::new(Inner { slots, next: 0, frames: 0, skipped: 0, latest: None }),
        }
    }

    pub fn support(&self) -> Support {
        self.support
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes the ring's next slot for a walk, after collecting the slots
    /// whose readback has completed. `None` when the adapter has no
    /// timestamps or every slot is still in flight (counted in
    /// [`skipped`](Self::skipped)).
    pub fn begin(&self, device: &wgpu::Device) -> Option<ActiveFrame<'_>> {
        if !self.support.in_passes_bounds {
            return None;
        }
        let _ = device.poll(wgpu::PollType::Poll);
        let mut g = self.lock();
        g.frames += 1;
        self.collect(&mut g);
        let frame = g.frames;
        let n = g.slots.len();
        let Some(slot) = (0..n).map(|i| (g.next + i) % n).find(|&i| matches!(g.slots[i].state, State::Free)) else {
            g.skipped += 1;
            return None;
        };
        g.next = (slot + 1) % n;
        let s = &mut g.slots[slot];
        s.state = State::Recording;
        s.keys.clear();
        s.pairs.clear();
        s.ranges = QueryRanges::new(MAX_STAGES);
        Some(ActiveFrame { timer: self, slot, frame })
    }

    /// Reads every in-flight slot whose map has completed; the newest
    /// frame read becomes `latest`.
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
            let stages = {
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
                s.keys
                    .iter()
                    .zip(&s.pairs)
                    .map(|((key, status), pair)| StageTime {
                        key: *key,
                        nanos: match status {
                            Err(why) => Err(why.clone()),
                            Ok(()) => nanos(ticks[pair.begin as usize], ticks[pair.end as usize], self.period_ns)
                                .ok_or_else(|| "the end timestamp is before the start".to_owned()),
                        },
                    })
                    .collect::<Vec<_>>()
            };
            s.read.unmap();
            s.state = State::Free;
            if g.latest.as_ref().is_none_or(|(f, _)| *f < frame) {
                g.latest = Some((frame, stages));
            }
        }
    }

    /// The newest timed frame, or why there is none.
    pub fn latest(&self) -> Timing {
        if !self.support.in_passes_bounds {
            return Timing::NoTimestamps("the adapter lacks TIMESTAMP_QUERY".into());
        }
        let g = self.lock();
        match &g.latest {
            None => Timing::Pending,
            Some((frame, stages)) => {
                Timing::Measured(StageTimes { frame: *frame, late: g.frames - *frame, stages: stages.clone() })
            }
        }
    }

    /// Walks that went untimed because every slot was in flight.
    pub fn skipped(&self) -> u64 {
        self.lock().skipped
    }
}

fn new_slot(device: &wgpu::Device, i: usize) -> Slot {
    let queries = MAX_STAGES * 2;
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
        keys: Vec::new(),
        pairs: Vec::new(),
        ranges: QueryRanges::new(MAX_STAGES),
        state: State::Free,
    }
}

impl ActiveFrame<'_> {
    /// Queries for `key`'s stage, or `None` after noting why it has none.
    /// `encodes_own_passes`: the stage's commands are its own, so only
    /// timestamps between commands can bound them.
    pub fn stage(&self, key: StageKey, encodes_own_passes: bool) -> Option<StageQueries> {
        let mut g = self.timer.lock();
        let s = &mut g.slots[self.slot];
        if encodes_own_passes && !self.timer.support.in_encoders {
            s.keys.push((key, Err("the stage encodes its own passes and the adapter lacks TIMESTAMP_QUERY_INSIDE_ENCODERS".into())));
            s.pairs.push(Pair { begin: 0, end: 0 });
            return None;
        }
        let Some(pair) = s.ranges.take() else {
            s.keys.push((key, Err(format!("more than {MAX_STAGES} stages in one frame"))));
            s.pairs.push(Pair { begin: 0, end: 0 });
            return None;
        };
        s.keys.push((key, Ok(())));
        s.pairs.push(pair);
        Some(StageQueries { set: s.set.clone(), pair, in_encoders: self.timer.support.in_encoders })
    }

    /// Resolves the frame's queries into the slot's readback buffer on
    /// `encoder`, the last one the walk submits. Returns `false` when no
    /// stage was timed (the slot is freed).
    pub fn resolve(&self, encoder: &mut wgpu::CommandEncoder) -> bool {
        let mut g = self.timer.lock();
        let s = &mut g.slots[self.slot];
        let range = s.ranges.queries();
        if range.is_empty() {
            // Nothing timed; the slot is free again.
            s.state = State::Free;
            return false;
        }
        let bytes = u64::from(range.end) * 8;
        encoder.resolve_query_set(&s.set, range, &s.resolve, 0);
        encoder.copy_buffer_to_buffer(&s.resolve, 0, &s.read, 0, bytes);
        true
    }

    /// The resolve was submitted: map the readback buffer, without waiting.
    pub fn submitted(self) {
        let mut g = self.timer.lock();
        let s = &mut g.slots[self.slot];
        let ready = Arc::new(AtomicU8::new(WAITING));
        let flag = Arc::clone(&ready);
        let bytes = u64::from(s.ranges.queries().end) * 8;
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

impl Drop for ActiveFrame<'_> {
    /// A walk that never submitted its resolve frees its slot.
    fn drop(&mut self) {
        let mut g = self.timer.lock();
        let s = &mut g.slots[self.slot];
        if matches!(s.state, State::Recording) {
            s.state = State::Free;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_stage_gets_the_next_pair_in_order() {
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

    #[test]
    fn the_totals_skip_the_stages_with_no_time() {
        let key = |stage| StageKey { stage, view: 0, slot: "opaque" };
        let t = StageTimes {
            frame: 1,
            late: 2,
            stages: vec![
                StageTime { key: key("a"), nanos: Ok(5) },
                StageTime { key: key("b"), nanos: Err("why".into()) },
                StageTime { key: key("c"), nanos: Ok(7) },
            ],
        };
        assert_eq!(t.total_nanos(), 12);
    }
}
