//! A Sapien-style scenario placement editor for Halo 2 cache files.
//!
//! `scenario-core` holds what needs no session and no renderer: [`layout`],
//! [`Scenario`], [`History`], [`save`], [`geometry`], [`scene`],
//! [`encounters`], [`volumes`], [`collision_view`], [`object_collision`] and
//! [`nav_view`]. They are re-exported here.
//!
//! - [`script`]: JSON edit scripts for headless test maps (`h2 testmap`).
//! - [`recipe`]: test-map recipes, built into map packages
//!   (docs/tools/scenario-edit/test-maps.md, the agent API's `maps.test.*`).
//! - [`package`]: save as a map package (docs/formats/content/maps.md) and open one.
//! - [`Session`]: the editor state and commands with no UI (open, select,
//!   add, remove, drag, gizmo gestures, undo, save, packages), drawn by
//!   `h2studio` (`crates/apps/studio`).
//! - `render` (with `native-preview`): the offscreen wgpu viewport.
//! - [`marker_view`]: the game type markers of the open map (spawns, goals,
//!   hills, item spawners, trigger volumes) as the shared `game_markers`
//!   shapes, placed and split into the layers' overlays.
//! - [`gameplay_view`]: the gameplay annotations of the level view: one
//!   index of markers, volumes and model bounds, each drawn once, packed by
//!   rest, hover and selection into the viewport's three batch classes
//!   (docs/apps/studio/view-gameplay-objects.md).
//! - [`area_edit`]: the handles of a marker's area, and the area a drag of
//!   one makes.
//! - `native_view` (with `native-preview`): the viewport's world on the native renderer: one
//!   BSP through `native_render::load` and `GpuWorld`, and the Lighting
//!   modes.
//!
//! See docs/tools/scenario-edit/scenario-editor.md. No game data is in this crate or its tests.
#![forbid(unsafe_code)]

pub mod area_edit;
pub mod event_names;
/// An invented cache for tests and the editor's screenshots.
#[doc(hidden)]
pub mod fixture;
pub mod gameplay_view;
pub mod marker_view;
#[cfg(feature = "native-preview")]
pub mod native_view;
pub mod package;
pub mod recipe;
#[cfg(feature = "native-preview")]
pub mod render;
pub mod save_job;
pub mod script;
pub mod session;
#[cfg(test)]
mod area_tests;
#[cfg(test)]
mod data_tests;
#[cfg(test)]
mod encounter_tests;
#[cfg(test)]
mod flag_rules_tests;
#[cfg(test)]
mod ground_tests;
#[cfg(test)]
mod tag_trees_tests;
#[cfg(test)]
mod tests;
#[cfg(all(test, feature = "native-preview"))]
mod view_tests;
#[cfg(test)]
mod volume_tests;

// The scenario itself, its geometry and art are `scenario-core`, under this
// crate's paths.
pub use scenario_core::{
    collision_view, edit, encounters, geometry, halves, layers, layout, nav_view, object_collision, save,
    scenario, scene, spawn_zones, volumes, water,
};
pub use scenario_core::{
    BlockKind, BspPatch, Changes, Command, Error, FieldType, FlagLabel, GeometryChanges,
    GeometryGrown, Grown, History, LABEL_FLAG_TYPE, LabelKind, MapSource, MovedRaw, NameKind,
    NameRow, OBJECT_NAME_LIMIT, PaletteSlot, RawAppend, RawPatch, Removed, Result, Role,
    SOLID_BLOCKS, Scenario, SetField, TagGrown, TagMove, TagRef, TreeGrown, Value, VolumeRemoved,
};
pub use package::{PackageForm, SavedPackage};
pub use save_job::{Finish, SaveJob, Saved};
pub use session::{
    Across, AreaFrom, CARRIED, DATA_GROWTH_REFUSAL, GROWTH_OFF, GROWTH_REFUSAL, HalfCopy, Halved, LevelWrites, TagMemory, Reference, RotationField, Session, SharedLevel, Transform, TryOut, stood::Stood,
};
