//! The headset's inputs as the sim admits them (docs/extensions/game/
//! vr-head-look.md, "Admitted inputs"): the head and hand poses, the right
//! stick's turn and the gestures they fire, taken into the simulation per
//! seat per game tick, so hand aim's facing, shot and gesture ticks depend
//! on the admitted inputs and the sim's own state and nothing else: not on
//! when a sample arrived, how often the headset posts, what the renderer
//! drew, or a clock.
//!
//! * A producer (the pose server, `vr.hands.set`) [`submit`]s [`Sample`]s
//!   in whatever order and number the connection delivers them. Nothing
//!   reads them but the sim's tick.
//! * The tick calls [`Admission::step`] with that seat's drained samples
//!   ([`drain`]) and its tick number. Samples are ordered by their
//!   `(epoch, id)` key; a key at or below the newest admitted is a
//!   duplicate or a late arrival and is dropped; the rest are admitted in
//!   key order. A producer silent for [`HELD_TICKS`] ticks has gone, and
//!   the next sample is admitted whatever its key.
//! * The newest admitted head and hands are held as posted: no
//!   extrapolation (the renderer carries the hands forward for drawing
//!   only, `hands::at`).
//! * The gesture detector runs on every admitted sample at the tick's own
//!   time ([`tick_time`]), and the tick reports what fired on it.

use std::sync::Mutex;
use std::time::Duration;

use crate::gestures::{Fired, Gestures};
use crate::hands::Hand;

/// Local seats an inbox keeps.
pub const SEATS: usize = 4;

/// Game ticks a second.
pub const TICKS_PER_SECOND: u64 = 30;

/// Ticks without an admitted sample after which the producer has gone
/// (the wall-clock window the hands latch uses, 1 s, in ticks).
pub const HELD_TICKS: u64 = TICKS_PER_SECOND;

/// The most samples an inbox holds for a tick that is not coming (a paused
/// game): the oldest go first.
pub const INBOX_CAP: usize = 256;

/// One posted sample, in the recentred frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// Recentre count; a higher epoch carries a new origin and its ids
    /// start over.
    pub epoch: u32,
    /// Sample id, rising within an epoch.
    pub id: u64,
    /// The head's `(orientation, position)`; `None` keeps the held one.
    pub head: Option<([f32; 4], [f32; 3])>,
    /// Both hands; `None` keeps the held ones (a pad-only post).
    pub hands: Option<[Hand; 2]>,
    /// The left grip's pressed state, for the grab gesture.
    pub left_grip: bool,
    /// The right grip's pressed state: a toss held ahead of a swap.
    pub right_grip: bool,
    /// The right stick's x, +1 right; `None` keeps the held one.
    pub rx: Option<f32>,
}

impl Sample {
    fn key(&self) -> (u32, u64) {
        (self.epoch, self.id)
    }
}

struct Inbox {
    queues: [Vec<Sample>; SEATS],
    /// The newest key ever taken, per seat, for [`submit_next`].
    top: [(u32, u64); SEATS],
}

static INBOX: Mutex<Inbox> = Mutex::new(Inbox {
    queues: [Vec::new(), Vec::new(), Vec::new(), Vec::new()],
    top: [(0, 0); SEATS],
});

fn inbox() -> std::sync::MutexGuard<'static, Inbox> {
    INBOX.lock().unwrap_or_else(|e| e.into_inner())
}

/// Posts `sample` for `seat`, in the order it arrived. `false` for a seat
/// the inbox does not keep.
pub fn submit(seat: usize, sample: Sample) -> bool {
    let mut inbox = inbox();
    let Some(queue) = inbox.queues.get_mut(seat) else {
        return false;
    };
    queue.push(sample);
    if queue.len() > INBOX_CAP {
        queue.remove(0);
    }
    true
}

/// Enqueues an ordered history and its current sample under one lock, so a
/// tick cannot observe the history without the current state following it.
pub fn submit_batch(seat: usize, samples: &[Sample]) -> bool {
    let mut inbox = inbox();
    let Some(queue) = inbox.queues.get_mut(seat) else { return false };
    queue.extend_from_slice(samples);
    if queue.len() > INBOX_CAP {
        queue.drain(..queue.len() - INBOX_CAP);
    }
    true
}

/// Posts a sample for `seat` that lands after everything posted so far
/// (a producer with no key of its own: `vr.hands.set`).
pub fn submit_next(seat: usize, mut sample: Sample) -> bool {
    let mut inbox = inbox();
    let Inbox { queues, top } = &mut *inbox;
    let Some(queue) = queues.get_mut(seat) else {
        return false;
    };
    let (epoch, id) = queue
        .iter()
        .map(Sample::key)
        .chain([top[seat]])
        .max()
        .unwrap_or_default();
    sample.epoch = epoch;
    sample.id = id.saturating_add(1);
    queue.push(sample);
    if queue.len() > INBOX_CAP {
        queue.remove(0);
    }
    true
}

/// Takes `seat`'s waiting samples, in the order they were posted.
pub fn drain(seat: usize) -> Vec<Sample> {
    let mut inbox = inbox();
    let Inbox { queues, top } = &mut *inbox;
    let Some(queue) = queues.get_mut(seat) else {
        return Vec::new();
    };
    let taken = std::mem::take(queue);
    if let Some(newest) = taken.iter().map(Sample::key).max() {
        top[seat] = top[seat].max(newest);
    }
    taken
}

/// Drops every waiting sample (the headset is gone).
pub fn clear() {
    let mut inbox = inbox();
    inbox.queues.iter_mut().for_each(Vec::clear);
    inbox.top = [(0, 0); SEATS];
}

/// The time of game tick `tick` since tick 0: what the gesture detector
/// measures its refractory and flick windows in.
pub fn tick_time(tick: u64) -> Duration {
    Duration::from_micros(tick.saturating_mul(1_000_000) / TICKS_PER_SECOND)
}

/// What a tick admitted.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Admitted {
    /// The held head `(orientation, position)`; `None` once the producer
    /// has gone, or before any.
    pub head: Option<([f32; 4], [f32; 3])>,
    /// The held hands, left first, as posted.
    pub hands: Option<[Hand; 2]>,
    /// The held right stick's x.
    pub rx: f32,
    /// The left grip's pressed state as the newest admitted sample left it
    /// (the level the interaction command's edge is made from).
    pub left_grip: bool,
    /// The right grip's level, likewise.
    pub right_grip: bool,
    /// The left grip was pressed and released inside this tick's batch, so
    /// no level shows it: the command is one press, then its release.
    pub left_tap: bool,
    /// The right grip likewise.
    pub right_tap: bool,
    /// The newest admitted sample's `(epoch, id)`: the command's sequence.
    pub newest: Option<(u32, u64)>,
    /// What fired on this tick's samples.
    pub fired: Fired,
    /// How many samples this tick admitted.
    pub fresh: u32,
    /// How many it dropped as duplicates or late.
    pub dropped: u32,
}

/// One seat's admission state.
#[derive(Clone, Copy, Debug, Default)]
pub struct Admission {
    newest: Option<(u32, u64)>,
    /// The tick of the newest admitted sample.
    at: Option<u64>,
    head: Option<([f32; 4], [f32; 3])>,
    hands: Option<[Hand; 2]>,
    rx: f32,
    left_grip: bool,
    right_grip: bool,
    gestures: Gestures,
}

impl Admission {
    /// Forgets everything (undo, a restored tick, the headset gone).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Admits `batch` on game tick `tick` and reports what is held.
    pub fn step(&mut self, tick: u64, batch: Vec<Sample>) -> Admitted {
        self.step_masked(tick, batch, [false; 2])
    }

    /// [`step`](Self::step) with the hands in `owned` (left first) held by
    /// an interaction: their gestures are suppressed
    /// ([`Gestures::step_masked`]).
    pub fn step_masked(&mut self, tick: u64, mut batch: Vec<Sample>, owned: [bool; 2]) -> Admitted {
        if self
            .at
            .is_some_and(|at| tick.saturating_sub(at) > HELD_TICKS)
        {
            // The producer has gone: a restarted one starts its ids over.
            self.newest = None;
            self.head = None;
            self.hands = None;
            self.rx = 0.0;
            self.left_grip = false;
            self.right_grip = false;
            self.gestures.clear();
        }
        batch.sort_by_key(Sample::key);
        let mut out = Admitted::default();
        let now = tick_time(tick);
        let mut rose = [false; 2];
        for s in batch {
            if self.newest.is_some_and(|n| s.key() <= n) {
                out.dropped += 1;
                continue;
            }
            if self.newest.is_some_and(|(epoch, _)| s.epoch > epoch) {
                self.gestures.recentre();
            }
            self.newest = Some(s.key());
            self.at = Some(tick);
            out.fresh += 1;
            if let Some(head) = s.head {
                self.head = Some(head);
            }
            if let Some(rx) = s.rx {
                self.rx = rx;
            }
            if let Some(hands) = s.hands {
                self.hands = Some(hands);
                rose[0] |= s.left_grip && !self.left_grip;
                rose[1] |= s.right_grip && !self.right_grip;
                self.left_grip = s.left_grip;
                self.right_grip = s.right_grip;
                let f = self.gestures.step_masked(&hands, s.left_grip, now, owned);
                out.fired.melee |= f.melee;
                out.fired.reload |= f.reload;
            }
        }
        let held = self
            .at
            .is_some_and(|at| tick.saturating_sub(at) <= HELD_TICKS);
        Admitted {
            head: self.head.filter(|_| held),
            hands: self.hands.filter(|_| held),
            rx: if held { self.rx } else { 0.0 },
            left_grip: held && self.left_grip,
            right_grip: held && self.right_grip,
            left_tap: held && rose[0] && !self.left_grip,
            right_tap: held && rose[1] && !self.right_grip,
            newest: self.newest.filter(|_| held),
            ..out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hands::Pose;

    fn hand(p: [f32; 3], v: [f32; 3]) -> Hand {
        let at = Pose {
            q: [0.0, 0.0, 0.0, 1.0],
            p,
        };
        Hand {
            grip: at,
            aim: at,
            v,
            w: [0.0; 3],
            ok: 3,
        }
    }

    fn rest() -> [Hand; 2] {
        [
            hand([-0.3, -0.3, -0.3], [0.0; 3]),
            hand([0.3, -0.3, -0.3], [0.0; 3]),
        ]
    }

    fn sample(id: u64, hands: [Hand; 2]) -> Sample {
        Sample {
            epoch: 0,
            id,
            head: Some(([0.0, 0.0, 0.0, 1.0], [0.0, 1.6, 0.0])),
            hands: Some(hands),
            left_grip: false,
            right_grip: false,
            rx: Some(0.0),
        }
    }

    #[test]
    fn history_fires_gesture_but_latest_sample_remains_held_and_duplicates_drop() {
        let mut start = rest();
        start[1] = hand([0.3, -0.3, 0.0], [0.0, 0.0, -3.0]);
        let mut end = start;
        end[1].grip.p[2] = -0.15;
        let current = rest();
        let mut history1 = sample(1, start);
        let mut history2 = sample(2, end);
        history1.head = None; history1.rx = None;
        history2.head = None; history2.rx = None;
        let mut admission = Admission::default();
        let batch = vec![history1, history2, sample(3, current)];
        let got = admission.step(1, batch.clone());
        assert!(got.fired.melee);
        assert_eq!(got.hands, Some(current));
        assert_eq!(got.newest, Some((0, 3)));
        let repeat = admission.step(2, batch);
        assert!(!repeat.fired.melee);
        assert_eq!(repeat.dropped, 3);
        assert_eq!(repeat.hands, Some(current));
    }

    #[test]
    fn recentre_cannot_finish_a_fast_run_from_the_old_origin() {
        let mut a = Admission::default();
        let mut old = rest();
        old[1] = hand([0.0, 0.0, 0.0], [0.0, 0.0, -3.0]);
        assert!(!a.step(1, vec![sample(1, old)]).fired.melee);
        let mut shifted = old;
        shifted[1].grip.p[2] = -1.0;
        let mut next = sample(2, shifted);
        next.epoch = 1;
        assert!(!a.step(2, vec![next]).fired.melee, "a new origin is not a swing");
        shifted[1].grip.p[2] -= 0.15;
        let mut swing = sample(3, shifted);
        swing.epoch = 1;
        assert!(a.step(3, vec![swing]).fired.melee, "a new run still fires");
    }

    #[test]
    fn recentre_preserves_held_grip_without_firing_reload() {
        let near = [hand([0.0; 3], [0.0; 3]), hand([0.05, 0.0, 0.0], [0.0; 3])];
        let mut a = Admission::default();
        let mut held = sample(1, near);
        held.left_grip = true;
        assert!(a.step(1, vec![held]).fired.reload);
        held.epoch = 1;
        held.id = 2;
        assert!(!a.step(2, vec![held]).fired.reload);
    }

    /// The right hand thrusting forward at 3 m/s from sample `from`.
    fn thrust(id: u64, from: u64) -> Sample {
        let mut hands = rest();
        if id >= from {
            let t = (id - from) as f32 / 72.0;
            hands[1] = hand([0.3, -0.3, -0.3 - 3.0 * t], [0.0, 0.0, -3.0]);
        }
        sample(id, hands)
    }

    /// A 72 Hz post stream cut into 30 Hz ticks: each tick's samples.
    fn ticks(ids: std::ops::Range<u64>, make: impl Fn(u64) -> Sample) -> Vec<Vec<Sample>> {
        let mut out = vec![Vec::new(); 12];
        for id in ids {
            out[(id as usize * 30) / 72].push(make(id));
        }
        out
    }

    fn run(batches: &[Vec<Sample>]) -> Vec<Admitted> {
        let mut a = Admission::default();
        batches
            .iter()
            .enumerate()
            .map(|(t, b)| a.step(t as u64, b.clone()))
            .collect()
    }

    #[test]
    fn a_sample_is_held_as_posted_until_the_producer_has_gone() {
        let mut a = Admission::default();
        let s = sample(1, rest());
        let first = a.step(5, vec![s]);
        assert_eq!(first.hands, s.hands);
        assert_eq!(first.head, s.head);
        assert_eq!(
            a.step(5 + HELD_TICKS, vec![]).hands,
            s.hands,
            "held inside the window"
        );
        let gone = a.step(6 + HELD_TICKS, vec![]);
        assert_eq!(
            (gone.hands, gone.head, gone.rx),
            (None, None, 0.0),
            "silent past it"
        );
        // A restarted producer's ids start over and are admitted.
        assert_eq!(a.step(100, vec![sample(0, rest())]).fresh, 1);
    }

    #[test]
    fn duplicates_and_out_of_order_samples_admit_as_the_ordered_stream() {
        let clean = ticks(0..24, |id| thrust(id, 4));
        let want = run(&clean);
        assert!(want.iter().any(|a| a.fired.melee), "the thrust is a melee");
        // Each tick's samples reversed, every one twice, and the last of
        // the previous tick arriving late again.
        let mut messy: Vec<Vec<Sample>> = clean
            .iter()
            .map(|b| b.iter().rev().chain(b.iter()).copied().collect())
            .collect();
        for t in 1..messy.len() {
            if let Some(&late) = clean[t - 1].last() {
                messy[t].push(late);
            }
        }
        let got = run(&messy);
        for (t, (w, g)) in want.iter().zip(&got).enumerate() {
            assert_eq!(
                (w.head, w.hands, w.rx, w.fired, w.fresh),
                (g.head, g.hands, g.rx, g.fired, g.fresh),
                "tick {t}"
            );
        }
    }

    /// The inbox is process-wide; the tests that use it take turns.
    fn lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn the_same_admitted_samples_give_the_same_ticks_however_they_were_posted() {
        let _g = lock();
        let batches = ticks(0..24, |id| thrust(id, 4));
        let want = run(&batches);
        // Through the inbox: each tick's samples posted in reverse, some of
        // them twice.
        clear();
        let mut a = Admission::default();
        let mut got = Vec::new();
        for (t, batch) in batches.iter().enumerate() {
            batch.iter().rev().for_each(|s| {
                submit(0, *s);
            });
            batch.iter().step_by(2).for_each(|s| {
                submit(0, *s);
            });
            got.push(a.step(t as u64, drain(0)));
        }
        clear();
        let same = |r: &[Admitted]| {
            r.iter()
                .map(|a| (a.head, a.hands, a.rx, a.fired, a.fresh))
                .collect::<Vec<_>>()
        };
        assert_eq!(same(&want), same(&got));
        assert!(got.iter().any(|a| a.fired.melee));
        // The tick is the only clock: the same batches seven ticks later
        // fire on the same sample.
        let mut late = Admission::default();
        let shifted: Vec<_> = batches
            .iter()
            .enumerate()
            .map(|(t, b)| late.step(t as u64 + 7, b.clone()).fired)
            .collect();
        let fired = |f: &[Fired]| f.iter().position(|f| f.melee);
        assert_eq!(
            fired(&shifted),
            fired(&want.iter().map(|a| a.fired).collect::<Vec<_>>())
        );
    }

    #[test]
    fn a_press_across_a_tick_boundary_fires_once_on_the_tick_that_admits_it() {
        let near = [
            hand([0.25, -0.3, -0.3], [0.0; 3]),
            hand([0.3, -0.3, -0.3], [0.0; 3]),
        ];
        let press = |id: u64, grip: bool| Sample {
            left_grip: grip,
            ..sample(id, near)
        };
        // Samples 0..2 are before the press, 2 is the press, 3 holds it;
        // the boundary falls between 2 and 3 in one run, between 1 and 2
        // in another.
        let early = vec![
            vec![press(0, false), press(1, false)],
            vec![press(2, true), press(3, true)],
            vec![press(4, true)],
        ];
        let late = vec![
            vec![press(0, false), press(1, false), press(2, true)],
            vec![press(3, true), press(4, true)],
            vec![],
        ];
        let reloads = |r: &[Admitted]| r.iter().map(|a| a.fired.reload).collect::<Vec<_>>();
        assert_eq!(reloads(&run(&early)), [false, true, false]);
        assert_eq!(reloads(&run(&late)), [true, false, false]);
        for r in [run(&early), run(&late)] {
            assert_eq!(
                r.iter().filter(|a| a.fired.reload).count(),
                1,
                "once, however the tick cuts the stream"
            );
        }
    }

    #[test]
    fn a_melee_waits_out_its_refractory_in_ticks() {
        // A second thrust 10 ticks (0.33 s) after the first is inside the
        // 0.5 s refractory; one 20 ticks later is not.
        let thrust_at = |start: usize| {
            let mut b = vec![Vec::new(); 40];
            for i in 0..10u64 {
                let mut hands = rest();
                let t = i as f32 / 30.0;
                hands[1] = hand([0.3, -0.3, -0.3 - 3.0 * t], [0.0, 0.0, -3.0]);
                b[start + i as usize / 2].push(sample(start as u64 * 100 + i, hands));
            }
            b
        };
        let mut batches = thrust_at(0);
        for (t, extra) in thrust_at(10).into_iter().enumerate().skip(10).take(5) {
            batches[t].extend(extra);
        }
        for (t, extra) in thrust_at(30).into_iter().enumerate().skip(30).take(5) {
            batches[t].extend(extra);
        }
        let melee: Vec<usize> = run(&batches)
            .iter()
            .enumerate()
            .filter(|(_, a)| a.fired.melee)
            .map(|(t, _)| t)
            .collect();
        assert_eq!(melee.len(), 2, "{melee:?}");
        assert!(melee[1] >= 30, "{melee:?}");
    }

    #[test]
    fn the_inbox_orders_nothing_and_a_seat_past_the_last_takes_nothing() {
        let _g = lock();
        clear();
        assert!(submit(0, sample(2, rest())) && submit(0, sample(1, rest())));
        assert!(!submit(SEATS, sample(1, rest())));
        assert_eq!(
            drain(0).iter().map(|s| s.id).collect::<Vec<_>>(),
            [2, 1],
            "posted order kept"
        );
        assert!(drain(0).is_empty());
        assert!(submit_next(0, sample(0, rest())));
        assert!(submit_next(0, sample(0, rest())));
        let ids: Vec<_> = drain(0).iter().map(|s| s.key()).collect();
        assert!(ids[1] > ids[0] && ids[0] > (0, 2), "{ids:?}");
        clear();
    }

    #[test]
    fn a_cleared_admission_forgets_a_latched_gesture() {
        let mut a = Admission::default();
        let near = [
            hand([0.25, -0.3, -0.3], [0.0; 3]),
            hand([0.3, -0.3, -0.3], [0.0; 3]),
        ];
        let down = Sample {
            left_grip: true,
            ..sample(1, near)
        };
        assert!(a.step(1, vec![down]).fired.reload);
        // Held and unchanged: no second fire.
        assert!(!a.step(2, vec![Sample { id: 2, ..down }]).fired.reload);
        // Undo to an earlier tick: cleared, the same press fires again.
        a.clear();
        assert!(a.step(1, vec![down]).fired.reload);
    }
}
