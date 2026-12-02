//! The runner's trips: every transfer the runner routes, counted by why
//! control came back to it, in every build and on every target
//! (docs/runtime/runner-trips.md). A context counts in plain fields as
//! it runs and adds them to its runtime's totals when a run ends
//! ([`ExecCtx::trips_flush`]); [`Runtime::trips`] reads the totals and
//! [`Runtime::trip_targets`] the busiest targets, which are kept only
//! while [`Runtime::record_trip_targets`] is on. An `after-host` trip is
//! kept under the Rust handler that returned it, a transfer into a
//! continuation under the guest call its maker waited on.
//!
//! The kinds, by what handed the runner the transfer it is about to route:
//!
//! - `start`: nothing; the run's first transfer (a run started, or resumed
//!   after a slice end, a blocking call or a host step).
//! - `interrupt`: an interrupt's call, delivered at the safe point.
//! - `after-host`: a Rust handler (a kernel export, an override, a
//!   continuation) returned it.
//! - from generated code: `call-gen` and `jump-gen` (a call or tail jump
//!   to a generated handler that no direct call made: not a direct site,
//!   or refused for room, budget or a set preempt word), `call-host` and
//!   `jump-host` (to a Rust handler: a host call left to the runner),
//!   `resume` (a loop header's poll left on a set word), `return` (a
//!   return to a caller that is not live in a direct chain), `other`.
//!
//! Beside them, not trips: `direct` (transfers generated code made in
//! place, direct calls, their inline returns and host calls in place),
//! `thunk` (transfers the host-call thunk routed: host calls in place and
//! the callouts, tail jumps and returns it routes, `direct::host_call`),
//! `preempt` (runs a safe point stopped: a slice end or a request),
//! `limit` (runs that gave up their thread at the transfer limit) and
//! `callout` (a Rust handler's callouts and tail jumps and the returns into
//! continuations the runner routed without its loop's top,
//! `runner::Runner::run_inner`).
use crate::{TransferAbi, abi};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Why the runner routes a transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Trip {
    Start,
    Interrupt,
    AfterHost,
    CallGenerated,
    CallHost,
    JumpGenerated,
    JumpHost,
    Resume,
    Return,
    Other,
}

/// What handed the runner its next transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum From {
    Start,
    Interrupt,
    Host,
    Generated,
}

impl Trip {
    pub const ALL: [Trip; 10] = [
        Trip::Start,
        Trip::Interrupt,
        Trip::AfterHost,
        Trip::CallGenerated,
        Trip::CallHost,
        Trip::JumpGenerated,
        Trip::JumpHost,
        Trip::Resume,
        Trip::Return,
        Trip::Other,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Trip::Start => "start",
            Trip::Interrupt => "interrupt",
            Trip::AfterHost => "after-host",
            Trip::CallGenerated => "call-gen",
            Trip::CallHost => "call-host",
            Trip::JumpGenerated => "jump-gen",
            Trip::JumpHost => "jump-host",
            Trip::Resume => "resume",
            Trip::Return => "return",
            Trip::Other => "other",
        }
    }

    /// The trip for transfer `t` from `from`, to a generated handler or
    /// not (`generated`).
    #[inline]
    pub(crate) fn of(from: From, t: &TransferAbi, generated: bool) -> Trip {
        match from {
            From::Start => Trip::Start,
            From::Interrupt => Trip::Interrupt,
            From::Host => Trip::AfterHost,
            From::Generated => match (t.kind, t.route, generated) {
                (abi::CALL, _, true) => Trip::CallGenerated,
                (abi::CALL, _, false) => Trip::CallHost,
                (abi::JUMP, abi::RESUME, _) => Trip::Resume,
                (abi::JUMP, _, true) => Trip::JumpGenerated,
                (abi::JUMP, _, false) => Trip::JumpHost,
                (abi::RETURN, _, _) => Trip::Return,
                _ => Trip::Other,
            },
        }
    }
}

/// The counts beside the trips, after them in [`Counts`].
pub const DIRECT: usize = Trip::ALL.len();
pub const THUNK: usize = DIRECT + 1;
pub const PREEMPT: usize = DIRECT + 2;
pub const LIMIT: usize = DIRECT + 3;
pub const CALLOUT: usize = DIRECT + 4;
/// Every count's name, in index order: the trips, then `direct`, `thunk`,
/// `preempt`, `limit`, `callout`.
pub const NAMES: [&str; CALLOUT + 1] = [
    "start",
    "interrupt",
    "after-host",
    "call-gen",
    "call-host",
    "jump-gen",
    "jump-host",
    "resume",
    "return",
    "other",
    "direct",
    "thunk",
    "preempt",
    "limit",
    "callout",
];

/// Counts by index ([`NAMES`]).
pub type Counts = [u64; NAMES.len()];

/// A context's counts since it last flushed them.
#[derive(Default)]
pub(crate) struct Local {
    pub(crate) counts: Counts,
    /// Per (trip, target), while the runtime records targets.
    pub(crate) targets: Option<HashMap<(u8, u32), u64>>,
    /// The last Rust handler the runner invoked, by the name an
    /// `after-host` trip is kept under ([`Local::trip`]).
    pub(crate) host: u32,
}

impl Local {
    /// Count `trip` to `target`. An `after-host` trip is kept under the
    /// Rust handler that returned it (`host`), not where it goes, so the
    /// busiest targets name the handlers that hand control back.
    #[inline]
    pub(crate) fn trip(&mut self, trip: Trip, target: u32) {
        self.counts[trip as usize] += 1;
        if let Some(t) = &mut self.targets {
            let key = if trip == Trip::AfterHost { self.host } else { target };
            *t.entry((trip as u8, key)).or_default() += 1;
        }
    }
}

/// A runtime's totals.
#[derive(Default)]
pub(crate) struct Totals {
    counts: [AtomicU64; NAMES.len()],
    record: AtomicBool,
    targets: Mutex<HashMap<(u8, u32), u64>>,
}

impl crate::ExecCtx {
    /// Add this context's counts to its runtime's totals, and start or stop
    /// keeping targets as the runtime asks.
    pub(crate) fn trips_flush(&mut self) {
        let totals = &self.runtime.trips;
        for (n, total) in self.trips.counts.iter_mut().zip(&totals.counts) {
            if *n != 0 {
                total.fetch_add(std::mem::take(n), Ordering::Relaxed);
            }
        }
        let record = totals.record.load(Ordering::Relaxed);
        match (&mut self.trips.targets, record) {
            (Some(t), _) => {
                if !t.is_empty() {
                    let mut all = totals.targets.lock().unwrap_or_else(|e| e.into_inner());
                    for (k, n) in t.drain() {
                        *all.entry(k).or_default() += n;
                    }
                }
                if !record {
                    self.trips.targets = None;
                }
            }
            (None, true) => self.trips.targets = Some(HashMap::new()),
            (None, false) => {}
        }
    }
}

impl crate::Runtime {
    /// Every count so far ([`NAMES`] order), over every context's finished
    /// runs.
    pub fn trips(&self) -> Counts {
        std::array::from_fn(|i| self.trips.counts[i].load(Ordering::Relaxed))
    }
    /// Keep (or stop keeping) the target of every trip from each context's
    /// next run on; turning it on clears what was kept.
    pub fn record_trip_targets(&self, on: bool) {
        if on {
            self.trips.targets.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
        self.trips.record.store(on, Ordering::Relaxed);
    }
    /// The `n` busiest (trip, target) pairs kept so far, busiest first.
    pub fn trip_targets(&self, n: usize) -> Vec<(Trip, u32, u64)> {
        let all = self.trips.targets.lock().unwrap_or_else(|e| e.into_inner());
        let mut v: Vec<(Trip, u32, u64)> = all.iter().map(|(&(k, t), &c)| (Trip::ALL[k as usize], t, c)).collect();
        v.sort_unstable_by(|a, b| b.2.cmp(&a.2).then(a.1.cmp(&b.1)).then((a.0 as usize).cmp(&(b.0 as usize))));
        v.truncate(n);
        v
    }
}
