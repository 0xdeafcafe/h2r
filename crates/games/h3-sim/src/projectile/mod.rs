//! Halo 3's grenade projectiles on top of Halo 2's projectile step
//! (docs/games/h3/weapon-sim.md, slice 7): the spike's drag and attach, and
//! the firebomb's detonation offset, through the seam in
//! [`sim_objects::projectile_steps`].
//!
//! Close enough, not exact (owner rule): the sticking is Halo 2's plasma
//! grenade's (the hold the step sets), the children are Halo 2's effect
//! spawning moved to the `projection_offset` point. The XEX's own attach and
//! drag code is unread, so the formulas here are this port's reading of the
//! `brute_grenade` numbers (mark D in the slice 7 note); they are in
//! [`Spike`] and [`Firebomb`], over plain numbers.
//!
//! | Block (`proj` extension, `h3_blocks` bit) | Used for |
//! |---|---|
//! | `brute_grenade` (bit 0) | [`Spike::drag`], [`Spike::attaches`], [`Spike::start_spin`], [`Spike::settle`] |
//! | `fire_bomb_grenade` (bit 1) | [`Firebomb::origin`] |

use std::sync::Arc;

use sim_objects::movement::MovementModel;
use sim_objects::projectile_steps::{
    Contact, Detonation, Drag, Flight, Frame, Fuse, ProjectileStep, ProjectileStepHost, Settle, Stick, Tick, Unported, Vec3,
};
use sim_tags::formats::TagFormat;
use sim_tags::generated::Proj;

use self::state::ProjectileState;

pub mod state;
#[cfg(test)]
mod tests;

/// `h3_blocks` bits.
pub const BRUTE_GRENADE: u32 = 1;
pub const FIRE_BOMB: u32 = 2;

/// The step's gap when the host has no `proj` record for the definition.
pub const NO_DEFINITION: Unported = "the host holds no proj record for the projectile's definition";

/// The step's gap when the host has no `H3` store behind it.
pub const NO_STORE: Unported = "the host holds no H3 store for the projectile's state";

/// `proj` flags bit 2: the timer runs out `timer` seconds after the
/// projectile attaches.
pub const MAX_TIME_IF_ATTACHED: u32 = 1 << 2;

/// A projectile moving less than this far in a tick (world units) is at
/// rest, and it must stay so for [`REST_TICKS`] ticks.
pub const REST_STEP: f32 = 0.001;
pub const REST_TICKS: u32 = 2;

/// The `brute_grenade` block's numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spike {
    pub min_spin: f32,
    pub max_spin: f32,
    pub settle_spin: f32,
    pub spin_damping: f32,
    pub drag_angle_k: f32,
    pub drag_speed_k: f32,
    pub drag_exponent: f32,
    pub sample_radius: f32,
    pub attach_k: f32,
    pub attach_s: f32,
    pub attach_e: f32,
    pub attach_damping: f32,
}

impl Spike {
    /// The block of a projectile, `None` when the source had none.
    pub fn of(p: &Proj) -> Option<Spike> {
        (p.h3_blocks & BRUTE_GRENADE != 0).then_some(Spike {
            min_spin: p.brute_grenade_minimum_angular_velocity,
            max_spin: p.brute_grenade_maximum_angular_velocity,
            settle_spin: p.brute_grenade_spin_angular_velocity,
            spin_damping: p.brute_grenade_angular_damping,
            drag_angle_k: p.brute_grenade_drag_angle_k,
            drag_speed_k: p.brute_grenade_drag_speed_k,
            drag_exponent: p.brute_grenade_drag_exponent,
            sample_radius: p.brute_grenade_attach_sample_radius,
            attach_k: p.brute_grenade_attach_acceleration_k,
            attach_s: p.brute_grenade_attach_acceleration_s,
            attach_e: p.brute_grenade_attach_acceleration_e,
            attach_damping: p.brute_grenade_attach_acceleration_damping,
        })
    }

    /// Speed drag over `time`: the speed `s` changes by `drag_speed_k * s^e`
    /// per second (the block's k is negative, so it slows), never past zero.
    /// The direction is kept.
    pub fn drag_velocity(&self, v: Vec3, time: f32) -> Vec3 {
        let s = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if !(s > 0.0) {
            return v;
        }
        let along = if self.drag_exponent == 1.0 { s } else { s.powf(self.drag_exponent) };
        let next = (s + self.drag_speed_k * along * time).max(0.0);
        let scale = next / s;
        [v[0] * scale, v[1] * scale, v[2] * scale]
    }

    /// The nose's turn toward the velocity over `time`: the fraction
    /// `drag_angle_k * time` (at most all) of the angle between them.
    pub fn drag_turn(&self, forward: Vec3, v: Vec3, time: f32) -> f32 {
        let (fl, vl) = (len(forward), len(v));
        if !(fl > 0.0 && vl > 0.0) {
            return 0.0;
        }
        let cos = ((forward[0] * v[0] + forward[1] * v[1] + forward[2] * v[2]) / (fl * vl)).clamp(-1.0, 1.0);
        cos.acos() * (self.drag_angle_k * time).clamp(0.0, 1.0)
    }

    /// The spin in flight, rad/s: `roll` in `[0, 1]` (the spawn's draw)
    /// picks it between the block's bounds.
    pub fn start_spin(&self, roll: f32) -> f32 {
        self.min_spin + (self.max_spin - self.min_spin) * roll.clamp(0.0, 1.0)
    }

    /// The slow spin an attached spike settles with, `time` seconds after
    /// it attached: damped linearly to zero.
    pub fn settled_spin(&self, time: f32) -> f32 {
        self.settle_spin * (1.0 - self.spin_damping * time).max(0.0)
    }

    /// One settling step of an attached spike's angle error `err` (rad) with
    /// angular speed `omega`: the spring `min(k, s * err^e)` pulls the error
    /// to zero, damped by `attach_damping * omega`. Answers `(err, omega)`.
    pub fn settle(&self, err: f32, omega: f32, time: f32) -> (f32, f32) {
        if err == 0.0 && omega == 0.0 {
            return (0.0, 0.0);
        }
        let pull = (self.attach_s * err.abs().powf(self.attach_e)).min(self.attach_k);
        let accel = -pull * err.signum() - self.attach_damping * omega;
        let omega = omega + accel * time;
        let next = err + omega * time;
        if next * err < 0.0 {
            // Crossed zero this step: at rest.
            return (0.0, 0.0);
        }
        (next, omega)
    }

    /// Whether a hit sticks: the surface's response says `attach` and the
    /// hit is not on a protected player.
    pub fn attaches(&self, surface_attaches: bool, protected: bool) -> bool {
        surface_attaches && !protected
    }
}

/// The `fire_bomb_grenade` block's number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Firebomb {
    pub projection_offset: f32,
}

impl Firebomb {
    pub fn of(p: &Proj) -> Option<Firebomb> {
        (p.h3_blocks & FIRE_BOMB != 0).then_some(Firebomb { projection_offset: p.fire_bomb_projection_offset })
    }

    /// Where the detonation plays: `projection_offset` from the hit along
    /// the surface normal, or back along the velocity when the host did not
    /// read the normal; the position itself when neither is known.
    pub fn origin(&self, position: Vec3, velocity: Vec3, normal: Option<Vec3>) -> Vec3 {
        let dir = match normal {
            Some(n) if len(n) > 0.0 => unit(n),
            _ if len(velocity) > 0.0 => {
                let u = unit(velocity);
                [-u[0], -u[1], -u[2]]
            }
            _ => return position,
        };
        let o = self.projection_offset;
        [position[0] + dir[0] * o, position[1] + dir[1] * o, position[2] + dir[2] * o]
    }
}

/// When the detonation timer starts and when it is cut short (the `proj`
/// fields `detonation_timer_starts`, `minimum_velocity`, `timer` and flags
/// bit 2). The enum's values are Halo 2's: 0 immediately, 1 after the first
/// bounce, 2 when at rest, 3 after the first bounce off any surface.
///
/// `minimum_velocity` (E, `default.xex` `0x82341d94`, in the hit code just
/// after the bounce reflects the velocity): the squared speed it leaves
/// with, under `minimum_velocity` squared, detonates the projectile (the
/// object's state byte `+0x164` becomes 1) at that bounce, whatever the
/// timer's start rule. It is read at the bounce only, not on later ticks.
/// A firebomb (minimum 100, a world-units-a-second speed no throw reaches)
/// therefore detonates on its first hit. The code's other branch (a speed
/// under 0.3, `0x820009b4` is 0.09 squared) starts the timer by the rule
/// (1: flag 4, 2: flag `0x10`, 3: flag `0x800`) or detonates when the
/// timer's upper bound is 0. The XEX skips the test for one value of an
/// unnamed local (`r25` equal to 3); it is not carried (**S**).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timers {
    pub starts: u16,
    pub minimum_velocity: f32,
    /// The timer's upper bound, seconds.
    pub timer_max: f32,
    pub max_if_attached: bool,
}

impl Timers {
    pub fn of(p: &Proj) -> Timers {
        Timers {
            starts: p.detonation_timer_starts,
            minimum_velocity: p.minimum_velocity,
            timer_max: p.timer[1],
            max_if_attached: p.flags & MAX_TIME_IF_ATTACHED != 0,
        }
    }

    /// Whether the projectile has timer rules beyond Halo 2's immediate
    /// timer (and so keeps state).
    pub fn relevant(&self) -> bool {
        self.starts != 0 || self.max_if_attached || self.minimum_velocity > 0.0
    }

    /// One tick of the age timer, over the projectile's state `st` at
    /// `speed`: a hit's bounce that left it slower than `minimum_velocity`
    /// (read once, the tick after the hit), or an attached spike past the
    /// timer's upper bound, runs it out; not started yet holds it. Counts
    /// the tick in `st`.
    pub fn fuse(&self, st: &mut ProjectileState, speed: f32, time: f32) -> Fuse {
        if st.attached {
            st.attached_ticks += 1;
        }
        if speed * time < REST_STEP {
            st.rest_ticks += 1;
        } else {
            st.rest_ticks = 0;
        }
        if self.max_if_attached && st.attached && self.timer_max > 0.0 && st.attached_ticks as f32 * time >= self.timer_max {
            return Fuse::Now;
        }
        let fresh = std::mem::take(&mut st.fresh);
        if fresh && self.minimum_velocity > 0.0 && speed < self.minimum_velocity {
            return Fuse::Now;
        }
        let started = match self.starts {
            1 | 3 => st.bounced,
            2 => st.attached || st.rest_ticks >= REST_TICKS,
            _ => true,
        };
        if !started {
            return Fuse::Hold;
        }
        Fuse::Run
    }
}

/// The angle between two directions, radians.
pub fn angle_between(a: Vec3, b: Vec3) -> f32 {
    let (la, lb) = (len(a), len(b));
    if !(la > 0.0 && lb > 0.0) {
        return 0.0;
    }
    ((a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (la * lb)).clamp(-1.0, 1.0).acos()
}

fn len(v: Vec3) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn unit(v: Vec3) -> Vec3 {
    let l = len(v);
    [v[0] / l, v[1] / l, v[2] / l]
}

/// Halo 3's projectiles. The match's model is Halo 3's, as the weapons'.
pub struct Halo3Projectile;

fn proj(definition: u32, host: &mut dyn ProjectileStepHost) -> Result<Arc<Proj>, Unported> {
    host.projectile(definition).ok_or(NO_DEFINITION)
}

/// `point` in `frame`'s axes (forward, left, up; left is up crossed with
/// forward), the offset a stuck spike keeps from the object it hit.
pub fn local_in(frame: &Frame, point: Vec3) -> Vec3 {
    let left = cross(frame.up, frame.forward);
    let d = [point[0] - frame.position[0], point[1] - frame.position[1], point[2] - frame.position[2]];
    [dot(d, frame.forward), dot(d, left), dot(d, frame.up)]
}

/// The world point of `local` in `frame`: the inverse of [`local_in`].
pub fn world_of(frame: &Frame, local: Vec3) -> Vec3 {
    let left = cross(frame.up, frame.forward);
    [0, 1, 2].map(|i| frame.position[i] + frame.forward[i] * local[0] + left[i] * local[1] + frame.up[i] * local[2])
}

/// `dir` in `frame`'s axes: a direction, so the frame's position is not
/// taken. A spike stuck to an object keeps its settle direction this way,
/// so the nose turns with the object.
pub fn local_dir(frame: &Frame, dir: Vec3) -> Vec3 {
    let left = cross(frame.up, frame.forward);
    [dot(dir, frame.forward), dot(dir, left), dot(dir, frame.up)]
}

/// The world direction of `local` in `frame`: the inverse of [`local_dir`].
pub fn world_dir(frame: &Frame, local: Vec3) -> Vec3 {
    let left = cross(frame.up, frame.forward);
    [0, 1, 2].map(|i| frame.forward[i] * local[0] + left[i] * local[1] + frame.up[i] * local[2])
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `f` over the projectile's state, started with `spin` on its first step.
fn with_state<R>(
    host: &mut dyn ProjectileStepHost,
    handle: u32,
    spin: f32,
    f: impl FnOnce(&mut ProjectileState) -> R,
) -> Result<R, Unported> {
    let store = host.store(crate::store::KIND).ok_or(NO_STORE)?;
    let h3 = store.as_any_mut().and_then(|a| a.downcast_mut::<crate::H3Store>()).ok_or(NO_STORE)?;
    Ok(f(h3.projectile_mut(handle, || spin)))
}

impl ProjectileStep for Halo3Projectile {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }

    fn claims(&self, format: TagFormat) -> bool {
        crate::lookup::has_data(format)
    }

    fn drag(&self, definition: u32, flight: &Flight, host: &mut dyn ProjectileStepHost) -> Result<Option<Drag>, Unported> {
        let p = proj(definition, host)?;
        let Some(spike) = Spike::of(&p) else { return Ok(None) };
        let velocity = spike.drag_velocity(flight.velocity, flight.time);
        let turn = spike.drag_turn(flight.forward, velocity, flight.time);
        // The spawn's draw is kept in the projectile's state.
        let spin = spike.start_spin(ProjectileState::roll(flight.handle));
        let spin = with_state(host, flight.handle, spin, |st| st.spin)?;
        Ok(Some(Drag { velocity, turn, spin }))
    }

    fn stick(&self, definition: u32, contact: &Contact, host: &mut dyn ProjectileStepHost) -> Result<Option<Stick>, Unported> {
        let p = proj(definition, host)?;
        let (spike, timers) = (Spike::of(&p), Timers::of(&p));
        if spike.is_none() && !timers.relevant() {
            return Ok(None);
        }
        let sticks = spike.is_some_and(|s| s.attaches(contact.surface_attaches, contact.protected));
        let target = if len(contact.normal) > 0.0 {
            let n = unit(contact.normal);
            [-n[0], -n[1], -n[2]]
        } else {
            contact.forward
        };
        // The hit object's frame, read before the state is borrowed: a spike
        // that sticks to an object keeps its offset in that object's frame.
        // Its settle direction is kept in the same frame (`local_dir`).
        let anchor = contact
            .object
            .and_then(|o| host.object_frame(o).map(|f| (o, local_in(&f, contact.position), local_dir(&f, target))));
        with_state(host, contact.handle, 0.0, |st| {
            st.bounced = true;
            st.fresh = true;
            if sticks && !st.attached {
                st.attached = true;
                st.attached_ticks = 0;
                st.omega = 0.0;
                let (object, local, target) = anchor.unwrap_or((state::NO_OBJECT, [0.0; 3], target));
                st.target = target;
                st.object = object;
                st.local = local;
            }
        })?;
        Ok(spike.filter(|_| sticks).map(|s| Stick { spin: s.settled_spin(0.0) }))
    }

    fn detonation(
        &self,
        definition: u32,
        position: Vec3,
        velocity: Vec3,
        normal: Option<Vec3>,
        host: &mut dyn ProjectileStepHost,
    ) -> Result<Option<Detonation>, Unported> {
        let p = proj(definition, host)?;
        Ok(Firebomb::of(&p).map(|f| Detonation { origin: f.origin(position, velocity, normal) }))
    }

    fn fuse(&self, handle: u32, definition: u32, tick: &Tick, host: &mut dyn ProjectileStepHost) -> Result<Fuse, Unported> {
        let p = proj(definition, host)?;
        let timers = Timers::of(&p);
        if !timers.relevant() {
            return Ok(Fuse::Run);
        }
        with_state(host, handle, 0.0, |st| timers.fuse(st, tick.speed, tick.time))
    }

    fn follow(&self, handle: u32, definition: u32, host: &mut dyn ProjectileStepHost) -> Result<Option<Vec3>, Unported> {
        let p = proj(definition, host)?;
        if Spike::of(&p).is_none() {
            return Ok(None);
        }
        let held = with_state(host, handle, 0.0, |st| (st.attached && st.object != state::NO_OBJECT).then_some((st.object, st.local)))?;
        let Some((object, local)) = held else { return Ok(None) };
        // An object that is gone leaves the spike where it last was.
        Ok(host.object_frame(object).map(|f| world_of(&f, local)))
    }

    fn settle(
        &self,
        handle: u32,
        definition: u32,
        time: f32,
        forward: Vec3,
        host: &mut dyn ProjectileStepHost,
    ) -> Result<Option<Settle>, Unported> {
        let p = proj(definition, host)?;
        let Some(spike) = Spike::of(&p) else { return Ok(None) };
        // On an object, the target is in the object's frame: turn it to the
        // world with the object's frame now. An object that is gone keeps
        // the target as it was last seen.
        let object = with_state(host, handle, 0.0, |st| st.object)?;
        let frame = (object != state::NO_OBJECT).then(|| host.object_frame(object)).flatten();
        with_state(host, handle, 0.0, |st| {
            if !st.attached {
                return None;
            }
            let target = frame.as_ref().map_or(st.target, |f| world_dir(f, st.target));
            let err = angle_between(forward, target);
            let (next, omega) = spike.settle(err, st.omega, time);
            st.omega = omega;
            let roll = spike.settled_spin(st.attached_ticks as f32 * time) * time;
            Some(Settle { target, turn: err - next, roll })
        })
    }
}
