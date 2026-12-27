//! The effects phase of the tick, independent of guest memory
//! (docs/engine/sim-effects/effects-parts.md).
//!
//! - [`table`]: the effects pool (`Effect` records, the world's effects
//!   store) and [`rows`], what the walk's row reaches in the `World`.
//! - [`walk`]: the effect array walk of the phase entry `0x176e40`, in
//!   retail order, over the pool. `engine::effects_seam` runs it as a
//!   `World` row, so the driver makes no guest call for the phase.
//! - [`attachment`]: the delete's salt check, the object forgetting the
//!   effect.
//! - [`bodies`]: the alive test `0x1794e0`, the cull `0x179730` and the
//!   delete `0x1774f0` the walk calls, `async` over hosts whose methods
//!   are their guest calls.
//! - [`parts`]: the part creation switch `0x17a8a0` names each part's class
//!   by its tag group, and whether it touches the sim.
//! - [`damage`]: a damage part's record (`0x88` bytes), built exactly as
//!   the switch's `jpt!` arm builds it before it calls the area damage.
//! - [`object`], [`sound`], [`character`], [`coln`], [`decal`], [`light`]:
//!   each part's leaf calls and draws, as the switch's `obje`, `snd!`,
//!   `char`, `coln`, `deca` and `ligh` arms make them.
//! - [`event`]: the event clock's leaves `0x177c20`, `0x179190`, `0x1782a0`
//!   and `0x17add0`, over guest memory.
//! - [`lifecycle`]: the stop `0x177310`, the release `0x1771a0` and their
//!   leaves (`0x17ae50`, `0x18a750`, `0x0c40f0`) over the effects store;
//!   the restart `0x177260` is [`bodies::restart`].
//! - [`safety`]: the save policy's effects query `0x1778d0` with its node
//!   matrix copy `0x17aec0`, over the effects and objects stores.
//! - [`tree`]: the alive test's three object leaves (`badc0`, `baf80`,
//!   `1794a0` with `b9ce0`) over the objects store.
//! - [`visibility`]: the cull's cluster and seen tests over the render
//!   side's globals.
//! - [`cone`]: the random direction in a cone `0x146320` the update's
//!   accelerations turn by, on the x87 model and `simd`.
//! - [`view`]: the camera kind `0x155760` and a particle system's view
//!   `0x17b270`, the update's two view tests.
//! - [`systems`]: the effect's particle systems torn down: the clear
//!   `0x177460`, the system delete `0x174180` and their leaves, over guest
//!   memory and the effect's words ([`systems::Records`]).
//! - [`random`]: the shared stream's two draws, run on the guest's x87
//!   state with the recompiler's x87 helpers.
//! - [`dispatch`]: what the switch's Rust entry does with each part.
//! - [`drops`]: the allocations the guest's effect, light and particle
//!   arrays refused when full, counted by array.
//! - [`particle`]: the particle, emitter and system pools, the update
//!   `0x247140`, the birth data and the 30 Hz stepper Theater plays with.
//! - [`setup`]: the effect and particle initialisers `0x175b50` and
//!   `0x173de0`, each array at its `Limits` count.
//! - [`scene`]: decal, light and lens flare parts as events for the
//!   renderer's scene. They live in Rust, never in guest memory, so the
//!   arena hash does not see them.
//! - [`decals`]: the decal store (records, buckets, the overlap history,
//!   the kept counts, the vertices) and its life, from `0x17d190..0x17d860`
//!   and the record functions emit calls (docs/engine/wide-geometry.md,
//!   "Decals").
//! - [`decal_build`]: the decal builder over Rust state: the level as
//!   [`decal_build::DecalWorld`], the frame and work types, and setup
//!   `0x17ef10`.
//! - [`page_pool`]: the page pool `0x13d170` the decal vertices and the
//!   resource, texture, geometry and sound caches allocate from, over its
//!   guest record (docs/engine/sim-effects/page-pool.md).
//!
//! A part Rust cannot answer panics with its cause; nothing runs the
//! guest's arm.

#![forbid(unsafe_code)]

pub mod vertex_shader_cache;
pub mod occlusion;
pub mod particle_registers;
pub mod screen_interpolators;
pub mod screen_quad;
pub mod attachment;
pub mod bodies;
pub mod character;
pub mod coln;
pub mod cone;
pub mod damage;
pub mod decal;
pub mod decal_build;
pub mod decals;
pub mod dispatch;
pub mod drops;
pub mod event;
pub mod lifecycle;
pub mod light;
pub mod object;
pub mod page_pool;
pub mod parts;
pub mod particle;
pub mod random;
pub mod rows;
pub mod safety;
pub mod scene;
pub mod setup;
pub mod sound;
pub mod systems;
pub mod table;
pub mod tree;
pub mod view;
pub mod visibility;
pub mod walk;

pub use parts::{Part, PartClass};
pub use table::{Effect, EffectTable};
