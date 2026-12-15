//! The game-neutral entry to a `wgeo` tag (docs/engine/wide-geometry.md,
//! "The neutral entry"): a structure's geometry as `u32`-indexed render
//! sections and neutral collision BSPs ([`crate::wide_bsp`]), written as a
//! `wgeo` tag's root and raw blocks. It holds a level that never existed
//! in retail form as well as a retail one: the twin ([`crate::twin`])
//! reads a retail structure into it, a converter builds one from its own
//! data, and both write through [`write`] and [`Wgeo::add_to`].
//!
//! The render block is [`wgeo::encode_render`] of the sections. The
//! collision block, the MOPP over the collidables keyed type 7 and the
//! path refs block come from a [`CollisionWriter`] when the level has
//! collision: this crate has no collision codec (`sim-collision` depends on
//! it), so the caller hands one in (`sim_collision_bridge::wide_twin`).
//! The lit block ([`crate::lit`]) is the level's own, encoded here.

use map::build::{Block, RawRef, TagPayload, TagSet};
use map::{FourCC, TagId};

use crate::limits::GeoLimits;
use crate::lit::{self, Lit};
use crate::paths;
use crate::render::WideSection;
use crate::store::Error;
use crate::wgeo;
use crate::wide_bsp::{WideBsp, WidePlacement};

/// File alignment of a `wgeo` raw block (local raw resources are at least
/// `0x200`-aligned, docs/formats/map/map-builder.md).
pub const RAW_ALIGN: u32 = 0x200;

/// One structure's collision as a [`CollisionWriter`] writes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Collision {
    /// The `wgeo` collision block: the structure BSP, then each instanced
    /// definition's in index order (`sim_collision::bsp::wide::encode_collision`).
    pub block: Vec<u8>,
    /// The `sbsp+0x1e0` block: a MOPP code object over the structure's
    /// collidables, each keyed type 7 in `physics::order`
    /// (`mopp::build` over `StructureGeo::keyed_polygons`).
    pub mopp: Vec<u8>,
    /// Surfaces of the structure BSP (the block's BSP 0): the path refs
    /// block holds one ref each.
    pub surfaces: u32,
    /// Collidables in key order, and those with a polygon, which the MOPP
    /// keys.
    pub collidables: u32,
    pub keyed: u32,
    /// Surfaces whose breakable flag the writer cleared: a wide BSP holds
    /// no breakable surface (`Bsp::from_wide`), so they are solid.
    pub breakable: u32,
    /// Surfaces whose ring does not read: in the block with no ring, keyed
    /// by no polygon.
    pub ringless: u32,
}

/// What writes a structure's collision. This crate has no collision codec
/// (`sim-collision` depends on it), so the caller hands one in:
/// `sim_collision_bridge::wide_twin` through `h2 maps widen` and the
/// converters.
pub trait CollisionWriter {
    /// The collision of a structure whose BSPs are `bsps` (the structure's,
    /// then each instanced definition's) and whose placements are
    /// `placements`, under `limits`. An error names what was refused.
    fn write(&self, bsps: &[WideBsp], placements: &[WidePlacement], limits: &GeoLimits) -> Result<Collision, Error>;
}

/// A structure's collision in the neutral form, with its path refs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LevelCollision {
    /// The structure BSP, then each instanced definition's.
    pub bsps: Vec<WideBsp>,
    pub placements: Vec<WidePlacement>,
    /// Each structure surface's pathfinding ref ([`paths`]), one per
    /// surface of `bsps[0]`; none writes no path refs block.
    pub path_refs: Option<Vec<u32>>,
    /// Each collision BSP's leaf runs of lightmap triangles ([`lit`]),
    /// one owner per BSP of `bsps`; none writes no lit block. The twin
    /// converts the retail tables ([`lit::retail`]); a converter passes
    /// its own.
    pub lit: Option<Lit>,
}

/// One structure's geometry, game-neutral (module docs).
#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    /// The limits the `wgeo` root records and every block is checked
    /// against ([`covering`] for a level past retail's).
    pub limits: GeoLimits,
    /// The scenario structure slot.
    pub slot: u32,
    /// Render sections: clusters, then instanced definitions.
    pub sections: Vec<WideSection>,
    /// The collision; none writes a render-only tag.
    pub collision: Option<LevelCollision>,
}

/// A written `wgeo` tag: its root and the raw blocks it places.
#[derive(Clone, Debug, PartialEq)]
pub struct Wgeo {
    /// The root, its raw references unplaced (offset 0) until
    /// [`Wgeo::add_to`] places them.
    pub root: wgeo::Root,
    pub render: Vec<u8>,
    /// The writer's collision: its block and MOPP.
    pub collision: Option<Collision>,
    /// The path refs block's bytes ([`paths::encode`]).
    pub path_refs: Option<Vec<u8>>,
    /// The lit block's bytes ([`lit::encode`]).
    pub lit: Option<Vec<u8>>,
}

/// The smallest limits at least `base` that hold `sections` and `bsps`:
/// each section's vertices, indices and parts, each BSP's surfaces,
/// planes, edges and vertices.
pub fn covering(base: GeoLimits, sections: &[WideSection], bsps: &[WideBsp]) -> GeoLimits {
    let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
    let mut l = base;
    for s in sections {
        l.section_vertices = l.section_vertices.max(s.vertex_count);
        l.section_indices = l.section_indices.max(n(s.indices.len()));
        l.section_parts = l.section_parts.max(n(s.parts.len()));
    }
    for b in bsps {
        l.surfaces = l.surfaces.max(n(b.surfaces.len()));
        l.planes = l.planes.max(n(b.planes.len()));
        l.edges = l.edges.max(n(b.edges.len()));
        l.vertices = l.vertices.max(n(b.vertices.len()));
    }
    l
}

/// The `wgeo` tag of `level`: every section checked against the level's
/// limits and encoded; with collision, the writer's block and MOPP and the
/// path refs and the lit block. Refused by name: a section past the
/// limits, a BSP past them, collision with no writer, a writer's refusal,
/// path refs whose count is not the structure BSP's surfaces, a lit block
/// whose owners are not the BSPs or that does not read under the limits,
/// or a block past 4 GiB.
pub fn write(level: &Level, writer: Option<&dyn CollisionWriter>) -> Result<Wgeo, Error> {
    for (i, s) in level.sections.iter().enumerate() {
        s.fits(&level.limits).map_err(|e| format!("section {i}: {e}"))?;
    }
    let render = wgeo::encode_render(&level.sections);
    let count = u32::try_from(level.sections.len()).map_err(|_| "more than 4G sections")?;
    let mut root = wgeo::Root::new(level.limits, count);
    root.structure = level.slot;
    root.render = raw_ref(&render, "render")?;
    let mut out = Wgeo { root, render, collision: None, path_refs: None, lit: None };
    let Some(c) = &level.collision else {
        return Ok(out);
    };
    let Some(writer) = writer else {
        return Err("the level has collision and no collision writer was given".into());
    };
    if c.bsps.is_empty() {
        return Err("the level's collision has no structure BSP".into());
    }
    for (i, b) in c.bsps.iter().enumerate() {
        b.fits(&level.limits).map_err(|e| format!("collision BSP {i}: {e}"))?;
    }
    let written = writer.write(&c.bsps, &c.placements, &level.limits).map_err(|e| format!("the collision: {e}"))?;
    out.root.collision = raw_ref(&written.block, "collision")?;
    if let Some(refs) = &c.path_refs {
        let surfaces = c.bsps[0].surfaces.len();
        if refs.len() != surfaces {
            return Err(format!("{} path refs for {surfaces} structure surfaces", refs.len()).into());
        }
        let bytes = paths::encode(refs);
        out.root.path_refs = raw_ref(&bytes, "path refs")?;
        out.path_refs = Some(bytes);
    }
    if let Some(l) = &c.lit {
        if l.owners.len() != c.bsps.len() {
            return Err(format!("{} lit owners for {} collision BSPs", l.owners.len(), c.bsps.len()).into());
        }
        let bytes = lit::encode(l);
        lit::decode(&bytes, &level.limits).map_err(|e| format!("the lit block: {e}"))?;
        out.root.lit = raw_ref(&bytes, "lit")?;
        out.lit = Some(bytes);
    }
    out.collision = Some(written);
    Ok(out)
}

/// A raw reference of `bytes`' size, its offset placed by the builder.
fn raw_ref(bytes: &[u8], what: &str) -> Result<wgeo::RawRef, Error> {
    let size = u32::try_from(bytes.len()).map_err(|_| format!("the {what} block is past 4 GiB"))?;
    Ok(wgeo::RawRef { offset: 0, size })
}

impl Wgeo {
    /// Adds the tag, named `name`, and its raw blocks to `set` (whose
    /// `wgeo` group must be there: [`TagSet::add_group`]). The MOPP is not
    /// added: it is the `sbsp`'s (`+0x1e0`).
    pub fn add_to(self, set: &mut TagSet, name: &str) -> Result<TagId, Error> {
        let mut placed = vec![(wgeo::RAW[0].2, set.add_raw(self.render, RAW_ALIGN))];
        if let Some(c) = self.collision {
            placed.push((wgeo::RAW[1].2, set.add_raw(c.block, RAW_ALIGN)));
        }
        if let Some(bytes) = self.path_refs {
            placed.push((wgeo::RAW[2].2, set.add_raw(bytes, RAW_ALIGN)));
        }
        if let Some(bytes) = self.lit {
            placed.push((wgeo::RAW[3].2, set.add_raw(bytes, RAW_ALIGN)));
        }
        let mut block = Block::new(self.root.encode());
        for (at, raw) in placed {
            block.raw(at as u32, RawRef::Local(raw));
        }
        Ok(set
            .add_tag(FourCC(wgeo::GROUP), name, TagPayload::Built(block))
            .map_err(|e| format!("the wgeo tag {name}: {e}"))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wide_bsp::WideSurface;

    /// A writer that keeps what it was given.
    struct Echo;

    impl CollisionWriter for Echo {
        fn write(&self, bsps: &[WideBsp], placements: &[WidePlacement], limits: &GeoLimits) -> Result<Collision, Error> {
            Ok(Collision {
                block: vec![bsps.len() as u8, placements.len() as u8],
                mopp: vec![0xe7; 16],
                surfaces: bsps[0].surfaces.len() as u32,
                collidables: limits.surfaces,
                ..Collision::default()
            })
        }
    }

    fn surfaces(n: usize) -> WideBsp {
        WideBsp { surfaces: vec![WideSurface::default(); n], ..WideBsp::default() }
    }

    #[test]
    fn a_level_past_a_retail_cap_writes_under_covering_limits() {
        let past = GeoLimits::RETAIL.surfaces as usize + 1;
        let bsps = vec![surfaces(past)];
        let mut section = WideSection::none();
        section.vertex_count = 0x2_0000;
        section.indices = vec![0x1_ffff, 0, 1];
        let sections = vec![section];
        let limits = covering(GeoLimits::RETAIL, &sections, &bsps);
        assert_eq!((limits.surfaces as usize, limits.section_vertices), (past, 0x2_0000));
        let level = Level {
            limits,
            slot: 2,
            sections,
            collision: Some(LevelCollision { bsps, placements: Vec::new(), path_refs: Some(vec![paths::NONE; past]), lit: None }),
        };
        let w = write(&level, Some(&Echo)).unwrap();
        assert_eq!((w.root.structure, w.root.section_count, w.root.limits), (2, 1, limits));
        assert_eq!(w.collision.as_ref().unwrap().surfaces as usize, past);
        assert_eq!(w.root.path_refs.size as usize, 4 + 4 * past);
        assert_eq!(w.root.render.size as usize, w.render.len());

        // Under retail's limits the same level is refused by name.
        let retail = Level { limits: GeoLimits::RETAIL, ..level.clone() };
        assert_eq!(write(&retail, Some(&Echo)).unwrap_err().to_string(), "section 0: geo: section: vertices 131072");
        let mut retail = retail;
        retail.sections = vec![WideSection::none()];
        assert_eq!(write(&retail, Some(&Echo)).unwrap_err().to_string(), "collision BSP 0: geo: bsp: surfaces 32769");
        // Collision with no writer, and path refs that do not match.
        assert_eq!(
            write(&level, None).unwrap_err().to_string(),
            "the level has collision and no collision writer was given"
        );
        let mut short = level.clone();
        short.collision.as_mut().unwrap().path_refs = Some(vec![0; 3]);
        assert_eq!(write(&short, Some(&Echo)).unwrap_err().to_string(), format!("3 path refs for {past} structure surfaces"));
    }
}

#[cfg(test)]
mod lit_tests {
    use super::*;
    use crate::ids::{ClusterId, PlaneId};
    use crate::lit::{Entry, LeafRun, Owner};

    /// A level with collision and a lit block of one run for each of its
    /// two BSPs.
    fn level() -> Level {
        let owner = |plane| Owner {
            runs: vec![LeafRun { cluster: ClusterId::new(0), count: 1, first: 0 }],
            entries: vec![Entry { first_index: 0, triangle: 9, plane: PlaneId::new(plane) }],
        };
        Level {
            limits: GeoLimits::RETAIL,
            slot: 0,
            sections: vec![WideSection::none()],
            collision: Some(LevelCollision {
                bsps: vec![WideBsp::default(), WideBsp::default()],
                placements: Vec::new(),
                path_refs: None,
                lit: Some(Lit { owners: vec![owner(3), owner(4)] }),
            }),
        }
    }

    /// The writer that keeps nothing: the lit block is the level's own.
    struct Empty;

    impl CollisionWriter for Empty {
        fn write(&self, _: &[WideBsp], _: &[WidePlacement], _: &GeoLimits) -> Result<Collision, Error> {
            Ok(Collision { block: vec![0; 4], ..Collision::default() })
        }
    }

    #[test]
    fn a_level_s_lit_input_is_its_block_and_a_mismatch_is_refused() {
        let level = level();
        let w = write(&level, Some(&Empty)).unwrap();
        let bytes = w.lit.as_ref().unwrap();
        assert_eq!(w.root.lit.size as usize, bytes.len());
        let lit = level.collision.as_ref().unwrap().lit.clone().unwrap();
        assert_eq!(bytes.len(), lit.encoded_len());
        assert_eq!(lit::decode(bytes, &GeoLimits::RETAIL), Ok(lit));
        // No lit input writes no block, and the root reads as one without it.
        let mut none = level.clone();
        none.collision.as_mut().unwrap().lit = None;
        let w = write(&none, Some(&Empty)).unwrap();
        assert_eq!((w.lit, w.root.lit), (None, wgeo::RawRef::NONE));
        // One owner per collision BSP.
        let mut short = level.clone();
        short.collision.as_mut().unwrap().lit.as_mut().unwrap().owners.pop();
        assert_eq!(write(&short, Some(&Empty)).unwrap_err().to_string(), "1 lit owners for 2 collision BSPs");
        // A plane past the level's limits.
        let mut past = level;
        past.collision.as_mut().unwrap().lit.as_mut().unwrap().owners[1].entries[0].plane = PlaneId::new(0x8000);
        assert_eq!(write(&past, Some(&Empty)).unwrap_err().to_string(), "the lit block: geo: lit: plane 32768");
    }
}
