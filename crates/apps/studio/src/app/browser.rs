//! The browser build's `app`: the parts of the native one that the level,
//! the tags and the new shell are made of, and an [`App`] that holds the open
//! map's level and its tags (docs/apps/studio-web/viewport-desk.md, "The
//! shell").
//!
//! A module here is the native build's own file. What this file writes
//! itself is what the native `App` does through documents the browser does
//! not have; each keeps the native name, so a screen written against `App`
//! builds here as far as it asks for these. A command the browser runs is a
//! variant of [`Action`]; one it does not have is not a variant, so a screen
//! that uses it does not build, and says which.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

use scenario_edit::layers::Layers;
use scenario_edit::marker_view::game_markers::Area;
use scenario_edit::nav_view::NavPick;
use scenario_edit::session::{FieldEdit, SlideOffsets, SlideOpts};
use scenario_edit::volumes::{BspSwitch, Frame, VolumeKind};
use scenario_edit::{BlockKind, LabelKind, Session, Value, geometry};

use crate::viewport::StageAction;
use crate::viewport::desk::{Desk, DeskMut};
use crate::viewport::placing::ToolOptions;
use crate::viewport::stage::Stage;

pub mod anim;
pub mod anim_graph;
pub(crate) mod art_reads;
pub(crate) mod attach;
/// The camera tracks of the packages. Every other asset has a page of its
/// own here.
pub mod assets {
    pub mod camera_track;
    pub use super::into_package::CopyRefusal;
    use super::into_package::write_tag_item;
    use super::source_asset::group_ref;
    pub(crate) use super::source_asset::{SourceView, source_asset};
}
pub mod audition;
pub mod bitmap_preview;
pub mod blockout;
pub mod blockout_bench;
#[path = "browser/blockout_live.rs"]
pub mod blockout_live;
pub mod blockout_plan;
pub mod blockout_tools;
pub mod plan_draft;
pub mod plan_marks;
mod plan_refused;
pub mod byte_map;
pub mod bsp_areas;
pub mod bsp_build;
pub mod bsp_edit;
pub mod bsp_surgery;
pub mod bsp_whole;
pub(crate) mod building;
pub mod byte_place;
pub mod camera_keys;
pub mod changes;
pub mod changes_disc;
pub mod changes_history;
mod changes_read;
pub mod changes_rows;
pub mod changes_view;
pub mod cinematic_drafts;
pub mod cinematics;
#[path = "browser/clouds.rs"]
pub mod clouds;
pub mod clouds_hands;
pub mod clouds_render;
pub mod clouds_style;
/// Where the clouds a person changes are kept.
pub mod clouds_home;
pub mod clouds_view;
#[path = "colours/browser.rs"]
pub(crate) mod colours;
pub mod creatures;
pub mod crumbs;
pub mod dates;
mod desk;
mod editing;
pub(crate) mod edited_map;
pub mod edit_lines;
pub mod edit_target;
pub mod effect_edit;
pub mod encounters;
pub mod encounters_live;
pub mod env_tab;
pub mod environment;
pub mod environment_undo;
pub mod events;
/// A level's scripts as one text, for an editor of the visitor's own.
pub mod external {
    mod text;
    pub use text::{Changes, changes, context, edits, file_stem, working_text, written_of};
}
pub mod field_addr;
pub mod field_clip;
pub mod field_range;
pub mod field_says;
pub mod field_units;
pub(crate) mod flat_picture;
pub mod frame;
pub mod fx;
pub mod forge_mode;
pub mod forge_palette;
pub mod forge_variants;
/// The game type page: its lenses, and where its script and a level's setup
/// for Firefight or Siege are saved. The skull set and the campaign that are
/// open.
pub mod game_setup {
    pub mod campaign;
    pub mod firefight;
    pub mod game_content;
    pub mod objects;
    pub mod game_type;
    mod map_mode;
    mod one_open;
    pub mod presets;
    pub mod siege;
    pub mod skulls;
    pub mod steps;
    pub mod variant_doc;
    pub use super::campaign_levels::LevelsFrom;
    pub(crate) use super::campaign_levels::MatchView;
    pub use super::map_setup::Saved;
    pub use super::rules_edit::Resolve;
    pub use super::script_page::{GameSetup, SetupAction};
    pub use map_mode::{Check, MapMode, OpenLevel, mode_blocker};
    pub use one_open::{Replace, SaveAs};
}
pub mod geometry_kind;
pub mod graph;
pub mod guide;
pub mod graph_picture;
pub(crate) mod shape_gpu;
pub(crate) mod in_hands;
pub mod imports_titles;
pub mod index_links;
pub mod interact;
pub(crate) mod kept;
pub(crate) mod into_package;
pub(crate) mod join;
pub mod kinds;
pub mod day_rows;
mod fog_shore;
pub mod film;
pub(crate) mod film_render;
pub mod font_edit;
pub mod controls;
pub mod level_fog;
pub mod looks;
pub mod mist_places;
#[path = "browser/level_names.rs"]
mod level_names;
pub mod level_tab;
pub mod level_values;
pub mod own_tags;
/// Which map a level's light is kept for.
pub mod light_sets {
    mod of_map;
    pub use of_map::{bare, map_of};
}
pub mod light_hand;
pub mod light_inspect;
pub mod lighting;
pub mod live;
/// The account the site has signed in on Live.
#[path = "live_account/browser.rs"]
pub mod live_account;
pub mod lips;
pub mod lipsync;
pub mod lipsync_face;
pub mod log;
mod kept_geometry;
pub(crate) mod kept_read;
pub mod level_file;
pub mod level_structure;
mod level_patches;
mod save_to_package;
mod map_facts;
pub(crate) mod map_picture;
pub mod lsnd;
/// A package's own picture, and how a list of levels has them.
pub mod map_cards {
    mod file_picture;
    mod listed;
    pub(super) use file_picture::file_picture;
    pub use file_picture::package_picture;
    pub use listed::{place, shared_map_name};
}
pub mod map_tags;
mod map_undo;
pub(crate) mod play_changes;
pub(crate) mod together;
pub mod material;
pub(crate) mod mesh_model;
pub mod mesh_tool;
pub mod mixes;
pub(crate) mod model_build;
pub mod model_damage;
pub mod model_view;
pub mod mocap;
pub mod modeling;
mod page_work;
pub mod navigation;
/// What New picture asks. What makes one is h2studio's.
pub mod new_asset {
    mod form;
    pub use form::*;
}
pub mod new_light;
/// The packages in the page's files. What reads every map of the disc, or
/// the tag store, is h2studio's.
pub mod package_doc {
    pub(crate) mod archive;
    mod closure;
    mod document;
    mod files;
    mod kept;
    mod load_set;
    mod manifest;
    mod map_patch;
    mod map_share;
    pub mod method;
    mod patches_file;
    mod read;
    mod sources;
    pub(super) use closure::build_folders;
    pub(crate) use document::{Document, PaneRead};
    pub(super) use sources::{document_place, item_tag, put_after_sounds, put_document, put_sound};
    pub(super) use files::{Moved, add_items, keep_item, move_files, place, put_asset_set, relock, sound_sources, tag_sources};
    pub use files::{Refusal, ensure_items, ensure_unsorted, item_file, loaded, loaded_local, local_dir, new, own_path, package_dir, put_item_file};
    pub use load_set::{TARGET_FILE, edit_target, enable, order, target, target_id};
    pub use manifest::{item_add, item_remove, item_set, picture, picture_of, set};
    pub(super) use manifest::{item_add_as, item_remove_as, manifest_of, restore};
    pub use map_patch::{kept_map_patches, put_map_patch};
    pub(super) use map_share::{Share, give_share, share_of, take_share};
    pub(super) use patches_file::{put_patches_from, read_patches_of};
    pub use patches_file::{put_patches, read_patches};
    pub(super) use read::edits_of;
    pub use read::{check, check_with, list, read, read_with};
    pub(in crate::app) use read::{problems, read_unchecked};
}
pub(crate) mod object_clock;
pub(crate) mod object_light;
pub mod package_journal;
mod package_follow;
pub mod package_share;
pub mod past;
pub mod package_set;
pub mod package_stack;
/// What a state of the window's panels offers. The states are h2studio's.
pub mod panel_state {
    mod fix;
    pub use fix::{Fix, action_does};
}
mod own_picture;
pub mod panes;
pub mod path_tool;
pub mod brush_tool;
pub mod place_bring;
pub mod place_tools;
pub mod plants;
pub mod rocks;
pub mod patch_store;
pub mod playlist_edit;
pub mod playlist_live;
mod playlist_save;
pub mod playlist_variants;
pub mod picture_copies;
pub mod picture_files;
mod picture_home;
pub mod picture_lacks;
pub mod picture_levels;
pub(crate) mod picture_material;
mod picture_press;
pub mod pixels;
pub mod pools;
pub mod pose;
pub(crate) mod pose_ask;
pub mod pose_backdrop_gpu;
pub mod pose_background;
pub mod pose_brow;
pub mod pose_catalog;
pub mod pose_clip;
pub mod pose_fingers;
pub mod pose_hand;
pub mod pose_lid;
pub mod pose_worn;
pub use anim_edit::ik as pose_ik;
/// What drew a posed character, and what stands behind him. The stage of a
/// page is [`object_picture`].
pub mod pose_stage {
    mod shown;
    pub use shown::{Quality, Shown};
    pub(crate) use shown::backdrop_scene;
}
pub mod props;
pub mod rays;
pub mod recordings;
pub mod rig;
/// The structures of the level.
pub mod rendered_bsp;
pub mod rules_edit;
pub(crate) mod step_words;
pub mod script_edit;
pub(crate) mod script_live;
#[path = "browser/script_sample.rs"]
pub(crate) mod script_sample;
pub mod scripts;
pub(crate) mod script_many;
pub(crate) mod script_map_names;
pub mod shader;
pub mod shader_edit;
pub(crate) mod shader_users;
pub mod shared_refs;
pub mod shortcuts;
pub mod slug;
pub mod split;
pub(crate) mod source_asset;
pub mod sound_edit;
pub mod sound_mouth;
pub mod sound_replace;
pub mod stage_light;
pub mod step_order;
pub(crate) mod steer;
pub(crate) mod localized_strings;
pub mod string_drafts;
pub mod string_ids;
#[path = "browser/strings.rs"]
mod strings;
/// The ready-made structures that stand in the open map, the pack they are of,
/// and the levels it is cut from.
pub(crate) mod standing;
#[path = "browser/structure_cuts.rs"]
pub(crate) mod structure_cuts;
pub(crate) mod structure_shelf;
mod replaced_map;
/// Why a building's call came to nothing.
pub mod structure {
    mod error;
    mod made;
    pub use error::StructureError;
}
pub mod tag_api;
pub mod tag_changes;
pub mod tag_checkpoint;
pub mod tag_doc;
pub(crate) mod tag_raw;
pub mod tag_record;
pub mod tag_run;
pub mod tag_shared;
pub mod tag_structure;
pub mod tag_tree;
pub mod tag_view;
/// The folder the Library's tree last picked.
pub mod tags_side {
    pub(crate) mod waveform;
    mod folder;
    pub use folder::{SideView, TagsSide};
}
/// What the viewport asks of the level.
mod stage {
    mod sky;
}
pub mod sky_from;
pub(crate) mod spawn_tag;
pub mod sky_list;
pub mod sky_outside;
pub mod sky_pick;
pub mod sky_place;
pub mod sky_scene;
pub mod sky_screen;
pub mod sky_shelf;
pub mod terrain;
pub mod texture_editor;
pub mod textures;
pub mod glyph_set;
mod item_glyph;
/// The game's menus and ours, its HUDs and those packages draw.
#[cfg(feature = "web-screens")]
pub mod hud;
#[cfg(feature = "web-screens")]
pub mod hud_doc;
#[cfg(feature = "web-screens")]
pub mod hud_kit;
#[cfg(feature = "web-screens")]
#[path = "browser/hud_level.rs"]
mod hud_level;
pub mod notices;
#[cfg(feature = "web-screens")]
pub mod package_hud;
#[cfg(feature = "web-screens")]
pub mod pieces;
#[cfg(feature = "web-screens")]
pub mod menus;
#[cfg(feature = "web-screens")]
pub mod shapes;
#[cfg(feature = "web-screens")]
pub mod ui_flow;
#[cfg(feature = "web-screens")]
pub mod ui_screens;
pub mod water;
pub mod water_of;
pub mod water_look;
/// The whole look of a level in one pick.
pub mod mood;
/// Weather in one pick.
pub mod weather;
pub(crate) mod word_match;
pub mod working_package;
pub(crate) mod world_cameras;
pub mod world_tool;

/// The window's pages, by the native build's names.
pub mod shell {
    pub(crate) mod page;
    pub use super::pages::{Tab, Tabs, kind_here};
    pub use page::{CloseBatch, Dest, Doc, LinkPage, Page, told_apart};
}

#[path = "browser/art.rs"]
pub(crate) mod art;
/// The open map, by the name the native build's reads have for it.
pub(crate) mod tag_browse {
    pub(crate) use super::art::ShownMap;
    pub use super::edited_map::AnyMap;
}
#[path = "browser/campaign_levels.rs"]
mod campaign_levels;
#[path = "browser/cinematics.rs"]
mod cinematic_files;
#[path = "browser/disc.rs"]
pub mod disc;
/// What a level's values are searched with, by the native build's name.
pub mod disc_values {
    pub use ::tag_document::values::*;
}
#[path = "browser/disc_reads.rs"]
pub(crate) mod disc_reads;
#[path = "browser/documents.rs"]
mod documents;
#[path = "browser/every_map.rs"]
pub(crate) mod every_map;
#[path = "browser/forge.rs"]
mod forge_page;
#[path = "browser/ground_builds.rs"]
mod ground_builds;
#[path = "browser/made_maps.rs"]
pub(crate) mod made_maps;
#[path = "browser/package_levels.rs"]
pub(crate) mod package_levels;
#[path = "browser/xbox.rs"]
pub(crate) mod xbox;
/// The form of a new map's dialog.
pub(crate) mod new_map {
    mod form;
    pub use form::NewMapForm;
    pub(crate) use form::starter_facts;
}
#[path = "browser/geometry.rs"]
mod geometry_page;
#[path = "browser/level_art.rs"]
mod level_art;
#[path = "browser/level_objects.rs"]
mod level_objects;
#[path = "browser/level_scenery.rs"]
pub(crate) mod level_scenery;
#[path = "browser/level_sound.rs"]
pub(crate) mod level_sound;
#[path = "browser/links.rs"]
pub mod links;
#[path = "browser/materials.rs"]
mod materials;
#[path = "browser/model_parts.rs"]
mod model_parts;
#[path = "browser/object_picture.rs"]
pub(crate) mod object_picture;
#[path = "object_pictures/browser.rs"]
pub(crate) mod object_pictures;
#[path = "browser/packages.rs"]
pub(crate) mod packages;
#[path = "browser/palettes.rs"]
pub(crate) mod palettes;
#[path = "browser/sky_parts.rs"]
mod sky_parts;
#[path = "browser/pages.rs"]
mod pages;
#[path = "browser/pose_page.rs"]
mod pose_page;
#[path = "browser/pending_edits.rs"]
pub mod pending_edits;
#[path = "browser/piece_models.rs"]
pub(crate) mod piece_models;
#[path = "browser/pictures.rs"]
mod pictures;
#[path = "browser/playlists.rs"]
mod playlists;
#[path = "browser/map_setup.rs"]
mod map_setup;
#[path = "browser/fonts.rs"]
mod fonts;
#[path = "browser/game_type.rs"]
mod script_page;
#[path = "browser/scripts.rs"]
pub(crate) mod script_files;
#[cfg(feature = "web-screens")]
#[path = "browser/screen_kit.rs"]
pub(crate) mod screen_kit;
#[path = "browser/side_reads.rs"]
pub mod side_reads;
#[path = "browser/tables.rs"]
mod tables;
#[path = "browser/ui_page.rs"]
mod ui_page;

/// What a picture for the GPU is made of.
pub mod map_pack {
    pub use tag_pictures::Picture;
}

pub use cinematics::{CinematicAction, CinematicsTool};
pub use creatures::{CreatureAction, CreaturesTool};
pub use encounters::{EncounterAction, EncountersTool};
pub use events::{EventAction, EventsTool};
use log::{Log, LogLine};
pub use map_facts::MapFacts;
pub use navigation::{NavAction, NavHistory, NavLocation, Selection};
pub use playlist_edit::PlaylistEdit;
pub use playlist_save::PlaylistPlace;
pub use playlists::PlaylistsFrom;
pub(crate) use navigation::SelectionRevision;
pub use scripts::{ScriptAction, ScriptsTool};
pub use shell::Doc;
pub use tag_doc::{BlockEdit, BlockOp, TagAction, TagDoc, TagWrite};
#[cfg(feature = "web-screens")]
pub use hud::HudTool;
#[cfg(feature = "web-screens")]
pub use ui_screens::Pick;
pub use working_package::EditChoice;

/// One command. Each does what the native build's of its name does.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Undo,
    Redo,
    SaveAllStrings,
    Select(Option<(BlockKind, usize)>),
    ToggleSelect((BlockKind, usize)),
    SelectMany(Vec<(BlockKind, usize)>),
    SelectVolume(Option<usize>),
    SelectSurface(Option<usize>),
    SelectNav(Option<NavPick>),
    SelectStructure(Option<u32>),
    /// One of them beside those that are selected, or no longer.
    ToggleStructure(u32),
    /// Moves a ready-made structure, or what else its pane does.
    Stand(standing::StandAction),
    FocusSelected,
    FrameAll,
    GestureSet { position: [f32; 3], ypr: [f32; 3] },
    GestureSlide { ray: geometry::Ray, grab: [f32; 2], offsets: SlideOffsets, opts: SlideOpts },
    GestureScale(f32),
    VolumeGesture(Frame),
    EndGesture,
    SetArea { index: usize, area: Option<Area>, merge: Option<u64> },
    SealEdit,
    SetField { block: BlockKind, index: usize, field: String, value: Value, merge: Option<u64> },
    EditSelection { field: String, edit: FieldEdit, merge: u64 },
    ConvertHill(usize),
    SnapToGround { align: Option<bool> },
    FacePoint(Option<[f32; 3]>),
    AddVolume { frame: Option<Frame>, kill: bool },
    SetVolumeFrame { index: usize, frame: Frame, merge: Option<u64> },
    NameObject { block: BlockKind, index: usize, name: Option<String> },
    NameVolume { index: usize, name: Option<String> },
    RemoveVolume(VolumeKind, usize),
    LinkKill(usize),
    LinkBsp(BspSwitch),
    /// Let a full list of the level grow.
    SetAllowGrowth(bool),
    /// See `App::set_allow_unverified_geometry`.
    SetAllowUnverifiedGeometry(bool),
    /// Open the level again as the disc has it, without its saved geometry.
    OpenOwnShape,
    LevelPicture,
    /// A new entry where the camera looks.
    Add(BlockKind),
    PlaceAt(BlockKind, Option<usize>, [f32; 3]),
    PlacePiece(String, crate::viewport::placing::Placed),
    PlaceLabelAt { kind: LabelKind, at: [f32; 3], facing: f32, team: u8, phase: u16 },
    Delete,
    Duplicate,
    DeleteEntry(BlockKind, usize),
    DuplicateEntry(BlockKind, usize),
    SetFlySpeed(f32),
    SetCameraFov(f32),
    /// See `App::light_action`.
    SetLit(bool),
    SetLayers(Layers),
    Tag(TagAction),
    Structure(tag_structure::Command),
    /// A tag of its own for one use on the level, or the shared one again
    /// ([`own_tags`]).
    Own(own_tags::OwnAction),
    Disc(disc::DiscAction),
    Material(material::MaterialAction),
    /// The level's geometry.
    Bsp(bsp_edit::BspAction),
    Model(modeling::ModelAction),
    Area(bsp_areas::AreaAction),
    LeaveGeometry,
    Encounter(EncounterAction),
    Creature(CreatureAction),
    Event(EventAction),
    Cinematic(CinematicAction),
    GameSetup(game_setup::SetupAction),
    /// Build a new map from a starter (`starter_map::TEMPLATES`).
    /// With `replace` the one of its name is deleted once it is built.
    /// `bring` is never on here: the bases come from the native pack.
    NewMap { title: String, kind: starter_map::Kind, template: &'static str, modes: Option<Vec<starter_map::Mode>>, replace: bool, bring: bool, saves_to: Option<String> },
    SaveRules,
    /// Open other playlists.
    OpenPlaylists(PlaylistsFrom),
    /// Change the open playlists, as one step.
    EditPlaylist(PlaylistEdit),
    /// Give a playlist's entry a game type.
    SetEntryVariant(usize, usize, Box<variants::GameVariant>),
    /// Save the playlists into the package saves go to.
    SaveHopper,
    DownloadPlaylists,
    /// Go where the site signs in to Live.
    Live(live_account::LiveAction),
    /// Read or replace the playlists Live serves.
    PlaylistLive(playlist_live::PlaylistLiveAction),
    /// Open this one of the fonts that are listed.
    OpenFont(String),
    /// Give the visitor the open font as it is.
    SaveFont,
    SavePose,
    /// Save the cursors, headset pointer settings and button sets together.
    SaveControls,
    /// The picker of a game type, for a playlist's entries.
    PickGameType,
    RefreshPickerVariants,
    Script(ScriptAction),
    /// What is done to the level's own sky.
    Sky(sky_list::SkyAction),
    /// All water in the level is this Halo's, and what is made next.
    WaterOf(water_of::Halo),
    /// What is done to the picked mist.
    Fog(mist_places::FogAction),
    Mix(mixes::MixAction),
    /// What is done to a bitmap of the map, or to a picture that is painted.
    Bitmap(textures::BitmapAction),
    /// Save a picture that a package adds.
    SavePicture(Doc),
    /// What is done to an effect, or to a particle's own curves.
    Effect(effect_edit::EffectAction),
    Clipboard(interact::ClipAction),
    Drop { payload: interact::Payload, target: interact::Target },
    Navigate(NavAction),
    /// The window of every string, or the rename of one.
    StringIds(string_ids::Ask),
    Go(shell::Dest),
    /// Bring a tag's tab to the front, opening it.
    OpenDoc(Doc),
    /// Open a tag in a tab behind the one in front.
    OpenTagBeside(map::TagId),
    FocusDoc(Doc),
    CloseDoc(Doc),
    /// Keep a preview tab (`true`), or make a kept one a preview.
    PinDoc(Doc, bool),
    CloseBatch(Option<Doc>, shell::CloseBatch),
    ReopenClosed,
    /// Show a screen of ours in a state, or one of the game's.
    #[cfg(feature = "web-screens")]
    UiPick(Pick),
    /// Show the pictures of a folder of screens (none: the one picked).
    #[cfg(feature = "web-screens")]
    UiBrowse(Option<ui_screens::Browse>),
    /// A pad press on the screen shown.
    #[cfg(feature = "web-screens")]
    UiPress(screen_kit::ui_kit::input::Input),
    /// Give the visitor the screen's picture and its pieces as JSON.
    #[cfg(feature = "web-screens")]
    UiExport,
    /// Select or edit a piece of the screen shown, revert, save.
    #[cfg(feature = "web-screens")]
    UiEdit(ui_screens::edit::EditAction),
    /// Show and edit a HUD of the open map.
    #[cfg(feature = "web-screens")]
    HudPick(map::TagId),
    /// Draw a HUD with the one edited, or stop.
    #[cfg(feature = "web-screens")]
    HudWith(map::TagId, bool),
    #[cfg(feature = "web-screens")]
    HudSelect(Option<hud_edit::WidgetKey>),
    /// Set fields of a widget as one step, by its label. Steps with the same
    /// number are one.
    #[cfg(feature = "web-screens")]
    HudPut(hud_edit::WidgetKey, Vec<(&'static str, hud_edit::Value)>, String, Option<u64>),
    /// Put a widget back as its map has it.
    #[cfg(feature = "web-screens")]
    HudPutBack(hud_edit::WidgetKey),
    /// Change the HUD of a package.
    #[cfg(feature = "web-screens")]
    PackageHud(String, package_hud::PackageHudAction),
    /// What the HUD is drawn at.
    #[cfg(feature = "web-screens")]
    HudState(Box<hud_edit::HudState>),
    /// The workspace of the menus and the HUDs: its view, what is picked in
    /// it and what everything in it is drawn at.
    #[cfg(feature = "web-screens")]
    Menus(menus::MenusAction),
    /// Save what is changed of the tags into the package saves go to.
    Save,
    /// Save every open edit.
    SaveAll,
    /// Do what the History page, or an entry shown elsewhere, asks for.
    Past(past::Ask),
    /// The answer to the package picker.
    ChooseEditTarget(EditChoice),
    /// Open a tag, a package or an item of one where it is edited, on `map`.
    OpenAsset { asset: String, map: Option<String> },
    /// Forge mode on for the open level, with its variant in front.
    OpenForge,
    /// Forge mode off. The variant stays open while it has edits.
    LeaveForge,
    /// An edit, a save or a selection of the open Forge variant.
    Forge(forge_variants::ForgeAction),
    /// A `package.*` call of the Package page.
    PackageCommand { method: &'static str, params: serde_json::Value },
    /// A step of one document's own edits.
    UndoDoc(Doc),
    RedoDoc(Doc),
}

/// Why [`App::perform`] did not do what was asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// It ran and failed; the log's error lines.
    Failed(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Failed(why) => f.write_str(why),
        }
    }
}

/// The documents the World's tools change, each with steps of its own.
#[derive(Clone, Copy, Debug)]
enum Steps {
    /// The marks of the block-out's plan, while they are drawn.
    Plan,
    /// The shapes of the block-out, while it is worked on.
    Blockout,
    /// The map's timeline with the documents of the Water tool in it.
    Water,
    /// The map's timeline with the ground's steps in it.
    Ground,
    /// The building in hand.
    Building,
    /// The rocks Paint laid that wait to be built in.
    Rocks,
    /// The cameras the Camera tool moved.
    Cameras,
    /// The level's own sky, light and water.
    Environment,
}

/// The number the next level opened gets.
static LEVELS: AtomicU64 = AtomicU64::new(1);

fn next_level() -> u64 {
    LEVELS.fetch_add(1, Ordering::Relaxed)
}

/// The open map's level and tags, and the state of the window that shows
/// them. One is made with the page and outlives every map opened in it.
pub struct App {
    /// Which level this is: no two opened share one.
    pub level: u64,
    pub session: Session,
    pub layers: Layers,
    /// How new entries land, and the footer's readout.
    pub tool_options: ToolOptions,
    /// The tool in hand over the level.
    pub world: world_tool::WorldState,
    /// Ground and Paint.
    pub terrain: terrain::TerrainTool,
    pub(crate) building: building::BuildingTool,
    /// The pack of structures, as the Library lists it.
    pub(crate) structure_shelf: structure_shelf::StructureShelf,
    /// The levels it is cut from, and the one that is being cut.
    pub(crate) structure_cuts: structure_cuts::StructureCuts,
    /// The structures that stand in the open map.
    pub(crate) standing: standing::Standing,
    /// What goes between two things that stand there.
    pub(crate) join: join::JoinDesk,
    /// Block-out: the plain shapes of a level made here.
    pub blockout: blockout::Blockout,
    /// The marks its brushes may be made from.
    pub plan: blockout_plan::Plans,
    /// Water.
    pub water: water::Water,
    /// Light.
    pub lighting_tool: lighting::Editor,
    /// Fog.
    pub fog: level_fog::FogTool,
    /// What is in the level's sky, and which of it is picked.
    pub sky_list: sky_list::State,
    /// Whose water is made next ([`water_of`]).
    water_of: kept::Kept<Option<water_of::Halo>>,
    /// The ready-made look that is pointed at (`app::looks`).
    looks: looks::Looks,
    /// What the Weather tab has that is no part of the level.
    weather: weather::Desk,
    /// What the Mood tab has that is no part of the level.
    mood: mood::Desk,
    sky_scene: sky_scene::State,
    /// The Skybox screen, and its shelf of the game's skies.
    pub sky_screen: sky_screen::State,
    pub sky_shelf: sky_shelf::State,
    /// The skies the maker kept.
    my_skies: sky_place::Mine,
    /// Path.
    pub path_tool: path_tool::PathTool,
    /// Scatter, the brush of things, and the launcher.
    pub place_tools: Box<place_tools::PlaceTools>,
    /// What the level has from other maps.
    pub(crate) place_bring: place_bring::PlaceBring,
    /// The maps made here whose plants wait for a build.
    plants_wait: ground_builds::PlantsWait,
    /// What every map of the disc can place.
    pub(crate) palettes: palettes::Palettes,
    /// Geometry: the areas of the level, what is open of them and its edits.
    pub areas: bsp_areas::BspAreas,
    structure_cache: level_structure::Cache,
    pub bsp: bsp_edit::BspEdit,
    pub modeling: modeling::Modeling,
    pub surgery: bsp_surgery::Surgery,
    /// What Geometry reads of the disc.
    pub reads: side_reads::SideReads,
    /// The part of the sky or of the light that is asked for.
    pub env_tab: env_tab::EnvTab,
    /// Squad.
    pub encounters: EncountersTool,
    /// Creature.
    pub creatures: CreaturesTool,
    /// The level's scripts, and what is typed of them.
    pub scripts: ScriptsTool,
    /// The level's cinematics, its own and those of the package saves go to.
    pub cinematics: Box<CinematicsTool>,
    pub cinematic_drafts: cinematic_drafts::Drafts,
    pub(crate) piece_models: piece_models::PieceModels,
    /// How far the level's own surfaces are read for its picture.
    level_art: level_art::LevelArt,
    /// How far its objects are.
    level_objects: level_objects::LevelObjects,
    /// How far its sky, fog, decals and plants are.
    level_scenery: level_scenery::LevelScenery,
    /// Event.
    pub events: EventsTool,
    /// The game type script, which holds the events.
    pub rules: rules_edit::RulesEditor,
    pub game_setup: game_setup::GameSetup,
    /// What the disc calls its campaign's levels, and their pictures.
    level_cards: campaign_levels::LevelCards,
    /// The open playlists.
    pub hoppers: hopper_edit::HopperSession,
    /// The playlist shown (0..16).
    pub hopper_selected: usize,
    /// The old playlist picked for the one shown, before it is filled from it.
    pub hopper_preset: Option<usize>,
    playlists: playlists::Held,
    pub live_account: live_account::LiveAccount,
    pub playlist_live: playlist_live::PlaylistLive,
    pub(crate) package_share: package_share::Share,
    pub font_edit: font_edit::FontEdit,
    /// The short film that is open, or the picks for a new one.
    pub(crate) film: film::Bench,
    /// The movement that is acted out, with its takes.
    pub(crate) mocap: mocap::Bench,
    pub controls: controls::Desk,
    pub string_drafts: string_drafts::StringDrafts,
    #[cfg(feature = "web-screens")]
    pub ui_screens: ui_screens::UiScreens,
    #[cfg(feature = "web-screens")]
    pub hud: HudTool,
    /// The picture of the HUD or the menu in front.
    #[cfg(feature = "web-screens")]
    pub board: pieces::Board,
    #[cfg(feature = "web-screens")]
    pub shapes: shapes::Shapes,
    #[cfg(feature = "web-screens")]
    pub menus: menus::Menus,
    #[cfg(feature = "web-screens")]
    pub package_huds: package_hud::PackageHuds,
    #[cfg(feature = "web-screens")]
    kit_fonts: hud_kit::KitFonts,
    /// What of them was in front in the last frame.
    #[cfg(feature = "web-screens")]
    flat_seen: Option<pieces::Front>,
    /// The level's light, air and water of its own.
    pub pairing: crate::play::Bridge,
    /// Where the panes round the level are.
    pub frame: frame::Frame,
    pub(crate) highlighted: BTreeSet<(BlockKind, usize)>,
    /// The tag they are the uses of, when a person asked for them.
    pub(crate) outlined: Option<editing::Outlined>,
    log: Log,
    fly_speed: f32,
    camera_fov: f32,
    unlit: bool,
    /// What the Level pane finds rows by.
    pub filter: String,
    /// The open map's tags and their edits.
    pub tags: TagDoc,
    /// Each tag tab's view: its search, its open lists, its scroll.
    pub tag_views: tag_view::TagViews,
    /// The tag form's settings.
    pub tag_fields: crate::fields::Settings,
    pub(crate) map_picture: map_picture::MapPicture,
    pub(crate) colours: colours::Colours,
    /// The tags' draft: which package it goes to, and what a save of it said.
    pub(crate) edits: edit_target::EditState,
    pub(crate) interact: interact::Interact,
    pub(crate) tag_run: Option<tag_record::Run>,
    /// A window of the strings asked for, until it opens.
    pub(crate) string_ids_asked: Option<string_ids::Ask>,
    /// The materials of our own that are open.
    pub(crate) shader_graphs: shader_edit::ShaderGraphs,
    /// The sounds that are open on the Sound screen.
    pub mixes: mixes::Mixes,
    /// The sound read last, and what plays.
    pub audition: audition::Audition,
    /// The line of the Lips screen.
    pub lips: lips::Bench,
    /// What the sound the page is asked for goes into.
    pub(crate) sound_for: Option<((String, map::TagId), level_sound::SoundFor)>,
    /// What was copied of an effect.
    pub(crate) effect_clip: Option<::effect_edit::Clip>,
    /// What the last edit of an effect made, for its screen to pick.
    pub(crate) effect_made: Option<(map::TagId, Vec<::effect_edit::ItemId>)>,
    /// The picture that is painted.
    pub(crate) pixels: pixels::Pixels,
    pub(crate) upscale: crate::upscale::Upscale,
    pub(crate) picture_material: picture_material::PictureMaterial,
    /// The clips that are open, and what the Clip page shows of them.
    pub(crate) anim: anim::Anim,
    /// The character on the Rig screen, and what is done to him.
    pub pose: pose::PoseStudio,
    /// What is changed of the open map's bitmaps.
    pub(crate) textures: textures::Textures,
    /// What a painted picture is shown on.
    pub(crate) bitmap_preview: bitmap_preview::BitmapPreview,
    /// The items of the packages that are open as documents.
    source_assets: Vec<Option<source_asset::SourceAsset>>,
    pub new_asset: new_asset::NewAsset,
    pub(crate) art_reads: art_reads::ArtReads,
    /// What moves by itself in the pictures of an object goes by this.
    pub(crate) object_clock: object_clock::Clock,
    pub preview_light: object_light::PreviewLight,
    pub(crate) preview_auto_brightness: f32,
    /// The reads of the disc that a screen makes in its own frame.
    disc_waits: disc_reads::Waits,
    /// What the Preview pane and the Model screen show of a model.
    pub(crate) model_view: model_view::ModelView,
    pub(crate) preview_level: object_picture::PreviewLevel,
    /// The game's own tables, of the open disc.
    tables: tables::Tables,
    tag_homes: std::cell::RefCell<Option<(map::TagId, u64, Option<String>, Option<String>)>>,
    pub nav: NavHistory,
    doc_trail: navigation::DocTrail,
    tabs: shell::Tabs,
    /// The open map's name.
    map: Option<String>,
    /// Whether it is a multiplayer or a campaign map, from its header.
    map_class: Option<content::package::MapScope>,
    /// The package the geometry asked for with the map is from.
    laid_from: Option<String>,
    /// Where the open level is kept ([`level_file`]).
    pub level_file: level_file::LevelFile,
    /// The geometry whose patch the disc's worker is making, and the level it
    /// is of (`App::level`).
    geometry_sent: Option<(u64, scenario_edit::GeometryChanges)>,
    /// The same of the last one that went into a package.
    geometry_in: Option<(u64, scenario_edit::GeometryChanges)>,
    /// The tags opened of late, the latest first.
    recent: Vec<map::TagId>,
    /// What the page has to open, which Home shows.
    pub(crate) start: crate::web::start::Start,
    pub(crate) pictures: documents::Pictures,
    /// The tags of every map of the disc.
    pub(crate) every_map: every_map::EveryMap,
    /// The search of every level's values.
    pub disc: disc::DiscState,
    pub(crate) objects: graph::objects::Cache,
    pub(crate) object_thumbnails: object_pictures::ObjectPictures,
    /// The maps the visitor built, and the one that is being built.
    pub(crate) made_maps: made_maps::MadeMaps,
    pub dialogs: made_maps::Dialogs,
    /// The levels a package was built on, and the build that runs.
    pub(crate) package_levels: package_levels::PackageLevels,
    /// The level as it is made for the original Xbox.
    pub(crate) xbox: xbox::Xbox,
    /// What the visitor is told of a long job while they look at something
    /// else.
    pub notices: notices::Notices,
    /// What was changed during play (`app::play_changes`).
    pub(crate) play_changes: play_changes::PlayChanges,
    /// Edits that were made together and are one step (`app::together`).
    pub(crate) together: together::Groups,
    /// The time of day that could not be kept, so it is not tried each frame.
    unkept: Option<environment::EnvDoc>,
    /// The packages of the page's files, read when they change.
    pub(crate) package_sets: package_set::Cache,
    /// The package saves go to, as read last.
    edit_target_seen: working_package::Seen,
    pub(crate) patch_state: patch_store::PatchState,
    /// What the package page shows and has picked.
    pub(crate) changes_page: changes_view::ChangesPage,
    /// Everything that was done, and what the History page shows of it.
    pub past: past::Past,
    /// The package on the Package page.
    pub(crate) package_document: package_doc::Document,
    /// The Forge variant that is open, and the level shown as it changes it.
    pub forge_variants: Box<forge_variants::ForgeVariants>,
    pub forge_mode: forge_mode::ForgeMode,
}

impl App {
    /// The window with no map open.
    pub fn new() -> Self {
        let mut app = Self {
            level: next_level(),
            session: Session::new(),
            layers: Layers::default(),
            tool_options: ToolOptions::default(),
            world: Default::default(),
            terrain: Default::default(),
            building: Default::default(),
            structure_shelf: Default::default(),
            structure_cuts: Default::default(),
            standing: Default::default(),
            join: Default::default(),
            blockout: Default::default(),
            plan: Default::default(),
            water: Default::default(),
            lighting_tool: Default::default(),
            fog: Default::default(),
            sky_list: Default::default(),
            water_of: kept::Kept::named(water_of::FILE),
            looks: Default::default(),
            weather: Default::default(),
            mood: Default::default(),
            sky_scene: Default::default(),
            sky_screen: Default::default(),
            sky_shelf: Default::default(),
            my_skies: Default::default(),
            path_tool: Default::default(),
            place_tools: Default::default(),
            place_bring: Default::default(),
            palettes: Default::default(),
            plants_wait: Default::default(),
            areas: Default::default(),
            structure_cache: Default::default(),
            bsp: Default::default(),
            modeling: Default::default(),
            surgery: Default::default(),
            reads: Default::default(),
            env_tab: Default::default(),
            encounters: Default::default(),
            creatures: Default::default(),
            level_art: Default::default(),
            level_objects: Default::default(),
            level_scenery: Default::default(),
            events: Default::default(),
            rules: Default::default(),
            scripts: Default::default(),
            cinematics: Default::default(),
            cinematic_drafts: Default::default(),
            piece_models: Default::default(),
            game_setup: Default::default(),
            level_cards: Default::default(),
            hoppers: hopper_edit::HopperSession::new(),
            hopper_selected: 0,
            hopper_preset: None,
            playlists: Default::default(),
            live_account: Default::default(),
            playlist_live: Default::default(),
            package_share: Default::default(),
            font_edit: Default::default(),
            film: Default::default(),
            mocap: Default::default(),
            controls: controls::Desk::default(),
            string_drafts: Default::default(),
            pairing: Default::default(),
            frame: Default::default(),
            highlighted: BTreeSet::new(),
            outlined: None,
            log: Log::default(),
            fly_speed: crate::camera::DEFAULT_SPEED,
            camera_fov: crate::camera::DEFAULT_FOV,
            unlit: false,
            filter: String::new(),
            tags: TagDoc::new(tags::registry::Registry::builtin()),
            tag_views: Default::default(),
            tag_fields: Default::default(),
            map_picture: Default::default(),
            colours: Default::default(),
            edits: Default::default(),
            interact: Default::default(),
            tag_run: None,
            string_ids_asked: None,
            shader_graphs: Default::default(),
            pictures: Default::default(),
            every_map: Default::default(),
            disc: Default::default(),
            objects: Default::default(),
            object_thumbnails: Default::default(),
            made_maps: Default::default(),
            package_levels: Default::default(),
            xbox: Default::default(),
            dialogs: Default::default(),
            notices: Default::default(),
            play_changes: Default::default(),
            together: Default::default(),
            unkept: None,
            package_sets: Default::default(),
            edit_target_seen: Default::default(),
            patch_state: Default::default(),
            changes_page: Default::default(),
            past: Default::default(),
            package_document: Default::default(),

            mixes: Default::default(),
            audition: Default::default(),
            lips: Default::default(),
            sound_for: None,
            effect_clip: None,
            effect_made: None,
            pixels: Default::default(),
            upscale: Default::default(),
            picture_material: Default::default(),
            anim: Default::default(),
            pose: pose::PoseStudio::for_previews(),
            textures: Default::default(),
            bitmap_preview: Default::default(),
            source_assets: Vec::new(),
            new_asset: Default::default(),
            art_reads: Default::default(),
            object_clock: Default::default(),
            preview_light: Default::default(),
            preview_auto_brightness: object_light::DEFAULT_BRIGHTNESS,
            disc_waits: Default::default(),
            model_view: Default::default(),
            preview_level: Default::default(),
            tables: Default::default(),
            #[cfg(feature = "web-screens")]
            ui_screens: Default::default(),
            #[cfg(feature = "web-screens")]
            hud: Default::default(),
            #[cfg(feature = "web-screens")]
            board: Default::default(),
            #[cfg(feature = "web-screens")]
            shapes: Default::default(),
            #[cfg(feature = "web-screens")]
            menus: Default::default(),
            #[cfg(feature = "web-screens")]
            package_huds: Default::default(),
            #[cfg(feature = "web-screens")]
            kit_fonts: Default::default(),
            #[cfg(feature = "web-screens")]
            flat_seen: None,
            tag_homes: Default::default(),
            nav: Default::default(),
            doc_trail: Default::default(),
            tabs: Default::default(),
            map: None,
            map_class: None,
            laid_from: None,
            level_file: Default::default(),
            geometry_sent: None,
            geometry_in: None,
            recent: Vec::new(),
            start: Default::default(),
            forge_variants: Default::default(),
            forge_mode: Default::default(),
        };
        app.edits_to_target();
        app
    }

    pub fn log(&self) -> &[LogLine] {
        self.log.lines()
    }

    /// The lines logged since the count of them was `mark`, and the count.
    pub(crate) fn log_since(&self, mark: u64) -> (u64, &[LogLine]) {
        (self.log.mark(), self.log.since(mark))
    }

    /// What the status bar says of the last command, while it is news.
    pub fn said(&self) -> Option<&str> {
        self.log.status_for(Some(self.log_doc())).map(|s| s.text())
    }

    /// The newest error nobody has seen, which the status bar keeps.
    pub fn unseen_error(&self) -> Option<&str> {
        self.log.unseen_error()
    }

    /// It was opened in the Log, or put away.
    pub fn error_seen(&mut self) {
        self.log.error_seen();
    }

    /// Whether the material of our own or the script in front, what a tool of
    /// the World in hand changes, or else the map, its level or its tags, can
    /// undo and redo.
    pub(crate) fn can_step(&self) -> (bool, bool) {
        if self.forge_takes_keys() {
            return self.forge_variants.open.as_ref().map_or((false, false), |open| open.can());
        }
        if let Some(id) = self.front_material() {
            return self.shader_graphs.get(id).map_or((false, false), |g| (g.doc.can_undo(), g.doc.can_redo()));
        }
        if self.script_in_front() {
            return self.rules_can();
        }
        if let Some(what) = self.setup_in_front() {
            return self.open_one_can(what);
        }
        if self.playlists_in_front() {
            return (self.hoppers.can_undo(), self.hoppers.can_redo());
        }
        if self.strings_in_front() {
            return (self.can_step_strings(true), self.can_step_strings(false));
        }
        if self.front_page() == shell::Page::Link(shell::LinkPage::Controls) {
            return (self.controls.can_undo(false), self.controls.can_undo(true));
        }
        if self.film_in_front() {
            return self.film.can();
        }
        if self.mocap_in_front() {
            return self.mocap.edits.can();
        }
        if self.fonts_in_front() {
            return self.font_edit.open.as_ref().map_or((false, false), |o| (o.can_undo(), o.can_redo()));
        }
        if self.rig_in_front() {
            return self.rig_can();
        }
        if self.front_page() == shell::Page::Scripts {
            return self.scripts.edit.as_ref().map_or((false, false), |d| (d.depth().0 > 0, d.depth().1 > 0));
        }
        if self.front_page() == shell::Page::Cinematics {
            return self.cinematic_can();
        }
        if let Some(id) = self.front_sound() {
            return self.mixes.get(id).map_or((false, false), |m| m.can());
        }
        if self.screens_in_front() {
            return self.screens_can();
        }
        if self.front_page() == shell::Page::Doc(Doc::Hud) {
            return self.hud_steps();
        }
        if let Some(track) = self.track_in_front() {
            return self.camera_track_can(&track);
        }
        if let Some(doc) = self.picture_in_front() {
            return self.picture_can(doc);
        }
        if let Some(id) = self.stepped_in_front() {
            return (self.tag_next(id, true).is_some(), self.tag_next(id, false).is_some());
        }
        if self.model_in_front() {
            return self.model_can();
        }
        let (shape, map) = (self.geometry_can(), self.map_can());
        let can = |undo, (shape, map): (bool, bool)| shape || map || self.tool_steps(undo).is_some();
        (can(true, (shape.0, map.0)), can(false, (shape.1, map.1)))
    }

    /// The camera track in front, by its package's item.
    fn track_in_front(&self) -> Option<String> {
        let shell::Page::Doc(doc) = self.front_page() else { return None };
        self.camera_track_tab(doc)
    }

    /// The tag in front when more than its fields has steps: an animation
    /// graph has its clips, a sound its mouths.
    fn stepped_in_front(&self) -> Option<map::TagId> {
        self.front_tag_doc().filter(|&id| self.tags.tag(id).is_some_and(|t| matches!(&t.group.0, b"jmad" | b"snd!")))
    }

    fn is_graph(&self, id: map::TagId) -> bool {
        self.tags.tag(id).is_some_and(|t| t.group.0 == *b"jmad")
    }

    /// Whether tag `doc` has a step to undo and one to redo.
    pub fn doc_can(&self, doc: Doc) -> (bool, bool) {
        let Doc::Tag(id) = doc else { return (false, false) };
        (self.tag_next(id, true).is_some(), self.tag_next(id, false).is_some())
    }

    /// The step Undo (`undo`) or Redo of tag `id` takes next, the tag's or
    /// one of its clips' or its mouths' (`true`), as their steps were made.
    fn tag_next(&self, id: map::TagId, undo: bool) -> Option<(u64, bool)> {
        let clips = self.is_graph(id);
        let own = if clips { self.anim_step_serial(id) } else { self.sound_mouth_step(id) };
        let top = self.tags.step_serial(id).map(|n| (n, false)).into_iter().chain(own.map(|n| (n, true))).max();
        if undo {
            return top;
        }
        let floor = top.map_or(0, |(n, _)| n);
        let own = if clips { self.anim_redo_serial(id, floor) } else { self.sound_mouth_redo_step(id).filter(|n| *n > floor) };
        let tag = self.tags.redo_serial(id).filter(|n| *n > floor).map(|n| (n, false));
        tag.into_iter().chain(own.map(|n| (n, true))).min()
    }

    /// The number of the step Undo (`undo`) or Redo of tag `id` takes next.
    fn doc_next_serial(&self, id: map::TagId, undo: bool) -> Option<u64> {
        self.tag_next(id, undo).map(|(n, _)| n)
    }

    /// Takes it, and says nothing. None when there is no step to take.
    fn doc_step(&mut self, id: map::TagId, undo: bool) -> Result<Option<()>, String> {
        let Some((serial, beside)) = self.tag_next(id, undo) else { return Ok(None) };
        if beside {
            return Ok(self.take_beside(id, undo).then_some(()));
        }
        if undo {
            self.doc_forget_undone(id, serial);
        }
        let step = if undo { self.tags.undo_tag(id) } else { self.tags.redo_tag(id) };
        self.push_tag_patches();
        step.map(|step| step.map(|_| ()))
    }

    /// The next step of tag `id`, which is its clips' or its mouths'.
    /// Whether it was taken.
    fn take_beside(&mut self, id: map::TagId, undo: bool) -> bool {
        let floor = self.tag_next(id, true).map_or(0, |(n, _)| n);
        if undo {
            self.doc_forget_undone(id, floor);
        }
        match (self.is_graph(id), undo) {
            (true, true) => self.anim_undo_in(id),
            (true, false) => self.anim_redo_in(id, floor),
            (false, _) => self.sound_mouth_step_in(id, undo),
        }
    }

    /// Take it, when it is not the tag's own. Whether it was.
    fn step_beside(&mut self, id: map::TagId, undo: bool) -> bool {
        if !self.tag_next(id, undo).is_some_and(|(_, beside)| beside) {
            return false;
        }
        let what = if self.is_graph(id) { "the animation" } else { "the mouth" };
        if self.take_beside(id, undo) {
            self.info(format!("{} {what} in {}", if undo { "undid" } else { "redid" }, self.doc_title(Doc::Tag(id))));
        } else {
            self.edit_nothing(undo);
        }
        true
    }

    /// A model is in front: a change to it can be in any of its tags, and in
    /// its meshes.
    fn model_in_front(&self) -> bool {
        self.front_tag_doc().is_some() && self.shows_model(self.front_page())
    }

    /// Whose the next step is while a tool of the World that has edits of its
    /// own is in hand; `None` for the level's.
    fn tool_steps(&self, undo: bool) -> Option<Steps> {
        match self.front_page() {
            shell::Page::World => {}
            shell::Page::Sky => return self.environment_can_undo(undo).then_some(Steps::Environment),
            _ => return None,
        }
        let mut chain = Vec::new();
        if self.plan_takes_undo() {
            chain.push(Steps::Plan);
        }
        if self.blockout.takes_undo() {
            chain.push(Steps::Blockout);
        }
        if self.water_in_turn() {
            chain.push(Steps::Water);
        }
        if self.terrain.takes_undo() {
            chain.push(Steps::Ground);
        }
        if self.world_tool() == world_tool::WorldTool::Building {
            chain.push(Steps::Building);
        }
        if self.world_tool() == world_tool::WorldTool::Paint {
            chain.push(Steps::Rocks);
        }
        if self.cameras_take_undo() {
            chain.push(Steps::Cameras);
        }
        if self.environment_takes_undo() {
            chain.push(Steps::Environment);
        }
        let (map_undo, map_redo) = self.map_can();
        chain.into_iter().find(|steps| match steps {
            Steps::Plan => self.plan_can_step(undo),
            Steps::Blockout => if undo { self.blockout.can_undo() } else { self.blockout.can_redo() },
            Steps::Water | Steps::Ground => if undo { map_undo } else { map_redo },
            Steps::Building => if undo { self.building.can_undo() } else { self.building.can_redo() },
            Steps::Rocks => {
                let (can_undo, can_redo) = self.place_tools.rocks.can(self.session.step_serial());
                if undo { can_undo } else { can_redo }
            }
            Steps::Cameras => if undo { self.cinematic_can().0 } else { self.cinematic_can().1 },
            Steps::Environment => self.environment_can_undo(undo),
        })
    }

    fn tool_step(&mut self, steps: Steps, undo: bool) {
        match steps {
            Steps::Plan => self.plan_undo_redo(undo),
            Steps::Blockout => self.blockout_undo_redo(undo),
            Steps::Water | Steps::Ground => {
                self.map_step(undo);
            }
            Steps::Building => {
                if let Err(why) = self.building_undo_redo(undo) {
                    self.error(why.to_string());
                }
            }
            Steps::Rocks => self.place_tools.rocks.step(undo),
            Steps::Cameras => self.run_cinematic(CinematicAction::Undo { redo: !undo }),
            Steps::Environment => {
                self.environment_step(undo);
            }
        }
    }

    pub fn info(&mut self, msg: impl Into<String>) {
        self.log_mut().info(msg);
    }

    pub fn error(&mut self, msg: impl Into<String>) {
        self.log_mut().error(msg);
    }

    /// Reports a change that was made, and what of it is not as asked.
    pub fn notice(&mut self, msg: impl Into<String>) {
        self.log_mut().notice(msg);
    }

    /// A [`Self::notice`] of the open level.
    pub(crate) fn level_notice(&mut self, msg: impl Into<String>) {
        self.log_mut().level_notice(msg);
    }

    /// The document a line is logged for: the tag in front, else the level.
    fn log_doc(&self) -> Doc {
        self.front_tag_doc().map_or(Doc::Map, Doc::Tag)
    }

    fn log_mut(&mut self) -> &mut Log {
        self.log.front = Some(self.log_doc());
        &mut self.log
    }

    /// Logs an error; the caller logs success its own way.
    fn ok_or_log<T>(&mut self, r: scenario_edit::Result<T>) -> Option<T> {
        r.map_err(|e| self.error(e.to_string())).ok()
    }

    fn set_highlighted_uses(&mut self, placements: Vec<(BlockKind, usize)>) {
        self.outlined = None;
        self.highlighted = placements.into_iter().collect();
    }

    pub fn fly_speed(&self) -> f32 {
        self.fly_speed
    }

    pub(crate) fn set_fly_speed(&mut self, speed: f32) {
        if speed.is_finite() {
            self.fly_speed = speed.clamp(crate::camera::MIN_SPEED, crate::camera::MAX_SPEED);
        }
    }

    /// Whether the level, models and materials are drawn in light.
    pub(crate) fn lit(&self) -> bool {
        !self.unlit
    }

    /// What lights them, or shows their plain colours.
    pub(crate) fn light_action(lit: bool) -> Action {
        Action::SetLit(lit)
    }

    /// The light button, and Z.
    pub(crate) fn other_light(&self) -> Action {
        Self::light_action(self.unlit)
    }

    /// The camera's lens: horizontal degrees across 4:3.
    pub fn camera_fov(&self) -> f32 {
        self.camera_fov
    }

    pub(crate) fn set_camera_fov(&mut self, fov: f32) {
        if fov.is_finite() {
            self.camera_fov = fov.clamp(crate::camera::MIN_FOV, crate::camera::MAX_FOV);
            self.apply_camera_lens();
        }
    }

    /// Puts the lens on the camera, once a frame: a framing keeps it.
    pub(crate) fn apply_camera_lens(&mut self) {
        crate::camera::apply_lens(self.session.camera_mut(), self.camera_fov);
    }

    /// Runs one command. A failure is the log's.
    pub fn dispatch(&mut self, action: Action) {
        if !matches!(action, Action::CloseDoc(_)) {
            self.closes_after_all();
        }
        let Some(action) = self.forge_gate(action) else { return };
        match action {
            Action::OpenForge => self.open_forge(),
            Action::LeaveForge => {
                if let Err(why) = self.forge_mode_set(false) {
                    self.error(format!("Forge: {why}"));
                }
            }
            Action::Forge(action) => self.run_forge(action),
            Action::Undo | Action::Redo if self.front_material().is_some() => {
                if let Some(id) = self.front_material() {
                    self.step_material(id, action == Action::Undo);
                }
            }
            Action::Undo | Action::Redo if self.script_in_front() => self.step_rules(action == Action::Undo),
            Action::Undo | Action::Redo if self.setup_in_front().is_some() => {
                if let Some(what) = self.setup_in_front() {
                    self.step_setup(what, action == Action::Undo);
                }
            }
            Action::Undo | Action::Redo if self.playlists_in_front() => self.step_doc(Doc::Playlists, action == Action::Undo),
            Action::Undo | Action::Redo if self.strings_in_front() => self.step_strings(action == Action::Undo),
            Action::Undo | Action::Redo if self.film_in_front() => self.film_history(action == Action::Undo),
            Action::Undo | Action::Redo if self.mocap_in_front() => self.mocap_history(action == Action::Undo),
            Action::Undo | Action::Redo if self.fonts_in_front() => self.font_step(action == Action::Redo),
            Action::Undo | Action::Redo if self.front_page() == shell::Page::Link(shell::LinkPage::Controls) => {
                if let Err(why) = self.controls_undo(action == Action::Redo) {
                    self.error(why);
                }
            }
            Action::Undo | Action::Redo if self.rig_in_front() => self.step_rig(action == Action::Undo),
            Action::Undo | Action::Redo if self.track_in_front().is_some() => {
                if self.track_in_front() == self.camera_track_opened() {
                    self.camera_track_step(action == Action::Undo);
                }
            }
            Action::Undo | Action::Redo if self.screens_in_front() => self.step_screens(action == Action::Undo),
            Action::Undo | Action::Redo if self.front_page() == shell::Page::Doc(Doc::Hud) => self.step_hud(action == Action::Undo),
            Action::Undo | Action::Redo if self.front_page() == shell::Page::Cinematics => {
                self.run_cinematic(CinematicAction::Undo { redo: action == Action::Redo });
            }
            Action::Undo | Action::Redo if self.front_page() == shell::Page::Scripts => {
                self.run_script(ScriptAction::CompileUndo { redo: action == Action::Redo });
            }
            Action::Undo | Action::Redo if self.tool_steps(action == Action::Undo).is_some() => {
                if let Some(steps) = self.tool_steps(action == Action::Undo) {
                    self.tool_step(steps, action == Action::Undo);
                }
            }
            Action::Undo | Action::Redo if self.front_sound().is_some() => {
                if let Some(id) = self.front_sound() {
                    self.step_sound(id, action == Action::Undo);
                }
            }
            Action::Undo | Action::Redo if self.picture_in_front().is_some() => {
                if let Some(doc) = self.picture_in_front() {
                    self.step_picture(doc, action == Action::Undo);
                }
            }
            Action::Undo | Action::Redo if self.stepped_in_front().is_some() => {
                if let Some(id) = self.stepped_in_front() {
                    self.step_doc(Doc::Tag(id), action == Action::Undo);
                }
            }
            Action::Undo | Action::Redo if self.model_in_front() => {
                let undo = action == Action::Undo;
                if !self.model_step(undo) {
                    self.edit_nothing(undo);
                }
            }
            Action::Undo | Action::Redo if self.geometry_takes_undo(action == Action::Undo) => self.geometry_step(action == Action::Undo),
            Action::Undo => {
                if !self.map_step(true) {
                    self.edit_nothing(true);
                }
            }
            Action::Redo => {
                if !self.map_step(false) {
                    self.edit_nothing(false);
                }
            }
            Action::Select(entry) => self.pick_entry(entry),
            Action::ToggleSelect(entry) => self.toggle_entry(entry),
            Action::SelectMany(all) => self.session.select_many(all),
            Action::SelectVolume(index) => self.pick_volume(index),
            Action::SelectSurface(index) => self.pick_surface(index),
            Action::SelectNav(pick) => self.pick_nav(pick),
            Action::SelectStructure(id) => self.pick_structure(id),
            Action::ToggleStructure(id) => self.toggle_structure(id),
            Action::FocusSelected => self.frame_selection(),
            Action::FrameAll => self.session.frame_all(),
            Action::GestureSet { position, ypr } => self.gesture(|s| s.gesture_set(position, ypr)),
            Action::GestureSlide { ray, grab, offsets, opts } => {
                self.gesture(|s| s.slide_selection(&ray, grab, &offsets, opts));
            }
            Action::GestureScale(scale) => self.gesture(|s| s.gesture_scale(scale)),
            Action::VolumeGesture(frame) => self.gesture(|s| s.volume_gesture(&frame)),
            Action::EndGesture => {
                self.session.end_gesture();
                self.take_moved_structure();
            }
            Action::Stand(action) => self.run_stand(action),
            Action::SetArea { index, area, merge } => self.set_area(index, area, merge),
            Action::SealEdit => self.session.seal(),
            Action::SetField { block, index, field, value, merge } => self.set_field(block, index, &field, value, merge),
            Action::EditSelection { field, edit, merge } => {
                if let Err(e) = self.session.edit_selection(&field, edit, merge) {
                    self.error(e.to_string());
                }
            }
            Action::ConvertHill(index) => self.convert_hill(index),
            Action::SnapToGround { align } => self.snap_to_ground(align),
            Action::FacePoint(point) => self.face_point(point),
            Action::AddVolume { frame, kill } => self.add_volume(frame, kill),
            Action::SetVolumeFrame { index, frame, merge } => {
                let r = self.session.edit_volume_frame(index, &frame, merge);
                self.ok_or_log(r);
            }
            Action::NameObject { block, index, name } => {
                let result = self.session.name_object(block, index, name.as_deref());
                self.ok_or_log(result);
            }
            Action::NameVolume { index, name } => {
                let result = self.session.name_volume(index, name.as_deref());
                self.ok_or_log(result);
            }
            Action::RemoveVolume(kind, i) => self.remove_volume(kind, i),
            Action::LinkKill(index) => {
                let result = self.session.link_kill(index);
                self.ok_or_log(result);
            }
            Action::LinkBsp(link) => {
                let r = self.session.link_bsp(link);
                if self.ok_or_log(r).is_some() {
                    self.info(format!("Linked BSP {} to {}", link.from, link.to));
                }
            }
            Action::SetAllowGrowth(allow) => {
                self.session.set_allow_growth(allow);
                self.tags.allow_growth = allow;
            }
            Action::SetAllowUnverifiedGeometry(allow) => self.set_allow_unverified_geometry(allow),
            Action::LevelPicture => {
                if let Err(why) = self.show_picture(true) {
                    self.info(why);
                }
            }
            Action::OpenOwnShape => self.start.ask(crate::web::start::Ask::Bare),
            Action::Add(kind) => {
                let r = self.session.add_entry(kind, None);
                if let Some(n) = self.ok_or_log(r) {
                    self.info(format!("added {} {n}", kind.noun()));
                }
            }
            Action::DeleteEntry(kind, i) => self.delete_entry(kind, i),
            Action::DuplicateEntry(kind, i) => self.duplicate_entry(kind, i),
            Action::PlaceAt(kind, like, at) => self.place_at(kind, like, at),
            Action::PlacePiece(asset, placed) => self.run_piece(asset, placed),
            Action::PlaceLabelAt { kind, at, facing, team, phase } => self.place_label_at(kind, at, facing, team, phase),
            Action::Delete => self.delete_picked(),
            Action::Duplicate => self.duplicate_picked(),
            Action::SetFlySpeed(speed) => self.set_fly_speed(speed),
            Action::SetCameraFov(fov) => self.set_camera_fov(fov),
            Action::SetLit(lit) => self.unlit = !lit,
            Action::SetLayers(layers) => self.layers = layers,
            Action::Tag(action) => self.run_map_tag(action),
            Action::Structure(command) => self.run_structure(command),
            Action::Own(action) => {
                if let Some(tag) = self.own_action(action) {
                    self.open_doc(Doc::Tag(tag));
                }
            }
            Action::Clipboard(action) => self.run_clip(action),
            Action::Drop { payload, target } => self.run_drop(payload, target),
            Action::Navigate(action) => {
                if let Err(why) = self.go_to_tag(action) {
                    self.error(why);
                }
            }
            Action::Go(dest) => {
                if let Err(why) = self.go(dest) {
                    self.error(why);
                }
            }
            Action::StringIds(ask) => self.string_ids_asked = Some(ask),
            Action::Material(action) => self.run_material(action),
            Action::Bsp(action) => self.run_bsp(action),
            Action::Model(action) => self.run_model(action),
            Action::Area(action) => self.run_area(action),
            Action::LeaveGeometry => self.leave_geometry(),
            Action::Encounter(action) => self.run_encounter(action),
            Action::Creature(action) => self.run_creature(action),
            Action::Event(action) => self.run_event(action),
            Action::GameSetup(action) => self.run_game_setup(action),
            Action::NewMap { title, kind, template, modes, replace, saves_to, .. } => self.run_new_map(&title, kind, template, modes, replace, saves_to),
            Action::SaveRules => self.save_rules(),
            Action::OpenPlaylists(from) => self.playlists_from(from),
            Action::EditPlaylist(edit) => self.edit_playlist(edit),
            Action::SetEntryVariant(playlist, entry, v) => self.give_entry_variant(playlist, entry, &v),
            Action::SaveHopper => self.save_playlists(),
            Action::DownloadPlaylists => self.download_playlists(),
            Action::Live(action) => self.run_live(action),
            Action::PlaylistLive(action) => self.run_playlist_live(action),
            Action::OpenFont(name) => self.font_open(&name),
            Action::SaveFont => self.font_save(),
            Action::SavePose => {
                self.save_pose();
            }
            Action::SaveControls => {
                if let Err(why) = self.controls_save() {
                    self.error(why);
                }
            }
            Action::PickGameType => self.pick_game_type(),
            Action::RefreshPickerVariants => self.playlist_choices_again(),
            Action::Script(action) => self.run_script(action),
            Action::Cinematic(action) => self.run_cinematic(action),
            Action::WaterOf(of) => match self.water_all_is(of) {
                Ok(count) => self.info(self.water_all_said(of, count)),
                Err(why) => self.error(why),
            },
            Action::Sky(action) => {
                if let Err(why) = self.sky_act(&action) {
                    self.error(why);
                }
            }
            Action::Fog(action) => {
                let done = self.fog_act(&action);
                self.fog_said(done);
            }
            Action::Mix(action) => self.run_mix(action),
            Action::Bitmap(action) => self.run_bitmap(action),
            Action::SavePicture(doc) => self.save_own_picture(doc),
            Action::Effect(action) => self.run_effect(action),
            Action::Disc(action) => {
                if let Err(why) = self.run_disc(action) {
                    self.error(why);
                }
            }
            #[cfg(feature = "web-screens")]
            Action::Menus(action) => self.run_menus(action),
            #[cfg(feature = "web-screens")]
            Action::UiPick(_) | Action::UiBrowse(_) | Action::UiPress(_) | Action::UiExport | Action::UiEdit(_) => self.run_screens(action),
            #[cfg(feature = "web-screens")]
            Action::HudPick(_) | Action::HudWith(..) | Action::HudSelect(_) | Action::HudPut(..) | Action::HudPutBack(_) | Action::PackageHud(..) | Action::HudState(_) => self.run_hud(action),
            Action::Save => {
                if let Err(why) = self.save_open_map() {
                    self.error(why);
                }
            }
            Action::SaveAll => self.save_all(),
            Action::SaveAllStrings => {
                let left = self.save_string_drafts(&string_drafts::DraftFilter::default());
                for why in left {
                    self.error(why);
                }
            }
            Action::Past(ask) => self.run_past(ask),
            Action::ChooseEditTarget(choice) => self.choose_edit_target(choice),
            Action::OpenAsset { asset, map } => {
                if let Err(why) = self.open_asset(&asset, map.as_deref()) {
                    self.error(why);
                }
            }
            Action::PackageCommand { method, params } => self.package_command(method, params),
            Action::UndoDoc(doc) => self.step_doc(doc, true),
            Action::RedoDoc(doc) => self.step_doc(doc, false),
            tab => self.dispatch_tab(tab),
        }
        // An edited tag's tab is kept: the next tag previewed does not take it.
        if let Some(doc) = self.front_doc().filter(|&d| self.doc_dirty(d)) {
            self.pin_doc(doc);
        }
    }

    /// [`Self::dispatch`], by the name the native build's own commands call
    /// it.
    fn run(&mut self, action: Action) {
        self.dispatch(action);
    }

    /// One step of `doc`'s own edits: a tag's, else the map's.
    fn step_doc(&mut self, doc: Doc, undo: bool) {
        if doc == Doc::Forge {
            return self.forge_undo_redo(undo);
        }
        if doc == Doc::Rules {
            return self.step_rules(undo);
        }
        if let Some(what) = game_setup::Saved::of_doc(doc) {
            return self.step_setup(what, undo);
        }
        if doc == Doc::Playlists {
            if !self.step_playlists(undo) {
                self.edit_nothing(undo);
            }
            return;
        }
        if doc == Doc::Ui {
            return self.step_screens(undo);
        }
        if doc == Doc::Hud {
            return self.step_hud(undo);
        }
        if let Doc::Material(id) = doc {
            return self.step_material(id, undo);
        }
        if let Doc::Sound(id) = doc {
            return self.step_sound(id, undo);
        }
        if self.is_picture(doc) {
            return self.step_picture(doc, undo);
        }
        let Doc::Tag(id) = doc else {
            return self.dispatch(if undo { Action::Undo } else { Action::Redo });
        };
        if self.step_beside(id, undo) {
            return;
        }
        if undo && let Some((serial, _)) = self.tag_next(id, true) {
            self.doc_forget_undone(id, serial);
        }
        let step = if undo { self.tags.undo_tag(id) } else { self.tags.redo_tag(id) };
        self.push_tag_patches();
        match step {
            Ok(Some(what)) => self.info(format!("{} {what} in {}", if undo { "undid" } else { "redid" }, self.doc_title(doc))),
            Ok(None) => self.edit_nothing(undo),
            Err(why) => self.error(why),
        }
    }

    /// [`Self::dispatch`], answering what it logged. `discard` is the
    /// native call's: nothing here waits on unsaved edits.
    pub fn perform(&mut self, action: Action, _discard: bool) -> Result<Vec<String>, Refused> {
        use editor_core::Status;
        let mark = self.log.mark();
        self.dispatch(action);
        let mut said = Vec::new();
        for line in self.log.since(mark) {
            match &line.status {
                // A notice reports a change that was made.
                Status::Error(why) if !line.notice => return Err(Refused::Failed(why.clone())),
                Status::Error(text) | Status::Info(text) => said.push(text.clone()),
            }
        }
        Ok(said)
    }

    pub(crate) fn desk(&self) -> Desk<'_> {
        Desk {
            forge_mode: self.forge_mode_on(),
            session: &self.session,
            highlighted: &self.highlighted,
            layers: &self.layers,
            filter: &self.filter,
            terrain: &self.terrain,
            building: &self.building,
            blockout: &self.blockout,
            plan: &self.plan,
            textures: &self.textures,
            water: &self.water,
            areas: &self.areas,
            bsp: &self.bsp,
            modeling: &self.modeling,
            surgery: &self.surgery,
            lighting_tool: &self.lighting_tool,
            tags: &self.tags,
            place_tools: &self.place_tools,
            path_tool: &self.path_tool,
            standing: &self.standing,
            encounters: &self.encounters,
            cinematics: &self.cinematics,
            creatures: &self.creatures,
            game_setup: &self.game_setup,
            level_tab: self.level_tab(),
            tool_options: &self.tool_options,
        }
    }

    /// Where the tools keep their documents, of the page's files.
    fn tool_store(&self) -> desk::HostStore {
        let level = self.level_file.package.clone();
        desk::HostStore { data_root: self.data_root(), package: self.patch_package(None), level, opened: self.opened_package().map(str::to_owned) }
    }

    pub(crate) fn desk_mut(&mut self) -> DeskMut<'_> {
        self.log.front = Some(Doc::Map);
        let store = self.tool_store();
        let forge_mode = self.forge_mode_on();
        let level_tab = self.level_tab();
        let water_next = self.water_next_of();
        DeskMut {
            forge_mode,
            session: &mut self.session,
            highlighted: &self.highlighted,
            layers: &self.layers,
            filter: &self.filter,
            loaded_map: self.map.as_deref(),
            terrain: &mut self.terrain,
            building: &mut self.building,
            blockout: &mut self.blockout,
            plan: &mut self.plan,
            textures: &self.textures,
            water: &mut self.water,
            water_next,
            areas: &mut self.areas,
            bsp: &mut self.bsp,
            modeling: &self.modeling,
            surgery: &self.surgery,
            lighting_tool: &mut self.lighting_tool,
            tags: &self.tags,
            place_tools: &mut self.place_tools,
            path_tool: &mut self.path_tool,
            standing: &self.standing,
            encounters: &self.encounters,
            cinematics: &self.cinematics,
            creatures: &self.creatures,
            game_setup: &self.game_setup,
            tool_options: &mut self.tool_options,
            level_tab,
            store: Box::new(store),
            log: &mut self.log,
        }
    }
}

impl Stage for App {
    fn own_model(&mut self, tag: map::TagId) -> crate::viewport::left_behind::Own {
        use crate::viewport::left_behind::Own;
        let known = self.shown_tags().tag(tag).filter(|t| !t.name.starts_with('#'));
        let id = known.map(|t| format!("tag:{}:{}", tags::defs::fourcc_text(t.group), t.name));
        match id.map(|id| self.piece_model(&id)) {
            Some(piece_models::Model::Reading) => Own::Reading,
            Some(piece_models::Model::Ready(piece)) => Own::Model(piece),
            Some(piece_models::Model::None(_)) | None => Own::None,
        }
    }

    fn camera_track_opened(&self) -> Option<String> {
        App::camera_track_opened(self)
    }

    fn camera_track_gesture(&mut self, index: usize, offset: geometry::Vec3) {
        App::camera_track_gesture(self, index, offset);
    }

    fn camera_track_end_gesture(&mut self) {
        App::camera_track_end_gesture(self);
    }

    fn camera_track_scrub(&mut self, pitch: f32) {
        assets::camera_track::look(pitch);
    }

    fn camera_track_menu(&mut self, ui: &dear_imgui_rs::Ui, asset: &str, id: &str) {
        crate::ui::screens::camera_track::point_menu(ui, self, asset, id);
    }

    fn authored_menu(&mut self, ui: &dear_imgui_rs::Ui, id: &str) {
        crate::ui::cinematic_menu(ui, self, id);
    }

    fn brush_laid(&mut self) {
        App::brush_laid(self);
    }

    fn forge_armed(&self) -> bool {
        crate::ui::forge_palette::armed(self)
    }

    fn forge_block(&self) -> Option<scenario_edit::BlockKind> {
        crate::ui::forge_palette::armed_block(self)
    }

    fn forge_place(&mut self, hit: Option<geometry::Vec3>, repeat: bool) {
        crate::ui::forge_palette::place_at_hit(self, hit, repeat);
    }

    fn forge_dragging(&self) -> bool {
        crate::ui::kit::drag::carries(crate::ui::forge_palette::DRAG_SOURCE)
    }

    fn forge_drop(&mut self, ui: &dear_imgui_rs::Ui, bounds: [[f32; 2]; 2], hit: Option<geometry::Vec3>) -> bool {
        crate::ui::forge_palette::drop_at_hit(ui, self, bounds, hit)
    }

    fn forge_disarm(&mut self) {
        self.forge_variants.armed = None;
    }

    fn desk(&self) -> Desk<'_> {
        App::desk(self)
    }

    fn desk_mut(&mut self) -> DeskMut<'_> {
        App::desk_mut(self)
    }

    fn dispatch(&mut self, action: StageAction) {
        self.stage_dispatch(action);
    }

    fn perform(&mut self, action: StageAction) -> Result<(), Refused> {
        self.stage_perform(action)
    }

    fn fly_speed(&self) -> f32 {
        App::fly_speed(self)
    }

    fn set_fly_speed(&mut self, speed: f32) {
        App::set_fly_speed(self, speed);
    }

    fn sky(&self) -> Option<&dyn crate::viewport::stage::Sky> {
        Some(self)
    }

    fn sky_mut(&mut self) -> Option<&mut dyn crate::viewport::stage::Sky> {
        Some(self)
    }

    fn pools(&mut self) -> Option<&mut dyn crate::viewport::stage::Pools> {
        Some(self)
    }

    fn fogs(&mut self) -> Option<&mut dyn crate::viewport::stage::Fogs> {
        (self.world_tool() == world_tool::WorldTool::Fog).then_some(self as &mut dyn crate::viewport::stage::Fogs)
    }

    fn mists(&mut self) -> Option<&mut dyn crate::viewport::stage::Mists> {
        let there = self.world_tool() == world_tool::WorldTool::Fog && self.mist_off().is_none();
        there.then_some(self as &mut dyn crate::viewport::stage::Mists)
    }

    fn light_position(&mut self, id: &str) -> Option<geometry::Vec3> {
        lighting::find(self, id)?.position
    }

    fn move_light(&mut self, id: &str, to: geometry::Vec3) -> Result<(), String> {
        lighting::edit(self, id, &lighting::Edit { position: Some(to), ..Default::default() }, false).map(drop)
    }

    fn pick_light(&mut self, id: Option<String>) {
        self.light_pick(id);
    }

    fn lay_light(&mut self, at: geometry::Vec3, ray: geometry::Vec3) -> Result<(), String> {
        self.light_lay(at, ray)
    }
}
