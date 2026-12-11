//! The files our own lighting and materials bake write beside a level, and
//! the readers the game uses on them.
//!
//! - [`lightmap_bundle`]: the `.h2lm` file of our own lighting bake
//!   (docs/engine/native-render/lighting/gpu-lightmaps.md, "The layout").
//! - [`lightmap_recipe`]: a `lightmap` item's recipe, resolved over the
//!   package stack, and the state hash a bundle is named by ("Install").
//! - [`texture_pack`]: the `.h2tp` texture pack of a BSP's Halo 3 materials
//!   (docs/games/h3/materials.md).
//! - [`water_pack`]: a BSP's water maps.
//! - [`frame`]: the zstd frame the `.h2lm` and `.h2lb` files are written in.
//! - [`water_authored`]: the water an author places on a level, a package
//!   item laid into the level's water pack (docs/engine/native-render/water.md,
//!   "Placed water").
//! - [`relight`]: private display pages from one owner-disc lighting split.
//!
//! Nothing here holds game data: the tests use synthetic levels.
pub mod frame;
pub mod lightmap_bundle;
pub mod lightmap_recipe;
pub mod live_bounce;
pub mod relight;
pub mod texture_pack;
pub mod water_authored;
pub mod water_pack;

#[cfg(test)]
pub(crate) mod testutil {
    /// A tiny deterministic generator (xorshift64*), so failures replay.
    pub(crate) struct Rng(u64);
    impl Rng {
        pub(crate) fn new(seed: u64) -> Self {
            Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
        }
        pub(crate) fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }
        pub(crate) fn below(&mut self, n: u64) -> u64 {
            self.next() % n.max(1)
        }
        pub(crate) fn bytes(&mut self, n: usize) -> Vec<u8> {
            (0..n).map(|_| self.next() as u8).collect()
        }
    }
}
