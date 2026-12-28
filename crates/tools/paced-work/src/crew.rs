//! Threads for work that is a list of units, each done whole or not at all.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::desk::Desk;
use crate::queue::{Ticket, Work};

/// One unit, a level or a thing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unit {
    /// What a person calls it.
    pub name: String,
    /// It was done before and is kept: nothing is done for it.
    pub kept: bool,
}

/// Work that is a list of units. Any thread may ask for any of it.
pub trait Units: Send + Sync {
    /// All of its units, and which are kept. Asked once, on a worker. What
    /// decides what the units are has to be read by then.
    fn list(&self) -> Result<Vec<Unit>, String>;
    /// Does unit `at` of the list and keeps it, whole or not at all.
    fn make(&self, at: usize) -> Result<(), String>;
    /// Every unit is done, or did not work out.
    fn end(&self) {}
    /// A worker that did units of this turns to something else: what its thread
    /// holds open for them can go.
    fn leave(&self) {}
}

struct Job {
    units: Arc<dyn Units>,
    list: List,
    /// Units that are over, and those being done.
    over: usize,
    out: usize,
}

enum List {
    Unasked,
    /// A worker counts them.
    Asked,
    /// The units, and the place of the next that may still be to do.
    Read(Arc<Vec<Unit>>, usize),
}

#[derive(Default)]
struct Shared {
    jobs: Mutex<BTreeMap<Ticket, Job>>,
    alive: AtomicUsize,
    closed: AtomicBool,
}

impl Shared {
    fn jobs(&self) -> MutexGuard<'_, BTreeMap<Ticket, Job>> {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The work that a free worker could do something of.
    fn open(&self) -> Vec<Ticket> {
        self.jobs().iter().filter(|(_, job)| job.is_open()).map(|(ticket, _)| *ticket).collect()
    }
}

impl Job {
    fn is_open(&self) -> bool {
        match &self.list {
            List::Unasked => true,
            List::Asked => false,
            List::Read(units, next) => units[*next..].iter().any(|unit| !unit.kept),
        }
    }
}

/// What a worker does with its turn.
enum Task {
    List(Arc<dyn Units>),
    Make(Arc<dyn Units>, usize, String),
}

/// The threads. They come when there is work for them and go without.
pub struct Crew {
    desk: Arc<Desk>,
    shared: Arc<Shared>,
}

impl Drop for Crew {
    /// A unit under way ends by itself; none is started after it.
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Release);
    }
}

impl Crew {
    pub fn new(desk: Arc<Desk>) -> Crew {
        Crew { desk, shared: Arc::default() }
    }

    /// Adds `work`, done as `units`.
    pub fn put(&self, work: Work, units: Arc<dyn Units>) -> Ticket {
        let ticket = self.desk.ask(|queue| {
            // What had the key goes with its units.
            if let Some(had) = queue.ticket(&work.key) {
                self.shared.jobs().remove(&had);
            }
            queue.put(work)
        });
        self.shared.jobs().insert(ticket, Job { units, list: List::Unasked, over: 0, out: 0 });
        ticket
    }

    /// Takes the work `key` out. A unit of it under way ends by itself.
    pub fn drop_work(&self, key: &str) {
        self.desk.ask(|queue| {
            if let Some(had) = queue.ticket(key) {
                self.shared.jobs().remove(&had);
                queue.drop(key);
            }
        });
    }

    /// Has as many threads as the pace has workers, while there is work.
    pub fn tend(&self) -> std::io::Result<()> {
        if self.shared.open().is_empty() {
            return Ok(());
        }
        let pace = *self.desk.look().pace();
        // One waits even while nothing may run, for the moment it may.
        let most = pace.all.workers.max(pace.wanted.workers).max(1) as usize;
        while self.shared.alive.load(Ordering::Acquire) < most {
            self.shared.alive.fetch_add(1, Ordering::AcqRel);
            let (desk, shared) = (self.desk.clone(), self.shared.clone());
            let begun = std::thread::Builder::new().name("getting ready".into()).spawn(move || {
                let mut held = Held::default();
                while work_one(&desk, &shared, &mut held) {}
                drop(held);
                shared.alive.fetch_sub(1, Ordering::AcqRel);
            });
            if let Err(e) = begun {
                self.shared.alive.fetch_sub(1, Ordering::AcqRel);
                return Err(e);
            }
        }
        Ok(())
    }
}

/// The work a worker did last, let go of when it turns to another or goes.
#[derive(Default)]
struct Held(Option<(Ticket, Arc<dyn Units>)>);

impl Held {
    fn turn_to(&mut self, ticket: Ticket, units: &Arc<dyn Units>) {
        if self.0.as_ref().is_some_and(|(had, _)| *had == ticket) {
            return;
        }
        if let Some((_, had)) = self.0.replace((ticket, units.clone())) {
            had.leave();
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some((_, had)) = self.0.take() {
            had.leave();
        }
    }
}

/// Does one unit of the foremost work. False when there is none left for
/// another worker.
fn work_one(desk: &Desk, shared: &Shared, held: &mut Held) -> bool {
    let closed = || shared.closed.load(Ordering::Acquire);
    let open = shared.open();
    if open.is_empty() || closed() {
        return false;
    }
    let Some(turn) = desk.turn(&open, &closed) else {
        // Closed, or all of it was taken out of the queue.
        shared.jobs().retain(|ticket, _| !open.contains(ticket));
        return !closed();
    };
    let ticket = turn.ticket;
    // Another worker may have taken its last unit meanwhile.
    let Some(task) = take(shared, ticket) else { return true };
    match task {
        Task::List(units) => {
            desk.with(|queue| queue.now_at(ticket, ""));
            let list = sound(|| units.list());
            let mut jobs = shared.jobs();
            let Some(job) = jobs.get_mut(&ticket) else { return true };
            match list {
                Ok(list) => {
                    job.over = list.iter().filter(|unit| unit.kept).count();
                    let (over, of) = (job.over, list.len());
                    job.list = List::Read(Arc::new(list), 0);
                    drop(jobs);
                    desk.with(|queue| queue.told(ticket, over as u64, of as u64));
                    end_if_done(desk, shared, ticket);
                }
                Err(why) => {
                    jobs.remove(&ticket);
                    drop(jobs);
                    desk.with(|queue| queue.over(ticket, Err(why)));
                }
            }
        }
        Task::Make(units, at, name) => {
            held.turn_to(ticket, &units);
            desk.with(|queue| queue.now_at(ticket, &name));
            let made = sound(|| units.make(at));
            let (over, of) = {
                let mut jobs = shared.jobs();
                let Some(job) = jobs.get_mut(&ticket) else { return true };
                job.over += 1;
                job.out -= 1;
                (job.over, if let List::Read(units, _) = &job.list { units.len() } else { 0 })
            };
            desk.with(|queue| {
                queue.told(ticket, over as u64, of as u64);
                if let Err(why) = made {
                    queue.lost(ticket, &format!("{name}: {why}"));
                }
            });
            end_if_done(desk, shared, ticket);
        }
    }
    true
}

/// A panic in a unit is that unit's failure.
fn sound<T>(run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| Err("it stopped short".into()))
}

fn take(shared: &Shared, ticket: Ticket) -> Option<Task> {
    let mut jobs = shared.jobs();
    let job = jobs.get_mut(&ticket)?;
    match &mut job.list {
        List::Asked => None,
        List::Unasked => {
            job.list = List::Asked;
            Some(Task::List(job.units.clone()))
        }
        List::Read(units, next) => {
            let at = *next + units[*next..].iter().position(|unit| !unit.kept)?;
            *next = at + 1;
            job.out += 1;
            Some(Task::Make(job.units.clone(), at, units[at].name.clone()))
        }
    }
}

fn end_if_done(desk: &Desk, shared: &Shared, ticket: Ticket) {
    let units = {
        let mut jobs = shared.jobs();
        let is_done = |job: &Job| matches!(job.list, List::Read(..)) && !job.is_open() && job.out == 0;
        if !jobs.get(&ticket).is_some_and(is_done) {
            return;
        }
        jobs.remove(&ticket).map(|job| job.units)
    };
    let Some(units) = units else { return };
    let ended = sound(|| {
        units.end();
        Ok(())
    });
    desk.with(|queue| {
        let none = queue.rows().into_iter().find(|row| queue.ticket(&row.key) == Some(ticket)).filter(|row| row.of > 0 && row.lost == row.of);
        queue.over(ticket, none.map_or(ended, |row| Err(row.why)));
    });
}

#[cfg(test)]
#[path = "crew_tests.rs"]
mod tests;
