//! The work in its order, and which piece may start a unit now.

use std::time::Duration;

use crate::pace::{Ask, Facts, Mode, Pace, Ramp, Speed, Why, pace};

/// The longest a worker rests, however long its unit took.
const REST: Duration = Duration::from_secs(20);

/// A piece of work: units that are done one after another, or side by side.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// What it is called in code and by an agent. One at a time has it.
    pub key: String,
    /// What a person calls it.
    pub name: String,
    /// The keys of what it needs done first. One that is not in the queue
    /// is done.
    pub needs: Vec<String>,
    /// Lower goes first.
    pub rank: u32,
    /// The most memory a unit of it takes, in bytes.
    pub room: u64,
    /// The most units of it side by side, whatever the pace. 0 for any.
    pub most: u32,
}

/// One entry of the queue: work put again under the same key is another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ticket(u64);

/// How far a piece is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// A unit of it is being done.
    Running,
    /// Its turn has not come.
    Waiting,
    /// The name of what it needs first.
    After(String),
    Done,
    Failed(String),
}

/// A piece as it is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub key: String,
    pub name: String,
    pub done: u64,
    /// 0 until it is counted.
    pub of: u64,
    /// What it is at.
    pub now: String,
    /// Units that did not work out, and why the last did not.
    pub lost: u64,
    pub why: String,
    pub state: State,
    /// It was put in front by hand.
    pub first: bool,
    /// Somebody waits for it.
    pub wanted: bool,
}

impl Row {
    /// Whether there is more of it to do.
    pub fn is_left(&self) -> bool {
        !matches!(self.state, State::Done | State::Failed(_))
    }
}

#[derive(Clone, Debug)]
struct Entry {
    ticket: Ticket,
    work: Work,
    done: u64,
    of: u64,
    now: String,
    lost: u64,
    why: String,
    /// Over, and why if it failed.
    over: Option<Result<(), String>>,
    /// Threads that wait to start a unit of it.
    asking: usize,
}

/// A unit under way.
#[derive(Clone, Copy, Debug)]
struct Run {
    ticket: Ticket,
    room: u64,
    since: Duration,
}

/// What asking to start answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// It started: say [`Queue::ended`] when the unit is done.
    Go(Ticket, Speed),
    /// Not yet; there may be a place after this long, or when something
    /// changes.
    Wait(Option<Duration>),
    /// There is nothing left of it to do.
    Gone,
}

#[derive(Debug, Default)]
pub struct Queue {
    entries: Vec<Entry>,
    next: u64,
    running: Vec<Run>,
    /// When each worker that rests is back.
    resting: Vec<Duration>,
    mode: Mode,
    paused: bool,
    first: Option<String>,
    wanted: Vec<String>,
    /// `None` until somebody tells of the machine: nothing is held back.
    facts: Option<Facts>,
    ramp: Ramp,
    pace: Pace,
}

impl Queue {
    /// Adds `work`, in place of what had its key.
    pub fn put(&mut self, work: Work) -> Ticket {
        self.next += 1;
        let ticket = Ticket(self.next);
        let entry = Entry { ticket, work, done: 0, of: 0, now: String::new(), lost: 0, why: String::new(), over: None, asking: 0 };
        match self.entries.iter_mut().find(|e| e.work.key == entry.work.key) {
            Some(had) => *had = entry,
            None => self.entries.push(entry),
        }
        ticket
    }

    /// Takes the piece `key` out. A unit of it under way ends by itself.
    pub fn drop(&mut self, key: &str) {
        self.entries.retain(|e| e.work.key != key);
    }

    pub fn ticket(&self, key: &str) -> Option<Ticket> {
        self.entries.iter().find(|e| e.work.key == key).map(|e| e.ticket)
    }

    fn entry(&mut self, ticket: Ticket) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.ticket == ticket)
    }

    /// How far it is. What a replaced piece says is not heard.
    pub fn told(&mut self, ticket: Ticket, done: u64, of: u64) {
        if let Some(e) = self.entry(ticket) {
            (e.done, e.of) = (done, of);
        }
    }

    /// What it is at.
    pub fn now_at(&mut self, ticket: Ticket, now: &str) {
        if let Some(e) = self.entry(ticket)
            && e.now != now
        {
            e.now = now.to_owned();
        }
    }

    /// A unit of it did not work out. The rest goes on.
    pub fn lost(&mut self, ticket: Ticket, why: &str) {
        if let Some(e) = self.entry(ticket) {
            e.lost += 1;
            e.why = why.to_owned();
        }
    }

    /// All of it is over: well, or with why not.
    pub fn over(&mut self, ticket: Ticket, how: Result<(), String>) {
        let Some(e) = self.entry(ticket) else { return };
        if how.is_ok() {
            e.done = e.of;
        }
        e.now.clear();
        e.over = Some(how);
        let key = e.work.key.clone();
        self.first.take_if(|first| *first == key);
    }

    /// Works on it or on what it needs, whatever waits for that. One at a
    /// time is in front; `None` for the order it had.
    pub fn put_first(&mut self, key: Option<&str>) -> Result<(), String> {
        if let Some(key) = key {
            let e = self.entries.iter().find(|e| e.work.key == key).ok_or_else(|| format!("no work is called {key}"))?;
            if e.over.is_some() {
                return Err(format!("{} is done", e.work.name));
            }
        }
        self.first = key.map(str::to_owned);
        Ok(())
    }

    /// The pieces that somebody waits for now, all of them.
    pub fn want(&mut self, keys: &[&str]) {
        if !self.wanted.iter().map(String::as_str).eq(keys.iter().copied()) {
            self.wanted = keys.iter().map(|&k| k.to_owned()).collect();
        }
    }

    pub fn pause(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Takes in how the machine is, and decides the pace again.
    pub fn facts(&mut self, facts: Facts, now: Duration) {
        self.facts = Some(facts);
        self.decide(now);
    }

    /// The pace again after a pause, another setting or an ask.
    pub fn decide(&mut self, now: Duration) {
        let Some(facts) = self.facts else {
            let still = Pace { all: Speed::default(), wanted: Speed::default(), room: None, why: Why::Paused };
            self.pace = if self.paused { still } else { Pace::default() };
            return;
        };
        let wanted = self.entries.iter().any(|e| e.over.is_none() && self.is_wanted(e));
        let ask = Ask { mode: self.mode, paused: self.paused, wanted, running: self.running.len() as u32 };
        (self.pace, self.ramp) = pace(ask, &facts, self.ramp, now);
    }

    pub fn pace(&self) -> &Pace {
        &self.pace
    }

    /// The pace in a line, or "" when nothing is left to do.
    pub fn line(&self) -> String {
        let mut left = self.entries.iter().filter(|e| e.over.is_none()).peekable();
        if left.peek().is_none() {
            return String::new();
        }
        let short = self.running.is_empty() && self.pace.why != Why::Paused && self.pace.room.is_some_and(|room| left.all(|e| e.work.room > room));
        if short {
            return Pace { why: Why::Memory, ..self.pace }.line("");
        }
        let wanted = self.entries.iter().find(|e| e.over.is_none() && self.is_asked(e));
        self.pace.line(wanted.map_or("", |e| &e.work.name))
    }

    /// Whether anything is left to do.
    pub fn is_left(&self) -> bool {
        self.entries.iter().any(|e| e.over.is_none())
    }

    fn is_asked(&self, e: &Entry) -> bool {
        self.first.as_ref() == Some(&e.work.key) || self.wanted.contains(&e.work.key)
    }

    /// Whether somebody waits for it, or for what needs it.
    fn is_wanted(&self, e: &Entry) -> bool {
        self.lifts(e, |of| self.is_asked(of), self.entries.len())
    }

    fn lifts(&self, e: &Entry, is: impl Fn(&Entry) -> bool + Copy, deep: usize) -> bool {
        let needs = |of: &Entry| of.over.is_none() && of.work.needs.contains(&e.work.key);
        is(e) || (deep > 0 && self.entries.iter().any(|of| needs(of) && self.lifts(of, is, deep - 1)))
    }

    /// What it needs and is not done.
    fn after(&self, e: &Entry) -> Option<&Entry> {
        let open = |key: &String| self.entries.iter().find(|of| of.work.key == *key && of.over.is_none());
        e.work.needs.iter().find_map(open)
    }

    /// Its place: put first, waited for, then by rank and age.
    fn place(&self, e: &Entry) -> (bool, bool, u32, Ticket) {
        let first = self.lifts(e, |of| self.first.as_ref() == Some(&of.work.key), self.entries.len());
        (!first, !self.is_wanted(e), e.work.rank, e.ticket)
    }

    fn speed(&self, e: &Entry) -> Speed {
        if self.is_wanted(e) { self.pace.wanted } else { self.pace.all }
    }

    /// Whether it could start but for those in front of it.
    fn may(&self, e: &Entry, now: Duration) -> bool {
        let speed = self.speed(e);
        let resting = if speed.rest == 0 { 0 } else { self.resting.iter().filter(|until| **until > now).count() };
        let used: u64 = self.running.iter().map(|r| r.room).sum();
        let fits = self.pace.room.is_none_or(|room| used.saturating_add(e.work.room) <= room);
        let own = self.running.iter().filter(|r| r.ticket == e.ticket).count();
        let is_full = e.work.most > 0 && own >= e.work.most as usize;
        e.over.is_none() && self.after(e).is_none() && fits && !is_full && self.running.len() + resting < speed.workers as usize
    }

    /// Counts a thread in, or out, that waits to start one of `tickets`.
    pub fn asks(&mut self, tickets: &[Ticket], waits: bool) {
        for e in self.entries.iter_mut().filter(|e| tickets.contains(&e.ticket)) {
            e.asking = if waits { e.asking + 1 } else { e.asking.saturating_sub(1) };
        }
    }

    /// Starts a unit of the foremost of `tickets`, when it is its turn.
    pub fn start(&mut self, tickets: &[Ticket], now: Duration) -> Start {
        self.resting.retain(|until| *until > now);
        let own = |e: &&Entry| tickets.contains(&e.ticket) && e.over.is_none();
        if !self.entries.iter().any(|e| own(&e)) {
            return Start::Gone;
        }
        let ready = self.entries.iter().filter(own).filter(|e| self.may(e, now));
        let Some(best) = ready.min_by_key(|e| self.place(e)) else {
            let back = self.resting.iter().min().map(|until| until.saturating_sub(now));
            return Start::Wait(back);
        };
        let place = self.place(best);
        // Another thread waits for something that goes before this.
        let ahead = |e: &&Entry| e.asking > 0 && !tickets.contains(&e.ticket) && self.place(e) < place && self.may(e, now);
        if self.entries.iter().any(|e| ahead(&e)) {
            return Start::Wait(None);
        }
        let (ticket, room, speed) = (best.ticket, best.work.room, self.speed(best));
        self.running.push(Run { ticket, room, since: now });
        Start::Go(ticket, speed)
    }

    /// The unit that `ticket` started is over.
    pub fn ended(&mut self, ticket: Ticket, now: Duration) {
        let Some(at) = self.running.iter().position(|r| r.ticket == ticket) else { return };
        let run = self.running.swap_remove(at);
        let speed = self.entries.iter().find(|e| e.ticket == ticket).map_or(self.pace.all, |e| self.speed(e));
        let rest = (now.saturating_sub(run.since) * speed.rest).min(REST);
        if !rest.is_zero() {
            self.resting.push(now + rest);
        }
    }

    /// Everything in the queue, in the order it goes.
    pub fn rows(&self) -> Vec<Row> {
        let mut all: Vec<&Entry> = self.entries.iter().collect();
        all.sort_by_key(|e| (e.over.is_some(), self.place(e)));
        let state = |e: &Entry| match &e.over {
            Some(Ok(())) => State::Done,
            Some(Err(why)) => State::Failed(why.clone()),
            None if self.running.iter().any(|r| r.ticket == e.ticket) => State::Running,
            None => self.after(e).map_or(State::Waiting, |of| State::After(of.work.name.clone())),
        };
        let row = |e: &Entry| Row {
            key: e.work.key.clone(),
            name: e.work.name.clone(),
            done: e.done,
            of: e.of,
            now: e.now.clone(),
            lost: e.lost,
            why: e.why.clone(),
            state: state(e),
            first: self.first.as_ref() == Some(&e.work.key),
            wanted: self.wanted.contains(&e.work.key),
        };
        all.into_iter().map(row).collect()
    }
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
