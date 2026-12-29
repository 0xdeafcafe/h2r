//! What ick gets ready before it is asked for (docs/apps/studio/home.md,
//! "Getting ready"): the disc's levels, the tag library, the palettes, the
//! pictures, the building pieces and the ready-made structures, in one queue
//! that paces itself (docs/tools/paced-work/paced-work.md).
//!
//! A read that has a thread of its own ([`Turns`]) and work that is a list of
//! units ([`paced_work::Units`], in [`units`]) wait in the same queue. Only
//! the window tells it of the machine: a test and a run with no window have
//! nothing held back, and start nothing by themselves.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use paced_work::{Crew, Desk, Facts, Heat, Mode, Row, Speed, State, Ticket, Turn, Units, Work};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::App;
use super::kept::Kept;
use super::shell::{LinkPage, Page};
use crate::play::warm::PlayState;

mod levels;
mod units;

const SETTING: &str = "getting-ready.json";
/// How often the disc is looked for, and the machine looked at.
const LOOK: Duration = Duration::from_secs(1);
/// The machine is told of at once when the person starts or stops, not only
/// at the next look: this long after the last touch he has stopped.
const STILL: Duration = paced_work::pace::STILL;
const MIB: u64 = 1 << 20;

/// The kinds of work, the first to do first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Disc,
    Tags,
    Palettes,
    Pictures,
    Plans,
    Pieces,
    Structures,
}

impl Kind {
    pub(crate) const ALL: [Kind; 7] =
        [Kind::Disc, Kind::Tags, Kind::Palettes, Kind::Pictures, Kind::Plans, Kind::Pieces, Kind::Structures];

    pub(crate) fn key(self) -> &'static str {
        match self {
            Kind::Disc => "disc",
            Kind::Tags => "tags",
            Kind::Palettes => "palettes",
            Kind::Pictures => "pictures",
            Kind::Plans => "plans",
            Kind::Pieces => "building-pieces",
            Kind::Structures => "structures",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Disc => "Your disc",
            Kind::Tags => "The tag library",
            Kind::Palettes => "Palettes",
            Kind::Pictures => "Pictures of things",
            Kind::Plans => "Plans of the levels",
            Kind::Pieces => "Building pieces",
            Kind::Structures => "Ready-made structures",
        }
    }

    fn work(self) -> Work {
        // The most a unit has in memory: what a level takes to read, by what
        // is kept of it meanwhile.
        let (room, most) = match self {
            Kind::Disc => (512, 1),
            Kind::Tags => (512, 1),
            Kind::Palettes => (1024, 0),
            Kind::Pictures => (768, 4),
            Kind::Plans => (1024, 0),
            Kind::Pieces => (2048, 0),
            // The pack is written by one at a time.
            Kind::Structures => (1536, 1),
        };
        let needs = if self == Kind::Pictures { vec![Kind::Palettes.key().to_owned()] } else { Vec::new() };
        Work { key: self.key().into(), name: self.name().into(), needs, rank: self as u32, room: room * MIB, most }
    }
}

/// A read's place in the queue, for the thread that does it.
#[derive(Clone)]
pub(crate) struct Turns {
    desk: Arc<Desk>,
    ticket: Ticket,
    key: &'static str,
}

impl Turns {
    /// Waits until a unit of it may start; the unit is over when what this
    /// gives is dropped. None once `stop` says so, or another read has its
    /// place.
    pub(crate) fn take(&self, stop: &dyn Fn() -> bool) -> Option<Turn<'_>> {
        self.desk.turn(&[self.ticket], stop)
    }

    /// Ends the unit in `held` and waits for the next.
    pub(crate) fn next<'a>(&'a self, held: &mut Option<Turn<'a>>, stop: &dyn Fn() -> bool) {
        self.desk.next_turn(held, self.ticket, stop);
    }

    pub(crate) fn told(&self, done: usize, of: usize, now: &str) {
        self.desk.with(|queue| {
            queue.told(self.ticket, done as u64, of as u64);
            queue.now_at(self.ticket, now);
        });
    }

    pub(crate) fn over(&self, how: Result<(), String>) {
        self.desk.ask(|queue| queue.over(self.ticket, how));
    }

    /// It was stopped: the queue has it no more.
    pub(crate) fn gone(&self) {
        self.desk.ask(|queue| {
            if queue.ticket(self.key) == Some(self.ticket) {
                queue.drop(self.key);
            }
        });
    }
}

/// What the window sees of the person and of ick's own work.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Seen {
    touched: Option<Instant>,
    flying: bool,
    game: bool,
    building: bool,
}

impl Seen {
    fn works(&self, now: Instant) -> bool {
        self.touched.is_some_and(|at| now.saturating_duration_since(at) < STILL)
    }

    /// What the pace turns on at once.
    fn holds(&self, now: Instant) -> [bool; 4] {
        [self.works(now), self.flying, self.game, self.building]
    }
}

struct Shared {
    desk: Arc<Desk>,
    crew: Crew,
    seen: Mutex<Seen>,
    /// Where what is made is kept.
    disk: PathBuf,
}

impl Shared {
    /// Tells the queue of the machine and the person, and has threads for
    /// what may run.
    fn look(&self) -> std::io::Result<()> {
        let seen = *self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let machine = host_shell::machine();
        self.desk.facts(Facts {
            touched: seen.touched.map(|at| at.elapsed()),
            flying: seen.flying,
            game: seen.game,
            building: seen.building,
            battery: machine.power.battery,
            saving: machine.power.saving,
            heat: match machine.heat {
                host_shell::Heat::Unknown | host_shell::Heat::Fine => Heat::Fine,
                host_shell::Heat::Warm => Heat::Warm,
                host_shell::Heat::Hot => Heat::Hot,
            },
            cores: machine.cores,
            load: machine.load,
            memory: machine.memory.free,
            memory_total: machine.memory.total,
            pressed: machine.short_of_memory(),
            disk: host_shell::files::room(&self.disk),
        });
        self.crew.tend()
    }
}

/// When the work is done, as the person chose it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Setting {
    /// [`Mode::key`]; none for the one it starts with.
    when: Option<String>,
}

pub(crate) struct ReadyWork {
    shared: Arc<Shared>,
    setting: Kept<Setting>,
    /// The thread that looks at the machine was started.
    watched: bool,
    /// What was said last of why nothing is got ready.
    said: Option<String>,
    looked: Option<Instant>,
    /// The disc whose lists are in the queue.
    disc: Option<String>,
    /// What a page asked for, and when it last did.
    asked: Vec<(Kind, Instant)>,
    /// The camera has the mouse.
    pub(crate) flying: bool,
}

/// The place of a worker's thread for a unit that goes at `speed`.
fn begins(speed: Speed) {
    use host_shell::thread::{Place, stand};
    stand(if speed.behind { Place::Behind } else { Place::Low });
}

impl Default for ReadyWork {
    fn default() -> Self {
        Self::of(Kept::named(SETTING))
    }
}

impl ReadyWork {
    pub(super) fn at(root: &std::path::Path) -> Self {
        Self::of(Kept::at(root, SETTING))
    }

    fn of(setting: Kept<Setting>) -> Self {
        let start = Instant::now();
        let desk = Arc::new(Desk::new(move || start.elapsed(), begins));
        let mode = setting.now().when.as_deref().and_then(Mode::of).unwrap_or_default();
        desk.with(|queue| queue.set_mode(mode));
        let crew = Crew::new(desk.clone());
        let shared = Shared { desk, crew, seen: Mutex::default(), disk: agent_proto::cache_dir() };
        Self { shared: Arc::new(shared), setting, watched: false, said: None, looked: None, disc: None, asked: Vec::new(), flying: false }
    }

    /// Puts a read that has a thread of its own in the queue.
    pub(crate) fn begin(&self, kind: Kind) -> Turns {
        let desk = self.shared.desk.clone();
        let ticket = desk.ask(|queue| queue.put(kind.work()));
        Turns { desk, ticket, key: kind.key() }
    }

    /// The read `kind` ended, on whatever thread it was.
    pub(crate) fn over(&self, kind: Kind, how: Result<(), String>) {
        self.shared.desk.ask(|queue| {
            if let Some(ticket) = queue.ticket(kind.key()) {
                queue.over(ticket, how);
            }
        });
    }

    fn put(&self, kind: Kind, units: Arc<dyn Units>) {
        self.shared.crew.put(kind.work(), units);
    }

    fn has(&self, kind: Kind) -> bool {
        self.shared.desk.look().ticket(kind.key()).is_some()
    }

    /// Every kind of work, in the order it goes.
    pub(crate) fn rows(&self) -> Vec<Row> {
        self.shared.desk.look().rows()
    }

    /// What to tell a person who needs structures the pack has not got: how
    /// far the pack is, or what keeps it. None when no more are to come.
    pub(crate) fn structures_to_come(&self) -> Option<String> {
        let row = self.rows().into_iter().find(|row| row.key == Kind::Structures.key())?;
        match row.state {
            State::Done => None,
            State::Failed(why) => Some(format!("The structures of your disc could not be made: {why}")),
            _ if self.is_paused() => {
                Some("The structures of your disc are not all made, and that work is paused: press Go on in Getting ready".into())
            }
            _ => {
                let far = if row.of == 0 { String::new() } else { format!(", {} of {} levels done", row.done, row.of) };
                Some(format!("The structures of your disc are still being made{far}: ask again in a little"))
            }
        }
    }

    /// The kind that is being done among those with no task of their own in
    /// `App::activity`. A worker that rests between two units has not
    /// stopped.
    pub(super) fn goes_on(&self) -> Option<Row> {
        let own = [Kind::Disc, Kind::Tags, Kind::Palettes].map(Kind::key);
        let queue = self.shared.desk.look();
        let pace = *queue.pace();
        let moves = |row: &Row| {
            let speed = if row.first || row.wanted { pace.wanted } else { pace.all };
            speed.workers > 0 && row.is_left() && !matches!(row.state, State::After(_))
        };
        queue.rows().into_iter().find(|row| !own.contains(&row.key.as_str()) && moves(row))
    }

    /// How fast it goes and why; "" with nothing left to do.
    pub(crate) fn line(&self) -> String {
        self.shared.desk.look().line()
    }

    pub(crate) fn is_left(&self) -> bool {
        self.shared.desk.look().is_left()
    }

    pub(crate) fn is_paused(&self) -> bool {
        self.shared.desk.look().is_paused()
    }

    pub(crate) fn pause(&self, paused: bool) {
        self.shared.desk.ask(|queue| queue.pause(paused));
    }

    /// Does the work called `key` first; none for the order it had.
    pub(crate) fn put_first(&self, key: Option<&str>) -> Result<(), String> {
        self.shared.desk.ask(|queue| queue.put_first(key))
    }

    pub(crate) fn mode(&self) -> Mode {
        self.shared.desk.look().mode()
    }

    pub(crate) fn set_mode(&mut self, mode: Mode) -> Result<(), String> {
        self.setting.change(|kept| kept.when = Some(mode.key().to_owned())).map_err(|e| e.to_string())?;
        self.shared.desk.ask(|queue| queue.set_mode(mode));
        Ok(())
    }

    /// A page needs `kind` now. It says so for as long as it does.
    pub(crate) fn wants(&mut self, kind: Kind) {
        let now = Instant::now();
        match self.asked.iter_mut().find(|(of, _)| *of == kind) {
            Some((_, at)) => *at = now,
            None => self.asked.push((kind, now)),
        }
    }

    /// Keeps a thread that looks at the machine each second, for as long as
    /// this is there: the window draws less often than that while nothing
    /// moves in it.
    fn watch(&self) -> Result<(), String> {
        let shared: Weak<Shared> = Arc::downgrade(&self.shared);
        let run = move || {
            while let Some(shared) = shared.upgrade() {
                // A machine with no thread to give has none at the next look
                // either: what waits goes on waiting.
                let _ = shared.look();
                drop(shared);
                std::thread::sleep(LOOK);
            }
        };
        let begun = std::thread::Builder::new().name("ready pace".into()).spawn(run);
        begun.map(drop).map_err(|e| format!("nothing is got ready in the background: {e}"))
    }

    /// Work that is not real, on a machine that is quiet: what a test, a
    /// walk or a picture of the page has to show. Every row is
    /// `(kind, done, of, at)`.
    pub(crate) fn hold(&mut self, rows: &[(Kind, u64, u64, &str)]) {
        let quiet = Facts { cores: 10, ..Facts::default() };
        self.shared.desk.facts(quiet);
        self.shared.desk.ask(|queue| {
            for &(kind, done, of, at) in rows {
                let ticket = queue.put(kind.work());
                queue.told(ticket, done, of);
                queue.now_at(ticket, at);
                if of > 0 && done == of {
                    queue.over(ticket, Ok(()));
                } else {
                    // The first of them is at a unit.
                    let _ = queue.start(&[ticket], Duration::ZERO);
                }
            }
        });
    }
}

/// A word for how a piece stands, for an agent.
fn stands(state: &State) -> &'static str {
    match state {
        State::Running => "running",
        State::Waiting => "waiting",
        State::After(_) => "after",
        State::Done => "done",
        State::Failed(_) => "failed",
    }
}

impl App {
    /// The window's part, once a frame: what the person does, what the open
    /// page needs, and the work of the disc at hand.
    pub(crate) fn tick_ready_work(&mut self) {
        if cfg!(test) || self.no_window {
            return;
        }
        let now = Instant::now();
        let seen = Seen {
            touched: self.pairing.hand.touched(now),
            flying: self.ready_work.flying,
            game: matches!(self.pairing.play_state, PlayState::Booting | PlayState::Playing) && !self.pairing.at_rest(),
            building: self.rebuild.busy() || self.new_map_running().is_some() || self.xbox.exporting() || self.jobs.running().next().is_some(),
        };
        let was = std::mem::replace(&mut *self.ready_work.shared.seen.lock().unwrap_or_else(|e| e.into_inner()), seen);
        let is_due = self.ready_work.looked.is_none_or(|at| now.saturating_duration_since(at) >= LOOK);
        // `was` as it stood then: a touch after a still while is a change.
        let turned = was.holds(now) != seen.holds(now);
        if !is_due && !turned {
            return;
        }
        if turned && let Err(e) = self.ready_work.shared.look() {
            self.info_once(format!("nothing is got ready in the background: {e}"));
        }
        if is_due {
            self.ready_work.looked = Some(now);
            self.ready_wanted(now);
            self.ready_begin();
        }
    }

    /// What the page in front waits for goes before the rest.
    fn ready_wanted(&mut self, now: Instant) {
        let front = self.front_page();
        let reading = self.reading();
        let first = reading.as_ref().is_some_and(|r| r.first);
        if first || (reading.is_some() && front == Page::Link(LinkPage::GettingReady)) {
            self.ready_work.wants(Kind::Disc);
            self.ready_work.wants(Kind::Tags);
        }
        if self.object_thumbnails.waiting() {
            self.ready_work.wants(Kind::Pictures);
        }
        if !self.building_wants().is_empty() {
            self.ready_work.wants(Kind::Pieces);
        }
        let asked = &mut self.ready_work.asked;
        asked.retain(|(_, at)| now.saturating_duration_since(*at) < 2 * LOOK);
        let keys: Vec<&str> = Kind::ALL.into_iter().filter(|kind| asked.iter().any(|(of, _)| of == kind)).map(Kind::key).collect();
        self.ready_work.shared.desk.ask(|queue| queue.want(&keys));
    }

    /// Puts what the disc at hand still needs in the queue, and the thread
    /// that looks at the machine beside it.
    fn ready_begin(&mut self) {
        if !std::mem::replace(&mut self.ready_work.watched, true)
            && let Err(why) = self.ready_work.watch()
        {
            self.error(why);
        }
        let catalogue = match self.palettes_now() {
            Ok(catalogue) => catalogue,
            Err(why) => return self.info_once(why),
        };
        let disc = self.palettes.disc().map(str::to_owned);
        if disc != self.ready_work.disc {
            self.ready_lists(disc);
        }
        if self.ready_work.disc.is_none() {
            return;
        }
        if catalogue.is_some() {
            if !self.ready_work.has(Kind::Palettes) {
                self.ready_work.begin(Kind::Palettes).over(Ok(()));
            }
        } else if self.palettes.progress().is_none() && self.palettes.read_well()
            && let Err(why) = self.palettes_read(false)
        {
            self.info_once(why);
        }
    }

    /// The lists of the disc called `disc`, in place of another's.
    fn ready_lists(&mut self, disc: Option<String>) {
        self.ready_work.disc = disc.clone();
        let lists = [Kind::Pictures, Kind::Plans, Kind::Pieces, Kind::Structures];
        lists.map(|kind| self.ready_work.shared.crew.drop_work(kind.key()));
        let (Some(disc), Some(source)) = (disc, self.whole_disc().map(Arc::new)) else { return };
        let name = |stem: &String| (stem.clone(), self.name_of_map(stem));
        let mut maps: Vec<(String, String)> = source
            .map_names()
            .iter()
            .filter(|stem| !::tags::repo::store::is_shared_cache(&stem.to_ascii_lowercase()))
            .map(name)
            .collect();
        // The levels somebody opened lately before the rest.
        let recent: Vec<String> = self.recent_levels().iter().filter_map(|level| level.with.identity()).map(|(_, stem)| stem).collect();
        maps.sort_by_key(|(stem, _)| recent.iter().position(|r| r.eq_ignore_ascii_case(stem)).unwrap_or(recent.len()));
        let work = &self.ready_work;
        if let Some(file) = self.palettes.file() {
            work.put(Kind::Pictures, super::object_pictures::ahead(disc, source.clone(), file));
        }
        work.put(Kind::Plans, Arc::new(crate::play::level_view::bsp_cache::Plans::new(source.clone(), maps.clone())));
        work.put(Kind::Pieces, Arc::new(units::Pieces::new(source.clone(), maps.clone())));
        work.put(Kind::Structures, Arc::new(units::Structures::new(source, maps, self.data_root())));
    }

    /// Says `why` in the log unless it was the last thing said there.
    fn info_once(&mut self, why: String) {
        if self.ready_work.said.as_ref() != Some(&why) {
            self.info(why.clone());
            self.ready_work.said = Some(why);
        }
    }

    /// `ready.status`.
    pub(crate) fn ready_json(&self) -> Value {
        let work = &self.ready_work;
        let rows: Vec<Value> = work
            .rows()
            .into_iter()
            .map(|row| {
                let why = match &row.state {
                    State::Failed(why) => Some(why.clone()),
                    State::After(name) => Some(format!("{name} first")),
                    _ => (row.lost > 0).then(|| row.why.clone()),
                };
                json!({
                    "key": row.key, "name": row.name, "state": stands(&row.state), "done": row.done, "total": row.of,
                    "now": row.now, "left_out": row.lost, "why": why, "first": row.first, "wanted": row.wanted,
                })
            })
            .collect();
        json!({
            "line": host_shell::words::say(&work.line()),
            "paused": work.is_paused(),
            "when": work.mode().key(),
            "work": rows,
        })
    }
}

#[cfg(test)]
#[path = "ready_work_tests.rs"]
mod tests;
