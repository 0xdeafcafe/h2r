//! Where the sim thread's frame goes outside the tick
//! (docs/extensions/agent/agent-api-sim.md, "Frame rows"): one total per
//! step of the frame loop, read by `profile.counters` as
//! `sim_frame_<step>_ns`.
//!
//! A frame is the span from one `render_frame_and_present` entry to the
//! next ([`begin_frame`]). The tick driver adds its tick ([`Step::Tick`]),
//! the frame step adds each of its steps ([`time`]), and when the next
//! frame begins the closing frame's span is committed: whatever no step
//! claimed is the frame's `other` ([`Rows::other_ns`]), so the steps and
//! `other` always sum to the frame's time. Steps are disjoint: a step
//! never opens inside another.
//!
//! Cost: one clock read at each end of a step and a short lock; the
//! recorder reads no guest memory and answers at any time.

use std::sync::Mutex;
use std::time::Instant;

macro_rules! steps {
    ($($name:ident => $row:literal,)*) => {
        /// A step of the sim thread's frame.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Step { $($name,)* }
        /// Every step, in the order the frame runs them.
        pub const STEPS: &[Step] = &[$(Step::$name,)*];
        impl Step {
            /// The row's name: `sim_frame_<name>_ns`.
            pub const fn name(self) -> &'static str {
                match self { $(Step::$name => $row,)* }
            }
        }
    };
}

steps! {
    Tick => "tick",
    SceneBegin => "scene_begin",
    Import => "import",
    ViewRecords => "view_records",
    Begin => "begin",
    RowsStart => "rows_start",
    RowsView => "rows_view",
    RowsViewEnd => "rows_view_end",
    RowsEnd => "rows_end",
    TextureCamera => "texture_camera",
    Environment => "environment",
    OpenView => "open_view",
    SceneSetup => "scene_setup",
    Reset => "reset",
    FirstPerson => "first_person",
    Gather => "gather",
    MainEffects => "main_effects",
    Attachments => "attachments",
    Lighting => "lighting",
    DrawView => "draw_view",
    EffectsDraw => "effects_draw",
    Player => "player",
    AfterRecord => "after_record",
    Alternate => "alternate",
    Tail => "tail",
    FrameWait => "frame_wait",
    Present => "present",
    Seal => "seal",
}

const N: usize = STEPS.len();

/// The totals over the closed frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    /// Frames closed.
    pub frames: u64,
    /// Their time, entry to entry.
    pub frame_ns: u64,
    /// Each step's time in them, by [`Step`] index.
    pub step_ns: [u64; N],
    /// What no step claimed.
    pub other_ns: u64,
}

impl Rows {
    /// A step's total.
    pub fn step(&self, step: Step) -> u64 {
        self.step_ns[step as usize]
    }
}

/// The recorder: the open frame's steps and the closed frames' totals.
#[derive(Clone, Copy, Debug)]
pub struct Ledger {
    open: [u64; N],
    began: Option<Instant>,
    rows: Rows,
}

impl Default for Ledger {
    fn default() -> Self {
        Self::new()
    }
}

impl Ledger {
    pub const fn new() -> Self {
        Ledger { open: [0; N], began: None, rows: Rows { frames: 0, frame_ns: 0, step_ns: [0; N], other_ns: 0 } }
    }
    /// `ns` spent in `step` in the open frame.
    pub fn add(&mut self, step: Step, ns: u64) {
        let slot = &mut self.open[step as usize];
        *slot = slot.saturating_add(ns);
    }
    /// A frame begins at `now`: the one before it closes. The first frame
    /// has none to close, and drops what was recorded before it.
    pub fn begin_frame(&mut self, now: Instant) {
        if let Some(began) = self.began {
            let span = u64::try_from(now.saturating_duration_since(began).as_nanos()).unwrap_or(u64::MAX);
            // Steps cannot claim more than the frame had (a step opened
            // before the entry and closed after it).
            let mut left = span;
            for (total, ns) in self.rows.step_ns.iter_mut().zip(&self.open) {
                let ns = (*ns).min(left);
                left -= ns;
                *total = total.saturating_add(ns);
            }
            self.rows.other_ns = self.rows.other_ns.saturating_add(left);
            self.rows.frame_ns = self.rows.frame_ns.saturating_add(span);
            self.rows.frames += 1;
        }
        self.open = [0; N];
        self.began = Some(now);
    }
    /// The closed frames' totals.
    pub fn rows(&self) -> Rows {
        self.rows
    }
}

static LEDGER: Mutex<Ledger> = Mutex::new(Ledger::new());

fn ledger() -> std::sync::MutexGuard<'static, Ledger> {
    LEDGER.lock().unwrap_or_else(|e| e.into_inner())
}

/// A frame begins now (`render_frame_and_present`'s entry).
pub fn begin_frame() {
    ledger().begin_frame(Instant::now());
}

/// `ns` in `step`, for a span the caller timed itself.
pub fn add(step: Step, ns: u64) {
    ledger().add(step, ns);
}

/// The closed frames' totals so far.
pub fn rows() -> Rows {
    ledger().rows()
}

/// Times a step until it drops.
#[must_use = "the step is timed until the guard drops"]
pub struct Timer {
    step: Step,
    at: Instant,
}

/// Starts timing `step`.
pub fn time(step: Step) -> Timer {
    Timer { step, at: Instant::now() }
}

impl Drop for Timer {
    fn drop(&mut self) {
        add(self.step, u64::try_from(self.at.elapsed().as_nanos()).unwrap_or(u64::MAX));
    }
}

/// The means per closed frame as counter rows, empty before the first:
/// `sim_frame_ns`, `sim_frame_<step>_ns` for every step and
/// `sim_frame_other_ns`. The steps and `other` sum to `sim_frame_ns`.
pub fn counts(r: &Rows) -> Vec<(String, f64)> {
    if r.frames == 0 {
        return Vec::new();
    }
    let per = |ns: u64| ns as f64 / r.frames as f64;
    let mut out = vec![("sim_frame_ns".to_owned(), per(r.frame_ns))];
    out.extend(STEPS.iter().map(|&s| (format!("sim_frame_{}_ns", s.name()), per(r.step(s)))));
    out.push(("sim_frame_other_ns".to_owned(), per(r.other_ns)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(base: Instant, ms: u64) -> Instant {
        base + Duration::from_millis(ms)
    }

    fn get(c: &[(String, f64)], k: &str) -> f64 {
        c.iter().find(|(n, _)| n == k).map(|(_, v)| *v).unwrap()
    }

    #[test]
    fn the_steps_and_other_sum_to_the_frame() {
        let t0 = Instant::now();
        let mut l = Ledger::new();
        l.begin_frame(t0);
        l.add(Step::Tick, 20_000_000);
        l.add(Step::Gather, 3_000_000);
        l.add(Step::Gather, 1_000_000);
        l.add(Step::Seal, 2_000_000);
        l.begin_frame(at(t0, 33));
        let r = l.rows();
        assert_eq!((r.frames, r.frame_ns), (1, 33_000_000));
        assert_eq!(r.step(Step::Tick), 20_000_000);
        assert_eq!(r.step(Step::Gather), 4_000_000);
        assert_eq!(r.other_ns, 7_000_000);
        let c = counts(&r);
        let sum: f64 = c.iter().filter(|(n, _)| n != "sim_frame_ns").map(|(_, v)| v).sum();
        assert_eq!(sum, get(&c, "sim_frame_ns"));
        assert_eq!(get(&c, "sim_frame_gather_ns"), 4_000_000.0);
        assert_eq!(get(&c, "sim_frame_other_ns"), 7_000_000.0);
        assert_eq!(c.len(), STEPS.len() + 2, "one row per step, the frame and other");
    }

    #[test]
    fn rows_are_means_over_the_closed_frames() {
        let t0 = Instant::now();
        let mut l = Ledger::new();
        l.add(Step::Tick, 99); // before the first frame: dropped
        l.begin_frame(t0);
        l.add(Step::Present, 2_000_000);
        l.begin_frame(at(t0, 10));
        l.add(Step::Present, 4_000_000);
        l.begin_frame(at(t0, 30));
        l.add(Step::Present, 1_000_000); // an open frame: not counted yet
        let c = counts(&l.rows());
        assert_eq!(get(&c, "sim_frame_ns"), 15_000_000.0);
        assert_eq!(get(&c, "sim_frame_present_ns"), 3_000_000.0);
        assert_eq!(get(&c, "sim_frame_tick_ns"), 0.0);
        assert!(counts(&Ledger::new().rows()).is_empty(), "nothing before the first closed frame");
    }

    #[test]
    fn steps_cannot_claim_more_than_the_frame() {
        let t0 = Instant::now();
        let mut l = Ledger::new();
        l.begin_frame(t0);
        l.add(Step::Tick, 8_000_000);
        l.add(Step::Seal, 8_000_000);
        l.begin_frame(at(t0, 10));
        let r = l.rows();
        let claimed: u64 = r.step_ns.iter().sum();
        assert_eq!(claimed + r.other_ns, r.frame_ns);
        assert_eq!(r.other_ns, 0);
    }

    #[test]
    fn every_step_has_its_own_row_name() {
        let mut names: Vec<_> = STEPS.iter().map(|s| s.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), STEPS.len());
        for (i, s) in STEPS.iter().enumerate() {
            assert_eq!(*s as usize, i);
        }
    }
}
