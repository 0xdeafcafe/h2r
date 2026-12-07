//! Which of a Halo 3 level's two lightmap bundles lights it
//! (docs/games/h3/lighting.md, "Our bake"): the level's own, Halo 3's
//! converted bundle, or ours, our bake of the converted level fitted to
//! it. Lighting Retail draws the level's own; Evolved and Dynamic draw
//! ours, and the level's own while ours is not baked. The world's
//! materials ([`crate::world::H3World`]) and the object probes
//! ([`crate::objects::Level::probes`]) take the same pick, so a Halo 1, 2
//! or 3 object is lit by the bundle the level beside it shows.

/// The bundle that lights the level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// The level's own bundle (Halo 3's, converted).
    Own,
    /// Our bake of the level.
    Ours,
}

/// The pick for the Lighting row: `rebaked` is
/// `native_render::options::lightmaps_rebaked()` (Evolved, Dynamic, or
/// `lightmap.source 2`); `ours` whether our bake of the level is loaded.
pub fn pick(rebaked: bool, ours: bool) -> Pick {
    if rebaked && ours { Pick::Ours } else { Pick::Own }
}

/// The pick the row makes now.
pub fn now(ours: bool) -> Pick {
    pick(native_render::options::lightmaps_rebaked(), ours)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retail_picks_the_levels_own_and_evolved_picks_ours() {
        assert_eq!(pick(false, true), Pick::Own, "Retail: Halo 3's bundle even with ours baked");
        assert_eq!(pick(true, true), Pick::Ours, "Evolved and Dynamic: ours");
        assert_eq!(pick(true, false), Pick::Own, "ours not baked: the level's own");
        assert_eq!(pick(false, false), Pick::Own);
    }
}
