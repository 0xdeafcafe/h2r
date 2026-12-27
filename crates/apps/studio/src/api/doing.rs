//! What a call that takes long is doing. A step says it with [`doing`], and
//! whoever waits is told: the socket's connections ([`super::server`]) send
//! it to a client that asked for progress, and a signal that ends Studio
//! names it (`crate::stop`).
//!
//! One thread answers every call, so there is one list of these for all of
//! them, and a call that is queued behind another is told what it waits for.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

struct Step {
    number: u64,
    what: String,
    since: Instant,
}

/// The steps under way, the innermost last.
static STEPS: Mutex<Vec<Step>> = Mutex::new(Vec::new());

fn steps() -> MutexGuard<'static, Vec<Step>> {
    STEPS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A step under way, until this goes.
#[must_use = "the step ends when this is dropped"]
pub(crate) struct Doing(u64);

impl Drop for Doing {
    fn drop(&mut self) {
        steps().retain(|step| step.number != self.0);
    }
}

/// `what` is under way: words that follow "Studio is", such as `reading the
/// level's light`.
pub(crate) fn doing(what: impl Into<String>) -> Doing {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    steps().push(Step { number, what: what.into(), since: Instant::now() });
    Doing(number)
}

/// The innermost step under way, and for how long.
pub(crate) fn now() -> Option<(String, Duration)> {
    steps().last().map(|step| (step.what.clone(), step.since.elapsed()))
}
