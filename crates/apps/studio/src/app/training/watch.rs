//! A round of a clanker's training or a match of a playtest, watched in the
//! World: where every bot of it stood, five times a second, out of the trace
//! it left ([`sim_bench::spatial`]), with who was killed when. No game runs
//! for it.
//!
//! A match that left a film too ([`Reel`]) has everything in it drawn with
//! its own model. One that is still played has no trace yet: what is known
//! of it comes from its film alone, as far as that goes.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

use sim_bench::clanker::{Setup, Side};
use agent_proto::Endpoint;
use sim_bench::spatial::{Event, Header, SAMPLE_EVERY, TICK_RATE, Trace, V3};

use super::reel::{Gathered, Reel, Stood};
use super::Training;
use crate::App;
use crate::app::Action;
use crate::app::playtest::{JobId, Run};
use crate::app::sim_work::Lack;
use crate::play::apart::Line;
use crate::play::bodies::NONE;

/// How fast a round may be watched.
pub const SPEEDS: [f32; 4] = [0.5, 1.0, 2.0, 4.0];
/// A longer gap between two stands is a death, not a step missed.
const GAP: u32 = SAMPLE_EVERY * 3;
/// How long the way behind a bot is drawn, seconds.
const TRAIL: f32 = 2.0;
/// How long the place of a kill stays marked, seconds.
const FELL: f32 = 3.0;

/// How far behind the newest a match that is followed stays, seconds: it
/// comes a block of its film at a time, so at real time one has been gone
/// through as the next is there. Past that it goes by faster.
const BEHIND: f32 = film::state::BLOCK_TICKS as f32 / TICK_RATE;

/// Where a bot was at a tick.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stand {
    tick: u32,
    at: V3,
    yaw: f32,
}

/// One bot of the round.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub player: u8,
    pub team: u8,
    /// It is one of the learner's. None is in a match of a playtest.
    pub learner: bool,
    /// What the match's report calls it; empty where there is none.
    pub name: String,
    stands: Vec<Stand>,
}

/// Who was killed, when and where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fell {
    /// Seconds into the round.
    pub at_s: f32,
    pub killer: Option<u8>,
    pub victim: u8,
    pub place: Option<V3>,
}

/// The round on show and where it is at.
#[derive(Clone, Debug, PartialEq)]
pub struct Watching {
    /// The playtest run it is a match of; `None` is a round of a step.
    pub run: Option<String>,
    pub step: u32,
    /// The round's id, or the match's (`JobId::id`).
    pub round: String,
    pub map: String,
    pub game_type: String,
    pub tracks: Vec<Track>,
    pub fell: Vec<Fell>,
    /// Seconds into the round.
    pub at: f32,
    /// How long it is, seconds.
    pub long: f32,
    pub speed: f32,
    pub playing: bool,
    /// It is still being played: it grows, and goes on when more is there.
    pub live: bool,
    /// It keeps up with the newest, however fast the match is played.
    follows: bool,
    /// What each player controls at this moment, out of the film.
    units: BTreeMap<u8, u32>,
    start: u32,
    ticked: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Play(bool),
    /// To this many seconds into the round.
    To(f32),
    Speed(f32),
    /// To the kill after this one, or before.
    Kill { next: bool },
    /// To the newest there is of a match that is still played.
    Newest,
    Close,
}

/// The learner's team in round `id` of `setup`.
fn learner_team(setup: &Setup, id: &str) -> u8 {
    match setup.side {
        Side::Red => 0,
        Side::Blue => 1,
        Side::Both => u8::from(!id.ends_with("-swapped")),
    }
}

impl Track {
    /// Where it stands `tick` ticks into the game, and the way it looks;
    /// `None` while it is dead.
    fn at(&self, tick: f32) -> Option<(V3, f32)> {
        let after = self.stands.partition_point(|s| s.tick as f32 <= tick);
        let a = self.stands.get(after.checked_sub(1)?)?;
        let Some(b) = self.stands.get(after).filter(|b| b.tick - a.tick <= GAP) else {
            return (tick - a.tick as f32 <= SAMPLE_EVERY as f32).then_some((a.at, a.yaw));
        };
        let part = (tick - a.tick as f32) / (b.tick - a.tick).max(1) as f32;
        let to = |from: f32, to: f32| from + (to - from) * part;
        let turn = (b.yaw - a.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        Some((std::array::from_fn(|i| to(a.at[i], b.at[i])), a.yaw + turn * part))
    }
}

impl Watching {
    pub(crate) fn of(step: u32, round: &str, setup: &Setup, trace: &Trace) -> Watching {
        Watching { step, round: round.to_owned(), ..Watching::laid(trace, Some(learner_team(setup, round))) }
    }

    /// The trace laid out by bot; those of team `mine` learn.
    fn laid(trace: &Trace, mine: Option<u8>) -> Watching {
        let start = trace.header.start_tick;
        let mut tracks: Vec<Track> = Vec::new();
        let mut track = |player: u8| {
            tracks.iter().position(|t| t.player == player).unwrap_or_else(|| {
                // Seats are red and blue in turn, for a bot whose spawn
                // named no team.
                let team = player % 2;
                tracks.push(Track { player, team, learner: mine == Some(team), name: String::new(), stands: Vec::new() });
                tracks.len() - 1
            })
        };
        let mut stands: Vec<(usize, Stand)> = Vec::new();
        let mut teams: Vec<(usize, u8)> = Vec::new();
        let mut fell = Vec::new();
        for event in &trace.events {
            match event {
                Event::Sample { tick, player, at, yaw, .. } => stands.push((track(*player), Stand { tick: *tick, at: at.pos, yaw: *yaw })),
                Event::Spawn { player, team: Some(team), .. } => teams.push((track(*player), (*team).max(0) as u8)),
                Event::Kill { tick, killer, victim, .. } => fell.push(Fell {
                    at_s: tick.saturating_sub(start) as f32 / TICK_RATE,
                    killer: killer.map(|k| k.player),
                    victim: victim.player,
                    place: victim.at.map(|p| p.pos),
                }),
                _ => {}
            }
        }
        for (i, stand) in stands {
            tracks[i].stands.push(stand);
        }
        for (i, team) in teams {
            tracks[i].team = team;
            tracks[i].learner = mine == Some(team);
        }
        tracks.sort_by_key(|t| t.player);
        for t in &mut tracks {
            t.stands.sort_by_key(|s| s.tick);
        }
        let header = &trace.header;
        Watching {
            run: None,
            step: 0,
            round: String::new(),
            map: header.map.clone(),
            game_type: header.game_type.clone(),
            tracks,
            fell,
            at: 0.0,
            long: header.seconds(),
            speed: 1.0,
            playing: true,
            live: false,
            follows: false,
            units: BTreeMap::new(),
            start,
            ticked: None,
        }
    }

    /// A match that has just begun to be read from its film.
    fn beginning(run: &Run, job: &JobId) -> Watching {
        let header = Header { map: run.map.clone(), game_type: job.game_type.clone(), ..Header::default() };
        Watching {
            run: Some(run.id.clone()),
            round: job.id(),
            live: true,
            follows: true,
            ..Watching::laid(&Trace { header, events: Vec::new() }, None)
        }
    }

    /// Takes in what the film has more by now: `end` is the tick after its
    /// last. It begins at the newest, and goes on from where it is.
    fn grow(&mut self, more: Gathered, first: u32, end: u32, whole: bool) {
        let begins = self.long == 0.0;
        if begins {
            self.start = first;
        }
        let for_all = more.players.values().all(|(_, team)| *team < 0);
        for (player, (name, team)) in more.players {
            // Each for itself: a colour each.
            let team = if for_all { player } else { team.max(0) as u8 };
            match self.tracks.iter_mut().find(|t| t.player == player) {
                Some(track) => (track.name, track.team) = (name, team),
                None => self.tracks.push(Track { player, team, learner: false, name, stands: Vec::new() }),
            }
        }
        self.tracks.sort_by_key(|t| t.player);
        for ((tick, player, at), yaw) in more.stood {
            if let Some(track) = self.tracks.iter_mut().find(|t| t.player == player) {
                track.stands.push(Stand { tick, at, yaw });
            }
        }
        let start = self.start;
        self.fell.extend(more.killed.into_iter().map(|(tick, k)| Fell {
            at_s: tick.saturating_sub(start) as f32 / TICK_RATE,
            killer: k.killer,
            victim: k.victim,
            place: k.place,
        }));
        self.long = end.saturating_sub(self.start + 1) as f32 / TICK_RATE;
        if begins && self.follows {
            self.at = self.long;
        }
        self.live = !whole;
        self.follows &= self.live;
    }

    /// The match's own tick it is at.
    pub fn game_tick(&self) -> u32 {
        self.tick_at(self.at).max(0.0).round() as u32
    }

    fn tick_at(&self, seconds: f32) -> f32 {
        self.start as f32 + seconds * TICK_RATE
    }

    /// The bots that are alive now: which, where, and the way each looks.
    pub fn now(&self) -> impl Iterator<Item = (&Track, V3, f32)> {
        let tick = self.tick_at(self.at);
        self.tracks.iter().filter_map(move |t| t.at(tick).map(|(at, yaw)| (t, at, yaw)))
    }

    /// Whether the World shows the model of `track`'s character: it lacks
    /// those of `undrawn`, and with none it draws no run at all.
    pub fn has_model(&self, track: &Track, undrawn: Option<&[u32]>) -> bool {
        let unit = self.units.get(&track.player).filter(|unit| **unit != NONE);
        undrawn.is_some_and(|lacks| unit.is_some_and(|unit| !lacks.contains(unit)))
    }

    /// The way `track` came, the oldest first.
    pub fn trail(&self, track: &Track) -> Vec<V3> {
        let (from, to) = (self.tick_at(self.at - TRAIL), self.tick_at(self.at));
        let mut out: Vec<V3> = Vec::new();
        let mut last = None;
        for s in track.stands.iter().filter(|s| (from..=to).contains(&(s.tick as f32))) {
            // It died in between: the way starts again.
            if last.is_some_and(|l| s.tick - l > GAP) {
                out.clear();
            }
            last = Some(s.tick);
            out.push(s.at);
        }
        out
    }

    /// The kills whose places are still marked.
    pub fn just_fell(&self) -> impl Iterator<Item = &Fell> {
        self.fell.iter().filter(|f| (0.0..=FELL).contains(&(self.at - f.at_s)))
    }

    /// Kills of the learner's side and of the other, up to now.
    pub fn score(&self) -> (usize, usize) {
        let mine = |p: u8| self.tracks.iter().any(|t| t.player == p && t.learner);
        let so_far = self.fell.iter().filter(|f| f.at_s <= self.at);
        so_far.filter_map(|f| f.killer.filter(|k| mine(*k) != mine(f.victim))).fold((0, 0), |(a, b), k| if mine(k) { (a + 1, b) } else { (a, b + 1) })
    }

    /// Kills and deaths of `track`, up to now.
    pub fn tally(&self, track: &Track) -> (usize, usize) {
        let so_far = || self.fell.iter().filter(|f| f.at_s <= self.at);
        let kills = so_far().filter(|f| f.killer == Some(track.player) && f.victim != track.player).count();
        (kills, so_far().filter(|f| f.victim == track.player).count())
    }

    /// What it is, in a line.
    pub fn title(&self) -> String {
        match &self.run {
            Some(run) => format!("Run {run}, {}", self.round),
            None => format!("Step {}", self.step),
        }
    }

    fn says_where(self) -> Result<Watching, String> {
        if self.tracks.iter().all(|t| t.stands.is_empty()) {
            return Err(format!("{} says nothing of where its bots were", self.round));
        }
        Ok(self)
    }

    fn to(&mut self, seconds: f32) {
        self.at = seconds.clamp(0.0, self.long);
    }

    fn run(&mut self, by: f32) -> bool {
        if !self.playing {
            return false;
        }
        let was = self.at;
        let speed = if self.follows { ((self.long - self.at) / BEHIND).max(1.0) } else { self.speed };
        self.to(self.at + by * speed);
        self.playing = self.live || self.at < self.long;
        self.at != was || !self.playing
    }
}

/// Read round `dir` of step `n`.
fn read(dir: &Path, n: u32, round: &str, setup: &Setup) -> Result<Watching, String> {
    let trace = Trace::read(&dir.join(sim_bench::spatial::FILE_NAME))?;
    Watching::of(n, round, setup, &trace).says_where()
}

impl Training {
    /// The round that is watched, while `loaded` is its map.
    pub fn round(&self, loaded: Option<&str>) -> Option<&Watching> {
        self.watching.as_ref().filter(|w| loaded.is_some_and(|m| m.eq_ignore_ascii_case(&w.map)))
    }

    pub(super) fn watched(&mut self, op: Op) -> Result<(), String> {
        let w = self.watching.as_mut().ok_or("nothing is being watched")?;
        match op {
            Op::Play(on) => {
                if on && w.at >= w.long && !w.live {
                    w.at = 0.0;
                }
                w.playing = on;
                w.follows &= on;
            }
            Op::To(at) => {
                w.to(at);
                w.follows = false;
            }
            Op::Speed(x) => w.speed = x.clamp(SPEEDS[0], SPEEDS[SPEEDS.len() - 1]),
            Op::Newest if !w.live => return Err("it has ended: nothing newer comes".into()),
            Op::Newest => (w.at, w.playing, w.follows) = (w.long, true, true),
            Op::Kill { next } => {
                // A second before it, to see it come.
                let ats: Vec<f32> = w.fell.iter().map(|f| (f.at_s - 1.0).max(0.0)).collect();
                let to = if next { ats.iter().copied().find(|a| *a > w.at + 0.05) } else { ats.iter().rev().copied().find(|a| *a < w.at - 0.05) };
                w.to(to.ok_or(if next { "no one is killed after this" } else { "no one was killed before this" })?);
                w.follows = false;
            }
            Op::Close => (self.watching, self.reel, self.line) = (None, None, None),
        }
        self.watch_rev += 1;
        Ok(())
    }

    pub(super) fn watch_tick(&mut self, now: Instant) {
        let Some(w) = &mut self.watching else { return };
        if w.live
            && let Some((more, first, end, whole)) = self.reel.as_ref().and_then(Reel::gathered)
        {
            w.grow(more, first, end, whole);
            self.watch_rev += 1;
        }
        if !w.live {
            self.line = None;
        }
        let by = w.ticked.replace(now).map_or(0.0, |was| now.duration_since(was).as_secs_f32());
        // A window that was away for a while does not jump ahead.
        if w.run(by.min(0.25)) {
            self.watch_rev += 1;
        }
        let shot = self.reel.as_ref().and_then(|reel| reel.shot(reel.tick(w.game_tick())?));
        if let Some(shot) = shot {
            w.units = shot.players.iter().map(|p| (p.player, p.unit)).collect();
        } else if self.reel.is_none() {
            w.units.clear();
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Watch round `round` of step `n` in the World, with its map open.
    pub fn training_watch(&mut self, n: u32, round: &str) -> Result<(), String> {
        let rounds = self.training.rounds(n);
        let (id, dir) = match round {
            "" => rounds.first(),
            id => rounds.iter().find(|(r, _)| r == id),
        }
        .ok_or_else(|| if rounds.is_empty() { format!("no round of step {n} is kept") } else { format!("step {n} has no round {round:?}") })?;
        let open = self.training.open.as_ref().ok_or("no run is open")?;
        let watching = read(dir, n, id, &open.run.setup)?;
        self.watch_it(watching, None, None)
    }

    /// Watch match `id` of the playtest `run` in the World, or the first
    /// that ended. It is read out of what the match left, so no game runs.
    /// One that leaves a film is watched while it is still played too.
    pub fn match_watch(&mut self, run: &Run, id: Option<&str>) -> Result<(), String> {
        let (job, trace, outcome) = match run.match_of(id) {
            Ok(ended) => ended,
            Err(why) => {
                let job = run.played_now(id).ok_or(why)?;
                let reel = Reel::open(run.film(job), Vec::new())?;
                let line = run.socket(job).map(|s| Line::open(Endpoint::Unix(s), "h2studio-match")).transpose()?;
                return self.watch_it(Watching::beginning(run, job), Some(reel), line);
            }
        };
        let stood = trace.events.iter().filter_map(|e| match e {
            Event::Sample { tick, player, at, .. } => Some((*tick, *player, at.pos)),
            _ => None,
        });
        let film = run.film(job);
        let reel = film.is_file().then(|| Reel::open(film, stood.collect::<Vec<Stood>>())).transpose()?;
        let mut watching = Watching {
            run: Some(run.id.clone()),
            round: job.id(),
            map: run.map.clone(),
            game_type: job.game_type.clone(),
            ..Watching::laid(trace, None)
        }
        .says_where()?;
        for t in &mut watching.tracks {
            let known = outcome.and_then(|o| o.players.iter().find(|p| p.index == t.player));
            // Each for itself: a colour each.
            if known.is_some_and(|p| p.team.is_none()) {
                t.team = t.player;
            }
            t.name = known.map(|p| p.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Player {}", t.player + 1));
        }
        self.watch_it(watching, reel, None)
    }

    /// Puts it over its own level, which is opened when another is.
    fn watch_it(&mut self, watching: Watching, reel: Option<Reel>, line: Option<Line>) -> Result<(), String> {
        let map = watching.map.clone();
        (self.training.watching, self.training.reel, self.training.line) = (Some(watching), reel, line);
        self.training.watch_rev += 1;
        if !self.loaded_map().is_some_and(|m| m.eq_ignore_ascii_case(&map)) {
            // It asks about what is not saved, as any opening does.
            self.dispatch(Action::SelectMap(map));
            return Ok(());
        }
        self.open_world()
    }

    /// Has the match that is watched go at `pace` from now on, while it is
    /// still played.
    pub fn match_pace(&mut self, pace: &str) -> Result<(), String> {
        let watching = self.training.watching.as_ref().ok_or("nothing is being watched")?;
        if !watching.live {
            return Err("it has been played: speed says how fast it goes by".into());
        }
        self.training.line.as_ref().ok_or(Lack::Matches.says())?.pace(pace)
    }

    /// The round or match that is watched, while its map is the one open.
    pub fn training_round(&self) -> Option<&Watching> {
        self.training.round(self.loaded_map())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use sim_bench::metrics::KillKind;
    use sim_bench::spatial::{Party, Place};

    fn place(x: f32) -> Place {
        Place { pos: [x, 0.0, 0.0], poly: None }
    }

    /// Two bots, one each side: blue walks along X and kills red at 4 s.
    pub(crate) fn trace(map: &str) -> Trace {
        let mut events = Vec::new();
        for i in 0..50u32 {
            let tick = 300 + i * SAMPLE_EVERY;
            events.push(Event::Sample { tick, player: 1, at: place(i as f32), yaw: 0.0, pitch: 0.0 });
            if tick <= 420 || tick >= 510 {
                events.push(Event::Sample { tick, player: 0, at: place(-1.0), yaw: 3.0, pitch: 0.0 });
            }
        }
        let party = |player: u8, x: f32| Party { player, team: Some(player as i8), at: Some(place(x)), weapon: None };
        events.push(Event::Kill { tick: 420, killer: Some(party(1, 20.0)), victim: party(0, -1.0), kind: KillKind::Kill });
        let header = Header { map: map.into(), game_type: "slayer".into(), team_play: true, start_tick: 300, end_tick: 600, ..Header::default() };
        Trace { header, events }
    }

    /// The learner is blue.
    pub(crate) fn round() -> Watching {
        watching(Side::Both, "lockout-s1")
    }

    fn watching(side: Side, id: &str) -> Watching {
        Watching::of(1, id, &Setup { side, ..Setup::default() }, &trace("lockout"))
    }

    #[test]
    fn a_bot_stands_between_its_samples_and_is_gone_while_dead() {
        let mut w = watching(Side::Both, "lockout-s1");
        w.to(1.1);
        let (t, at, _) = w.now().find(|(t, ..)| t.player == 1).unwrap();
        assert!((at[0] - 5.5).abs() < 0.01, "{at:?}");
        assert!(t.learner, "blue learns in the round as it is");
        assert!(w.now().any(|(t, ..)| t.player == 0));
        w.to(5.0);
        assert!(!w.now().any(|(t, ..)| t.player == 0), "red waits to come back");
        w.to(8.0);
        assert!(w.now().any(|(t, ..)| t.player == 0));
    }

    #[test]
    fn the_learner_changes_side_with_the_round() {
        assert!(watching(Side::Both, "lockout-s1-swapped").tracks[0].learner);
        assert!(watching(Side::Red, "lockout-s1").tracks[0].learner);
        assert!(watching(Side::Blue, "lockout-s1").tracks[1].learner);
    }

    #[test]
    fn a_kill_is_counted_marked_and_gone_to() {
        let mut t = Training { watching: Some(watching(Side::Both, "lockout-s1")), ..Training::default() };
        assert_eq!(t.watching.as_ref().unwrap().score(), (0, 0));
        t.watched(Op::Kill { next: true }).unwrap();
        assert_eq!(t.watching.as_ref().unwrap().at, 3.0);
        t.watched(Op::To(4.5)).unwrap();
        let w = t.watching.as_ref().unwrap();
        assert_eq!((w.score(), w.just_fell().count()), ((1, 0), 1));
        assert!(t.watched(Op::Kill { next: true }).is_err());
        t.watched(Op::Close).unwrap();
        assert!(t.watched(Op::Play(true)).is_err());
    }

    #[test]
    fn a_match_has_no_learner_and_counts_for_each_bot() {
        let mut w = Watching::laid(&trace("lockout"), None);
        assert!(w.tracks.iter().all(|t| !t.learner));
        w.to(3.0);
        assert_eq!((w.tally(&w.tracks[0]), w.tally(&w.tracks[1])), ((0, 0), (0, 0)));
        w.to(4.0);
        assert_eq!((w.tally(&w.tracks[0]), w.tally(&w.tracks[1])), ((0, 1), (1, 0)), "blue killed red");
        let nowhere = Trace { events: Vec::new(), ..trace("lockout") };
        assert!(Watching::laid(&nowhere, None).says_where().is_err());
    }

    #[test]
    fn a_match_that_is_played_grows_and_is_followed_at_its_newest() {
        let mut w = Watching { live: true, follows: true, ..Watching::laid(&Trace { events: Vec::new(), ..trace("lockout") }, None) };
        w.long = 0.0;
        let more = |from: u32, to: u32| Gathered {
            players: [(0, ("One".to_owned(), 0)), (1, ("Two".to_owned(), 1))].into(),
            stood: (from..to).step_by(6).map(|t| ((t, 1, [t as f32, 0.0, 0.0]), 0.0)).collect(),
            killed: vec![(from, crate::app::training::reel::Killed { killer: Some(1), victim: 0, place: None })],
        };
        w.grow(more(900, 1050), 900, 1051, false);
        assert_eq!((w.long, w.at, w.live), (5.0, 5.0, true), "at the newest");
        assert_eq!((w.tracks[1].name.as_str(), w.tracks[1].team, w.game_tick()), ("Two", 1, 1050));
        assert!(!w.run(1.0) && w.playing, "it waits for more");
        w.grow(more(1050, 1200), 900, 1201, false);
        assert_eq!((w.long, w.at), (10.0, 5.0), "it goes on from where it was");
        assert!(w.run(1.0));
        assert_eq!(w.at, 6.0, "at its own speed, so close to the newest");
        w.grow(more(1200, 1500), 900, 1501, false);
        assert!(w.run(1.0));
        assert!(w.at > 8.0 && w.at < w.long, "faster the more it is behind: {}", w.at);
        (w.at, w.follows) = (2.0, false);
        w.grow(more(1500, 1650), 900, 1651, true);
        assert_eq!((w.long, w.at, w.live), (25.0, 2.0, false), "it stays where it is looked at");
        assert_eq!(w.fell.iter().map(|f| f.at_s).collect::<Vec<_>>(), [0.0, 5.0, 10.0, 20.0]);
        assert!(w.run(30.0) && !w.playing, "it has ended");
    }

    #[test]
    fn it_runs_at_its_speed_and_stops_at_the_end() {
        let mut w = watching(Side::Both, "lockout-s1");
        w.speed = 4.0;
        assert!(w.run(1.0));
        assert_eq!(w.at, 4.0);
        assert!(w.run(5.0));
        assert_eq!((w.at, w.playing), (10.0, false));
        assert!(!w.run(1.0));
    }
}
