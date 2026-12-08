//! Rays from several threads traced in one submission.
//!
//! The shade step of a group runs a few pages side by side, each tracing
//! its hard rays, bisected pairs and rechecks in batches, one batch a
//! submit and a wait on the device (the tracer takes one batch at a time).
//! A [`Coalescer`] stands in front of the tracer: a thread that finds the
//! device idle traces its rays together with every request that queued
//! while the device was busy, as one call, and hands each caller its own
//! hits back. A ray's hit does not depend on the others in its batch, so a
//! caller gets the hits it would get alone, in its rays' order. See
//! docs/engine/native-render/lighting/gpu-lightmaps.md.

use crate::flat::{Ray, Record};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// What a [`Coalescer`] has traced so far.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    /// Calls of `trace` the callers made.
    pub requests: u64,
    /// Calls of the tracer behind it: at most `requests`.
    pub submits: u64,
    /// Rays traced.
    pub rays: u64,
    /// Time inside the tracer, summed over its calls.
    pub traced: Duration,
}

struct Request {
    id: u64,
    rays: Vec<Ray>,
}

#[derive(Default)]
struct State {
    next: u64,
    queue: Vec<Request>,
    done: HashMap<u64, Vec<Record>>,
    busy: bool,
    failed: bool,
}

/// Traces what its callers ask through `inner`, their requests merged
/// whenever more than one is waiting.
pub struct Coalescer<F> {
    inner: F,
    state: Mutex<State>,
    ready: Condvar,
    requests: AtomicU64,
    submits: AtomicU64,
    rays: AtomicU64,
    nanos: AtomicU64,
}

impl<F: Fn(&[Ray]) -> Vec<Record> + Sync> Coalescer<F> {
    pub fn new(inner: F) -> Self {
        Self {
            inner,
            state: Mutex::new(State::default()),
            ready: Condvar::new(),
            requests: AtomicU64::new(0),
            submits: AtomicU64::new(0),
            rays: AtomicU64::new(0),
            nanos: AtomicU64::new(0),
        }
    }

    /// What has been traced so far.
    pub fn counts(&self) -> Counts {
        Counts {
            requests: self.requests.load(Ordering::Relaxed),
            submits: self.submits.load(Ordering::Relaxed),
            rays: self.rays.load(Ordering::Relaxed),
            traced: Duration::from_nanos(self.nanos.load(Ordering::Relaxed)),
        }
    }

    /// `rays`' hits, in order.
    pub fn trace(&self, rays: &[Ray]) -> Vec<Record> {
        self.requests.fetch_add(1, Ordering::Relaxed);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let id = state.next;
        state.next += 1;
        state.queue.push(Request { id, rays: rays.to_vec() });
        loop {
            if let Some(hits) = state.done.remove(&id) {
                return hits;
            }
            assert!(!state.failed, "a merged trace failed");
            if state.busy {
                state = self.ready.wait(state).unwrap_or_else(|e| e.into_inner());
                continue;
            }
            // The device is idle: trace every request waiting, mine among
            // them, as one.
            state.busy = true;
            let taken = std::mem::take(&mut state.queue);
            drop(state);
            let all: Vec<Ray> = match taken.as_slice() {
                [only] => only.rays.clone(),
                _ => taken.iter().flat_map(|r| r.rays.iter().copied()).collect(),
            };
            let at = Instant::now();
            let traced = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (self.inner)(&all)));
            self.nanos.fetch_add(at.elapsed().as_nanos() as u64, Ordering::Relaxed);
            state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.busy = false;
            match traced {
                Ok(mut hits) => {
                    self.submits.fetch_add(1, Ordering::Relaxed);
                    self.rays.fetch_add(all.len() as u64, Ordering::Relaxed);
                    for r in taken.iter().rev() {
                        let mine = hits.split_off(hits.len() - r.rays.len());
                        state.done.insert(r.id, mine);
                    }
                    self.ready.notify_all();
                }
                Err(panic) => {
                    state.failed = true;
                    self.ready.notify_all();
                    drop(state);
                    std::panic::resume_unwind(panic);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ray's hit from its origin alone, so a mixed-up answer shows.
    fn hit(r: &Ray) -> Record {
        Record {
            tri: r.origin[0] as u32,
            t: r.origin[1],
            uv: [r.origin[2], 0.0],
        }
    }

    fn rays(from: u32, n: u32) -> Vec<Ray> {
        (from..from + n)
            .map(|k| Ray::new([k as f32, 2.0 * k as f32, 0.5], [0.0, 0.0, 1.0], 1.0))
            .collect()
    }

    /// Each thread gets the hits it would get alone, in its rays' order,
    /// however its requests were merged; the tracer is called at most
    /// once a request.
    #[test]
    fn threads_get_their_own_hits_back_in_order() {
        let c = Coalescer::new(|rays: &[Ray]| {
            std::thread::sleep(Duration::from_millis(2));
            rays.iter().map(hit).collect()
        });
        std::thread::scope(|s| {
            let c = &c;
            for t in 0..6u32 {
                s.spawn(move || {
                    for round in 0..20u32 {
                        let asked = rays(t * 1000 + round * 7, 1 + (t + round) % 9);
                        let want: Vec<Record> = asked.iter().map(hit).collect();
                        assert_eq!(c.trace(&asked), want, "thread {t} round {round}");
                    }
                });
            }
        });
        let n = c.counts();
        assert_eq!(n.requests, 120);
        assert!(n.submits <= n.requests && n.submits > 0);
    }

    /// An empty request is answered empty, and a lone caller traces
    /// itself.
    #[test]
    fn a_lone_caller_and_an_empty_request() {
        let c = Coalescer::new(|rays: &[Ray]| rays.iter().map(hit).collect());
        assert!(c.trace(&[]).is_empty());
        let asked = rays(3, 4);
        assert_eq!(c.trace(&asked), asked.iter().map(hit).collect::<Vec<_>>());
        assert_eq!(c.counts().requests, 2);
    }
}
