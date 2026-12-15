//! The effect, particle and light initialisers as typed entries
//! (docs/engine/sim-effects/effects-parts.md, "Pool setup"): `0x175b50`
//! (`sim_effects::setup::effects`, with `0x173de0`'s body in place of its
//! tail jump), `0x173de0` (`sim_effects::setup::particles`) and `0xbffa0`
//! (`sim_objects::lights::setup::initialize`). Each array is made at the
//! count [`LIMITS`] gives it; the entries never run the lifted bodies.
//!
//! | Callee | Registers in | Out |
//! |---|---|---|
//! | `[[0x510c2c]]` (`0x124700`) the game-state allocator | `ecx` the allocator; stack: bytes | `eax` the block |
//! | `0x163ba0` the arena's size CRC (lights) | `eax` a word holding `0xc`, `edi` 4; stack: `0x4e608c` | `eax` |
//! | `0x1cabc0` the cluster table (lights) | stack: `0x4e0310`, `0x453234`, 0 | `eax` |
//!
//! The arena gives every array retail's bytes, whatever its count, so the
//! game-state block keeps retail's layout and size checksum. An array over
//! retail's count is laid out in one block of host-owned guest memory
//! (`Builder::guest_alloc`, the hooks arena) outside the game-state block;
//! with no room there every array stays at retail's count and a gap is
//! logged once. Such an array is not in the block checkpoints, co-op joins
//! and film start points carry (the doc's "Pool setup" says what that
//! leaves).

use guest_layout::entry::{Cx, EntryError, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use hooks::Builder;
use runtime::guest::Permissions;
use sim_effects::drops::{self, Pool};
use sim_effects::particle::table::ParticleLimits;
use sim_effects::setup::{self as fx, Places};
use sim_effects::table::EffectLimits;
use sim_objects::lights::LightLimits;
use sim_objects::lights::setup::{self as lights, LightSetupHost};
use sim_objects::pool_setup::{Place, PoolHost};

pub const LABEL_EFFECTS: &str = "pool setup: effects 175b50";
pub const LABEL_PARTICLES: &str = "pool setup: particles 173de0";
pub const LABEL_LIGHTS: &str = "pool setup: lights bffa0";

/// The counts the game makes its effect, light and particle arrays at.
/// Retail's keep every byte the lifted initialisers write; a count over
/// retail's moves that array out of the game-state block.
pub const LIMITS: Limits = Limits::RETAIL;

/// One `Limits` per store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub effects: EffectLimits,
    pub lights: LightLimits,
    pub particles: ParticleLimits,
}

impl Limits {
    pub const RETAIL: Self = Self { effects: EffectLimits::RETAIL, lights: LightLimits::RETAIL, particles: ParticleLimits::RETAIL };
}

/// Bytes below the entry's `ESP` the light entry keeps for the size word
/// `0x163ba0` reads (retail's `push ecx` slot, `[esp-4]`).
const LOCALS: u32 = 0x10;

/// Where every array goes for `limits`: the outside block, when some
/// array is over retail's count, from `alloc` (none: retail's counts).
/// The effect arrays' share of the block comes first, then the
/// particles', then the lights'.
pub fn places(limits: Limits, alloc: impl FnOnce(u32) -> Option<u32>) -> (Places, Place) {
    let (e, p) = Places::outside_bytes(limits.effects, limits.particles);
    let l = lights::outside_bytes(limits.lights);
    let total = e + p + l;
    let base = if total == 0 { None } else { alloc(total) };
    if total != 0 && base.is_none() {
        logging::warn_once!(
            target: "gap",
            "pool setup: no room for {total:#x} bytes of guest memory outside the game-state block; the effect, light and particle arrays stay at retail's counts"
        );
    }
    (Places::new(limits.effects, limits.particles, base), lights::place(limits.lights, base.map(|b| b + e + p)))
}

/// The live host: guest memory and the guest callees.
struct Host {
    cx: Cx,
}

impl PoolHost for Host {
    type Error = EntryError;

    fn mem<R>(&mut self, f: impl FnOnce(&mut dyn GuestMemory) -> Result<R, MemFault>) -> Result<R, EntryError> {
        Ok(self.cx.write(f)?)
    }

    async fn alloc(&mut self, allocator: u32, bytes: u32) -> Result<u32, EntryError> {
        let target = self.cx.read(|m| m.u32(allocator).and_then(|vtable| m.u32(vtable)))?;
        let c = GuestCall::new(target).ecx(allocator).args([bytes]).reserve(LOCALS);
        Ok(self.cx.call_as("pool setup: the game-state allocator", c).await?.eax)
    }
}

impl LightSetupHost for Host {
    async fn size_crc(&mut self, size: u32) -> Result<u32, EntryError> {
        let slot = self.cx.entry().esp.wrapping_sub(4);
        self.cx.write(|m| m.set_u32(slot, size))?;
        let c = GuestCall::new(lights::SIZE_CRC).eax(slot).edi(4).args([lights::ARENA_CRC]).reserve(LOCALS);
        Ok(self.cx.call_as("pool setup: arena size crc 163ba0", c).await?.eax)
    }

    async fn clusters(&mut self, table: u32, name: u32) -> Result<u32, EntryError> {
        let c = GuestCall::new(lights::CLUSTERS_CREATE).args([table, name, 0]).reserve(LOCALS);
        Ok(self.cx.call_as("pool setup: light clusters 1cabc0", c).await?.eax)
    }
}

const EFFECT_POOLS: [Pool; 2] = [Pool::Effect, Pool::EffectLocation];
const PARTICLE_POOLS: [Pool; 4] = [Pool::ParticleSystem, Pool::Particle, Pool::ParticleEmitter, Pool::ParticleLocation];

fn note_made(pools: &[Pool], places: &[Place]) {
    for (&p, place) in pools.iter().zip(places) {
        drops::made(p, place.count);
    }
}

/// `0x173de0 ()`; `ret`, `eax` 0.
pub async fn particles_entry(cx: Cx, places: [Place; 4]) -> EntryResult {
    let mut h = Host { cx };
    let eax = fx::particles(&mut h, &places).await?;
    note_made(&PARTICLE_POOLS, &places);
    Ok(Ret::new(eax, 0))
}

/// `0x175b50 ()`; `ret`, `eax` 0.
pub async fn effects_entry(cx: Cx, places: Places) -> EntryResult {
    let mut h = Host { cx };
    let eax = fx::effects(&mut h, &places).await?;
    note_made(&EFFECT_POOLS, &places.effects);
    note_made(&PARTICLE_POOLS, &places.particles);
    Ok(Ret::new(eax, 0))
}

/// `0xbffa0 ()`; `ret`, `eax` the last callee's.
pub async fn lights_entry(cx: Cx, place: Place) -> EntryResult {
    let mut h = Host { cx };
    let eax = lights::initialize(&mut h, place).await?;
    note_made(&[Pool::Light], &[place]);
    Ok(Ret::new(eax, 0))
}

/// The registry row: no table body is replaced; the entries' guest calls
/// are declared before they install.
pub const TYPED: crate::typed_entries::TypedEntries =
    crate::typed_entries::TypedEntries { entries: &[], calls: &[fx::GUEST_CALLS, lights::GUEST_CALLS], install };

pub(crate) fn install(b: &mut Builder) {
    let (fx_places, light) = places(LIMITS, |n| {
        b.guest_alloc(n, Permissions::RW)
            .inspect_err(|e| logging::warn!(target: "gap", "pool setup: {e}"))
            .ok()
    });
    let particles = fx_places.particles;
    b.raw()
        .implement_async(&points::EFFECTS_INITIALIZE, LABEL_EFFECTS, move |cx| -> EntryFuture { Box::pin(effects_entry(cx, fx_places)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::PARTICLES_INITIALIZE, LABEL_PARTICLES, move |cx| -> EntryFuture { Box::pin(particles_entry(cx, particles)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::LIGHTS_INITIALIZE, LABEL_LIGHTS, move |cx| -> EntryFuture { Box::pin(lights_entry(cx, light)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
