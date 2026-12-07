//! Type 5, flying (the banshees and the lifepods): Halo 1's flying control
//! `0x37f80` (**E**, docs/games/h1/physics.md, "Vehicle step"; slice 12),
//! the case `0x39b63` of the jump table at `0x39cf8`, called with the
//! handle in `esi`, the powered inputs in `edx` and the mass point records
//! in `ecx`. It branches on the `phys` radius (`fcomp` against 0 at
//! `0x37fc2`): a positive radius (lifepod, lifepod_entry,
//! banshee_oldplayback) takes [`single`] (`0x37760`), any other (banshee,
//! banshee_cinematic) [`staged`] (`0x37ab0`); either then calls the
//! thrusters' effects `0x36d20` ([`super::thrusters::run`]).
//! Both answer the physics entry with no inputs, force or torque when the
//! `phys` has other than two powered mass points (`0x377be`, `0x37b08`):
//! the lifepod falls as a body.
//!
//! [`single`], `0x37760`:
//!
//! | Part | Halo 1 | What it does |
//! |---|---|---|
//! | level | `0x377c4..0x3784c` | the world's up square to the driver's facing ([`flight::level`]) |
//! | force | `0x37854..0x378da` | along forward, the speed less the velocity along forward, times the mass and 0.05; along up, the speed's share times the mass, gravity and 1.05 |
//! | bank | `0x378de..0x3790d` | the level vector turned about the facing by the sideways speed (`0xb2780`) |
//! | torque | `0x37912..0x379fa` | the turn from the frame to (facing, level) as an axis and angle; the spin toward it at 0.133 of the angle a tick, the difference times `radius^2 mass 0.05` |
//! | inputs, power | `0x379d6..0x37a74` | both powered inputs' antigravity scale the driver's power, orientation the identity; the force and torque times the power |
//! | physics | `0x37a78` | `0x84d40` |
//!
//! [`staged`], `0x37ab0`:
//!
//! | Part | Halo 1 | What it does |
//! |---|---|---|
//! | force | `0x37b0e..0x37bd2` | the velocity chased toward the speed along forward ([`flight::chase`], `0x35fb0`) at the acceleration and deceleration times the speed's share, times the mass and the driver's power |
//! | level, pitch | `0x37bdb..0x37ca2` | the world's up square to the facing ([`flight::level_from_up`]); a driver with no actor (`0x37c53..0x37c7e`, as `0x3a580` asks) turns the facing and it up by the fixed gun pitch `vehi +0x364` (`0xb26f0`) |
//! | bank | `0x37ca7..0x37cdb` | the level vector turned about the facing by the sideways speed over the top speed, times the most left turn `vehi +0x308` |
//! | torque | `0x37ce0..0x37df3` | the turn from the basis (`0xb64a0`) to (facing, `level x facing`, level) (`0xb5aa0`, `0xb5780`, `0xb6350`, `0xb42c0`); the spin toward it at the turn rate `vehi +0x314` over pi; the difference times the mean moment and the power |
//! | turn word | `0x37df5..0x37ee4` | object `+0x448` toward the spin over the turn rate, rising by `(1 - h)^2 0.2` (0.01 to 0.05), falling by `h^2 0.05` (at least 0.005) |
//! | inputs, physics | `0x37ed2..0x37f45` | both inputs' antigravity scale the power, orientation the identity; `0x84d40` |
//!
//! Chains run at the executable's 53-bit precision (`crate::physics`,
//! "Arithmetic").

use super::Pieces;
use super::flight::{self, IDENTITY, load, sin_cos, x87};
use crate::physics::entry::{self, Inputs};
use crate::physics::matrix::{basis, mul3, transpose3};
use crate::physics::{GRAVITY, Powered, ld, st};

/// The powered mass point count the routines give inputs to.
const POWERED: usize = 2;
/// `0x1f0b0c`: the thrust's and the inertia's scale.
const TWENTIETH: f32 = f32::from_bits(0x3d4c_cccd);
/// `0x1f11bc`: the lift of the speed's share.
const LIFT: f32 = f32::from_bits(0x3f86_6666);
/// `0x1f0b74`: pi over 2, the bank's scale.
const BANK: f32 = f32::from_bits(0x3fc9_0fdb);
/// `0x1f11b8`: the share of the turn taken a tick (`2 / 15`).
const TURN_SHARE: f32 = f32::from_bits(0x3e08_8889);
/// `0x1f0b70`: one over pi.
const OVER_PI: f32 = f32::from_bits(0x3ea2_f983);
/// `0x1f0ab8`: a third, the moments' mean.
const THIRD: f32 = f32::from_bits(0x3eaa_aaab);
/// `0x1f0a9c`, `0x1f0b7c`, `0x1f0b0c`: the turn word's rise, by the
/// square of one less the word, and its least and most.
const RISE: f32 = f32::from_bits(0x3e4c_cccd);
const RISE_LEAST: f32 = f32::from_bits(0x3c23_d70a);
const RISE_MOST: f32 = f32::from_bits(0x3d4c_cccd);
/// `0x1f0b0c`, `0x1f0fe0`: its fall by the square of the word, and the
/// least fall.
const FALL: f32 = f32::from_bits(0x3d4c_cccd);
const FALL_LEAST: f32 = f32::from_bits(0x3ba3_d70a);

/// `0x37f80`: the branch on the `phys` radius.
pub fn flying(p: &mut Pieces<'_>) -> Result<u32, entry::Error> {
    let flags = if ld(p.phys.radius) > 0.0 { single(p) } else { staged(p) }?;
    // `0x37fd8`, `0x37fe4`: the thrusters' effects after either branch.
    super::thrusters::run(p);
    Ok(flags)
}

/// The two powered inputs both branches write (`0x379d6..0x37a07`,
/// `0x37ed2..0x37f27`): the antigravity scale (`+0x18`) the driver's
/// power, the orientation the identity. The routines leave the other six
/// scales as the update's stack; every disc flying `phys` with two powered
/// points (the banshee's, banshee_oldplayback's) is antigravity only
/// (flags `0x40`, census note), so no routine reads them and they are 0.
fn inputs(power: f32) -> [Powered; POWERED] {
    let mut i = Powered::NONE;
    i.scales[6] = power;
    i.orientation = IDENTITY;
    [i, i]
}

/// The physics entry with no inputs, force or torque: a `phys` with other
/// than two powered mass points (`0x37a8a`, `0x37f57`).
fn unpowered(p: &mut Pieces<'_>) -> Result<u32, entry::Error> {
    let motion = entry::entry(
        p.handle,
        &mut *p.pose,
        &mut *p.queued,
        p.phys,
        p.materials,
        Inputs::default(),
        &mut *p.records,
        &mut *p.world,
    )?;
    Ok(motion.flags)
}

/// `0x37760`: the fighter of a positive `phys` radius, then the physics
/// entry (which runs the single routine `0x824b0`).
pub fn single(p: &mut Pieces<'_>) -> Result<u32, entry::Error> {
    if p.phys.powered.len() != POWERED {
        return unpowered(p);
    }
    let pose = *p.pose;
    let (f, u, w, v) = (pose.forward, pose.up, pose.angular, pose.velocity);
    let power = p.control.power[0];
    let facing = p.control.facing;
    let mut level = flight::level(facing);

    // `0x37854`: the force along forward and up.
    let along = (ld(v[2]) * ld(f[2]) + ld(v[1]) * ld(f[1])) + ld(v[0]) * ld(f[0]);
    let mass = ld(p.phys.mass);
    let thrust = ((ld(p.state.speed) - along) * mass) * ld(TWENTIETH);
    let lift = (((along / ld(p.words.maximum_forward_speed)).abs() * mass) * ld(GRAVITY)) * ld(LIFT);
    let mut force: [f32; 3] = std::array::from_fn(|i| st(lift * ld(u[i]) + thrust * ld(f[i])));

    // `0x378de`: the bank by the sideways speed.
    let x = x87();
    let sideways = x.sub(x.mul(load(&x, v[1]), load(&x, facing[0])), x.mul(load(&x, v[0]), load(&x, facing[1])));
    let angle = x.div(x.mul(sideways, load(&x, BANK)), x.abs(load(&x, p.words.maximum_forward_speed)));
    let (sin, cos) = sin_cos(&x, angle);
    flight::turn_about(&mut level, facing, sin, cos);

    // `0x37912`: the turn from the frame to the facing's.
    let own = flight::frame(f, u);
    let aim = flight::inverse(&flight::frame(facing, level));
    let (axis, angle) = flight::axis_angle(flight::quaternion(&own.compose(&aim).rotation));

    // `0x37977`: the spin toward it.
    let k = ld(angle) * ld(TURN_SHARE);
    let ay = st(ld(axis[1]) * k);
    let az = st(ld(axis[2]) * k);
    let radius = ld(p.phys.radius);
    let inertia = ld(st(((radius * radius) * mass) * ld(TWENTIETH)));
    let tx = (ld(axis[0]) * k - ld(w[0])) * inertia;
    let ty = (ld(ay) - ld(w[1])) * inertia;
    let tz = st((ld(az) - ld(w[2])) * inertia);

    // `0x37a0d`: by the driver's power.
    let pw = ld(power);
    for c in &mut force {
        *c = st(ld(*c) * pw);
    }
    let torque = [st(pw * tx), st(pw * ty), st(pw * ld(tz))];

    let mut powered = inputs(power);
    let motion = entry::entry(
        p.handle,
        &mut *p.pose,
        &mut *p.queued,
        p.phys,
        p.materials,
        Inputs { powered: Some(&mut powered[..]), force: Some(force), torque: Some(torque) },
        &mut *p.records,
        &mut *p.world,
    )?;
    Ok(motion.flags)
}

/// `0x37ab0`: the fighter of a staged `phys` (the banshee), then the
/// physics entry.
pub fn staged(p: &mut Pieces<'_>) -> Result<u32, entry::Error> {
    if p.phys.powered.len() != POWERED {
        return unpowered(p);
    }
    let pose = *p.pose;
    let (f, u, w) = (pose.forward, pose.up, pose.angular);
    let power = p.control.power[0];
    let words = p.words;

    // `0x37b0e`: the velocity chased toward the speed along forward.
    let speed = ld(p.state.speed);
    let target = f.map(|c| st(speed * ld(c)));
    let share = if speed > 0.0 {
        speed / ld(words.maximum_forward_speed)
    } else {
        -(speed / ld(words.maximum_reverse_speed))
    };
    let slow = st(share * ld(words.speed_deceleration));
    let fast = st(share * ld(words.speed_acceleration));
    let change = flight::chase(pose.velocity, target, fast, slow);
    let mass = ld(p.phys.mass);
    let pw = ld(power);
    let force = [
        st((ld(change[0]) * mass) * pw),
        st(ld(st(ld(change[1]) * mass)) * pw),
        st(ld(st(ld(change[2]) * mass)) * pw),
    ];
    let own = basis(f, u);

    // `0x37bdb`: the level vector, pitched for a driver with no actor.
    let mut facing = p.control.facing;
    let mut level = flight::level_from_up(facing);
    let x = x87();
    if !p.control.ai {
        let c = f32::from_bits(x.store32(x.cos(load(&x, words.fixed_gun_pitch))));
        let s = f32::from_bits(x.store32(x.sin(load(&x, words.fixed_gun_pitch))));
        flight::pitch(&mut level, &mut facing, s, c);
    }

    // `0x37ca7`: the bank by the sideways speed.
    let v = pose.velocity;
    let sideways = x.sub(x.mul(load(&x, facing[0]), load(&x, v[1])), x.mul(load(&x, facing[1]), load(&x, v[0])));
    let angle =
        x.mul(x.div(sideways, load(&x, words.maximum_forward_speed)), load(&x, words.maximum_left_turn));
    let (sin, cos) = sin_cos(&x, angle);
    flight::turn_about(&mut level, facing, sin, cos);

    // `0x37ce0`: the aim's rows facing, `level x facing`, level.
    let (a, l) = (facing.map(ld), level.map(ld));
    let aim = [
        facing[0],
        facing[1],
        facing[2],
        st(l[1] * a[2] - l[2] * a[1]),
        st(l[2] * a[0] - l[0] * a[2]),
        st(a[1] * l[0] - l[1] * a[0]),
        level[0],
        level[1],
        level[2],
    ];
    let turn = mul3(&transpose3(&own), &aim);
    let (axis, angle) = flight::axis_angle(flight::quaternion(&turn));

    // `0x37d65`: the spin toward it.
    let k = (-ld(angle) * ld(words.turn_rate)) * ld(OVER_PI);
    let ex = ld(axis[0]) * k - ld(w[0]);
    let ay = st(ld(axis[1]) * k);
    let az = st(ld(axis[2]) * k);
    let ey = ld(ay) - ld(w[1]);
    let ez = st(ld(az) - ld(w[2]));
    let m = p.phys.moments.map(ld);
    let inertia = ld(st(((m[2] + m[1]) + m[0]) * ld(THIRD)));
    let torque = [st(ld(st(ex * inertia)) * pw), st((ey * inertia) * pw), st((ld(ez) * inertia) * pw)];

    // `0x37df5`: the turn word toward the spin over the turn rate.
    let spin = ((ld(w[0]) * ld(w[0]) + ld(w[1]) * ld(w[1])) + ld(w[2]) * ld(w[2])).sqrt();
    let s = spin / ld(words.turn_rate);
    let stored = ld(st(s));
    let h = ld(p.state.flight);
    let moved = if s > h {
        let mut most = ((ld(1.0) - h) * (ld(1.0) - h)) * ld(RISE);
        if most < ld(RISE_LEAST) {
            most = ld(RISE_LEAST);
        } else if most > ld(RISE_MOST) {
            most = ld(RISE_MOST);
        }
        let d = stored - h;
        // `test ah,41h; je`: more than the most takes the most.
        if d > most { most + h } else { ld(st(d)) + h }
    } else {
        let mut most = (h * h) * ld(FALL);
        if !(most > ld(FALL_LEAST)) {
            most = ld(FALL_LEAST);
        }
        let least = -most;
        let d = stored - h;
        // `test ah,41h; jne`: at most the fall (or unordered) takes it.
        if d > least { ld(st(d)) + h } else { least + h }
    };
    p.state.flight = st(moved);

    let mut powered = inputs(power);
    let motion = entry::entry(
        p.handle,
        &mut *p.pose,
        &mut *p.queued,
        p.phys,
        p.materials,
        Inputs { powered: Some(&mut powered[..]), force: Some(force), torque: Some(torque) },
        &mut *p.records,
        &mut *p.world,
    )?;
    Ok(motion.flags)
}

#[cfg(test)]
mod tests;
