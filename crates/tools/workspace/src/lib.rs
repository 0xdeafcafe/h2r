//! The package build (docs/apps/studio/studio-redesign.md, "Packages"; the layers
//! and edits of docs/tools/workspace/tag-workspace.md).
//!
//! - [`registry`]: the closed list of builders: `tag` (a new tag from a
//!   YAML file, or with `replaces` an override of an asset whole), `edits`
//!   (changed fields of tags that exist, each line naming the value it
//!   replaces), `bitmap` (a PNG as a `bitm`), `model` (a primitive-YAML model as `bitm`, `shad`,
//!   `mode` and `hlmt`), `sound` (a WAV clip a game feature plays, or with a
//!   `tag` a `snd!` and its gestalt rows: [`import`]), `data`
//!   (a file a game feature reads), `hud` (a HUD kit YAML, read by the
//!   game's install; [`huds`] lists a set's), `screens` and `screen-edits`
//!   (UI screens and changes to the map's screens), `skin` (a list skin of
//!   ours, with its scroll arrows moved), `animation` (authored
//!   keys baked to a `jmad` resource), `rules` (Firefight's wave sets, as
//!   [`wave_sets`] lists a set's), `tag-delta` (a BPS patch of one asset's
//!   image: [`delta`]), `level` (a level document: a map's placements as
//!   Studio saved them) and `kit` (a named builder of ours,
//!   [`kits`]). A package's `[[item]]` names
//!   one by its `kind`.
//! - [`script_registry`] and [`hopper_fragments`]: what a set's `rules`, `variant` and
//!   `playlist` items give the game (the scripts, the list entries) and the
//!   server (the default hopper's playlists); the builders only check them.
//! - [`build`]: an ordered list of [`Loaded`] packages applied to a map's
//!   [`map::build::TagSet`] for one [`Target`]. A tag path added twice stops
//!   it naming both; an edit with a stale `was` or a path that does not
//!   resolve stops it with the file's line; two packages setting one field
//!   leave the later's value and an entry in [`Report::overrides`].
//! - [`build_map_settled`]: [`build_map`] for the game, where a package
//!   refused for the map is off for it whole, with its reason in
//!   [`Report::refused`], and the rest apply
//!   (docs/tools/workspace/asset-store.md, "Conflicts").
//! - [`build_map_streamed`]: [`build_map_settled`] on a map read by offset
//!   ([`base::Base`]), leaving its raw data and BSP regions in the source:
//!   the game's rewrite of a map of any size.
//! - [`assets`]: the asset hashes of a base level (`tag_repo_build::normal`),
//!   what a mod's `was` and `replaces` name.
//! - [`cache_key`]: the key of a build's output.
//! - [`Layered`]: tag sources in order, first hit wins.
//! - [`edits`]: edit files (`assets/tag-edits/`, `<data>/workspace/edits/`)
//!   applied to loose tags, [`edits::Edited`] a tag source with them over
//!   the layers (docs/tools/workspace/tag-workspace.md, "Edits are data").
//! - [`project`]: projects, each a package's `map` item, and the stack a
//!   build reads: edits over the authored layer ([`authored`], the `tag`
//!   items the map takes, generated under `<data>/workspace/generated/`)
//!   over import layers over the tree; [`project_build`] turns a project
//!   into its map package, the kits as its steps ("Projects", "Kits are
//!   build steps": the stage, [`stage::project_kit`], and the Pogo,
//!   [`pogo_kit`]).
//! - [`check_package`], [`check_set`]: what `h2 package check` reports;
//!   [`store_findings`]: the files of a package that are a raw resource or a
//!   tag file of the user's own store.
//! - [`prepare`]: `map` and `map-patch` items built to map packages under
//!   `<data>/maps/` ([`maps`](crate::maps) module docs).
//! - [`convert`]: `convert` items run with the converters the caller
//!   has (the Halo 1 import, the Map Pack install), each map stamped under
//!   `<data>/packages/stamps/` ([`convert`](mod@crate::convert) module docs).
//! - [`converted`]: a converter's output map kept in the tag store as a level
//!   of its own (`converted::store_converted`; docs/tools/workspace/asset-store.md,
//!   slice AS10).
//! - [`build_map`]: [`build`] on a map file's bytes, laid out again.
//! - [`disc_assets`]: what a build asks of the game's other maps, read off a
//!   disc for a program with no tag tree.
//! - [`one_level`]: a package built on one level, and the row `package.build`
//!   answers of it.
//! - [`GameSet`]: the game's packages, baked then `<data>/packages/`, under
//!   `set.toml` and the game's features; [`PackageRewrite`] serves each map
//!   the game reads with the set applied, cached under
//!   `<data>/packages/cache/`; [`GameSet::baked_only`] is the set of a host
//!   with no data root (the browser).
//! - [`xbox`]: a project's map as the original Xbox can have it, and what
//!   becomes of each thing that is ours.
//! - [`serve`]: the rewrite with the kits and the game's observers. Native
//!   boot and the browser install [`script_registry`] and [`map_variants`]
//!   in the game before mounting the rewrite.
//! - [`level`]: a level of the tag store with the set laid over it, built
//!   once into an image under `<data>/store/images/` and kept by its
//!   `LevelId` (docs/tools/workspace/asset-store.md, "Runtime assembly").
//!
//! The feature `game`, on by default, holds what only the game's own code can
//! do: the UI items (`screens`, `screen-edits`, `settings`, `skin`, `links`),
//! a hopper image, the rewrite of the game's files and the kits' steps. A
//! program built without it, as the importers' tests are, refuses such an
//! item by name.
//!
//! Nothing here reads a disc: the base map is the caller's (the VFS's, for
//! the rewrite), and the tests build their own.

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

/// The games this crate's tests resolve sandbox words, store folders and
/// campaign levels through (`game_registry`), registered as the composition
/// roots register them (`boot::register_level_build`). Idempotent.
#[cfg(test)]
pub(crate) fn register_games() {
    h2_game::register();
    h1_game::register();
    h3_game::register();
}

mod animation;
pub mod assets;
pub mod base;
pub mod brought;
pub mod authored;
mod bitmap;
mod bitmap_images;
mod build;
mod builders;
pub mod bumps;
pub mod card;
pub mod cache;
pub mod controls;
mod convert;
pub mod converted;
pub mod delta;
pub mod disc_assets;
pub mod donor;
mod edit;
pub mod edits;
mod firefight_sets;
pub mod fit;
mod game;
#[cfg(feature = "game")]
pub mod game_links;
mod ground;
mod hash;
mod hud;
pub mod history;
pub mod import;
pub mod importer;
pub mod kits;
mod layer;
pub mod level;
mod load;
mod store_files;
pub mod loop_file;
mod map_variants;
mod maps;
mod model;
mod modes;
mod new_tags;
pub mod one_level;
mod onto;
pub mod h2pkg;
pub mod patch_layers;
pub mod patches;
pub mod journal;
pub mod picture_names;
pub mod picture_output;
pub mod pixels;
pub mod reach;
pub mod rename;
pub mod pogo_kit;
mod primitives;
pub mod vr_grip;
pub mod vr_sight;
pub mod vr_tuning;
pub mod sky_light;
pub mod material;
pub mod material_look;
pub mod lightmap;
pub mod water;
pub mod sky_preset;
pub mod cinematic;
pub mod project;
pub mod project_build;
mod recipe;
pub mod facets;
pub mod sandbox;
pub mod sandbox_globals;
mod sandbox_health;
mod sandbox_reticle;
mod sandbox_zoom_hud;
mod sandbox_health_band;
mod sandbox_health_meter;
pub mod sandbox_weapon_icon;
pub mod hud_arsenal;
pub mod hud_design;
pub use weapon_glyph::draw as weapon_draw;
#[cfg(test)]
mod sandbox_picture_disc;
pub mod sandbox_source;
mod level_item;
mod creatures_item;
pub mod colours;
mod far_copies;
pub mod stored_colours;
mod fog_item;
mod baked_light;
mod skybox_item;
mod weather;
pub mod stored_picture;
mod plants_item;
mod structure_edit;
mod structures;
pub mod level_sandbox;
pub mod level_recordings;
pub mod level_scripts;
#[cfg(feature = "game")]
mod rewrite;
mod served;
mod sound;
pub mod stage;
#[cfg(feature = "game")]
mod screens;
#[cfg(feature = "game")]
pub mod serve;
#[cfg(feature = "game")]
mod skins;
pub mod strings;
pub mod slot_art;
mod tagitem;
pub mod take;
mod take_sounds;
mod unpin;
mod vehicle_files;
// The items only the game's code can build, refused by name without it.
#[cfg(not(feature = "game"))]
mod without_game;
#[cfg(not(feature = "game"))]
use without_game::{self as game_links, screens};
#[cfg(not(feature = "game"))]
use without_game as skins;
pub mod xbox;

#[cfg(test)]
mod cache_tests;
#[cfg(test)]
mod journal_tests;
#[cfg(test)]
mod convert_tests;
#[cfg(test)]
mod converted_tests;
#[cfg(test)]
mod edits_tests;
#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod importer_tests;
#[cfg(test)]
mod modes_tests;
#[cfg(test)]
mod map_variant_tests;
#[cfg(test)]
mod maps_tests;
#[cfg(test)]
mod kit_tests;
#[cfg(test)]
mod level_tests;
#[cfg(test)]
mod mod_tests;
#[cfg(test)]
mod patches_tests;
#[cfg(test)]
mod pogo_tests;
#[cfg(test)]
mod history_tests;
#[cfg(test)]
mod project_tests;
#[cfg(test)]
mod recipe_tests;
#[cfg(test)]
mod sandbox_health_tests;
#[cfg(test)]
mod sandbox_reticle_tests;
#[cfg(test)]
mod sandbox_health_meter_tests;
#[cfg(test)]
mod sandbox_tests;
#[cfg(test)]
mod sandbox_evolved_installed_tests;
#[cfg(test)]
mod sandbox_weapon_hud_tests;
#[cfg(test)]
mod sandbox_zoom_hud_tests;
#[cfg(test)]
mod sandbox_weapon_icon_tests;
#[cfg(test)]
mod sandbox_vehicle_prompts_tests;
#[cfg(test)]
mod sandbox_vehicle_drive_tests;
#[cfg(test)]
mod sandbox_dual_wield_tests;
#[cfg(test)]
mod sandbox_unit_hud_tests;
#[cfg(test)]
mod card_tests;
#[cfg(test)]
mod level_sandbox_tests;
#[cfg(test)]
mod rewrite_tests;
#[cfg(test)]
mod screen_tests;
#[cfg(test)]
mod skin_tests;
#[cfg(test)]
mod tests;

pub use assets::Assets;
pub use bitmap::{Picture, decode as decode_png};
pub use build::{
    BuildError, Cx, Failure, Loaded, Override, Report, Shading, Target, Unpin, WHOLE, build,
    build_with, cache_key, wants_shading,
};
pub use builders::{
    BUILDERS_VERSION, Builder, Job, builder, changes_map, overrides_whole, registry,
};
pub use content::package::Refusal;
pub use convert::{
    CONVERTERS, ConvertFailed, ConvertSpec, Converted, Converter, Input, InputOff, ItemStamp, Ran,
    STAMPS_DIR, Skipped, Stamp, Told, Unit, UnitFailed, convert, inputs_off, pending, stamp_path, unit_key,
};
pub use delta::{image, unimage};
pub use edit::{BlockLine, Op, SetLine, TagEdit, edits_text, hex_bytes, hex_text, parse_edits};
pub use firefight_sets::sets as wave_sets;
pub use fog_item::{lay_clouds, lay_fog};
pub use weather::{dry_places, lay_weather, weather_source};
pub use level_weather::{goes as weather_goes, now as falling};
pub use plants_item::lay_plants;
pub use game::{
    CACHE_DIR, Entry, GameSet, Listed, LoosePackage, Off, Origin, PACKAGES_DIR, baked, loose,
    read_loose,
};
pub use ground::{GroundFile, GroundLabel, GroundMode, LabelName, Side};
pub use hash::tag_hash;
pub use hud::huds;
pub use map_variants::{MapVariant, VARIANT_EXT as MAP_VARIANT_EXT, map_variants, read as read_map_variant, stem_of_source as map_variant_stem};
pub use modes::{hopper_fragments, script_registry};
pub use primitives::primitives;
pub use layer::Layered;
pub use load::{
    Finding, LoadError, MAX_FILE_BYTES, added_tag, check_package, check_set, forbidden_files, painted_tag,
    lock_findings, read_lock, store_findings,
};
pub use maps::{
    BUILT_FILE, BaseMaps, TREE_KEY, Failed, Fresh, FreshJob, GroundJob, Held, HeldIn, MapPackage, MapSpec,
    MapsBuilt, Mode, NoFresh, PatchBase, Prepared, Wrote, build_maps, build_maps_held, built_names,
    held_in, prepare, restrict, without_taken,
    write as write_map_package,
};
pub use new_tags::new_tags;
pub use onto::{
    BuiltMap, StreamedMap, build_map, build_map_laid_out, build_map_settled, build_map_streamed,
    scope_of, scope_of_bytes,
};
pub use recipe::{TestMap, records_edits, scenario_edits, test_map_package};
#[cfg(feature = "game")]
pub use rewrite::{
    FontObserver, KitInputs, Observer, PackageRewrite, Rebuilt, RebuiltOver,
};
pub use served::{Served, ServedMap, stem_of};
pub use tagitem::group_of_source;
pub use unpin::MapUnpin;
