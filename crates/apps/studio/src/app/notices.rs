//! What the person is told of a long job while they look at something else
//! (docs/apps/studio/notices.md): a notice of the system's own when it ends,
//! how far it is on the Dock icon or the taskbar, and a note in the window
//! when they come back.
//!
//! [`Notices`] only decides. [`Reach`], which a window has and a test has
//! not, hands what it decided to the system (`host_shell`).

use std::collections::{BTreeSet, VecDeque};
use std::time::Duration;

use host_shell::notice::{self, Notice, Standing};
use host_shell::progress::{self, Progress};
use timeline::host_clock::Instant;

use super::App;
use super::kept::Kept;

#[cfg(feature = "native")]
mod work;
#[cfg(not(feature = "native"))]
#[path = "browser/notices_work.rs"]
mod work;
pub(crate) use work::KINDS;

/// What Settings says when nothing stands in the way of a notice.
pub const NOTICES_ALLOWED: &str = "ick can show notifications here";
const FILE: &str = "notices.json";
/// A job shorter than this is not worth a notice.
const LONG: Duration = Duration::from_secs(10);
/// One shorter than this would only flash on the Dock icon.
const SHOWS: Duration = Duration::from_secs(2);
/// How often what runs is looked at.
const LOOK: Duration = Duration::from_millis(500);
/// How many ended jobs a notice can still go to.
const GOES: usize = 32;

/// The kinds of long job a person can be told of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Build,
    Bake,
    Export,
    Import,
    Share,
    Voice,
    Read,
}

impl Kind {
    pub const ALL: [Kind; 7] = [Kind::Build, Kind::Bake, Kind::Export, Kind::Import, Kind::Share, Kind::Voice, Kind::Read];

    /// What the file of settings calls it.
    pub fn key(self) -> &'static str {
        match self {
            Kind::Build => "build",
            Kind::Bake => "bake",
            Kind::Export => "export",
            Kind::Import => "import",
            Kind::Share => "share",
            Kind::Voice => "voice",
            Kind::Read => "read",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Build => "Builds",
            Kind::Bake => "Light",
            Kind::Export => "Exports",
            Kind::Import => "Imports",
            Kind::Share => "Sharing",
            Kind::Voice => "Voices",
            Kind::Read => "Reading every map",
        }
    }

    /// The jobs that are of this kind.
    pub fn about(self) -> &'static str {
        match self {
            Kind::Build => "A level, a package, the game or an app for a device is built",
            Kind::Bake => "The light of a level is worked out",
            Kind::Export => "Tags are written as files",
            Kind::Import => "A level, a model, a picture or a sound comes in, or a level is converted",
            Kind::Share => "A copy of a map is made to share",
            Kind::Voice => "A voice learns, or says its lines",
            Kind::Read => "The maps of the disc are read, so that search finds what is in them",
        }
    }

    /// What a notice says. No name and no path: a lock screen shows it.
    pub fn notice(self, end: End) -> Notice {
        let (done, failed, see) = match self {
            Kind::Build => ("The build is done", "The build failed", "What it made is ready"),
            Kind::Bake => ("The light is done", "The light was not made", "The level shows it"),
            Kind::Export => ("The export is done", "The export failed", "The files are written"),
            Kind::Import => ("The import is done", "The import failed", "What came in is ready"),
            Kind::Share => ("The copy to share is ready", "The map is not shared", "Send it to whoever you play with"),
            Kind::Voice => ("The voice is done", "The voice did not finish", "It is ready to listen to"),
            Kind::Read => ("Every map is read", "The maps were not read", "Search finds what is in all of them"),
        };
        match end {
            End::Done => Notice { title: done, words: see },
            End::Failed => Notice { title: failed, words: "ick has the reason" },
        }
    }
}

/// How a job ended. One the person stopped is neither: they know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Done,
    Failed,
}

/// A job that runs now.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Runs {
    /// What a press on its notice goes to, and its own while it runs.
    pub key: String,
    pub kind: Kind,
    /// How far it is, 0 to 1. None where that has no measure.
    pub share: Option<f32>,
}

struct Seen {
    runs: Runs,
    since: Instant,
}

/// What of the jobs is to be seen outside the window.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Turn {
    /// The notices to show, each with its job's key.
    pub show: Vec<(String, Notice)>,
    /// How far the job that has run longest is.
    pub progress: Option<Progress>,
    /// A long job runs. The machine stays awake for it, and the system may not
    /// slow ick down while its window is behind others (App Nap): a disc read
    /// for a device came to a stop that way.
    pub awake: bool,
    /// For somebody who is back at the window: what ended meanwhile.
    pub note: Option<String>,
}

pub struct Notices {
    /// The kinds that are off, by [`Kind::key`]: a kind that is new is on.
    off: Kept<BTreeSet<String>>,
    front: bool,
    looked: Option<Instant>,
    seen: Vec<Seen>,
    /// What ended while the window was not in front.
    away: Vec<(Kind, End)>,
    /// The kinds of the jobs that ended, by key.
    ended: VecDeque<(String, Kind)>,
}

impl Default for Notices {
    fn default() -> Self {
        Self::with(Kept::named(FILE))
    }
}

impl Notices {
    pub(super) fn at(root: &std::path::Path) -> Self {
        Self::with(Kept::at(root, FILE))
    }

    fn with(off: Kept<BTreeSet<String>>) -> Self {
        Self { off, front: true, looked: None, seen: Vec::new(), away: Vec::new(), ended: VecDeque::new() }
    }

    /// The page's files are back from the last visit.
    #[cfg(not(feature = "native"))]
    pub(super) fn read_again(&mut self) {
        self.off = Kept::named(FILE);
    }

    pub fn is_on(&self, kind: Kind) -> bool {
        !self.off.now().contains(kind.key())
    }

    /// Turns `kind` on or off, for every window.
    pub fn set(&mut self, kind: Kind, on: bool) -> std::io::Result<()> {
        self.off.change(|off| {
            if on {
                off.remove(kind.key());
            } else {
                off.insert(kind.key().to_owned());
            }
        })
    }

    /// A window of ours came to the front, or none is there any more.
    pub fn front(&mut self, front: bool) {
        self.front = front;
    }

    pub fn is_front(&self) -> bool {
        self.front
    }

    /// Whether the jobs are to be looked at again at `now`.
    fn due(&mut self, now: Instant) -> bool {
        let due = self.looked.is_none_or(|at| now.saturating_duration_since(at) >= LOOK);
        if due {
            self.looked = Some(now);
        }
        due
    }

    /// The keys of the jobs that ran at the last look and are not in `runs`.
    fn gone(&self, runs: &[Runs]) -> Vec<String> {
        let gone = self.seen.iter().filter(|s| runs.iter().all(|r| r.key != s.runs.key));
        gone.map(|s| s.runs.key.clone()).collect()
    }

    /// Follows what `runs` at `now`. `end` says how a job that no longer
    /// does ended.
    pub(crate) fn turn(&mut self, now: Instant, runs: Vec<Runs>, end: impl Fn(&str) -> Option<End>) -> Turn {
        let mut turn = Turn { awake: !runs.is_empty(), ..Turn::default() };
        let was = std::mem::take(&mut self.seen);
        let since = |key: &str| was.iter().find(|s| s.runs.key == key).map_or(now, |s| s.since);
        self.seen = runs.into_iter().map(|runs| Seen { since: since(&runs.key), runs }).collect();
        for gone in was.iter().filter(|s| self.seen.iter().all(|now| now.runs.key != s.runs.key)) {
            let Runs { key, kind, .. } = &gone.runs;
            let long = now.saturating_duration_since(gone.since) >= LONG;
            let Some(end) = end(key).filter(|_| long && !self.front && self.is_on(*kind)) else { continue };
            turn.show.push((key.clone(), kind.notice(end)));
            self.away.push((*kind, end));
            self.ended.push_back((key.clone(), *kind));
            if self.ended.len() > GOES {
                self.ended.pop_front();
            }
        }
        let shown = self.seen.iter().filter(|s| now.saturating_duration_since(s.since) >= SHOWS);
        turn.progress = shown.min_by_key(|s| s.since).map(|s| s.runs.share.map_or(Progress::Running, Progress::Share));
        if self.front {
            turn.note = note(&std::mem::take(&mut self.away));
        }
        turn
    }

    /// The kind of an ended job whose notice was pressed.
    fn kind_of(&self, key: &str) -> Option<Kind> {
        self.ended.iter().rev().find(|(k, _)| k == key).map(|(_, kind)| *kind)
    }
}

/// What ended while nobody looked, in a line.
fn note(away: &[(Kind, End)]) -> Option<String> {
    match away {
        [] => None,
        [(kind, end)] => Some(kind.notice(*end).title.to_owned()),
        many => {
            let failed = many.iter().filter(|(_, end)| *end == End::Failed).count();
            Some(match failed {
                0 => format!("{} jobs were done while you were away", many.len()),
                _ => format!("{} jobs ended while you were away, and {failed} of them failed", many.len()),
            })
        }
    }
}

/// What the window itself is to do after a [`Reach::turn`].
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Back {
    /// A notice was pressed: the window comes to the front.
    pub forward: bool,
    /// What ended meanwhile, for somebody who is back at the window.
    pub note: Option<String>,
}

/// A window's way to the system. It is kept on the thread that has the window.
#[derive(Default)]
pub struct Reach {
    awake: Option<host_shell::power::Awake>,
}

impl Reach {
    /// Looks at the jobs of `app`, and tells the system what there is to
    /// tell. Every turn of the window's loop may call it.
    pub fn turn(&mut self, app: &mut App) -> Back {
        let now = Instant::now();
        let mut note = None;
        let pressed = notice::pressed();
        for key in &pressed {
            app.notice_pressed(key);
        }
        if app.notices.due(now) {
            let turn = app.notices_turn(now);
            progress::set(turn.progress);
            match (turn.awake, &self.awake) {
                (true, None) => self.awake = Some(host_shell::power::stay_awake("ick has a long job under way")),
                (false, Some(_)) => self.awake = None,
                _ => {}
            }
            for (key, words) in turn.show {
                // No notice can be had: the icon asks for a look instead.
                if notice::show(&key, words).is_err() {
                    notice::nudge();
                }
            }
            note = turn.note;
        }
        Back { forward: !pressed.is_empty(), note }
    }
}

impl App {
    fn notices_turn(&mut self, now: Instant) -> Turn {
        let runs = self.long_jobs();
        let gone = self.notices.gone(&runs);
        let ends: Vec<(String, Option<End>)> = gone.into_iter().map(|key| (key.clone(), self.long_job_end(&key))).collect();
        self.notices.turn(now, runs, |key| ends.iter().find(|(k, _)| k == key).and_then(|(_, end)| *end))
    }

    /// Goes to the job whose notice was pressed.
    pub(crate) fn notice_pressed(&mut self, key: &str) {
        if let Some(kind) = self.notices.kind_of(key) {
            self.show_long_job(key, kind);
        }
    }

    /// Whether notices reach the person, in words, and whether they can be
    /// asked to allow them. In a browser the asking is a press of theirs.
    pub fn notices_stand(&self) -> (&'static str, bool) {
        match notice::standing() {
            Standing::Allowed => (NOTICES_ALLOWED, false),
            Standing::Unasked => ("You have not been asked yet whether ick may show notifications", true),
            Standing::Refused => ("Notifications are turned off for ick. The settings of the browser or the system turn them on", false),
            Standing::Lacking(why) => (why, false),
        }
    }
}

#[cfg(test)]
#[path = "notices_tests.rs"]
mod tests;
