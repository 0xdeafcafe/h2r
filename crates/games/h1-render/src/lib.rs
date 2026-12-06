//! Halo 1's side of the engine's render seams (docs/dev/multi-game.md).
//!
//! A converted Halo 1 level's models read the view's live probe where
//! their layer-3 pass fetches a cube (`tex_bump_env`'s and the other
//! stems' environment), at Reflections Planar and Full
//! (docs/rewrites/native-render/h1-live-reflections.md, "Stems"). The
//! level is known by the marker the converter writes into its lightmap
//! (`engine::render::object_lighting::light::halo1_level`).

use game_render::live_cubes::{self, LiveCubeLevel};
use guest_layout::memory::GuestMemory;

/// A converted Halo 1 level: its `ltmp` root holds `h1lm`.
struct ConvertedLevel;

impl LiveCubeLevel for ConvertedLevel {
    fn name(&self) -> &'static str {
        "h1-render: a converted Halo 1 level"
    }

    fn claims(&self, mem: &dyn GuestMemory) -> bool {
        engine::render::object_lighting::light::halo1_level(mem)
    }
}

/// Registers Halo 1's render seams. The app calls it at startup; a later
/// call (a second boot in one process) registers nothing more.
pub fn register() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| live_cubes::register(Box::new(ConvertedLevel)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::render::object_lighting::light::HALO1_MARKER;
    use guest_layout::memory::FlatMemory;

    /// A guest whose active lightmap (`[0x004e0344]`) is at 0x0050_0000
    /// and holds `marker` at `+0x38`.
    fn level(marker: u32) -> FlatMemory {
        let mut mem = FlatMemory::new(0x004e_0000, 0x3_0000);
        GuestMemory::write(&mut mem, 0x004e_0344, &0x0050_0000u32.to_le_bytes()).unwrap();
        GuestMemory::write(&mut mem, 0x0050_0038, &marker.to_le_bytes()).unwrap();
        mem
    }

    #[test]
    fn a_converted_level_is_claimed_and_a_halo2_level_is_not() {
        assert!(ConvertedLevel.claims(&level(HALO1_MARKER)));
        assert!(!ConvertedLevel.claims(&level(0)));
        assert!(!ConvertedLevel.claims(&FlatMemory::new(0, 4)), "no lightmap loaded");
    }
}
