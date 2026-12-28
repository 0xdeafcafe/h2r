//! The Modeling tool's targets and save (docs/tools/mesh-edit/modeling.md and
//! docs/tools/mesh-edit/modeling-targets.md), with no UI.
//!
//! - A [`Target`] names what a mesh comes from: a structure BSP's cluster
//!   or instanced geometry definition, or a render model's section.
//! - [`GeometrySession`] opens targets as `mesh_edit::Mesh`es, applies
//!   `MeshOp`s with snapshot undo (`editor_core::UndoStack`) and keeps the
//!   op log; [`GeometrySession::changes`] is what a save writes.
//! - **In place**: moved vertices (and their normals and frames)
//!   re-encoded over their own bytes with
//!   `tags::geometry_write::encode_section`, a structure part's sphere and
//!   box, a cluster's bounds grown to hold its vertices, and a render
//!   model's compression box, of positions and texture coordinates, grown
//!   with every section quantised into it again. An unedited target writes
//!   nothing, and an edit writes only the bytes it changed.
//! - **Grown raw**: an edit that changes a count encodes the whole section
//!   again (parts as lists with one subpart each, a structure section's
//!   visibility code and table rebuilt), appended to the map as a
//!   [`RawAppend`] with the owner's block info, resource entries, counts
//!   and bounds pointed at it. An instanced definition that a lightmap
//!   bucket lights and a sky model's strips are refused and named.
//! - **Use for lower LODs** points a model permutation's lower levels of
//!   detail at an edited section; with `auto` it fills the sections the
//!   lower levels name with the section simplified to a ratio each.
//! - [`coll_target`]: a `coll` BSP as a polygon mesh, compiled back with
//!   `collision_build::coll::rebuild` and written as patches and grown
//!   blocks in the ordinary metadata.
//! - [`shots`]: collision polygons made from drawn triangles, brought down
//!   to a number of faces.
//! - [`level_rebuild`]: a sculpted structure's level collision, portals
//!   and pathfinding rebuilt and written with the stroke.
//! - [`level_collision`]: a solid added to a structure's level collision
//!   (`collision_build::level`), read from the map and written back as
//!   patches and grown blocks in the ordinary metadata, or staged for the
//!   live game.
//! - [`session::surgery`]: BSP surgery, a piece of a cluster snipped to
//!   an instance or moved and copied within it, refused whole unless the
//!   structure stays sealed.
//! - [`held`]: how much of the disc's own geometry a saved patch gives.
//! - [`material_list`]: more shaders on a structure's list of materials.
//! - [`live`]: the collision a geometry edit swaps into a running game
//!   ([`GeometrySession::live_collision`]), and the save without it
//!   ([`GeometrySession::changes_live`]).

pub mod areas;
pub mod coll_target;
mod grow;
pub mod held;
mod import;
pub mod level_collision;
pub mod level_rebuild;
pub mod live;
pub mod material_list;
mod session;
pub mod shots;
mod skin;
mod target;
mod visibility;
pub mod whole;
mod write;

/// The kernel the session edits with: `MeshOp` is the API's op value.
pub use mesh_edit;
/// The level collision compiler: `Polygon` is [`level_collision`]'s solid.
pub use collision_build;
pub use session::{
    AutoLod, Check, DEFAULT_LOD_RATIOS, Error, GeometrySession, OpenInfo, Patches,
    RAW_ALIGN, RawAppend, RawWrite, RegionWrite, StructurePart, StructureReader, TargetRead,
    WriteClass, lod_ratio,
};
pub use target::{Target, TargetInfo, TargetKind, list, list_model};
/// A model section's bones and weights
/// (docs/tools/anim-edit/animation-documents.md, "The rig").
pub use session::rig::{Bone, BoneUse, RigEdit, RigRead};
pub use skin::MAX_BONES;
/// Level geometry with its collision in step (docs/apps/studio/bsp-editing.md).
pub use session::bsp_step::{CollisionState, INSTANCE_REFUSAL, changes_surface, lightmap_stale};
/// Whether the game would take a structure as edited.
pub use session::health::{Fill, Health, MAX_OPENINGS, MAX_ROOMS};
/// BSP surgery: snip a piece of the level to an instance or within the
/// structure, the structure kept sealed (docs/apps/studio/bsp-surgery.md).
pub use session::surgery::{Placement, SNIPPED_SAVE_REFUSAL, Snip, SnipKind, SnipSource, Snipped, move_matrix};
