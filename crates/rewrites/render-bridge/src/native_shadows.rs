//! The native shadows' switch and private-chain counters, on with the native
//! renderer (`impl.render.native`, on by default). The object shadows
//! (`0x000335e0`) are a cut (`crate::cut`): their layers draw from the scene
//! in [`SLOT`], before layer 7, at any render scale.

use hooks::{BuildError, Builder, Feature, Manifest};

pub const ID: &str = "native-shadows";

/// The view slot the object shadows draw in: slot 3, then layer 7.
pub const SLOT: frame_scene::ViewSlot = frame_scene::ViewSlot::ShadowsAndLayer7;

pub fn on(_: &hooks::Switches) -> bool {
    true
}

static CHAINS_PRIVATE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static CHAINS_SPILLED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// An object chain whose casters went into the stage's private pair
/// (native-shadow-layers.md, "A private chain").
pub fn chain_private() {
    CHAINS_PRIVATE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// A private chain whose filter stayed with the guest: its mask was copied
/// back into target 10 before the guest's quads.
pub fn chain_spilled() {
    CHAINS_SPILLED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// `render.scene` counters for private chains.
pub fn chain_counters() -> Vec<(&'static str, u64)> {
    use std::sync::atomic::Ordering;
    vec![
        (
            "scene_shadow_chains_private",
            CHAINS_PRIVATE.load(Ordering::Relaxed),
        ),
        (
            "scene_shadow_chains_spilled",
            CHAINS_SPILLED.load(Ordering::Relaxed),
        ),
    ]
}

pub struct NativeShadows;

impl Feature for NativeShadows {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "Native shadow-map production and comparison").always_on()
            .doc("docs/rewrites/native-render/lighting/native-shadows.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counter(rows: &[(&'static str, u64)], name: &str) -> u64 {
        rows.iter()
            .find(|(n, _)| *n == name)
            .map_or(u64::MAX, |r| r.1)
    }

    #[test]
    fn chain_counters_are_rows_of_the_scene() {
        let private = counter(&chain_counters(), "scene_shadow_chains_private");
        let spilled = counter(&chain_counters(), "scene_shadow_chains_spilled");
        chain_private();
        chain_private();
        chain_spilled();
        // Other tests may count too: the rows rise by at least ours.
        assert!(counter(&chain_counters(), "scene_shadow_chains_private") >= private + 2);
        assert!(counter(&chain_counters(), "scene_shadow_chains_spilled") > spilled);
    }
}
