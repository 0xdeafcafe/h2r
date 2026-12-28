//! A Halo 2 cache file's scenario as data: its placement blocks read, edited
//! and written back, and what a picture of the map is made from. No session,
//! no recipes, no renderer: `scenario-edit` adds those and re-exports this
//! crate, so an edit to the native renderer does not rebuild the converters
//! and kits that only read or write scenarios
//! (docs/dev/crate-structure.md, "`scenario-core` and `scenario-edit`").
//!
//! - [`layout`]: the `scnr` placement blocks, strides and fields, with
//!   evidence.
//! - [`Scenario`]: those blocks read from a map, typed get/set, and the
//!   minimal fixed-size patches that express the edits.
//! - [`History`]: edits as commands, with undo and redo.
//! - [`save`]: write a new `.map` through `map::writer::MapEditor`: every
//!   byte identical except the patched fields and the header checksum.
//! - [`geometry`]: the structure BSP and markers, the camera and picking.
//! - [`scene`]: the map's art for the viewport: the BSP textured with each
//!   shader's base map, and the placed objects' render models.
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
//! - [`halves`]: a line across the level, and where what is on one side of it
//!   is on the other.
//! - [`nav_view`]: the structure BSPs' pathfinding data.
//! - [`water`]: the open water and the pools a level comes with.
//!
//! Entries are removed in place (swap with the last, lower the count) and
//! added in place up to the source size; a block that grows past it is
//! appended to the metadata through `MapEditor::append_metadata`. See
//! docs/tools/scenario-edit/scenario-editor.md §6. No game data is in this crate or its tests.
#![forbid(unsafe_code)]

pub mod collision_view;
pub mod edit;
pub mod encounters;
/// An invented cache for tests and the editor's screenshots.
#[doc(hidden)]
pub mod fixture;
pub mod geometry;
pub mod halves;
pub mod layers;
pub mod layout;
pub mod nav_view;
pub mod object_collision;
pub mod save;
pub mod scenario;
pub mod scene;
pub mod spawn_zones;
pub mod volumes;
pub mod water;

pub use edit::{Command, History, SetField};
pub use layout::{BlockKind, FieldType, Role};
pub use save::MapSource;
pub use scenario::ground::{FlagLabel, LABEL_FLAG_TYPE, LabelKind, SOLID_BLOCKS};
pub use scenario::names::{NameKind, NameRow, OBJECT_NAME_LIMIT};
pub use scenario::palette::PaletteSlot;
pub use scenario::{
    BspPatch, Changes, GeometryChanges, GeometryGrown, Grown, MovedRaw, RawAppend, RawPatch,
    Removed, Scenario, TagGrown, TagMove, TagRef, TreeGrown, Value, VolumeRemoved,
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
