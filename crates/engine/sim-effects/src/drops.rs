//! Allocations the guest's effect, light and particle arrays refused
//! because they were full (docs/engine/sim-effects/effects-parts.md, "Pool
//! limits"). Each array is the size its initialiser gives it
//! (`sim_bridge::sim_pool_setup`, from [`EffectLimits`], [`LightLimits`] and
//! [`ParticleLimits`]; [`capacity`]), and a full array makes `datum_new`
//! (`0x16b840`) answer -1: the effect, light or particle is not made and the
//! game carries on. Each refusal is counted here, by array, from the last
//! map load ([`reset`]); the process's first of each array is logged, the
//! rest only counted.
//! `sim.arms` shows them as the `pools` subsystem.
//!
//! The counts come from the observer `sim_bridge::sim_effects_parts` puts
//! after `0x16b840` (a refusal on one of these arrays) and from the Rust
//! allocations of the same arrays ([`crate::systems::create`]). A Rust
//! table with no guest (the Theater stepper's) counts its own refusals
//! (`Slab::dropped`, `EffectTable::dropped`, `LightTable::dropped`).

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use sim_objects::lights::LightLimits;

use crate::particle::table::ParticleLimits;
use crate::table::EffectLimits;

/// One of the guest's arrays whose refusals are counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pool {
    /// `[0x4ea93c]`, `0x190` bytes an element (`0x175b50`).
    Effect,
    /// `[0x4ea938]`, the effects' locations, `0x3c` bytes (`0x175b50`).
    EffectLocation,
    /// `[0x4e030c]`, `0x110` bytes (`0xbffa0`).
    Light,
    /// `[0x51ec84]`, `0x40` bytes (`0x173de0`).
    Particle,
    /// `[0x51ec88]`, `0x4c` bytes (`0x173de0`).
    ParticleEmitter,
    /// `[0x510c74]`, `0x54` bytes (`0x173de0`).
    ParticleSystem,
    /// `[0x51ec8c]`, the systems' locations, `0x34` bytes (`0x173de0`).
    ParticleLocation,
}

impl Pool {
    pub const ALL: [Pool; 7] = [
        Pool::Effect,
        Pool::EffectLocation,
        Pool::Light,
        Pool::Particle,
        Pool::ParticleEmitter,
        Pool::ParticleSystem,
        Pool::ParticleLocation,
    ];

    /// The name `sim.arms` reports it under (`pools.<name>`).
    pub fn name(self) -> &'static str {
        match self {
            Pool::Effect => "effect",
            Pool::EffectLocation => "effect_location",
            Pool::Light => "light",
            Pool::Particle => "particle",
            Pool::ParticleEmitter => "particle_emitter",
            Pool::ParticleSystem => "particle_system",
            Pool::ParticleLocation => "particle_location",
        }
    }

    /// The guest word holding the array's header address.
    pub fn global(self) -> u32 {
        match self {
            Pool::Effect => crate::table::ARRAY,
            Pool::EffectLocation => crate::event::LOCATIONS,
            Pool::Light => guest_layout::global::LIGHTS.base,
            Pool::Particle => crate::particle::table::PARTICLES,
            Pool::ParticleEmitter => crate::particle::table::EMITTERS,
            Pool::ParticleSystem => crate::particle::table::SYSTEMS,
            Pool::ParticleLocation => crate::particle::table::LOCATIONS,
        }
    }

    /// The elements retail's initialiser gives the array.
    pub fn retail(self) -> u32 {
        match self {
            Pool::Effect => EffectLimits::RETAIL.effects,
            Pool::EffectLocation => EffectLimits::RETAIL.locations,
            Pool::Light => LightLimits::RETAIL.lights,
            Pool::Particle => ParticleLimits::RETAIL.particles,
            Pool::ParticleEmitter => ParticleLimits::RETAIL.emitters,
            Pool::ParticleSystem => ParticleLimits::RETAIL.systems,
            Pool::ParticleLocation => ParticleLimits::RETAIL.locations,
        }
    }

    /// The pool whose array `header` is, reading each pool's global with
    /// `pointer` (`None` for an unreadable word). A header no global names
    /// is none of these.
    pub fn of_header(header: u32, pointer: impl Fn(u32) -> Option<u32>) -> Option<Pool> {
        if header == 0 {
            return None;
        }
        Pool::ALL.into_iter().find(|p| pointer(p.global()) == Some(header))
    }
}

static DROPS: [AtomicU64; Pool::ALL.len()] = [const { AtomicU64::new(0) }; Pool::ALL.len()];
/// The count each array was made at; 0 until its initialiser ran here
/// (retail's is then assumed).
static MADE: [AtomicU32; Pool::ALL.len()] = [const { AtomicU32::new(0) }; Pool::ALL.len()];

/// `pool`'s array was made with `count` elements (`sim_bridge::sim_pool_setup`).
pub fn made(pool: Pool, count: u32) {
    MADE[pool as usize].store(count, Ordering::Relaxed);
}

/// The elements `pool`'s array was made with: what its initialiser gave it
/// in this process, else retail's.
pub fn capacity(pool: Pool) -> u32 {
    match MADE[pool as usize].load(Ordering::Relaxed) {
        0 => pool.retail(),
        n => n,
    }
}

/// Count one refusal of `pool`; the process's first is logged. Returns the
/// count with it.
pub fn note(pool: Pool) -> u64 {
    let before = DROPS[pool as usize].fetch_add(1, Ordering::Relaxed);
    if before == 0 {
        logging::warn_once!(
            target: "pools",
            key: pool.name(),
            "pools: the guest's {} array is full ({} elements): one was not made. Later refusals are counted (sim.arms pools.{}), not logged",
            pool.name(),
            capacity(pool),
            pool.name()
        );
    }
    before + 1
}

/// Every count back to 0: a map load (`sim_bridge::sim_effects_parts`).
pub fn reset() {
    for d in &DROPS {
        d.store(0, Ordering::Relaxed);
    }
}

/// The refusals of `pool` since the last map load.
pub fn count(pool: Pool) -> u64 {
    DROPS[pool as usize].load(Ordering::Relaxed)
}

/// Every pool's refusals, in [`Pool::ALL`] order.
pub fn all() -> [(Pool, u64); Pool::ALL.len()] {
    Pool::ALL.map(|p| (p, count(p)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_pool_is_found_by_its_header_and_nothing_else_is() {
        let headers = |w: u32| Pool::ALL.iter().position(|p| p.global() == w).map(|i| 0x8000_0000 + 0x100 * i as u32);
        for (i, p) in Pool::ALL.into_iter().enumerate() {
            assert_eq!(Pool::of_header(0x8000_0000 + 0x100 * i as u32, headers), Some(p));
        }
        assert_eq!(Pool::of_header(0x1234_0000, headers), None);
        // A null array is no pool, even where a global is still 0.
        assert_eq!(Pool::of_header(0, |_| Some(0)), None);
        assert_eq!(Pool::of_header(0x8000_0000, |_| None), None);
    }

    #[test]
    fn retail_numbers_are_the_initialisers() {
        let got: Vec<u32> = Pool::ALL.map(Pool::retail).to_vec();
        assert_eq!(got, [0x100, 0x200, 350, 0x400, 0x100, 0x80, 0x100]);
    }

    /// The counters are the process's, shared with other tests: each note
    /// raises its pool's count by at least one.
    #[test]
    fn a_note_counts_its_pool() {
        let before = count(Pool::ParticleLocation);
        let after = note(Pool::ParticleLocation);
        assert!(after > before);
        assert!(count(Pool::ParticleLocation) >= after);
        assert!(all().iter().any(|&(p, n)| p == Pool::ParticleLocation && n >= after));
    }
}
