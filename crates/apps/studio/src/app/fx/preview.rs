//! The schematic preview of an effect or particle system: where its
//! particles are at a time, from the tag's own numbers and curves
//! (docs/apps/studio/rich-editors.md, "Effects, particles, decals and sky").
//!
//! It is not the game's particle code. It follows the engine's reading of
//! the records (docs/formats/tags/effects.md, "Emitter";
//! `sim_effects::particle::shape`'s table of the ten shapes): the spawn
//! rate is particles per tick, the lifespan `max(value, 0.01)` seconds,
//! the speed scales the shape's unit direction, the shape radius and
//! angle (degrees) feed the shape, and the particle's curves read input 0
//! as its age 0 to 1 (`sim_effects::particle::inputs`). Every property is
//! the engine's evaluator, ported (`tags::effects::Property::evaluate`).
//! What it leaves out: movement (`pmov`: gravity, drag, collision), the
//! game's random stream and unit-vector table (a hash stands in), the
//! two basis floats of shapes 6 and 7 (1 and 1), event skips, markers
//! (every location is the origin; one the game names itself, such as `up`,
//! is turned its way) and the system's level of detail.

use super::{Effect, Emitter, Particle, System};

/// Ticks a second.
pub const TICK: f32 = 1.0 / 30.0;
/// Particles a preview holds at most.
pub const MAX_PARTICLES: usize = 4000;
/// Births per emitter per tick at most (a broken rate draws no storm).
const MAX_BIRTHS_PER_TICK: f32 = 64.0;

/// A particle at the preview's time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dot {
    pub position: [f32; 3],
    /// Its age, 0 at birth to 1 at death.
    pub age: f32,
    /// Its random draws (inputs 2, 3, 14, 15).
    pub random: [f32; 4],
    /// The event, system and emitter it is of.
    pub event: usize,
    pub system: usize,
    pub emitter: usize,
    /// Its lifespan and the seconds it has lived (`age` is their ratio).
    pub life: f32,
    pub lived: f32,
    /// Its emission velocity: the shape's direction times the speed. The
    /// rendered preview's axis for the axis-facing classes.
    pub velocity: [f32; 3],
    /// The seconds since its event started emitting (input 4 at the
    /// preview's time).
    pub system_age: f32,
}

/// A deterministic draw in `[0, 1)` from a key (a stand-in for the game's
/// random stream: the same key gives the same particle every frame).
pub fn draw(key: u64) -> f32 {
    let mut x = key.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

/// The input table a property reads (`sim_effects::particle::inputs`):
/// 0 the particle's age, 1 the system's age at its birth, 2, 3, 14 and 15
/// its draws, 4 the system's age, 7 the location's emission (1), 8 the
/// game clock, 11 its spin phase, 12 and 13 the view terms (one half), 16
/// the location's byte (1). The rest read 0.
pub fn inputs(age: f32, born: f32, random: [f32; 4], system_age: f32, clock: f32) -> [f32; 17] {
    let mut v = [0.0; 17];
    v[0] = age;
    v[1] = born;
    v[2] = random[0];
    v[3] = random[1];
    v[4] = system_age;
    v[7] = 1.0;
    v[8] = clock;
    v[11] = (random[2] + age).fract();
    v[12] = 0.5;
    v[13] = 0.5;
    v[14] = random[2];
    v[15] = random[3];
    v[16] = 1.0;
    v
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 0.0 && l.is_finite() {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0; 3]
    }
}

/// A unit vector from two draws, even over the sphere.
fn unit(a: f32, b: f32) -> [f32; 3] {
    let z = 2.0 * a - 1.0;
    let r = (1.0 - z * z).max(0.0).sqrt();
    let t = std::f32::consts::TAU * b;
    [r * t.cos(), r * t.sin(), z]
}

/// A direction in the cone about +x: `(cos t, sin A sin t, cos A sin t)`.
fn cone(azimuth: f32, t: f32) -> [f32; 3] {
    [t.cos(), azimuth.sin() * t.sin(), azimuth.cos() * t.sin()]
}

/// The shape's place and unit direction for draws `d` (four in `[0, 1)`),
/// shape radius `r2` and angle `r1` in radians: the table of
/// `sim_effects::particle::shape`, with 1 by 1 for shapes 6 and 7's basis.
pub fn shape(kind: u32, r1: f32, r2: f32, d: [f32; 4]) -> ([f32; 3], [f32; 3]) {
    let a = std::f32::consts::TAU * d[0];
    let u = d[1];
    let v = unit(d[2], d[3]);
    let ring = [0.0, r2 * a.sin(), r2 * a.cos()];
    let (pos, dir) = match kind {
        0 => ([0.0; 3], cone(a, u * r1)),
        1 => (ring, [0.0, a.sin(), a.cos()]),
        2 => (v.map(|x| x * r2), v),
        3 => (v.map(|x| x * r2), v.map(|x| -x)),
        4 => (ring, cone(a, r1)),
        5 => (v.map(|x| x * r2), cone(a, u * r1)),
        6 => {
            // The rectangle's edge: a side by the first draw, a place along it.
            let s = 2.0 * d[2] - 1.0;
            let (p, q) = match (d[3] * 4.0) as u32 {
                0 => ([0.0, 1.0, s], [r1.cos(), r1.sin(), 0.0]),
                1 => ([0.0, -1.0, s], [r1.cos(), -r1.sin(), 0.0]),
                2 => ([0.0, s, 1.0], [r1.cos(), 0.0, r1.sin()]),
                _ => ([0.0, s, -1.0], [r1.cos(), 0.0, -r1.sin()]),
            };
            (p, q)
        }
        7 => ([0.0, 2.0 * d[2] - 1.0, 2.0 * d[3] - 1.0], cone(a, r1)),
        8 => ([0.0, u * r2 * a.sin(), u * r2 * a.cos()], [0.0, 0.0, 1.0]),
        9 => ([0.0, r2 * (2.0 * d[2] - 1.0), 0.0], cone(a, u * r1)),
        _ => ([0.0; 3], [1.0, 0.0, 0.0]),
    };
    (pos, normalize(dir))
}

/// An emitter's particles alive at `t` seconds of a window `[start, end]`
/// in which it emits, pushed to `out` (stopping at [`MAX_PARTICLES`]).
pub fn emit(
    emitter: &Emitter,
    window: [f32; 2],
    t: f32,
    ids: (usize, usize, usize),
    out: &mut Vec<Dot>,
) {
    let [start, end] = window;
    if t < start {
        return;
    }
    let prop = |offset: u32, inputs: &[f32]| emitter.prop(offset).map_or(0.0, |p| p.value(inputs));
    let mut acc = 0.0f32;
    // At least one tick: a zero-length event still makes its burst.
    let ticks = (((end - start) / TICK).round() as i64).max(1);
    let mut serial: u64 = 0;
    for k in 0..ticks {
        let born = start + k as f32 * TICK;
        if born > t {
            break;
        }
        let system_age = born - start;
        let at_birth = inputs(0.0, system_age, [0.5; 4], system_age, born);
        let rate = prop(0x08, &at_birth);
        acc += if rate.is_finite() { rate.clamp(0.0, MAX_BIRTHS_PER_TICK) } else { 0.0 };
        while acc >= 1.0 {
            acc -= 1.0;
            serial += 1;
            let key = (ids.0 as u64) << 48 | (ids.1 as u64) << 40 | (ids.2 as u64) << 32 | serial;
            let random = [draw(key * 4), draw(key * 4 + 1), draw(key * 4 + 2), draw(key * 4 + 3)];
            let own = inputs(0.0, system_age, random, system_age, born);
            let life = prop(0x18, &own);
            let life = if life.is_finite() { life.max(0.01) } else { 0.01 };
            let lived = t - born;
            if lived >= life {
                continue;
            }
            let speed = prop(0x28, &own);
            let r2 = prop(0x7c, &own);
            let r1 = prop(0x8c, &own).to_radians();
            let shape_draws = [draw(key * 8 + 5), draw(key * 8 + 6), draw(key * 8 + 7), random[3]];
            let (pos, dir) = shape(emitter.shape, r1, r2, shape_draws);
            let speed = if speed.is_finite() { speed } else { 0.0 };
            let position = std::array::from_fn(|i| emitter.offset[i] + pos[i] + dir[i] * speed * lived);
            out.push(Dot {
                position,
                age: (lived / life).clamp(0.0, 1.0),
                random,
                event: ids.0,
                system: ids.1,
                emitter: ids.2,
                life,
                lived,
                velocity: dir.map(|x| x * speed),
                system_age: t - start,
            });
            if out.len() >= MAX_PARTICLES {
                return;
            }
        }
    }
}

/// A system's particles at `t`, its window the event's.
pub fn system(system: &System, window: [f32; 2], t: f32, event: usize, out: &mut Vec<Dot>) {
    for (j, e) in system.emitters.iter().enumerate() {
        emit(e, window, t, (event, system.index as usize, j), out);
        if out.len() >= MAX_PARTICLES {
            return;
        }
    }
}

/// An effect's particles at `t` seconds of its timeline.
pub fn effect(effect: &Effect, t: f32) -> Vec<Dot> {
    let mut out = Vec::new();
    for (i, (ev, window)) in effect.events.iter().zip(effect.timeline()).enumerate() {
        for s in &ev.systems {
            let from = out.len();
            system(s, window, t, i, &mut out);
            if let Some(way) = effect.way(s) {
                for dot in &mut out[from..] {
                    (dot.position, dot.velocity) = (way.turned(dot.position), way.turned(dot.velocity));
                }
            }
        }
    }
    out
}

/// What an emitter multiplies its particle's own curves by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Given {
    pub alpha: f32,
    /// Packed RGB, red in bits 16 to 23.
    pub tint: u32,
    pub size: f32,
}

/// What `emitter` gives `dot` at the preview's `clock`: its `+0x68`,
/// `+0x58` and `+0x48`, over the particle's own inputs. The game reads those
/// its `+0xb0` names once for the emitter; they use inputs all of its
/// particles share, so each particle's answer is the same. One without a
/// function changes nothing.
pub fn given(emitter: &Emitter, dot: &Dot, clock: f32) -> Given {
    let v = inputs(dot.age, dot.lived, dot.random, dot.system_age, clock);
    let number = |offset: u32| {
        let value = emitter.prop(offset).filter(|p| p.function.is_ok()).map_or(1.0, |p| p.value(&v));
        if value.is_finite() { value.max(0.0) } else { 1.0 }
    };
    Given {
        alpha: number(0x68),
        tint: emitter.prop(0x58).and_then(|p| p.colour(&v)).unwrap_or(0xffff_ffff) & 0x00ff_ffff,
        size: number(0x48),
    }
}

/// What a particle looks like at its age: colour (packed ARGB, the
/// colour curve's output with the alpha curve's alpha) and size.
pub fn look(particle: Option<&Particle>, dot: &Dot) -> (u32, f32) {
    let Some(p) = particle else {
        return (0xffff_ffff, 0.1);
    };
    let v = inputs(dot.age, 0.0, dot.random, 0.0, 0.0);
    let colour = p.prop(0x1c).and_then(|c| c.colour(&v)).unwrap_or(0xffff_ffff);
    let alpha = p.prop(0x2c).map_or(1.0, |a| a.value(&v)).clamp(0.0, 1.0);
    let size = p.prop(0x3c).map_or(0.1, |s| s.value(&v));
    let a = ((colour >> 24) as f32 / 255.0 * alpha * 255.0).round() as u32;
    ((colour & 0x00ff_ffff) | a.min(255) << 24, if size.is_finite() { size.max(0.0) } else { 0.0 })
}

/// A sky light's direction (towards it) from its yaw and pitch (radians),
/// +z up: [`sky_light::sun::to_sun`].
pub fn sun_direction(yaw: f32, pitch: f32) -> [f32; 3] {
    sky_light::sun::to_sun(yaw, pitch)
}

/// The preview's orbit camera: a point to the picture's `[0, 1]` square
/// (x right, y down) and its depth, or none behind the camera. `yaw` and
/// `pitch` in radians, `distance` from the origin, a 60 degree view.
pub fn project(p: [f32; 3], yaw: f32, pitch: f32, distance: f32) -> Option<([f32; 2], f32)> {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    // The camera looks at the origin from `forward * -distance`.
    let forward = [cp * cy, cp * sy, sp];
    let right = [sy, -cy, 0.0];
    let up = [-sp * cy, -sp * sy, cp];
    let eye = forward.map(|x| -x * distance);
    let d = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let z = dot(d, forward);
    if z <= 0.01 {
        return None;
    }
    // tan(30 degrees): a 60 degree view across the picture's width.
    let f = 1.0 / 0.577_35;
    let x = dot(d, right) / z * f;
    let y = dot(d, up) / z * f;
    Some(([0.5 + 0.5 * x, 0.5 - 0.5 * y], z))
}
