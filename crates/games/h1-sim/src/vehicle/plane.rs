//! Type 3, the plane (the pelicans, the Covenant dropship, the
//! fighterbomber): Halo 1's plane control `0x38ac0` (**E**,
//! docs/games/h1/physics.md, "Vehicle step"; slice 12), the case `0x39b20`
//! of the jump table at `0x39cf8`, called as (handle, the powered inputs,
//! the mass point records), `ret 0xc`. Every disc plane has a positive
//! `phys` radius, so its physics entry runs the single routine `0x824b0`.
//!
//! | Part | Halo 1 | What it does |
//! |---|---|---|
//! | held | `0x38b0c..0x38b36` | the vehicle flag bit 1 ([`HELD`]): the records cleared, no physics |
//! | lift word | `0x38b3b..0x38bef` | object `+0x444` toward `(1 - r) * power` times 0.25 crouched, 1 braking, else 0.75, by at most 0.05 a tick; `r` the speed's share of the top speed, squared |
//! | thrust word | `0x38bfa..0x38c13` | object `+0x448`: `r` times the power |
//! | level | `0x38c19..0x38c6d` | the world's up square to the driver's facing ([`flight::level`]) |
//! | force | `0x38c75..0x38d0d` | along forward, the speed less the velocity along forward times the thrust word, the mass and 0.05; along up, the lift: the speed's share times 1.05 plus the lift word times 1.3, times the mass and gravity |
//! | bank | `0x38d11..0x38d40` | the level vector turned about the facing by the sideways speed (`0xb2780`) |
//! | torque | `0x38d45..0x38e10` | the turn from the plane's frame to (facing, level) as an axis and angle (`0xb68b0`, `0xb6210`, `0xb5b40`, `0xb6620`, `0xb42c0`); the spin toward the angle over 30 ticks, the difference times `radius^2 mass 0.05` |
//! | power | `0x38e24..0x38e69` | the force and torque times the driver's power |
//! | physics | `0x38e6d` | `0x84d40` with no powered inputs, the force and the torque |
//! | thrusters | `0x38e7a`, `0x37080` | the effect at the `hover thrusters` and `jet thrusters` markers: a named gap ([`THRUSTERS`]) |
//!
//! Chains run at the executable's 53-bit precision (`crate::physics`,
//! "Arithmetic").

use super::Pieces;
use super::flight::{self, load, sin_cos, x87};
use crate::physics::entry::{self, Inputs};
use crate::physics::integrate::object_flag;
use crate::physics::{GRAVITY, ld, st};
use crate::state::vehicle_flag;

/// `0x37080`: the effect `vehi +0x3ec` at the `hover thrusters` and `jet
/// thrusters` markers, scaled by the lift and thrust words; it changes no
/// physics word.
pub const THRUSTERS: &str = "the Halo 1 plane thrusters' effects (0x37080, the `hover thrusters` and `jet thrusters` markers) are not ported (docs/games/h1/physics.md, slice 17)";

/// The vehicle flag bit (object `+0x424`) that holds a plane where it is
/// (`0x38b0c`; no writer in `0x39450`, **S**: a script's).
pub const HELD: u16 = 1 << 1;

/// `0x1f0ac0`, `0x1f0a78`, `0x1f0c60`: the lift word's target share
/// crouched, braking, and flying.
const CROUCHED: f32 = 0.25;
const BRAKING: f32 = 1.0;
const CRUISING: f32 = 0.75;
/// `0x1f11e8`, `0x1f0b0c`: the lift word's change a tick, clamped.
const STEP_DOWN: f32 = f32::from_bits(0xbd4c_cccd);
const STEP_UP: f32 = f32::from_bits(0x3d4c_cccd);
/// `0x1f0b0c`: the thrust's and the inertia's scale.
const TWENTIETH: f32 = f32::from_bits(0x3d4c_cccd);
/// `0x1f11bc`: the lift of the speed's share.
const LIFT_SPEED: f32 = f32::from_bits(0x3f86_6666);
/// `0x1f0c4c`: the lift of the lift word.
const LIFT_WORD: f32 = f32::from_bits(0x3fa6_6666);
/// `0x1f0b74`: pi over 2, the bank's scale.
const BANK: f32 = f32::from_bits(0x3fc9_0fdb);
/// `0x1f0aac`: a thirtieth, the turn's share a tick.
const PER_TICK: f32 = f32::from_bits(0x3d08_8889);

/// `0x38ac0`: the plane control, then the physics entry; the entry's
/// flags, or the object's own when the plane is held.
pub fn plane(p: &mut Pieces<'_>) -> Result<u32, entry::Error> {
    if p.state.flags & HELD != 0 {
        // `0x38b16`: the records zeroed, as the update's fresh ones are.
        p.records.fill(Default::default());
        return Ok(p.flags & object_flag::MASK);
    }
    let pose = *p.pose;
    let (f, u, w, v) = (pose.forward, pose.up, pose.angular, pose.velocity);
    let power = p.control.power[0];
    let max = ld(p.words.maximum_forward_speed);
    let speed = ld(p.state.speed);

    // `0x38b3b`: the speed within 0 and the top speed, its share squared.
    let c = if speed < 0.0 {
        0.0
    } else if speed > max {
        max
    } else {
        speed
    };
    let share = c / max;
    let r = share * share;
    let target = if p.state.flags & vehicle_flag::CROUCH != 0 {
        CROUCHED
    } else if p.state.flags & vehicle_flag::BRAKE != 0 {
        BRAKING
    } else {
        CRUISING
    };
    // `0x38ba1`: the lift word toward its target.
    let h = ld(p.state.hover);
    let mut d = ld(target) * ((ld(1.0) - r) * ld(power)) - h;
    if d < ld(STEP_DOWN) {
        d = ld(STEP_DOWN);
    } else if d > ld(STEP_UP) {
        d = ld(STEP_UP);
    }
    p.state.hover = st(d + h);
    // `0x38bfa`: the thrust word.
    let thrust_word = st(r * ld(power));
    p.state.flight = thrust_word;

    // `0x38c19`: the level vector.
    let facing = p.control.facing;
    let mut level = flight::level(facing);

    // `0x38c75`: the force along forward and up.
    let along = (ld(v[2]) * ld(f[2]) + ld(v[1]) * ld(f[1])) + ld(f[0]) * ld(v[0]);
    let mass = ld(p.phys.mass);
    let thrust = (((speed - along) * ld(thrust_word)) * mass) * ld(TWENTIETH);
    let lift = (((along / max).abs() * ld(LIFT_SPEED) + ld(p.state.hover) * ld(LIFT_WORD)) * mass) * ld(GRAVITY);
    let mut force: [f32; 3] = std::array::from_fn(|i| st(lift * ld(u[i]) + thrust * ld(f[i])));

    // `0x38d11`: the bank by the sideways speed.
    let x = x87();
    let sideways = x.sub(x.mul(load(&x, v[1]), load(&x, facing[0])), x.mul(load(&x, v[0]), load(&x, facing[1])));
    let angle = x.div(x.mul(sideways, load(&x, BANK)), x.abs(load(&x, p.words.maximum_forward_speed)));
    let (sin, cos) = sin_cos(&x, angle);
    flight::turn_about(&mut level, facing, sin, cos);

    // `0x38d45`: the turn from the plane's frame to the facing's.
    let own = flight::frame(f, u);
    let aim = flight::inverse(&flight::frame(facing, level));
    let turn = own.compose(&aim);
    let (axis, angle) = flight::axis_angle(flight::quaternion(&turn.rotation));

    // `0x38da7`: the spin toward it over 30 ticks.
    let k = ld(angle) * ld(PER_TICK);
    let ay = st(ld(axis[1]) * k);
    let az = st(ld(axis[2]) * k);
    let radius = ld(p.phys.radius);
    let inertia = ld(st(((radius * radius) * mass) * ld(TWENTIETH)));
    let tx = (ld(axis[0]) * k - ld(w[0])) * inertia;
    let ty = (ld(ay) - ld(w[1])) * inertia;
    let tz = st((ld(az) - ld(w[2])) * inertia);

    // `0x38e24`: by the driver's power.
    let pw = ld(power);
    for c in &mut force {
        *c = st(ld(*c) * pw);
    }
    let torque = [st(pw * tx), st(pw * ty), st(pw * ld(tz))];

    let motion = entry::entry(
        p.handle,
        &mut *p.pose,
        &mut *p.queued,
        p.phys,
        p.materials,
        Inputs { powered: None, force: Some(force), torque: Some(torque) },
        &mut *p.records,
        &mut *p.world,
    )?;
    Ok(motion.flags)
}
