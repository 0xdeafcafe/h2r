//! **Check**, while the window goes on: every check of
//! [`gather`](super::gather), a few milliseconds of them between two frames.
//! Our screens are checked a state at a time, and what needs nothing of the
//! window's (the HUD kit, the packages and the tag store) is read on threads.
//! The list keeps the rows it had until the round is over
//! (docs/apps/studio/loading.md, "What a click may cost").

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use serde_json::json;
use studio_proto::method as m;

use super::{Packages, Problems, SOURCES, package_rows, rest, source_of, take_found, wants};
use crate::api::checks::{ContentCheck, Finding};
use crate::api::ui_check::{Screens, kit_findings};
use crate::app::{App, frame};

/// How long the checks may hold a frame. One check that is longer is run
/// whole.
const TURN: Duration = Duration::from_millis(6);
const HUD_KIT: &str = "hud.kit";

enum Step {
    Check(&'static ContentCheck),
    /// What the open level, its tags and the script say.
    Rest,
}

enum Read {
    HudKit(&'static ContentCheck, Result<Vec<Finding>, String>),
    Packages(Packages),
}

struct Behind {
    check: &'static str,
    source: &'static str,
    /// What it reads, for the pane.
    reads: &'static str,
    rx: Receiver<Read>,
}

/// A round of the checks under way.
pub(crate) struct Round {
    source: Option<String>,
    /// The level it is of: another one opening starts it again.
    opens: u64,
    steps: VecDeque<Step>,
    screens: Option<(&'static ContentCheck, Screens)>,
    behind: Vec<Behind>,
    fresh: Problems,
}

/// `read` on a thread that wakes the window when it is done.
fn behind(check: &'static str, source: &'static str, reads: &'static str, read: impl FnOnce() -> Read + Send + 'static) -> Behind {
    let (tx, rx) = channel();
    // With no thread to be had the sender goes, and the check says it stopped.
    let _ = std::thread::Builder::new().name("studio-check".into()).spawn(move || {
        let _ = tx.send(read());
        crate::app::new_map::wake();
    });
    Behind { check, source, reads, rx }
}

/// What a check looks at, in the words of the pane.
fn looks_at(check: &ContentCheck) -> &'static str {
    match check.area {
        "models" => "the models",
        "sounds" => "the sounds",
        "ui" => "the menus' screens",
        "hud" => "the HUDs",
        "markers" => "the markers",
        "shaders" => "the materials",
        "encounters" => "the squads",
        "creatures" => "the flocks",
        _ => "the content",
    }
}

impl Round {
    fn new(app: &mut App, source: Option<&str>, checks: &'static [ContentCheck]) -> Self {
        app.sync_tags();
        let mut round = Round {
            source: source.map(str::to_owned),
            opens: app.loads.generation(),
            steps: VecDeque::new(),
            screens: None,
            behind: Vec::new(),
            fresh: Problems::default(),
        };
        for check in checks.iter().filter(|c| wants(source, source_of(c.area))) {
            if check.name != HUD_KIT {
                round.steps.push_back(Step::Check(check));
                continue;
            }
            let checkout = app.ui_screens.edit.ours.package_checkout();
            round.behind.push(behind(HUD_KIT, "hud", "the HUD kit", move || {
                Read::HudKit(check, kit_findings(checkout.as_deref(), None))
            }));
        }
        round.steps.push_back(Step::Rest);
        if wants(source, "package") || wants(source, "build") {
            let (data, store, whole) = (app.data_root(), app.tags_root(), wants(source, "package"));
            round.behind.push(behind("package.check", "package", "the packages", move || {
                Read::Packages(Packages::read(&data, &store, whole))
            }));
        }
        round
    }

    /// Does one thing on the window's thread. False when only the threads
    /// are left.
    fn step(&mut self, app: &mut App) -> bool {
        if let Some((check, mut screens)) = self.screens.take() {
            if screens.step(app) {
                self.screens = Some((check, screens));
            } else {
                take_found(app, check, Ok(screens.findings()), &mut self.fresh);
            }
            return true;
        }
        match self.steps.pop_front() {
            None => return false,
            Some(Step::Rest) => rest(app, self.source.as_deref(), &mut self.fresh),
            Some(Step::Check(check)) if check.name == m::UI_CHECK => match Screens::new(app, None, None) {
                Ok(screens) => self.screens = Some((check, screens)),
                Err(why) => take_found(app, check, Err(why), &mut self.fresh),
            },
            Some(Step::Check(check)) => {
                let found = (check.run)(app, None);
                take_found(app, check, found, &mut self.fresh);
            }
        }
        true
    }

    /// Takes what the threads have read. Whether they all have.
    fn take_behind(&mut self, app: &mut App) -> bool {
        for of in std::mem::take(&mut self.behind) {
            match of.rx.try_recv() {
                Err(TryRecvError::Empty) => self.behind.push(of),
                Err(TryRecvError::Disconnected) => self.fresh.skipped.push(json!({
                    "source": of.source, "check": of.check, "why": "The check stopped. The Log says why",
                })),
                Ok(Read::HudKit(check, found)) => take_found(app, check, found, &mut self.fresh),
                Ok(Read::Packages(read)) => package_rows(app, self.source.as_deref(), &read, &mut self.fresh),
            }
        }
        self.behind.is_empty()
    }

    /// `Checking the menus' screens, 40 of 312`.
    fn words(&self) -> String {
        if let Some((check, screens)) = &self.screens {
            let (done, of) = screens.at();
            return format!("Checking {}, {done} of {}", looks_at(check), frame::plural(of, "state", "states"));
        }
        let at = match self.steps.front() {
            Some(Step::Check(check)) => looks_at(check),
            Some(Step::Rest) => "the open level",
            None => self.behind.first().map_or("the packages", |of| of.reads),
        };
        format!("Checking {at}")
    }
}

impl App {
    /// Check `source` again (every one when `None`) between frames. One
    /// under way that covers it goes on.
    pub(crate) fn start_check(&mut self, source: Option<&str>, checks: &'static [ContentCheck]) {
        let covered = self.checking.as_ref().is_some_and(|r| r.source.is_none() || r.source.as_deref() == source);
        if !covered {
            self.checking = Some(Box::new(Round::new(self, source, checks)));
        }
    }

    /// Goes on with a check under way, between two frames.
    pub fn poll_check(&mut self) {
        self.go_on_checking(crate::api::checks::CHECKS, TURN);
    }

    pub(crate) fn go_on_checking(&mut self, checks: &'static [ContentCheck], turn: Duration) {
        if self.loads.busy() {
            return;
        }
        let Some(mut round) = self.checking.take() else { return };
        if round.opens != self.loads.generation() {
            let source = round.source.take();
            round = Box::new(Round::new(self, source.as_deref(), checks));
        }
        let began = Instant::now();
        while round.step(self) {
            if began.elapsed() >= turn {
                self.checking = Some(round);
                return;
            }
        }
        if !round.take_behind(self) {
            self.checking = Some(round);
            return;
        }
        let sources: Vec<&str> = SOURCES.into_iter().filter(|s| wants(round.source.as_deref(), s)).collect();
        self.problems.merge(round.fresh, &sources);
    }

    /// What a check under way looks at now, for the pane and the foot.
    pub(crate) fn checking(&self) -> Option<String> {
        self.checking.as_ref().map(|round| round.words())
    }
}
