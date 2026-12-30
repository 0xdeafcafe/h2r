//! How much of each connected program's plan is used
//! (docs/apps/studio/assistant.md, "Usage"). Claude Code and Codex are asked
//! themselves, as they are signed in. Asking uses none of the plan. Only
//! percentages and times are read from what they say: an account's name, its
//! number and its sign-in are neither kept nor quoted.
//!
//! ```text
//!   claude -p /usage          one line has `usage_report`    ─┐
//!                                                             ├─> Meters
//!   codex app-server          account/rateLimits/read        ─┘
//! ```

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::connect::{HERE, KEYED, Machine, Standing, program};
use super::conversation::{Choice, Way};
use super::pipe::{Came, Pipe, Start, Starter};
use crate::app::rush_run::{Invocation, Runner, path_env};
use crate::app::rush_session::Harness;
use crate::app::{App, dates};

/// How old a reading may be while it is on show.
const STALE: Duration = Duration::from_secs(5 * 60);
/// The same after an answer or a job, which used some more.
const SOON: Duration = Duration::from_secs(60);
/// The longest a program may take to say. Claude Code takes about 16 s.
const LONGEST: Duration = Duration::from_secs(90);
/// How often Codex is looked at meanwhile.
const LOOK: Duration = Duration::from_millis(20);

const FIVE_HOURS: u64 = 5 * 60;
const WEEK: u64 = 7 * 24 * 60;

/// How near its end a limit is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Fine,
    High,
    Full,
}

/// The time a limit is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Span {
    Minutes(u64),
    /// One the program has another name for.
    Named(String),
}

impl Span {
    /// "Week", "5 hours".
    fn short(&self) -> String {
        const HOUR: u64 = 60;
        const DAY: u64 = 24 * HOUR;
        let many = |n: u64, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
        match self {
            Span::Minutes(WEEK) => "Week".to_owned(),
            Span::Minutes(m) if *m >= DAY && m % DAY == 0 => many(m / DAY, "day"),
            Span::Minutes(m) if *m >= HOUR && m % HOUR == 0 => many(m / HOUR, "hour"),
            Span::Minutes(m) => many(*m, "minute"),
            Span::Named(name) => name.clone(),
        }
    }
}

/// One limit, and how much of it is used.
#[derive(Clone, Debug, PartialEq)]
pub struct Meter {
    pub span: Span,
    /// The one model it is for. The others go on when it is used up.
    pub scope: Option<String>,
    /// 0 to 100.
    pub percent: f32,
    /// When it starts again, in seconds since the epoch.
    pub resets: Option<u64>,
    pub level: Level,
    /// The one the program itself shows when it shows one.
    pub leads: bool,
}

impl Meter {
    fn new(span: Span, scope: Option<String>, percent: f64, resets: Option<u64>) -> Self {
        let percent = percent.clamp(0.0, 100.0) as f32;
        let level = match percent {
            100.0.. => Level::Full,
            80.0.. => Level::High,
            _ => Level::Fine,
        };
        Self { span, scope, percent, resets, level, leads: false }
    }

    fn scoped(&self, words: String) -> String {
        match &self.scope {
            Some(scope) => format!("{words}, {scope}"),
            None => words,
        }
    }

    pub fn is_week(&self) -> bool {
        self.span == Span::Minutes(WEEK)
    }

    /// "This week", "Week, Fable", "5 hours".
    pub fn name(&self) -> String {
        if self.is_week() && self.scope.is_none() { "This week".to_owned() } else { self.scoped(self.span.short()) }
    }

    /// "62%".
    pub fn share(&self) -> String {
        // 99.6 is not all of it.
        let whole = if self.percent < 100.0 { self.percent.round().min(99.0) } else { 100.0 };
        format!("{whole}%")
    }

    /// "62% of this week".
    pub fn words(&self) -> String {
        let of = if self.is_week() { "this week".to_owned() } else { self.span.short() };
        format!("{} of {}", self.share(), self.scoped(of))
    }

    pub fn is_used_up(&self) -> bool {
        self.percent >= 100.0
    }

    /// "Week used up".
    pub fn used_up(&self) -> String {
        format!("{} used up", self.scoped(self.span.short()))
    }

    /// "back Fri 1 Jan, 03:00", "back at 17:10".
    pub fn back(&self) -> Option<String> {
        self.resets.map(|at| format!("back {}", dates::coming(at, dates::now())))
    }

    /// "The week starts again Fri 1 Jan, 03:00".
    pub fn starts_again(&self) -> Option<String> {
        let what = if self.is_week() { "The week starts" } else { "It starts" };
        self.resets.map(|at| format!("{what} again {}", dates::coming(at, dates::now())))
    }

    fn json(&self) -> Value {
        json!({
            "name": self.name(),
            "percent": (f64::from(self.percent) * 10.0).round() / 10.0,
            "resets": self.resets,
            "level": match self.level { Level::Fine => "fine", Level::High => "high", Level::Full => "full" },
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// It is being asked. What it said last is still there.
    #[default]
    Looking,
    Read,
    /// Why there is nothing to show, or nothing newer.
    Not(String),
}

/// What is known of one program's plan.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    pub meters: Vec<Meter>,
    /// When they were read, in seconds since the epoch.
    pub at: Option<u64>,
    pub state: State,
}

impl Usage {
    fn not(why: impl Into<String>) -> Self {
        Self { state: State::Not(why.into()), ..Self::default() }
    }

    /// The one to show where there is room for one: what stops every answer,
    /// else the program's own choice, else the fullest. A limit of one model
    /// comes last.
    pub fn lead(&self) -> Option<&Meter> {
        let whole = || self.meters.iter().filter(|m| m.scope.is_none());
        fullest(whole().filter(|m| m.is_used_up()))
            .or_else(|| fullest(whole().filter(|m| m.leads)))
            .or_else(|| fullest(whole()))
            .or_else(|| fullest(self.meters.iter()))
    }

    /// The limit that stops every answer until it starts again.
    pub fn used_up(&self) -> Option<&Meter> {
        self.lead().filter(|m| m.scope.is_none() && m.is_used_up())
    }

    pub fn json(&self) -> Value {
        let (state, why) = match &self.state {
            State::Looking => ("looking", None),
            State::Read => ("read", None),
            State::Not(why) => ("none", Some(why)),
        };
        json!({"state": state, "why": why, "read": self.at, "meters": self.meters.iter().map(Meter::json).collect::<Vec<_>>()})
    }
}

fn fullest<'a>(all: impl Iterator<Item = &'a Meter>) -> Option<&'a Meter> {
    all.max_by(|a, b| a.percent.total_cmp(&b.percent))
}

/// Asks a program how much of its plan is used. The folder is an empty one
/// to run it in.
pub type Reader = Arc<dyn Fn(Choice, &Path, &Path) -> Result<Vec<Meter>, String> + Send + Sync>;

/// The one that asks for real.
pub(super) fn reader(run: Runner, start: Starter) -> Reader {
    Arc::new(move |choice, program, cwd| match choice.runs {
        Harness::Claude => ask_claude(&run, program),
        Harness::Codex => ask_codex(&start, program, cwd),
    })
}

fn ask_claude(run: &Runner, program: &Path) -> Result<Vec<Meter>, String> {
    let args = [
        "-p",
        "/usage",
        "--output-format=stream-json",
        "--verbose",
        "--strict-mcp-config",
        "--setting-sources=user",
        "--no-session-persistence",
    ];
    let asked = Invocation::new(program, args.map(str::to_owned).into(), &path_env(program));
    // What it says otherwise can name the account, so it is not quoted.
    match run(&asked) {
        Ok((_, out)) => claude(&out),
        Err(_) => Err("Claude Code did not start".to_owned()),
    }
}

/// The limits in what `claude -p /usage` prints. Which there are is the
/// service's to say, and so is their order.
fn claude(out: &str) -> Result<Vec<Meter>, String> {
    let report = out
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find_map(|l| Some(l["usage_report"].clone()).filter(Value::is_object))
        .ok_or("Claude Code did not say how much is used. An update to it may help")?;
    let rows = report["rate_limits"]["limits"].as_array().ok_or("Claude Code could not get the limits of your plan")?;
    if rows.is_empty() {
        return Err("Your Claude plan has no limits to show".to_owned());
    }
    Ok(rows.iter().filter_map(claude_row).collect())
}

fn claude_row(row: &Value) -> Option<Meter> {
    let kind = row["kind"].as_str().unwrap_or_default();
    let span = match (kind, row["group"].as_str()) {
        ("session", _) => Span::Minutes(FIVE_HOURS),
        (_, Some("weekly")) => Span::Minutes(WEEK),
        _ => Span::Named(sentence(kind)),
    };
    let scope = ["model", "surface"].iter().find_map(|k| row["scope"][*k]["display_name"].as_str()).map(str::to_owned);
    let resets = row["resets_at"].as_str().and_then(dates::from_iso);
    let mut meter = Meter::new(span, scope, row["percent"].as_f64()?, resets);
    meter.leads = row["is_active"] == true;
    meter.level = match row["severity"].as_str() {
        Some("critical") => Level::Full,
        Some("warning") if meter.level == Level::Fine => Level::High,
        _ => meter.level,
    };
    Some(meter)
}

/// `extra_usage` as "Extra usage".
fn sentence(kind: &str) -> String {
    let words = kind.replace('_', " ");
    let mut letters = words.chars();
    letters.next().map_or_else(|| "Limit".to_owned(), |first| first.to_uppercase().chain(letters).collect())
}

fn ask_codex(start: &Starter, program: &Path, cwd: &Path) -> Result<Vec<Meter>, String> {
    const HELLO: u64 = 1;
    const LIMITS: u64 = 2;
    let mut pipe = start(&Start {
        program: program.to_owned(),
        args: vec!["app-server".to_owned()],
        env: path_env(program),
        cwd: cwd.to_owned(),
    })
    .map_err(|_| "Codex did not start")?;
    let client = json!({"clientInfo": {"name": "ick", "title": "ick", "version": env!("CARGO_PKG_VERSION")}});
    let tell = |pipe: &mut dyn Pipe, line: Value| pipe.write(&line.to_string()).map_err(|_| "Codex ended before it said".to_owned());
    tell(&mut *pipe, json!({"id": HELLO, "method": "initialize", "params": client}))?;
    let began = Instant::now();
    while began.elapsed() < LONGEST {
        let line = match pipe.read() {
            None => {
                std::thread::sleep(LOOK);
                continue;
            }
            Some(Came::End(_)) => return Err("Codex ended before it said".to_owned()),
            Some(Came::Line(line)) => serde_json::from_str::<Value>(&line).unwrap_or_default(),
        };
        // A request of its own has a method as well as an id.
        let answers = |id: u64| line["id"] == id && line["method"].is_null();
        if answers(HELLO) {
            tell(&mut *pipe, json!({"method": "initialized", "params": {}}))?;
            tell(&mut *pipe, json!({"id": LIMITS, "method": "account/rateLimits/read", "params": null}))?;
        } else if answers(LIMITS) {
            if !line["error"].is_null() {
                return Err("Codex could not get the limits of your plan".to_owned());
            }
            return codex(&line["result"]);
        }
    }
    Err("Codex took too long to say".to_owned())
}

/// The limits in an answer to `account/rateLimits/read`: the plan's own, and
/// after them those of single models.
fn codex(result: &Value) -> Result<Vec<Meter>, String> {
    let main = &result["rateLimits"];
    let mut all = codex_limit(main);
    let first = main["limitId"].as_str().unwrap_or(CODEX);
    for (id, limit) in result["rateLimitsByLimitId"].as_object().into_iter().flatten() {
        if id != first {
            all.extend(codex_limit(limit));
        }
    }
    if all.is_empty() { Err("Your Codex plan has no limits to show".to_owned()) } else { Ok(all) }
}

/// The name Codex has for the limit of the plan itself.
const CODEX: &str = "codex";

/// The windows of one limit (`RateLimitSnapshot`).
pub(super) fn codex_limit(limit: &Value) -> Vec<Meter> {
    let scope = match limit["limitId"].as_str() {
        None | Some(CODEX) => None,
        Some(id) => Some(limit["limitName"].as_str().unwrap_or(id).to_owned()),
    };
    let window = |w: &Value| {
        let span = w["windowDurationMins"].as_u64().map_or_else(|| Span::Named("Limit".to_owned()), Span::Minutes);
        Some(Meter::new(span, scope.clone(), w["usedPercent"].as_f64()?, w["resetsAt"].as_u64()))
    };
    ["primary", "secondary"].iter().filter_map(|k| window(&limit[*k])).collect()
}

/// Why `choice` has no plan to read, as it stands. None when it has one.
fn no_plan(choice: Choice, standing: &Standing) -> Option<String> {
    match (standing, choice.way) {
        (Standing::Ready(HERE), _) | (_, Way::Ollama) => Some("Runs here, with nothing to use up.".to_owned()),
        (Standing::Ready(KEYED), _) => {
            Some(format!("A key has no plan to use up. {} bills what you make with it.", maker(choice)))
        }
        (Standing::Ready(_), Way::Rush) => Some("Rush picks an account for each conversation, so there is no one plan to show.".to_owned()),
        (Standing::Ready(_), _) => None,
        (other, _) => Some(other.words().to_owned()),
    }
}

/// Whose account it is: "Claude", "OpenAI".
pub fn account(choice: Choice) -> &'static str {
    match (choice.way, choice.runs) {
        (Way::Codex, _) => "OpenAI",
        _ => choice.label(),
    }
}

/// Who sends the bill for a key.
fn maker(choice: Choice) -> &'static str {
    match choice.runs {
        Harness::Claude => "Anthropic",
        Harness::Codex => "OpenAI",
    }
}

struct Known {
    usage: Usage,
    /// When it was last asked, whatever came of it.
    asked: Instant,
    /// Something was used since.
    moved: bool,
    /// The owner wants it asked now.
    again: bool,
}

impl Known {
    fn new(usage: Usage) -> Self {
        Self { usage, asked: Instant::now(), moved: false, again: false }
    }

    fn is_old(&self) -> bool {
        let now = dates::now();
        let over = |m: &Meter| m.resets.is_some_and(|at| at <= now && self.usage.at.is_some_and(|read| read < at));
        if self.again {
            return true;
        }
        let soon = self.moved || self.usage.meters.iter().any(over);
        self.asked.elapsed() > if soon { SOON } else { STALE }
    }
}

/// What is known of each plan. Nothing is asked before somebody looks.
#[derive(Default)]
pub struct Usages {
    known: HashMap<Choice, Known>,
    coming: HashMap<Choice, (Receiver<Result<Vec<Meter>, String>>, Instant)>,
}

impl Usages {
    /// What is known of `choice`, which stands as `standing` says. It is
    /// asked again when that is old, off the window's thread.
    pub(super) fn of(&mut self, choice: Choice, standing: &Standing, machine: &Machine, cwd: &Path) -> Usage {
        if *standing == Standing::Looking {
            return Usage::default();
        }
        if let Some(why) = no_plan(choice, standing) {
            return Usage::not(why);
        }
        if !self.coming.contains_key(&choice) && self.known.get(&choice).is_none_or(Known::is_old) {
            self.ask(choice, machine, cwd);
        }
        let mut usage = self.known.get(&choice).map(|k| k.usage.clone()).unwrap_or_default();
        if self.coming.contains_key(&choice) {
            usage.state = State::Looking;
        }
        usage
    }

    fn ask(&mut self, choice: Choice, machine: &Machine, cwd: &Path) {
        let (tx, rx) = mpsc::channel();
        let (machine, cwd) = (machine.clone(), cwd.to_owned());
        let spawned = std::thread::Builder::new().name("assistant-usage".into()).spawn(move || {
            let read = match (machine.find)(program(choice)) {
                Some(found) => (machine.usage)(choice, &found, &cwd),
                None => Err(Standing::Missing.words().to_owned()),
            };
            let _ = tx.send(read);
            #[cfg(any(unix, windows))]
            crate::api::server::wake();
        });
        match spawned {
            Ok(_) => drop(self.coming.insert(choice, (rx, Instant::now()))),
            Err(_) => self.came(choice, Err("ick could not start a thread to ask".to_owned())),
        }
    }

    fn came(&mut self, choice: Choice, read: Result<Vec<Meter>, String>) {
        let usage = match read {
            Ok(meters) => Usage { meters, at: Some(dates::now()), state: State::Read },
            // What it said before is still the best there is.
            Err(why) => Usage { state: State::Not(why), ..self.known.remove(&choice).map(|k| k.usage).unwrap_or_default() },
        };
        self.known.insert(choice, Known::new(usage));
    }

    pub(super) fn poll(&mut self) {
        let mut done = Vec::new();
        self.coming.retain(|choice, (rx, since)| {
            let read = match rx.try_recv() {
                Ok(read) => read,
                Err(TryRecvError::Empty) if since.elapsed() < LONGEST => return true,
                Err(TryRecvError::Empty) => Err("It took too long to say".to_owned()),
                Err(TryRecvError::Disconnected) => Err("It ended before it said".to_owned()),
            };
            done.push((*choice, read));
            false
        });
        for (choice, read) in done {
            self.came(choice, read);
        }
    }

    /// An answer or a job of `choice` is over.
    pub(crate) fn moved(&mut self, choice: Choice) {
        if let Some(known) = self.known.get_mut(&choice) {
            known.moved = true;
        }
    }

    /// The program said some of its limits on its own, during an answer. The
    /// rest stay as they were.
    pub(super) fn heard(&mut self, choice: Choice, meters: Vec<Meter>) {
        // With nothing read yet these would pass for all there are.
        let Some(known) = self.known.get_mut(&choice).filter(|k| !k.usage.meters.is_empty()) else { return };
        for meter in meters {
            match known.usage.meters.iter_mut().find(|m| m.span == meter.span && m.scope == meter.scope) {
                Some(was) => *was = Meter { leads: was.leads, resets: meter.resets.or(was.resets), ..meter },
                None => known.usage.meters.push(meter),
            }
        }
        known.usage.at = Some(dates::now());
    }

    /// Asks `choice` again at the next look.
    fn again(&mut self, choice: Choice) {
        if let Some(known) = self.known.get_mut(&choice) {
            known.again = true;
        }
    }

    /// The plans of the drawing, for the pictures of a page.
    pub(super) fn stand_in() -> Self {
        let known = |choice: Choice| {
            let usage = Usage { meters: stand_in(choice), at: Some(dates::now()), state: State::Read };
            (choice, Known::new(usage))
        };
        Self { known: Choice::ALL.into_iter().filter(|c| c.way != Way::Ollama).map(known).collect(), coming: HashMap::new() }
    }
}

impl Usages {
    /// The hours of `choice` all used, until `at`.
    pub(super) fn used_up_stand_in(&mut self, choice: Choice, at: u64) {
        self.heard(choice, vec![Meter::new(Span::Minutes(FIVE_HOURS), None, 100.0, Some(at))]);
    }
}

/// Limits for a picture of a page.
pub(super) fn stand_in(choice: Choice) -> Vec<Meter> {
    let at = |days: u64, hours: u64| Some(dates::now() + (days * 24 + hours) * 3600);
    match choice.runs {
        Harness::Claude => vec![
            Meter::new(Span::Minutes(FIVE_HOURS), None, 23.0, at(0, 2)),
            Meter { leads: true, ..Meter::new(Span::Minutes(WEEK), None, 62.0, at(3, 5)) },
            Meter::new(Span::Minutes(WEEK), Some("Fable".to_owned()), 20.0, at(3, 5)),
        ],
        Harness::Codex => vec![Meter::new(Span::Minutes(WEEK), None, 15.0, at(5, 7))],
    }
}

impl App {
    /// How much of `choice`'s plan is used, for what shows it, which asks as
    /// it is drawn. Nothing is asked of a program that nothing shows.
    pub fn assistant_usage(&mut self, choice: Choice) -> Usage {
        let standing = self.assistant_standing(choice);
        let cwd = self.data_root().join("studio").join("assistant").join("empty");
        let links = &mut self.assistant.links;
        links.usage.of(choice, &standing, &links.machine, &cwd)
    }

    /// Has `choice` asked again, as the owner pressed for.
    pub fn assistant_usage_again(&mut self, choice: Choice) {
        self.assistant.links.usage.again(choice);
    }
}

#[cfg(test)]
#[path = "usage_tests.rs"]
mod tests;
