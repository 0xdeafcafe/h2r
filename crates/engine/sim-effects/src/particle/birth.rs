//! The data half of `PARTICLE_BIRTH` `0x247950` and the emitter's birth
//! accumulator (`0x247470`'s loop at `0x24773b`), over the particle store.
//!
//! A birth takes a slot (`0x16b840`; none free ends it before any draw),
//! links it at the head of the emitter's list, and makes five draws from
//! the local effects stream (`[RANDOM_SEEDS] + 4`, the LCG
//! `seed * 0x19660d + 0x3c6ef35f`, each draw `seed >> 16`):
//!
//! ```text
//! flags    = (flags & 0xe000) | 4
//! variant  = (draw * 5) >> 16            flags = (flags & 0x1fff) | variant << 13
//! age      = 0
//! random n = trunc(f32(draw * [45dc50] * [45dca4]))     n = 0..4, as u16
//! ```
//!
//! `[45dc50]` is `1/65535` and `[45dca4]` is `65535.0`; the x87 runs under
//! the game's 53-bit control word, so the two multiplies are binary64
//! operations and the store rounds once to binary32.
//!
//! What the shape stage (`0x249170`), the property evaluator (`0x173ba0`),
//! the placement, the attachments and the birth event do to the newborn is
//! the caller's ([`super::emitter`]); [`finish`] is the
//! two products of `0x249170`'s prologue that need no tag.

use sim_world::Handle;

use super::records::Particle;
use super::table::ParticleTable;
use super::update::truncate;

/// `[0x45dc50]`: `1 / 65535`.
pub const UNIT_SCALE: f32 = f32::from_bits(0x3780_0080);
/// `[0x45dca4]`: `65535.0`.
pub const SHORT_SCALE: f32 = f32::from_bits(0x477f_ff00);
/// `[0x45dc7c]`: the smallest lifespan.
pub const LIFESPAN_FLOOR: f32 = f32::from_bits(0x3c23_d70a);
/// `[0x45e28c]`: `1 / 360`, degrees to turns.
pub const TURNS_PER_DEGREE: f32 = f32::from_bits(0x3b36_0b61);
/// `[0x45dbdc]`: added to the accumulator before the whole-birth test.
pub const BIRTH_EPSILON: f32 = f32::from_bits(0x38d1_b717);

/// One draw of the local stream.
pub fn draw(stream: &mut u32) -> u32 {
    *stream = stream.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    *stream >> 16
}

/// A 16-bit draw scaled as `0x247950`'s four `fild`, `fmul`, `fmul`,
/// `fstp`, `cvttss2si` run.
fn short(sample: u32) -> u16 {
    let scaled = (f64::from(sample as i32) * f64::from(UNIT_SCALE) * f64::from(SHORT_SCALE)) as f32;
    truncate(scaled) as u16
}

/// Take a slot, link it at the head of `emitter`'s list and draw its five
/// words. `None` when the pool is full (no draw is made).
pub fn new_particle(table: &mut ParticleTable, emitter: Handle, stream: &mut u32, system_age: u32) -> Option<Handle> {
    let handle = table.particles.alloc(Particle::default())?;
    let first = {
        let Some(e) = table.emitters.live_mut(emitter, "new_particle: emitter") else {
            table.particles.free(handle).ok();
            return None;
        };
        let first = e.first();
        e.set_first(handle.raw());
        first
    };
    let p = table.particles.get_mut(handle).expect("a live handle");
    p.next = first;
    p.flags = 4;
    let variant = ((draw(stream) * 5) >> 16) as u16;
    p.flags = (p.flags & 0x1fff) | (variant << 13);
    p.age = 0.0;
    for r in &mut p.random {
        *r = short(draw(stream));
    }
    p.system_age = system_age;
    Some(handle)
}

/// The lifespan and spin `0x249170` stores before the shape: `rate =
/// 1 / max(lifespan, 0.01)` (`+0xc`) and `spin = turns a second` (`+0x34`).
pub fn finish(p: &mut Particle, lifespan: f32, spin_degrees: f32) {
    // `comiss life, 0.01; ja keep`, else the floor.
    let life = if lifespan > LIFESPAN_FLOOR { lifespan } else { LIFESPAN_FLOOR };
    p.rate = 1.0 / life;
    p.spin = spin_degrees * TURNS_PER_DEGREE;
}

/// Add `rate` to the emitter's accumulator and return how many whole births
/// it owes, taking each off as retail does: while `acc + 1e-4 >= 1`,
/// `acc -= 1`.
pub fn owed(acc: &mut f32, rate: f32) -> u32 {
    *acc += rate;
    let mut births = 0;
    while *acc + BIRTH_EPSILON >= 1.0 {
        *acc -= 1.0;
        births += 1;
        if births > MAX_BIRTHS {
            logging::gap!((), "particles birth::owed: an emitter owes more than {MAX_BIRTHS} births in one tick; the rest is dropped");
            *acc = 0.0;
            break;
        }
    }
    births
}

/// The most births one emitter makes a tick; retail would run on until the
/// pool filled.
pub const MAX_BIRTHS: u32 = 1 << 16;
