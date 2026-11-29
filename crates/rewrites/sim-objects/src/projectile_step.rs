//! The projectile step `f8eb0` (slice K6 of docs/engine/sim-world-design.md;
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
//! hosts this runs on, the callers check the environment
//! ([`default_float_env`](https://docs.rs) is the bridge's)). The x87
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
    /// `1897c0(player, body+0xc4, definition+0x13c, &location)` with the
    /// displacement in `edi` and the position in `ebx`: whether the
    /// player heard it.
    fn flyby(
        &mut self,
        body: &mut ObjectRecord,
        player: u32,
        displacement: Vec3,
        argument: u32,
        location: &mut Collision,
    ) -> impl Future<Output = bool> + Send;
    /// `11d000(&out, &from)`: a vector perpendicular to `from`.
    fn perpendicular(&mut self, from: Vec3) -> impl Future<Output = Vec3> + Send;
    /// `b7740(object, &velocity, 0)`.
    fn set_velocity(&mut self, body: &mut ObjectRecord, velocity: Vec3) -> impl Future<Output = ()> + Send;
    /// `1c4b00(object, 0, 1)` with the velocity in `ebx`.
    fn component_sync(&mut self, body: &mut ObjectRecord, velocity: Vec3) -> impl Future<Output = ()> + Send;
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
    let age = b.part(P::AGE) + b.part(P::AGE_STEP);
    b.set_part(P::STEPS, b.part(P::STEPS).wrapping_add(1));
    b.set_part(P::AGE, age);
    let body_flags = b.part(P::FLAGS);
    let armed = body_flags & flags::ARMING != 0;
    if !armed && body_flags & flags::ARMING_ON == 0 && !crate::projectile::kind_arms(def.i16(def::KIND), body_flags) {
        return;
    }
    if !armed {
        b.set_part(P::FLAGS, body_flags | flags::ARMING);
    }
    let arming = b.part(P::ARMING_RATE) + b.part(P::ARMING);
    b.set_part(P::ARMING, arming);
    // `comiss` against one: below, or unordered, stops here.
    if !(arming >= k.one) {
        return;
    }
    if b.part(P::STATE) < 1 {
        b.set_part(P::STATE, 1);
    }
}

/// The turn toward the target (`f9299..f93ca`): the velocity rotated about
/// the turn axis by `rate * time`, in retail's operand order.
fn turn(v: Vec3, axis: Vec3, sin: f32, cos: f32, one: f32) -> Vec3 {
    let [cx, cy, cz] = axis;
    let [vx, vy, vz] = v;
    let dot = (cx * vx + cz * vz) + cy * vy;
    let k = dot * (one - cos);
    let m1 = cx * vz - cz * vx;
    let m2 = cy * vx - cx * vy;
    let tx = cos * vx + k * cx;
    let m0 = cz * vy - cy * vz;
    let nx = tx - m0 * sin;
    let ty = cos * vy + k * cy;
    let tz = cos * vz + k * cz;
    [nx, ty - m1 * sin, tz - m2 * sin]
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

/// `f8eb0 (object, velocity_argument)`; `ret 8`.
pub async fn step<H: StepHost>(host: &mut H, object: u32, velocity_argument: u32) {
    let k = host.constants();
    let (mut b, def) = host.load(object);
    let mut tl = host.tick_length();
    let mut heard = false;
    let mut count: u32 = 0;
    let mut record = Collision::new();

    // The attachment, unless the body says it was handled.
    if b.part(P::FLAGS) & flags::NO_ATTACHMENT == 0 {
        let handle = host.attachment(&mut b).await;
        if handle != NONE {
            host.attachment_stop(&mut b, handle).await;
            host.attachment_free(&mut b, handle).await;
        }
        host.attachment_set(&mut b, NONE).await;
        b.set_part(P::ATTACHMENT, NONE);
    }
    advance_timers(&mut b, &def, &k);

    while tl > 0.0 {
        // The gate: flying, or ending with the age timer short of one.
        match b.part(P::STATE) {
            0 => {}
            1 => {
                if b.part(P::AGE_STEP) == 0.0 || !(k.one > b.part(P::AGE)) {
                    break;
                }
            }
            _ => break,
        }
        if b.part(P::FLAGS) & flags::ARMING_ON != 0
            || b.body[LATCH_AT] & 1 != 0
            || b.part(P::FLAGS) & flags::MOVER_SKIP != 0
            || b.field(ObjectCore::PARENT).0 != NONE
        {
            break;
        }

        let sub_start = tl;
        let moved = flight_and_impact(
            host,
            &mut b,
            &def,
            &k,
            &mut State { tl: &mut tl, count: &mut count, heard: &mut heard, record: &mut record },
            sub_start,
            object,
            velocity_argument,
        )
        .await;
        let _ = moved;
    }
    end(host, &mut b, tl, count, object).await;
}

/// The sub-step's variables that outlive it.
struct State<'a> {
    tl: &'a mut f32,
    count: &'a mut u32,
    heard: &'a mut bool,
    record: &'a mut Collision,
}

/// One sub-step from the speed to the end of the loop body
/// (`f909a..f9fc3`).
#[allow(clippy::too_many_arguments)]
async fn flight_and_impact<H: StepHost>(
    host: &mut H,
    b: &mut ObjectRecord,
    def: &StepDef,
    k: &Constants,
    s: &mut State<'_>,
    sub_start: f32,
    object: u32,
    velocity_argument: u32,
) -> bool {
    let tl = *s.tl;
    // The working velocity, the half step and the speed.
    let v0 = b.field(ObjectCore::VELOCITY);
    let mut v = v0;
    let mut hs = v0;
    let speed = speed(v0);
    let mut avg = speed;
    s.record.reset_marker();

    // Homing on the target.
    let target = b.part(P::TARGET);
    if target.0 != NONE {
        if let Some(t) = host.lookup(b, target.0).await {
            let h = b.part(P::TURN_RATE);
            if h > 0.0 {
                let mut rate = h;
                if matches!(t.kind & 31, 0 | 1) && t.seat != NONE {
                    rate = host.engine_scale(0x13).await * h;
                }
                let tp = host.target_point(b, object).await;
                let pos = b.field(ObjectCore::POSITION);
                let d = [tp[0] - pos[0], tp[1] - pos[1], tp[2] - pos[2]];
                let c = [v0[1] * d[2] - v0[2] * d[1], v0[2] * d[0] - d[2] * v0[0], d[1] * v0[0] - v0[1] * d[0]];
                let ahead = def.u32(def::FLAGS) & 0x100 != 0 || {
                    let dot = (v0[2] * d[2] + v0[1] * d[1]) + v0[0] * d[0];
                    dot > 0.0
                };
                if ahead {
                    let (cn, len) = host.normalize(c).await;
                    if len > k.zero {
                        let (sin, cos) = sin_cos(rate, tl);
                        v = turn(v, cn, sin, cos, k.one);
                        if def.u32(def::FLAGS) & 0x40 != 0 {
                            let (dn, _) = host.normalize(d).await;
                            let (up, _) = host.normalize(up_from(dn, b.field(ObjectCore::UP))).await;
                            host.set_transform(b, None, dn, up, None).await;
                        }
                    }
                }
            }
        }
    }

    // The acceleration along the forward vector, unless flags bit 8.
    if b.part(P::FLAGS) & 0x100 == 0 {
        let (from, to) = (def.f32(def::ACCEL_FROM), def.f32(def::ACCEL_TO));
        if from == 0.0 || to == 0.0 {
            v = b.field(ObjectCore::VELOCITY);
            hs = v;
        } else {
            let fwd = b.field(ObjectCore::FORWARD);
            let x = def.f32(def::ACCEL_GAIN) * (b.part(P::ACCEL_TOTAL) - def.f32(def::ACCEL_SCALE) * b.part(P::ACCEL_SCALE));
            let t = clamp01(x, k.one);
            let a = (((to - from) * t) + from) * b.part(P::ACCEL_SCALE);
            let dd = a - b.part(P::ACCEL_LAST);
            b.set_part(P::ACCEL_LAST, a);
            b.set_part(P::ACCEL_TOTAL, a * tl + b.part(P::ACCEL_TOTAL));
            let nv = [fwd[0] * dd + v[0], fwd[1] * dd + v[1], fwd[2] * dd + v[2]];
            let bv = b.field(ObjectCore::VELOCITY);
            hs = [(bv[0] + nv[0]) * k.half, (bv[1] + nv[1]) * k.half, (bv[2] + nv[2]) * k.half];
            v = nv;
            let len = host.vector_length(v).await;
            avg = ((len + f64::from(speed)) * f64::from(k.half)) as f32;
            if def.f32(def::MAX_RANGE) == 0.0
                && def.f32(def::MAX_RANGE_ZERO) == 0.0
                && b.part(P::TRAVELLED) >= b.part(P::ARM_DISTANCE)
            {
                host.raise_state(b, 2, b.part(P::TRAVELLED)).await;
            }
        }
    }

    // Gravity.
    let g = host.gravity();
    let scale_g = if b.field(ObjectCore::BODY_FLAGS) & 8 != 0 {
        def.f32(def::GRAVITY_ALT)
    } else {
        def.f32(def::GRAVITY)
    };
    let gt = (scale_g * g) * tl;
    v[2] -= gt;
    let hz = hs[2] - gt * k.half;

    // The range check: past the definition's longest distance the step
    // ends in the state `1`, at the fraction that reaches it.
    let mut scale = k.one;
    let max = def.f32(def::MAX_RANGE);
    if max != 0.0 {
        let step_length = avg * tl;
        if b.part(P::TRAVELLED) + step_length > max {
            scale = if avg == 0.0 {
                host.raise_state(b, 1, 0.0).await
            } else {
                let fraction = (max - b.part(P::TRAVELLED)) / step_length;
                host.raise_state(b, 1, fraction).await
            };
        }
    }

    // The new position.
    let dt = scale * tl;
    let pos = b.field(ObjectCore::POSITION);
    let mut np = [dt * hs[0] + pos[0], dt * hs[1] + pos[1], dt * hz + pos[2]];

    // The tenth hit ends the step; a stopped projectile does not move.
    if *s.count & 0xffff == 10 {
        host.raise_state(b, 1, np[2]).await;
        *s.tl = 0.0;
        return false;
    }
    if b.part(P::STATE) == 2 {
        *s.tl = 0.0;
        return false;
    }
    impact(host, b, def, k, s, sub_start, object, velocity_argument, &mut v, &mut np).await
}

/// The collision and what follows it in the sub-step (`f982e..f9fc3`).
#[allow(clippy::too_many_arguments)]
async fn impact<H: StepHost>(
    _host: &mut H,
    _b: &mut ObjectRecord,
    _def: &StepDef,
    _k: &Constants,
    _s: &mut State<'_>,
    _sub_start: f32,
    _object: u32,
    _velocity_argument: u32,
    _v: &mut Vec3,
    _np: &mut Vec3,
) -> bool {
    panic!("projectile step: the impact half (f982e..f9fc3) is not ported")
}

/// The end by state (`f9fd2..`).
async fn end<H: StepHost>(_host: &mut H, _b: &mut ObjectRecord, _tl: f32, _count: u32, _object: u32) {
    panic!("projectile step: the end by state (f9fd2..) is not ported")
}
