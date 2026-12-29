//! Studio's frame timing (docs/apps/studio/agent-api/agent-api.md, "studio.perf"): how
//! long each frame took, what it spent it on, and how many heap
//! allocations it made.
//!
//! - A frame is one window redraw: [`begin_frame`] to [`end_frame`]
//!   (`main.rs`). Headless renders and tests time theirs the same way.
//! - A stage is a named span inside it: [`span`] records on drop, so a
//!   panel is timed with `let _t = perf::span("ui.browser");`. Spans are
//!   inclusive: a nested span's time is in its parent's too. Names are
//!   `<area>.<what>`: `ui.*` panels, `poll.*` background polls,
//!   `play.sync` the game link, `gpu.*` the window's render and present,
//!   `agent.pump` the agent API between frames, `io.*` disk reads.
//! - Time spent outside a frame (the agent API between redraws) is held
//!   and counted in the next frame.
//! - [`Counting`] wraps the global allocator (`main.rs`) and counts every
//!   allocation. A test binary has no such allocator: its allocations
//!   read as not counted.
//!
//! Frames and stages are timed by the host clock
//! (`timeline::host_clock`), which the browser build has too; when the
//! window draws is `winit`'s own clock ([`Redraw`]).
//!
//! The recorder is per thread and the UI thread is the one that records;
//! [`stats`] reads it for `studio.perf` and the Profiler's Beside ick.

use std::alloc::{GlobalAlloc, Layout};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant as WallInstant};

use timeline::host_clock::Instant;

/// The frames kept: about four seconds at 60 Hz.
pub const WINDOW: usize = 240;

/// Stages `studio.perf` lists by default.
pub const TOP: usize = 10;

static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

/// A global allocator that counts allocations (and growing reallocations)
/// before handing them to `A`.
pub struct Counting<A>(pub A);

// SAFETY: every call is forwarded unchanged to the wrapped allocator.
unsafe impl<A: GlobalAlloc> GlobalAlloc for Counting<A> {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        unsafe { self.0.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        unsafe { self.0.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, data: *mut u8, layout: Layout) {
        unsafe { self.0.dealloc(data, layout) }
    }
    unsafe fn realloc(&self, data: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        unsafe { self.0.realloc(data, layout, size) }
    }
}

/// Allocations since start, when the global allocator counts them.
fn allocations() -> Option<u64> {
    match ALLOCATIONS.load(Ordering::Relaxed) {
        0 => None,
        n => Some(n),
    }
}

#[cfg(test)]
pub(crate) mod watched;

/// Said by what reads files that take longer than a frame may: every
/// package, a tree, a disc. The window's thread is not to do any of it while
/// it draws, and `headless::never_blocks` fails when it does.
#[inline]
#[track_caller]
pub(crate) fn reads_files(what: &'static str) {
    #[cfg(test)]
    watched::read(what, std::panic::Location::caller());
    #[cfg(not(test))]
    let _ = what;
}

/// One finished frame.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    /// From [`begin_frame`] to [`end_frame`].
    pub ms: f32,
    /// From the previous frame's start to this one's.
    pub interval_ms: Option<f32>,
    /// Heap allocations made in the frame.
    pub allocations: Option<u64>,
    /// Each stage's time, summed over its spans in the frame.
    pub stages: Vec<(&'static str, f32)>,
}

struct Open {
    start: Instant,
    interval_ms: Option<f32>,
    allocations: Option<u64>,
    stages: Vec<(&'static str, f32)>,
}

/// How the window redraws (`main.rs`, `Redraw`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Every turn of the event loop draws.
    #[default]
    Continuous,
    /// Frames are drawn on input, on agent requests and while something
    /// moves; otherwise the loop sleeps.
    OnDemand,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Continuous => "continuous",
            Mode::OnDemand => "on-demand",
        }
    }
}

/// The frames of one thread.
#[derive(Default)]
pub struct Recorder {
    frames: VecDeque<Frame>,
    open: Option<Open>,
    /// Stage time recorded between frames, counted in the next one.
    between: Vec<(&'static str, f32)>,
    last_start: Option<Instant>,
    /// Frames finished since start (not reset).
    pub drawn: u64,
    pub mode: Mode,
    /// Why the last frame was drawn (`main.rs`).
    pub reason: &'static str,
    /// Turns of the event loop that drew nothing.
    pub skipped: u64,
}

fn add(stages: &mut Vec<(&'static str, f32)>, name: &'static str, ms: f32) {
    match stages.iter_mut().find(|(n, _)| *n == name) {
        Some((_, total)) => *total += ms,
        None => stages.push((name, ms)),
    }
}

impl Recorder {
    pub fn begin_frame_at(&mut self, now: Instant) {
        if self.open.is_some() {
            self.end_frame_at(now);
        }
        let interval = self.last_start.map(|t| now.duration_since(t));
        self.last_start = Some(now);
        self.open = Some(Open {
            start: now,
            interval_ms: interval.map(ms),
            allocations: allocations(),
            stages: std::mem::take(&mut self.between),
        });
    }

    pub fn end_frame_at(&mut self, now: Instant) {
        let Some(open) = self.open.take() else {
            return;
        };
        let frame = Frame {
            ms: ms(now.duration_since(open.start)),
            interval_ms: open.interval_ms,
            allocations: match (open.allocations, allocations()) {
                (Some(a), Some(b)) => Some(b.saturating_sub(a)),
                _ => None,
            },
            stages: open.stages,
        };
        if self.frames.len() == WINDOW {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
        self.drawn += 1;
    }

    /// Adds `d` to stage `name` of the open frame, or of the next one.
    pub fn record(&mut self, name: &'static str, d: Duration) {
        let stages = match &mut self.open {
            Some(open) => &mut open.stages,
            None => &mut self.between,
        };
        add(stages, name, ms(d));
    }

    /// Forgets the frames so far (`studio.perf` with `reset`).
    pub fn reset(&mut self) {
        self.frames.clear();
        self.skipped = 0;
    }

    pub fn frames(&self) -> impl Iterator<Item = &Frame> {
        self.frames.iter()
    }

    /// The last `last` frames (all when `None`) summed up, with the `top`
    /// costliest stages.
    pub fn stats(&self, last: Option<usize>, top: usize) -> Stats {
        let n = last.unwrap_or(self.frames.len()).min(self.frames.len());
        let frames: Vec<&Frame> = self.frames.iter().skip(self.frames.len() - n).collect();
        let mut stats = Stats::of(&frames, top);
        stats.mode = self.mode;
        stats.drawn = self.drawn;
        stats.skipped = self.skipped;
        stats.reason = self.reason;
        stats
    }
}

fn ms(d: Duration) -> f32 {
    d.as_secs_f32() * 1000.0
}

/// A stage's share of the frames summed.
#[derive(Clone, Debug, PartialEq)]
pub struct Cost {
    pub stage: &'static str,
    /// Its time per frame, over every frame summed (a frame without it
    /// counts as zero).
    pub mean_ms: f32,
    /// Its longest frame.
    pub max_ms: f32,
    /// How many of the frames ran it.
    pub frames: usize,
}

/// The frames summed (`studio.perf`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub frames: usize,
    pub mean_ms: f32,
    pub p50_ms: f32,
    pub p95_ms: f32,
    pub max_ms: f32,
    /// From the intervals between frame starts.
    pub fps: Option<f32>,
    pub allocations_mean: Option<f32>,
    pub allocations_max: Option<u64>,
    pub top: Vec<Cost>,
    pub mode: Mode,
    pub drawn: u64,
    pub skipped: u64,
    pub reason: &'static str,
}

/// The value at fraction `q` of sorted `v` (nearest rank).
fn quantile(v: &[f32], q: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let rank = ((q * v.len() as f32).ceil() as usize).clamp(1, v.len());
    v[rank - 1]
}

impl Stats {
    pub fn of(frames: &[&Frame], top: usize) -> Self {
        let n = frames.len();
        if n == 0 {
            return Self::default();
        }
        let mut times: Vec<f32> = frames.iter().map(|f| f.ms).collect();
        times.sort_by(f32::total_cmp);
        let intervals: Vec<f32> = frames.iter().filter_map(|f| f.interval_ms).collect();
        let fps = (!intervals.is_empty()).then(|| {
            let mean = intervals.iter().sum::<f32>() / intervals.len() as f32;
            if mean > 0.0 { 1000.0 / mean } else { 0.0 }
        });
        let allocs: Vec<u64> = frames.iter().filter_map(|f| f.allocations).collect();
        let mut costs: Vec<Cost> = Vec::new();
        for f in frames {
            for &(stage, ms) in &f.stages {
                match costs.iter_mut().find(|c| c.stage == stage) {
                    Some(c) => {
                        c.mean_ms += ms;
                        c.max_ms = c.max_ms.max(ms);
                        c.frames += 1;
                    }
                    None => costs.push(Cost { stage, mean_ms: ms, max_ms: ms, frames: 1 }),
                }
            }
        }
        for c in &mut costs {
            c.mean_ms /= n as f32;
        }
        costs.sort_by(|a, b| b.mean_ms.total_cmp(&a.mean_ms).then(a.stage.cmp(b.stage)));
        costs.truncate(top);
        Self {
            frames: n,
            mean_ms: times.iter().sum::<f32>() / n as f32,
            p50_ms: quantile(&times, 0.5),
            p95_ms: quantile(&times, 0.95),
            max_ms: *times.last().expect("a frame"),
            fps,
            allocations_mean: (!allocs.is_empty())
                .then(|| allocs.iter().sum::<u64>() as f32 / allocs.len() as f32),
            allocations_max: allocs.iter().copied().max(),
            top: costs,
            ..Self::default()
        }
    }

    /// The `studio.perf` result.
    pub fn json(&self) -> serde_json::Value {
        let round = |v: f32| (f64::from(v) * 1000.0).round() / 1000.0;
        serde_json::json!({
            "frames": self.frames,
            "frame_ms": {
                "mean": round(self.mean_ms),
                "p50": round(self.p50_ms),
                "p95": round(self.p95_ms),
                "max": round(self.max_ms),
            },
            "fps": self.fps.map(round),
            "allocations": self.allocations_mean.map(|mean| serde_json::json!({
                "mean": round(mean),
                "max": self.allocations_max,
            })),
            "top": self.top.iter().map(|c| serde_json::json!({
                "stage": c.stage,
                "mean_ms": round(c.mean_ms),
                "max_ms": round(c.max_ms),
                "frames": c.frames,
            })).collect::<Vec<_>>(),
            "redraw": {
                "mode": self.mode.name(),
                "drawn": self.drawn,
                "skipped": self.skipped,
                "reason": self.reason,
            },
        })
    }
}

thread_local! {
    static RECORDER: RefCell<Recorder> = RefCell::new(Recorder::default());
}

/// Runs `f` on this thread's recorder.
pub fn with<T>(f: impl FnOnce(&mut Recorder) -> T) -> T {
    RECORDER.with(|r| f(&mut r.borrow_mut()))
}

pub fn begin_frame() {
    with(|r| r.begin_frame_at(Instant::now()));
}

pub fn end_frame() {
    with(|r| r.end_frame_at(Instant::now()));
}

/// Adds `d` to stage `name`.
pub fn record(name: &'static str, d: Duration) {
    // A span dropped as its thread ends finds no recorder: nothing to keep.
    let _ = RECORDER.try_with(|r| {
        if let Ok(mut r) = r.try_borrow_mut() {
            r.record(name, d);
        }
    });
}

/// The summary of this thread's frames.
pub fn stats(last: Option<usize>, top: usize) -> Stats {
    with(|r| r.stats(last, top))
}

/// Times its scope as stage `name`.
#[must_use]
pub struct Span {
    name: &'static str,
    start: Instant,
}

pub fn span(name: &'static str) -> Span {
    Span { name, start: Instant::now() }
}

impl Drop for Span {
    fn drop(&mut self) {
        record(self.name, self.start.elapsed());
    }
}

/// Asks for the next frame at full rate while a panel loads or changes.
/// Call [`keep_animating`] when it is already ready and stays in motion.
pub fn keep_drawing(reason: &'static str) {
    ask_frame(reason, true);
}

/// Asks for frames for motion in an already drawn picture.
pub(crate) fn keep_animating(reason: &'static str) {
    ask_frame(reason, false);
}

/// Asks for frames at most 30 times a second: motion nobody waits for.
pub(crate) fn keep_slow() {
    KEEP.with(|slot| slot.set(Drawing { slow: true, ..slot.get() }));
}

/// Asks for Guilty Spark alone, at most 30 times a second: the window's last
/// picture stays, and only he is drawn over it ([`Next::Float`]).
pub(crate) fn keep_floating() {
    KEEP.with(|slot| slot.set(Drawing { floats: true, ..slot.get() }));
}

/// Whether the frame just built had him floating in it.
pub(crate) fn float(on: bool) {
    FLOATS.set(on);
}

fn ask_frame(reason: &'static str, settling: bool) {
    KEEP.with(|slot| {
        let mut frame = slot.get();
        frame.redraw.get_or_insert(reason);
        if settling {
            frame.settling.get_or_insert(reason);
        }
        slot.set(frame);
    });
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Drawing {
    pub redraw: Option<&'static str>,
    pub settling: Option<&'static str>,
    pub slow: bool,
    pub floats: bool,
}

/// What asked for the next frame, with continuous motion separated from
/// changes the shell should wait for before taking a picture.
pub(crate) fn take_drawing() -> Drawing {
    KEEP.with(|slot| slot.take())
}

thread_local! {
    static KEEP: std::cell::Cell<Drawing> = const {
        std::cell::Cell::new(Drawing { redraw: None, settling: None, slow: false, floats: false })
    };
    /// The last frame asked for the next with [`keep_slow`].
    static SLOW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The last frame asked for him alone with [`keep_floating`].
    static FLOATS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// After input, frames go on at full rate this long: Dear ImGui settles
/// hovers and opens tooltips (its hover delay is under half a second).
pub const LINGER: Duration = Duration::from_millis(600);

/// With nothing moving, a frame this often: the background polls (jobs,
/// the workspace, outside saves) still land and a text cursor blinks.
pub const TICK: Duration = Duration::from_millis(100);

/// The same while something moves that is not waited for ([`keep_slow`]).
pub const SLOW_TICK: Duration = Duration::from_millis(33);

/// What the event loop does next (`main.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Draw a frame now, for this reason.
    Draw(&'static str),
    /// Draw Guilty Spark alone over the last frame, which still holds.
    Float,
    /// Sleep until this instant or the next event.
    Idle(WallInstant),
}

/// When the window draws: at full rate while anything moves or the user
/// works, else a frame every [`TICK`]. `H2_STUDIO_REDRAW=continuous`
/// draws every turn (docs/runtime/switches.md).
#[derive(Clone, Debug, Default)]
pub struct Redraw {
    pub continuous: bool,
    awake_until: Option<WallInstant>,
    reason: &'static str,
    last_draw: Option<WallInstant>,
    last_float: Option<WallInstant>,
}

impl Redraw {
    pub fn from_env() -> Self {
        Self {
            continuous: std::env::var("H2_STUDIO_REDRAW").is_ok_and(|v| v == "continuous"),
            ..Self::default()
        }
    }

    pub fn mode(&self) -> Mode {
        if self.continuous { Mode::Continuous } else { Mode::OnDemand }
    }

    /// Input or an agent request at `now`: full rate for [`LINGER`].
    pub fn wake(&mut self, now: WallInstant, reason: &'static str) {
        self.awake_until = Some(now + LINGER);
        self.reason = reason;
    }

    /// The next step at `now`; `busy` names what moves, if anything.
    pub fn next(&self, now: WallInstant, busy: Option<&'static str>) -> Next {
        if self.continuous {
            return Next::Draw("continuous");
        }
        if let Some(why) = busy {
            return Next::Draw(why);
        }
        if self.awake_until.is_some_and(|t| now < t) {
            return Next::Draw(self.reason);
        }
        let tick = if SLOW.get() { SLOW_TICK } else { TICK };
        match self.last_draw {
            Some(t) if now < t + tick => {
                if !FLOATS.get() {
                    return Next::Idle(t + tick);
                }
                let float = self.last_float.map_or(t, |f| f.max(t)) + SLOW_TICK;
                if now >= float { Next::Float } else { Next::Idle(float.min(t + tick)) }
            }
            _ => Next::Draw("tick"),
        }
    }

    /// He was drawn alone at `now`.
    pub fn floated(&mut self, now: WallInstant) {
        self.last_float = Some(now);
    }

    /// A frame was drawn at `now`.
    pub fn drew(&mut self, now: WallInstant) {
        self.last_draw = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_ticks_and_input_or_motion_draws_at_full_rate() {
        let t0 = WallInstant::now();
        let mut r = Redraw::default();
        // The first frame draws.
        assert_eq!(r.next(t0, None), Next::Draw("tick"));
        r.drew(t0);
        // Nothing moves: idle until the tick, then draw one.
        assert_eq!(r.next(t0 + Duration::from_millis(5), None), Next::Idle(t0 + TICK));
        assert_eq!(r.next(t0 + TICK, None), Next::Draw("tick"));
        // Input: full rate for the linger, then idle again.
        r.wake(t0, "input");
        r.drew(t0 + Duration::from_millis(5));
        assert_eq!(r.next(t0 + Duration::from_millis(10), None), Next::Draw("input"));
        let later = t0 + LINGER + Duration::from_millis(1);
        r.drew(later);
        assert_eq!(r.next(later, None), Next::Idle(later + TICK));
        // Something moving draws whatever the linger says.
        assert_eq!(r.next(later, Some("game link")), Next::Draw("game link"));
        // The switch draws every turn.
        r.continuous = true;
        assert_eq!(r.next(later, None), Next::Draw("continuous"));
        assert_eq!(r.mode(), Mode::Continuous);
    }

    #[test]
    fn one_picture_requests_one_draw_without_extending_the_input_linger() {
        let mut redraw = Redraw::default();
        let now = WallInstant::now();
        assert_eq!(redraw.next(now, Some("picture")), Next::Draw("picture"));
        redraw.drew(now);
        assert_eq!(redraw.next(now, None), Next::Idle(now + TICK));
        redraw.wake(now, "input");
        assert_eq!(redraw.next(now, None), Next::Draw("input"));
    }

    #[test]
    fn he_floats_between_ticks_and_the_window_is_drawn_no_more_often() {
        let t0 = WallInstant::now();
        let mut r = Redraw::default();
        float(true);
        // A second of an idle window, asked every millisecond.
        let (mut frames, mut floats) = (0, 0);
        for ms in 0..1000 {
            let now = t0 + Duration::from_millis(ms);
            match r.next(now, None) {
                Next::Draw(why) => {
                    assert_eq!(why, "tick");
                    r.drew(now);
                    frames += 1;
                }
                Next::Float => {
                    r.floated(now);
                    floats += 1;
                }
                Next::Idle(until) => assert!(until > now && until <= now + SLOW_TICK),
            }
        }
        assert_eq!(frames, 10, "he makes the whole window draw more");
        assert!((18..=30).contains(&floats), "{floats}");
        // Input still comes first, and with him away the window sleeps.
        r.wake(t0 + Duration::from_secs(1), "input");
        assert_eq!(r.next(t0 + Duration::from_secs(1), None), Next::Draw("input"));
        float(false);
        let mut r = Redraw::default();
        r.drew(t0);
        assert_eq!(r.next(t0 + SLOW_TICK, None), Next::Idle(t0 + TICK));
    }

    #[test]
    fn keep_drawing_records_settling_even_when_the_page_is_animated() {
        assert_eq!(take_drawing().redraw, None);
        keep_animating("clip");
        keep_drawing("picture loading");
        keep_drawing("another picture");
        let drawing = take_drawing();
        assert_eq!(drawing.redraw, Some("clip"));
        assert_eq!(drawing.settling, Some("picture loading"));
        assert_eq!(take_drawing().settling, None);
    }

    fn frame_at(r: &mut Recorder, t0: Instant, start_ms: u64, len_ms: u64, stages: &[(&'static str, u64)]) {
        let start = t0 + Duration::from_millis(start_ms);
        r.begin_frame_at(start);
        for &(name, ms) in stages {
            r.record(name, Duration::from_millis(ms));
        }
        r.end_frame_at(start + Duration::from_millis(len_ms));
    }

    #[test]
    fn frames_sum_to_mean_p95_max_and_fps() {
        let mut r = Recorder::default();
        let t0 = Instant::now();
        // Twenty frames 10 ms apart: nineteen of 2 ms, one of 9 ms.
        for i in 0..20 {
            let len = if i == 7 { 9 } else { 2 };
            frame_at(&mut r, t0, i * 10, len, &[]);
        }
        let s = r.stats(None, TOP);
        assert_eq!(s.frames, 20);
        assert!((s.max_ms - 9.0).abs() < 0.01, "{s:?}");
        assert!((s.p50_ms - 2.0).abs() < 0.01, "{s:?}");
        // The 95th of twenty is the nineteenth: still 2 ms.
        assert!((s.p95_ms - 2.0).abs() < 0.01, "{s:?}");
        assert!((s.mean_ms - 2.35).abs() < 0.01, "{s:?}");
        assert!((s.fps.unwrap() - 100.0).abs() < 0.5, "{s:?}");
        // Last five only.
        assert_eq!(r.stats(Some(5), TOP).frames, 5);
    }

    #[test]
    fn stages_rank_by_time_per_frame_and_add_up_inside_a_frame() {
        let mut r = Recorder::default();
        let t0 = Instant::now();
        frame_at(&mut r, t0, 0, 10, &[("ui.browser", 2), ("ui.browser", 1), ("gpu.render", 4)]);
        frame_at(&mut r, t0, 16, 10, &[("gpu.render", 4), ("ui.log", 1)]);
        let s = r.stats(None, 2);
        assert_eq!(s.top.len(), 2);
        assert_eq!(s.top[0].stage, "gpu.render");
        assert!((s.top[0].mean_ms - 4.0).abs() < 0.01);
        assert_eq!(s.top[1].stage, "ui.browser");
        // 3 ms in one of two frames: 1.5 per frame, 3 at most.
        assert!((s.top[1].mean_ms - 1.5).abs() < 0.01);
        assert!((s.top[1].max_ms - 3.0).abs() < 0.01);
        assert_eq!(s.top[1].frames, 1);
    }

    #[test]
    fn time_between_frames_counts_in_the_next_frame() {
        let mut r = Recorder::default();
        r.record("agent.pump", Duration::from_millis(3));
        let t0 = Instant::now();
        frame_at(&mut r, t0, 0, 5, &[]);
        let f = r.frames().next().unwrap();
        assert_eq!(f.stages, vec![("agent.pump", 3.0)]);
    }

    #[test]
    fn the_window_keeps_the_newest_frames_and_reset_forgets_them() {
        let mut r = Recorder::default();
        let t0 = Instant::now();
        for i in 0..(WINDOW as u64 + 10) {
            frame_at(&mut r, t0, i, 1, &[]);
        }
        assert_eq!(r.frames().count(), WINDOW);
        assert_eq!(r.drawn, WINDOW as u64 + 10);
        r.reset();
        assert_eq!(r.stats(None, TOP).frames, 0);
        assert_eq!(r.drawn, WINDOW as u64 + 10);
    }

    #[test]
    fn spans_record_into_the_thread_recorder() {
        with(|r| r.begin_frame_at(Instant::now()));
        {
            let _t = span("test.span");
        }
        end_frame();
        let s = stats(Some(1), TOP);
        assert_eq!(s.top[0].stage, "test.span");
        // No counting allocator in a test binary.
        assert!(s.allocations_mean.is_none());
        let v = s.json();
        assert!(v["allocations"].is_null());
        assert_eq!(v["frames"], 1);
        assert_eq!(v["top"][0]["stage"], "test.span");
        assert_eq!(v["redraw"]["mode"], "continuous");
    }
}
