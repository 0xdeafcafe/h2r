//! The effect and particle initialisers (docs/engine/sim-effects/effects-parts.md,
//! "Pool setup"): `0x175b50` makes the effects and effect locations and
//! tail-jumps to `0x173de0`, which makes the particle systems, particles,
//! emitters and particle locations, each array at its `Limits` count over
//! `sim_objects::pool_setup::make`. Both return `eax` 0 (`0x16b5f0` leaves
//! it 0, and an allocator answering 0 is 0).
//!
//! | Array | Global | Name | Bytes | Retail |
//! |---|---|---|---|---|
//! | effects | `0x4ea93c` | `"effect"` `0x453b44` | `0x190` | `0x100` |
//! | effect locations | `0x4ea938` | `"effect location"` `0x453b34` | `0x3c` | `0x200` |
//! | particle systems | `0x510c74` | `"particle_system"` `0x453b24` | `0x54` | `0x80` |
//! | particles | `0x51ec84` | `"particles"` `0x459e50` | `0x40` | `0x400` |
//! | particle emitters | `0x51ec88` | `"particle_emitter"` `0x459e5c` | `0x4c` | `0x100` |
//! | particle locations | `0x51ec8c` | `"particle_location"` `0x459e70` | `0x34` | `0x100` |

use pool_sizes::Pool;
use sim_objects::pool_setup::{self, Array, Place, PoolHost};

use crate::particle::table::{self as ptable, ParticleLimits};
use crate::table::{self as etable, EffectLimits};

/// The effects array and the effect locations, in `0x175b50`'s order.
pub const EFFECT_ARRAYS: [Array; 2] = [
    Array { pool: Pool::Effects, global: etable::ARRAY, name: 0x0045_3b44, size: etable::STRIDE, retail: EffectLimits::RETAIL.effects },
    Array { pool: Pool::EffectLocations, global: crate::event::LOCATIONS, name: 0x0045_3b34, size: 0x3c, retail: EffectLimits::RETAIL.locations },
];

/// The particle arrays, in `0x173de0`'s order: systems, particles,
/// emitters, locations.
pub const PARTICLE_ARRAYS: [Array; 4] = [
    Array { pool: Pool::ParticleSystems, global: ptable::SYSTEMS, name: 0x0045_3b24, size: 0x54, retail: ParticleLimits::RETAIL.systems },
    Array { pool: Pool::Particles, global: ptable::PARTICLES, name: 0x0045_9e50, size: 0x40, retail: ParticleLimits::RETAIL.particles },
    Array { pool: Pool::ParticleEmitters, global: ptable::EMITTERS, name: 0x0045_9e5c, size: 0x4c, retail: ParticleLimits::RETAIL.emitters },
    Array { pool: Pool::ParticleLocations, global: ptable::LOCATIONS, name: 0x0045_9e70, size: 0x34, retail: ParticleLimits::RETAIL.locations },
];

/// The counts `limits` gives [`EFFECT_ARRAYS`].
pub fn effect_counts(limits: EffectLimits) -> [u32; 2] {
    [limits.effects, limits.locations]
}

/// The counts `limits` gives [`PARTICLE_ARRAYS`].
pub fn particle_counts(limits: ParticleLimits) -> [u32; 4] {
    [limits.systems, limits.particles, limits.emitters, limits.locations]
}

/// Where both initialisers put their arrays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Places {
    pub effects: [Place; 2],
    pub particles: [Place; 4],
}

impl Places {
    /// Retail's: every array at retail's count in the arena.
    pub fn retail() -> Self {
        Self { effects: pool_setup::retail(&EFFECT_ARRAYS), particles: pool_setup::retail(&PARTICLE_ARRAYS) }
    }

    /// The outside bytes `effects` and `particles` need: the effect
    /// arrays' block, then the particle arrays' (each [`OUTSIDE_ALIGN`]ed).
    ///
    /// [`OUTSIDE_ALIGN`]: pool_setup::OUTSIDE_ALIGN
    pub fn outside_bytes(effects: EffectLimits, particles: ParticleLimits) -> (u32, u32) {
        (
            pool_setup::outside_bytes(&EFFECT_ARRAYS, effect_counts(effects)),
            pool_setup::outside_bytes(&PARTICLE_ARRAYS, particle_counts(particles)),
        )
    }

    /// The places for the limits, with `outside` the host memory of
    /// [`Places::outside_bytes`]' two sums, back to back (`None`: every
    /// array over retail's count stays at retail's).
    pub fn new(effects: EffectLimits, particles: ParticleLimits, outside: Option<u32>) -> Self {
        let (e, _) = Self::outside_bytes(effects, particles);
        Self {
            effects: pool_setup::plan(&EFFECT_ARRAYS, effect_counts(effects), outside),
            particles: pool_setup::plan(&PARTICLE_ARRAYS, particle_counts(particles), outside.map(|o| o + e)),
        }
    }
}

/// `0x173de0 ()`; `ret`. Returns `eax` (0).
pub async fn particles<H: PoolHost + Send>(h: &mut H, places: &[Place; 4]) -> Result<u32, H::Error> {
    for (array, place) in PARTICLE_ARRAYS.iter().zip(places) {
        pool_setup::make(h, array, *place).await?;
    }
    Ok(0)
}

/// `0x175b50 ()`: the effect arrays, then `0x173de0`'s body (retail's
/// tail jump); `ret`. Returns `eax` (0).
pub async fn effects<H: PoolHost + Send>(h: &mut H, places: &Places) -> Result<u32, H::Error> {
    for (array, place) in EFFECT_ARRAYS.iter().zip(&places.effects) {
        pool_setup::make(h, array, *place).await?;
    }
    particles(h, &places.particles).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arrays_are_the_initialisers() {
        // The pushes at 0x175b5b, 0x175b8e, 0x173dec, 0x173e24, 0x173e5d, 0x173e96.
        let pushed: Vec<u32> = EFFECT_ARRAYS.iter().chain(&PARTICLE_ARRAYS).map(Array::arena_bytes).collect();
        assert_eq!(pushed, [0x1906c, 0x788c, 0x2a5c, 0x100cc, 0x4c6c, 0x346c]);
        assert_eq!(Places::new(EffectLimits::RETAIL, ParticleLimits::RETAIL, Some(0x1000)), Places::retail());
        assert_eq!(Places::outside_bytes(EffectLimits::RETAIL, ParticleLimits::RETAIL), (0, 0));
    }

    #[test]
    fn raised_limits_split_the_outside_block_in_two() {
        let (e, p) = Places::outside_bytes(EffectLimits::RAISED, ParticleLimits::RAISED);
        assert!(e > 0 && p > 0);
        let places = Places::new(EffectLimits::RAISED, ParticleLimits::RAISED, Some(0x10_0000));
        assert_eq!(places.effects[0], Place { count: 0x1000, outside: Some(0x10_0000) });
        assert_eq!(places.particles[0].outside, Some(0x10_0000 + e));
        let last = places.particles[3];
        assert!(last.outside.unwrap() + pool_setup::bytes(last.count, 0x34) <= 0x10_0000 + e + p);
        // No block: retail's.
        assert_eq!(Places::new(EffectLimits::RAISED, ParticleLimits::RAISED, None), Places::retail());
    }
}
