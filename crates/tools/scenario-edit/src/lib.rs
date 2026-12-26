//! A Sapien-style scenario placement editor for Halo 2 cache files.
//!
//! - [`layout`]: the `scnr` placement blocks, strides and fields, with
//!   evidence.
//! - [`Scenario`]: those blocks read from a map, typed get/set, and the
//!   minimal fixed-size patches that express the edits.
//! - [`History`]: edits as commands, with undo and redo.
//! - [`save`]: write a new `.map` through `map::writer::MapEditor`: every
//!   byte identical except the patched fields and the header checksum.
//! - [`script`]: JSON edit scripts for headless test maps (`h2 testmap`).
//! - [`recipe`]: test-map recipes, built into map packages
//!   (docs/tools/scenario-edit/test-maps.md, the agent API's `maps.test.*`).
//! - [`package`]: save as a map package (docs/formats/content/maps.md) and open one.
//! - [`Session`]: the editor state and commands with no UI (open, select,
//!   add, remove, drag, gizmo gestures, undo, save, packages), drawn by
//!   `h2studio` (`crates/apps/studio`).
//! - [`geometry`]: the structure BSP and markers, the camera and picking.
//!   The `native-preview` feature adds the offscreen wgpu viewport in `render`.
//! - [`scene`]: the map's art for the viewport: the BSP textured with each
//!   shader's base map, and the placed objects' render models.
//! - [`marker_view`]: the game type markers of the open map (spawns, goals,
//!   hills, item spawners, trigger volumes) as the shared `game_markers`
//!   shapes, placed and split into the layers' overlays.
//! - [`gameplay_view`]: the gameplay annotations of the level view: one
//!   index of markers, volumes and model bounds, each drawn once, packed by
//!   rest, hover and selection into the viewport's three batch classes
//!   (docs/apps/studio/view-gameplay-objects.md).
//! - [`area_edit`]: the handles of a marker's area, and the area a drag of
//!   one makes.
//! - [`encounters`]: a campaign level's squads, starting locations, zones,
//!   areas, firing positions and orders, edited as one value per undo step.
//! - [`volumes`]: the trigger volumes, kill triggers and BSP switches as
//!   oriented boxes to draw, pick and edit (BSP switches read only), kept
//!   as the editor's own block list beside [`layout`].
//! - [`collision_view`]: the structure BSPs' collision surfaces, and which
//!   of them nothing drawn covers (the invisible walls), instanced
//!   geometry's included.
//! - [`object_collision`]: each placed object's `coll` BSPs and `phmo`
//!   shapes, posed by their nodes, as wire shapes.
//! - `native_view` (with `native-preview`): the viewport's world on the native renderer: one
//!   BSP through `native_render::load` and `GpuWorld`, and the Lighting
//!   modes.
//!
//! Entries are removed in place (swap with the last, lower the count) and
//! added in place up to the source size; a block that grows past it is
//! appended to the metadata through `MapEditor::append_metadata`. See
//! docs/tools/scenario-edit/scenario-editor.md §6. No game data is in this crate or its tests.
#![forbid(unsafe_code)]

pub mod area_edit;
pub mod collision_view;
pub mod edit;
pub mod encounters;
/// An invented cache for tests and the editor's screenshots.
#[doc(hidden)]
pub mod fixture;
pub mod gameplay_view;
pub mod geometry;
pub mod layers;
pub mod layout;
pub mod marker_view;
#[cfg(feature = "native-preview")]
pub mod native_view;
pub mod nav_view;
pub mod object_collision;
pub mod package;
pub mod recipe;
#[cfg(feature = "native-preview")]
pub mod render;
pub mod save;
pub mod save_job;
pub mod scenario;
pub mod script;
pub mod scene;
pub mod session;
pub mod spawn_zones;
pub mod volumes;
#[cfg(test)]
mod area_tests;
#[cfg(test)]
mod data_tests;
#[cfg(test)]
mod ground_tests;
#[cfg(test)]
mod tag_trees_tests;
#[cfg(test)]
mod tests;

pub use edit::{Command, History, SetField};
pub use layout::{BlockKind, FieldType, Role};
pub use package::{PackageForm, SavedPackage};
pub use save::MapSource;
pub use save_job::{SaveJob, Saved};
pub use scenario::ground::{FlagLabel, LABEL_FLAG_TYPE, LabelKind, SOLID_BLOCKS};
pub use scenario::names::{NameKind, NameRow, OBJECT_NAME_LIMIT};
pub use scenario::palette::PaletteSlot;
pub use scenario::{
    BspPatch, Changes, GeometryChanges, GeometryGrown, Grown, MovedRaw, RawAppend, RawPatch,
    Removed, Scenario, TagGrown, TagMove, TagRef, TreeGrown, Value, VolumeRemoved,
};
pub use session::{
    AreaFrom, DATA_GROWTH_REFUSAL, GROWTH_OFF, GROWTH_REFUSAL, TagMemory, Reference, RotationField, Session, Transform,
};

/// Why an edit, read or save was refused.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Map(#[from] map::Error),
    #[error(transparent)]
    Tags(#[from] tags::Error),
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid scenario: {0}")]
    Invalid(&'static str),
    #[error("no field {0:?} in this block")]
    NoField(String),
    #[error("{0:?} has no entry {1}")]
    NoEntry(BlockKind, usize),
    #[error("{0} is read-only")]
    ReadOnly(&'static str),
    #[error("{0}: {1}")]
    Value(&'static str, &'static str),
    #[error("refused: {0}")]
    Refused(&'static str),
    /// A refusal whose reason names entries (a volume's holders, say).
    #[error("refused: {0}")]
    Declined(String),
    #[error("save: {0}")]
    Save(&'static str),
    #[error("package: {0}")]
    Package(String),
    #[error("recipe: {0}")]
    Recipe(String),
    #[error(transparent)]
    Store(#[from] content::store::StoreError),
    #[error(transparent)]
    Resolve(#[from] content::ResolveError),
}
pub type Result<T, E = Error> = std::result::Result<T, E>;
