//! The World's loading and recovery screen: what is drawn over the World
//! while the game is starting, lost, restarting or gone
//! (docs/apps/studio/game-view.md, "The World's loading and recovery
//! screen").
//!
//! ```text
//! stopped on purpose, no game       ─> Stopped
//! restart due (rest_due)            ─> Restarting {why, restarts, max, backoff, in}
//! exited, not restarting            ─> Crashed    {code, signal, why, tail, log, report}
//! start failed, own game still up   ─> LoadFailed {why}   (the level fell back to the menu)
//! start failed, no game             ─> Failed     {why}
//! link reconnecting                 ─> Reconnecting {why, elapsed, gives_up_in}
//! link lost for good                ─> Lost       {why}
//! retry asked, no game spawned yet  ─> Retrying   {why of the last attempt, elapsed, slow}
//!   (after SLOW with no process it is stalled: Phase::Stalled, Try again on)
//! the package built, no game yet     ─> Building   {package, level, elapsed}
//! own game up, no picture yet       ─> Starting   {steps, elapsed, slow after SLOW}
//! otherwise                         ─> None
//! ```
//!
//! [`state`] is pure: `Play::publish` fills [`Inputs`] once a frame and
//! keeps the answer in `app.pairing.recovery`; the World draws it
//! (`ui::play::recovery`) and `game.status` reports it (`recovery`).

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};

use super::crash_report::CrashReport;
use super::exit::{self, Exited};
use super::with_package::PackageBuild;

/// How long a start runs before the screen says it is slow and what it
/// waits on.
pub const SLOW: Duration = Duration::from_secs(8);
/// How long a lost link is retried before it is given up
/// (`auto::Backoff::expired`).
pub const RECONNECT_FOR: Duration = Duration::from_secs(30);

/// One step of a start, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The game process is spawned.
    Launch,
    /// The game's agent socket answers and the link pairs.
    Connect,
    /// The level loads.
    Load,
    /// The game's first picture of the level.
    Picture,
}

impl Step {
    pub const ALL: [Step; 4] = [Step::Launch, Step::Connect, Step::Load, Step::Picture];

    pub fn id(self) -> &'static str {
        match self {
            Step::Launch => "launch",
            Step::Connect => "connect",
            Step::Load => "load",
            Step::Picture => "picture",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Step::Launch => "Start the game",
            Step::Connect => "Connect to the game",
            Step::Load => "Load the level",
            Step::Picture => "First picture",
        }
    }

    /// What a slow start is waiting on at this step.
    fn waiting_on(self, load: Option<&str>) -> String {
        match self {
            Step::Launch => "the game process to start".into(),
            Step::Connect => "the game to open its agent socket".into(),
            Step::Load => match load {
                Some(load) => format!("the level to load ({load})"),
                None => "the level to load".into(),
            },
            Step::Picture => "the game's first frame of the level".into(),
        }
    }
}

/// Where a start is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Starting {
    pub level: String,
    /// The step under way; those before it are done.
    pub step: Step,
    pub elapsed: Duration,
    /// After [`SLOW`]: what the start is waiting on.
    pub slow: Option<String>,
    /// The load's own progress line, while the level loads.
    pub load: Option<String>,
    /// A reload Studio asked for, not a first start: what the edit changed
    /// that the game takes only at a load (`Play::reload_why`).
    pub reload: Option<String>,
    /// Why the game before this one ended, when it ended on its own.
    pub after: Option<String>,
}

/// The game that ended and was not started again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crashed {
    pub code: Option<i32>,
    pub signal: Option<i32>,
    pub why: String,
    pub tail: Vec<String>,
    pub log: Option<PathBuf>,
    pub report: Option<CrashReport>,
    pub restarts: u32,
    /// The restarts on its own are spent ([`exit::MAX_RESTARTS`]), or the
    /// start was for Play and never reached its level.
    pub gave_up: bool,
}

/// What is drawn over the World.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Recovery {
    #[default]
    None,
    /// The package in front is built into the level, before the game starts
    /// with it (`play::with_package`).
    Building(PackageBuild),
    Starting(Starting),
    Restarting { why: String, restarts: u32, max: u32, backoff: Duration, due_in: Duration },
    Reconnecting { why: String, elapsed: Duration, gives_up_in: Duration },
    /// The link broke and the new one answers: the game is busy (a level
    /// load, a world reload) and is waited for (`play::link_watch`).
    Waiting { why: String, elapsed: Duration, load: Option<String> },
    Lost { why: String },
    Crashed(Box<Crashed>),
    /// The start failed and no game of Studio's runs.
    Failed { why: String },
    /// The start failed while Studio's own game runs on: the level fell
    /// back to the game's menu. The game is alive and may be paired, so
    /// Stop stays on and Reload level ends it and starts the level again.
    LoadFailed { why: String },
    /// Retry was asked and no game has been spawned for it yet: the last
    /// attempt's reason stays until the new start really begins.
    Retrying { why: String, elapsed: Duration, slow: bool },
    /// The World was stopped on purpose: nothing starts it again but Retry.
    Stopped,
}

/// The link as the screen reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LinkPhase {
    #[default]
    Off,
    Connecting,
    Connected,
    Reconnecting { why: String, elapsed: Duration },
    /// Reconnecting, and the new link answers.
    Waiting { why: String, elapsed: Duration },
    Lost(String),
}

/// What [`state`] reads, gathered by `Play::publish`.
#[derive(Clone, Debug, Default)]
pub struct Inputs<'a> {
    /// The level the own game was started on.
    pub level: Option<&'a str>,
    pub exited: Option<&'a Exited>,
    pub restarts: u32,
    /// No later game has shown its picture since that exit.
    pub follows_exit: bool,
    /// How long until the game is started again after an exit.
    pub restart_in: Option<Duration>,
    pub start_failure: Option<&'a str>,
    pub link: LinkPhase,
    /// The own game's process is running.
    pub child: bool,
    pub since_spawn: Option<Duration>,
    pub paired: bool,
    /// The game's load progress while it loads a level.
    pub load: Option<String>,
    /// The game's picture of the level has arrived.
    pub shown: bool,
    /// The World was stopped on purpose (`run::Record::is_stopped`).
    pub stopped: bool,
    /// A retry asked and not yet started (`Play::retrying`): the last
    /// attempt's reason and how long ago it was asked.
    pub retrying: Option<(&'a str, Duration)>,
    /// A reload Studio asked for and not yet shown: what the edit changed
    /// that needs it, and how long ago it was asked.
    pub reloading: Option<(&'a str, Duration)>,
    /// The request the game has not answered, and for how long
    /// (`Link::unanswered`).
    pub unanswered: Option<(&'a str, Duration)>,
    /// The package being built for a start.
    pub building: Option<PackageBuild>,
}

/// What is drawn over the World for `i`.
pub fn state(i: &Inputs<'_>) -> Recovery {
    // A stop on purpose stays stopped: no exit, restart or failure before
    // it is shown, and nothing runs to start again.
    if i.stopped && !i.child && !i.paired {
        return Recovery::Stopped;
    }
    if let Some(due_in) = i.restart_in {
        return Recovery::Restarting {
            why: i.exited.map(|e| e.why.clone()).unwrap_or_else(|| "The game exited".into()),
            restarts: i.restarts,
            max: exit::MAX_RESTARTS,
            backoff: exit::BACKOFF,
            due_in,
        };
    }
    if !i.child && !i.paired
        && let Some(e) = i.exited
    {
        return Recovery::Crashed(Box::new(Crashed {
            code: e.code,
            signal: e.signal,
            why: i.start_failure.map_or_else(|| e.why.clone(), str::to_owned),
            tail: e.tail.clone(),
            log: e.log.clone(),
            report: e.report.clone(),
            restarts: i.restarts,
            gave_up: true,
        }));
    }
    // A start that failed. With Studio's own game still up the level fell
    // back to the menu: the game is alive, not exited.
    if let Some(why) = i.start_failure {
        return if i.child { Recovery::LoadFailed { why: why.to_owned() } } else { Recovery::Failed { why: why.to_owned() } };
    }
    match &i.link {
        LinkPhase::Reconnecting { why, elapsed } => {
            return Recovery::Reconnecting {
                why: why.clone(),
                elapsed: *elapsed,
                gives_up_in: RECONNECT_FOR.saturating_sub(*elapsed),
            };
        }
        LinkPhase::Waiting { why, elapsed } => {
            return Recovery::Waiting { why: why.clone(), elapsed: *elapsed, load: i.load.clone() };
        }
        LinkPhase::Lost(why) => return Recovery::Lost { why: why.clone() },
        _ => {}
    }
    if !i.child && !i.paired
        && let Some(build) = &i.building
    {
        return Recovery::Building(build.clone());
    }
    // Retry asked, no game spawned for it yet: the last reason stays.
    if !i.child && !i.paired
        && let Some((why, elapsed)) = i.retrying
    {
        return Recovery::Retrying { why: why.to_owned(), elapsed, slow: elapsed >= SLOW };
    }
    if i.child && !(i.paired && i.shown) {
        let step = if !i.paired {
            Step::Connect
        } else if i.load.is_some() {
            Step::Load
        } else {
            Step::Picture
        };
        // A reload counts from when it was asked, not from the game's spawn.
        let elapsed = i.reloading.map_or_else(|| i.since_spawn.unwrap_or_default(), |(_, since)| since);
        return Recovery::Starting(Starting {
            level: i.level.unwrap_or("the level").to_owned(),
            step,
            elapsed,
            slow: (elapsed >= SLOW).then(|| step.waiting_on(i.load.as_deref())),
            load: i.load.clone(),
            reload: i.reloading.map(|(what, _)| what.to_owned()),
            after: i.exited.filter(|_| i.follows_exit).map(|e| e.why.clone()),
        });
    }
    Recovery::None
}

impl Recovery {
    /// `game.status`' `recovery`.
    pub fn name(&self) -> &'static str {
        match self {
            Recovery::None => "none",
            Recovery::Building(_) => "building",
            Recovery::Starting(_) => "starting",
            Recovery::Restarting { .. } => "restarting",
            Recovery::Reconnecting { .. } => "reconnecting",
            Recovery::Waiting { .. } => "waiting",
            Recovery::Lost { .. } => "lost",
            Recovery::Crashed(_) => "crashed",
            Recovery::Failed { .. } => "failed",
            Recovery::LoadFailed { .. } => "load_failed",
            Recovery::Retrying { .. } => "retrying",
            Recovery::Stopped => "stopped",
        }
    }

    /// The World's phase this screen stands for. `None` is a World that
    /// is live or has no game: [`phase`] tells which.
    pub fn phase(&self) -> Phase {
        match self {
            Recovery::None => Phase::Idle,
            Recovery::Starting(s) if matches!(s.step, Step::Load | Step::Picture) => Phase::WaitingForMap,
            Recovery::Building(_) | Recovery::Starting(_) => Phase::Starting,
            // A retry that spawned nothing after [`SLOW`] is no start under
            // way: nothing runs, and it may be asked again.
            Recovery::Retrying { slow: true, .. } => Phase::Stalled,
            Recovery::Retrying { .. } => Phase::Starting,
            Recovery::LoadFailed { .. } => Phase::LoadFailed,
            Recovery::Restarting { .. } => Phase::RetryDue,
            Recovery::Reconnecting { .. } | Recovery::Waiting { .. } => Phase::Reconnecting,
            Recovery::Lost { .. } => Phase::Lost,
            Recovery::Crashed(_) | Recovery::Failed { .. } => Phase::Exited,
            Recovery::Stopped => Phase::Stopped,
        }
    }

    /// Why the World is not live, in one line.
    pub fn reason(&self) -> Option<String> {
        match self {
            Recovery::None | Recovery::Building(_) | Recovery::Stopped => None,
            Recovery::Starting(Starting { reload: Some(what), .. }) => Some(format!("reloading because you changed {what}")),
            Recovery::Starting(s) => s.slow.as_ref().map(|w| format!("waiting for {w}")).or_else(|| s.after.clone()),
            Recovery::Restarting { why, .. } | Recovery::Reconnecting { why, .. } | Recovery::Waiting { why, .. } | Recovery::Lost { why } | Recovery::Failed { why }
            | Recovery::LoadFailed { why } | Recovery::Retrying { why, .. } => Some(why.clone()),
            Recovery::Crashed(c) => Some(c.why.clone()),
        }
    }

    pub fn json(&self) -> Value {
        let ms = |d: &Duration| d.as_millis() as u64;
        let mut out = match self {
            Recovery::None => json!({}),
            Recovery::Building(b) => json!({
                "package": b.package,
                "level": b.level,
                "elapsed_ms": ms(&b.elapsed),
            }),
            Recovery::Starting(s) => json!({
                "level": s.level,
                "step": s.step.id(),
                "steps": Step::ALL.iter().map(|step| json!({
                    "id": step.id(),
                    "label": step.label(),
                    "state": step_state(*step, s.step),
                })).collect::<Vec<_>>(),
                "elapsed_ms": ms(&s.elapsed),
                "slow": s.slow,
                "load": s.load,
                "reload": s.reload,
                "after": s.after,
            }),
            Recovery::Restarting { why, restarts, max, backoff, due_in } => json!({
                "why": why,
                "restarts": restarts,
                "max_restarts": max,
                "backoff_ms": ms(backoff),
                "due_in_ms": ms(due_in),
            }),
            Recovery::Reconnecting { why, elapsed, gives_up_in } => json!({
                "why": why,
                "elapsed_ms": ms(elapsed),
                "gives_up_in_ms": ms(gives_up_in),
            }),
            Recovery::Waiting { why, elapsed, load } => json!({
                "why": why,
                "elapsed_ms": ms(elapsed),
                "load": load,
            }),
            Recovery::Lost { why } | Recovery::Failed { why } | Recovery::LoadFailed { why } => json!({"why": why}),
            Recovery::Retrying { why, elapsed, slow } => json!({
                "why": why,
                "elapsed_ms": ms(elapsed),
                "slow": slow,
            }),
            Recovery::Stopped => json!({}),
            Recovery::Crashed(c) => json!({
                "why": c.why,
                "code": c.code,
                "signal": c.signal,
                "restarts": c.restarts,
                "max_restarts": exit::MAX_RESTARTS,
                "gave_up": c.gave_up,
                "log": c.log,
                "tail": c.tail,
                "report": c.report.as_ref().map(CrashReport::json),
            }),
        };
        out["state"] = json!(self.name());
        out
    }
}

/// Where the World is, read from three separate facts: the game process,
/// the link, and the picture. Losing the link is never the game's death:
/// "Broken pipe" is [`Phase::Reconnecting`], not [`Phase::Exited`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// No game, and none asked for.
    #[default]
    Idle,
    /// The process is starting or its socket is not answering yet.
    Starting,
    /// A retry was asked and, after [`SLOW`], no game process has started
    /// for it: nothing runs. Try again and Stop are on.
    Stalled,
    /// Connected, the level is not in yet.
    WaitingForMap,
    /// The level's picture shows.
    Live,
    /// The link dropped; the game may still run. Studio reconnects.
    Reconnecting,
    /// The link was given up on; the game may still run.
    Lost,
    /// The process ended, or the start failed with no game left.
    Exited,
    /// The start failed while the game runs on: the level fell back to
    /// the game's menu. Stop and Reload level are on.
    LoadFailed,
    /// The process ended and its start again is due.
    RetryDue,
    /// Stopped on purpose; nothing starts it but Retry.
    Stopped,
}

impl Phase {
    pub fn id(self) -> &'static str {
        match self {
            Phase::Idle => "idle",
            Phase::Starting => "starting",
            Phase::Stalled => "stalled",
            Phase::WaitingForMap => "waiting_for_map",
            Phase::Live => "live",
            Phase::Reconnecting => "reconnecting",
            Phase::Lost => "lost",
            Phase::Exited => "exited",
            Phase::LoadFailed => "load_failed",
            Phase::RetryDue => "retry_due",
            Phase::Stopped => "stopped",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Phase::Idle => "No game",
            Phase::Starting => "Starting",
            Phase::Stalled => "Nothing started",
            Phase::WaitingForMap => "Waiting for the map",
            Phase::Live => "Live",
            Phase::Reconnecting => "Reconnecting",
            Phase::Lost => "Link lost",
            Phase::Exited => "Exited",
            Phase::LoadFailed => "Level didn't load",
            Phase::RetryDue => "Retry due",
            Phase::Stopped => "Stopped",
        }
    }
}

/// The World's phase: the screen's, or [`Phase::Live`] when nothing is
/// drawn over a game whose level shows.
pub fn phase(i: &Inputs<'_>, r: &Recovery) -> Phase {
    match r {
        // Connected with nothing drawn over the World: the level shows, or
        // the game has not reached it yet.
        Recovery::None if i.paired => if i.shown { Phase::Live } else { Phase::WaitingForMap },
        _ => r.phase(),
    }
}

/// How long a request goes unanswered before the World says the game is
/// not answering.
pub const UNANSWERED: Duration = Duration::from_secs(2);

/// The game has left a request unanswered for [`UNANSWERED`] or more: the
/// World says so over its picture, and why, rather than holding a still
/// frame with no word (docs/apps/studio/game-view.md, "A slow game is
/// waited for").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Busy {
    /// The request it has not answered.
    pub method: String,
    pub elapsed: Duration,
    /// What the game is doing, as far as Studio knows.
    pub why: String,
}

impl Busy {
    /// The line the World draws: "The game hasn't answered for 4 s: it is
    /// reloading the level because you changed Weapons".
    pub fn line(&self) -> String {
        format!("{}: {}", self.short(), self.why)
    }

    /// The line under a card whose title already says why: "The game
    /// hasn't answered for 4 s".
    pub fn short(&self) -> String {
        format!("The game hasn't answered for {}", seconds(self.elapsed))
    }

    pub fn json(&self) -> Value {
        json!({"method": self.method, "elapsed_ms": self.elapsed.as_millis() as u64, "why": self.why})
    }
}

/// Whether the paired game is not answering, and why.
pub fn busy(i: &Inputs<'_>) -> Option<Busy> {
    let (method, elapsed) = i.unanswered.filter(|&(_, d)| d >= UNANSWERED && i.paired)?;
    let why = if let Some((what, _)) = i.reloading {
        format!("it is reloading the level because you changed {what}")
    } else if let Some(load) = &i.load {
        format!("it is loading the level ({load})")
    } else {
        busy_why(method)
    };
    Some(Busy { method: method.to_owned(), elapsed, why })
}

/// What a game that holds `method` unanswered is doing.
fn busy_why(method: &str) -> String {
    use agent_proto::{hot, sim};
    match method {
        sim::method::MAP_RELOAD => "it is reloading the level".into(),
        hot::method::EDIT_COLLISION_COMMIT => {
            "it is rebuilding the level's collision for your edit (a structure activation)".into()
        }
        hot::method::EDIT_BATCH | sim::method::PLACEMENT_EDIT => {
            format!("its game thread has not reached a tick to apply your edit ({method})")
        }
        agent_proto::method::STATUS => "it does not answer its status: its game thread may be stalled".into(),
        _ => format!("it is still working on {method}"),
    }
}

/// `game.status`' `world`: the phase and what the status screen shows
/// with it.
pub fn world_json(phase: Phase, r: &Recovery, run: &super::run::Record, map: Option<&str>) -> Value {
    let current = run.current.as_ref();
    json!({
        "phase": phase.id(),
        "map": current.map(|c| c.map.as_str()).or(map),
        "attempt": current.map_or(0, |c| c.attempt),
        "host": current.map(|c| c.host.as_str()),
        "reason": r.reason(),
        "stopped": run.stopped.is_some(),
        "run": current.map(super::run::Run::json),
        "first_failure": run.first_failure.as_ref().map(super::run::Failure::json),
    })
}

/// `done`, `active` or `pending`: where `step` is with `at` under way.
pub fn step_state(step: Step, at: Step) -> &'static str {
    let pos = |s: Step| Step::ALL.iter().position(|x| *x == s).unwrap_or(0);
    match pos(step).cmp(&pos(at)) {
        std::cmp::Ordering::Less => "done",
        std::cmp::Ordering::Equal => "active",
        std::cmp::Ordering::Greater => "pending",
    }
}

/// "1 s", "12 s", "2 min 5 s": an elapsed time for the screen.
pub fn seconds(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 { format!("{s} s") } else { format!("{} min {} s", s / 60, s % 60) }
}

/// The exit's code or signal in words: "signal 11 (SIGSEGV)", "code 101".
pub fn how(code: Option<i32>, signal: Option<i32>) -> Option<String> {
    match (code, signal) {
        (_, Some(s)) => Some(match exit::signal_name(s) {
            Some(n) => format!("signal {s} ({n})"),
            None => format!("signal {s}"),
        }),
        (Some(c), None) => Some(match exit::crash_name(c) {
            Some(n) => format!("code {c:#010x} ({n})"),
            None => format!("code {c}"),
        }),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn exited() -> Exited {
        Exited::new(None, Some(11), "boot\nthread 'main' panicked at x.rs:1\n", Some(Path::new("/tmp/play-1.log")))
    }

    #[test]
    fn nothing_is_drawn_over_a_shown_picture_or_no_game() {
        assert_eq!(state(&Inputs::default()), Recovery::None);
        let shown = Inputs { child: true, paired: true, shown: true, link: LinkPhase::Connected, ..Default::default() };
        assert_eq!(state(&shown), Recovery::None);
    }

    #[test]
    fn a_start_walks_its_steps_and_says_when_it_is_slow() {
        let mut i = Inputs { level: Some("ascension"), child: true, link: LinkPhase::Connecting, since_spawn: Some(Duration::from_secs(2)), ..Default::default() };
        let Recovery::Starting(s) = state(&i) else { panic!("starting") };
        assert_eq!((s.step, s.slow.as_deref(), s.level.as_str()), (Step::Connect, None, "ascension"));
        assert_eq!((step_state(Step::Launch, s.step), step_state(Step::Load, s.step)), ("done", "pending"));

        i.paired = true;
        i.load = Some("40%".into());
        i.since_spawn = Some(SLOW);
        let Recovery::Starting(s) = state(&i) else { panic!("starting") };
        assert_eq!(s.step, Step::Load);
        assert_eq!(s.slow.as_deref(), Some("the level to load (40%)"));

        i.load = None;
        let Recovery::Starting(s) = state(&i) else { panic!("starting") };
        assert_eq!(s.step, Step::Picture);
        assert_eq!(s.slow.as_deref(), Some("the game's first frame of the level"));
        let v = state(&i).json();
        assert_eq!(v["state"], "starting");
        assert_eq!(v["steps"][2]["state"], "done");
        assert_eq!(v["steps"][3]["state"], "active");
        assert_eq!(v["elapsed_ms"], 8000);
    }

    /// The start after an exit says why the last game ended until this one
    /// shows its picture.
    #[test]
    fn the_start_after_an_exit_keeps_its_reason() {
        let e = exited();
        let mut i = Inputs { exited: Some(&e), follows_exit: true, restarts: 1, child: true, link: LinkPhase::Connecting, ..Default::default() };
        assert_eq!(state(&i).name(), "starting");
        assert_eq!(state(&i).reason(), Some(e.why.clone()));
        assert_eq!(state(&i).json()["after"], e.why.as_str());
        (i.paired, i.shown, i.link) = (true, true, LinkPhase::Connected);
        assert_eq!(state(&i), Recovery::None);
        // A reload hours later is no start after that exit.
        (i.shown, i.follows_exit) = (false, false);
        assert_eq!(state(&i).json()["after"], Value::Null);
    }

    #[test]
    fn an_exit_being_restarted_says_why_the_count_and_the_backoff() {
        let e = exited();
        let i = Inputs { exited: Some(&e), restarts: 1, restart_in: Some(Duration::from_millis(1500)), ..Default::default() };
        let r = state(&i);
        assert_eq!(
            r,
            Recovery::Restarting { why: e.why.clone(), restarts: 1, max: exit::MAX_RESTARTS, backoff: exit::BACKOFF, due_in: Duration::from_millis(1500) }
        );
        let v = r.json();
        assert_eq!((v["state"].as_str(), v["restarts"].as_u64(), v["backoff_ms"].as_u64()), (Some("restarting"), Some(1), Some(2000)));
    }

    #[test]
    fn an_exit_not_restarted_is_a_crash_with_its_signal_log_and_report() {
        let mut e = exited();
        e.report = Some(CrashReport { path: "/r/h2-1.ips".into(), frames: vec!["abort".into()], exception: Some("EXC_CRASH (SIGABRT)".into()) });
        let i = Inputs { exited: Some(&e), restarts: 1, ..Default::default() };
        let Recovery::Crashed(c) = state(&i) else { panic!("crashed") };
        assert_eq!((c.signal, c.code, c.gave_up, c.restarts), (Some(11), None, true, 1));
        assert_eq!(c.tail.last().map(String::as_str), Some("thread 'main' panicked at x.rs:1"));
        let v = Recovery::Crashed(c).json();
        assert_eq!(v["state"], "crashed");
        assert_eq!(v["log"], "/tmp/play-1.log");
        assert_eq!(v["report"]["frames"][0], "abort");
        assert_eq!(how(None, Some(11)).as_deref(), Some("signal 11 (SIGSEGV)"));
        assert_eq!(how(Some(101), None).as_deref(), Some("code 101"));
    }

    #[test]
    fn a_running_game_is_never_shown_as_crashed_by_an_old_exit() {
        let e = exited();
        let i = Inputs { exited: Some(&e), child: true, link: LinkPhase::Connecting, ..Default::default() };
        assert_eq!(state(&i).name(), "starting");
    }

    #[test]
    fn a_failed_start_and_a_lost_link_say_why() {
        let i = Inputs { start_failure: Some("h2 not found"), ..Default::default() };
        assert_eq!(state(&i), Recovery::Failed { why: "h2 not found".into() });
        // A level that fell back to the menu: the game is up, the start
        // failed. That is no exit: the game is alive and paired.
        let i = Inputs { start_failure: Some("menu"), child: true, paired: true, link: LinkPhase::Connected, ..Default::default() };
        assert_eq!(state(&i), Recovery::LoadFailed { why: "menu".into() });
        assert_eq!(phase_of(&i), Phase::LoadFailed);
        assert_eq!(state(&i).json(), json!({"state": "load_failed", "why": "menu"}));
        let i = Inputs { link: LinkPhase::Reconnecting { why: "Broken pipe".into(), elapsed: Duration::from_secs(5) }, ..Default::default() };
        assert_eq!(
            state(&i),
            Recovery::Reconnecting { why: "Broken pipe".into(), elapsed: Duration::from_secs(5), gives_up_in: Duration::from_secs(25) }
        );
        let i = Inputs { link: LinkPhase::Lost("gone".into()), ..Default::default() };
        assert_eq!(state(&i).json(), json!({"state": "lost", "why": "gone"}));
    }

    fn phase_of(i: &Inputs<'_>) -> Phase {
        phase(i, &state(i))
    }

    #[test]
    fn the_phase_comes_from_the_process_the_link_and_the_picture() {
        assert_eq!(phase_of(&Inputs::default()), Phase::Idle);
        let mut i = Inputs { child: true, link: LinkPhase::Connecting, ..Default::default() };
        assert_eq!(phase_of(&i), Phase::Starting);
        i.paired = true;
        i.link = LinkPhase::Connected;
        assert_eq!(phase_of(&i), Phase::WaitingForMap);
        i.shown = true;
        assert_eq!(phase_of(&i), Phase::Live);
        let e = exited();
        let gone = Inputs { exited: Some(&e), ..Default::default() };
        assert_eq!(phase_of(&gone), Phase::Exited);
        let due = Inputs { exited: Some(&e), restart_in: Some(Duration::from_secs(1)), ..Default::default() };
        assert_eq!(phase_of(&due), Phase::RetryDue);
        let lost = Inputs { link: LinkPhase::Lost("gone".into()), child: true, ..Default::default() };
        assert_eq!(phase_of(&lost), Phase::Lost);
    }

    #[test]
    fn a_broken_pipe_is_link_loss_with_the_game_still_running() {
        let i = Inputs {
            child: true,
            link: LinkPhase::Reconnecting { why: "Broken pipe".into(), elapsed: Duration::from_secs(1) },
            ..Default::default()
        };
        // The process is alive: not an exit, not a crash, not a start.
        assert_eq!(phase_of(&i), Phase::Reconnecting);
        assert_eq!(state(&i).reason().as_deref(), Some("Broken pipe"));
        // The link answering again is the next state, with no step between.
        let back = Inputs { child: true, paired: true, shown: true, link: LinkPhase::Connected, ..Default::default() };
        assert_eq!(phase_of(&back), Phase::Live);
    }

    #[test]
    fn a_deliberate_stop_stays_stopped_over_an_old_exit_and_a_due_restart() {
        let e = exited();
        let i = Inputs { stopped: true, exited: Some(&e), restart_in: Some(Duration::from_secs(1)), start_failure: Some("x"), ..Default::default() };
        assert_eq!(state(&i), Recovery::Stopped);
        assert_eq!(phase_of(&i), Phase::Stopped);
        assert_eq!(state(&i).json(), json!({"state": "stopped"}));
        // A game that runs after all is not hidden by a stale stop.
        let up = Inputs { stopped: true, child: true, ..Default::default() };
        assert_eq!(phase_of(&up), Phase::Starting);
    }

    #[test]
    fn the_world_json_names_the_phase_map_attempt_host_and_reason() {
        let mut run = super::super::run::Record::default();
        run.begin(super::super::run::Run {
            id: 2,
            host: "mac".into(),
            pid: Some(9),
            build: "h2".into(),
            map: "ascension".into(),
            log: None,
            attempt: 1,
        });
        let e = exited();
        let i = Inputs { exited: Some(&e), ..Default::default() };
        let r = state(&i);
        let v = world_json(phase(&i, &r), &r, &run, Some("other"));
        assert_eq!((v["phase"].as_str(), v["map"].as_str(), v["attempt"].as_u64(), v["host"].as_str()), (Some("exited"), Some("ascension"), Some(1), Some("mac")));
        assert!(v["reason"].as_str().unwrap().contains("signal 11"));
        assert_eq!(v["run"]["id"], 2);
    }

    #[test]
    fn a_package_on_its_way_in_is_said_until_a_game_is_spawned() {
        let build = PackageBuild {
            package: "Rain".into(),
            level: "zanzibar".into(),
            elapsed: Duration::from_millis(4_200),
            asked: true,
        };
        assert_eq!(build.line(), "Building Rain into zanzibar, 4 s");
        let mut i = Inputs { building: Some(build), retrying: Some(("x", SLOW)), ..Default::default() };
        assert_eq!(
            state(&i).json(),
            json!({"state": "building", "package": "Rain", "level": "zanzibar", "elapsed_ms": 4200})
        );
        assert_eq!(phase_of(&i), Phase::Starting);
        // The game that runs meanwhile is the game's own state.
        i.child = true;
        assert_eq!(state(&i).name(), "starting");
    }

    #[test]
    fn a_retry_keeps_the_last_reason_until_a_game_is_spawned() {
        let mut i = Inputs { retrying: Some(("Ascension did not open", Duration::from_secs(1))), ..Default::default() };
        assert_eq!(state(&i), Recovery::Retrying { why: "Ascension did not open".into(), elapsed: Duration::from_secs(1), slow: false });
        assert_eq!(phase_of(&i), Phase::Starting);
        assert_eq!(state(&i).reason().as_deref(), Some("Ascension did not open"));
        i.retrying = Some(("x", SLOW));
        assert_eq!(state(&i).json(), json!({"state": "retrying", "why": "x", "elapsed_ms": 8000, "slow": true}));
        // Stalled with no process: no start under way, so not `starting`.
        assert_eq!(phase_of(&i), Phase::Stalled);
        assert_eq!(phase_of(&i).id(), "stalled");
        // A new failure replaces it; a spawned game walks its steps.
        i.start_failure = Some("h2 not found");
        assert_eq!(state(&i), Recovery::Failed { why: "h2 not found".into() });
        i.start_failure = None;
        i.child = true;
        assert_eq!(state(&i).name(), "starting");
    }

    #[test]
    fn elapsed_times_read_in_seconds_and_minutes() {
        assert_eq!(seconds(Duration::from_millis(12_400)), "12 s");
        assert_eq!(seconds(Duration::from_secs(125)), "2 min 5 s");
    }

    #[test]
    fn a_reload_says_what_changed_and_counts_from_the_ask() {
        // The game has run for an hour; the reload was asked 3 s ago.
        let mut i = Inputs {
            level: Some("ascension"),
            child: true,
            paired: true,
            link: LinkPhase::Connected,
            since_spawn: Some(Duration::from_secs(3600)),
            load: Some("40%".into()),
            reloading: Some(("SoundScenery (placement layout changed)", Duration::from_secs(3))),
            ..Default::default()
        };
        let Recovery::Starting(s) = state(&i) else { panic!("starting") };
        assert_eq!(s.reload.as_deref(), Some("SoundScenery (placement layout changed)"));
        assert_eq!((s.step, s.elapsed, s.slow.as_deref()), (Step::Load, Duration::from_secs(3), None), "not slow: 3 s, not an hour");
        assert_eq!(state(&i).reason().as_deref(), Some("reloading because you changed SoundScenery (placement layout changed)"));
        assert_eq!(state(&i).json()["reload"], "SoundScenery (placement layout changed)");
        assert_eq!(phase_of(&i), Phase::WaitingForMap);
        // Its picture back: nothing is drawn over the World.
        i.load = None;
        i.shown = true;
        assert_eq!(state(&i), Recovery::None);
    }

    #[test]
    fn a_request_left_unanswered_says_the_game_is_busy_and_why() {
        let mut i = Inputs {
            child: true,
            paired: true,
            shown: true,
            link: LinkPhase::Connected,
            unanswered: Some(("edit.collision.commit", Duration::from_millis(1500))),
            ..Default::default()
        };
        assert_eq!(busy(&i), None, "under UNANSWERED: no word yet");
        i.unanswered = Some(("edit.collision.commit", Duration::from_secs(4)));
        let b = busy(&i).unwrap();
        assert_eq!(b.line(), "The game hasn't answered for 4 s: it is rebuilding the level's collision for your edit (a structure activation)");
        assert_eq!(b.short(), "The game hasn't answered for 4 s", "the card's line: its title says why");
        assert_eq!(b.json()["method"], "edit.collision.commit");
        // A reload Studio asked for names the edit that needed it.
        i.reloading = Some(("Weapons", Duration::from_secs(4)));
        assert_eq!(busy(&i).unwrap().why, "it is reloading the level because you changed Weapons");
        // An unpaired game says nothing here: the link states do.
        i.paired = false;
        assert_eq!(busy(&i), None);
    }
}
