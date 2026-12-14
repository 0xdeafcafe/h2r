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
    }//! The World's loading and recovery screen: what is drawn over the World
//! while the game is starting, lost, restarting or gone
//! (docs/apps/studio/game-view.md, "The World's loading and recovery
//! screen").
//!
//! ```text
//! restart due (rest_due)            ─> Restarting {why, restarts, max, backoff, in}
//! exited, not restarting            ─> Crashed    {code, signal, why, tail, log, report}
//! start failed, no exit             ─> Failed     {why}
//! link reconnecting                 ─> Reconnecting {why, elapsed, gives_up_in}
//! link lost for good                ─> Lost       {why}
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
    /// game was playing and is never restarted on its own.
    pub gave_up: bool,
}

/// What is drawn over the World.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Recovery {
    #[default]
    None,
    Starting(Starting),
    Restarting { why: String, restarts: u32, max: u32, backoff: Duration, due_in: Duration },
    Reconnecting { why: String, elapsed: Duration, gives_up_in: Duration },
    Lost { why: String },
    Crashed(Box<Crashed>),
    Failed { why: String },
}

/// The link as the screen reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LinkPhase {
    #[default]
    Off,
    Connecting,
    Connected,
    Reconnecting { why: String, elapsed: Duration },
    Lost(String),
}

/// What [`state`] reads, gathered by `Play::publish`.
#[derive(Clone, Debug, Default)]
pub struct Inputs<'a> {
    /// The level the own game was started on.
    pub level: Option<&'a str>,
    pub exited: Option<&'a Exited>,
    pub restarts: u32,
    /// How long until the game at rest is started again after an exit.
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
}

/// What is drawn over the World for `i`.
pub fn state(i: &Inputs<'_>) -> Recovery {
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
    // A start that failed, the game still up or not (a level that fell
    // back to the menu).
    if let Some(why) = i.start_failure {
        return Recovery::Failed { why: why.to_owned() };
    }
    match &i.link {
        LinkPhase::Reconnecting { why, elapsed } => {
            return Recovery::Reconnecting {
                why: why.clone(),
                elapsed: *elapsed,
                gives_up_in: RECONNECT_FOR.saturating_sub(*elapsed),
            };
        }
        LinkPhase::Lost(why) => return Recovery::Lost { why: why.clone() },
        _ => {}
    }
    if i.child && !(i.paired && i.shown) {
        let step = if !i.paired {
            Step::Connect
        } else if i.load.is_some() {
            Step::Load
        } else {
            Step::Picture
        };
        let elapsed = i.since_spawn.unwrap_or_default();
        return Recovery::Starting(Starting {
            level: i.level.unwrap_or("the level").to_owned(),
            step,
            elapsed,
            slow: (elapsed >= SLOW).then(|| step.waiting_on(i.load.as_deref())),
            load: i.load.clone(),
        });
    }
    Recovery::None
}

impl Recovery {
    /// `game.status`' `recovery`.
    pub fn name(&self) -> &'static str {
        match self {
            Recovery::None => "none",
            Recovery::Starting(_) => "starting",
            Recovery::Restarting { .. } => "restarting",
            Recovery::Reconnecting { .. } => "reconnecting",
            Recovery::Lost { .. } => "lost",
            Recovery::Crashed(_) => "crashed",
            Recovery::Failed { .. } => "failed",
        }
    }

    pub fn json(&self) -> Value {
        let ms = |d: &Duration| d.as_millis() as u64;
        let mut out = match self {
            Recovery::None => json!({}),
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
            Recovery::Lost { why } | Recovery::Failed { why } => json!({"why": why}),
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
        (Some(c), None) => Some(format!("code {c}")),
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
        // A level that fell back to the menu: the game is up, the start failed.
        let i = Inputs { start_failure: Some("menu"), child: true, paired: true, link: LinkPhase::Connected, ..Default::default() };
        assert_eq!(state(&i).name(), "failed");
        let i = Inputs { link: LinkPhase::Reconnecting { why: "Broken pipe".into(), elapsed: Duration::from_secs(5) }, ..Default::default() };
        assert_eq!(
            state(&i),
            Recovery::Reconnecting { why: "Broken pipe".into(), elapsed: Duration::from_secs(5), gives_up_in: Duration::from_secs(25) }
        );
        let i = Inputs { link: LinkPhase::Lost("gone".into()), ..Default::default() };
        assert_eq!(state(&i).json(), json!({"state": "lost", "why": "gone"}));
    }

    #[test]
    fn elapsed_times_read_in_seconds_and_minutes() {
        assert_eq!(seconds(Duration::from_millis(12_400)), "12 s");
        assert_eq!(seconds(Duration::from_secs(125)), "2 min 5 s");
    }
}
