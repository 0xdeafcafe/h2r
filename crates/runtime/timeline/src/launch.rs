//! Launch timing: the steps from the process's start to the main menu,
//! each with when it began and how long it took
//! (docs/runtime/notes/2026-12-05-load-cpu-waits.md, "Launch to menu").
//!
//! `main` calls [`begin`] first; the zero of every time here. The boot's
//! steps call [`step`] (a guard that records the step when dropped) or
//! [`mark`] (an instant). [`report`] says them all once, on the first game
//! tick (the agent's `boot` load, `load.timeline`), as one line:
//!
//! ```text
//! launch: the game ticks at 5.43 s; module registration 1.90 s at 0.61 s, ...
//! ```
//!
//! Always on: a step is a clock read and a push to a short list.
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::host_clock::Instant;

static START: OnceLock<Instant> = OnceLock::new();
static STEPS: Mutex<Vec<Step>> = Mutex::new(Vec::new());
static REPORTED: OnceLock<Duration> = OnceLock::new();

/// One step: when it began after [`begin`], and how long it took (zero
/// for a mark).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub name: &'static str,
    pub at: Duration,
    pub took: Duration,
}

/// The zero of the launch's times: call first thing in `main`. Later calls
/// keep the first.
pub fn begin() {
    START.get_or_init(Instant::now);
}

/// Time since [`begin`] (since the first launch call, if `main` made none).
pub fn elapsed() -> Duration {
    START.get_or_init(Instant::now).elapsed()
}

fn steps() -> std::sync::MutexGuard<'static, Vec<Step>> {
    STEPS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A step under way: recorded when dropped.
#[must_use = "the step ends when this is dropped"]
pub struct Timing {
    name: &'static str,
    at: Duration,
}

impl Drop for Timing {
    fn drop(&mut self) {
        let took = elapsed().saturating_sub(self.at);
        steps().push(Step { name: self.name, at: self.at, took });
    }
}

/// Times the step `name` from now until the guard drops.
pub fn step(name: &'static str) -> Timing {
    Timing { name, at: elapsed() }
}

/// Times `f` as the step `name`.
pub fn timed<T>(name: &'static str, f: impl FnOnce() -> T) -> T {
    let _t = step(name);
    f()
}

/// An instant: `name` happened now.
pub fn mark(name: &'static str) {
    let at = elapsed();
    steps().push(Step { name, at, took: Duration::ZERO });
}

/// Every step so far, in the order they ended.
pub fn recorded() -> Vec<Step> {
    steps().clone()
}

/// The first game tick's time and every step before it, once: the first
/// call marks `game ticks`, prints the launch line and keeps the time;
/// later calls return what the first kept.
pub fn report() -> (Duration, Vec<Step>) {
    let mut first = false;
    let at = *REPORTED.get_or_init(|| {
        first = true;
        elapsed()
    });
    let steps = recorded();
    if first {
        eprintln!("{}", line(at, &steps));
    }
    (at, steps)
}

/// The launch line: when the game ticked, then each step with its time
/// and its start, in the order they began.
pub fn line(ticks: Duration, steps: &[Step]) -> String {
    let mut sorted: Vec<&Step> = steps.iter().filter(|s| s.at <= ticks).collect();
    sorted.sort_by_key(|s| s.at);
    let mut out = format!("launch: the game ticks at {:.2} s", ticks.as_secs_f64());
    for s in sorted {
        if s.took.is_zero() {
            out.push_str(&format!("; {} at {:.2} s", s.name, s.at.as_secs_f64()));
        } else {
            out.push_str(&format!(
                "; {} {:.2} s at {:.2} s",
                s.name,
                s.took.as_secs_f64(),
                s.at.as_secs_f64()
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_names_each_step_in_the_order_it_began() {
        let s = |name, at: u64, took: u64| Step {
            name,
            at: Duration::from_millis(at),
            took: Duration::from_millis(took),
        };
        let steps = [s("map stage", 900, 400), s("module registration", 100, 1800), s("first frame", 2500, 0), s("after", 9000, 5)];
        assert_eq!(
            line(Duration::from_millis(5430), &steps),
            "launch: the game ticks at 5.43 s; module registration 1.80 s at 0.10 s; map stage 0.40 s at 0.90 s; first frame at 2.50 s"
        );
    }

    #[test]
    fn a_step_records_when_it_ends() {
        begin();
        {
            let _t = step("test step");
        }
        mark("test mark");
        let names: Vec<_> = recorded().iter().map(|s| s.name).collect();
        let (a, b) = (
            names.iter().position(|n| *n == "test step").unwrap(),
            names.iter().position(|n| *n == "test mark").unwrap(),
        );
        assert!(a < b);
    }
}
