//! The bake's GPU share (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "Rebake from the game"): how much of the device a bake takes while the
//! game draws on the same GPU.
//!
//! Metal gives a process no GPU priority through wgpu, so a bake beside the
//! game is paced instead. [`GpuShare::Menu`] (`--gpu-share menu`, the
//! launch rebuild behind a menu) paces too, but for speed: [`Budget::MENU`]
//! pieces of about 4 ms at an 80% duty, held only while the menu's frames
//! pass 50 ms, so no submission holds the device for a menu frame. [`GpuShare::Full`] (the default, a standalone
//! `h2 lighting lightmaps`) submits as the bake always has. Under
//! [`GpuShare::Low`] (`--gpu-share low`, which the game's rebake passes)
//! every submission goes through [`submit`]:
//!
//! ```text
//!  gate ──> the game's frame time over its budget? wait (20 ms steps), at
//!           most Budget::max_hold, then run one piece anyway
//!  submit one piece ──> wait for it ──> busy = submit to done
//!  rest busy x (1 - duty) / duty ──> the device is the game's again
//! ```
//!
//! A piece is a few rays, paths or sum rows ([`piece`]): each [`Kind`] has
//! a [`Sizer`] that learns its cost a item and sizes the next piece to
//! [`Budget::target`] of device time. One paced submission runs at a time
//! in the process. Small traces run on the CPU ([`prefer_cpu`]).
//!
//! The game says when it is under pressure: it writes its recent frame
//! interval and its interval before the bake to the file `H2_BAKE_PRESSURE`
//! names ([`Pressure`]; `agent_proto::rebake::pressure_line` writes it),
//! and [`Gate`] holds the bake while the game is over budget.
//!
//! Progress ([`span`], [`progress`]) is printed at either share once
//! [`configure`] ran, as `lightmaps: progress P%, about S s left`, which the
//! game's rebake and Studio's `lighting.status` read.
//! Every piece is the same work the whole submission did, so a paced bake
//! writes the same bundle; only [`prefer_cpu`]'s traces take the CPU walk,
//! which agrees with the device's to float ties (`flat::Scene::closest`).
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The environment variable naming the game's pressure file.
pub const PRESSURE_ENV: &str = "H2_BAKE_PRESSURE";

/// How much of the GPU a bake takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GpuShare {
    /// All of it: submissions as large as the memory profile holds.
    #[default]
    Full,
    /// A small duty cycle in small pieces, held while the game is over
    /// budget: a bake beside the running game.
    Low,
    /// Most of the device in pieces of a few ms: a bake behind a menu,
    /// which draws little. Held only while the menu's frames pass
    /// [`Budget::hold_over_ms`].
    Menu,
}

impl GpuShare {
    pub const ALL: [GpuShare; 3] = [GpuShare::Full, GpuShare::Low, GpuShare::Menu];

    /// The word `--gpu-share` takes.
    pub const fn name(self) -> &'static str {
        match self {
            GpuShare::Full => "full",
            GpuShare::Low => "low",
            GpuShare::Menu => "menu",
        }
    }

    /// The pacing numbers the share runs under; `None` unpaced.
    pub const fn budget(self) -> Option<Budget> {
        match self {
            GpuShare::Full => None,
            GpuShare::Low => Some(Budget::LOW),
            GpuShare::Menu => Some(Budget::MENU),
        }
    }

    pub fn parse(s: &str) -> Option<GpuShare> {
        GpuShare::ALL.into_iter().find(|g| g.name().eq_ignore_ascii_case(s.trim()))
    }
}

impl std::fmt::Display for GpuShare {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// [`GpuShare::Low`]'s numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    /// Device time a piece aims at.
    pub target: Duration,
    /// The share of wall time the device is the bake's: each piece is
    /// followed by a rest of `busy x (1 - duty) / duty`.
    pub duty: f32,
    /// The most the share rises to while the game's frame time stays under
    /// its target ([`adapt_duty`]), and the step of each rise (one piece).
    pub duty_max: f32,
    pub duty_step: f32,
    /// The longest the gate holds before one piece runs anyway, and after
    /// which the game's frame time, still over with the bake idle, is
    /// taken as the game's own ([`Gate`]).
    pub max_hold: Duration,
    /// A pressure file older than this says nothing (the game stopped
    /// writing it).
    pub stale: Duration,
    /// How often the gate reads the file while it holds.
    pub poll: Duration,
    /// Traces of at most this many rays run on the CPU ([`prefer_cpu`]).
    pub small: usize,
    /// The longest rest after one piece.
    pub rest_max: Duration,
    /// When set, the game is over budget once its recent frame interval
    /// passes this many ms, whatever it was before the bake; `None`: a
    /// fifth and 2 ms over the interval before the bake ([`over_budget`]).
    pub hold_over_ms: Option<f32>,
}

impl Budget {
    /// About 1.5 ms of device time a piece, 12% of the wall: at most one or
    /// two pieces in a 60 Hz frame, 2 to 3 ms of it.
    pub const LOW: Budget = Budget {
        target: Duration::from_micros(1500),
        duty: 0.12,
        duty_max: 0.5,
        duty_step: 0.01,
        max_hold: Duration::from_secs(1),
        stale: Duration::from_secs(2),
        poll: Duration::from_millis(20),
        small: 4096,
        rest_max: Duration::from_secs(2),
        hold_over_ms: None,
    };

    /// About 4 ms of device time a piece, 80% of the wall: a menu frame
    /// waits behind at most one piece and a ~1 ms rest, so it keeps 30 fps
    /// with room, and the bake runs near its unpaced speed. The gate holds
    /// only when frames pass 50 ms, and for at most a quarter second.
    pub const MENU: Budget = Budget {
        target: Duration::from_millis(4),
        duty: 0.8,
        duty_max: 0.8,
        duty_step: 0.0,
        max_hold: Duration::from_millis(250),
        stale: Duration::from_secs(2),
        poll: Duration::from_millis(20),
        small: 1024,
        rest_max: Duration::from_millis(250),
        hold_over_ms: Some(50.0),
    };

    /// Whether a recent frame interval is over this budget, given the
    /// interval before the bake.
    pub fn over(&self, recent_ms: f32, baseline_ms: f32) -> bool {
        match self.hold_over_ms {
            Some(limit) => recent_ms > limit,
            None => over_budget(recent_ms, baseline_ms),
        }
    }
}

/// What a submission's pieces are counted in: each has its own cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Rays through the compute tracer (`gpu::Tracer`).
    Rays,
    /// Paths of a pass (`gpu_paths`): three bounces and shadow rays each.
    Paths,
    /// Rows of the device's sums and filter (`gpu_sums`).
    Rows,
    /// A submission that is not split (a page's receivers drawn, an
    /// upload): paced, not sized.
    Whole,
}

impl Kind {
    #[cfg(test)]
    const ALL: [Kind; 4] = [Kind::Rays, Kind::Paths, Kind::Rows, Kind::Whole];

    fn index(self) -> usize {
        self as usize
    }

    /// The first piece, before any is timed: about a millisecond on an M1.
    pub const fn start(self) -> usize {
        match self {
            Kind::Rays => 32 << 10,
            Kind::Paths => 4 << 10,
            Kind::Rows => 64 << 10,
            Kind::Whole => usize::MAX,
        }
    }

    /// The smallest piece: below it the submission's own cost dominates.
    pub const fn min(self) -> usize {
        match self {
            Kind::Rays => 1 << 10,
            Kind::Paths => 256,
            Kind::Rows => 4 << 10,
            Kind::Whole => 1,
        }
    }
}

/// A submission's own cost (encode, submit, the wait's wake), taken off a
/// piece's time before its cost a item is learnt.
pub const OVERHEAD: Duration = Duration::from_micros(300);

/// One [`Kind`]'s cost a item, learnt from the pieces timed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sizer {
    ns_per_item: Option<f64>,
}

impl Sizer {
    /// The next piece: `target` of device time at the cost learnt, within
    /// the kind's least and `full`.
    pub fn piece(&self, kind: Kind, target: Duration, full: usize) -> usize {
        let want = match self.ns_per_item {
            None => kind.start(),
            Some(ns) => (target.as_nanos() as f64 / ns.max(1e-3)).min(usize::MAX as f64) as usize,
        };
        want.max(kind.min()).min(full.max(1))
    }

    /// A piece of `items` took `busy`, submit to done. A dearer piece is
    /// believed at once (the game's frames may be on the device too); a
    /// cheaper one moves the cost a third of the way, so pieces grow slowly.
    pub fn observe(&mut self, items: usize, busy: Duration) {
        if items == 0 {
            return;
        }
        let b = busy.as_nanos() as f64;
        let work = (b - OVERHEAD.as_nanos() as f64).max(b * 0.25);
        let ns = work / items as f64;
        self.ns_per_item = Some(match self.ns_per_item {
            Some(old) if ns < old => old + (ns - old) * 0.3,
            _ => ns,
        });
    }
}

/// The rest after a piece that kept the device `busy`, so the bake's share
/// of the wall stays `duty`.
pub fn rest_after(busy: Duration, duty: f32, max: Duration) -> Duration {
    let duty = f64::from(duty.clamp(0.01, 1.0));
    busy.mul_f64((1.0 - duty) / duty).min(max)
}

/// The game's frame times, as its rebake writes them: one line,
/// `h2-bake-pressure <written unix ms> <recent ms|-> <baseline ms|->`.
/// `recent` is the game's frame interval over the last half second (or the
/// time since its last frame, if longer); `baseline` its interval before
/// the bake began. `-` where the game drew no frames to say it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pressure {
    pub written_ms: u64,
    pub recent_ms: Option<f32>,
    pub baseline_ms: Option<f32>,
}

impl Pressure {
    pub const TAG: &'static str = "h2-bake-pressure";

    pub fn parse(s: &str) -> Option<Pressure> {
        let mut w = s.split_whitespace();
        if w.next()? != Self::TAG {
            return None;
        }
        let written_ms = w.next()?.parse().ok()?;
        let ms = |v: &str| if v == "-" { Some(None) } else { v.parse::<f32>().ok().filter(|x| x.is_finite()).map(Some) };
        let recent_ms = ms(w.next()?)?;
        let baseline_ms = ms(w.next()?)?;
        Some(Pressure { written_ms, recent_ms, baseline_ms })
    }
}

/// Whether a frame interval of `recent_ms` is over the budget a game whose
/// interval was `baseline_ms` before the bake has: a fifth longer and 2 ms.
pub fn over_budget(recent_ms: f32, baseline_ms: f32) -> bool {
    recent_ms > baseline_ms * 1.2 + 2.0
}

/// The duty after a piece, from the game's frame times (`p`, read now): the
/// share rises by [`Budget::duty_step`] a piece, to [`Budget::duty_max`],
/// while the game's recent frame interval is within 5% (and half a ms) of
/// the interval it had before the bake; it holds between that and
/// [`over_budget`]; and it drops to the floor, [`Budget::duty`], the
/// moment frames slip over budget. With no fresh reading it stays at the
/// floor: a game that says nothing is not known to have room.
pub fn adapt_duty(duty: f32, p: Option<&Pressure>, now_ms: u64, b: &Budget) -> f32 {
    let Some(p) = p.filter(|p| now_ms.saturating_sub(p.written_ms) <= b.stale.as_millis() as u64) else {
        return b.duty;
    };
    let Some(recent) = p.recent_ms else { return b.duty };
    let Some(base) = p.baseline_ms.or(b.hold_over_ms.map(|_| recent)) else { return b.duty };
    if b.over(recent, base) {
        b.duty
    } else if recent <= base * 1.05 + 0.5 {
        (duty + b.duty_step).clamp(b.duty, b.duty_max)
    } else {
        duty.clamp(b.duty, b.duty_max)
    }
}

/// Whether the bake runs its next piece or waits for the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Run,
    Wait,
}

/// The gate before each piece. It holds while the game's recent frame
/// interval is over budget, at most [`Budget::max_hold`]; a game still
/// over after that with the bake idle is slow on its own, so its recent
/// interval becomes the baseline (until it is back under the first one).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gate {
    rebased: Option<f32>,
}

impl Gate {
    /// `p` the file read now (`None`: none or unreadable), `held` how long
    /// this piece has waited.
    pub fn verdict(&mut self, p: Option<&Pressure>, now_ms: u64, held: Duration, b: &Budget) -> Verdict {
        let Some(p) = p.filter(|p| now_ms.saturating_sub(p.written_ms) <= b.stale.as_millis() as u64) else {
            return Verdict::Run;
        };
        let Some(recent) = p.recent_ms else { return Verdict::Run };
        // An absolute limit needs no baseline: the game's own pace is no one's but its.
        if b.hold_over_ms.is_some() {
            return if b.over(recent, 0.0) && held < b.max_hold { Verdict::Wait } else { Verdict::Run };
        }
        let Some(first) = p.baseline_ms else { return Verdict::Run };
        if !over_budget(recent, first) {
            self.rebased = None;
            return Verdict::Run;
        }
        let baseline = self.rebased.unwrap_or(first).max(first);
        if !over_budget(recent, baseline) {
            return Verdict::Run;
        }
        if held >= b.max_hold {
            self.rebased = Some(recent);
            return Verdict::Run;
        }
        Verdict::Wait
    }

    /// The baseline the gate holds to now, when the game's own frame time
    /// replaced the file's.
    pub fn rebased(&self) -> Option<f32> {
        self.rebased
    }
}

/// The share of the whole bake a fraction `f` of the innermost of `spans`
/// is: each span is a part of the one around it.
pub fn within(spans: &[(f32, f32)], f: f32) -> f32 {
    spans.iter().rev().fold(f.clamp(0.0, 1.0), |f, &(lo, hi)| lo + (hi - lo) * f)
}

/// The time left at a steady rate: `elapsed` for `frac` of the work.
/// `None` before 2% (too little to say).
pub fn left(elapsed: Duration, frac: f32) -> Option<Duration> {
    (frac >= 0.02).then(|| elapsed.mul_f64(f64::from((1.0 - frac.min(1.0)) / frac)))
}

/// The progress line the game's rebake reads.
pub fn progress_line(frac: f32, left: Option<Duration>) -> String {
    let pct = (frac.clamp(0.0, 1.0) * 100.0).floor() as u32;
    match left {
        Some(l) => format!("lightmaps: progress {pct}%, about {} s left", l.as_secs()),
        None => format!("lightmaps: progress {pct}%"),
    }
}

/// How often the progress line is printed at most.
const SAY_EVERY: Duration = Duration::from_secs(2);

/// The process's pacing under [`GpuShare::Low`].
struct Pacer {
    budget: Budget,
    pressure: Option<PathBuf>,
    sizers: [Sizer; 4],
    gate: Gate,
    /// The share now ([`adapt_duty`]).
    duty: f32,
    /// Pieces, device time, rest and time held for the game, this BSP.
    pieces: u64,
    busy: Duration,
    rested: Duration,
    held: Duration,
}

static PACER: Mutex<Option<Pacer>> = Mutex::new(None);

/// One finished group, before stitching across pages. Counts refer to
/// this BSP and tier only and exclude pages carried from an older bundle.
pub struct PageGroup<'a> {
    pub bsp: u16,
    pub tier: crate::Tier,
    pub pages: &'a [level_packs::lightmap_bundle::Page],
    /// Pages finished before this group.
    pub before: usize,
    pub total: usize,
}

/// A bake's progress, kept at either share once [`configure`] ran.
struct Progress {
    /// The spans, outermost first, the bake's fraction so far, when this
    /// BSP began and when the line was last printed.
    spans: Vec<(f32, f32)>,
    frac: f32,
    begun: Instant,
    said: Option<Instant>,
    on_pages: Option<fn(PageGroup<'_>)>,
}

static PROGRESS: Mutex<Option<Progress>> = Mutex::new(None);

fn progress_state<T>(f: impl FnOnce(&mut Option<Progress>) -> T) -> T {
    f(&mut PROGRESS.lock().unwrap_or_else(|e| e.into_inner()))
}
/// One paced submission at a time in the process, so the duty cycle is the
/// whole bake's, whichever thread submits.
static TURN: Mutex<()> = Mutex::new(());

fn pacer<T>(f: impl FnOnce(&mut Option<Pacer>) -> T) -> T {
    f(&mut PACER.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Sets the process's share: `Low` and `Menu` pace every submission after it, with
/// the game's pressure read from `pressure`; `Full` stops the pacing.
/// Either share prints the progress line.
pub fn configure(share: GpuShare, pressure: Option<PathBuf>) {
    progress_state(|p| {
        *p = Some(Progress {
            spans: Vec::new(),
            frac: 0.0,
            begun: Instant::now(),
            said: None,
            on_pages: None,
        });
    });
    pacer(|p| {
        *p = share.budget().map(|budget| Pacer {
            budget,
            pressure,
            sizers: [Sizer::default(); 4],
            gate: Gate::default(),
            duty: budget.duty,
            pieces: 0,
            busy: Duration::ZERO,
            rested: Duration::ZERO,
            held: Duration::ZERO,
        });
    });
}

/// [`configure`] from `--gpu-share` and [`PRESSURE_ENV`].
pub fn configure_from_env(share: GpuShare) {
    let pressure = std::env::var_os(PRESSURE_ENV).filter(|v| !v.is_empty()).map(PathBuf::from);
    configure(share, pressure);
}

/// Request page updates after [`configure`], until the next configuration.
pub fn on_pages(report: fn(PageGroup<'_>)) {
    progress_state(|p| {
        if let Some(p) = p {
            p.on_pages = Some(report);
        }
    });
}

pub(crate) fn page_reporter() -> Option<fn(PageGroup<'_>)> {
    progress_state(|p| p.as_ref()?.on_pages)
}

/// Whether submissions are paced.
pub fn paced() -> bool {
    pacer(|p| p.is_some())
}

/// The next piece of a `kind` submission of `full` items: `full` itself
/// unpaced.
pub fn piece(kind: Kind, full: usize) -> usize {
    pacer(|p| match p {
        Some(p) if kind != Kind::Whole => p.sizers[kind.index()].piece(kind, p.budget.target, full),
        _ => full,
    })
}

/// Whether a trace of `rays` rays runs on the CPU: paced, and small.
pub fn prefer_cpu(rays: usize) -> bool {
    pacer(|p| p.as_ref().is_some_and(|p| rays <= p.budget.small))
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn read_pressure(path: &std::path::Path) -> Option<Pressure> {
    Pressure::parse(&std::fs::read_to_string(path).ok()?)
}

/// One submission of `items` of `kind`, `submit` making it. Unpaced it is
/// submitted and returned. Paced, the gate waits for the game first, the
/// submission is waited for, timed into the kind's [`Sizer`], and followed
/// by its rest; one at a time in the process.
pub fn submit(
    device: &wgpu::Device,
    kind: Kind,
    items: usize,
    submit: impl FnOnce() -> wgpu::SubmissionIndex,
) -> wgpu::SubmissionIndex {
    let Some((budget, pressure)) = pacer(|p| p.as_ref().map(|p| (p.budget, p.pressure.clone()))) else {
        return submit();
    };
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let waited = Instant::now();
    let mut last: Option<Pressure> = None;
    if let Some(path) = &pressure {
        loop {
            let read = read_pressure(path);
            last = read;
            let verdict = pacer(|p| p.as_mut().map(|p| p.gate.verdict(read.as_ref(), now_ms(), waited.elapsed(), &budget)));
            if verdict != Some(Verdict::Wait) {
                break;
            }
            std::thread::sleep(budget.poll);
        }
    }
    let held = waited.elapsed();
    let started = Instant::now();
    let index = submit();
    device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(index.clone()),
            timeout: None,
        })
        .expect("wait for the light bake's paced submission");
    let busy = started.elapsed();
    let duty = pacer(|p| {
        p.as_mut().map_or(budget.duty, |p| {
            if pressure.is_some() {
                p.duty = adapt_duty(p.duty, last.as_ref(), now_ms(), &budget);
            }
            p.duty
        })
    });
    let rest = rest_after(busy, duty, budget.rest_max);
    pacer(|p| {
        if let Some(p) = p.as_mut() {
            if kind != Kind::Whole {
                p.sizers[kind.index()].observe(items, busy);
            }
            p.pieces += 1;
            p.busy += busy;
            p.rested += rest;
            p.held += held;
        }
    });
    std::thread::sleep(rest);
    index
}

/// Starts a BSP's progress at 0 and its clock.
pub fn begin() {
    progress_state(|p| {
        if let Some(p) = p.as_mut() {
            p.spans.clear();
            p.frac = 0.0;
            p.begun = Instant::now();
            p.said = None;
        }
    });
    pacer(|p| {
        if let Some(p) = p.as_mut() {
            p.pieces = 0;
            p.busy = Duration::ZERO;
            p.rested = Duration::ZERO;
            p.held = Duration::ZERO;
            p.sizers = [Sizer::default(); 4];
        }
    });
}

/// A part of the progress, `lo..hi` of the part around it, until dropped.
#[must_use = "the span ends when dropped"]
pub struct Span(bool);

/// [`progress`] inside the guard counts within `lo..hi` of the span
/// around it (the whole BSP at the top).
pub fn span(lo: f32, hi: f32) -> Span {
    Span(progress_state(|p| {
        let lo = if lo.is_nan() { 0.0 } else { lo.clamp(0.0, 1.0) };
        let hi = if hi.is_nan() { lo } else { hi.clamp(lo, 1.0) };
        p.as_mut().map(|p| p.spans.push((lo, hi))).is_some()
    }))
}

impl Drop for Span {
    fn drop(&mut self) {
        if self.0 {
            // The span's end is reached however its counts went.
            progress(1, 1);
            progress_state(|p| {
                if let Some(p) = p.as_mut() {
                    p.spans.pop();
                }
            });
        }
    }
}

/// `done` of `total` of the innermost span: the progress line is printed
/// when it moved and the last is [`SAY_EVERY`] old.
pub fn progress(done: usize, total: usize) {
    let line = progress_state(|p| {
        let p = p.as_mut()?;
        let f = if total == 0 { 1.0 } else { done as f32 / total as f32 };
        p.frac = p.frac.max(within(&p.spans, f));
        if p.said.is_some_and(|s| s.elapsed() < SAY_EVERY) {
            return None;
        }
        p.said = Some(Instant::now());
        Some(progress_line(p.frac, left(p.begun.elapsed(), p.frac)))
    });
    if let Some(line) = line {
        println!("{line}");
    }
}

/// The paced BSP's totals, for its phase line; `None` unpaced.
pub fn summary() -> Option<String> {
    pacer(|p| {
        let p = p.as_ref()?;
        Some(format!(
            "gpu share low: {} pieces, device {:.1} s, rested {:.1} s, held for the game {:.1} s{}",
            p.pieces,
            p.busy.as_secs_f64(),
            p.rested.as_secs_f64(),
            p.held.as_secs_f64(),
            p.gate.rebased().map_or(String::new(), |b| format!(", game baseline taken as {b:.1} ms"))
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn the_share_parses_by_name_and_full_is_the_default() {
        assert_eq!(GpuShare::default(), GpuShare::Full);
        for g in GpuShare::ALL {
            assert_eq!(GpuShare::parse(g.name()), Some(g));
        }
        assert_eq!(GpuShare::parse(" LOW "), Some(GpuShare::Low));
        assert_eq!(GpuShare::parse("half"), None);
    }

    /// The rest keeps the device's share at the duty: 1.5 ms busy at 12%
    /// rests 11 ms, so busy over busy and rest is the duty.
    #[test]
    fn the_rest_holds_the_duty_cycle() {
        let b = Budget::LOW;
        for busy in [Duration::from_micros(200), Duration::from_micros(1500), MS(5)] {
            let rest = rest_after(busy, b.duty, b.rest_max);
            let share = busy.as_secs_f64() / (busy + rest).as_secs_f64();
            assert!((share - f64::from(b.duty)).abs() < 1e-3, "{busy:?}: {share}");
        }
        let rest = rest_after(Duration::from_micros(1500), 0.12, b.rest_max).as_micros() as i64;
        assert!((rest - 11_000).abs() <= 1, "{rest}");
        // A piece that could not be split still rests, up to the cap.
        assert_eq!(rest_after(Duration::from_secs(1), b.duty, b.rest_max), b.rest_max);
        // Full duty never rests.
        assert_eq!(rest_after(MS(3), 1.0, b.rest_max), Duration::ZERO);
        // Over a 60 Hz frame the bake takes at most two pieces: 2 to 3 ms.
        let cycle = b.target + rest_after(b.target, b.duty, b.rest_max);
        let per_frame = (Duration::from_micros(16_667).as_secs_f64() / cycle.as_secs_f64()).ceil();
        assert!(per_frame <= 2.0 && b.target.mul_f64(per_frame) <= MS(3), "{cycle:?}");
    }

    /// The first piece is the kind's start; then the piece takes the target
    /// at the cost learnt, within the least and the work left.
    #[test]
    fn pieces_are_sized_to_the_target() {
        let t = Budget::LOW.target;
        let mut s = Sizer::default();
        assert_eq!(s.piece(Kind::Rays, t, 1 << 20), Kind::Rays.start());
        assert_eq!(s.piece(Kind::Rays, t, 100), 100, "never more than is left");
        // 32 Ki rays in 2.3 ms: 2 ms of work, about 61 ns a ray: 1.5 ms is ~24 Ki.
        s.observe(32 << 10, Duration::from_micros(2300));
        let n = s.piece(Kind::Rays, t, 1 << 20);
        assert!((23_000..26_000).contains(&n), "{n}");
        // A far dearer piece (the game on the device too) is believed at once.
        s.observe(n, MS(20));
        let small = s.piece(Kind::Rays, t, 1 << 20);
        assert!(small < n / 10, "{small}");
        // A cheaper one grows the piece slowly, not back in one step.
        s.observe(small, Duration::from_micros(400));
        let grown = s.piece(Kind::Rays, t, 1 << 20);
        assert!(grown > small && grown < n, "{small} -> {grown}");
        // Never under the kind's least, however dear.
        s.observe(1, Duration::from_secs(1));
        assert_eq!(s.piece(Kind::Paths, t, 1 << 20), Kind::Paths.min());
        // An empty piece teaches nothing.
        let before = s;
        s.observe(0, MS(5));
        assert_eq!(s, before);
    }

    #[test]
    fn the_pressure_line_reads_and_refuses_what_is_not_one() {
        let p = Pressure::parse("h2-bake-pressure 1700000000123 41.5 16.7\n").unwrap();
        assert_eq!(p, Pressure { written_ms: 1_700_000_000_123, recent_ms: Some(41.5), baseline_ms: Some(16.7) });
        let p = Pressure::parse("h2-bake-pressure 5 - -").unwrap();
        assert_eq!((p.recent_ms, p.baseline_ms), (None, None));
        for bad in ["", "h2-bake-pressure", "other 5 1 1", "h2-bake-pressure x 1 1", "h2-bake-pressure 5 1", "h2-bake-pressure 5 NaN 1"] {
            assert_eq!(Pressure::parse(bad), None, "{bad}");
        }
    }

    /// The share rises while frames hold their pace, stops rising in the
    /// grey zone, and falls to the floor when frames slip or the game is
    /// silent.
    #[test]
    fn the_duty_rises_with_headroom_and_drops_when_frames_slip() {
        let b = Budget::LOW;
        let now = 10_000;
        let mut duty = b.duty;
        for _ in 0..100 {
            duty = adapt_duty(duty, Some(&at(16.7, 16.7)), now, &b);
        }
        assert_eq!(duty, b.duty_max, "rises to the ceiling, no further");
        let grey = adapt_duty(0.3, Some(&at(18.5, 16.7)), now, &b);
        assert_eq!(grey, 0.3, "between target and budget it holds");
        assert!(over_budget(25.0, 16.7));
        assert_eq!(adapt_duty(0.4, Some(&at(25.0, 16.7)), now, &b), b.duty, "slipping frames drop it to the floor");
        assert_eq!(adapt_duty(0.4, None, now, &b), b.duty, "no reading, no headroom");
        let old = Pressure { written_ms: 1, ..at(16.7, 16.7) };
        assert_eq!(adapt_duty(0.4, Some(&old), now, &b), b.duty, "a stale file says nothing");
        let blind = Pressure { recent_ms: None, ..at(16.7, 16.7) };
        assert_eq!(adapt_duty(0.4, Some(&blind), now, &b), b.duty);
        // The rest at the raised share is shorter: 1.5 ms busy at 50% rests 1.5 ms.
        assert_eq!(rest_after(b.target, 0.5, b.rest_max), b.target);
    }

    fn at(recent: f32, baseline: f32) -> Pressure {
        Pressure { written_ms: 10_000, recent_ms: Some(recent), baseline_ms: Some(baseline) }
    }

    /// The gate holds while the game is over budget, runs when it is under,
    /// and says nothing it cannot read holds it.
    #[test]
    fn the_gate_pauses_on_pressure() {
        let b = Budget::LOW;
        let mut g = Gate::default();
        assert_eq!(g.verdict(Some(&at(17.0, 16.7)), 10_050, MS(0), &b), Verdict::Run);
        assert_eq!(g.verdict(Some(&at(40.0, 16.7)), 10_050, MS(0), &b), Verdict::Wait);
        assert_eq!(g.verdict(Some(&at(40.0, 16.7)), 10_050, MS(500), &b), Verdict::Wait);
        // No file, a stale one, or one with no frames: the bake runs.
        assert_eq!(g.verdict(None, 10_050, MS(0), &b), Verdict::Run);
        assert_eq!(g.verdict(Some(&at(40.0, 16.7)), 10_000 + 2_500, MS(0), &b), Verdict::Run);
        let blind = Pressure { recent_ms: None, ..at(0.0, 16.7) };
        assert_eq!(g.verdict(Some(&blind), 10_050, MS(0), &b), Verdict::Run);
        let unknown = Pressure { baseline_ms: None, ..at(40.0, 0.0) };
        assert_eq!(g.verdict(Some(&unknown), 10_050, MS(0), &b), Verdict::Run);
        assert_eq!(g.rebased(), None);
    }

    /// A game still over budget after the longest hold, with the bake idle
    /// all of it, is slow on its own: one piece runs and its interval is the
    /// new baseline, until it is back under the first.
    #[test]
    fn a_game_slow_on_its_own_is_rebased_so_the_bake_moves() {
        let b = Budget::LOW;
        let mut g = Gate::default();
        assert_eq!(g.verdict(Some(&at(33.0, 16.7)), 10_050, b.max_hold, &b), Verdict::Run);
        assert_eq!(g.rebased(), Some(33.0));
        // At its own pace the game is not held for.
        assert_eq!(g.verdict(Some(&at(34.0, 16.7)), 10_050, MS(0), &b), Verdict::Run);
        // Over its new baseline it is.
        assert_eq!(g.verdict(Some(&at(50.0, 16.7)), 10_050, MS(0), &b), Verdict::Wait);
        // Back under the first: the first holds again.
        assert_eq!(g.verdict(Some(&at(16.0, 16.7)), 10_050, MS(0), &b), Verdict::Run);
        assert_eq!(g.rebased(), None);
        assert_eq!(g.verdict(Some(&at(30.0, 16.7)), 10_050, MS(0), &b), Verdict::Wait);
    }

    /// The menu share: pieces of 4 ms, 80% duty, a hold only past 50 ms.
    #[test]
    fn the_menu_budget_takes_most_of_the_device_in_small_pieces() {
        let b = Budget::MENU;
        assert_eq!(GpuShare::parse("menu"), Some(GpuShare::Menu));
        assert_eq!(GpuShare::Menu.budget(), Some(b));
        assert_eq!(GpuShare::Low.budget(), Some(Budget::LOW));
        assert_eq!(GpuShare::Full.budget(), None);
        assert!(b.target <= Duration::from_millis(5), "a piece fits in a frame at 30 fps");
        // Rest after a 4 ms piece at 80%: 1 ms.
        assert_eq!(rest_after(b.target, b.duty, b.rest_max), Duration::from_millis(1));
        // The pieces are sized to the target: 1 us an item makes 4000 items.
        let mut s = Sizer::default();
        s.observe(10_000, Duration::from_micros(10_300));
        assert_eq!(s.piece(Kind::Rays, b.target, 1 << 20), 4000);
        // The duty never rises or falls: it is the floor and the ceiling.
        let now = 10_000;
        assert_eq!(adapt_duty(b.duty, Some(&at(16.7, 16.7)), now, &b), b.duty);
        assert_eq!(adapt_duty(b.duty, Some(&at(80.0, 16.7)), now, &b), b.duty);
    }

    /// The menu gate holds only past 50 ms, whatever the game's baseline,
    /// and runs one piece after the shorter hold.
    #[test]
    fn the_menu_gate_holds_only_for_frames_past_fifty_ms() {
        let b = Budget::MENU;
        let mut g = Gate::default();
        // 40 ms against a 16.7 ms baseline is slow, but under the limit: run.
        assert_eq!(g.verdict(Some(&at(40.0, 16.7)), 10_050, MS(0), &b), Verdict::Run);
        assert_eq!(g.verdict(Some(&at(49.0, 0.0)), 10_050, MS(0), &b), Verdict::Run);
        assert_eq!(g.verdict(Some(&at(60.0, 16.7)), 10_050, MS(0), &b), Verdict::Wait);
        let no_base = Pressure { baseline_ms: None, ..at(60.0, 0.0) };
        assert_eq!(g.verdict(Some(&no_base), 10_050, MS(0), &b), Verdict::Wait, "no baseline needed");
        assert_eq!(g.verdict(Some(&at(60.0, 16.7)), 10_050, b.max_hold, &b), Verdict::Run, "after the hold, one piece runs");
        assert_eq!(g.verdict(None, 10_050, MS(0), &b), Verdict::Run);
        assert_eq!(g.verdict(Some(&at(60.0, 16.7)), 10_000 + 2_500, MS(0), &b), Verdict::Run, "a stale file says nothing");
    }

    #[test]
    fn the_budget_is_a_fifth_and_two_ms_over_the_baseline() {
        assert!(!over_budget(16.7 * 1.2 + 1.9, 16.7));
        assert!(over_budget(16.7 * 1.2 + 2.1, 16.7));
        assert!(over_budget(620.0, 33.3), "the 1.4 fps of an unpaced bake");
    }

    /// Spans nest: a fraction of the inner one is that share of the outer.
    #[test]
    fn progress_spans_nest_and_the_time_left_is_the_rate_so_far() {
        assert_eq!(within(&[], 0.5), 0.5);
        assert!((within(&[(0.4, 1.0)], 0.5) - 0.7).abs() < 1e-6);
        assert!((within(&[(0.4, 1.0), (0.0, 0.2)], 0.5) - 0.46).abs() < 1e-6);
        assert_eq!(within(&[(0.4, 1.0)], 2.0), 1.0);
        assert_eq!(left(Duration::from_secs(10), 0.01), None);
        assert_eq!(left(Duration::from_secs(10), 0.25), Some(Duration::from_secs(30)));
        assert_eq!(left(Duration::from_secs(10), 1.0), Some(Duration::ZERO));
        assert_eq!(progress_line(0.426, Some(Duration::from_secs(310))), "lightmaps: progress 42%, about 310 s left");
        assert_eq!(progress_line(0.01, None), "lightmaps: progress 1%");
    }

    /// The full share keeps progress too, so its bake prints the line.
    #[test]
    fn the_full_share_counts_progress() {
        configure(GpuShare::Full, None);
        begin();
        assert!(!paced());
        {
            let _s = span(0.5, 1.0);
            progress(1, 2);
        }
        let frac = progress_state(|p| p.as_ref().map(|p| p.frac));
        assert_eq!(frac, Some(1.0));
    }

    #[test]
    fn every_kind_but_whole_has_a_start_within_its_least() {
        for k in Kind::ALL {
            assert!(k.min() <= k.start(), "{k:?}");
        }
    }
}
