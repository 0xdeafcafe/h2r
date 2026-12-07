//! The projectile step `f8eb0` (slice K6 of docs/engine/sim-world/sim-world-design.md;
//! the update `f8de0` that calls it is `projectile::update`) as a typed
//! system over [`StepHost`]: no registers, no `runtime`. The body is the
//! [`ObjectRecord`] the kernel holds a copy of ([`ObjectCore`] and
//! [`ProjectilePart`] accessors), the definition a [`StepDef`], and every
//! guest function the step still calls is one awaited [`StepHost`] method.
//! A method that can write the body takes it by `&mut`: the live host
//! writes the copy to the guest before the call and adopts the guest's
//! body after it (`sim_bridge::sim_projectile`), so the kernel's copy and
//! the guest's are one value at every callout.
//!
//! Retail's order, one function in two halves:
//!
//! | Half | Where | Does |
//! |---|---|---|
//! | entry | `f8eb0..f9018` | the attachment (`fd410`, `17c880`, `16ba40`, `fd460`) unless flags bit 1; the age and arming timers |
//! | flight | `f9018..f97d9`, per sub-step while the tick's time lasts | the gate, the speed (x87 `fsqrt`), homing on the target, the acceleration along the forward vector, gravity, the range check, the new position |
//! | impact | `f97d9..f9fd2`, same sub-step | the collision `fc030`, a hit (`1ca9f0`, `faa60`, `1ca690`, at most ten a tick), the flyby test per local player, the orientation (from the velocity, or the spin), the new transform and velocity, the attachment's update |
//! | end | `f9fd2..` | by the state: detonation `fc330` or deletion `b8540`, or in network mode 4 the attachment refresh |
//!
//! **Floating point.** The scalar SSE of retail is `f32` arithmetic here,
//! in retail's operand order (every `f32` operation is the `ss` one on the
//! hosts this runs on; the bridge's `default_float_env` is the check). The x87
//! sequences run under the game thread's control word (53-bit precision,
//! round to nearest, all exceptions masked), where an operation on `f32`
//! operands is the `f64` operation: the speed is `fsqrt` of a `f64` sum
//! stored as `f32`; the turn's sine and cosine go through the `x87` model
//! ([`sin_cos`]), whose `fsin` and `fcos` are the CPU's.
//!
//! **Stack variables.** `xmm3` is zero at every use after the sub-step's
//! head, and `faa30` leaves `xmm2`, `xmm3`, `xmm4` as it found them (the
//! register-level body read them after the call); the kernel keeps those
//! values in locals, which is the same only if the callee does.

use guest_layout::Field;
use std::future::Future;
use x87::abi::{self as fp, X87Abi, arith_op, src_kind, unary_op};

use crate::object_core::ObjectCore;
use crate::projectile::flags;
use crate::projectile_part::ProjectilePart as P;
pub use crate::projectile_steps::{Detonation, Drag, Flight, Fuse, Settle, Stick, Tick};
use crate::table::ObjectRecord;

/// A velocity, a position or a direction.
pub type Vec3 = [f32; 3];

const NONE: u32 = u32::MAX;
/// The latch byte the update tests (body `+0xc1`, bit 0).
pub const LATCH_AT: usize = 0xc1;
/// Body `+0xc4`: passed to the flyby as it is.
pub const FLYBY_WORD_AT: usize = 0xc4;

/// The definition's bytes the step reads (up to `+0x198`).
pub const DEF_LEN: usize = 0x198;

/// A projectile's definition tag data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepDef(pub Vec<u8>);

impl StepDef {
    pub fn u32(&self, at: usize) -> u32 {
        u32::decode(&self.0[at..at + 4])
    }
    pub fn u16(&self, at: usize) -> u16 {
        u16::decode(&self.0[at..at + 2])
    }
    pub fn i16(&self, at: usize) -> i16 {
        i16::decode(&self.0[at..at + 2])
    }
    pub fn f32(&self, at: usize) -> f32 {
        f32::from_bits(self.u32(at))
    }
}

/// Definition offsets.
mod def {
    /// Flags: bit 0 aligns to the velocity, bit 6 turns the object toward
    /// its target, bit 8 homes without the ahead test.
    pub const FLAGS: usize = 0xbc;
    /// The kind that picks which flag arms the timers.
    pub const KIND: usize = 0xc0;
    /// Passed to the hit effect.
    pub const EFFECT: usize = 0xc2;
    pub const MAX_RANGE_ZERO: usize = 0xd8;
    /// The longest distance flown; zero for none.
    pub const MAX_RANGE: usize = 0xe0;
    /// The flyby's argument; none for no flyby.
    pub const FLYBY: usize = 0x13c;
    /// The gravity scales: body flags bit 3 clear, set.
    pub const GRAVITY: usize = 0x164;
    pub const GRAVITY_ALT: usize = 0x170;
    /// The acceleration's two ends and its two scales.
    pub const ACCEL_FROM: usize = 0x17c;
    pub const ACCEL_TO: usize = 0x180;
    pub const ACCEL_SCALE: usize = 0x18c;
    pub const ACCEL_GAIN: usize = 0x194;
}

/// The float constants retail reads from the image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Constants {
    pub one: f32,
    pub zero: f32,
    /// The squared-speed threshold the moved test uses.
    pub epsilon: f32,
    pub half: f32,
    /// What a hit's surface value is compared with.
    pub surface_limit: f32,
}

/// The target a homing lookup found: the byte of its body at `+0xaa` and
/// the word at `+0x13c`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub kind: u8,
    pub seat: u32,
}

/// The collision record `fc030` fills and the hit functions read: `0x4c`
/// bytes, of which the step names the fraction (`+4`), the surface value
/// (`+0x30`) and the word at `+0x40`. `+0x1c` is the location the
/// transform and the flyby take a pointer to; `+0x24` starts at all ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Collision(pub [u8; COLLISION_LEN]);

pub const COLLISION_LEN: usize = 0x4c;

impl Collision {
    pub fn new() -> Self {
        Collision([0; COLLISION_LEN])
    }
    pub fn fraction(&self) -> f32 {
        f32::decode(&self.0[0x4..0x8])
    }
    pub fn value(&self) -> f32 {
        f32::decode(&self.0[0x30..0x34])
    }
    pub fn surface(&self) -> u32 {
        u32::decode(&self.0[0x40..0x44])
    }
    /// The hit surface's material word (`+0x24`; all ones before a hit).
    pub fn material(&self) -> u16 {
        u16::decode(&self.0[0x24..0x26])
    }
    /// The hit surface's normal (`+0x28`); zero before a hit.
    pub fn normal(&self) -> Vec3 {
        [0x28, 0x2c, 0x30].map(|o| f32::decode(&self.0[o..o + 4]))
    }
    /// The record's hit type (`+0`): 4 for an object's collision model.
    pub fn kind(&self) -> u32 {
        u32::decode(&self.0[0..4])
    }
    /// The hit object's handle (`+0x40`), when the hit is on an object
    /// (type 4); a level hit writes all ones there.
    pub fn hit_object(&self) -> Option<u32> {
        let object = u32::decode(&self.0[0x40..0x44]);
        (self.kind() == 4 && object != NONE).then_some(object)
    }
    fn reset_marker(&mut self) {
        self.0[0x24..0x26].copy_from_slice(&[0xff, 0xff]);
    }
}

impl Default for Collision {
    fn default() -> Self {
        Self::new()
    }
}

/// The guest functions the step calls, answered by the caller: the live
/// host makes each one awaited guest call (`sim_bridge::sim_projectile`),
/// a test host answers in place. Registers each callee reads are the live
/// host's; the arguments here are what the callee is told.
pub trait StepHost {
    /// The body and the definition, as the guest holds them now.
    fn load(&mut self, object: u32) -> (ObjectRecord, StepDef);
    /// Writes the body back; the step's last act.
    fn store(&mut self, body: &ObjectRecord);
    fn constants(&self) -> Constants;
    /// The tick's length: `[game time]+4`.
    fn tick_length(&self) -> f32;
    /// The physics constants' gravity: `*[51e9c4]`.
    fn gravity(&self) -> f32;
    /// The network mode byte (`[game globals]+0xc`).
    fn network_mode(&self) -> u8;

    /// `fd410(object)`: the attachment handle, none for no attachment.
    fn attachment(&mut self, body: &mut ObjectRecord) -> impl Future<Output = u32> + Send;
    /// `17c880(handle)`.
    fn attachment_stop(&mut self, body: &mut ObjectRecord, handle: u32) -> impl Future<Output = ()> + Send;
    /// `16ba40(handle)` with the effect owner `[4ea944]`.
    fn attachment_free(&mut self, body: &mut ObjectRecord, handle: u32) -> impl Future<Output = ()> + Send;
    /// `fd460(object, handle)`.
    fn attachment_set(&mut self, body: &mut ObjectRecord, handle: u32) -> impl Future<Output = ()> + Send;
    /// `badc0(target, -1)`: the target's body facts, none for a target
    /// that is gone.
    fn lookup(&mut self, body: &mut ObjectRecord, target: u32) -> impl Future<Output = Option<Target>> + Send;
    /// `1e9700(argument)`: a scale, `xmm0`.
    fn engine_scale(&mut self, argument: u32) -> impl Future<Output = f32> + Send;
    /// `f87f0(object)`: the target's point.
    fn target_point(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = Vec3> + Send;
    /// `30bf0(&v)`: normalises in place, answers the length (`xmm0`).
    fn normalize(&mut self, v: Vec3) -> impl Future<Output = (Vec3, f32)> + Send;
    /// `b75a0(object, location, 0)` with the position (or none), the
    /// forward and the up in registers.
    fn set_transform(
        &mut self,
        body: &mut ObjectRecord,
        position: Option<Vec3>,
        forward: Vec3,
        up: Vec3,
        location: Option<&mut Collision>,
    ) -> impl Future<Output = ()> + Send;
    /// `faa30(object, state)` with `xmm0` = `argument`; answers `xmm0`.
    fn raise_state(&mut self, body: &mut ObjectRecord, state: u32, argument: f32) -> impl Future<Output = f32> + Send;
    /// `24590(&v)`: the length in `st(0)`, as the `f64` it holds under
    /// 53-bit precision.
    fn vector_length(&mut self, v: Vec3) -> impl Future<Output = f64> + Send;
    /// `fc030(&record)` with the new position in `edi`: whether it hit.
    fn collide(
        &mut self,
        body: &mut ObjectRecord,
        to: Vec3,
        record: &mut Collision,
    ) -> impl Future<Output = bool> + Send;
    /// `1ca9f0(object, record+0x40)`.
    fn hit_surface(&mut self, body: &mut ObjectRecord, word: u32) -> impl Future<Output = ()> + Send;
    /// `faa60(object, &record, &position, velocity_argument, count)` with
    /// the velocity in `eax`.
    fn hit(
        &mut self,
        body: &mut ObjectRecord,
        velocity: &mut Vec3,
        record: &mut Collision,
        position: &mut Vec3,
        velocity_argument: u32,
        count: i16,
    ) -> impl Future<Output = ()> + Send;
    /// `1ca690(object, &record+8, 2, effect, 1)`.
    fn hit_effect(
        &mut self,
        body: &mut ObjectRecord,
        record: &mut Collision,
        effect: u16,
    ) -> impl Future<Output = ()> + Send;
    /// `1897c0(player, word, definition_word, &location)` (the body's
    /// `+0xc4` and the definition's `+0x13c`) with the
    /// displacement in `edi` and the position in `ebx`: whether the
    /// player heard it.
    fn flyby(
        &mut self,
        body: &mut ObjectRecord,
        player: u32,
        displacement: Vec3,
        word: u32,
        definition_word: u32,
        location: &mut Collision,
    ) -> impl Future<Output = bool> + Send;
    /// `11d000(&out, &from)`: a vector perpendicular to `from`.
    fn perpendicular(&mut self, from: Vec3) -> impl Future<Output = Vec3> + Send;
    /// `b7740(object, &velocity, 0)`; the step reads the velocity after.
    fn set_velocity(&mut self, body: &mut ObjectRecord, velocity: &mut Vec3) -> impl Future<Output = ()> + Send;
    /// `1c4b00(object, 0, 1)` with the velocity in `ebx`.
    fn component_sync(&mut self, body: &mut ObjectRecord, velocity: &mut Vec3) -> impl Future<Output = ()> + Send;
    /// `b9b90(object)` with `dl` = 0, then `b7360` and `bba20`: the
    /// object moved and wakes.
    fn moved(&mut self, body: &mut ObjectRecord) -> impl Future<Output = ()> + Send;
    /// `17bbd0(handle, 0, elapsed)`.
    fn attachment_update(
        &mut self,
        body: &mut ObjectRecord,
        handle: u32,
        elapsed: f32,
    ) -> impl Future<Output = ()> + Send;
    /// `fc330(object, flag, time left)`.
    fn detonate(&mut self, body: &mut ObjectRecord, flag: bool, time_left: f32) -> impl Future<Output = ()> + Send;
    /// `b9d20(object)`.
    fn needs_refresh(&mut self, body: &mut ObjectRecord) -> impl Future<Output = bool> + Send;
    /// `bef30(object, 1, 0, 0, 0)`.
    fn attachment_refresh(&mut self, body: &mut ObjectRecord) -> impl Future<Output = ()> + Send;
    /// `b8b70()`.
    fn refresh_done(&mut self, body: &mut ObjectRecord) -> impl Future<Output = ()> + Send;
    /// `b8540(object)`: deletes the object. The body is gone after it.
    fn delete(&mut self, object: u32) -> impl Future<Output = ()> + Send;

    // The projectile seam (`crate::projectile_steps`): a game's additions to
    // the step. A host with no game's step answers `None` and Halo 2's step
    // runs as it is.

    /// Drag after gravity, for the body's definition.
    fn drag(&mut self, _body: &ObjectRecord, _flight: &Flight) -> Option<Drag> {
        None
    }
    /// Whether the hit just made sticks (held where it is).
    fn stick(&mut self, _body: &ObjectRecord, _velocity: Vec3, _record: &Collision) -> Option<Stick> {
        None
    }
    /// Where the end-state detonation plays.
    fn detonation(&mut self, _body: &ObjectRecord, _record: &Collision) -> Option<Detonation> {
        None
    }
    /// Where a held projectile that follows an object is carried this tick
    /// (world position); `None` holds it where it is.
    fn follow(&mut self, _body: &ObjectRecord) -> Option<Vec3> {
        None
    }
    /// The age timer's fuse this tick.
    fn fuse(&mut self, _body: &ObjectRecord, _tick: &Tick) -> Fuse {
        Fuse::Run
    }
    /// A held projectile's settling this tick.
    fn settle(&mut self, _body: &ObjectRecord, _time: f32) -> Option<Settle> {
        None
    }
}

/// The x87 control word the game thread runs under: 53-bit precision,
/// round to nearest, every exception masked.
pub const CONTROL_WORD: u16 = 0x027f;

fn machine() -> X87Abi {
    X87Abi { control: CONTROL_WORD, ..X87Abi::default() }
}

/// `fld [vx]; fld [vy]; fld [vz]` squared and summed, `fsqrt`, `fst`
/// (`f9099..f911d`): the speed.
pub fn speed(v: Vec3) -> f32 {
    let (x, y, z) = (f64::from(v[0]), f64::from(v[1]), f64::from(v[2]));
    ((x * x + y * y) + z * z).sqrt() as f32
}

/// The turn's sine and cosine (`f9299..f92fb`): `fld rate; fmul time;
/// fld st0; fsin; fstp; fcos; fstp`, each rounded to `f32`.
pub fn sin_cos(rate: f32, time: f32) -> (f32, f32) {
    let mut x = machine();
    fp::ld_f32(&mut x, rate.to_bits());
    fp::arith(&mut x, arith_op::MUL, 0, src_kind::F32, u64::from(time.to_bits()));
    fp::ld_st(&mut x, 0);
    fp::unary(&mut x, unary_op::SIN);
    let (_, s) = fp::st_f32(&x, 0);
    let sin = s.value;
    fp::store_commit(&mut x, s.status, true);
    fp::unary(&mut x, unary_op::COS);
    let (_, c) = fp::st_f32(&x, 0);
    (f32::from_bits(sin), f32::from_bits(c.value))
}

fn clamp01(x: f32, one: f32) -> f32 {
    // `comiss` against zero and one: below zero is zero, above one is one,
    // anything else (a NaN included) stays.
    if x < 0.0 {
        0.0
    } else if x > one {
        one
    } else {
        x
    }
}

/// The age and arming timers `f8f59..f9018`, once per step.
fn advance_timers(b: &mut ObjectRecord, def: &StepDef, k: &Constants) {
    let age = b.projectile_field(P::AGE) + b.projectile_field(P::AGE_STEP);
    b.set_projectile_field(P::STEPS, b.projectile_field(P::STEPS).wrapping_add(1));
    b.set_projectile_field(P::AGE, age);
    let body_flags = b.projectile_field(P::FLAGS);
    let armed = body_flags & flags::ARMING != 0;
    if !armed && body_flags & flags::ARMING_ON == 0 && !crate::projectile::kind_arms(def.i16(def::KIND), body_flags) {
        return;
    }
    if !armed {
        b.set_projectile_field(P::FLAGS, body_flags | flags::ARMING);
    }
    let arming = b.projectile_field(P::ARMING_RATE) + b.projectile_field(P::ARMING);
    b.set_projectile_field(P::ARMING, arming);
    // `comiss` against one: below, or unordered, stops here.
    if !(arming >= k.one) {
        return;
    }
    if b.projectile_field(P::STATE) < 1 {
        b.set_projectile_field(P::STATE, 1);
    }
}

/// `v` rotated about the unit `axis` by the angle whose sine and cosine
/// are given (Rodrigues' formula), in retail's operand order. The dot
/// product sums its three products in `order`: the turn toward the target
/// (`f9299..f93ca`) and the roll about the forward vector (`f9bbb`) sum
/// x, z, y; the spin (`f9cd3`) z, y, x.
fn rodrigues(v: Vec3, axis: Vec3, sin: f32, cos: f32, one: f32, order: [usize; 3]) -> Vec3 {
    let [ax, ay, az] = axis;
    let [vx, vy, vz] = v;
    let p = [ax * vx, ay * vy, az * vz];
    let dot = (p[order[0]] + p[order[1]]) + p[order[2]];
    let k = dot * (one - cos);
    let a = az * vy - vz * ay;
    let b = vz * ax - az * vx;
    let c = ay * vx - vy * ax;
    [(ax * k + cos * vx) - a * sin, (cos * vy + k * ay) - b * sin, (cos * vz + k * az) - c * sin]
}

/// The cross product the target's direction and the up make
/// (`f9417..f94b9`): the new up before it is normalised.
fn up_from(dn: Vec3, up: Vec3) -> Vec3 {
    let [dx, dy, dz] = dn;
    let [ux, uy, uz] = up;
    let a = uz * dy - dz * uy;
    let b = dz * ux - uz * dx;
    let c = uy * dx - dy * ux;
    [b * dz - c * dy, c * dx - dz * a, dy * a - b * dx]
}

mod run;
pub use run::step;

#[cfg(test)]
pub(crate) mod tests;
