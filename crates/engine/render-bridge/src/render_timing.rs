//! Exclusive render time by frame, view list and view. The frame entry
//! brackets the render phase on the game thread. The Rust frame runs
//! the inner view clocks through `hooks::render_rows`.
//! See docs/live/sim-bench/notes/gameplay-budget.md for the guest measurements.

use std::sync::{Arc, Mutex};

use guest_layout::points;
use timeline::phase::{self, Phase};

use hooks::{BuildError, Builder, Feature, Manifest};

pub const ID: &str = "render-timing";

/// A timed stage, outermost first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// `render_frame_and_present` itself: the fallback screen, present.
    Frame = 0,
    /// `render_game_views`: view records and cameras.
    GameViews = 1,
    /// `render_views`: begin and end of the frame's drawing, the view loop.
    Views = 2,
    /// `render_game_view`: one view's setup and UI composition.
    GameView = 3,
}

pub const STAGES: usize = Stage::ALL.len();

impl Stage {
    pub const ALL: [Stage; 4] = [Stage::Frame, Stage::GameViews, Stage::Views, Stage::GameView];

    pub fn label(self) -> &'static str {
        match self {
            Stage::Frame => "frame",
            Stage::GameViews => "game_views",
            Stage::Views => "views",
            Stage::GameView => "game_view",
        }
    }
}

/// The render front-end's clocks: guest code and D3D entries, and a count
/// of D3D entries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Now {
    pub guest: u64,
    pub d3d: u64,
    pub d3d_calls: u64,
}

impl Now {
    pub fn new(guest: u64, d3d: u64) -> Self {
        Now {
            guest,
            d3d,
            d3d_calls: 0,
        }
    }
    pub fn with_calls(guest: u64, d3d: u64, d3d_calls: u64) -> Self {
        Now {
            guest,
            d3d,
            d3d_calls,
        }
    }
}

/// Exclusive time of one stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Time {
    pub guest: u64,
    pub d3d: u64,
    /// D3D entries called.
    pub d3d_calls: u64,
}

impl Time {
    pub fn total(&self) -> u64 {
        self.guest + self.d3d
    }
    fn add(&mut self, o: Time) {
        self.guest += o.guest;
        self.d3d += o.d3d;
        self.d3d_calls += o.d3d_calls;
    }
    fn since(now: Now, mark: Now) -> Time {
        Time {
            guest: now.guest.saturating_sub(mark.guest),
            d3d: now.d3d.saturating_sub(mark.d3d),
            d3d_calls: now.d3d_calls.saturating_sub(mark.d3d_calls),
        }
    }
}

/// Exclusive time and calls per observed stage.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    /// Outermost frames left (`render_frame_and_present` returned).
    pub frames: u64,
    /// Exclusive time per [`Stage`].
    pub time: [Time; STAGES],
    pub calls: [u64; STAGES],
}

impl Totals {
    /// All stages: the render front-end's guest time.
    pub fn render_ns(&self) -> u64 {
        self.time.iter().map(|t| t.guest).sum()
    }
    /// D3D entries called from the render front-end.
    pub fn d3d_ns(&self) -> u64 {
        self.time.iter().map(|t| t.d3d).sum()
    }

    fn add(&mut self, o: &Totals) {
        self.frames += o.frames;
        for (a, b) in self.time.iter_mut().zip(o.time) {
            a.add(b);
        }
        for (a, b) in self.calls.iter_mut().zip(o.calls) {
            *a += b;
        }
    }

    /// The log line in milliseconds and calls per frame.
    pub fn line(&self) -> String {
        let n = self.frames.max(1) as f64;
        let ms = |ns: u64| ns as f64 / 1e6 / n;
        let mut s = format!(
            "{} frames; ms/frame render {:.2} d3d {:.2} =",
            self.frames,
            ms(self.render_ns()),
            ms(self.d3d_ns())
        );
        for (i, st) in Stage::ALL.iter().enumerate() {
            let plus = if i == 0 { "" } else { " +" };
            s += &format!(
                "{plus} {} {:.2}",
                st.label(),
                ms(self.time[*st as usize].total())
            );
        }
        s += "; calls/frame";
        for st in &Stage::ALL[1..] {
            s += &format!(" {} {:.1}", st.label(), self.calls[*st as usize] as f64 / n);
        }
        s += "; d3d calls/frame";
        for st in Stage::ALL {
            let c = self.time[st as usize].d3d_calls;
            if c != 0 {
                s += &format!(" {} {:.1}", st.label(), c as f64 / n);
            }
        }
        s
    }
}

/// Only the innermost open stage accrues time.
#[derive(Debug, Default)]
pub struct StageClock {
    stack: Vec<Stage>,
    mark: Now,
    /// Since the last [`take`](Self::take).
    acc: Totals,
}

impl StageClock {
    fn charge_top(&mut self, now: Now) {
        if let Some(&stage) = self.stack.last() {
            self.acc.time[stage as usize].add(Time::since(now, self.mark));
        }
        self.mark = now;
    }

    pub fn enter(&mut self, stage: Stage, now: Now) {
        self.charge_top(now);
        self.stack.push(stage);
        self.acc.calls[stage as usize] += 1;
    }

    /// A guest fault may unwind nested stages without their exit callbacks.
    /// Ignore an unmatched exit. Return true when the stack is empty.
    pub fn leave(&mut self, stage: Stage, now: Now) -> bool {
        let Some(index) = self.stack.iter().rposition(|&open| open == stage) else {
            return self.stack.is_empty();
        };
        self.charge_top(now);
        self.stack.truncate(index);
        if stage == Stage::Frame || self.stack.is_empty() {
            self.acc.frames += 1;
        }
        self.stack.is_empty()
    }

    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    /// What was counted since the last take.
    pub fn take(&mut self) -> Totals {
        std::mem::take(&mut self.acc)
    }
}

type Clock = Arc<dyn Fn() -> Option<Now> + Send + Sync>;

struct State {
    stages: StageClock,
    /// Since the last log line.
    window: Totals,
    /// Since install.
    run: Totals,
    last_log_ns: u64,
    warned_off: bool,
}

/// The feature. See the module docs.
pub struct RenderTiming {
    clock: Clock,
    /// Log a line this often (wall time); `None` for tests.
    log_every_ns: Option<u64>,
    state: Arc<Mutex<State>>,
}

impl Default for RenderTiming {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderTiming {
    /// Reads the frame stats' scope clocks and logs once a second.
    pub fn new() -> Self {
        let mut t = Self::with_clock(Arc::new(|| {
            Some(Now::with_calls(
                phase::scope_ns(Phase::Render)?,
                phase::scope_ns(Phase::D3d)?,
                phase::scope_entries(Phase::D3d)?,
            ))
        }));
        t.log_every_ns = Some(1_000_000_000);
        t
    }

    /// Reads `clock` instead (`None`: not measuring) and never logs.
    pub fn with_clock(clock: Clock) -> Self {
        RenderTiming {
            clock,
            log_every_ns: None,
            state: Arc::new(Mutex::new(State {
                stages: StageClock::default(),
                window: Totals::default(),
                run: Totals::default(),
                last_log_ns: 0,
                warned_off: false,
            })),
        }
    }

    /// Everything counted since install.
    pub fn totals(&self) -> Totals {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let t = s.stages.take();
        s.window.add(&t);
        s.run.add(&t);
        s.run.clone()
    }

    /// Why a machine snapshot must wait (docs/runtime/snapshot/snapshots.md): a
    /// stage is open, between its before and after observers, so the stage
    /// stack (and, for the frame, the frame stats' render scope) is host
    /// state a load could not match. Between frames there is nothing but
    /// counts, which a load only leaves discontinuous.
    pub fn snapshot_live(&self) -> Option<String> {
        stage_live(&self.state)
    }
}

/// [`RenderTiming::snapshot_live`] over the shared state.
fn stage_live(state: &Mutex<State>) -> Option<String> {
    let depth = state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .stages
        .depth();
    (depth != 0).then(|| format!("{depth} render stages are open"))
}

impl Feature for RenderTiming {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "Render front-end timing")
            .off_by_default()
            .doc("docs/live/sim-bench/notes/gameplay-budget.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        use hooks::render_rows::At;
        for (at, stage, enter) in [
            (At::Start, Stage::Views, true),
            (At::View, Stage::GameView, true),
            (At::ViewEnd, Stage::GameView, false),
            (At::End, Stage::Views, false),
        ] {
            let (clock, state) = (Arc::clone(&self.clock), Arc::clone(&self.state));
            let kind = if enter { hooks::Kind::ObserveBefore } else { hooks::Kind::ObserveAfter };
            b.render_row(at, kind, stage.label(), move |_, _| {
                if let Some(now) = clock() {
                    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
                    if enter {
                        state.stages.enter(stage, now);
                    } else {
                        state.stages.leave(stage, now);
                    }
                }
            }).optional();
        }
        for (stage, point) in [
            (Stage::Frame, &points::RENDER_FRAME),
            (Stage::GameViews, &points::RENDER_GAME_VIEWS),
        ] {
            let (clock, state) = (Arc::clone(&self.clock), Arc::clone(&self.state));
            // The frame's clock reads sit outside the scope, where the scope
            // clocks stand still, so the stages add up to the phases.
            let enter = move |_: &hooks::Obs| {
                let now = clock();
                if stage == Stage::Frame {
                    phase::scope_begin(Phase::Render);
                }
                let Some(now) = now else {
                    return;
                };
                let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
                s.stages.enter(stage, now);
            };
            let (clock, state) = (Arc::clone(&self.clock), Arc::clone(&self.state));
            let log_every = self.log_every_ns;
            let leave = move |_: &hooks::Obs| {
                if stage == Stage::Frame {
                    phase::scope_end();
                }
                let now = clock();
                let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
                match now {
                    Some(now) => {
                        if s.stages.leave(stage, now) {
                            let t = s.stages.take();
                            s.window.add(&t);
                            s.run.add(&t);
                            log(&mut s, log_every);
                        }
                    }
                    None if stage == Stage::Frame && log_every.is_some() && !s.warned_off => {
                        s.warned_off = true;
                        logging::debug!(
                            target: "render_timing", "frame stats are off, nothing is measured (set H2_FRAME_STATS=1)"
                        );
                    }
                    None => {}
                }
            };
            let h = b.raw().observe_before(point, stage.label(), enter);
            if stage != Stage::Frame {
                h.optional();
            }
            let h = b.raw().observe_after(point, stage.label(), leave);
            if stage != Stage::Frame {
                h.optional();
            }
        }
        let state = Arc::clone(&self.state);
        b.snapshot(hooks::SnapshotPolicy::forbid_while(move || {
            stage_live(&state)
        }));
        Ok(())
    }
}

fn log(s: &mut State, every: Option<u64>) {
    let Some(every) = every else {
        return;
    };
    let now = timeline::now_ns();
    if s.last_log_ns == 0 {
        s.last_log_ns = now;
        return;
    }
    if now.saturating_sub(s.last_log_ns) < every {
        return;
    }
    s.last_log_ns = now;
    let w = std::mem::take(&mut s.window);
    logging::debug!(target: "render_timing", "{}", w.line());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(t: u64) -> Now {
        Now::new(t, 0)
    }

    #[test]
    fn exclusive_time_per_stage_adds_up_to_the_frame() {
        let mut c = StageClock::default();
        c.enter(Stage::Frame, g(100));
        c.enter(Stage::GameViews, g(101)); // frame 1
        c.enter(Stage::Views, g(103)); // game_views 2
        for v in 0..2u64 {
            let t = 110 + v * 100;
            c.enter(Stage::GameView, g(t)); // views 7, then 10
            assert!(!c.leave(Stage::GameView, g(t + 90)));
        }
        c.leave(Stage::Views, g(300)); // views + 0 (after 210 + 90)
        c.leave(Stage::GameViews, g(301)); // game_views + 1
        assert!(c.leave(Stage::Frame, g(310))); // frame + 9
        let t = c.take();
        assert_eq!(t.frames, 1);
        assert_eq!(t.time.map(|t| t.guest), [10, 3, 17, 180]);
        assert_eq!(t.render_ns(), 210, "the stages are the whole render time");
        assert_eq!(t.calls, [1, 1, 1, 2]);
        assert_eq!(c.take(), Totals::default());
    }

    #[test]
    fn a_snapshot_waits_while_a_stage_is_open() {
        let t = RenderTiming::with_clock(Arc::new(|| Some(Now::new(0, 0))));
        assert_eq!(t.snapshot_live(), None);
        t.state.lock().unwrap().stages.enter(Stage::Frame, g(0));
        t.state.lock().unwrap().stages.enter(Stage::Views, g(1));
        assert_eq!(
            t.snapshot_live().as_deref(),
            Some("2 render stages are open")
        );
        assert!(t.state.lock().unwrap().stages.leave(Stage::Frame, g(2)));
        assert_eq!(t.snapshot_live(), None);
    }

    #[test]
    fn a_stage_that_never_returned_is_unwound_by_its_caller() {
        let mut c = StageClock::default();
        c.enter(Stage::Frame, g(0));
        c.enter(Stage::Views, g(1));
        c.enter(Stage::GameView, g(2));
        // game_view's exit never ran; views returns.
        assert!(!c.leave(Stage::Views, g(10)));
        assert_eq!(c.depth(), 1);
        // An exit with no entry (collection started inside it) is ignored.
        assert!(!c.leave(Stage::GameView, g(11)));
        assert!(c.leave(Stage::Frame, g(12)));
        let t = c.take();
        assert_eq!(t.time[Stage::GameView as usize].guest, 8);
        assert_eq!(t.time[Stage::Frame as usize].guest, 1 + 2);
        assert_eq!(t.frames, 1);
    }

    #[test]
    fn the_line_reports_only_the_observed_stages() {
        let mut c = StageClock::default();
        c.enter(Stage::Frame, g(0));
        c.enter(Stage::GameViews, g(1_000_000));
        c.enter(Stage::Views, g(3_000_000));
        c.enter(Stage::GameView, g(6_000_000));
        let end = Now::with_calls(10_000_000, 500_000, 7);
        c.leave(Stage::GameView, end);
        c.leave(Stage::Views, end);
        c.leave(Stage::GameViews, end);
        c.leave(Stage::Frame, end);
        let frame = c.take();
        let mut window = Totals::default();
        window.add(&frame);
        window.add(&frame);
        assert_eq!(window.d3d_ns(), 1_000_000);
        assert_eq!(
            window.line(),
            "2 frames; ms/frame render 10.00 d3d 0.50 = frame 1.00 + game_views 2.00 + views 3.00 + game_view 4.50; calls/frame game_views 1.0 views 1.0 game_view 1.0; d3d calls/frame game_view 7.0"
        );
    }
}
