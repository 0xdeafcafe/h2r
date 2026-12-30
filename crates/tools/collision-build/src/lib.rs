//! The collision compiler (docs/tools/mesh-edit/modeling.md, slice 8, and
//! docs/tools/mesh-edit/modeling-targets.md, "Structure collision", step 1).
//!
//! [`build`] turns convex, planar polygons into a Halo 2 collision BSP
//! (`tags::collision::Bsp`): the eight blocks a structure BSP holds at
//! `sbsp+0x14` and a `coll` permutation holds per BSP.
//!
//! - **Prepare** (`prep.rs`): weld vertices within [`Options::weld`]; drop
//!   polygons left with under three corners or no area; triangulate a
//!   polygon that is not planar or not convex; split a ring of more than
//!   eight vertices into fans of at most eight (retail rings have at most
//!   eight, and Havok's surface shape copies a ring with no count check).
//! - **Planes**: one unit plane per distinct plane; a surface names its
//!   plane with bit 15 set when it faces the plane's back.
//! - **Edges** (`edges.rs`): the winged-edge table, so `Bsp::surface_ring`
//!   gives each surface's ring in its input winding.
//! - **3D tree** (`tree.rs`): recursive partition on a surface's plane or,
//!   where those divide badly, on a plane across an axis that no surface
//!   lies on, splitting straddling fragments. Fragments on the plane stay
//!   at the node. An empty side is solid when a one-sided fragment at the
//!   node faces away from it and none faces it, else an open leaf.
//! - **References and 2D trees** (`tree.rs`, `tree2d.rs`): each open leaf
//!   takes one reference per plane on its path where it borders surfaces
//!   seen from its side, its flip bit set when the leaf is on the plane's
//!   back, and a 2D tree over those surfaces in the plane's projection
//!   (`query::project`). Leaf flag bit 0 marks a leaf whose references
//!   reach a two-sided surface.
//!
//! Polygons wind counter-clockwise seen from their open side: the
//! right-hand normal points out of the solid. A two-sided polygon
//! ([`TWO_SIDED`]) is open on both sides.
//!
//! What the packed fields cannot hold is refused ([`Limits::HALO2`], or
//! [`Limits::STRUCTURE`] for a level's structure), and so is a tree the
//! game would not walk to the end of ([`too_deep`]).
//! [`verify::check`] is the acceptance: `Bsp::validate`, the centroid
//! walk, the reference side and the leaf flag rule; [`query`] is the
//! engine's walks, which tests run random segments through.
//!
//! [`coll`] opens a `coll` BSP as a `mesh_edit::Mesh`, compiles it back,
//! rebuilds the permutation's BSP physics slots and stages the eight
//! blocks for `edit.collision.stage` (docs/apps/studio/realtime-edits.md,
//! "Collision"). [`from_render`] makes collision polygons from a render
//! section's triangles, and [`disjoint()`] cuts apart polygons that
//! overlap on one plane, which the 2D trees cannot hold.
//!
//! [`rebuild`] compiles a level again from its edited render surface,
//! keeping portal planes and the per-leaf clusters (docs/tools/mesh-edit/modeling.md,
//! "Sculpting").
//!
//! [`zones`] compiles polygons with portal polygons as splitters, so no
//! leaf straddles a portal, and finds which cluster (room) each leaf is in
//! and which clusters each portal joins ([`build_zoned`]).
//!
//! [`merge`] appends a compiled solid to a level's BSP keeping every
//! existing index, and [`level`] adds a solid to a structure's level
//! collision with its per-leaf block and MOPP (docs/tools/mesh-edit/modeling.md,
//! slice 11). [`scaffold`] parts the space first where many are merged.

pub mod cell;
pub mod coll;
pub mod counts;
pub mod disjoint;
mod edges;
pub mod from_render;
mod geom;
pub mod level;
pub mod merge;
mod near;
mod prep;
pub mod query;
pub mod rebuild;
pub mod scaffold;
mod tree;
mod tree2d;
pub mod verify;
pub mod zones;

pub use counts::{Counts, counts};
pub use disjoint::{Disjoint, disjoint, disjoint_welded};
pub use zones::{Idle, Leak, OpenLink, PortalCross, ZonePortal, Zoned, build_zoned};

use tags::collision::{Bsp, Plane, Surface, Vertex};

/// Surface flag bit 0: the surface is open on both sides (the Halo 1
/// meaning, which `h1_convert::collision` copies unchanged).
pub const TWO_SIDED: u8 = 0x1;
/// A surface's breakable-surface byte when it has none.
pub const NO_BREAKABLE: u8 = 0xff;
/// Most vertices in one ring.
pub const MAX_RING: usize = 8;
/// How many nodes down the game's walks of a tree give up
/// (`sim_collision::bsp::MAX_DEPTH`).
pub const WALKED_DEPTH: usize = 256;
/// The deepest tree a build gives: what is left of [`WALKED_DEPTH`] is for
/// solids added to the level after ([`merge`], at least six nodes each).
/// A level made of real ground has 30 to 50 (the disc's deepest has 79).
pub const MAX_DEPTH: usize = 192;

/// One input polygon: convex and planar, wound counter-clockwise seen from
/// its open side.
#[derive(Clone, Debug, PartialEq)]
pub struct Polygon {
    pub points: Vec<[f32; 3]>,
    /// Index into the owning tag's material list.
    pub material: u16,
    /// Surface flags ([`TWO_SIDED`] and the bits the engine tests).
    pub flags: u8,
    /// The breakable-surface index, [`NO_BREAKABLE`] for none.
    pub breakable_surface: u8,
}

impl Polygon {
    /// A one-sided polygon with no breakable surface.
    pub fn new(points: Vec<[f32; 3]>, material: u16) -> Self {
        Self {
            points,
            material,
            flags: 0,
            breakable_surface: NO_BREAKABLE,
        }
    }

    pub fn two_sided(mut self) -> Self {
        self.flags |= TWO_SIDED;
        self
    }
}

/// The counts a collision BSP's packed fields can hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Surfaces: a 2D child holds 15 bits and `0x7fff` is its "none".
    pub surfaces: usize,
    /// Edges: `u16` indices.
    pub edges: usize,
    /// Vertices: `u16` indices.
    pub vertices: usize,
    /// Planes: 15 bits beside a surface's or reference's flip bit.
    pub planes: usize,
    /// 2D nodes: 15 bits beside the surface bit.
    pub nodes_2d: usize,
    /// 2D references: a leaf's `u16` first reference, `0xffff` none, as
    /// retail stores it. A leaf can hold 23 bits
    /// (`tags::collision::LEAF_FIRST_LIMIT`), which every engine query
    /// reads; [`Limits::HALO2`] keeps retail's 16 and [`Limits::STRUCTURE`]
    /// takes the 23.
    pub refs: usize,
    /// 3D nodes: 23 bits of a 24-bit child.
    pub nodes: usize,
    /// Leaves: 23 bits of a 24-bit child; leaf `0x7fffff` would encode as
    /// the child "none" (`0xffffff`).
    pub leaves: usize,
    /// References of one leaf: a `u8` count.
    pub leaf_refs: usize,
}

impl Limits {
    /// What Halo 2's packed fields hold.
    pub const HALO2: Limits = Limits {
        surfaces: 0x7fff,
        edges: 0xffff,
        vertices: 0xffff,
        planes: 0x8000,
        nodes_2d: 0x8000,
        refs: 0xffff,
        nodes: 0x80_0000,
        leaves: 0x7f_ffff,
        leaf_refs: 0xff,
    };

    /// [`Limits::HALO2`] with 2D references up to what a leaf's first
    /// reference holds: its 16 bits at `+2` and 7 more in its flags byte
    /// (`tags::collision::LEAF_FIRST_LIMIT`), which every engine query
    /// reads. Retail never sets the 7 (its structures stay under `0xffff`
    /// references); a large imported level needs them.
    /// `h1_convert::scenery_collision` compiles to the same bound.
    pub const STRUCTURE: Limits = Limits {
        refs: tags::collision::LEAF_FIRST_LIMIT as usize - 1,
        ..Limits::HALO2
    };

    pub(crate) fn check(&self, what: &'static str, value: usize) -> Result<()> {
        let max = match what {
            "surface" => self.surfaces,
            "edge" => self.edges,
            "vertex" => self.vertices,
            "plane" => self.planes,
            "2D node" => self.nodes_2d,
            "2D reference" => self.refs,
            "3D node" => self.nodes,
            "leaf" => self.leaves,
            "leaf 2D reference" => self.leaf_refs,
            _ => usize::MAX,
        };
        if value > max {
            return Err(Error::TooBig { what, value, max });
        }
        Ok(())
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self::HALO2
    }
}

/// How [`build_with`] prepares its input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// Vertices closer than this (world units) become one.
    pub weld: f32,
    pub limits: Limits,
    /// A placed object's bounding centre in the level's space, for
    /// `Level::add_solid`: the solid keeps a small cube there open
    /// ([`merge::merge_pocket`]).
    pub pocket: Option<[f32; 3]>,
}

/// Welds within a millimetre-scale distance: Halo 2's world unit is about
/// three metres, so this is a few millimetres.
pub const DEFAULT_WELD: f32 = 1e-3;

/// The weld of polygons that are welded already ([`disjoint_welded`]): corners
/// apart by no more than their rounding, and less than two faces may overlap by.
pub const WELDED: f32 = 3e-5;

impl Default for Options {
    fn default() -> Self {
        Self {
            weld: DEFAULT_WELD,
            limits: Limits::HALO2,
            pocket: None,
        }
    }
}

/// What [`build_with`] did to its input.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Input vertices merged into an earlier one.
    pub welded: usize,
    /// Input polygons dropped: under three distinct corners or no area.
    pub dropped: Vec<usize>,
    /// Input polygons triangulated (not planar or not convex).
    pub triangulated: Vec<usize>,
    /// Input polygons split into rings of at most eight.
    pub split: Vec<usize>,
}

/// A compiled BSP and where each surface came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Compiled {
    pub bsp: Bsp,
    /// Per surface, the input polygon it is (or a piece of).
    pub surface_source: Vec<usize>,
    pub report: Report,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum Error {
    #[error("no polygon is left to compile")]
    Empty,
    #[error("polygon {0} has a coordinate that is not finite")]
    NonFinite(usize),
    #[error("{what} count {value} is over the limit of {max}")]
    TooBig {
        what: &'static str,
        value: usize,
        max: usize,
    },
    #[error(
        "the collision's {tree} is {depth} levels deep and the most it may be is {most}: the game stops looking {walked} levels down, and a player past that finds no ground and has no body",
        most = MAX_DEPTH,
        walked = WALKED_DEPTH
    )]
    Deep { tree: &'static str, depth: usize },
    #[error("polygons {a} and {b} overlap on one plane")]
    Overlap { a: usize, b: usize },
    #[error("surface {surface} uses material {material}, past the tag's {materials}")]
    Material {
        surface: usize,
        material: u16,
        materials: usize,
    },
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// [`Error::Deep`] when a tree of `bsp`'s has more than [`MAX_DEPTH`]
/// nodes one below the other. A tree that loops is refused as well.
pub fn too_deep(bsp: &Bsp) -> Option<Error> {
    let trees = [("tree", bsp.depth()), ("tree over the surfaces of one plane", bsp.depth_2d())];
    trees.into_iter().find_map(|(tree, depth)| match depth {
        None => Some(Error::Invalid(format!("the collision's {tree} loops"))),
        Some(depth) => (depth > MAX_DEPTH).then_some(Error::Deep { tree, depth }),
    })
}

/// Compiles `polygons` with the default [`Options`].
pub fn build(polygons: &[Polygon]) -> Result<Compiled> {
    build_with(polygons, &Options::default())
}

/// Compiles `polygons` to a collision BSP. Nothing is returned but a
/// whole BSP or an error naming what failed.
pub fn build_with(polygons: &[Polygon], opts: &Options) -> Result<Compiled> {
    compile(polygons, &[], opts).map(|(c, _, _)| c)
}

/// Compiles `polygons` with `portals` as splitters (`zones.rs`): the BSP,
/// the prepared input and what each node kept.
pub(crate) fn compile(
    polygons: &[Polygon],
    portals: &[Vec<[f32; 3]>],
    opts: &Options,
) -> Result<(Compiled, prep::Prepared, Vec<tree::Kept>)> {
    let mut prepared = prep::prepare(polygons, portals, opts.weld)?;
    if prepared.surfaces.is_empty() {
        return Err(Error::Empty);
    }
    let limits = &opts.limits;
    limits.check("surface", prepared.surfaces.len())?;
    limits.check("vertex", prepared.points.len())?;
    limits.check("plane", prepared.planes.len())?;

    let edges = edges::build(&prepared)?;
    limits.check("edge", edges.edges.len())?;

    let built = tree::build(&mut prepared, limits);
    let source = |s: usize| prepared.surfaces[s].source;
    let tree = built.map_err(|e| match e {
        Error::Overlap { a, b } => Error::Overlap {
            a: source(a),
            b: source(b),
        },
        e => e,
    })?;

    let bsp = Bsp {
        unknown_00: 0,
        nodes: tree.nodes,
        planes: prepared.planes.iter().map(|p| Plane(*p)).collect(),
        leaves: tree.leaves,
        refs: tree.refs,
        nodes_2d: tree.nodes_2d,
        surfaces: prepared
            .surfaces
            .iter()
            .enumerate()
            .map(|(i, s)| Surface {
                plane: s.plane as u16 | if s.flip { 0x8000 } else { 0 },
                first_edge: edges.first_edge[i],
                flags: s.flags,
                breakable_surface: s.breakable_surface,
                material: s.material,
            })
            .collect(),
        edges: edges.edges,
        vertices: prepared
            .points
            .iter()
            .zip(&edges.vertex_edge)
            .map(|(p, &e)| Vertex { point: *p, edge: e })
            .collect(),
    };
    if let Some(deep) = too_deep(&bsp) {
        return Err(deep);
    }
    let compiled = Compiled {
        bsp,
        surface_source: prepared.surfaces.iter().map(|s| s.source).collect(),
        report: prepared.report.clone(),
    };
    Ok((compiled, prepared, tree.kept))
}

#[cfg(test)]
mod fixtures;
#[cfg(test)]
#[path = "build_tests.rs"]
mod build_tests;
#[cfg(test)]
#[path = "coll_tests.rs"]
mod coll_tests;
#[cfg(test)]
#[path = "depth_tests.rs"]
mod depth_tests;
#[cfg(test)]
#[path = "disjoint_tests.rs"]
mod disjoint_tests;
#[cfg(test)]
#[path = "merge_tests.rs"]
mod merge_tests;
#[cfg(test)]
#[path = "zones_tests.rs"]
mod zones_tests;

/// The surface material "none" (-1 as the tag's `i16`): retail collision
/// carries it on surfaces with no material, and the engine reads it as none.
pub const NO_MATERIAL: u16 = u16::MAX;

/// A surface's material is "none" or one of the tag's `materials`.
pub fn material_fits(material: u16, materials: usize) -> bool {
    material == NO_MATERIAL || usize::from(material) < materials
}
