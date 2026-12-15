//! Exclusive wall time on a sim run's host thread between tick bodies.
//! Guest work can yield across slices. Keep its labels separate from the
//! host's and charge them only while that guest thread owns the runner.
//! Only closed gaps count, so teardown and the final report never leak in.

use crate::host_clock::Instant;
use std::cell::RefCell;

#[derive(Clone, Copy)]
pub struct Totals {
    pub gaps: u64,
    pub slices: u64,
    pub preemptions: u64,
    ns: [u64; ROWS.len()],
}

const ROWS: &[&str] = &[
    "host",
    "scheduler",
    "pacer",
    "xapi",
    "audio_clock",
    "guest",
    "other_threads",
    "start_rows",
    "end_rows",
    "water",
    "poses",
    "sound_phase",
    "sound_service",
    "idle_record",
    "report",
    "snapshot",
    "census",
    "gameplay_hash",
    "arena_hash",
    "heap_digest",
    "components",
    "bots",
    "phantom",
    "frame_wait",
    "transition_map",
    "transition_state",
    "input_poll",
    "input_decode",
    "frame_timing",
    "network_receive",
    "tick_budget",
    "control_prepare",
    "network_send",
    "frame_update",
    "director",
    "observer",
    "rumble",
    "sound",
    "film",
    "voice_link",
    "slice_hooks",
    "agent",
    "snapshots",
    "between_slices",
    "verify_wait",
    "verify_handoff",
];

impl Default for Totals {
    fn default() -> Self {
        Self {
            gaps: 0,
            slices: 0,
            preemptions: 0,
            ns: [0; ROWS.len()],
        }
    }
}

impl Totals {
    pub fn since(self, base: Self) -> Self {
        Self {
            gaps: self.gaps.saturating_sub(base.gaps),
            slices: self.slices.saturating_sub(base.slices),
            preemptions: self.preemptions.saturating_sub(base.preemptions),
            ns: std::array::from_fn(|i| self.ns[i].saturating_sub(base.ns[i])),
        }
    }

    pub fn rows(&self) -> impl Iterator<Item = (&'static str, u64)> + '_ {
        ROWS.iter().copied().zip(self.ns)
    }
}

#[derive(Default)]
struct Clock {
    last: Option<Instant>,
    main: Option<u32>,
    running: Option<u32>,
    host: Option<&'static str>,
    work: Vec<(Option<u32>, &'static str)>,
    open: Totals,
    closed: Totals,
}

impl Clock {
    fn mark(&mut self, now: Instant) {
        let Some(last) = self.last.as_mut() else {
            return;
        };
        let elapsed = now.saturating_duration_since(*last).as_nanos() as u64;
        *last = now;
        let row = if let Some(name) = self.host {
            name
        } else if self.running != self.main {
            "other_threads"
        } else {
            self.work
                .iter()
                .rev()
                .find(|&&(tid, _)| tid == self.running)
                .map_or("guest", |&(_, name)| name)
        };
        let index = ROWS
            .iter()
            .position(|&r| r == row)
            .expect("known sim loop row");
        self.open.ns[index] += elapsed;
    }

    fn enter_tick(&mut self, now: Instant) {
        self.mark(now);
        self.main = self.running;
        if self.last.take().is_some() {
            self.open.gaps += 1;
            self.closed = self.open;
        }
    }
}

thread_local! {
    static CLOCK: RefCell<Option<Clock>> = const { RefCell::new(None) };
}

/// Install for the lifetime of the sim run, on the thread driving the machine.
pub fn start() -> Session {
    CLOCK.with(|c| {
        *c.borrow_mut() = Some(Clock {
            host: Some("host"),
            ..Clock::default()
        })
    });
    Session(std::marker::PhantomData)
}

pub struct Session(std::marker::PhantomData<*mut ()>);

impl Drop for Session {
    fn drop(&mut self) {
        CLOCK.with(|c| *c.borrow_mut() = None);
    }
}

pub fn totals() -> Totals {
    CLOCK.with(|c| {
        c.borrow()
            .as_ref()
            .map_or_else(Totals::default, |c| c.closed)
    })
}

fn update(f: impl FnOnce(&mut Clock)) {
    CLOCK.with(|c| {
        if let Some(c) = c.borrow_mut().as_mut() {
            f(c);
        }
    });
}

pub fn tick() -> Tick {
    update(|c| c.enter_tick(Instant::now()));
    Tick
}

pub struct Tick;

impl Drop for Tick {
    fn drop(&mut self) {
        update(|c| c.last = Some(Instant::now()));
    }
}

/// Machine, pump or runner scope. Unlike guest continuations these nest
/// lexically on the host, even across a preemption.
pub struct Host(Option<(Option<&'static str>, Option<u32>)>);

fn switch(host: Option<&'static str>, tid: Option<u32>) -> Host {
    let mut old = None;
    update(|c| {
        c.mark(Instant::now());
        old = Some((c.host, c.running));
        c.host = host;
        c.running = tid;
        if tid.is_some() && c.last.is_some() {
            c.open.slices += 1;
        }
    });
    Host(old)
}

pub fn host(name: &'static str) -> Host {
    switch(Some(name), None)
}

pub fn runner(tid: u32) -> Host {
    switch(None, Some(tid))
}

pub fn preempted() {
    update(|c| {
        if c.last.is_some() {
            c.open.preemptions += 1;
        }
    });
}

impl Drop for Host {
    fn drop(&mut self) {
        if let Some((host, tid)) = self.0 {
            update(|c| {
                c.mark(Instant::now());
                c.host = host;
                c.running = tid;
            });
        }
    }
}

pub fn enter(name: &'static str) {
    update(|c| {
        c.mark(Instant::now());
        c.work.push((c.running, name));
    });
}

pub fn exit(name: &'static str) {
    update(|c| {
        c.mark(Instant::now());
        if let Some(at) = c.work.iter().rposition(|&v| v == (c.running, name)) {
            c.work.remove(at);
        }
    });
}

pub fn work(name: &'static str) -> Work {
    enter(name);
    Work(name)
}

pub struct Work(&'static str);
impl Drop for Work {
    fn drop(&mut self) {
        exit(self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn only_closed_gaps_count_and_a_yield_pauses_the_guest_label() {
        let t = Instant::now();
        let at = |ns| t + Duration::from_nanos(ns);
        let mut c = Clock {
            running: Some(2),
            ..Clock::default()
        };
        c.enter_tick(t);
        c.last = Some(at(100));
        c.work.push((Some(2), "poses"));
        c.mark(at(120));
        c.host = Some("scheduler");
        c.mark(at(122));
        c.host = None;
        c.running = Some(3);
        c.mark(at(127));
        c.running = Some(2);
        c.enter_tick(at(130));
        let base = c.closed;
        assert_eq!(base.gaps, 1);
        let rows = base.rows().filter(|&(_, ns)| ns != 0).collect::<Vec<_>>();
        assert_eq!(
            rows,
            [("scheduler", 2), ("other_threads", 5), ("poses", 23)]
        );
        c.work.clear();
        c.mark(at(230)); // tick body
        c.last = Some(at(230));
        c.enter_tick(at(240));
        c.last = Some(at(300));
        c.mark(at(500)); // teardown
        assert_eq!(
            c.closed.since(base).rows().map(|(_, ns)| ns).sum::<u64>(),
            10
        );
    }
}
