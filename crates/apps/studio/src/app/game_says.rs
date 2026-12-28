//! What the running game says is wrong with the level that is open
//! (docs/apps/studio/game-text.md). A thread of its own reads the game's log
//! and its stopped scripts about once a second, so neither the picture nor
//! Play waits for it. The words are `game_errors`'; this side finds what each
//! is about in the level: the tag, where it is placed, the line of a script.
//!
//! Nothing here keeps a game awake: it reads a game that is paired and
//! running, and stops with it.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::time::{Duration, Instant};

use agent_proto::discover::MapMatch;
use agent_proto::{At, Client, Endpoint, Phase, Status, method};
use game_errors::{Kind, Level, Now, Report, Reports, Said, Stop, Subject};
use hs::Item;
use scenario_edit::BlockKind;
use serde_json::{Value, json};

use super::problems::{Problem, Seen};
use super::script_live::At as Place;
use super::scripts::nav;
use super::shell::Dest;
use super::{Action, App, tag_api};
use crate::api::checks::Severity;
use crate::play::{pair, world_cut};

/// The source and the area of its rows in Problems.
pub(crate) const AREA: &str = "game";
const EVERY: Duration = Duration::from_secs(1);
const TIMEOUT: Duration = Duration::from_secs(2);
/// How long after a reader stopped another is tried.
const AGAIN: Duration = Duration::from_secs(5);

/// Which of its lines are over the level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Show {
    Off,
    /// What whoever makes the level can put right.
    #[default]
    Errors,
    /// What the program itself lacks too.
    Everything,
}

impl Show {
    pub(crate) const ALL: [Show; 3] = [Show::Off, Show::Errors, Show::Everything];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Show::Off => "Off",
            Show::Errors => "Errors",
            Show::Everything => "Everything",
        }
    }

    pub(crate) fn does(self) -> &'static str {
        match self {
            Show::Off => "Keeps what the game says out of the picture. Problems still lists it",
            Show::Errors => "Writes what is wrong with the level over the picture while the game runs",
            Show::Everything => "Writes what the game itself cannot do yet as well",
        }
    }

    /// Its name in the file of what the World shows.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Show::Off => "game_text_off",
            Show::Errors => "game_text_errors",
            Show::Everything => "game_text_everything",
        }
    }
}

/// How a reading follows the one before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    Same,
    /// The same game began the same level again.
    Again,
    /// Another level, or another game.
    Other,
    /// The load that was seen to begin was of another level.
    Landed,
}

/// The run of a level a reading is of.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Run {
    ticks: u64,
    activation: u64,
    map: Option<String>,
    map_ticks: u64,
    loading: bool,
}

impl Run {
    fn of(at: &At) -> Self {
        Self {
            ticks: at.ticks,
            activation: at.activation,
            map: at.map.clone(),
            map_ticks: at.map_ticks,
            loading: at.phase == Phase::Loading,
        }
    }

    fn after(&self, last: Option<&Run>) -> Turn {
        let Some(last) = last else { return Turn::Other };
        // The game's own count never goes back while it runs.
        if self.ticks < last.ticks {
            return Turn::Other;
        }
        if self.map != last.map && self.map.is_some() && last.map.is_some() {
            return if last.loading { Turn::Landed } else { Turn::Other };
        }
        let began = self.loading && !last.loading;
        // A load was seen to begin, so what follows it is the same run.
        let missed = !last.loading && (self.activation != last.activation || self.map_ticks < last.map_ticks);
        if began || missed { Turn::Again } else { Turn::Same }
    }
}

/// How far the game was read, so another reader goes on from there.
#[derive(Clone, Debug, Default)]
struct Mark {
    run: Option<Run>,
    log: u64,
    faults: u64,
}

struct Reading {
    mark: Mark,
    turn: Turn,
    /// The level it was in, and whether that was running.
    map: Option<String>,
    in_level: bool,
    map_ticks: u64,
    /// Lines of the log, then the scripts that stopped.
    lines: Vec<Said>,
    stops: Vec<Said>,
}

/// The lines of a `log.read` answer that are complaints, and where to go on.
fn lines(reply: &Value) -> Result<(Vec<Said>, u64), String> {
    let entries = reply["entries"].as_array().ok_or("log.read answered no entries")?;
    let next = reply["next"].as_u64().ok_or("log.read answered no next")?;
    let said = entries.iter().filter_map(|e| {
        game_errors::heard(e["target"].as_str()?, e["level"].as_str()?, e["message"].as_str()?)
    });
    Ok((said.collect(), next))
}

/// The stops of an `hs.faults` answer after the first `since`, and how many
/// there are in all.
fn stops(reply: &Value, since: u64) -> Result<(Vec<Said>, u64), String> {
    let rows = reply["faults"].as_array().ok_or("hs.faults answered no list")?;
    // A game from before `since` answers all of them each time.
    let (skip, all) = match reply["next"].as_u64() {
        Some(next) => (0, next),
        None => (since as usize, rows.len() as u64),
    };
    let text = |v: &Value| v.as_str().map(str::to_owned);
    let said = rows.iter().skip(skip).map(|row| {
        let at = &row["at"];
        let place = |at: &Value| {
            Some(game_errors::At {
                within: text(&at["within"])?,
                token: u32::try_from(at["token"].as_u64()?).ok()?,
                line: u32::try_from(at["line"].as_u64()?).ok()?,
            })
        };
        game_errors::stopped(Stop {
            script: text(&row["script"]),
            function: text(&row["builtin"]),
            at: place(at),
            error: text(&row["error"]).unwrap_or_default(),
        })
    });
    Ok((said.collect(), all))
}

fn read(client: &mut Client, mark: &Mark) -> Result<Reading, String> {
    let why = |e: agent_proto::CallError| e.to_string();
    let status: Status = serde_json::from_value(client.call(method::STATUS, Value::Null).map_err(why)?).map_err(|e| e.to_string())?;
    let mut run = Run::of(&status.at);
    let turn = run.after(mark.run.as_ref());
    if run.map.is_none() && turn != Turn::Other {
        // A load may not name its level: the one before is what the next
        // name is told apart from.
        run.map = mark.run.as_ref().and_then(|last| last.map.clone());
    }
    let mut next = mark.clone();
    if turn == Turn::Other && mark.run.as_ref().is_some_and(|last| run.ticks < last.ticks) {
        // Another game has a log of its own.
        next.log = 0;
    }
    if turn != Turn::Same {
        next.faults = 0;
    }
    let log = client.call("log.read", json!({"since": next.log, "level": "warn"})).map_err(why)?;
    let (lines, log) = lines(&log)?;
    next.log = log;
    let mut found = Vec::new();
    // No scripts are loaded in the menu and during a load.
    if !run.loading && world_cut::in_level(&status.at) {
        let mut reply = client.call("hs.faults", json!({"since": next.faults})).map_err(why)?;
        let (mut said, mut all) = stops(&reply, next.faults)?;
        if all < next.faults {
            // The scripts began again between two readings.
            reply = client.call("hs.faults", json!({"since": 0})).map_err(why)?;
            (said, all) = stops(&reply, 0)?;
        }
        found = said;
        next.faults = all;
    }
    next.run = Some(run);
    Ok(Reading {
        turn,
        map: status.at.map.clone(),
        in_level: world_cut::in_level(&status.at),
        map_ticks: status.at.map_ticks,
        lines,
        stops: found,
        mark: next,
    })
}

struct Reader {
    endpoint: Endpoint,
    answers: Receiver<Result<Reading, String>>,
    /// Dropped with the reader: the thread ends at once.
    _stop: SyncSender<()>,
}

fn follow(endpoint: &Endpoint, mut mark: Mark) -> std::io::Result<Reader> {
    let (answer, answers) = mpsc::channel();
    let (stop, stopped) = mpsc::sync_channel::<()>(0);
    let to = endpoint.clone();
    std::thread::Builder::new().name("game-says".into()).spawn(move || {
        let opened = if matches!(to, Endpoint::Lab { .. }) {
            crate::play::link::lab_client(&to, TIMEOUT).map(|(client, relay)| (client, Some(relay))).map_err(|e| e.to_string())
        } else {
            Client::connect_with_timeout(&to, Some(TIMEOUT)).map(|client| (client, None)).map_err(|e| e.to_string())
        };
        let (mut client, _relay) = match opened {
            Ok(pair) => pair,
            Err(why) => {
                let _ = answer.send(Err(why));
                return;
            }
        };
        if let Err(why) = client.set_timeout(Some(TIMEOUT)) {
            let _ = answer.send(Err(why.to_string()));
            return;
        }
        loop {
            let reading = read(&mut client, &mark);
            let failed = reading.is_err();
            if let Ok(reading) = &reading {
                mark = reading.mark.clone();
            }
            if answer.send(reading).is_err() || failed {
                return;
            }
            if !matches!(stopped.recv_timeout(EVERY), Err(mpsc::RecvTimeoutError::Timeout)) {
                return;
            }
        }
    })?;
    Ok(Reader { endpoint: endpoint.clone(), answers, _stop: stop })
}

/// What a report is about, found in the open level.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Known {
    /// Its name as the level's pages write it.
    pub name: String,
    /// The tag, when it is one the level has.
    pub asset: Option<String>,
    /// Every placement of it.
    pub placed: Vec<(BlockKind, usize)>,
    /// Its place in the scripts.
    pub script: Option<Place>,
}

/// What pressing a line does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Goes {
    Placed,
    Script,
    Tag,
    Nowhere,
}

impl Known {
    pub(crate) fn goes(&self) -> Goes {
        if self.script.is_some() {
            Goes::Script
        } else if !self.placed.is_empty() {
            Goes::Placed
        } else if self.asset.is_some() {
            Goes::Tag
        } else {
            Goes::Nowhere
        }
    }

    /// What a press does, for a tooltip and the status bar.
    pub(crate) fn does(&self) -> String {
        match (self.goes(), self.placed.len()) {
            (Goes::Script, _) => "Goes to its line in the scripts".to_owned(),
            (Goes::Placed, 1) => format!("Goes to {}", self.name),
            (Goes::Placed, n) => format!("Selects every {} in the level, {n} of them", self.name),
            (Goes::Tag, _) => format!("Opens {}, which stands nowhere in the level itself", self.name),
            (Goes::Nowhere, _) => String::new(),
        }
    }

    /// What Return does as well, when that is not the same.
    pub(crate) fn opens(&self) -> &'static str {
        if self.goes() == Goes::Placed && self.asset.is_some() { "Open the tag" } else { "" }
    }
}

/// What the subjects were last looked up in.
type Looked = (u64, u64, u64, Option<Option<u64>>);

pub(crate) struct GameSays {
    pub reports: Reports,
    known: HashMap<u64, Known>,
    looked: Option<Looked>,
    listed: Option<Looked>,
    reader: Option<Reader>,
    mark: Mark,
    /// The endpoint [`Self::mark`] is of.
    of: Option<Endpoint>,
    /// The last report from before the level was begun again.
    before: u64,
    /// The level the reports are of.
    map: Option<String>,
    began: Instant,
    /// When a reader may be started again after one that failed.
    again: Option<Instant>,
    /// Why the game could not be read, as last tried.
    pub trouble: Option<String>,
    /// The line the pointer is on.
    pub lit: Option<u64>,
}

impl Default for GameSays {
    fn default() -> Self {
        Self {
            reports: Reports::default(),
            known: HashMap::new(),
            looked: None,
            listed: None,
            reader: None,
            mark: Mark::default(),
            of: None,
            before: 0,
            map: None,
            began: Instant::now(),
            again: None,
            trouble: None,
            lit: None,
        }
    }
}

impl GameSays {
    pub(crate) fn known(&self, id: u64) -> Option<&Known> {
        self.known.get(&id)
    }

    /// Seconds on the clock the lines fade by.
    pub(crate) fn now(&self) -> f64 {
        self.began.elapsed().as_secs_f64()
    }

    fn take(&mut self, reading: Reading, rate: Option<f64>) {
        match reading.turn {
            Turn::Same => {}
            // The game says most things once however often a level is begun,
            // so what its log said of this level still stands. A script that
            // stopped has not stopped in this run.
            Turn::Again => {
                self.before = self.reports.rows().last().map_or(0, |r| r.id);
                self.reports.keep(|r| r.kind != Kind::Script || matches!(r.subject, Subject::Name(_)));
            }
            Turn::Other => self.reports.clear(),
            // What was said during the load is of the level it was of.
            Turn::Landed => self.reports.keep(|r| r.id > self.before),
        }
        if reading.map.is_some() {
            self.map = reading.map;
        }
        let level = reading.in_level.then_some(rate).flatten().map(|rate| (reading.map_ticks as f64 / rate) as f32);
        let now = Now { level, reader: self.now() };
        for said in reading.lines.into_iter().chain(reading.stops) {
            self.reports.add(said, now);
        }
        self.mark = reading.mark;
        self.trouble = None;
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Once a frame, drawn or not: takes what the reader answered and starts
    /// or stops it with the game.
    pub(crate) fn poll_game_says(&mut self) {
        let endpoint = match crate::api::preview::paired(self) {
            Ok((endpoint, false)) if self.session.is_open() => Some(endpoint),
            _ => None,
        };
        if self.game_says.reader.as_ref().is_some_and(|r| Some(&r.endpoint) != endpoint.as_ref()) {
            self.game_says.reader = None;
        }
        let rate = self.pairing.mirror.as_ref().and_then(|s| s.tick_rate()).filter(|r| r.is_finite() && *r > 0.0);
        while let Some(reader) = &self.game_says.reader {
            match reader.answers.try_recv() {
                Ok(Ok(reading)) => self.game_says.take(reading, rate),
                Ok(Err(why)) => self.game_says_failed(why),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.game_says_failed("the reader stopped".to_owned()),
            }
        }
        let now = Instant::now();
        if let Some(endpoint) = endpoint
            && self.game_says.reader.is_none()
            && self.game_says.again.is_none_or(|at| now >= at)
        {
            if self.game_says.of.as_ref() != Some(&endpoint) {
                self.game_says.mark = Mark::default();
                self.game_says.of = Some(endpoint.clone());
            }
            match follow(&endpoint, self.game_says.mark.clone()) {
                Ok(reader) => self.game_says.reader = Some(reader),
                Err(why) => self.game_says_failed(why.to_string()),
            }
        }
        self.look_up_game_says();
    }

    fn game_says_failed(&mut self, why: String) {
        self.game_says.reader = None;
        self.game_says.again = Some(Instant::now() + AGAIN);
        self.game_says.trouble = Some(why);
    }

    /// Which of the lines are over the level.
    pub(crate) fn game_text(&self) -> Show {
        self.world_show.said()
    }

    pub(crate) fn set_game_text(&mut self, show: Show) {
        if let Err(e) = self.world_show.keep_said(show, &self.layers) {
            self.error(format!("What the World shows was not kept: {e}"));
        }
    }

    /// The key's and the menu's press: off, or the errors again.
    pub(crate) fn toggle_game_text(&mut self) {
        self.set_game_text(if self.game_text() == Show::Off { Show::Errors } else { Show::Off });
    }

    /// Whether a game is running the level that is open, so that its text is
    /// there to choose.
    pub(crate) fn game_says_live(&self) -> bool {
        crate::api::preview::paired(self).is_ok() && self.game_says_here()
    }

    /// Whether what was said is of the level that is open.
    pub(crate) fn game_says_here(&self) -> bool {
        self.session.is_open()
            && self.game_says.map.as_deref().is_some_and(|map| pair::map_match(self, Some(map)) == MapMatch::Same)
    }

    /// Why the running game's rows are not kept up, None while it is read.
    pub(crate) fn game_says_off(&self) -> Option<String> {
        if let Some(why) = &self.game_says.trouble {
            return Some(format!("The running game could not be read: {why}"));
        }
        match crate::api::preview::paired(self) {
            Err(_) => Some("No game is running".to_owned()),
            Ok((_, true)) => Some("The game is paused".to_owned()),
            Ok(_) if self.game_says.map.is_none() => Some("The game has not been read yet".to_owned()),
            Ok(_) if !self.game_says_here() => Some("The game is in another level".to_owned()),
            Ok(_) => None,
        }
    }

    /// Finds what each report is about, once for each change of the reports,
    /// the level or its scripts, and lists them in Problems.
    fn look_up_game_says(&mut self) {
        let key = (self.session.world_rev(), self.session.placement_rev(), self.game_says.reports.changes(), self.scripts.for_rev);
        if self.game_says.looked != Some(key) {
            let here = self.game_says_here();
            if here && !self.game_says.reports.rows().is_empty() {
                self.sync_tags();
            }
            let known: HashMap<u64, Known> =
                if here { self.game_says.reports.rows().iter().map(|r| (r.id, self.known(r))).collect() } else { HashMap::new() };
            let places: HashMap<u64, [f32; 3]> = known.iter().filter_map(|(id, k)| Some((*id, self.only_place(&k.placed)?))).collect();
            self.game_says.known = known;
            self.game_says.reports.place(|r| places.get(&r.id).copied());
            self.game_says.looked = Some((key.0, key.1, self.game_says.reports.changes(), key.3));
        }
        if self.game_says.listed != self.game_says.looked {
            self.game_says.listed = self.game_says.looked;
            self.list_game_says();
        }
    }

    /// Where the one thing `placed` is. Several have no one place.
    fn only_place(&self, placed: &[(BlockKind, usize)]) -> Option<[f32; 3]> {
        let [(block, index)] = placed else { return None };
        self.session.markers().iter().find(|m| m.block == *block && m.index == *index).map(|m| m.position)
    }

    fn known(&self, report: &Report) -> Known {
        let mut known = Known::default();
        match &report.subject {
            Subject::Level => known.name = self.loaded_map().map(|map| self.name_of_map(map)).unwrap_or_default(),
            Subject::Tag(id) => match self.tags.tags().iter().find(|t| t.id.0 == *id) {
                Some(tag) => {
                    known.name = tag_api::path_leaf(&tag.name).unwrap_or(&tag.name).to_owned();
                    known.asset = Some(format!("tag:{}:{}", ::tags::defs::fourcc_text(tag.group), tag.name));
                    known.placed = self.session.markers().iter().filter(|m| m.object == Some(tag.id)).map(|m| (m.block, m.index)).collect();
                }
                // The game has a tag the open level has not: the level was
                // changed since, or the game made it.
                None => known.name = format!("Tag {id:#010x}"),
            },
            Subject::Name(name) => known.name = name.clone(),
            Subject::Script(name) => {
                known.name = name.clone();
                let at = report.at.as_ref();
                known.script = Some(match at {
                    Some(at) => Place { token: at.token, within: at.within.clone() },
                    None => Place { token: 0, within: name.clone() },
                });
            }
        }
        if report.kind == Kind::Script && let Subject::Name(function) = &report.subject {
            known.script = self.first_call(function);
        }
        known
    }

    /// Where the level's scripts first call `function`, once they are read.
    fn first_call(&self, function: &str) -> Option<Place> {
        let l = self.scripts_loaded().ok()?;
        l.entries.iter().filter(|e| matches!(e.source.item, Item::Script(_))).find_map(|e| {
            let named = script_steps::Find { case: false, whole: true };
            let call = script_steps::find([e.source.source.as_str()], function, named).into_iter().next()?;
            let token = script_steps::token_at(&e.source.source, call.range.start)?;
            Some(Place { token, within: e.source.name.clone() })
        })
    }

    /// Goes to what report `id` is about: selects what is placed, opens the
    /// script at its line, or opens the tag.
    pub(crate) fn go_to_game_says(&mut self, id: u64) {
        let Some(known) = self.game_says.known(id).cloned() else {
            return self.error("The level has changed since the game said that".to_owned());
        };
        let gone = match known.goes() {
            Goes::Placed => self.go(Dest::Level).map(|()| {
                self.dispatch(Action::SelectMany(known.placed));
                self.dispatch(Action::FocusSelected);
            }),
            Goes::Script => self.go_to_script_place(known.script.as_ref()),
            Goes::Tag => return self.open_game_says(id),
            Goes::Nowhere => {
                let said = self.game_says.reports.get(id).map(|r| r.sentence.clone()).unwrap_or_default();
                self.info(format!("{said}: nothing in the level to go to"));
                Ok(())
            }
        };
        if let Err(why) = gone {
            self.error(why);
        }
    }

    /// Opens the tag report `id` is about, at the field when one is named.
    pub(crate) fn open_game_says(&mut self, id: u64) {
        let field = self.game_says.reports.get(id).and_then(|r| r.field);
        let Some(asset) = self.game_says.known(id).and_then(|k| k.asset.clone()) else {
            return self.go_to_game_says(id);
        };
        let gone = match field {
            Some(field) => self.go(Dest::Field { asset, field: field.to_owned() }),
            None => self.go(Dest::Key(asset)),
        };
        if let Err(why) = gone {
            self.error(why);
        }
    }

    fn go_to_script_place(&mut self, place: Option<&Place>) -> Result<(), String> {
        let place = place.ok_or("The scripts have not been read yet")?;
        self.go(Dest::Key("scripts".into()))?;
        self.sync_scripts();
        let l = self.scripts_loaded()?;
        let (item, entry) = l
            .find(&place.within)
            .and_then(|item| Some((item, l.entry(item)?)))
            .ok_or_else(|| format!("No script is called {} here any more", place.within))?;
        let source = &entry.source.source;
        let key = nav::Key::of(&l.map, entry);
        // The place is in the text the game runs, and the page has the one
        // that is typed.
        let runs = self.scripts.swap.text_of(&key).unwrap_or(source);
        {
            let mut drafts = self.scripts.drafts.borrow_mut();
            let draft = drafts.entry(key).or_insert_with(|| nav::Draft::new(source));
            if let Some((range, _)) = script_steps::token_place(runs, place.token)
                && let Some(first) = script_steps::moved(runs, &draft.text, range.start)
                && draft.text.get(first..first + range.len()).is_some()
            {
                draft.select(first, first + range.len());
            }
        }
        self.scripts.selected = Some(item);
        Ok(())
    }

    /// The reports in Problems, in place of the ones it had.
    fn list_game_says(&mut self) {
        let rows = self.game_says_rows();
        let seen = self.game_says_seen();
        self.problems.seen = seen;
        self.problems.replace_rows(AREA, rows);
    }

    /// The reports of the open level as rows of Problems.
    pub(crate) fn game_says_rows(&self) -> Vec<Problem> {
        if !self.game_says_here() {
            return Vec::new();
        }
        self.game_says.reports.rows().iter().map(|r| {
            let known = self.game_says.known(r.id).cloned().unwrap_or_default();
            Problem {
                source: AREA,
                area: AREA.to_owned(),
                code: code(r.id),
                severity: match (r.kind, r.level) {
                    // What the program lacks is nothing to put right here.
                    (Kind::Program, _) => Severity::Note,
                    (_, Level::Error) => Severity::Error,
                    (_, Level::Warning) => Severity::Warning,
                },
                message: r.sentence.clone(),
                target: known.name,
                path: None,
                asset: known.asset,
                tool: None,
                field: r.field.map(str::to_owned),
                at: None,
            }
        }).collect()
    }

    fn game_says_seen(&self) -> HashMap<String, Seen> {
        let seen = |r: &Report| Seen { times: r.times, first: r.first, kind: r.kind.name(), position: r.position, said: r.raw.clone(), line: r.at.clone().map(|at| (at.within, at.line)) };
        self.game_says.reports.rows().iter().map(|r| (code(r.id), seen(r))).collect()
    }

    /// The report a row of Problems is of.
    pub(crate) fn game_says_of(&self, p: &Problem) -> Option<u64> {
        let id = (p.area == AREA).then(|| p.code.strip_prefix("game.")?.parse().ok())??;
        self.game_says.reports.get(id).map(|r| r.id)
    }

    /// The stops in script `name`, each with where it is and what to say.
    pub(crate) fn game_stops_in(&self, name: &str) -> Vec<(Place, String)> {
        if !self.game_says_here() {
            return Vec::new();
        }
        self.game_says.reports.rows().iter().filter(|r| matches!(r.subject, Subject::Script(_))).filter_map(|r| {
            let at = r.at.as_ref().filter(|at| at.within == name)?;
            Some((Place { token: at.token, within: at.within.clone() }, r.said.strip_prefix("stopped: ").unwrap_or(&r.said).to_owned()))
        }).collect()
    }
}

fn code(id: u64) -> String {
    format!("game.{id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(ticks: u64, activation: u64, map: Option<&str>, map_ticks: u64, loading: bool) -> Run {
        Run { ticks, activation, map: map.map(str::to_owned), map_ticks, loading }
    }

    #[test]
    fn a_level_begun_again_and_another_level_are_told_apart() {
        let first = run(100, 1, Some("lockout"), 50, false);
        assert_eq!(first.after(None), Turn::Other);
        assert_eq!(run(160, 1, Some("lockout"), 110, false).after(Some(&first)), Turn::Same);
        // The load is seen, and what follows it is that run.
        let load = run(160, 1, Some("lockout"), 0, true);
        assert_eq!(load.after(Some(&first)), Turn::Again);
        assert_eq!(run(190, 2, Some("lockout"), 30, false).after(Some(&load)), Turn::Same);
        // The load fell between two readings.
        assert_eq!(run(400, 2, Some("lockout"), 90, false).after(Some(&first)), Turn::Again);
        assert_eq!(run(400, 1, Some("lockout"), 10, false).after(Some(&first)), Turn::Again);
        assert_eq!(run(400, 2, Some("ascension"), 90, false).after(Some(&first)), Turn::Other);
        assert_eq!(run(20, 1, Some("lockout"), 60, false).after(Some(&first)), Turn::Other);
    }

    #[test]
    fn only_the_complaints_of_a_log_answer_are_taken() {
        let reply = json!({"entries": [
            {"seq": 4, "ms": 1, "level": "info", "target": "sim", "message": "begun"},
            {"seq": 5, "ms": 2, "level": "error", "target": "gap", "message": "hs builtin gap: `cinematic_lighting`"}
        ], "next": 9, "lost": 0});
        let (said, next) = lines(&reply).unwrap();
        assert_eq!((said.len(), next), (1, 9));
        assert_eq!(said[0].subject, Subject::Name("cinematic_lighting".into()));
        assert!(lines(&json!({"error": "no"})).is_err());
    }

    #[test]
    fn a_stop_is_taken_once_from_a_game_with_since_and_from_one_without() {
        let row = |script: &str| json!({"script": script, "error": "thread pool is full", "builtin": null, "at": {"token": 3, "line": 2, "within": script}});
        let (said, all) = stops(&json!({"faults": [row("b")], "next": 2}), 1).unwrap();
        assert_eq!((said.len(), all, said[0].at.as_ref().map(|a| a.line)), (1, 2, Some(2)));
        let (said, all) = stops(&json!({"faults": [row("a"), row("b")]}), 1).unwrap();
        assert_eq!((said.len(), all, said[0].subject.clone()), (1, 2, Subject::Script("b".into())));
    }

    fn said(subject: Subject, kind: Kind) -> Said {
        Said { level: Level::Error, kind, subject, said: "stopped: x".into(), sentence: "It stopped: x".into(), field: None, at: None, raw: "x".into() }
    }

    fn reading(turn: Turn, lines: Vec<Said>) -> Reading {
        Reading { mark: Mark::default(), turn, map: Some("lockout".into()), in_level: true, map_ticks: 90, lines, stops: Vec::new() }
    }

    #[test]
    fn another_run_drops_its_scripts_and_another_level_drops_everything() {
        let mut says = GameSays::default();
        let both = vec![said(Subject::Script("a".into()), Kind::Script), said(Subject::Tag(0xe174_0001), Kind::Model)];
        says.take(reading(Turn::Other, both), Some(30.0));
        assert_eq!(says.reports.rows().iter().map(|r| r.first).collect::<Vec<_>>(), [Some(3.0); 2]);
        says.take(reading(Turn::Again, Vec::new()), Some(30.0));
        assert_eq!(says.reports.rows().iter().map(|r| r.kind).collect::<Vec<_>>(), [Kind::Model]);
        says.take(reading(Turn::Other, Vec::new()), None);
        assert!(says.reports.rows().is_empty());
    }

    #[test]
    fn what_is_said_during_a_load_is_of_the_level_that_comes() {
        let old = run(100, 1, Some("lockout"), 50, false);
        // The load names no level, so `read` keeps the one before.
        let load = run(130, 1, Some("lockout"), 0, true);
        assert_eq!(run(130, 1, None, 0, true).after(Some(&old)), Turn::Again);
        assert_eq!(run(190, 2, Some("ascension"), 30, false).after(Some(&load)), Turn::Landed);
        let mut says = GameSays::default();
        says.take(reading(Turn::Other, vec![said(Subject::Tag(0xe174_0001), Kind::Model)]), None);
        says.take(reading(Turn::Again, vec![said(Subject::Tag(0xe175_0002), Kind::Model)]), None);
        assert_eq!(says.reports.rows().len(), 2);
        says.take(reading(Turn::Landed, Vec::new()), None);
        assert_eq!(says.reports.rows().iter().map(|r| r.subject.clone()).collect::<Vec<_>>(), [Subject::Tag(0xe175_0002)]);
    }

    #[test]
    fn a_line_goes_to_what_is_placed_and_opens_its_tag_too() {
        let mut known = Known { name: "warthog".into(), asset: Some("tag:vehi:x\\warthog".into()), ..Known::default() };
        assert_eq!((known.goes(), known.opens()), (Goes::Tag, ""));
        known.placed = vec![(BlockKind::Scenery, 3)];
        assert_eq!((known.goes(), known.opens(), known.does().as_str()), (Goes::Placed, "Open the tag", "Goes to warthog"));
        assert_eq!(Known::default().goes(), Goes::Nowhere);
    }
}
