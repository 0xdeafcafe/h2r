//! Map packages (docs/formats/content/maps.md): a map is a base plus layers.
//!
//! - [`Manifest`]: a package's `manifest.toml`.
//! - [`MapId`]: the identity of a map, the SHA-256 of its manifest's
//!   identity in canonical JSON.
//! - [`patch`]: PPF 1/2/3, IPS and BPS readers; offset patches become
//!   [`patch::Overlay`]s laid over the base as it streams.
//! - [`Library`]: the packages under `<data>/maps/`, and the resolver that
//!   turns a map name into the bytes to serve.
//! - [`store`]: writing packages and `active.toml` (the editor's side).
//! - [`campaign_list`]: campaigns past Halo 2's own, as 1.0's campaign level
//!   list records (docs/games/h1-runtime/campaign-picker.md).
//! - [`package`]: Studio's packages: manifest, lock, id and the load order
//!   (docs/apps/studio/studio-redesign.md).
//! - [`playlist`]: a hopper fragment, what a `playlist` item holds.
//! - [`level_doc`]: a level's changed placements, what a `level` item holds
//!   (docs/tools/scenario-edit/level-document.md).
//! - [`plants_doc`]: the plants laid in a level, what a `plants` item holds
//!   (docs/tools/scenario-edit/plants-document.md).
//! - [`fog_doc`]: a level's own air and mist, what a `fog` item holds
//!   (docs/tools/scenario-edit/fog-document.md).
//! - [`creatures_doc`]: a level's flocks, what a `creatures` item holds
//!   (docs/tools/scenario-edit/creatures-document.md).
//! - [`map_pack`]: the Multiplayer Map Pack's maps, which packages can
//!   take as their base.
//! - [`disc_mark`]: the mark on what is built from the player's own disc,
//!   and the ways off the machine it is refused.
//! - [`map_recipe`]: what of such a map is shared instead.
//! - [`patch_lvl`] and [`map_list`]: 1.0's multiplayer map list entries,
//!   read from the Map Pack and built for new maps.
//!
//! Nothing here holds game data: packages name the user's disc maps by name
//! and hash, and the tests use synthetic maps.
mod bytes;
pub mod air_doc;
pub mod campaign_list;
mod canonical;
pub mod controls;
pub mod creatures_doc;
pub mod disc_mark;
pub mod forge;
mod id;
pub mod level_doc;
pub mod manifest;
pub mod map_list;
pub mod map_pack;
pub mod map_recipe;
pub mod fog_doc;
/// The names a new map's package and a campaign's folder use on disk,
/// shared by the game and the commands that write them.
pub mod names;
pub mod own_vr;
pub mod package;
pub mod patch;
pub mod patch_lvl;
pub mod plants_doc;
pub mod playlist;
pub mod script_names;
pub mod skull_about;
pub mod skull_set;
mod resolve;
pub mod store;

pub use canonical::{NotInteger, canonicalize};
pub use id::{BuiltInputs, FORGE_BUILD, LEVEL_FORMAT, LevelId, LevelInputs, MapId};
/// Cache map types used when resolving and validating package contents.
pub use map;
pub use manifest::{HudSwap, LevelHud, Manifest, ManifestError, Origin, Swap, Variant};
pub use resolve::{
    ACTIVE_FILE, BaseRef, CACHE_DIR, DEFAULT_CACHE_CAP, Data, DiscHashes, Library, Package,
    ResolveError, Resolved, repair_checksum,
};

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
