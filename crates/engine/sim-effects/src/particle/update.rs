//! `PARTICLE_SYSTEM_UPDATE` `0x247140` over the particle store: one
//! emitter's particles advanced a tick, in retail's order and with its
//! float operations (docs/engine/sim-effects/sim-effects.md, "Particle store, update and stepper").
//!
//! The retail call is `0x247140(eax = definition, emitter, system,
//! location, definition tag, dt, bounds)`, `ret 0x18`. In order:
//!
//! 1. The definition's tag datum (`[eax + 4]`) and the particle tag's
//!    object (`0x137bd0`) are looked up. A system whose flag bit 3 is
//!    clear returns at once.
//! 2. Each particle of the emitter's list, with its successor read first:
//!    `age += rate * dt`. Past 1.0 it wraps (`age -= trunc(age)`) when the
//!    system has bits 0 and 6, or when the definition's `+0x17` bit 0 is
//!    set and the location's emission (`+0x1c`) is above 0; else it expires
//!    and the pass is marked.
//! 3. A particle that is not expired or inactive and whose age is not past
//!    1.0 moves, unless its check-speed bit is set and its speed squared
//!    (summed x, y, z) is not above [`REST_SPEED_SQUARED`], when it goes
//!    inactive instead. Otherwise an inactive one asks the tag's rest
//!    query, which can expire it.
//! 4. An expired particle gets the death callback, is freed and unlinked;
//!    a live one joins the bounds and is the next one's predecessor.
//! 5. A tag datum and a non-empty list call the movement stage
//!    `0x2ba3a0`; a definition with `+0x16` bit 0 whose pass expired a
//!    particle clears the system's bit 3.
//!
//! Every float is one binary32 operation on the `simd` model under MXCSR
//! `0x1f80` ([`MXCSR`]), destination operand first, so a NaN keeps its payload; a comparison is the ordered `comiss`
//! the branch reads. The callbacks see a copy of the particle and cannot
//! reach the table, so a death effect cannot move the pool under the walk.

use sim_world::Handle;

use super::records::{Particle, flag, system_flag};
use super::table::ParticleTable;

/// `[0x45dbc0]`: a particle's life ends past it.
pub const LIFE_END: f32 = 1.0;
/// `[0x45dbd8]`: the emission a wrapping particle needs to be above.
pub const EMISSION_THRESHOLD: f32 = 0.0;
/// `[0x45df78]` (`0x3d800000`): at or under it a particle comes to rest.
pub const REST_SPEED_SQUARED: f32 = 0.0625;

/// What the retail call reads of its other arguments.
#[derive(Clone, Copy, Debug)]
pub struct Call {
    /// The emitter instance, whose list is walked.
    pub emitter: Handle,
    /// The system, whose flags gate and steer the walk.
    pub system: Handle,
    /// The definition's tag datum (`[definition + 4]` looked up in the tag
    /// table): non-zero when the movement stage runs.
    pub tag_data: u32,
    /// The definition's `+0x16` bit 0: ends the system when a particle
    /// expires.
    pub expire_emitter: bool,
    /// The definition's `+0x17` bit 0.
    pub wrap_on_emission: bool,
    /// The location's `+0x1c`.
    pub emission: f32,
    /// The location word the movement stage is passed.
    pub location: u32,
    /// The tick, seconds.
    pub dt: f32,
}

/// What a walk found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Update {
    /// Particles freed.
    pub died: u32,
    /// Whether the system was inactive and nothing ran.
    pub skipped: bool,
}

/// What the walk calls out to: retail's guest calls, owned by the caller.
pub trait Env {
    /// `[tag object + 0x34]()`: whether a particle at rest wakes (expires).
    fn rest_query(&mut self, particle: &Particle) -> bool;
    /// `0x248340`: an expired particle's death, before its slot is freed.
    fn death(&mut self, particle: &Particle, system: Handle, emitter: Handle);
    /// `0x2ba3a0`: the movement stage after the walk, given the emitter's
    /// first particle word.
    fn movement(&mut self, first: u32, system: Handle, location: u32, dt: f32);
}

/// `cvttss2si`: the integer truncation, or the "integer indefinite" a
/// value outside `i32` (or a NaN) gives.
pub fn truncate(x: f32) -> i32 {
    if x.is_nan() || x >= 2_147_483_648.0 || x < -2_147_483_648.0 { i32::MIN } else { x as i32 }
}

/// MXCSR the game runs with: round to nearest, every exception masked, no
/// flush to zero.
pub const MXCSR: u32 = 0x1f80;

/// One SSE scalar op, `dest op src`, on the `simd` model: a NaN keeps the
/// payload retail's destination-first operand order gives it.
fn ss(op: fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>, dest: f32, src: f32) -> f32 {
    let mut m = MXCSR;
    let out = op(&mut m, u128::from(dest.to_bits()), src.to_bits()).unwrap_or_else(|_| panic!("particles: an SSE exception under MXCSR {MXCSR:#x}"));
    f32::from_bits(out as u32)
}

pub fn mulss(dest: f32, src: f32) -> f32 {
    ss(simd::mulss, dest, src)
}

pub fn addss(dest: f32, src: f32) -> f32 {
    ss(simd::addss, dest, src)
}

pub fn subss(dest: f32, src: f32) -> f32 {
    ss(simd::subss, dest, src)
}

/// `comiss a, b` then `ja`: `a` above `b`, ordered.
fn above(a: f32, b: f32) -> bool {
    a > b
}

/// The min and max of a point, the six words `[minx, maxx, miny, maxy,
/// minz, maxz]` the retail call takes by pointer. Each is stored back
/// whether or not it moved.
pub fn include_in_bounds(bounds: &mut [f32; 6], p: [f32; 3]) {
    for axis in 0..3 {
        let (low, high) = (2 * axis, 2 * axis + 1);
        // `comiss old, new; jbe keep`: the low end takes the point when it
        // is below the old, the high end when it is not above.
        bounds[low] = if above(bounds[low], p[axis]) { p[axis] } else { bounds[low] };
        bounds[high] = if above(bounds[high], p[axis]) { bounds[high] } else { p[axis] };
    }
}

/// The age step: `rate * dt + age`, then the wrap or the expiry.
/// Returns whether the particle expired.
fn age(p: &mut Particle, call: &Call, flags: u16, emission_ok: bool) -> bool {
    let next = addss(mulss(p.rate, call.dt), p.age);
    p.age = next;
    if !above(next, LIFE_END) {
        return false;
    }
    let wrap = (flags & system_flag::WRAP != 0 && flags & system_flag::LOOPS != 0)
        || (call.wrap_on_emission && emission_ok);
    if wrap {
        p.age = subss(next, truncate(next) as f32);
        false
    } else {
        p.flags |= flag::EXPIRED;
        true
    }
}

fn speed_squared(v: [f32; 3]) -> f32 {
    // `xmm4 = x*x; xmm2 = y*y; xmm1 = z*z; xmm4 += xmm2; xmm4 += xmm1`.
    addss(addss(mulss(v[0], v[0]), mulss(v[1], v[1])), mulss(v[2], v[2]))
}

/// Advance the emitter's particles one tick. `bounds` takes each survivor's
/// position. A system or emitter that is not live skips the update, and a
/// chain word that names a free slot cuts the list there: both are gaps
/// (retail reads and writes the freed slot's bytes, which nothing live reads).
pub fn update(table: &mut ParticleTable, env: &mut dyn Env, call: &Call, bounds: &mut [f32; 6]) -> Update {
    let Some(system) = table.systems.live(call.system, "update: system") else {
        return Update { died: 0, skipped: true };
    };
    if system.flags() & system_flag::ACTIVE == 0 {
        return Update { died: 0, skipped: true };
    }
    if table.emitters.live(call.emitter, "update: emitter").is_none() {
        return Update { died: 0, skipped: true };
    }
    let emitter_first = |t: &ParticleTable| t.emitters.get(call.emitter).map_or(super::records::NONE, |e| e.first());
    let emission_ok = above(call.emission, EMISSION_THRESHOLD);
    let mut expired_any = false;
    let mut died = 0;
    let mut pred: Option<Handle> = None;
    let mut word = emitter_first(&*table);
    while word != super::records::NONE {
        let Some(handle) = table.particles.chain(word, "update: the emitter's list") else {
            // The list is cut where it reaches a free slot.
            match pred {
                Some(before) => table.particles.get_mut(before).expect("a live predecessor").next = super::records::NONE,
                None => table.emitters.get_mut(call.emitter).expect("a live emitter").set_first(super::records::NONE),
            }
            break;
        };
        // The system's flags are read where retail reads them, per particle.
        let sys_flags = table.systems.get(call.system).map_or(0, |s| s.flags());
        let p = table.particles.get_mut(handle).expect("a live handle");
        let next = p.next;
        if age(p, call, sys_flags, emission_ok) {
            expired_any = true;
        }
        let mut flags = p.flags;
        // `comiss 1.0, age; jb`: an age above 1.0 or a NaN is not moving.
        let moving = flags & (flag::EXPIRED | flag::INACTIVE) == 0 && LIFE_END >= p.age;
        if moving {
            if flags & flag::CHECK_SPEED != 0 && !above(speed_squared(p.velocity), REST_SPEED_SQUARED) {
                flags |= flag::INACTIVE;
                p.flags = flags;
            } else {
                // `position += velocity * dt`, each component's multiply
                // rounded before its add; the angle likewise by the spin.
                for i in 0..3 {
                    p.position[i] = addss(mulss(p.velocity[i], call.dt), p.position[i]);
                }
                p.angle = addss(mulss(p.spin, call.dt), p.angle);
                flags &= !flag::CHECK_SPEED;
                p.flags = flags;
            }
        } else if flags & flag::INACTIVE != 0 {
            let copy = *p;
            if env.rest_query(&copy) {
                let p = table.particles.get_mut(handle).expect("a live handle");
                p.flags |= flag::EXPIRED;
            }
        }
        let p = table.particles.get_mut(handle).expect("a live handle");
        if p.flags & flag::EXPIRED != 0 {
            let copy = *p;
            env.death(&copy, call.system, call.emitter);
            table.particles.free(handle).expect("the particle was live");
            died += 1;
            match pred {
                Some(before) => table.particles.get_mut(before).expect("a live predecessor").next = next,
                None => table.emitters.get_mut(call.emitter).expect("a live emitter").set_first(next),
            }
        } else {
            let position = p.position;
            include_in_bounds(bounds, position);
            pred = Some(handle);
        }
        word = next;
    }
    let first = emitter_first(&*table);
    if call.tag_data != 0 && first != super::records::NONE {
        env.movement(first, call.system, call.location, call.dt);
    }
    if call.expire_emitter && expired_any {
        let s = table.systems.get_mut(call.system).expect("a live system");
        s.set_flags(s.flags() & !system_flag::ACTIVE);
    }
    Update { died, skipped: false }
}
