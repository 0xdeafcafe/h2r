//! What the running match does with the script that is open here, line by
//! line (docs/apps/studio/design/game-types.md, "What each line did"): the
//! values of its `let` lines, the lines that ran, the last thing each
//! handler did, and how the match stands. The game answers `rules.watch`
//! with places in the script's ops. Which line each is, and what its value
//! is called, is worked out here from the same source.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use agent_proto::rules::{Seat, Spot, WatchParams, Watched};
use rules::Ir;
use rules::caps::TICKS_PER_SECOND;
use rules::lang::Traced;
use rules::trace::{self, Names};

use super::RulesEditor;
use crate::app::props;

/// How long an answer stands before the next is asked for.
const EVERY: Duration = Duration::from_millis(500);

/// How long a line says what it did, in seconds.
const SAID: u32 = 10;

/// A text that builds, with what its ops say of its lines.
#[derive(Clone, Debug)]
struct Read {
    text: String,
    ir: Ir,
    hash: String,
    traced: Traced,
}

#[derive(Clone, Debug, Default)]
pub struct Watch {
    /// The text last looked at, and what it reads as when it builds.
    read: Option<(String, Option<Read>)>,
    said: Option<Watched>,
    /// Why the last ask had no answer.
    why: Option<String>,
    /// Somebody reads it.
    wanted: bool,
    asked: Option<Instant>,
    waiting: bool,
}

/// What the match did with one line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    /// 0-based.
    pub line: usize,
    /// It ran in the last ten seconds.
    pub ran: bool,
    /// What its value is: `2 objectives`, `Blue`.
    pub value: String,
    /// What it did in the game a short while ago, and when.
    pub did: Option<Did>,
}

/// The last thing a line did in the game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Did {
    /// The handler it is in: `on tick`.
    pub handler: String,
    /// `Blue got 3`.
    pub words: String,
    /// Seconds since.
    pub ago: u32,
    /// 0-based.
    pub line: usize,
}

impl Did {
    /// `3 s ago`.
    pub fn when(&self) -> String {
        if self.ago == 0 { "just now".to_owned() } else { format!("{} s ago", self.ago) }
    }
}

/// A row of the score: a team, or a player where there are no teams.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Side {
    /// The team whose colour it has.
    pub team: Option<u8>,
    pub name: String,
    /// `4 bots`, `2 players, 3 bots`.
    pub who: String,
    pub score: i32,
}

struct Called<'a> {
    seats: &'a [Seat],
    teams: bool,
}

impl Names for Called<'_> {
    fn player(&self, slot: u8) -> String {
        let name = self.seats.iter().find(|s| s.slot == slot).map(|s| s.name.as_str()).filter(|n| !n.is_empty());
        name.map_or_else(|| format!("Player {}", slot + 1), str::to_owned)
    }

    fn team(&self, team: u8) -> String {
        props::team_name(i64::from(team))
    }

    fn side(&self, slot: u8) -> Option<u8> {
        self.seats.iter().find(|s| self.teams && s.slot == slot).map(|s| s.team)
    }
}

fn who(seats: &[&Seat]) -> String {
    let of = |n: usize, one: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {one}s")),
    };
    let bots = seats.iter().filter(|s| s.bot).count();
    let parts: Vec<String> = [of(seats.len() - bots, "player"), of(bots, "bot")].into_iter().flatten().collect();
    parts.join(", ")
}

impl Watch {
    pub fn want(&mut self) {
        self.wanted = true;
    }

    /// What to ask the game now, if anything, about `text`. Taken: the
    /// caller asks.
    pub fn take_due(&mut self, text: &str, now: Instant) -> Option<WatchParams> {
        let rested = self.asked.is_none_or(|at| now.saturating_duration_since(at) >= EVERY);
        if !self.wanted || self.waiting || !rested {
            return None;
        }
        (self.wanted, self.waiting, self.asked) = (false, true, Some(now));
        let marks = self.read(text).map_or_else(Vec::new, |read| {
            read.traced.marks.iter()
                .map(|m| Spot { handler: m.handler, from: m.from, at: m.at, reg: m.reg, counts: m.counts.is_some() })
                .collect()
        });
        Some(WatchParams { marks })
    }

    pub fn heard(&mut self, answer: Result<Watched, String>) {
        self.waiting = false;
        (self.said, self.why) = match answer {
            Ok(said) => (Some(said), None),
            Err(why) => (None, Some(why)),
        };
    }

    /// No game is on the line.
    pub fn gone(&mut self) {
        *self = Self { read: self.read.take(), ..Self::default() };
    }

    pub fn why(&self) -> Option<&str> {
        self.why.as_deref()
    }

    fn read(&mut self, text: &str) -> Option<&Read> {
        if self.read.as_ref().is_none_or(|(of, _)| of != text) {
            let read = rules::compile(text).ok().zip(rules::lang::traced(text))
                .map(|(ir, traced)| Read { text: text.to_owned(), hash: ir.id().to_string(), ir, traced });
            self.read = Some((text.to_owned(), read));
        }
        self.read.as_ref()?.1.as_ref()
    }

    /// The game's answer with the text it is of, while the game has the text
    /// that is open.
    fn here(&mut self, text: &str) -> Option<(&Read, &Watched)> {
        self.read(text)?;
        let read = self.read.as_ref()?.1.as_ref().filter(|r| r.text == text)?;
        let said = self.said.as_ref().filter(|s| s.hash.as_ref() == Some(&read.hash))?;
        Some((read, said))
    }

    /// What the match did with each line of `text`, in line order.
    pub fn lines(&mut self, text: &str) -> Vec<Line> {
        let Some((read, said)) = self.here(text) else { return Vec::new() };
        let names = Called { seats: &said.players, teams: !said.sides.is_empty() };
        let line_of = |handler: u16, op: u16| {
            read.traced.lines.get(usize::from(handler))?.get(usize::from(op)).and_then(|l| usize::try_from(*l).ok()?.checked_sub(1))
        };
        let mut out: BTreeMap<usize, Line> = BTreeMap::new();
        for s in &said.ran {
            for line in (s.from..s.to).filter_map(|op| line_of(s.handler, op)) {
                out.entry(line).or_insert_with(|| Line { line, ..Line::default() }).ran = true;
            }
        }
        // A function put in at several calls has its lines several times:
        // the value seen last is the line's.
        let mut newest: BTreeMap<usize, u32> = BTreeMap::new();
        for (mark, held) in read.traced.marks.iter().zip(&said.values) {
            let (Some(held), Some(line)) = (held, (mark.line as usize).checked_sub(1)) else { continue };
            if newest.get(&line).is_some_and(|tick| *tick > held.tick) {
                continue;
            }
            newest.insert(line, held.tick);
            let ty = read.ir.handlers.get(usize::from(mark.handler)).and_then(|h| h.regs.get(usize::from(mark.reg)));
            let Some(ty) = ty else { continue };
            let value = match &mark.counts {
                Some(of) => trace::turns(held.value, of),
                None => trace::value(&read.ir, *ty, held.value, &names),
            };
            out.entry(line).or_insert_with(|| Line { line, ..Line::default() }).value = value;
        }
        for did in dids(read, said, &names).into_iter().filter(|d| d.ago < SAID) {
            let entry = out.entry(did.line).or_insert_with(|| Line { line: did.line, ..Line::default() });
            if entry.did.as_ref().is_none_or(|d| d.ago >= did.ago) {
                entry.did = Some(did);
            }
        }
        out.into_values().collect()
    }

    /// The last thing each handler did in the game, the newest first.
    pub fn last(&mut self, text: &str) -> Vec<Did> {
        let Some((read, said)) = self.here(text) else { return Vec::new() };
        let names = Called { seats: &said.players, teams: !said.sides.is_empty() };
        let mut out: Vec<Did> = Vec::new();
        for did in dids(read, said, &names) {
            match out.iter_mut().find(|d| d.handler == did.handler) {
                Some(d) if d.ago >= did.ago => *d = did,
                Some(_) => {}
                None => out.push(did),
            }
        }
        out.sort_by_key(|d| d.ago);
        out
    }

    /// How the match stands: the teams, or the players where there are none.
    pub fn sides(&self) -> Vec<Side> {
        let Some(said) = &self.said else { return Vec::new() };
        let mut sides: Vec<Side> = said.sides.iter().map(|side| {
            let seats: Vec<&Seat> = said.players.iter().filter(|s| s.team == side.team).collect();
            Side { team: Some(side.team), name: props::team_name(i64::from(side.team)), who: who(&seats), score: side.score }
        }).collect();
        if sides.is_empty() {
            sides = said.players.iter().map(|s| {
                Side { team: None, name: s.name.clone(), who: if s.bot { "bot".to_owned() } else { String::new() }, score: s.score }
            }).collect();
        }
        sides.sort_by_key(|s| std::cmp::Reverse(s.score));
        sides
    }
}

/// The last act of each op since somebody began to watch, in handler and op
/// order.
fn dids(read: &Read, said: &Watched, names: &dyn Names) -> Vec<Did> {
    said.acts.iter().filter_map(|act| {
        let ops = read.traced.lines.get(usize::from(act.handler))?;
        let line = (*ops.get(usize::from(act.op))? as usize).checked_sub(1)?;
        let handler = read.ir.handlers.get(usize::from(act.handler))?;
        Some(Did {
            handler: format!("on {}", handler.event.name()),
            words: trace::says(&read.ir, act.entry, &act.args, names),
            ago: said.tick.saturating_sub(act.tick) / TICKS_PER_SECOND as u32,
            line,
        })
    }).collect()
}

impl RulesEditor {
    /// What the match did with each line of the text that is open.
    pub fn watched_lines(&mut self) -> Vec<Line> {
        self.match_watch.lines(&self.text)
    }

    pub fn did_last(&mut self) -> Vec<Did> {
        self.match_watch.last(&self.text)
    }
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
