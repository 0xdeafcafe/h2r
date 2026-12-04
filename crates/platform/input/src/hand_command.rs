//! The hands' interaction commands and the authority that arbitrates them
//! (docs/extensions/game/vr-head-look.md, "Hand interactions"): one recorded
//! command per seat per hand per game tick, resolved at a fixed point before
//! the tick's collision queries, so who holds what is a function of the
//! admitted inputs ([`crate::hand_admit`]) and the sim's own state, not of
//! when a sample arrived, how often the headset posts, or what the renderer
//! drew.
//!
//! * [`Commands::make`] turns a seat's [`Admitted`] into a [`Command`]: the
//!   hand's grip pose quantised ([`QPose`]: 1 cm, a packed quaternion), the
//!   grip edge (the level against the previous tick's), the proposed
//!   [`Target`] (datum and generation, the sim's choice), and the pose's
//!   validity. The command carries the admitted sample's `(epoch, id)`.
//! * [`Authority::resolve`] takes the tick's commands in `(seat, hand,
//!   sequence)` order (the stable tie-break for simultaneous claims), asks
//!   the [`World`] whether the target is current, legal, in reach and
//!   unobstructed, and records each [`Outcome`]. A retry of a command (the
//!   same tick again) is ignored; an older tick is rejected.
//! * A hand has one [`Owner`]: free, reload, biped, shield or swap.
//!   [`Authority::owned`] says which hands hold a world interaction, and
//!   [`Admission::step_masked`](crate::hand_admit::Admission::step_masked)
//!   feeds their gestures nothing.
//! * Tracking loss freezes the last valid pose for [`FREEZE_TICKS`] ticks,
//!   then lowers the hold gently; a held grip needs a fresh edge to grab
//!   again. Death, a vehicle and a level transfer clear reservations
//!   ([`Authority::clear_seat`], [`Authority::clear_all`]).
//! * The last [`HISTORY`] accepted poses of a held hand give the release
//!   velocity (a recency-weighted least-squares slope of the positions over
//!   the ticks, so one noisy or quantised sample does not decide a flick)
//!   and the spin (the weighted mean of the per-tick rotations), both in the
//!   recentred (rig) frame; a recentre (a new epoch), snap turn or teleport
//!   resets them ([`Authority::reset_history`]).

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::hand_admit::{Admitted, SEATS, TICKS_PER_SECOND};
use crate::hands::OK_POSITION;

/// Ticks a lost hand's last valid pose is held before the hold is lowered.
pub const FREEZE_TICKS: u8 = 3;
/// Accepted tick poses kept for the release velocity: five ticks, 133 ms of
/// hand motion, long enough to average a 1 cm quantisation and short enough
/// that a flick's last stroke still decides the throw.
pub const HISTORY: usize = 5;
/// The fastest a release turns the hand, rad/s.
pub const MAX_RELEASE_SPIN: f32 = 40.0;
/// The farthest a hand's grip is from the recentred origin, m: a pose past
/// it is a bad sample, whatever the target.
pub const MAX_LOCAL_REACH: f32 = 1.5;
/// The fastest a release leaves the hand, m/s.
pub const MAX_RELEASE_SPEED: f32 = 12.0;
/// Records the authority keeps.
pub const LOG_CAP: usize = 64;

/// A target as the sim named it: its datum and the generation it had.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Target {
    pub datum: u32,
    pub generation: u16,
}

/// Which hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    fn index(self) -> usize {
        self as usize
    }
}

/// A grip edge since the previous tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Edge {
    #[default]
    None,
    Press,
    Release,
}

/// What a hand holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Owner {
    #[default]
    Free,
    Reload,
    Biped,
    Shield,
    Swap,
}

/// A grip pose as the sim admits it: position in whole centimetres and the
/// orientation as a smallest-three quaternion packed in a `u32` (two bits
/// for the dropped component, ten for each of the others).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QPose {
    pub p: [i32; 3],
    pub q: u32,
}

const SQ: f32 = std::f32::consts::FRAC_1_SQRT_2;

impl QPose {
    /// Quantises a pose in metres and `[x, y, z, w]`.
    pub fn new(p: [f32; 3], q: [f32; 4]) -> Self {
        let cm = |m: f32| (m * 100.0).round() as i32;
        let len = q.iter().map(|c| c * c).sum::<f32>().sqrt();
        let q = if len > 1e-6 && len.is_finite() {
            q.map(|c| c / len)
        } else {
            [0.0, 0.0, 0.0, 1.0]
        };
        let big = (0..4)
            .max_by(|&a, &b| q[a].abs().total_cmp(&q[b].abs()).then(b.cmp(&a)))
            .unwrap_or(3);
        let sign = if q[big] < 0.0 { -1.0 } else { 1.0 };
        let mut packed = big as u32;
        for i in (0..4).filter(|&i| i != big) {
            let v = (q[i] * sign / SQ).clamp(-1.0, 1.0) * 0.5 + 0.5;
            packed = (packed << 10) | (v * 1023.0).round() as u32;
        }
        Self {
            p: [cm(p[0]), cm(p[1]), cm(p[2])],
            q: packed,
        }
    }

    /// The position, metres.
    pub fn metres(&self) -> [f32; 3] {
        self.p.map(|c| c as f32 / 100.0)
    }

    /// The orientation, `[x, y, z, w]`.
    pub fn rotation(&self) -> [f32; 4] {
        let big = (self.q >> 30) as usize;
        let mut q = [0.0f32; 4];
        let mut rest = self.q;
        let mut sum = 0.0;
        for i in (0..4).rev().filter(|&i| i != big) {
            let v = ((rest & 1023) as f32 / 1023.0 - 0.5) * 2.0 * SQ;
            rest >>= 10;
            q[i] = v;
            sum += v * v;
        }
        q[big] = (1.0 - sum).max(0.0).sqrt();
        q
    }
}

/// One hand's command for one tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    pub seat: u8,
    pub tick: u64,
    /// The newest admitted sample's `(epoch, id)`; `(0, 0)` before any.
    pub seq: (u32, u64),
    pub hand: Side,
    /// The sim's proposed target for a grab.
    pub target: Option<Target>,
    pub edge: Edge,
    /// The grip's pressed level.
    pub grip: bool,
    pub pose: QPose,
    /// The pose is tracked and usable.
    pub valid: bool,
}

/// One seat's command source: the previous tick's grip levels, for the edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commands {
    grip: [bool; 2],
    /// Each hand's newest tick and the edge made for it: a second command
    /// for the same tick (another feature's) sees the same edge.
    seen: [Option<(u64, Edge)>; 2],
    /// A press that came and went between two ticks while the grip was
    /// still held at the earlier one: its release was made, and the press
    /// is owed to the next tick (never lost, never made against the old
    /// tick's target).
    owed: [bool; 2],
}

impl Commands {
    /// Forgets the grip levels (undo, a restored tick, the headset gone).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The left hand's command for `tick` from what the tick admitted;
    /// `target` is the sim's pick.
    pub fn make(
        &mut self,
        seat: u8,
        tick: u64,
        adm: &Admitted,
        target: Option<Target>,
    ) -> Command {
        self.make_side(Side::Left, seat, tick, adm, target)
    }

    /// `side`'s command for `tick` from what the tick admitted.
    pub fn make_side(
        &mut self,
        side: Side,
        seat: u8,
        tick: u64,
        adm: &Admitted,
        target: Option<Target>,
    ) -> Command {
        let held = adm.hands.map(|h| h[side.index()]);
        let valid = held.is_some_and(|h| h.ok & OK_POSITION != 0 && h.valid());
        let level = match side {
            Side::Left => adm.left_grip,
            Side::Right => adm.right_grip,
        };
        let tap = adm.hands.is_some()
            && match side {
                Side::Left => adm.left_tap,
                Side::Right => adm.right_tap,
            };
        let level = adm.hands.is_some() && level;
        let edge = match self.seen[side.index()] {
            Some((t, edge)) if t == tick => edge,
            _ => {
                // A tap (pressed and released between two ticks) is a
                // press now and, with the level kept up, its release on
                // the next tick: once, against this tick's target.
                // A tap over a still-held grip makes the release now and
                // owes its press to the next tick.
                let owed = std::mem::take(&mut self.owed[side.index()]);
                let held_before = self.grip[side.index()];
                self.owed[side.index()] = tap && held_before && !level && !owed;
                let grip = level || owed || (tap && !held_before);
                let was = std::mem::replace(&mut self.grip[side.index()], grip);
                let edge = match (was, grip) {
                    (false, true) => Edge::Press,
                    (true, false) => Edge::Release,
                    _ => Edge::None,
                };
                self.seen[side.index()] = Some((tick, edge));
                edge
            }
        };
        let grip = level || edge == Edge::Press;
        let pose = held
            .filter(|_| valid)
            .map_or_else(QPose::default, |h| QPose::new(h.grip.p, h.grip.q));
        Command {
            seat,
            tick,
            seq: adm.newest.unwrap_or_default(),
            hand: side,
            target: target.filter(|_| valid),
            edge,
            grip,
            pose,
            valid,
        }
    }
}

/// What the sim says about a target; the authority asks, the sim answers
/// from its own state.
pub trait World {
    /// The target's current generation; `None` once it is gone.
    fn generation(&self, datum: u32) -> Option<u16>;
    /// What `side` of `seat` would hold if it took `target`; `None` if the
    /// session's feature set or the slot does not allow it.
    fn legal(&self, seat: u8, side: Side, target: Target) -> Option<Owner>;
    /// Whether the hand at `hand` (recentred metres) reaches `target`:
    /// canonical gameplay scale, the sweep from the player against the
    /// BSP and objects.
    fn reach(&self, seat: u8, hand: [f32; 3], target: Target) -> Reach;
}

/// The world's answer to a reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reach {
    Clear,
    TooFar,
    Obstructed,
}

/// Why a command was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reason {
    /// An older tick than the hand's newest.
    Late,
    /// The hand already holds something.
    Owned,
    NoTarget,
    /// The target's generation is not current (or it is gone).
    Stale,
    /// Another hand holds the target.
    Claimed,
    Illegal,
    TooFar,
    Obstructed,
    /// The hand is not tracked.
    Untracked,
}

/// Why holds were cleared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cause {
    Death,
    Vehicle,
    Level,
}

/// What a command did.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Outcome {
    Accepted {
        owner: Owner,
        target: Option<Target>,
    },
    Rejected(Reason),
    /// A hold ended: `velocity` in m/s, rig space, from the last accepted
    /// poses; `gentle` after a tracking loss (no velocity).
    Released {
        target: Option<Target>,
        velocity: [f32; 3],
        /// The hand's turning, rad/s, rig space (the rotation vector a
        /// second); zero after a tracking loss.
        spin: [f32; 3],
        gentle: bool,
    },
    /// The hand is lost and its last valid pose is held.
    Frozen,
    Cleared(Cause),
}

/// One recorded result.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub tick: u64,
    pub seat: u8,
    pub hand: Side,
    pub seq: (u32, u64),
    pub outcome: Outcome,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct HandState {
    owner: Owner,
    target: Option<Target>,
    /// Consecutive ticks without a valid pose.
    lost: u8,
    /// The newest tick resolved.
    last_tick: Option<u64>,
    /// The epoch of the poses in `history`.
    epoch: Option<u32>,
    /// Accepted `(tick, position cm, packed rotation)`, oldest first.
    history: Vec<(u64, [i32; 3], u32)>,
}

impl HandState {
    fn release(&mut self) -> (Option<Target>, [f32; 3], [f32; 3]) {
        let velocity = self.velocity();
        let spin = self.spin();
        let target = self.target.take();
        self.owner = Owner::Free;
        self.lost = 0;
        self.history.clear();
        (target, velocity, spin)
    }

    /// Release velocity, m/s: the slope of the accepted positions against
    /// their ticks, a least-squares line with the weight growing with the
    /// sample's recency (1, 2, ...), so the last strokes of a flick weigh
    /// most and a lob's steady motion is read exactly. Capped at
    /// [`MAX_RELEASE_SPEED`]. Plain arithmetic in a fixed order: the same
    /// poses give the same bits.
    fn velocity(&self) -> [f32; 3] {
        let n = self.history.len();
        let (Some(first), Some(last)) = (self.history.first(), self.history.last()) else {
            return [0.0; 3];
        };
        if n < 2 || last.0 <= first.0 {
            return [0.0; 3];
        }
        let w = |i: usize| (i + 1) as f64;
        let t = |i: usize| (self.history[i].0 - first.0) as f64 / TICKS_PER_SECOND as f64;
        let sw: f64 = (0..n).map(w).sum();
        let tbar = (0..n).map(|i| w(i) * t(i)).sum::<f64>() / sw;
        let stt: f64 = (0..n).map(|i| w(i) * (t(i) - tbar) * (t(i) - tbar)).sum();
        if stt <= 0.0 {
            return [0.0; 3];
        }
        let v = [0, 1, 2].map(|k| {
            let p = |i: usize| self.history[i].1[k] as f64 / 100.0;
            let pbar = (0..n).map(|i| w(i) * p(i)).sum::<f64>() / sw;
            ((0..n).map(|i| w(i) * (t(i) - tbar) * (p(i) - pbar)).sum::<f64>() / stt) as f32
        });
        let speed = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if speed > MAX_RELEASE_SPEED {
            v.map(|c| c * MAX_RELEASE_SPEED / speed)
        } else {
            v
        }
    }

    /// Release spin, rad/s: each step between consecutive accepted
    /// rotations is the rotation vector of `q1 * conj(q0)` over its ticks;
    /// the steps are averaged with the recency weights. Capped at
    /// [`MAX_RELEASE_SPIN`].
    fn spin(&self) -> [f32; 3] {
        let mut sum = [0.0f64; 3];
        let mut weight = 0.0f64;
        for (i, pair) in self.history.windows(2).enumerate() {
            let (a, b) = (&pair[0], &pair[1]);
            if b.0 <= a.0 {
                continue;
            }
            let dt = (b.0 - a.0) as f64 / TICKS_PER_SECOND as f64;
            let r = rotation_vector(
                QPose { p: [0; 3], q: a.2 }.rotation(),
                QPose { p: [0; 3], q: b.2 }.rotation(),
            );
            let w = (i + 1) as f64;
            for k in 0..3 {
                sum[k] += w * r[k] / dt;
            }
            weight += w;
        }
        if weight <= 0.0 {
            return [0.0; 3];
        }
        let v = sum.map(|c| (c / weight) as f32);
        let rate = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if !rate.is_finite() {
            [0.0; 3]
        } else if rate > MAX_RELEASE_SPIN {
            v.map(|c| c * MAX_RELEASE_SPIN / rate)
        } else {
            v
        }
    }
}

/// The rotation vector (axis times angle, radians) of `b * conj(a)` for
/// two `[x, y, z, w]` rotations, by the shorter way round.
fn rotation_vector(a: [f32; 4], b: [f32; 4]) -> [f64; 3] {
    let norm = |q: [f32; 4]| {
        let l = q.iter().map(|c| (*c as f64) * (*c as f64)).sum::<f64>().sqrt();
        if l > 1e-9 { q.map(|c| c as f64 / l) } else { [0.0, 0.0, 0.0, 1.0] }
    };
    let (a, b) = (norm(a), norm(b));
    // b * conj(a)
    let (ax, ay, az, aw) = (-a[0], -a[1], -a[2], a[3]);
    let x = b[3] * ax + b[0] * aw + b[1] * az - b[2] * ay;
    let y = b[3] * ay - b[0] * az + b[1] * aw + b[2] * ax;
    let z = b[3] * az + b[0] * ay - b[1] * ax + b[2] * aw;
    let w = b[3] * aw - b[0] * ax - b[1] * ay - b[2] * az;
    let (x, y, z, w) = if w < 0.0 { (-x, -y, -z, -w) } else { (x, y, z, w) };
    let s = (x * x + y * y + z * z).sqrt();
    if s < 1e-12 {
        return [0.0; 3];
    }
    let angle = 2.0 * s.atan2(w);
    [x / s * angle, y / s * angle, z / s * angle]
}

/// Every seat's hands, the reservations and the log.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Authority {
    hands: [[HandState; 2]; SEATS],
    /// Target datum to the hand that holds it.
    reserved: BTreeMap<u32, (u8, Side)>,
    log: VecDeque<Record>,
}

impl Authority {
    /// What `side` of `seat` holds.
    pub fn owner(&self, seat: u8, side: Side) -> Owner {
        self.hands
            .get(seat as usize)
            .map_or(Owner::Free, |h| h[side.index()].owner)
    }

    /// The target `side` of `seat` holds.
    pub fn target(&self, seat: u8, side: Side) -> Option<Target> {
        self.hands
            .get(seat as usize)
            .and_then(|h| h[side.index()].target)
    }

    /// The hands (left first) whose gestures are suppressed: those holding
    /// a world interaction. A reload owner keeps its gestures (the grab is
    /// the reload).
    pub fn owned(&self, seat: u8) -> [bool; 2] {
        self.hands.get(seat as usize).map_or([false; 2], |h| {
            h.each_ref()
                .map(|s| !matches!(s.owner, Owner::Free | Owner::Reload))
        })
    }

    /// Consecutive ticks `side` of `seat` has had no valid pose (0 while
    /// tracked): a worn shield is suspended once it passes [`FREEZE_TICKS`].
    pub fn lost_ticks(&self, seat: u8, side: Side) -> u8 {
        self.hands
            .get(seat as usize)
            .map_or(0, |h| h[side.index()].lost)
    }

    /// The recorded results, oldest first.
    pub fn log(&self) -> &VecDeque<Record> {
        &self.log
    }

    /// Forgets everything (undo, a restored tick).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    fn record(&mut self, rec: Record) -> Record {
        self.log.push_back(rec);
        while self.log.len() > LOG_CAP {
            self.log.pop_front();
        }
        rec
    }

    /// The hand takes the gun's grip: a reload, which wins over a world
    /// grab. `false` if the hand holds something.
    pub fn claim_reload(&mut self, tick: u64, seat: u8, side: Side, seq: (u32, u64)) -> bool {
        let Some(h) = self
            .hands
            .get_mut(seat as usize)
            .map(|h| &mut h[side.index()])
        else {
            return false;
        };
        if h.owner != Owner::Free {
            return false;
        }
        h.owner = Owner::Reload;
        self.record(Record {
            tick,
            seat,
            hand: side,
            seq,
            outcome: Outcome::Accepted {
                owner: Owner::Reload,
                target: None,
            },
        });
        true
    }

    /// The hand takes the detached `target` the retail swap just left (a
    /// toss held before the swap): the checks a grab makes, less the reach
    /// and the sweep (the weapon is already at the hand's seat).
    /// `Owner::Swap`, the pose seeding the velocity history.
    #[allow(clippy::too_many_arguments)]
    pub fn claim_swap(
        &mut self,
        tick: u64,
        seat: u8,
        side: Side,
        target: Target,
        seq: (u32, u64),
        pose: QPose,
        world: &dyn World,
    ) -> Result<(), Reason> {
        let reason = if self
            .hands
            .get(seat as usize)
            .is_none_or(|h| h[side.index()].owner != Owner::Free)
        {
            Some(Reason::Owned)
        } else if world.generation(target.datum) != Some(target.generation) {
            Some(Reason::Stale)
        } else if self.reserved.contains_key(&target.datum) {
            Some(Reason::Claimed)
        } else {
            None
        };
        if let Some(why) = reason {
            self.record(Record {
                tick,
                seat,
                hand: side,
                seq,
                outcome: Outcome::Rejected(why),
            });
            return Err(why);
        }
        let h = &mut self.hands[seat as usize][side.index()];
        h.owner = Owner::Swap;
        h.target = Some(target);
        h.lost = 0;
        h.epoch = Some(seq.0);
        h.history = vec![(tick, pose.p, pose.q)];
        h.last_tick = Some(tick);
        self.reserved.insert(target.datum, (seat, side));
        self.record(Record {
            tick,
            seat,
            hand: side,
            seq,
            outcome: Outcome::Accepted {
                owner: Owner::Swap,
                target: Some(target),
            },
        });
        Ok(())
    }

    /// [`Self::expire`] for a hold of one of `owners` only (a feature ends
    /// its own hold, not another's). `None` if the hand holds anything else.
    pub fn expire_for(
        &mut self,
        owners: &[Owner],
        tick: u64,
        seat: u8,
        side: Side,
    ) -> Option<Record> {
        owners
            .contains(&self.owner(seat, side))
            .then(|| self.expire(tick, seat, side))
            .flatten()
    }

    /// Ends `side`'s hold without a velocity (a timeout, a cancel, a pickup
    /// that finished): the target is set down. `None` if the hand is free.
    pub fn expire(&mut self, tick: u64, seat: u8, side: Side) -> Option<Record> {
        if self.owner(seat, side) == Owner::Free {
            return None;
        }
        let (target, _, _) = self.release_hold(seat, side);
        Some(self.record(Record {
            tick,
            seat,
            hand: side,
            seq: (0, 0),
            outcome: Outcome::Released {
                target,
                velocity: [0.0; 3],
                spin: [0.0; 3],
                gentle: true,
            },
        }))
    }

    /// Resets `seat`'s velocity histories (a snap turn or teleport; a
    /// recentre resets them itself): a throw measures the poses after it.
    pub fn reset_history(&mut self, seat: u8) {
        if let Some(h) = self.hands.get_mut(seat as usize) {
            h.iter_mut().for_each(|s| s.history.clear());
        }
    }

    /// Releases `seat`'s holds and reservations (death, a vehicle).
    pub fn clear_seat(&mut self, tick: u64, seat: u8, cause: Cause) {
        for side in [Side::Left, Side::Right] {
            let Some(h) = self
                .hands
                .get_mut(seat as usize)
                .map(|h| &mut h[side.index()])
            else {
                return;
            };
            let held = h.owner != Owner::Free;
            let (target, _, _) = h.release();
            if let Some(t) = target {
                self.reserved.remove(&t.datum);
            }
            if held {
                self.record(Record {
                    tick,
                    seat,
                    hand: side,
                    seq: (0, 0),
                    outcome: Outcome::Cleared(cause),
                });
            }
        }
    }

    /// Releases every hold and resets tick order (a level transfer).
    pub fn clear_all(&mut self, tick: u64, cause: Cause) {
        for seat in 0..SEATS as u8 {
            self.clear_seat(tick, seat, cause);
        }
        self.reserved.clear();
        self.hands
            .iter_mut()
            .flatten()
            .for_each(|h| h.last_tick = None);
    }

    /// Resolves one tick's commands, in `(seat, hand, sequence)` order, and
    /// returns what was recorded. Run it once a tick, before the tick's
    /// collision queries.
    pub fn resolve(&mut self, commands: &[Command], world: &dyn World) -> Vec<Record> {
        let mut sorted: Vec<&Command> = commands
            .iter()
            .filter(|c| (c.seat as usize) < SEATS)
            .collect();
        sorted.sort_by_key(|c| (c.seat, c.hand, c.seq));
        let mut out = Vec::new();
        for c in sorted {
            if let Some(outcome) = self.one(c, world) {
                out.push(self.record(Record {
                    tick: c.tick,
                    seat: c.seat,
                    hand: c.hand,
                    seq: c.seq,
                    outcome,
                }));
            }
        }
        out
    }

    /// [`Self::resolve`] for one feature of several that share the
    /// authority: `owners` are the [`Owner`]s it takes. A hand held by any
    /// other owner is skipped (one hand, one owner), and a grab refused for
    /// lack of a target leaves the hand open to a later feature the same
    /// tick (their order is the tick's fixed order).
    pub fn resolve_for(
        &mut self,
        owners: &[Owner],
        commands: &[Command],
        world: &dyn World,
    ) -> Vec<Record> {
        let mut sorted: Vec<&Command> = commands
            .iter()
            .filter(|c| (c.seat as usize) < SEATS)
            .filter(|c| {
                let held = self.owner(c.seat, c.hand);
                held == Owner::Free || owners.contains(&held)
            })
            .collect();
        sorted.sort_by_key(|c| (c.seat, c.hand, c.seq));
        let mut out = Vec::new();
        for c in sorted {
            let before = self.hands[c.seat as usize][c.hand.index()].last_tick;
            let Some(outcome) = self.one(c, world) else {
                continue;
            };
            if outcome == Outcome::Rejected(Reason::NoTarget) {
                self.hands[c.seat as usize][c.hand.index()].last_tick = before;
            }
            out.push(self.record(Record {
                tick: c.tick,
                seat: c.seat,
                hand: c.hand,
                seq: c.seq,
                outcome,
            }));
        }
        out
    }

    fn release_hold(&mut self, seat: u8, side: Side) -> (Option<Target>, [f32; 3], [f32; 3]) {
        let (target, velocity, spin) = self.hands[seat as usize][side.index()].release();
        if let Some(t) = target {
            self.reserved.remove(&t.datum);
        }
        (target, velocity, spin)
    }

    fn one(&mut self, c: &Command, world: &dyn World) -> Option<Outcome> {
        let hand = &mut self.hands[c.seat as usize][c.hand.index()];
        match hand.last_tick {
            Some(t) if c.tick == t => return None,
            Some(t) if c.tick < t => return Some(Outcome::Rejected(Reason::Late)),
            _ => {}
        }
        hand.last_tick = Some(c.tick);

        if !c.valid {
            hand.lost = hand.lost.saturating_add(1);
            if hand.owner == Owner::Shield {
                // A worn shield is not held by the grip: a lost hand only
                // suspends it (`Authority::lost_ticks`); it stays on the wrist.
                return (hand.lost <= FREEZE_TICKS).then_some(Outcome::Frozen);
            }
            if hand.owner != Owner::Free {
                if hand.lost > FREEZE_TICKS {
                    let (target, _, _) = self.release_hold(c.seat, c.hand);
                    return Some(Outcome::Released {
                        target,
                        velocity: [0.0; 3],
                        spin: [0.0; 3],
                        gentle: true,
                    });
                }
                return Some(Outcome::Frozen);
            }
            return (c.edge == Edge::Press).then_some(Outcome::Rejected(Reason::Untracked));
        }
        hand.lost = 0;
        if hand.epoch != Some(c.seq.0) {
            // A recentre carries a new origin: the old poses mean nothing.
            hand.epoch = Some(c.seq.0);
            hand.history.clear();
        }

        if hand.owner == Owner::Shield {
            // Worn on the wrist: the grip edges neither release nor refuse
            // it; only a drop ([`Authority::expire`]) or a clear ends it.
            return None;
        }
        if hand.owner != Owner::Free {
            hand.history.push((c.tick, c.pose.p, c.pose.q));
            if hand.history.len() > HISTORY {
                hand.history.remove(0);
            }
            if c.edge == Edge::Release {
                let (target, velocity, spin) = self.release_hold(c.seat, c.hand);
                return Some(Outcome::Released {
                    target,
                    velocity,
                    spin,
                    gentle: false,
                });
            }
            return (c.edge == Edge::Press).then_some(Outcome::Rejected(Reason::Owned));
        }
        if c.edge != Edge::Press {
            return None;
        }

        let Some(target) = c.target else {
            return Some(Outcome::Rejected(Reason::NoTarget));
        };
        let pos = c.pose.metres();
        if pos.iter().map(|v| v * v).sum::<f32>().sqrt() > MAX_LOCAL_REACH {
            return Some(Outcome::Rejected(Reason::TooFar));
        }
        if world.generation(target.datum) != Some(target.generation) {
            return Some(Outcome::Rejected(Reason::Stale));
        }
        if self.reserved.contains_key(&target.datum) {
            return Some(Outcome::Rejected(Reason::Claimed));
        }
        let Some(owner) = world.legal(c.seat, c.hand, target) else {
            return Some(Outcome::Rejected(Reason::Illegal));
        };
        match world.reach(c.seat, pos, target) {
            Reach::TooFar => return Some(Outcome::Rejected(Reason::TooFar)),
            Reach::Obstructed => return Some(Outcome::Rejected(Reason::Obstructed)),
            Reach::Clear => {}
        }
        let hand = &mut self.hands[c.seat as usize][c.hand.index()];
        hand.owner = owner;
        hand.target = Some(target);
        hand.history = vec![(c.tick, c.pose.p, c.pose.q)];
        self.reserved.insert(target.datum, (c.seat, c.hand));
        Some(Outcome::Accepted {
            owner,
            target: Some(target),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hand_admit::{Admission, Sample};
    use crate::hands::{Hand, Pose};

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

    fn sample(epoch: u32, id: u64, left: [f32; 3], grip: bool) -> Sample {
        Sample {
            epoch,
            id,
            head: Some(([0.0, 0.0, 0.0, 1.0], [0.0, 1.6, 0.0])),
            hands: Some([hand(left, [0.0; 3]), hand([0.3, -0.3, -0.3], [0.0; 3])]),
            left_grip: grip,
            right_grip: false,
            rx: Some(0.0),
        }
    }

    const BOX: Target = Target {
        datum: 7,
        generation: 2,
    };
    const AT: [f32; 3] = [-0.3, -0.3, -0.3];

    struct Scene {
        live: Vec<(u32, u16)>,
        reach: Reach,
        owner: Owner,
    }

    impl Scene {
        fn new() -> Self {
            Self {
                live: vec![(7, 2), (8, 1)],
                reach: Reach::Clear,
                owner: Owner::Biped,
            }
        }
    }

    impl World for Scene {
        fn generation(&self, datum: u32) -> Option<u16> {
            self.live.iter().find(|(d, _)| *d == datum).map(|&(_, g)| g)
        }
        fn legal(&self, _: u8, _: Side, _: Target) -> Option<Owner> {
            Some(self.owner)
        }
        fn reach(&self, _: u8, _: [f32; 3], _: Target) -> Reach {
            self.reach
        }
    }

    /// Runs one seat's tick batches through admission, the command maker
    /// and the authority, proposing `BOX` throughout.
    fn run(batches: &[Vec<Sample>]) -> (Vec<Command>, Vec<Record>) {
        let (mut adm, mut cmds, mut auth) = (
            Admission::default(),
            Commands::default(),
            Authority::default(),
        );
        let (mut all, mut recs) = (Vec::new(), Vec::new());
        for (t, b) in batches.iter().enumerate() {
            let a = adm.step_masked(t as u64, b.clone(), auth.owned(0));
            let c = cmds.make(0, t as u64, &a, Some(BOX));
            recs.extend(auth.resolve(&[c], &Scene::new()));
            all.push(c);
        }
        (all, recs)
    }

    /// A grab at tick 3 and a release at tick 8, the hand moving along -z.
    fn script(id_of: impl Fn(usize) -> u64) -> Vec<Vec<Sample>> {
        (0..12)
            .map(|t| {
                let grip = (3..8).contains(&t);
                vec![sample(
                    0,
                    id_of(t),
                    [-0.3, -0.3, -0.3 - 0.01 * t as f32],
                    grip,
                )]
            })
            .collect()
    }

    fn strip(c: &[Command]) -> Vec<Command> {
        c.iter().map(|c| Command { seq: (0, 0), ..*c }).collect()
    }

    fn admit(tick: u64, s: Sample) -> Admitted {
        Admission::default().step(tick, vec![s])
    }

    #[test]
    fn a_grip_pressed_and_released_between_ticks_is_one_press_then_its_release() {
        let mut adm = Admission::default();
        let mut cmds = Commands::default();
        let mut at = |tick: u64, batch: Vec<Sample>| {
            let a = adm.step(tick, batch);
            cmds.make(0, tick, &a, Some(BOX))
        };
        let c1 = at(1, vec![sample(0, 1, [0.0; 3], false)]);
        assert_eq!(c1.edge, Edge::None);
        let c2 = at(2, vec![sample(0, 2, [0.0; 3], true), sample(0, 3, [0.0; 3], false)]);
        assert_eq!((c2.edge, c2.grip, c2.target), (Edge::Press, true, Some(BOX)));
        let c3 = at(3, vec![sample(0, 4, [0.0; 3], false)]);
        assert_eq!((c3.edge, c3.grip), (Edge::Release, false));
        let c4 = at(4, vec![sample(0, 5, [0.0; 3], false)]);
        assert_eq!(c4.edge, Edge::None, "one press only");
    }

    #[test]
    fn a_grip_released_and_pressed_again_between_ticks_is_its_release_then_a_press() {
        let mut adm = Admission::default();
        let mut cmds = Commands::default();
        let mut at = |tick: u64, batch: Vec<Sample>| {
            let a = adm.step(tick, batch);
            cmds.make(0, tick, &a, Some(BOX))
        };
        let c1 = at(1, vec![sample(0, 1, [0.0; 3], true)]);
        assert_eq!(c1.edge, Edge::Press);
        let c2 = at(
            2,
            vec![
                sample(0, 2, [0.0; 3], false),
                sample(0, 3, [0.0; 3], true),
                sample(0, 4, [0.0; 3], false),
            ],
        );
        assert_eq!((c2.edge, c2.grip), (Edge::Release, false));
        let c3 = at(3, vec![sample(0, 5, [0.0; 3], false)]);
        assert_eq!((c3.edge, c3.grip, c3.target), (Edge::Press, true, Some(BOX)));
        let c4 = at(4, vec![sample(0, 6, [0.0; 3], false)]);
        assert_eq!((c4.edge, c4.grip), (Edge::Release, false));
        let c5 = at(5, vec![sample(0, 7, [0.0; 3], false)]);
        assert_eq!(c5.edge, Edge::None, "one press only");
    }

    #[test]
    fn a_held_grip_is_one_press_and_no_repeat() {
        let mut adm = Admission::default();
        let mut cmds = Commands::default();
        let mut edges = Vec::new();
        for (tick, ids) in [(1, 1..3), (2, 3..5), (3, 5..7)] {
            let batch = ids.map(|id| sample(0, id, [0.0; 3], true)).collect();
            let a = adm.step(tick, batch);
            edges.push(cmds.make(0, tick, &a, Some(BOX)).edge);
        }
        assert_eq!(edges, [Edge::Press, Edge::None, Edge::None]);
    }

    #[test]
    fn quantised_poses_round_trip_to_a_centimetre_and_a_fraction_of_a_degree() {
        let q = [0.1, -0.5, 0.3, 0.8];
        let len = q.iter().map(|c| c * c).sum::<f32>().sqrt();
        let got = QPose::new([0.123, -0.456, 0.789], q).rotation();
        for (g, w) in got.iter().zip(q) {
            assert!((g - w / len).abs() < 2e-3, "{got:?}");
        }
        assert_eq!(QPose::new([0.123, -0.456, 0.789], q).p, [12, -46, 79]);
        let neg = QPose::new([0.0; 3], q.map(|c| -c)).rotation();
        let dot: f32 = neg.iter().zip(got).map(|(a, b)| a * b).sum();
        assert!(dot.abs() > 0.9999, "q and -q are one rotation");
    }

    #[test]
    fn identical_admitted_inputs_at_different_sample_cadences_give_identical_streams() {
        let slow = script(|t| t as u64);
        // Three samples a tick, the first two stale poses that the third
        // supersedes: the admitted pose at each tick is the same.
        let fast: Vec<Vec<Sample>> = slow
            .iter()
            .enumerate()
            .map(|(t, b)| {
                let last = b[0];
                let mut v: Vec<Sample> = (0..2)
                    .map(|k| Sample {
                        id: t as u64 * 3 + k,
                        ..sample(0, 0, [9.0, 9.0, 9.0], last.left_grip)
                    })
                    .collect();
                v.push(Sample {
                    id: t as u64 * 3 + 2,
                    ..last
                });
                v
            })
            .collect();
        let (a, ra) = run(&slow);
        let (b, rb) = run(&fast);
        assert_eq!(strip(&a), strip(&b));
        let outcomes = |r: &[Record]| r.iter().map(|r| (r.tick, r.outcome)).collect::<Vec<_>>();
        assert_eq!(outcomes(&ra), outcomes(&rb));
        assert!(matches!(
            ra[0].outcome,
            Outcome::Accepted {
                owner: Owner::Biped,
                ..
            }
        ));
        assert!(matches!(
            ra[1].outcome,
            Outcome::Released { gentle: false, .. }
        ));
        assert_eq!((ra[0].tick, ra[1].tick), (3, 8));
    }

    #[test]
    fn duplicate_late_and_reordered_samples_give_the_clean_stream() {
        let clean = script(|t| t as u64);
        let want = run(&clean);
        let messy: Vec<Vec<Sample>> = clean
            .iter()
            .enumerate()
            .map(|(t, b)| {
                let mut v: Vec<Sample> = b.iter().rev().chain(b.iter()).copied().collect();
                if t > 0 {
                    // The previous tick's sample arrives again, late.
                    v.insert(0, clean[t - 1][0]);
                }
                v
            })
            .collect();
        assert_eq!(run(&messy), want);
    }

    #[test]
    fn a_retry_of_a_command_is_ignored_and_an_older_tick_is_rejected() {
        let adm = admit(5, sample(0, 1, AT, true));
        let c = Commands::default().make(0, 5, &adm, Some(BOX));
        let mut auth = Authority::default();
        let w = Scene::new();
        assert_eq!(auth.resolve(&[c], &w).len(), 1);
        assert!(auth.resolve(&[c], &w).is_empty(), "the same tick again");
        let older = Command { tick: 4, ..c };
        assert_eq!(
            auth.resolve(&[older], &w)[0].outcome,
            Outcome::Rejected(Reason::Late)
        );
        assert_eq!(auth.owner(0, Side::Left), Owner::Biped, "state untouched");
    }

    #[test]
    fn two_seats_claiming_one_target_resolve_by_seat_whatever_the_order() {
        let adm = admit(1, sample(0, 1, AT, true));
        let mk = |seat| Commands::default().make(seat, 1, &adm, Some(BOX));
        let w = Scene::new();
        for order in [[0u8, 1], [1, 0]] {
            let mut auth = Authority::default();
            let cmds = order.map(mk);
            let got = auth.resolve(&cmds, &w);
            assert_eq!(got.len(), 2);
            assert_eq!((got[0].seat, got[1].seat), (0, 1));
            assert!(matches!(got[0].outcome, Outcome::Accepted { .. }));
            assert_eq!(got[1].outcome, Outcome::Rejected(Reason::Claimed));
            assert_eq!(auth.target(0, Side::Left), Some(BOX));
            assert_eq!(auth.owner(1, Side::Left), Owner::Free);
        }
    }

    #[test]
    fn a_stale_gone_far_obstructed_or_missing_target_is_rejected_by_name() {
        let adm = admit(1, sample(0, 1, AT, true));
        let c = |t| Commands::default().make(0, 1, &adm, t);
        let try_one = |cmd: Command, w: &Scene| Authority::default().resolve(&[cmd], w)[0].outcome;
        let w = Scene::new();
        let stale = Target {
            generation: 1,
            ..BOX
        };
        assert_eq!(
            try_one(c(Some(stale)), &w),
            Outcome::Rejected(Reason::Stale)
        );
        let gone = Target {
            datum: 99,
            generation: 0,
        };
        assert_eq!(try_one(c(Some(gone)), &w), Outcome::Rejected(Reason::Stale));
        assert_eq!(try_one(c(None), &w), Outcome::Rejected(Reason::NoTarget));
        let far = Scene {
            reach: Reach::TooFar,
            ..Scene::new()
        };
        assert_eq!(
            try_one(c(Some(BOX)), &far),
            Outcome::Rejected(Reason::TooFar)
        );
        let wall = Scene {
            reach: Reach::Obstructed,
            ..Scene::new()
        };
        assert_eq!(
            try_one(c(Some(BOX)), &wall),
            Outcome::Rejected(Reason::Obstructed)
        );
        // A pose past the local reach is refused before the world is asked.
        let wild = admit(1, sample(0, 1, [-3.0, 0.0, 0.0], true));
        let wild = Commands::default().make(0, 1, &wild, Some(BOX));
        assert_eq!(try_one(wild, &w), Outcome::Rejected(Reason::TooFar));
        // A rejected grab reserves nothing.
        let mut auth = Authority::default();
        auth.resolve(&[c(Some(stale))], &w);
        let later = Command {
            tick: 2,
            ..c(Some(BOX))
        };
        assert_eq!(
            auth.resolve(&[later], &w)[0].outcome,
            Outcome::Accepted {
                owner: Owner::Biped,
                target: Some(BOX)
            }
        );
    }

    #[test]
    fn a_release_velocity_comes_from_the_last_accepted_poses() {
        // 1 cm a tick along -z, held from tick 3, released on 8.
        let (_, recs) = run(&script(|t| t as u64));
        let Outcome::Released {
            velocity, target, ..
        } = recs[1].outcome
        else {
            panic!("{recs:?}")
        };
        assert_eq!(target, Some(BOX));
        assert!((velocity[2] + 0.3).abs() < 1e-4, "{velocity:?}");
        assert!(velocity[0].abs() < 1e-6 && velocity[1].abs() < 1e-6);
    }

    #[test]
    fn a_recentre_resets_the_velocity_history() {
        // Epoch 1 starts at tick 7, mid-hold: the hand's steps before it
        // say nothing about the new origin.
        let batches: Vec<Vec<Sample>> = (0..12)
            .map(|t| {
                let (epoch, id) = if t < 7 {
                    (0, t as u64)
                } else {
                    (1, t as u64 - 7)
                };
                let z = if t < 7 { -0.3 - 0.01 * t as f32 } else { 0.5 };
                vec![sample(epoch, id, [-0.3, -0.3, z], (3..8).contains(&t))]
            })
            .collect();
        let (_, recs) = run(&batches);
        let Outcome::Released { velocity, .. } = recs[1].outcome else {
            panic!("{recs:?}")
        };
        assert_eq!(velocity, [0.0; 3], "ticks 7 and 8 sit at the new origin");
        // The same stream without the new epoch throws at the jump.
        let flat: Vec<Vec<Sample>> = batches
            .iter()
            .enumerate()
            .map(|(t, b)| {
                b.iter()
                    .map(|s| Sample {
                        epoch: 0,
                        id: t as u64,
                        ..*s
                    })
                    .collect()
            })
            .collect();
        let (_, recs) = run(&flat);
        let Outcome::Released { velocity, .. } = recs[1].outcome else {
            panic!("{recs:?}")
        };
        assert!(velocity[2] > 1.0, "{velocity:?}");
        // A snap turn or teleport resets it on demand.
        let mut auth = Authority::default();
        let adm = admit(1, sample(0, 1, AT, true));
        auth.resolve(
            &[Commands::default().make(0, 1, &adm, Some(BOX))],
            &Scene::new(),
        );
        auth.reset_history(0);
        assert!(auth.hands[0][0].history.is_empty());
    }

    #[test]
    fn tracking_loss_freezes_three_ticks_then_lowers_and_needs_a_fresh_grip() {
        let w = Scene::new();
        let mut auth = Authority::default();
        let (mut cmds, mut adm) = (Commands::default(), Admission::default());
        let mut tick = 0u64;
        let mut step = |auth: &mut Authority, mut s: Sample, lost: bool| {
            tick += 1;
            if lost {
                s.hands = Some([Hand::untracked(), Hand::untracked()]);
            }
            let a = adm.step(tick, vec![Sample { id: tick, ..s }]);
            let c = cmds.make(0, tick, &a, Some(BOX));
            auth.resolve(&[c], &w).first().map(|r| r.outcome)
        };
        let held = sample(0, 0, AT, true);
        assert!(matches!(
            step(&mut auth, held, false),
            Some(Outcome::Accepted { .. })
        ));
        for _ in 0..3 {
            assert_eq!(step(&mut auth, held, true), Some(Outcome::Frozen));
            assert_eq!(auth.owner(0, Side::Left), Owner::Biped);
        }
        assert_eq!(
            step(&mut auth, held, true),
            Some(Outcome::Released {
                target: Some(BOX),
                velocity: [0.0; 3],
                spin: [0.0; 3],
                gentle: true
            })
        );
        assert_eq!(auth.owner(0, Side::Left), Owner::Free);
        // Tracking returns with the grip still down: no edge, no grab.
        assert_eq!(step(&mut auth, held, false), None);
        assert_eq!(auth.owner(0, Side::Left), Owner::Free);
        // Let go, squeeze again.
        step(
            &mut auth,
            Sample {
                left_grip: false,
                ..held
            },
            false,
        );
        assert!(matches!(
            step(&mut auth, held, false),
            Some(Outcome::Accepted { .. })
        ));
        // A hand back inside the window keeps its hold.
        step(&mut auth, held, true);
        assert_eq!(step(&mut auth, held, false), None);
        assert_eq!(auth.owner(0, Side::Left), Owner::Biped);
    }

    #[test]
    fn death_a_vehicle_and_a_level_clear_the_holds_and_their_reservations() {
        let adm = admit(1, sample(0, 1, AT, true));
        let w = Scene::new();
        for cause in [Cause::Death, Cause::Vehicle] {
            let mut auth = Authority::default();
            auth.resolve(&[Commands::default().make(0, 1, &adm, Some(BOX))], &w);
            auth.clear_seat(2, 0, cause);
            assert_eq!(auth.owner(0, Side::Left), Owner::Free);
            assert_eq!(auth.log().back().unwrap().outcome, Outcome::Cleared(cause));
            // Another seat can take it at once.
            let other = Commands::default().make(1, 3, &adm, Some(BOX));
            assert!(matches!(
                auth.resolve(&[other], &w)[0].outcome,
                Outcome::Accepted { .. }
            ));
        }
        let mut auth = Authority::default();
        auth.resolve(&[Commands::default().make(0, 9, &adm, Some(BOX))], &w);
        auth.clear_all(10, Cause::Level);
        assert_eq!(auth.owner(0, Side::Left), Owner::Free);
        // Ticks restart with the level.
        let again = Commands::default().make(0, 1, &adm, Some(BOX));
        assert!(matches!(
            auth.resolve(&[again], &w)[0].outcome,
            Outcome::Accepted { .. }
        ));
    }

    #[test]
    fn reload_owns_the_hand_against_a_world_grab_until_the_grip_lets_go() {
        let mut auth = Authority::default();
        assert!(auth.claim_reload(1, 0, Side::Left, (0, 1)));
        assert!(!auth.claim_reload(1, 0, Side::Left, (0, 1)), "already owned");
        assert_eq!(auth.owned(0), [false, false], "reload keeps its gestures");
        let adm = admit(2, sample(0, 2, AT, true));
        let c = Commands::default().make(0, 2, &adm, Some(BOX));
        assert_eq!(
            auth.resolve(&[c], &Scene::new())[0].outcome,
            Outcome::Rejected(Reason::Owned)
        );
        let up = Commands {
            grip: [true, false],
            ..Commands::default()
        }
        .make(0, 3, &admit(3, sample(0, 3, AT, false)), None);
        assert!(matches!(
            auth.resolve(&[up], &Scene::new())[0].outcome,
            Outcome::Released { target: None, .. }
        ));
        assert_eq!(auth.owner(0, Side::Left), Owner::Free);
    }

    #[test]
    fn a_worn_shield_outlives_the_grip_and_a_lost_hand_until_it_is_dropped() {
        let mut auth = Authority::default();
        let mut cmds = Commands::default();
        let mut scene = Scene::new();
        scene.owner = Owner::Shield;
        let mut tick = 0;
        let mut step = |auth: &mut Authority, s: Sample, cmds: &mut Commands| {
            tick += 1;
            let c = cmds.make(0, tick, &admit(tick, s), Some(BOX));
            auth.resolve(&[c], &scene)
        };
        let took = step(&mut auth, sample(0, 1, AT, true), &mut cmds);
        assert!(matches!(
            took[0].outcome,
            Outcome::Accepted { owner: Owner::Shield, .. }
        ));
        assert_eq!(auth.owned(0), [true, false], "a worn shield silences the gestures");
        // The grip lets go: the shield stays.
        step(&mut auth, sample(0, 2, AT, false), &mut cmds);
        assert_eq!(auth.owner(0, Side::Left), Owner::Shield);
        // A fresh press is not refused and not a second take.
        assert!(step(&mut auth, sample(0, 3, AT, true), &mut cmds).is_empty());
        // The hand is lost for longer than the freeze: suspended, never released.
        let mut lost = sample(0, 4, AT, false);
        lost.hands = None;
        for id in 4..12 {
            lost.id = id;
            step(&mut auth, lost.clone(), &mut cmds);
        }
        assert_eq!(auth.owner(0, Side::Left), Owner::Shield);
        assert!(auth.lost_ticks(0, Side::Left) > FREEZE_TICKS);
        step(&mut auth, sample(0, 13, AT, false), &mut cmds);
        assert_eq!(auth.lost_ticks(0, Side::Left), 0, "tracked again");
        // Only a drop ends it.
        assert!(auth.expire(20, 0, Side::Left).is_some());
        assert_eq!(auth.owner(0, Side::Left), Owner::Free);
        assert_eq!(auth.target(0, Side::Left), None);
    }

    /// The right hand thrusting forward fast, the left at rest.
    fn thrust(id: u64) -> Sample {
        let t = id as f32 / 30.0;
        let mut s = sample(0, id, AT, false);
        s.hands = Some([
            hand(AT, [0.0; 3]),
            hand([0.3, -0.3, -0.3 - 3.0 * t], [0.0, 0.0, -3.0]),
        ]);
        s
    }

    fn melee_ticks(owned: [bool; 2]) -> usize {
        let mut a = Admission::default();
        (0..12)
            .filter(|&t| a.step_masked(t, vec![thrust(t)], owned).fired.melee)
            .count()
    }

    #[test]
    fn gestures_are_suppressed_for_an_owning_hand_only() {
        assert_eq!(melee_ticks([false, false]), 1, "the thrust is a melee");
        assert_eq!(melee_ticks([true, false]), 1, "a left hold leaves the right's melee");
        assert_eq!(melee_ticks([false, true]), 0, "a right hold silences its own");
        // The grab-reload (left grip near the right grip) is the left
        // hand's: a left hold silences it, a right hold does not.
        let near = {
            let mut s = sample(0, 1, AT, true);
            s.hands = Some([hand([0.3, -0.3, -0.3], [0.0; 3]); 2]);
            s
        };
        let reload = |owned| {
            Admission::default()
                .step_masked(1, vec![near], owned)
                .fired
                .reload
        };
        assert!(reload([false; 2]));
        assert!(!reload([true, false]));
        assert!(reload([false, true]));
    }

    #[test]
    fn a_right_command_reads_the_right_grip_and_pose() {
        let mut s = sample(0, 1, AT, false);
        s.right_grip = true;
        let a = admit(1, s);
        let mut c = Commands::default();
        let left = c.make_side(Side::Left, 0, 1, &a, None);
        let right = c.make_side(Side::Right, 0, 1, &a, None);
        assert_eq!((left.edge, right.edge), (Edge::None, Edge::Press));
        assert_eq!(right.pose.p, [30, -30, -30], "the right hand's own pose");
    }

    #[test]
    fn a_claimed_swap_is_owned_reserved_and_released_with_the_hands_velocity() {
        let mut auth = Authority::default();
        let scene = Scene::new();
        let pose = |x: i32| QPose { p: [x, 0, 0], q: 0 };
        assert_eq!(
            auth.claim_swap(1, 0, Side::Right, BOX, (0, 1), pose(0), &scene),
            Ok(())
        );
        assert_eq!(auth.owner(0, Side::Right), Owner::Swap);
        assert_eq!(auth.owned(0), [false, true], "the right hand's gestures are silent");
        assert_eq!(
            auth.claim_swap(1, 0, Side::Left, BOX, (0, 1), pose(0), &scene),
            Err(Reason::Claimed),
            "one holder"
        );
        // The hand moves along +x for three ticks, then lets go.
        let mut released = None;
        for (t, grip) in [(2u64, true), (3, true), (4, true), (5, false)] {
            let c = Command {
                seat: 0,
                tick: t,
                seq: (0, t),
                hand: Side::Right,
                target: None,
                edge: if grip { Edge::None } else { Edge::Release },
                grip,
                pose: pose(10 * (t as i32 - 1).min(3)),
                valid: true,
            };
            released = auth.resolve(&[c], &scene).pop().map(|r| r.outcome).or(released);
        }
        let Some(Outcome::Released { target, velocity, gentle: false, .. }) = released else {
            panic!("released: {released:?}");
        };
        assert_eq!(target, Some(BOX));
        assert!(velocity[0] > 0.0 && velocity[0] <= MAX_RELEASE_SPEED, "{velocity:?}");
        assert_eq!(auth.owner(0, Side::Right), Owner::Free);
    }

    #[test]
    fn a_swap_of_a_stale_weapon_is_refused_and_an_expired_hold_lets_go_gently() {
        let mut auth = Authority::default();
        let scene = Scene::new();
        let stale = Target { datum: 7, generation: 1 };
        assert_eq!(
            auth.claim_swap(1, 0, Side::Right, stale, (0, 1), QPose::default(), &scene),
            Err(Reason::Stale)
        );
        assert_eq!(auth.owner(0, Side::Right), Owner::Free);
        auth.claim_swap(2, 0, Side::Right, BOX, (0, 2), QPose::default(), &scene)
            .unwrap();
        let rec = auth.expire(10, 0, Side::Right).unwrap();
        assert_eq!(
            rec.outcome,
            Outcome::Released { target: Some(BOX), velocity: [0.0; 3], spin: [0.0; 3], gentle: true }
        );
        assert_eq!(auth.expire(11, 0, Side::Right), None, "free hands expire nothing");
        // The reservation went with it.
        assert_eq!(
            auth.claim_swap(12, 0, Side::Left, BOX, (0, 3), QPose::default(), &scene),
            Ok(())
        );
    }
    #[test]
    fn a_second_command_in_a_tick_sees_the_same_edge() {
        let mut cmds = Commands::default();
        let adm = admit(1, sample(0, 1, AT, true));
        let a = cmds.make(0, 1, &adm, Some(BOX));
        let b = cmds.make(0, 1, &adm, None);
        assert_eq!((a.edge, b.edge), (Edge::Press, Edge::Press));
        let held = cmds.make(0, 2, &admit(2, sample(0, 2, AT, true)), None);
        assert_eq!(held.edge, Edge::None, "the next tick is a level again");
    }

    #[test]
    fn one_hand_is_held_by_one_owner_and_a_refusal_leaves_it_to_the_next() {
        let mut auth = Authority::default();
        let adm = admit(1, sample(0, 1, AT, true));
        let mut cmds = Commands::default();
        // The first feature (swap) has nothing to grab; the hand stays open.
        let none = cmds.make(0, 1, &adm, None);
        let r = auth.resolve_for(&[Owner::Swap], &[none], &Scene::new());
        assert_eq!(r[0].outcome, Outcome::Rejected(Reason::NoTarget));
        // The second (biped) takes it the same tick.
        let with = cmds.make(0, 1, &adm, Some(BOX));
        let r = auth.resolve_for(&[Owner::Biped], &[with], &Scene::new());
        assert!(matches!(r[0].outcome, Outcome::Accepted { owner: Owner::Biped, .. }));
        // A third that also has a target is turned away: the hand is held.
        let other = Target { datum: 8, generation: 1 };
        let late = cmds.make(0, 1, &adm, Some(other));
        assert!(auth.resolve_for(&[Owner::Swap], &[late], &Scene::new()).is_empty());
        assert_eq!(auth.owner(0, Side::Left), Owner::Biped);
        // Its release is the owner's alone, and so is an expiry.
        assert!(auth.expire_for(&[Owner::Swap], 2, 0, Side::Left).is_none());
        assert!(auth.expire_for(&[Owner::Biped], 2, 0, Side::Left).is_some());
    }

    // The release fit.

    fn hand_with(poses: &[(u64, [f32; 3], [f32; 4])]) -> HandState {
        HandState {
            history: poses
                .iter()
                .map(|(t, p, q)| {
                    let k = QPose::new(*p, *q);
                    (*t, k.p, k.q)
                })
                .collect(),
            ..HandState::default()
        }
    }

    const ID: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

    #[test]
    fn a_lob_reads_its_steady_speed() {
        // 3 m/s along +x, 10 cm a tick, five ticks.
        let h = hand_with(&(0..5).map(|t| (t as u64, [0.1 * t as f32, 0.0, 0.0], ID)).collect::<Vec<_>>());
        let v = h.velocity();
        assert!((v[0] - 3.0).abs() < 0.05, "{v:?}");
        assert!(v[1].abs() < 1e-6 && v[2].abs() < 1e-6);
    }

    #[test]
    fn a_flick_reads_its_last_strokes_not_the_whole_windows_mean() {
        // Slow for three ticks (0.3 m/s), then 9 m/s over the last two.
        let xs = [0.0, 0.01, 0.02, 0.17, 0.32];
        let h = hand_with(&xs.iter().enumerate().map(|(t, x)| (t as u64, [*x, 0.0, 0.0], ID)).collect::<Vec<_>>());
        let v = h.velocity()[0];
        let mean = (0.32 - 0.0) / (4.0 / 30.0);
        assert!(v > mean, "{v} against the mean {mean}");
        assert!(v < 9.0, "a fit, not the last delta: {v}");
    }

    #[test]
    fn noisy_samples_do_not_swing_the_fit() {
        // 4 m/s up with a centimetre of jitter: the last delta alone would
        // read 4.0 +/- 0.3 each way; the fit stays within 0.25.
        let jitter = [0.01, -0.01, 0.01, -0.01, 0.01];
        let h = hand_with(
            &(0..5)
                .map(|t| (t as u64, [0.0, 0.0, 4.0 / 30.0 * t as f32 + jitter[t]], ID))
                .collect::<Vec<_>>(),
        );
        let v = h.velocity()[2];
        assert!((v - 4.0).abs() < 0.25, "{v}");
    }

    #[test]
    fn a_lone_pose_or_one_tick_gives_no_velocity_and_a_fast_hand_is_capped() {
        assert_eq!(hand_with(&[(3, [0.0; 3], ID)]).velocity(), [0.0; 3]);
        let h = hand_with(&[(0, [0.0; 3], ID), (1, [1.0, 0.0, 0.0], ID)]);
        assert!((h.velocity()[0] - MAX_RELEASE_SPEED).abs() < 1e-4);
    }

    #[test]
    fn the_fit_is_the_same_bits_every_time() {
        let poses: Vec<_> = (0..5).map(|t| (t as u64, [0.13 * t as f32, 0.07 * (t * t) as f32, 0.02], ID)).collect();
        let a = hand_with(&poses);
        let b = hand_with(&poses);
        assert_eq!(a.velocity().map(f32::to_bits), b.velocity().map(f32::to_bits));
        assert_eq!(a.spin().map(f32::to_bits), b.spin().map(f32::to_bits));
    }

    #[test]
    fn a_turning_hand_reads_its_spin_about_the_axis() {
        // 3 rad/s about +z (0.1 rad a tick): q = (0, 0, sin(a/2), cos(a/2)).
        let poses: Vec<_> = (0..5)
            .map(|t| {
                let a = 0.1 * t as f32;
                (t as u64, [0.0; 3], [0.0, 0.0, (a / 2.0).sin(), (a / 2.0).cos()])
            })
            .collect();
        let s = hand_with(&poses).spin();
        assert!((s[2] - 3.0).abs() < 0.15, "{s:?}");
        assert!(s[0].abs() < 0.05 && s[1].abs() < 0.05, "{s:?}");
        assert_eq!(hand_with(&[(0, [0.0; 3], ID)]).spin(), [0.0; 3]);
    }
}
