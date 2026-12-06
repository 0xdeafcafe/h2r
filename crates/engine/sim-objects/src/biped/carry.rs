//! A living biped held and thrown by a hand (docs/extensions/game/vr-grunt-carry.md):
//! the carried and airborne state of one live actor, driven only by the
//! hand commands the input authority admitted (`input::hand_command`).
//!
//! | Phase | Each tick | Ends |
//! |---|---|---|
//! | [`Phase::Held`] | the body closes [`FOLLOW`] of the gap to the hand's anchor point, at most [`MAX_STEP`], swept: a wall or the floor stops it at contact, and the rest of the move slides along the surface once | a release ([`Carries::release`]) |
//! | [`Phase::Airborne`] | gravity, then the swept move; a wall takes the velocity's part into it; a thrown body's spin turns it ([`Effect::Tumble`]) | contact with ground below: [`Effect::Land`] (then [`Effect::Upright`] after a tumble) |
//! | [`Phase::Settling`] | waits for [`SETTLE_TICKS`] grounded ticks | [`Effect::Resume`] |
//!
//! Before any of it, a biped that died is handed to the corpse path
//! ([`Effect::Corpse`]) and one that is gone is forgotten ([`Effect::Gone`]).
//!
//! The machine moves the body only: it has no way to name a projectile.
//! A plasma stuck to the biped rides it as the parent's child
//! (`+0x14` parent, `+0x18` node), keeps its owner and runs its own timers
//! in the projectile step (`projectile_step`, `advance_timers`); a grenade
//! the unit holds is its unit's to release. Nothing here mints, arms or
//! restarts a fuse.
//!
//! Everything is in world units and seconds; a hand velocity comes in m/s
//! and is scaled by the canonical [`METRES_PER_UNIT`], never the render's
//! world scale. The state is a few words ([`Carries::save`]) a snapshot
//! carries beside the authority's.

use std::collections::BTreeMap;

/// A position, a velocity or a normal, world units.
pub type V = [f32; 3];

/// The gameplay scale: metres in a world unit.
pub const METRES_PER_UNIT: f32 = 3.048;
/// Game ticks a second.
pub const TICKS_PER_SECOND: f32 = 30.0;
/// The fastest a throw leaves the hand, m/s: an overarm throw is 8 to 12
/// for a person. The default of [`Throw::cap_mps`].
pub const THROW_CAP: f32 = 10.0;
/// A release slower than this (m/s) lowers the body: no hand velocity.
pub const DROP_UNDER: f32 = 0.6;
/// The part of the gap to the hand's anchor point a held body closes each
/// tick: the body lags and hangs under the grip.
pub const FOLLOW: f32 = 0.5;
/// The farthest a held body moves in one tick, world units (0.6 m).
pub const MAX_STEP: f32 = 0.6 / METRES_PER_UNIT;
/// Grounded ticks after a landing before the actor resumes.
pub const SETTLE_TICKS: u8 = 3;
/// The longest flight, ticks: past it the body is handed back as landed.
pub const MAX_AIR_TICKS: u16 = 10 * 30;
/// A contact normal at least this upright is ground.
pub const GROUND_NORMAL_Z: f32 = 0.7;

/// Where a carried body is in its life.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// In `seat`'s hand.
    Held { seat: u8 },
    /// Thrown or dropped: its velocity (world units a second) and the
    /// ticks it has flown.
    Airborne { velocity: V, ticks: u16 },
    /// Landed; consecutive grounded ticks so far.
    Settling { ticks: u8 },
}

/// One carried biped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Carry {
    pub biped: u32,
    pub generation: u16,
    /// The harness point's offset from the body's origin, world units: the
    /// hand holds the body there.
    pub anchor: V,
    /// The body's origin, the last clear pose.
    pub at: V,
    pub phase: Phase,
    /// The tick of the grab.
    pub grabbed: u64,
    /// The turning of a thrown body, rad/s, world frame; zero held.
    pub spin: V,
}

/// What the world says about a biped now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Life {
    Alive,
    Dead,
    Gone,
}

/// A swept move's end: the clear point reached and, when it stopped
/// short, the surface's normal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub at: V,
    pub normal: Option<V>,
}

/// The sim's answers; the live side is `game::grunt_carry_glue`.
pub trait Space {
    fn life(&self, biped: u32) -> Life;
    /// Sweeps `biped`'s bounded body from `from` to `to` against the BSP
    /// and the other objects.
    fn sweep(&self, biped: u32, from: V, to: V) -> Contact;
    /// Whether `biped` stands on stable ground now.
    fn grounded(&self, biped: u32) -> bool;
    /// World units a second squared.
    fn gravity(&self) -> f32;
}

/// What the glue does to the sim for a tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect {
    /// The actor keeps its health, scripts, damage and a committed
    /// grenade release, but no locomotion and no new attack.
    Suspend { biped: u32 },
    /// The body's origin and velocity (world units a second) this tick.
    Place { biped: u32, at: V, velocity: V },
    /// Ground contact: the body is left at `at` with `velocity`, and the
    /// biped's own landing and fall impact (`0xe4d90`) take it, once.
    Land { biped: u32, at: V, velocity: V },
    /// The body tumbles: turn its facing by `turn` (a rotation vector,
    /// radians, world frame) this tick. Only a throw with spin makes it.
    Tumble { biped: u32, turn: V },
    /// Ground contact after a tumble: stand the body upright, keeping its
    /// heading.
    Upright { biped: u32 },
    /// On stable ground: the actor's locomotion and attacks are back.
    Resume { biped: u32 },
    /// Died: the corpse path owns the body; the machine forgets it.
    Corpse { biped: u32 },
    /// Deleted: forgotten.
    Gone { biped: u32 },
}

/// Every carried biped, by datum.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Carries {
    list: BTreeMap<u32, Carry>,
}

fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: V, s: f32) -> V {
    a.map(|v| v * s)
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn length(a: V) -> f32 {
    dot(a, a).sqrt()
}

/// How a release becomes a flight: the tunables of
/// `frame_types::vr_tuning::GruntThrow`, as plain numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Throw {
    /// The fastest the hand's part of a throw is, m/s.
    pub cap_mps: f32,
    /// The hand's speed is multiplied by this before the cap.
    pub gain: f32,
    /// The hand's turning is multiplied by this, then capped at `spin_cap`
    /// (rad/s).
    pub spin_gain: f32,
    pub spin_cap: f32,
    /// The assist's cone (degrees), the share of the angle to a target it
    /// bends by, and the most it ever bends (degrees). A zero cone, strength
    /// or maximum turns it off.
    pub assist_cone_deg: f32,
    pub assist_strength: f32,
    pub assist_max_deg: f32,
    /// A target farther than this from the body (metres) is not one.
    pub assist_range_m: f32,
}

impl Default for Throw {
    fn default() -> Self {
        Self {
            cap_mps: THROW_CAP,
            gain: 1.0,
            spin_gain: 1.0,
            spin_cap: 14.0,
            assist_cone_deg: 12.0,
            assist_strength: 0.5,
            assist_max_deg: 6.0,
            assist_range_m: 25.0,
        }
    }
}

/// A release's velocity in world units a second: the hand's world-frame
/// velocity `hand` (m/s, the fit of the last accepted poses) capped at
/// [`THROW_CAP`] and added once to the carrier's `carrier` (world units a
/// second); `None` under [`DROP_UNDER`], a drop. No assist.
pub fn throw_velocity(hand: V, carrier: V) -> Option<V> {
    throw_with(hand, carrier, &Throw::default(), [0.0; 3], &[])
}

/// [`throw_velocity`] with `throw`'s gain, cap and assist: the hand's part is
/// scaled by `gain`, capped at `cap_mps`, turned toward the best of
/// `targets` (world points, from `from`, both world units) by [`assist`],
/// then divided by the gameplay scale and added to `carrier`.
pub fn throw_with(hand: V, carrier: V, throw: &Throw, from: V, targets: &[V]) -> Option<V> {
    let speed = length(hand);
    if !speed.is_finite() || speed < DROP_UNDER {
        return None;
    }
    let want = (speed * throw.gain).min(throw.cap_mps);
    let hand = scale(hand, want / speed);
    let range = throw.assist_range_m / METRES_PER_UNIT;
    let near: Vec<V> = targets
        .iter()
        .copied()
        .filter(|t| length(sub(*t, from)) <= range)
        .collect();
    let hand = assist(
        hand,
        from,
        &near,
        throw.assist_cone_deg,
        throw.assist_strength,
        throw.assist_max_deg,
    );
    Some(add(carrier, scale(hand, 1.0 / METRES_PER_UNIT)))
}

/// Bends `velocity`'s direction toward the `targets` point nearest to its
/// line from `from`: the one whose direction is within `cone_deg` of the
/// velocity and the smallest angle off it (ties to the earlier). The bend is
/// `strength` of that angle, at most `max_deg`, so never past the target and
/// never more than `max_deg`; the speed is kept. A velocity with no such
/// target, a zero cone, strength or maximum, or a non-finite input comes back
/// as it was.
pub fn assist(velocity: V, from: V, targets: &[V], cone_deg: f32, strength: f32, max_deg: f32) -> V {
    let speed = length(velocity);
    if !(speed > 1e-6) || !(cone_deg > 0.0 && strength > 0.0 && max_deg > 0.0) {
        return velocity;
    }
    let dir = scale(velocity, 1.0 / speed);
    let cone = cone_deg.to_radians();
    let mut best: Option<(f32, V)> = None;
    for &t in targets {
        let to = sub(t, from);
        let d = length(to);
        if !(d > 1e-6) {
            continue;
        }
        let to = scale(to, 1.0 / d);
        let angle = dot(dir, to).clamp(-1.0, 1.0).acos();
        if angle <= cone && best.is_none_or(|(a, _)| angle < a) {
            best = Some((angle, to));
        }
    }
    let Some((angle, to)) = best else {
        return velocity;
    };
    let bend = (angle * strength.min(1.0)).min(max_deg.to_radians());
    // The unit vector from `dir` toward `to`, perpendicular to `dir`.
    let side = sub(to, scale(dir, dot(dir, to)));
    let side_len = length(side);
    if !(side_len > 1e-6) || !(bend > 0.0) {
        return velocity;
    }
    let side = scale(side, 1.0 / side_len);
    let bent = add(scale(dir, bend.cos()), scale(side, bend.sin()));
    scale(bent, speed)
}

/// A release's spin in rad/s, world frame: the hand's turning scaled by
/// `spin_gain` and capped at `spin_cap`; zero if it is not finite.
pub fn throw_spin(hand_spin: V, throw: &Throw) -> V {
    let r = length(hand_spin);
    if !r.is_finite() {
        return [0.0; 3];
    }
    let want = (r * throw.spin_gain).min(throw.spin_cap);
    if r > 1e-6 {
        scale(hand_spin, want / r)
    } else {
        [0.0; 3]
    }
}

/// `v` turned by the rotation vector `turn` (radians), Rodrigues.
pub fn rotate(v: V, turn: V) -> V {
    let angle = length(turn);
    if !(angle > 1e-9) {
        return v;
    }
    let k = scale(turn, 1.0 / angle);
    let (s, c) = angle.sin_cos();
    let kxv = [
        k[1] * v[2] - k[2] * v[1],
        k[2] * v[0] - k[0] * v[2],
        k[0] * v[1] - k[1] * v[0],
    ];
    add(add(scale(v, c), scale(kxv, s)), scale(k, dot(k, v) * (1.0 - c)))
}

impl Carries {
    pub fn get(&self, biped: u32) -> Option<&Carry> {
        self.list.get(&biped)
    }

    /// The biped `seat`'s hand holds.
    pub fn held_by(&self, seat: u8) -> Option<&Carry> {
        self.list.values().find(|c| c.phase == Phase::Held { seat })
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Carry> {
        self.list.values()
    }

    /// An accepted grab of `biped` at the body's origin `at`. Refused
    /// (empty) when the biped is already carried.
    pub fn grab(
        &mut self,
        tick: u64,
        seat: u8,
        biped: u32,
        generation: u16,
        anchor: V,
        at: V,
    ) -> Vec<Effect> {
        if self.list.contains_key(&biped) || self.held_by(seat).is_some() {
            return Vec::new();
        }
        self.list.insert(
            biped,
            Carry {
                biped,
                generation,
                anchor,
                at,
                phase: Phase::Held { seat },
                grabbed: tick,
                spin: [0.0; 3],
            },
        );
        vec![Effect::Suspend { biped }]
    }

    /// `seat` let go: with the hand's velocity (m/s, world frame) and the
    /// carrier's (world units a second), or gently (a tracking loss, no
    /// hand velocity). A drop starts from the last clear pose at rest. The
    /// default [`Throw`], no spin, no assist.
    pub fn release(&mut self, seat: u8, hand: V, carrier: V, gentle: bool) -> Option<u32> {
        self.release_with(seat, hand, [0.0; 3], carrier, gentle, &Throw::default(), &[])
    }

    /// [`Carries::release`] with the hand's turning `hand_spin` (rad/s, world
    /// frame), `throw`'s numbers and the world points of the hostiles the
    /// assist may bend toward (aimed from the body's harness).
    #[allow(clippy::too_many_arguments)]
    pub fn release_with(
        &mut self,
        seat: u8,
        hand: V,
        hand_spin: V,
        carrier: V,
        gentle: bool,
        throw: &Throw,
        targets: &[V],
    ) -> Option<u32> {
        let c = self
            .list
            .values_mut()
            .find(|c| c.phase == Phase::Held { seat })?;
        let velocity = if gentle {
            None
        } else {
            throw_with(hand, carrier, throw, add(c.at, c.anchor), targets)
        };
        c.spin = if velocity.is_some() {
            throw_spin(hand_spin, throw)
        } else {
            [0.0; 3]
        };
        c.phase = Phase::Airborne {
            velocity: velocity.unwrap_or([0.0; 3]),
            ticks: 0,
        };
        Some(c.biped)
    }

    /// The carrier died, left on foot or the level changed: the held body
    /// drops where it is.
    pub fn drop_seat(&mut self, seat: u8) -> Option<u32> {
        self.release(seat, [0.0; 3], [0.0; 3], true)
    }

    /// Forgets everything (a new level, a restored tick re-derives).
    pub fn clear(&mut self) {
        self.list.clear();
    }

    /// One tick. `hand(seat)` is where the seat's hand's grip is in the
    /// world this tick (`None`: the hand's last pose is frozen, the body
    /// holds). Effects come out in datum order.
    pub fn step(&mut self, space: &dyn Space, hand: &dyn Fn(u8) -> Option<V>) -> Vec<Effect> {
        let mut out = Vec::new();
        let tl = 1.0 / TICKS_PER_SECOND;
        self.list.retain(|_, c| {
            match space.life(c.biped) {
                Life::Alive => {}
                Life::Dead => {
                    out.push(Effect::Corpse { biped: c.biped });
                    return false;
                }
                Life::Gone => {
                    out.push(Effect::Gone { biped: c.biped });
                    return false;
                }
            }
            match c.phase {
                Phase::Held { seat } => {
                    let Some(h) = hand(seat) else {
                        out.push(Effect::Place {
                            biped: c.biped,
                            at: c.at,
                            velocity: [0.0; 3],
                        });
                        return true;
                    };
                    let want = sub(h, c.anchor);
                    let mut step = scale(sub(want, c.at), FOLLOW);
                    let len = length(step);
                    if len > MAX_STEP {
                        step = scale(step, MAX_STEP / len);
                    }
                    let to = add(c.at, step);
                    let mut hit = space.sweep(c.biped, c.at, to);
                    if let Some(n) = hit.normal {
                        // One slide along the surface: dragged along the
                        // floor, the feet stay down; against a wall it
                        // stops at contact and moves along it.
                        let rest = sub(to, hit.at);
                        let along = sub(rest, scale(n, dot(rest, n)));
                        if length(along) > 1e-6 {
                            hit = space.sweep(c.biped, hit.at, add(hit.at, along));
                        }
                    }
                    let velocity = scale(sub(hit.at, c.at), TICKS_PER_SECOND);
                    c.at = hit.at;
                    out.push(Effect::Place {
                        biped: c.biped,
                        at: c.at,
                        velocity,
                    });
                    true
                }
                Phase::Airborne {
                    mut velocity,
                    ticks,
                } => {
                    velocity[2] -= space.gravity() * tl;
                    let to = add(c.at, scale(velocity, tl));
                    let hit = space.sweep(c.biped, c.at, to);
                    c.at = hit.at;
                    match hit.normal {
                        Some(n) if n[2] >= GROUND_NORMAL_Z => {
                            out.push(Effect::Land {
                                biped: c.biped,
                                at: c.at,
                                velocity,
                            });
                            if std::mem::take(&mut c.spin) != [0.0; 3] {
                                out.push(Effect::Upright { biped: c.biped });
                            }
                            c.phase = Phase::Settling { ticks: 0 };
                            return true;
                        }
                        Some(n) => {
                            // A wall: the velocity loses its part into it.
                            let into = dot(velocity, n);
                            if into < 0.0 {
                                velocity = sub(velocity, scale(n, into));
                            }
                        }
                        None => {}
                    }
                    let ticks = ticks.saturating_add(1);
                    if ticks >= MAX_AIR_TICKS {
                        out.push(Effect::Land {
                            biped: c.biped,
                            at: c.at,
                            velocity,
                        });
                        if std::mem::take(&mut c.spin) != [0.0; 3] {
                            out.push(Effect::Upright { biped: c.biped });
                        }
                        c.phase = Phase::Settling { ticks: 0 };
                    } else {
                        out.push(Effect::Place {
                            biped: c.biped,
                            at: c.at,
                            velocity,
                        });
                        if c.spin != [0.0; 3] {
                            out.push(Effect::Tumble {
                                biped: c.biped,
                                turn: scale(c.spin, tl),
                            });
                        }
                        c.phase = Phase::Airborne { velocity, ticks };
                    }
                    true
                }
                Phase::Settling { ticks } => {
                    let ticks = if space.grounded(c.biped) {
                        ticks + 1
                    } else {
                        0
                    };
                    if ticks >= SETTLE_TICKS {
                        out.push(Effect::Resume { biped: c.biped });
                        return false;
                    }
                    c.phase = Phase::Settling { ticks };
                    true
                }
            }
        });
        out
    }

    /// The state as bytes, for a snapshot: per carry the datum, the
    /// generation, the anchor, the origin, the phase, the grab tick and the spin.
    pub fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend((self.list.len() as u32).to_le_bytes());
        for c in self.list.values() {
            out.extend(c.biped.to_le_bytes());
            out.extend(c.generation.to_le_bytes());
            c.anchor
                .iter()
                .chain(&c.at)
                .for_each(|v| out.extend(v.to_le_bytes()));
            let (kind, seat, v, n) = match c.phase {
                Phase::Held { seat } => (0u8, seat, [0.0; 3], 0u16),
                Phase::Airborne { velocity, ticks } => (1, 0, velocity, ticks),
                Phase::Settling { ticks } => (2, 0, [0.0; 3], u16::from(ticks)),
            };
            out.extend([kind, seat]);
            v.iter().for_each(|x| out.extend(x.to_le_bytes()));
            out.extend(n.to_le_bytes());
            out.extend(c.grabbed.to_le_bytes());
            c.spin.iter().for_each(|x| out.extend(x.to_le_bytes()));
        }
        out
    }

    /// [`Carries::save`]'s bytes back; `None` for bytes it did not write.
    pub fn load(bytes: &[u8]) -> Option<Self> {
        let mut r = bytes;
        let mut take = |n: usize| -> Option<&[u8]> {
            let (a, b) = r.split_at_checked(n)?;
            r = b;
            Some(a)
        };
        let u32_ = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap());
        let n = u32_(take(4)?);
        let mut list = BTreeMap::new();
        for _ in 0..n {
            let biped = u32_(take(4)?);
            let generation = u16::from_le_bytes(take(2)?.try_into().ok()?);
            let mut f = [0.0f32; 6];
            for x in &mut f {
                *x = f32::from_bits(u32_(take(4)?));
            }
            let kind = take(2)?;
            let (kind, seat) = (kind[0], kind[1]);
            let mut v = [0.0f32; 3];
            for x in &mut v {
                *x = f32::from_bits(u32_(take(4)?));
            }
            let ticks = u16::from_le_bytes(take(2)?.try_into().ok()?);
            let grabbed = u64::from_le_bytes(take(8)?.try_into().ok()?);
            let mut spin = [0.0f32; 3];
            for x in &mut spin {
                *x = f32::from_bits(u32_(take(4)?));
            }
            let phase = match kind {
                0 => Phase::Held { seat },
                1 => Phase::Airborne { velocity: v, ticks },
                2 => Phase::Settling {
                    ticks: u8::try_from(ticks).ok()?,
                },
                _ => return None,
            };
            let carry = Carry {
                biped,
                generation,
                anchor: [f[0], f[1], f[2]],
                at: [f[3], f[4], f[5]],
                phase,
                grabbed,
                spin,
            };
            list.insert(biped, carry);
        }
        r.is_empty().then_some(Self { list })
    }
}

#[cfg(test)]
mod tests;
