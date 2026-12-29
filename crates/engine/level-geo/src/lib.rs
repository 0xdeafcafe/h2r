//! A structure's geometry as flat arrays with typed 32-bit ids, owned by
//! Rust and free of the guest and the GPU (docs/engine/wide-geometry.md).
//!
//! One store, two sources: a retail map's sections widen losslessly into
//! it ([`render::WideSection::from_retail`]); a wide map's come from its
//! `wgeo` tag. The renderer and the sim crates both read it, and neither
//! depends on the other.
//!
//! - [`ids`]: the id newtypes and the boundary functions that pack them
//!   into the guest's `u16` fields, refusing ([`Narrow`]) what does not fit.
//! - [`limits`]: [`GeoLimits`], the counts a level may reach, and
//!   [`GeoLimits::RETAIL`]; [`GeoCaps`], the `wgeo` blocks a build reads.
//! - [`paths`]: the `wgeo` path refs block, each wide structure surface's
//!   pathfinding ref, and the retail refs it is written from.
//! - [`lit`]: the `wgeo` lit block, each collision leaf's run of lightmap
//!   triangles with each candidate's plane, and the retail tables it is
//!   written from.
//! - [`physics`]: the type 7 physics key and [`StructureGeo`], a wide
//!   structure's collidables and their polygons.
//! - [`render`]: render sections with `u32` indices and ranges.
//! - [`wgeo`]: the `wgeo` tag's root and its `render` block (the
//!   `collision` block's codec is `sim_collision::bsp::wide`).
//! - [`store`]: a structure's `wgeo` tag read from its map file, held to
//!   the `sbsp`'s part table, and the sections a map-file reader takes.
//! - [`wide_bsp`]: a collision BSP with `u32` ids, game-neutral, and the
//!   reader of a retail `sbsp`'s collision into it.
//! - [`entry`]: the game-neutral entry to a `wgeo` tag: wide sections and
//!   neutral BSPs written as its root and raw blocks, the one writer the
//!   twin and the converters share.
//! - [`twin`]: a map's wide twin written: its structures' sections moved
//!   into `wgeo` tags, with their collision, path refs and type 7 MOPP when
//!   a collision writer is given.

pub mod ids;
pub mod limits;
pub mod lit;
pub mod paths;
pub mod physics;
pub mod wide_bsp;
#[cfg(feature = "sections")]
pub mod render;
#[cfg(feature = "sections")]
pub mod wgeo;
#[cfg(feature = "sections")]
pub mod shared;
#[cfg(feature = "sections")]
pub mod store;
#[cfg(feature = "sections")]
pub mod entry;
#[cfg(feature = "sections")]
pub mod twin;

// The tag definitions for `wgeo`'s test of the `wgeo` file.
#[cfg(all(test, feature = "sections"))]
tag_defs_data::install_for_tests!();

pub use ids::{
    ClusterId, EdgeId, LeafId, Narrow, PlacementId, PlaneId, SectionId, SurfaceId, VertexId,
};
pub use limits::{GeoCaps, GeoLimits};
pub use physics::{Collidable, Pane, StructureGeo};
#[cfg(feature = "sections")]
pub use render::WideSection;

/// A structure's geometry and the limits it is held to.
#[cfg(feature = "sections")]
#[derive(Clone, Debug, PartialEq)]
pub struct LevelGeo {
    pub limits: GeoLimits,
    /// Render sections, indexed by [`SectionId`].
    pub sections: Vec<WideSection>,
}

#[cfg(feature = "sections")]
impl LevelGeo {
    /// An empty level held to `limits`.
    pub fn new(limits: GeoLimits) -> Self {
        Self {
            limits,
            sections: Vec::new(),
        }
    }

    /// A retail structure's sections, widened, under [`GeoLimits::RETAIL`].
    pub fn from_retail<'a>(
        sections: impl IntoIterator<Item = &'a tags::geometry::Section>,
    ) -> Self {
        Self {
            limits: GeoLimits::RETAIL,
            sections: sections.into_iter().map(WideSection::from_retail).collect(),
        }
    }

    /// The section with this id, if there is one.
    pub fn section(&self, id: SectionId) -> Option<&WideSection> {
        self.sections.get(usize::try_from(id.get()).ok()?)
    }

    /// Whether every section is within the level's limits.
    pub fn fits(&self) -> Result<(), Narrow> {
        self.sections.iter().try_for_each(|s| s.fits(&self.limits))
    }
}

#[cfg(all(test, feature = "sections"))]
mod tests {
    use super::*;

    #[test]
    fn an_empty_level_fits_and_names_no_section() {
        let level = LevelGeo::new(GeoLimits::RETAIL);
        assert_eq!(level.fits(), Ok(()));
        assert!(level.section(SectionId::new(0)).is_none());
        assert!(level.section(SectionId::NONE).is_none());
        assert_eq!(LevelGeo::from_retail(std::iter::empty()), level);
    }
}
