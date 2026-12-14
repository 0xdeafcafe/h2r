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
//! Beyond the steps, a frame has rows for what the sim thread does around
//! the frame step ([`Key`]): each main-loop item (`loop_<item>`, its own
//! time), each hook link of the `RENDER_FRAME` chain (`hook_<feature>_<label>`)
//! and the slices of the other guest threads that run on the same host
//! thread (`thread_<id>`). The hooks and the kernel charge them in
//! `timeline::frame_rows`; [`begin_frame`] drains them into the closing
//! frame. They claim after the steps, so a slice that ran while a step was
//! timed (the frame wait) is in the step and the thread row keeps only what
//! the frame had left.
//!
//! Cost: one clock read at each end of a step and a short lock; the
//! recorder reads no guest memory and answers at any time.

use std::sync::Mutex;
use timeline::host_clock::Instant;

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
    Buoyancy => "buoyancy",
    TickPoses => "tick_poses",
    TickSound => "tick_sound",
    SceneBegin => "scene_begin",
    Import => "import",
    FrameCopy => "frame_copy",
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
    LightFlares => "light_flares",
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

/// A row beyond the steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A main-loop item.
    Loop(&'static str),
    /// A hook link of the `RENDER_FRAME` chain.
    Hook(&'static str),
    /// The slices of a guest thread other than the frame's.
    Thread(u32),
    /// The frame's thread's kernel calls outside any step.
    Kernel,
}

impl Key {
    /// The row's name: `sim_frame_<kind>_<name>_ns`.
    pub fn row(self) -> String {
        match self {
            Key::Loop(n) => format!("sim_frame_loop_{n}_ns"),
            Key::Hook(n) => format!("sim_frame_hook_{n}_ns"),
            Key::Thread(t) => format!("sim_frame_thread_{t}_ns"),
            Key::Kernel => "sim_frame_kernel_ns".to_owned(),
        }
    }
}

fn bump(rows: &mut Vec<(Key, u64)>, key: Key, ns: u64) {
    match rows.iter_mut().find(|(k, _)| *k == key) {
        Some((_, total)) => *total = total.saturating_add(ns),
        None => rows.push((key, ns)),
    }
}

/// The totals over the closed frames.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rows {
    /// Frames closed.
    pub frames: u64,
    /// Their time, entry to entry.
    pub frame_ns: u64,
    /// Each step's time in them, by [`Step`] index.
    pub step_ns: [u64; N],
    /// What no step or other row claimed.
    pub other_ns: u64,
    /// The rows beyond the steps, in the order first charged.
    pub extra: Vec<(Key, u64)>,
}

impl Default for Rows {
    fn default() -> Self {
        Self::empty()
    }
}

impl Rows {
    const fn empty() -> Self {
        Self { frames: 0, frame_ns: 0, step_ns: [0; N], other_ns: 0, extra: Vec::new() }
    }

    /// A step's total.
    pub fn step(&self, step: Step) -> u64 {
        self.step_ns[step as usize]
    }
    /// A row beyond the steps; zero when it never appeared.
    pub fn extra(&self, key: Key) -> u64 {
        self.extra.iter().find(|(k, _)| *k == key).map_or(0, |(_, n)| *n)
    }
}

/// The recorder: the open frame's steps and the closed frames' totals.
#[derive(Clone, Debug)]
pub struct Ledger {
    open: [u64; N],
    open_extra: Vec<(Key, u64)>,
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
        Ledger {
            open: [0; N],
            open_extra: Vec::new(),
            began: None,
            rows: Rows::empty(),
        }
    }
    /// `ns` spent in `step` in the open frame.
    pub fn add(&mut self, step: Step, ns: u64) {
        let slot = &mut self.open[step as usize];
        *slot = slot.saturating_add(ns);
    }
    /// `ns` in the row `key` in the open frame.
    pub fn add_row(&mut self, key: Key, ns: u64) {
        bump(&mut self.open_extra, key, ns);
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
            for &(key, ns) in &self.open_extra {
                let ns = ns.min(left);
                left -= ns;
                bump(&mut self.rows.extra, key, ns);
            }
            self.rows.other_ns = self.rows.other_ns.saturating_add(left);
            self.rows.frame_ns = self.rows.frame_ns.saturating_add(span);
            self.rows.frames += 1;
        }
        self.open = [0; N];
        self.open_extra.clear();
        self.began = Some(now);
    }
    /// The closed frames' totals.
    pub fn rows(&self) -> Rows {
        self.rows.clone()
    }
}

static LEDGER: Mutex<Ledger> = Mutex::new(Ledger::new());

fn ledger() -> std::sync::MutexGuard<'static, Ledger> {
    LEDGER.lock().unwrap_or_else(|e| e.into_inner())
}

/// A frame begins now (`render_frame_and_present`'s entry, on guest thread
/// `main`): what the hooks, the loop's items and the other threads' slices
/// charged since the last frame goes to the frame that closes.
pub fn begin_frame(main: u32) {
    timeline::frame_rows::set_main(main);
    let drained = timeline::frame_rows::drain();
    let mut l = ledger();
    for (kind, name, ns) in drained.named {
        l.add_row(
            match kind {
                timeline::frame_rows::Kind::Loop => Key::Loop(name),
                timeline::frame_rows::Kind::Hook => Key::Hook(name),
            },
            ns,
        );
    }
    for (tid, ns) in drained.slices.into_iter().filter(|&(tid, _)| tid != main) {
        l.add_row(Key::Thread(tid), ns);
    }
    for (_, ns) in drained.kernel.into_iter().filter(|&(tid, _)| tid == main) {
        l.add_row(Key::Kernel, ns);
    }
    l.begin_frame(Instant::now());
    drop(l);
    crate::read_census::frame();
}

/// `ns` in `step`, for a span the caller timed itself. A loop item open
/// around it does not count it as its own time.
pub fn add(step: Step, ns: u64) {
    ledger().add(step, ns);
    timeline::frame_rows::excuse(ns);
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
    prior: Option<Step>,
}

std::thread_local! {
    static OPEN: std::cell::Cell<Option<Step>> = const { std::cell::Cell::new(None) };
}

/// The step timed on this thread right now ([`time`]), if any: what the
/// read census charges a guest read to (`crate::read_census`).
pub fn current_step() -> Option<Step> {
    OPEN.with(std::cell::Cell::get)
}

/// Starts timing `step`.
pub fn time(step: Step) -> Timer {
    timeline::frame_rows::step_open();
    let prior = OPEN.with(|o| o.replace(Some(step)));
    Timer { step, at: Instant::now(), prior }
}

impl Drop for Timer {
    fn drop(&mut self) {
        OPEN.with(|o| o.set(self.prior));
        timeline::frame_rows::step_close();
        add(self.step, u64::try_from(self.at.elapsed().as_nanos()).unwrap_or(u64::MAX));
    }
}

/// The means per closed frame as counter rows, empty before the first:
/// `sim_frame_ns`, `sim_frame_<step>_ns` for every step and
/// the rows beyond the steps (`sim_frame_loop_<item>_ns`,
/// `sim_frame_hook_<feature>_<label>_ns`, `sim_frame_thread_<id>_ns`,
/// `sim_frame_kernel_ns`) and
/// `sim_frame_other_ns`. All of them sum to `sim_frame_ns`.
pub fn counts(r: &Rows) -> Vec<(String, f64)> {
    if r.frames == 0 {
        return Vec::new();
    }
    let per = |ns: u64| ns as f64 / r.frames as f64;
    let mut out = vec![("sim_frame_ns".to_owned(), per(r.frame_ns))];
    out.extend(STEPS.iter().map(|&s| (format!("sim_frame_{}_ns", s.name()), per(r.step(s)))));
    out.extend(r.extra.iter().map(|&(k, ns)| (k.row(), per(ns))));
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
    fn loop_hook_and_thread_rows_sum_with_the_steps_and_other_to_the_frame() {
        let t0 = Instant::now();
        let mut l = Ledger::new();
        l.begin_frame(t0);
        l.add(Step::Tick, 10_000_000);
        l.add_row(Key::Loop("input"), 1_000_000);
        l.add_row(Key::Loop("sound"), 2_000_000);
        l.add_row(Key::Loop("input"), 500_000);
        l.add_row(Key::Hook("flare_store_enter"), 700_000);
        l.add_row(Key::Thread(5), 3_000_000);
        l.begin_frame(at(t0, 33));
        let c = counts(&l.rows());
        assert_eq!(get(&c, "sim_frame_loop_input_ns"), 1_500_000.0);
        assert_eq!(get(&c, "sim_frame_loop_sound_ns"), 2_000_000.0);
        assert_eq!(get(&c, "sim_frame_hook_flare_store_enter_ns"), 700_000.0);
        assert_eq!(get(&c, "sim_frame_thread_5_ns"), 3_000_000.0);
        assert_eq!(get(&c, "sim_frame_other_ns"), 15_800_000.0);
        let sum: f64 = c.iter().filter(|(n, _)| n != "sim_frame_ns").map(|(_, v)| v).sum();
        assert_eq!(sum, get(&c, "sim_frame_ns"));
    }

    #[test]
    fn a_synthetic_frame_with_known_spans_leaves_only_the_remainder_as_other() {
        let t0 = Instant::now();
        let mut l = Ledger::new();
        l.begin_frame(t0);
        l.add(Step::Tick, 6_900_000);
        l.add(Step::FrameWait, 12_300_000);
        l.add(Step::DrawView, 900_000);
        l.add_row(Key::Loop("input_poll"), 400_000);
        l.add_row(Key::Loop("sound"), 600_000);
        l.add_row(Key::Hook("head_look_publish"), 200_000);
        l.add_row(Key::Thread(9), 300_000);
        l.add_row(Key::Kernel, 1_100_000);
        l.begin_frame(at(t0, 28));
        let r = l.rows();
        let claimed = 6_900_000 + 12_300_000 + 900_000 + 400_000 + 600_000 + 200_000 + 300_000 + 1_100_000;
        assert_eq!(r.other_ns, 28_000_000 - claimed, "other is the remainder only");
        let c = counts(&r);
        assert_eq!(get(&c, "sim_frame_kernel_ns"), 1_100_000.0);
        let sum: f64 = c.iter().filter(|(n, _)| n != "sim_frame_ns").map(|(_, v)| v).sum();
        assert_eq!(sum, 28_000_000.0);
    }

    #[test]
    fn the_other_rows_cannot_claim_more_than_the_steps_left() {
        let t0 = Instant::now();
        let mut l = Ledger::new();
        l.begin_frame(t0);
        l.add(Step::Tick, 8_000_000);
        l.add_row(Key::Loop("a"), 1_500_000);
        l.add_row(Key::Thread(2), 9_000_000);
        l.begin_frame(at(t0, 10));
        let r = l.rows();
        assert_eq!(r.extra(Key::Loop("a")), 1_500_000);
        assert_eq!(r.extra(Key::Thread(2)), 500_000, "clamped to what was left");
        assert_eq!(r.other_ns, 0);
        let all: u64 = r.step_ns.iter().sum::<u64>() + r.extra.iter().map(|(_, n)| n).sum::<u64>() + r.other_ns;
        assert_eq!(all, r.frame_ns);
    }

    #[test]
    fn hooks_by_label_and_other_threads_come_from_the_recorder() {
        use timeline::frame_rows as rows;
        begin_frame(1);
        rows::hook("flare_store_enter", 400_000);
        rows::hook("flare_store_enter", 100_000);
        rows::hook("bots_phantom_pads", 250_000);
        rows::slice(1, 9_000_000); // the frame's own thread: not a row
        rows::slice(7, 2_000_000);
        std::thread::sleep(std::time::Duration::from_millis(12));
        begin_frame(1);
        let r = rows();
        assert_eq!(r.extra(Key::Hook("flare_store_enter")), 500_000);
        assert_eq!(r.extra(Key::Hook("bots_phantom_pads")), 250_000);
        assert_eq!(r.extra(Key::Thread(7)), 2_000_000);
        assert_eq!(r.extra(Key::Thread(1)), 0);
    }

    #[test]
    fn the_open_step_is_the_threads_until_its_timer_drops() {
        assert_eq!(current_step(), None);
        {
            let _t = time(Step::Gather);
            assert_eq!(current_step(), Some(Step::Gather));
            assert_eq!(std::thread::spawn(current_step).join().unwrap(), None, "another thread's");
        }
        assert_eq!(current_step(), None);
    }

    #[test]
    fn default_rows_start_every_step_at_zero() {
        let rows = Rows::default();
        assert_eq!(rows, Ledger::new().rows);
        for &step in STEPS.iter() {
            assert_eq!(rows.step(step), 0);
        }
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
