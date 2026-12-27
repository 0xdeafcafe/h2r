//! Level lighting with no guest (docs/dev/crate-structure.md, "What each domain may use"):
//! what the game and Studio both read to light a level, from files and typed
//! values only.
//!
//! | Module | Holds |
//! |---|---|
//! | [`relight`] (`gpu`) | the lightmap bundle pick, the display-only relight reader and the object lighting query |
//! | [`level_mist`] (`gpu`) | a level's fog document as the renderer's mists |
//! | [`lightmap_state`] | the BSP's state hash (`expected_state`) |
//! | [`sky_light_package`], [`material_look_package`] | the `content/sky` and material look packages in force |
//! | [`auto_rebake`] | the rebuild at launch (the import of converted levels' own lighting): its plan, progress, card and corner line |
//! | [`rebake_job`] | the reader of a custom map bake's output lines (Studio's) |
//! | [`sky_tag_store`] | the map's `clds` and `wrld` tags put in force |
//! | [`bake_dirty`], [`bake_sched`] | what an edit invalidates of the baked lighting, and the background scheduler that mends it |
//!
//! The game's glue (`game-render`, `game-core`) keeps the guest side: the
//! loaded-BSP record, the launch import's child process, the guest's tag index.
#[cfg(feature = "gpu")]
pub mod level_mist;
#[cfg(feature = "gpu")]
pub mod relight;
pub mod lightmap_state;
pub mod sky_light_package;
pub mod sky_preset_package;
pub mod sky_selection;
pub mod material_look_package;
pub mod auto_rebake;
pub mod rebake_job;
pub mod sky_tag_store;
pub mod bake_dirty;
pub mod bake_sched;

/// A scratch directory for the unit tests, removed on drop.
#[cfg(test)]
mod tests_support {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    pub struct Temp(pub PathBuf);

    impl Temp {
        pub fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let base = std::env::var_os("TMPDIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
            let p = base.join(format!("h2-level-light-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
