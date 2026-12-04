//! The load's progress as the host sees it (docs/rewrites/native-render/world/native-map-load.md,
//! "Progress off the guest thread"): one Rust-owned value through a map
//! load, from the copy to the last native set, that any thread reads.
//!
//! The guest thread writes it at the points it already passes (the
//! loading screen's draw, the activation's start and end, each poll of
//! `map_load::finish`); readers (the agent's `load.progress`, a host-drawn
//! loading frame) take [`snapshot`] without the guest. Display only: no
//! guest memory and no simulation input is ever derived from it, so its
//! timing cannot change the game.
//!
//! ```text
//! copy (guest share)   activation        native sets          done
//! 0 ........... 0.5 | 0.5 ...... 0.7 | 0.7 ........ 1.0 |  1.0
//! ```

use std::sync::Mutex;
use timeline::host_clock::Instant;

/// The share of the bar each part of a load fills.
pub const COPY_WEIGHT: f32 = 0.5;
pub const ACTIVATE_WEIGHT: f32 = 0.2;
pub const SETS_WEIGHT: f32 = 1.0 - COPY_WEIGHT - ACTIVATE_WEIGHT;

/// Where a load is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// No load running.
    #[default]
    Idle,
    /// The loading screen is up before the activation: the map copies to
    /// its cache slot.
    Copy,
    /// `GAME_ACTIVATE` runs on the guest thread (the scenario and its tags).
    Activate,
    /// The activation returned; `map_load::finish` waits on the native
    /// sets' workers.
    Sets,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Phase::Idle => "idle",
            Phase::Copy => "copy",
            Phase::Activate => "activate",
            Phase::Sets => "sets",
        }
    }
}

/// What a reader sees.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    pub phase: Phase,
    /// 0 to 1, never falling within one load.
    pub fraction: f32,
    /// The largest share the guest's loading screen showed this load.
    pub guest_share: f32,
    pub sets_resident: u32,
    pub sets_total: u32,
    /// Since the load began, or the last load's length once it ended.
    pub elapsed_ms: u64,
    /// Loads ended since the process started.
    pub loads: u64,
}

/// What the last map load measured: for each set that turned resident,
/// the ms from the start of the sets wait to its first resident poll, and
/// the ms [`finish`] waited in all. A set with no work, or not yet in, has
/// no entry. Read by the agent's `load.progress` and `load.timeline`
/// (docs/extensions/agent/agent-api-host.md), display only.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetTimes {
    pub sets: Vec<(&'static str, u64)>,
    pub finish_wait_ms: u64,
}

impl SetTimes {
    /// The ms `name` took to turn resident, once it has.
    pub fn get(&self, name: &str) -> Option<u64> {
        self.sets.iter().find(|(n, _)| *n == name).map(|(_, ms)| *ms)
    }
}

pub static TIMES: Mutex<SetTimes> = Mutex::new(SetTimes {
    sets: Vec::new(),
    finish_wait_ms: 0,
});

/// The sets' times for the load running now or the last one.
pub fn set_times() -> SetTimes {
    TIMES.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The state behind [`snapshot`]; one per process ([`TRACKER`]), its own
/// in tests.
#[derive(Debug, Default)]
pub struct Tracker {
    phase: Phase,
    copy: f32,
    activated: bool,
    sets: (u32, u32),
    shown: f32,
    guest_share: f32,
    began: Option<Instant>,
    last_ms: u64,
    loads: u64,
}

fn unit(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
}

impl Tracker {
    pub const fn new() -> Tracker {
        Tracker {
            phase: Phase::Idle,
            copy: 0.0,
            activated: false,
            sets: (0, 0),
            shown: 0.0,
            guest_share: 0.0,
            began: None,
            last_ms: 0,
            loads: 0,
        }
    }

    fn begin(&mut self, phase: Phase) {
        if self.phase == Phase::Idle {
            self.copy = 0.0;
            self.activated = false;
            self.sets = (0, 0);
            self.shown = 0.0;
            self.guest_share = 0.0;
            self.began = Some(Instant::now());
        }
        self.phase = phase;
    }

    /// The guest's loading screen drew with `share` (its progress float,
    /// `loading_share::progress`). Before the activation it is the copy's.
    pub fn guest_share(&mut self, share: f32) {
        let share = unit(share);
        if self.phase == Phase::Idle {
            // A screen up with nothing loading yet (or the fade after a
            // load ended) starts no load until it moves.
            if share <= 0.0 || share >= 1.0 {
                return;
            }
            self.begin(Phase::Copy);
        }
        self.guest_share = self.guest_share.max(share);
        if self.phase == Phase::Copy {
            self.copy = self.copy.max(share);
        }
        self.update();
    }

    /// `GAME_ACTIVATE` began: the copy is done (a map already in its slot
    /// copies nothing).
    pub fn activation_begins(&mut self) {
        // A load still open past the copy (a failed activation never
        // reached `finished`) gives way to this one.
        if matches!(self.phase, Phase::Activate | Phase::Sets) {
            self.phase = Phase::Idle;
        }
        self.begin(Phase::Activate);
        self.copy = 1.0;
        self.update();
    }

    /// `GAME_ACTIVATE` returned.
    pub fn activation_ends(&mut self) {
        if self.phase == Phase::Idle {
            return;
        }
        self.activated = true;
        self.phase = Phase::Sets;
        self.update();
    }

    /// One poll of `map_load::finish`: `resident` of `total` sets with work
    /// are in. A wait with no activation (a BSP switch, a revert) is a
    /// load of its own.
    pub fn sets(&mut self, resident: u32, total: u32) {
        if self.phase == Phase::Idle {
            self.begin(Phase::Sets);
            self.copy = 1.0;
            self.activated = true;
        }
        self.phase = Phase::Sets;
        self.sets = (resident.min(total), total);
        self.update();
    }

    /// The load ended: every set is in and the first game frame is next.
    pub fn finished(&mut self) {
        if self.phase == Phase::Idle {
            return;
        }
        self.last_ms = self.began.map_or(0, |t| t.elapsed().as_millis() as u64);
        self.began = None;
        self.shown = 1.0;
        self.phase = Phase::Idle;
        self.loads += 1;
    }

    fn update(&mut self) {
        let (resident, total) = self.sets;
        let sets = if total == 0 {
            0.0
        } else {
            resident as f32 / total as f32
        };
        let now = COPY_WEIGHT * self.copy
            + if self.activated { ACTIVATE_WEIGHT } else { 0.0 }
            + SETS_WEIGHT * sets;
        self.shown = self.shown.max(unit(now));
    }

    pub fn snapshot(&self) -> Progress {
        Progress {
            phase: self.phase,
            fraction: self.shown,
            guest_share: self.guest_share,
            sets_resident: self.sets.0,
            sets_total: self.sets.1,
            elapsed_ms: self.began.map_or(self.last_ms, |t| t.elapsed().as_millis() as u64),
            loads: self.loads,
        }
    }
}

/// The process's load.
static TRACKER: Mutex<Tracker> = Mutex::new(Tracker::new());

fn with<R>(f: impl FnOnce(&mut Tracker) -> R) -> R {
    f(&mut TRACKER.lock().unwrap_or_else(|e| e.into_inner()))
}

/// [`Tracker::guest_share`] on the process's load.
pub fn guest_share(share: f32) {
    with(|t| t.guest_share(share));
}

/// [`Tracker::activation_begins`] on the process's load.
pub fn activation_begins() {
    with(Tracker::activation_begins);
}

/// [`Tracker::activation_ends`] on the process's load.
pub fn activation_ends() {
    with(Tracker::activation_ends);
}

/// [`Tracker::sets`] on the process's load.
pub fn sets(resident: u32, total: u32) {
    with(|t| t.sets(resident, total));
}

/// [`Tracker::finished`] on the process's load.
pub fn finished() {
    with(Tracker::finished);
}

/// The process's load now, from any thread.
pub fn snapshot() -> Progress {
    with(|t| t.snapshot())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_campaign_load_walks_the_bar_from_copy_to_sets_and_never_back() {
        let mut t = Tracker::new();
        t.guest_share(0.0);
        assert_eq!(t.snapshot().phase, Phase::Idle, "a screen at 0 starts nothing");
        t.guest_share(0.4);
        let p = t.snapshot();
        assert_eq!(p.phase, Phase::Copy);
        assert!((p.fraction - 0.2).abs() < 1e-6);
        t.guest_share(0.3);
        assert!((t.snapshot().fraction - 0.2).abs() < 1e-6, "a lower share does not move it back");
        t.activation_begins();
        let p = t.snapshot();
        assert_eq!(p.phase, Phase::Activate);
        assert!((p.fraction - COPY_WEIGHT).abs() < 1e-6);
        // The activation's own loading screen restarts its float at 0.
        t.guest_share(0.0);
        assert!((t.snapshot().fraction - COPY_WEIGHT).abs() < 1e-6);
        t.activation_ends();
        assert!((t.snapshot().fraction - 0.7).abs() < 1e-6);
        t.sets(1, 4);
        let p = t.snapshot();
        assert_eq!((p.phase, p.sets_resident, p.sets_total), (Phase::Sets, 1, 4));
        assert!((p.fraction - (0.7 + SETS_WEIGHT / 4.0)).abs() < 1e-6);
        t.sets(4, 4);
        assert!((t.snapshot().fraction - 1.0).abs() < 1e-6);
        t.finished();
        let p = t.snapshot();
        assert_eq!((p.phase, p.loads), (Phase::Idle, 1));
        assert_eq!(p.fraction, 1.0);
    }

    #[test]
    fn a_cached_map_starts_at_the_activation_with_the_copy_full() {
        let mut t = Tracker::new();
        t.activation_begins();
        assert!((t.snapshot().fraction - COPY_WEIGHT).abs() < 1e-6);
        t.activation_ends();
        t.sets(0, 0);
        assert!((t.snapshot().fraction - 0.7).abs() < 1e-6, "no set with work adds nothing");
        t.finished();
        // The next load starts from 0 again.
        t.guest_share(0.1);
        assert!((t.snapshot().fraction - 0.05).abs() < 1e-6);
        assert_eq!(t.snapshot().loads, 1);
    }

    #[test]
    fn a_bsp_switch_wait_is_a_load_of_its_own() {
        let mut t = Tracker::new();
        t.sets(1, 2);
        let p = t.snapshot();
        assert_eq!(p.phase, Phase::Sets);
        assert!((p.fraction - (0.7 + SETS_WEIGHT / 2.0)).abs() < 1e-6);
        t.finished();
        assert_eq!(t.snapshot().loads, 1);
        // A failed activation leaves its load open; the next starts afresh.
        t.activation_begins();
        t.activation_ends();
        t.sets(0, 3);
        t.activation_begins();
        assert!((t.snapshot().fraction - COPY_WEIGHT).abs() < 1e-6);
        t.finished();
        assert_eq!(t.snapshot().loads, 2);
        t.activation_ends();
        t.finished();
        assert_eq!(t.snapshot().loads, 2, "an end with no load running ends nothing");
    }

    #[test]
    fn bad_shares_clamp() {
        let mut t = Tracker::new();
        t.guest_share(f32::NAN);
        t.guest_share(0.5);
        t.guest_share(7.0);
        let p = t.snapshot();
        assert_eq!(p.guest_share, 1.0);
        assert!((p.fraction - COPY_WEIGHT).abs() < 1e-6);
    }
}
