//! The studio's state and commands, with no UI toolkit in sight: the
//! opened source and its maps, the active tool, each tool's session
//! (scenario, game variants, playlists), the log, and the unsaved-changes
//! guard. The Dear ImGui layer (`ui`) turns
//! clicks and shortcuts into [`Action`]s and draws this state; tests drive
//! it directly.
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

pub mod announcer;
pub(crate) mod halo2_disc;
pub mod anim;
pub mod anim_graph;
pub mod rig;
pub mod pose;
pub mod pose_brow;
pub mod pose_catalog;
pub mod pose_clip;
pub mod pose_hand;
pub mod pose_fingers;
pub mod pose_lid;
pub mod pose_worn;
pub use anim_edit::ik as pose_ik;
pub mod pose_backdrop_gpu;
pub(crate) mod pose_ask;
pub mod pose_background;
pub mod pose_level;
pub mod pose_spots;
pub mod pose_stage;
pub mod other_games;
pub(crate) mod piece_models;
pub(crate) mod store_models;
pub mod pose_thumbs;
pub mod stage_light;
pub mod audition;
pub mod sound_mouth;
pub mod faces;
pub mod lips;
pub mod mocap;
pub mod lipsync;
pub mod lipsync_face;
pub mod lsnd;
pub mod music;
pub mod sound_replace;
pub mod bot_nav;
pub mod ground;
pub mod commands;
pub mod edit_owner;
pub mod step_names;
pub(crate) mod step_words;
pub mod step_order;
pub mod content_sources;
pub mod content_library;
pub mod disc;
pub(crate) mod disc_mark;
pub mod disc_search;
pub mod disc_values;
pub mod byte_map;
pub mod byte_place;
pub mod field_addr;
pub mod game_window;
pub mod window_capture;
mod favourites;
pub(crate) mod being_read;
pub(crate) mod kept;
mod kept_geometry;
pub(crate) mod kept_read;
mod save_to_package;
pub(crate) mod building;
pub(crate) mod palettes;
pub(crate) mod standing;
pub(crate) mod structure_shelf;
#[cfg(feature = "native")]
pub(crate) mod whole_levels;
pub(crate) mod join;
pub(crate) mod object_pictures;
pub(crate) mod new_map;
pub(crate) mod replaced_map;
pub mod notices;
pub(crate) mod share_map;
pub mod xbox;
pub mod structure;
pub mod history;
pub(crate) mod restore;
pub use restore::RestartWriter;
pub mod hud;
pub mod hud_doc;
pub mod hud_kit;
mod hud_level;
pub mod pieces;
pub mod package_hud;
pub mod menus;
pub mod shapes;
pub mod kinds;
pub mod live;
pub mod live_account;
pub mod image_gen;
pub mod asset_maker;
pub mod asset_model_ai;
pub(crate) mod picture_actions;
pub mod dialogs;
pub mod new_asset;
mod own_picture;
pub mod env_tab;
pub mod lightmaps_view;
pub mod slot_art;
pub mod map_undo;
#[cfg_attr(not(feature = "native"), allow(dead_code))]
pub(crate) mod together;
pub mod side_reads;
pub mod saves;
pub mod field_clip;
pub mod field_range;
pub mod field_says;
pub mod field_units;
pub mod interact;
mod editing;
mod library;
pub mod loading;
mod source_open;
mod navigation;
mod desk;
mod stage;
pub mod level_catalog;
mod level_names;
pub(crate) mod campaign_evolved_scan;
pub mod device_hub;
pub mod device_machine;
pub(crate) mod play_way;
pub mod store_levels;
pub mod map_cards;
pub(crate) mod map_picture;
mod map_facts;
/// How near the open level is to what a game holds.
pub mod limits;
/// The globals by what each value does.
pub mod globals;
pub use map_facts::{MapFacts, limit_of};
pub(crate) use map_facts::placed_now;
pub mod map_pack;
pub(crate) mod file_pictures;
pub mod map_text;
pub mod draft_journal;
pub(crate) mod localized_strings;
pub mod string_drafts;
pub mod pending_edits;
pub mod unsaved_ask;
pub mod changes;
pub mod changes_disc;
pub mod changes_history;
mod changes_read;
pub mod changes_rows;
pub mod changes_view;
pub mod blockout;
pub mod blockout_bench;
pub mod blockout_live;
pub mod blockout_plan;
pub mod plan_draft;
pub mod plan_marks;
mod plan_refused;
pub mod blockout_tools;
pub mod bsp_areas;
pub mod rendered_bsp;
pub(crate) mod bsp_problems;
pub mod bsp_build;
pub mod bsp_edit;
pub mod bsp_surface;
pub mod bsp_whole;
pub mod geometry_kind;
pub mod bsp_surgery;
pub mod concepts;
pub mod log;
pub mod look;
pub mod inspect;
pub mod level_file;
pub mod level_structure;
pub mod day_rows;
mod fog_shore;
pub mod level_fog;
pub mod looks;
pub mod mist_places;
mod level_patches;
pub mod light_hand;
pub mod light_inspect;
mod lit;
pub mod lighting;
pub mod light_probe;
pub mod new_light;
pub mod physics_lab;
pub mod profiler;
pub mod vr_desk;
pub mod light_sets;
pub mod clouds;
pub mod clouds_hands;
pub mod clouds_render;
pub mod clouds_style;
/// Where the clouds a person changes are kept.
pub mod clouds_home;
pub mod clouds_view;
pub mod sky_tags;
pub mod world_tag;
pub mod environment;
pub mod environment_undo;
pub mod sky3d;
pub mod sky_pick;
pub mod world_pick;
pub mod sky_presets;
pub mod sky_library;
pub mod sky_from;
pub mod sky_list;
pub mod sky_place;
/// The page's, which its own build has no tests for.
#[cfg(test)]
#[path = "app/browser/sky_parts.rs"]
mod sky_parts;
pub mod sky_scene;
pub mod sky_outside;
pub mod sky_screen;
pub mod sky_shelf;
pub mod path_tool;
pub mod brush_tool;
pub mod place_bring;
pub(crate) mod play_package;
pub(crate) mod place_piece;
pub mod pools;
pub mod place_tools;
pub mod plants;
pub mod rocks;
pub mod water;
pub mod water_of;
pub mod water_look;
/// The whole look of a level in one pick.
pub mod mood;
/// Weather in one pick.
pub mod weather;
pub mod mesh_tool;
pub mod model_damage;
pub mod model_edit;
pub mod model_view;
pub(crate) mod mesh_model;
pub(crate) mod asset_compile;
pub(crate) mod model_build;
pub mod modeling;
pub mod playlist_edit;
pub mod playlist_live;
mod playlist_save;
pub mod playlist_table;
pub mod playlist_variants;
pub(crate) mod play_check;
pub mod playtest;
pub mod playtest_ask;
pub mod playtest_sim;
pub mod playtest_shown;
pub mod playtest_static;
pub mod playtest_words;
pub mod map_review;
pub mod sim_work;
pub mod simulation;
pub mod external;
pub mod rules_edit;
pub mod rules_view;
pub mod camera_keys;
pub mod cinematic_drafts;
pub mod cinematics;
pub mod film_render;
pub(crate) mod colours;
pub mod creatures;
pub mod encounters;
pub mod events;
pub mod game_setup;
pub mod encounters_live;
pub mod recording_check;
pub mod recordings;
pub mod script_edit;
pub(crate) mod script_many;
pub mod script_debug;
pub(crate) mod script_live;
pub(crate) mod script_sample;
pub(crate) mod game_says;
pub mod script_swap;
pub mod scripts;
pub(crate) mod script_map_names;
pub mod shared_refs;
pub mod effect_edit;
pub mod fx;
pub mod font_edit;
pub mod controls;
/// Films and screenshots: the browser, the film player and the screenshot
/// viewer's document (docs/apps/studio/films.md).
pub mod dates;
pub mod films;
#[cfg(feature = "native")]
pub mod film;
mod page_work;
pub mod glyph_set;
mod item_glyph;
pub mod shader;
pub mod graph_picture;
pub(crate) mod shape_gpu;
pub(crate) mod flat_picture;
pub(crate) mod object_light;
pub(crate) mod object_picture;
pub mod picture_lacks;
pub(crate) mod object_clock;
pub(crate) mod object_lights;
pub(crate) mod art_reads;
pub mod material;
pub mod asset_docs;
pub mod mixes;
pub mod shader_edit;
pub(crate) mod shader_users;
pub mod shader_override;
pub mod shell;
pub mod shortcuts;
pub mod spawn_tag;
pub mod subject;
pub mod tag_api;
pub(crate) mod attach;
pub(crate) mod tag_raw;
pub mod tag_browse;
pub(crate) mod edited_map;
pub mod slug;
pub mod split;
pub mod tag_bundle;
pub mod tag_doc;
pub mod tag_record;
pub mod tag_changes;
pub mod tag_checkpoint;
pub mod tag_run;
pub mod tag_shared;
pub mod tag_structure;
pub(crate) mod in_hands;
pub(crate) mod into_package;
pub(crate) mod source_asset;
pub mod index_links;
pub mod tag_rows;
pub mod string_ids;
pub mod steer;
pub mod tag_view;
pub mod assets;
pub mod content_tree;
pub mod links;
pub mod edit_lines;
mod doc_save;
pub mod edit_target;
pub mod working_package;
pub mod level_values;
pub mod own_tags;
pub mod package_stack;
pub mod patch_store;
pub mod picture_files;
pub(crate) mod picture_copies;
mod picture_home;
pub(crate) mod picture_levels;
pub(crate) mod picture_material;
mod picture_press;
pub mod pixels;
pub mod bitmap_preview;
pub mod recolour;
pub mod mods;
pub mod package_doc;
pub mod package_share;
pub mod package_journal;
mod package_follow;
pub mod past;
pub mod package_set;
pub mod panel_state;
pub mod bench_stage;
pub mod grip_draft;
pub mod preview_switch;
pub mod problems;
pub mod reference;
pub mod review;
pub(crate) mod change_sets;
pub(crate) mod assistant_notes;
pub(crate) mod assistants;
#[cfg(feature = "native")]
pub(crate) mod spark;
#[cfg(feature = "native")]
pub(crate) mod spark_model;
#[cfg(feature = "native")]
mod spark_sound;
pub mod agent_edit;
pub mod rush_session;
pub mod rush_bin;
pub mod rush_run;
pub mod activity;
pub mod rebuild;
pub mod jobs;
pub mod extract;
pub mod imports;
pub mod games;
pub mod games_away;
pub mod games_keep;
mod games_shared;
mod games_start;
#[cfg(feature = "native")]
pub mod getting_ready;
#[cfg(feature = "native")]
pub(crate) mod ready_work;
/// What was changed during play, to be kept or put back.
#[cfg(feature = "native")]
pub(crate) mod play_changes;
pub mod home_attention;
pub mod campaign_evolved_import;
pub mod imports_titles;
pub mod cross_game;
pub mod light_bake;
pub mod lightmap_status;
pub mod light_bake_auto;
pub mod light_queue;
pub mod light_recipe;
pub mod sound_edit;
pub mod sound_import;
pub mod bitmap_import;
pub mod tag_tree;
pub mod tags_side;
pub mod rays;
pub mod terrain;
pub mod textures;
pub mod texture_editor;
pub mod training;
pub(crate) mod screen_kit;
pub mod ui_flow;
pub mod ui_screens;
pub mod voice_batch;
pub mod voice_cast;
pub mod voice_lines;
pub mod voice_teach;
pub mod voice_made;
pub mod voice_setup;
pub mod voice_takes;
pub mod new_line;
pub mod voices;
pub mod voice_inventory;
pub mod flag_rules;
pub mod level_tree;
pub mod forge_mode;
pub mod forge_palette;
pub mod forge_variants;
pub mod graph;
pub mod guide;
pub mod practice;
pub mod bench_share;
pub mod crumbs;
pub mod dock;
pub mod frame;
pub mod level_tab;
pub mod map_tags;
pub mod panes;
pub mod places;
pub mod props;
pub mod world;
pub(crate) mod word_match;
pub(crate) mod world_cameras;
pub mod world_tool;
mod world_show;
pub(crate) mod work;
pub mod workspace;
pub use commands::Refused;
pub use playlist_edit::PlaylistEdit;
pub use playlist_save::PlaylistPlace;
pub use edit_target::{EditChoice, EditState, Picker};
pub use log::{LOG_LIMIT, Log, LogLine, STATUS_ERROR_SECS, STATUS_INFO_SECS};
pub use library::{Compare, block_of, kind_of, markers as library_markers, tris as library_tris};
pub use hud::HudTool;
pub use cinematics::{CinematicAction, CinematicsTool};
pub use creatures::{CreatureAction, CreaturesTool};
pub use encounters::{EncounterAction, EncountersTool};
pub use events::{EventAction, EventsTool};
pub use scripts::{ScriptAction, ScriptsTool};
pub use shell::{Doc, Surface, Tab};
pub use navigation::{NavAction, NavHistory, NavLocation, Selection};
pub(crate) use navigation::SelectionRevision;
pub use tag_doc::{BlockEdit, BlockOp, TagAction, TagDoc, TagWrite};
pub use ui_screens::{Pick, UiScreens};

use editor_core::map_groups::MapGroup;
use editor_core::{MapPack, MapSource, Status};
use hopper_edit::HopperSession;
use scenario_edit::layers::{LayerId, Layers};
use scenario_edit::{BlockKind, MapSource as EditSource, Session};
use variants::GameVariant;

/// The tools of the suite.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToolKind {
    Scenario,
    Playlists,
    /// Our native game screens, drawn and stepped offline
    /// (docs/extensions/game/ui-builder.md).
    UiScreens,
    /// A map's HUDs, drawn as the game places them and edited
    /// (docs/tools/hud-edit/hud-editor.md).
    Hud,
    /// Every field of every tag of the open map (docs/apps/studio/editor.md).
    Tags,
    /// The open map's scripts as source, read only
    /// (docs/apps/studio/rich-editors.md, "Scripts").
    Scripts,
    /// The open map's bitmaps: paint, import and export PNGs
    /// (docs/tools/mesh-edit/modeling.md, "Texture editing").
    Textures,
    Package,
}

impl ToolKind {
    pub const ALL: [ToolKind; 7] = [
        ToolKind::Scenario,
        ToolKind::Tags,
        ToolKind::Scripts,
        ToolKind::Playlists,
        ToolKind::UiScreens,
        ToolKind::Hud,
        ToolKind::Textures,
    ];
    pub fn title(self) -> &'static str {
        match self {
            ToolKind::Scenario => "Scenario",
            ToolKind::Playlists => "Playlists",
            ToolKind::UiScreens => "UI Screens",
            ToolKind::Hud => "HUD",
            ToolKind::Tags => "Tags",
            ToolKind::Scripts => "Scripts",
            ToolKind::Textures => "Textures",
            ToolKind::Package => "Package",
        }
    }
}

/// Where Save writes the map, or what it asks for first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveTarget {
    File(PathBuf),
    Package(PathBuf),
    /// The edits are lines in a package: the edit target, else Unsorted
    /// (`scratch`).
    EditTarget(String),
    Nothing,
}

/// One user command. Everything the menus, toolbar, outliner and keyboard
/// shortcuts do goes through [`App::dispatch`].
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// An editor embedded beside the level created or opened its own document.
    /// Apply its ordinary dirty guard and add the document tab in the background.
    InLevelPanel(Box<Action>),
    /// Open a disc image, a `.map` file or a folder of maps as the source.
    OpenSource(PathBuf),
    /// Open a map from the source's list.
    SelectMap(String),
    /// Open the level again as the disc has it, without the geometry a
    /// package keeps of it ([`App::laid_geometry`]), which stays there.
    OpenOwnShape,
    /// Open a map of a disc folder source (Home's content cards): the
    /// source first when it is not the open one (`app::content_sources`).
    OpenContent {
        kind: cmd_import::Kind,
        path: PathBuf,
        map: String,
    },
    /// Open a level of the tag store as the game plays it
    /// (`doc.open {"level"}`), the Halo 2 disc first when no source is open.
    OpenStoreLevel {
        game: h1_store::key::Game,
        map: String,
    },
    /// Install a disc folder source by its id, as a console job.
    InstallContent(String),
    /// Save the map to its current destination, or write the edit lines to
    /// the edit target (asking for one first when there is none).
    Save,
    SaveRules,
    SaveVrGrip(Doc),
    /// Write a package's own picture back to its item.
    SavePicture(Doc),
    SaveAnimation { doc: u64, placement: Option<anim::DraftPlacement> },
    SaveVoiceLines(Vec<u64>),

    /// **Keep** on a take of a new line: its sound goes to the edit target.
    KeepNewLine { draft: u64, take: usize },
    /// Save As: write the edited map as a whole `.map` file and make that
    /// file the map's Save destination (`doc.save_as`, and Save once a
    /// file is the destination).
    SaveMapAs(PathBuf),
    /// **Export map...**: write the edited map as a whole `.map` file, a
    /// copy. Save keeps its destination.
    ExportMap(PathBuf),
    /// The answer to the package picker.
    ChooseEditTarget(EditChoice),
    /// Open the package picker (the bar's **New package...**).
    PickEditTarget,
    /// Open one of the open map's packages (by directory name).
    OpenPackage(String),
    /// Open a package from the Maps list (by [`PackageEntry::key`]): a
    /// disc map's edit, a new map, or a converted Halo 1 map's variant.
    ///
    /// [`PackageEntry::key`]: editor_core::packages::PackageEntry::key
    OpenPackageEntry(String),
    /// Open a Map Pack map (by its map name, `warlock`, or an installed
    /// package's offer directory): [`map_pack::PackMap`].
    OpenMapPack(String),
    /// Show a map of the open Halo 1 source, read-only.
    SelectHalo1Map(String),
    /// Show a Campaign Evolved container's inventory, read-only.
    SelectEvolvedMap { path: PathBuf, map: String },
    /// Draw a converted map's Halo 1 source over it.
    SetOverlay(bool),
    SetLayers(Layers),
    /// Block-out mode's grid, in units (the View menu's).
    BlockoutGrid(u16),
    /// The viewport's Lighting look (docs/apps/studio/editor.md): the
    /// game's picture or one of its renderer's debug views.
    SetLighting(scenario_edit::native_view::Lighting),
    /// Level > Lightmaps: the World's Light tool on its baked light,
    /// each BSP's lightmap among it
    /// (`App::show_lightmaps`, `lighting.view`).
    OpenLightmaps,
    /// Level > Change colours together: the open level's sky, water, fog,
    /// lights and pictures (docs/apps/studio/design/colour.md, "Change
    /// many").
    LevelColours,
    /// Puts the frame of the level's picture over the World, with its pane
    /// (`map_picture`).
    LevelPicture,
    /// Content > Sky: the open level's Sky tool, where its 3D sky
    /// is chosen (`env.sky`; docs/apps/studio/light-lens.md, "Original sky
    /// or 3D sky").
    OpenSky,
    /// Level > Place water: the Water tool in hand on the open level
    /// (`water.tool {on: true}`; docs/apps/studio/water.md).
    PlaceWater,
    /// The Path tool in hand or away, on the open level (`path.tool {on}`;
    /// docs/tools/path-array/studio-path-tool.md).
    PathTool(bool),
    /// Brings the level in front and takes a tool of the World in hand
    /// (`app::world_tool`): the Level menu's rows.
    TakeTool(world_tool::WorldTool),
    /// Builds the game from its source and carries on where it was
    /// (`app::rebuild`), or stops the build under way.
    RebuildGame,
    /// Hand the controller to the game that is played under the Free cam, or
    /// back to the camera (`crate::pads::Hands`).
    HandOverController,
    /// Get in a live vehicle of the running level, or take a character over
    /// (`play::possession`): the object handle, or with none what is picked,
    /// else what the player looks at. It comes with the keys.
    TakeOver(Option<u32>),
    /// Get in a vehicle the level places, by its block and entry: with
    /// nobody playing, the game is started for it (`play::need`).
    GetIn((scenario_edit::BlockKind, usize)),
    /// Out of the vehicle, or back to the player's own body.
    GiveBack,
    /// File > New scenario: build a starter map of the kind, called `title`,
    /// in the background, and open it (docs/apps/studio/editor.md, "New maps").
    NewMap {
        title: String,
        /// Apply the chosen working package only after the level builds.
        saves_to: Option<String>,
        kind: starter_map::Kind,
        template: &'static str,
        modes: Option<Vec<starter_map::Mode>>,
        /// In place of the map of its name (`app::replaced_map`).
        replace: bool,
        /// With the bases and weapons of the starter's source level.
        bring: bool,
    },
    Undo,
    Redo,
    /// Undo (`undo`), or redo, the next `count` steps: one picked in the list
    /// held behind the tool goes back to it (`app::step_names`).
    Steps { undo: bool, count: usize },
    /// Undo or redo in a given tool, whichever is shown (the agent API's
    /// `doc.undo`).
    UndoIn(ToolKind),
    RedoIn(ToolKind),
    /// Undo (`undo`) or redo the last step of the models: their meshes', with
    /// what was painted with it, their tags' and their pictures', as their
    /// page does, whatever is in front (the agent API's `doc.undo`).
    StepModel { undo: bool },
    /// Set one field of a placement, checked by the scenario first. Edits
    /// with the same merge key in a row are one undo step (a drag).
    SetField {
        block: BlockKind,
        index: usize,
        field: String,
        value: scenario_edit::Value,
        merge: Option<u64>,
    },
    /// Set or clear the area of a netgame flag
    /// (docs/formats/game-markers/gametype-markers.md, "Studio"). Edits with the same
    /// merge key in a row are one undo step (a handle's drag).
    SetArea {
        index: usize,
        area: Option<scenario_edit::marker_view::game_markers::Area>,
        merge: Option<u64>,
    },
    /// Convert the retail hill a corner flag belongs to into one flag with
    /// an area, as one undo step.
    ConvertHill(usize),
    /// Put every selected placement on the level surface straight below
    /// it, as one undo step (**Snap to ground**: the End key, the
    /// toolbar, the menus, `tool.drop`). With `align`, or the tool
    /// options' `ground_align` when `None`, a placement that turns also
    /// tilts to the surface.
    SnapToGround { align: Option<bool> },
    /// Turn every selected placement to face a point (the camera's eye
    /// when `None`), as one undo step (**Face camera**, `scenario.face`).
    FacePoint(Option<[f32; 3]>),
    /// Edit a field of every selected placement (the inspector), one undo
    /// step; edits with the same merge key in a row stay one.
    EditSelection {
        field: String,
        edit: scenario_edit::session::FieldEdit,
        merge: u64,
    },
    /// End a run of merged edits: the next edit is a new undo step.
    SealEdit,
    /// The viewport gizmo's drag: put the selected placement at
    /// `position`, turned to `ypr` (the rest of a multi-selection rides
    /// along). Every one until [`Action::EndGesture`] is one undo step.
    GestureSet {
        position: [f32; 3],
        ypr: [f32; 3],
    },
    /// The move gizmo's drag in slide mode: the pointer's `ray` slides the
    /// selection over the surface it meets, each placement keeping its
    /// height above the ground (`offsets`), the object held where the drag
    /// took it (`grab`). One undo step until [`Action::EndGesture`].
    GestureSlide {
        ray: scenario_edit::geometry::Ray,
        grab: [f32; 2],
        offsets: scenario_edit::session::SlideOffsets,
        opts: scenario_edit::session::SlideOpts,
    },
    /// The scale gizmo's drag: the selection's scale, as
    /// [`Action::GestureSet`].
    GestureScale(f32),
    /// The gizmo was let go: the drag's undo step ends.
    EndGesture,
    /// Move a placement (and turn it, given yaw, pitch and roll) as one
    /// undo step.
    MovePlacement {
        block: BlockKind,
        index: usize,
        position: [f32; 3],
        ypr: Option<[f32; 3]>,
    },
    Select(Option<(BlockKind, usize)>),
    /// Select a trigger volume by index (clearing the placements), or none.
    SelectVolume(Option<usize>),
    /// Select a level collision surface by index (clearing the placements
    /// and the volume), or none. Read only.
    SelectSurface(Option<usize>),
    /// Select a ready-made structure that stands in the map, by its number.
    SelectStructure(Option<u32>),
    /// One of them beside those that are selected, or no longer.
    ToggleStructure(u32),
    /// Move, copy or take away one of them.
    Stand(standing::StandAction),
    /// Select a pathfinding sector, bot polygon, bot link or spot
    /// (clearing the placements, the volume and the surface), or none.
    /// Read only.
    SelectNav(Option<scenario_edit::nav_view::NavPick>),
    /// Select an object alive in the game that no placement stands for, by
    /// its handle, with its definition in the tag tree.
    SelectLive {
        object: u32,
        tag: Option<map::TagId>,
    },
    /// The viewport gizmo's drag on the selected volume: its new box.
    /// Every one until [`Action::EndGesture`] is one undo step.
    VolumeGesture(scenario_edit::volumes::Frame),
    /// Give a trigger volume a new box as one undo step; edits with the
    /// same merge key in a row are one (an inspector drag).
    SetVolumeFrame {
        index: usize,
        frame: scenario_edit::volumes::Frame,
        merge: Option<u64>,
    },
    /// Add a trigger volume at `frame` (or a small box at the camera
    /// focus); with `kill`, a kill trigger naming it in the same undo step
    /// (Make a kill volume).
    AddVolume {
        frame: Option<scenario_edit::volumes::Frame>,
        kill: bool,
    },
    /// Give a placement the name scripts call it by, or take it off.
    NameObject {
        block: BlockKind,
        index: usize,
        name: Option<String>,
    },
    /// The same for a trigger volume.
    NameVolume {
        index: usize,
        name: Option<String>,
    },
    /// Add a kill trigger naming an existing box.
    LinkKill(usize),
    LinkBsp(scenario_edit::volumes::BspSwitch),
    /// Remove a trigger volume or a kill trigger.
    RemoveVolume(scenario_edit::volumes::VolumeKind, usize),
    Navigate(NavAction),
    /// Open the Map workspace on the palette's tag or placement.
    GoTo(Selection),
    /// Add a placement to the selection, or take it out (Ctrl/Cmd+click).
    ToggleSelect((BlockKind, usize)),
    /// Select these placements, the first as the primary (Shift+click in
    /// the outliner).
    SelectMany(Vec<(BlockKind, usize)>),
    /// Add a new placement where the cursor met the level: a copy of an
    /// entry, or the block's first palette item.
    PlaceAt(BlockKind, Option<usize>, [f32; 3]),
    PlacePiece(String, crate::viewport::placing::Placed),
    /// Place a ground label at `at`: one netgame flag with its label, as
    /// one undo step (`app::ground`). The Scene tab's AI and objectives
    /// group and `scenario.add {block: "label"}` both come here.
    PlaceLabelAt {
        kind: scenario_edit::LabelKind,
        at: [f32; 3],
        facing: f32,
        team: u8,
        phase: u16,
    },
    /// Build the AI ground over the open map (`app::ground`): **Build AI
    /// ground**, and `ground.build`.
    BuildGround,
    /// Delete the selected placements.
    Delete,
    /// Duplicate the selected placements.
    Duplicate,
    /// Add a new placement to a block at the camera focus.
    Add(BlockKind),
    /// Delete or duplicate a given entry (the outliner's context menu).
    DeleteEntry(BlockKind, usize),
    DuplicateEntry(BlockKind, usize),
    FrameAll,
    FocusSelected,
    SetFlySpeed(f32),
    /// The World camera's lens, horizontal degrees across 4:3 (`camera::DEFAULT_FOV`).
    SetCameraFov(f32),
    SetAllowGrowth(bool),
    /// The Shader tab's WGSL override box (`shader_override`).
    ShaderOverride(shader_override::OverrideAction),
    /// "Allow unverified geometry writes": while off, a save with
    /// Modeling edits is refused (docs/tools/mesh-edit/modeling.md).
    SetAllowUnverifiedGeometry(bool),
    /// A Modeling command: open, edit, undo a structure or model section.
    Model(modeling::ModelAction),
    /// A BSP area command: the click mode, select and frame an area.
    Area(bsp_areas::AreaAction),
    /// A BSP tab command: pick, select coplanar, collision in step, save
    /// (docs/apps/studio/bsp-editing.md).
    Bsp(bsp_edit::BspAction),
    /// A Textures command: select, paint, fill, import, export, undo.
    Bitmap(textures::BitmapAction),
    /// Have a picture made on its own page (`app::image_gen`).
    Image(image_gen::ImageAction),
    /// Open the Make page with the picked picture or material.
    OpenPictureMaker { subject: picture_actions::Subject, update: bool },
    /// A History command: open an item, give its verdict, regenerate
    /// its candidate (`app::review`).
    Review(review::ReviewAction),
    /// The owner's concept picks and Accept (`app::concepts`): the window
    /// gives these, the socket never.
    Concept(concepts::ConceptAction),
    /// The owner's outline confirmations and look Accept (`app::look`):
    /// the window gives these, the socket never.
    Look(look::LookAction),
    /// Show another tool.
    SetTool(ToolKind),
    OpenEngineVr,
    /// A page of the strip by its key, as `shell.tabs` lists it
    /// (`App::open_page`): every menu row that opens a page and
    /// `shell.open {page}` run this.
    OpenPage(String),
    /// A deep link by where it points ([`shell::Dest`], `App::go`): a
    /// queued route (a field's reference to a placement) resolves where
    /// every other one does.
    Go(shell::Dest),
    /// Close the page in front as the strip's **Close page** does
    /// (`App::close_front_page`): Go > Close page and Cmd+W.
    ClosePage,
    /// A tab menu's batch close of the saved documents around `doc`
    /// (`App::batch_close`); the one in front's with `None` (Go > Close
    /// others, Alt+Cmd+W).
    CloseBatch(Option<Doc>, shell::CloseBatch),
    /// Go > Reopen closed tab (Shift+Cmd+T, `App::reopen_closed`).
    ReopenClosed,
    /// The tab menu's **Pin** and **Unpin**: keep a preview tab, or let
    /// the next preview replace it.
    PinDoc(Doc, bool),
    /// Save (File > Save, Cmd+S) on the Strings page: the drafts of the
    /// map, language and package it lists (`App::save_shown_strings`).
    SaveStrings,
    /// The Strings page's **Save all**: every string draft, group by
    /// group (`App::save_strings`).
    SaveAllStrings,
    /// Save every document with unsaved work, each to where it goes.
    SaveAll,
    OpenText,
    /// The Fonts page (docs/apps/studio/fonts.md).
    OpenFonts,
    /// Open this font of the Font editor's origin. With the open font's
    /// edits unsaved it waits on the one unsaved-edits list.
    OpenFont(String),
    /// Save the open font to its output file (`App::font_save`): the
    /// toolbar's Save, File > Save and Cmd+S while Fonts is in
    /// front (`App::save_action`).
    SaveFont,
    SavePose,
    /// The take of Motion capture, as a clip in the package.
    SaveMocap,
    /// Motion capture with nothing recorded yet.
    NewMocap,
    /// The short film to its file.
    SaveShortFilm,
    /// The page a short film starts on.
    NewShortFilm,
    /// Save the cursors, headset pointer settings and button sets together.
    SaveControls,
    /// Save the HUDs of the three games and their weapon pictures.
    SaveHudDesign,
    /// The VR page's Save: the holds, scopes, pacing and buttons changed.
    SaveVr,
    /// Level > Forge: Forge mode on for the open level, with its variant
    /// document in front (docs/apps/studio/studio-flow.md, "Forge mode").
    OpenForge,
    /// Forge mode off; the variant stays open as a document only while it has edits.
    LeaveForge,
    /// Animate > Captures: the browser (docs/apps/studio/films.md).
    OpenFilms,
    /// Animate > Captures: the browser showing the films with saved clips.
    OpenClips,
    /// A menu row with no command of its own
    /// (`ui::content_rows`).
    Row(crate::ui::content_rows::Row),
    /// A film in the player, its session started.
    OpenFilm(PathBuf),
    /// A screenshot in the viewer.
    OpenShot(PathBuf),
    PlaceMapTextAt([f32; 3]),
    OpenCinematicDrafts { create: bool },
    /// Show an editor's surface: the View menu's editors and a document
    /// brought forward.
    Show(Surface),
    /// Open a browser row's tag (an asset id, `tag:<group>:<path>`) in its
    /// editor, or open a voice, package, or authored item in its document
    /// (`app::assets`). Tag editors use the supplied map or the open map.
    OpenAsset { asset: String, map: Option<String> },
    /// Something of Home's **Where you were**, by its id (`app::work`):
    /// its level, then its page, with the camera and what was picked as
    /// they were left. `landed` is the second half, once that level is in.
    OpenWork { id: String, landed: bool },
    /// **Try it** of the guide, by the id of what is made (`app::guide`):
    /// saves go to Practice from then on (`app::practice`), and the level
    /// it is tried in opens, then its editor. `landed` as for
    /// [`Self::OpenWork`].
    TryIt { id: String, landed: bool },
    /// Begin the Practice package again, throw it away, or have saves go
    /// where they went before.
    Practice(practice::PracticeAct),
    /// **Open as Tag data**: open a tag's tab in the field panel, whatever
    /// editor its group gets (`app::assets`). Open puts it back.
    OpenFields { asset: String, map: Option<String> },
    /// Drive, Fire or Damage of a tag whose level is only looked at: `map`
    /// opens, then the tag, and it is tried there (`app::assets`).
    TryTag { kind: crate::play::try_it::Kind, asset: String, map: String },
    /// Make and open a package item in the edit target.
    CreateAsset(assets::CreateAsset),
    /// A file dropped on the window: a source file (a WAV, a PNG, a model
    /// YAML) becomes an item of `package`, else of the edit target; any
    /// other file opens as a source (`app::assets::drop`).
    DropFile { file: PathBuf, package: Option<String> },
    /// Copy, cut, paste, duplicate: the one clipboard (`app::interact`,
    /// docs/apps/studio/studio-redesign.md, "Interaction").
    Clipboard(interact::ClipAction),
    /// Open the window that lists the map's names, or the one that renames
    /// one (`app::string_ids`).
    StringIds(string_ids::Ask),
    /// Something dragged and let go on a target (`app::interact`).
    Drop { payload: interact::Payload, target: interact::Target },
    /// Esc: leave edit mode, else clear the selection
    /// (`App::step_out`).
    StepOut,
    /// **Done** in the BSP editor: back to the tool before Geometry
    /// (`App::leave_geometry`).
    LeaveGeometry,
    /// **Where used**: the Browser lists what uses the asset, the
    /// `used_by` rows of the link table (`app::assets::browse`).
    WhereUsed { asset: String },
    /// **Show edits**: the Browser lists the package items that change
    /// the asset (`app::assets::browse`).
    ShowEdits { asset: String },
    /// The Browser lists its root again, in place of a link view.
    ClearBrowse,
    /// A field edit, a save or a selection of the open Forge map variant
    /// (`app::forge_variants`).
    Forge(forge_variants::ForgeAction),
    /// The Live account: sign in, sign out, open the bar's menu.
    Live(live_account::LiveAction),
    /// Run a package document control through the package API handlers.
    PackageCommand { method: &'static str, params: serde_json::Value },
    /// Start something new (`App::make_new`).
    New(asset_maker::New),
    /// Run a package repository control through the `history.*` handlers.
    HistoryCommand { method: &'static str, params: serde_json::Value },
    /// Do what the History page, or an entry shown elsewhere, asks for.
    Past(past::Ask),
    /// **Fork for this map**: the asset's edit lines for the open map, in
    /// the edit target (`app::mods`).
    ForkAsset { asset: String },
    /// **Revert for this map**: take the open map's fork of the asset out
    /// of the edit target (`app::mods`).
    RevertAsset { asset: String },
    /// Read the Problems list again: every source, or one of
    /// [`problems::SOURCES`] (`app::problems`).
    RefreshProblems(Option<String>),
    /// Open the document of row `.0` of the Problems list (`app::problems`).
    OpenProblem(usize),
    /// Put every netgame flag the game leaves out in play, in one undo step
    /// (`app::flag_rules`).
    FixLeftOutFlags,
    /// Do what the link of a level check's row names: move the start out of
    /// the wall, bake the area, add the tag to the package (`app::problems`).
    RepairProblem(problems::Problem),
    FixBsps(Option<String>),
    /// Show a file in the Finder (`open -R`): a job's log (`app::jobs`).
    RevealPath(String),
    /// Run `game.preview` for a document (the front one without `doc`),
    /// as the **Preview in game** button does (`app::preview_switch`).
    PreviewInGame(Option<Doc>),

    // Document tabs (`shell`).
    /// Open a document as a tab and bring it to the front: a tag of the
    /// open map in the editor its group gets, or an open tool document.
    OpenDoc(Doc),
    /// Bring a tab to the front, showing its document in its editor.
    FocusDoc(Doc),
    /// Open a tag of the open map in a kept tab beside the one in front,
    /// which stays in front (a Cmd/Ctrl-click or a middle click on a
    /// reference's **Open**; `App::open_tag_beside`).
    OpenTagBeside(map::TagId),
    /// Bring the Home tab to the front (`shell.front`): the levels, with
    /// every document left open.
    ShowHome,
    /// Close a tab: a tool's document (asking about its edits first), or a
    /// tag's tab (its edits stay the map's).
    CloseDoc(Doc),
    /// Undo or redo in a tab's own undo stack.
    UndoDoc(Doc),
    RedoDoc(Doc),

    // UI Screens.
    /// Show a screen of ours in a state, or a retail screen.
    UiPick(Pick),
    /// Show the grid of previews of a root or folder (none: the picture).
    UiBrowse(Option<ui_screens::Browse>),
    /// A pad press on the screen shown.
    UiPress(boot::ui_kit::input::Input),
    /// Write the screen's PNG and JSON and the sheet into a folder (never
    /// a Git checkout).
    UiExport(PathBuf),
    /// Select or edit a widget of the screen shown, revert, save
    /// (`ui_screens::edit`).
    UiEdit(ui_screens::edit::EditAction),

    // HUD.
    /// Open a map of the source in the HUD tool.
    HudOpenMap(String),
    /// Open a package from the Maps list (by key) in the HUD tool.
    HudOpenPackage(String),
    /// Show and edit one of the open map's HUDs.
    HudPick(map::TagId),
    /// Draw another HUD with it (a weapon held, a vehicle seat), or stop.
    HudWith(map::TagId, bool),
    HudSelect(Option<hud_edit::WidgetKey>),
    /// Set a widget field (by its key in the field table); with `merge`
    /// the step joins the last one of the same field.
    HudSet(hud_edit::WidgetKey, String, hud_edit::Value, bool),
    /// Move a widget in the screen mode shown (a drag merges its moves).
    HudMove(hud_edit::WidgetKey, (i16, i16), bool),
    /// Set several fields of a widget as one step, by their keys. Steps
    /// with the same number are one.
    HudPut(hud_edit::WidgetKey, Vec<(&'static str, hud_edit::Value)>, String, Option<u64>),
    /// Put a widget back as its map has it.
    HudPutBack(hud_edit::WidgetKey),
    /// Work on the HUD of a package, by its name.
    PackageHud(String, package_hud::PackageHudAction),
    /// Clanker training (`app::training`).
    Training(Box<training::TrainingAction>),
    /// A level run with no picture (`play::apart`).
    Apart(crate::play::apart::Op),
    /// The state the HUD is drawn at.
    HudState(Box<hud_edit::HudState>),
    /// The workspace of the menus and the HUDs: its view, what is picked in
    /// it and what everything in it is drawn at.
    Menus(menus::MenusAction),
    /// Write the map with the HUD edits as a new `.map`.
    HudSaveAs(PathBuf),
    /// A write from the generic field panel into the selected widget's
    /// element (an HUD edit, with the HUD tool's undo).
    HudWrite(TagWrite),
    /// The field panel asked for something the HUD tool leaves to the Tags
    /// tool: why.
    HudRefused(String),
    // Tags.
    /// A tag editor command: select a tag, write a field, change a block.
    Tag(TagAction),
    /// A list command with what changes with it (a deep copy, index
    /// fields renumbered), one undo step (`app::tag_structure`).
    Structure(tag_structure::Command),
    /// A tag of its own for one use on the level, or the shared one again
    /// ([`own_tags`]).
    Own(own_tags::OwnAction),
    /// An inspector edit always targets the open map's tag document.
    InspectorTag(TagAction),
    /// Open a tag from a shared cache by group and name.
    BrowseSharedTag(map::TagId),
    /// Show another map of the source in the Tags tool, read-only (a
    /// shared cache), or (`None`) the open map again.
    BrowseTags(Option<String>),
    Disc(disc::DiscAction),
    /// Write tags of the map the Tags tool shows as a tag bundle: to
    /// `out`, else under the data root's `tag-bundles/`.
    TagExport {
        tags: Vec<map::TagId>,
        out: Option<PathBuf>,
        options: tag_bundle::ExportOptions,
    },
    /// Replace tags of the open map with a tag bundle's (one undo step).
    TagImport {
        path: PathBuf,
        options: tag_bundle::ImportOptions,
    },

    // Scripts.
    /// A Scripts tool command: show a definition, follow a link, name
    /// builtins from a documentation listing.
    Script(ScriptAction),
    /// A Cinematics panel command: show a cutscene, scrub it, play it in
    /// the paired game, move a camera point (docs/apps/studio/cinematics.md).
    Cinematic(CinematicAction),
    /// An Encounters editor command: select, set fields, add or remove a
    /// spawn or firing position, fill an area (docs/apps/studio/encounters.md).
    Encounter(EncounterAction),
    /// A command of the Creature tool: put down, change or take out a flock
    /// (docs/apps/studio/creatures.md).
    Creature(CreatureAction),
    /// A command of the Sky tool's list: open it, take one of the game's
    /// skies apart, copy, paste, duplicate, take out
    /// (docs/apps/studio/design/skybox.md, "The list").
    Sky(sky_list::SkyAction),
    /// All water in the level is this Halo's, and what is made next.
    WaterOf(water_of::Halo),
    /// Copy, cut, paste, duplicate or take out the picked mist
    /// (docs/apps/studio/design/fog.md, "Mist in one place").
    Fog(mist_places::FogAction),
    /// A command of the level's events: pick, add, change, order or try one
    /// (docs/apps/studio/events.md).
    Event(EventAction),
    /// A game setup edit: a skull set, a campaign, the Firefight or Siege
    /// tool (docs/apps/studio/game-setup.md).
    GameSetup(game_setup::SetupAction),
    /// A command of the Material screen (`app::material`).
    Material(material::MaterialAction),
    /// A command of the Sound screen (`app::mixes`).
    Mix(mixes::MixAction),
    /// A command of a new asset's pages (`app::asset_docs`).
    Asset(asset_docs::AssetAction),
    /// A command of the Effect screen (`app::effect_edit`).
    Effect(effect_edit::EffectAction),

    // Playlists.
    /// Open a `multiplayer_hopper.dat` (either form).
    OpenHopper(PathBuf),
    /// Start from a blank playlist file.
    NewHopper,
    /// Start from the Live server's built-in lineup.
    NewDefaultHopper,
    /// Save the playlist as an item of the edit target.
    SaveHopper,
    /// Save the playlist file to a path (and edit that from now on).
    SaveHopperAs(PathBuf),
    ExportPlaylist(PathBuf),
    /// Give a playlist entry a game variant (one undo step).
    SetEntryVariant(usize, usize, Box<GameVariant>),
    /// Add a `.h2variant` file to the entries' variant picker.
    LoadVariantFile(PathBuf),
    /// Re-read the saved variants for the picker.
    RefreshPickerVariants,
    /// Edit the open playlist file, as one undo step.
    EditPlaylist(PlaylistEdit),
    /// The playlists Live serves: open, compare, publish, put back.
    PlaylistLive(playlist_live::PlaylistLiveAction),

    /// Quit the app, and start it again on the same level and chain
    /// (`update::Update`, docs/apps/studio/update.md).
    RestartStudio,
    /// Quit the app.
    Quit,
}

impl Action {
    /// The tool whose unsaved edits the action would drop, if any.
    fn discards(&self, app: &App) -> Option<ToolKind> {
        let dirty = |t: ToolKind| app.tool_dirty(t).then_some(t);
        // Another map drops the open map's edits and its bitmaps' alike.
        let dirty_map = || dirty(ToolKind::Scenario).or_else(|| dirty(ToolKind::Textures));
        match self {
            Action::InLevelPanel(action) => action.discards(app),
            Action::Quit | Action::RestartStudio => {
                ToolKind::ALL.into_iter().find(|t| app.tool_dirty(*t))
            }
            Action::OpenSource(_) | Action::OpenContent { .. } | Action::OpenStoreLevel { .. } => dirty_map(),
            // A dropped file that is no source file opens as a source.
            Action::DropFile { file, .. } if assets::DropKind::of(file).is_none() => dirty_map(),
            Action::Drop { payload, .. } => app.drop_discards(payload),
            // A shared cache opens in the Tags tool, beside the open map.
            Action::SelectMap(name) if tag_browse::opens_as_tags(name) => None,
            Action::SelectMap(name)
                if app.loaded.as_deref() != Some(name.as_str()) || app.opened_package.is_some() =>
            {
                dirty_map()
            }
            Action::OpenOwnShape => dirty_map(),
            Action::OpenPackageEntry(key) if app.opened_package.as_deref() != Some(key) => {
                dirty_map()
            }
            Action::OpenMapPack(key)
                if app.pack_entry(key).is_some_and(|m| app.opened_pack_map() != Some(m.map.as_str())) =>
            {
                dirty_map()
            }
            Action::SelectHalo1Map(_) | Action::SelectEvolvedMap { .. } => dirty_map(),
            Action::OpenWork { id, landed: false } => app.work_opens(id)?.discards(app),
            Action::TryIt { id, landed: false } => app.try_opens(id)?.discards(app),
            Action::OpenAsset { asset, map: Some(name) } | Action::OpenFields { asset, map: Some(name) } | Action::TryTag { asset, map: name, .. }
                if !asset.starts_with("package:")
                    && (app.loaded.as_deref() != Some(name.as_str())
                        || app.opened_package.is_some()
                        || app.browsing().is_some()) =>
            {
                dirty_map()
            }
            Action::OpenHopper(_)
            | Action::NewHopper
            | Action::NewDefaultHopper
            | Action::PlaylistLive(playlist_live::PlaylistLiveAction::Open) => dirty(ToolKind::Playlists),
            Action::HudOpenMap(_) | Action::HudOpenPackage(_) => dirty(ToolKind::Hud),
            Action::CloseDoc(Doc::Map) => dirty_map(),
            // A tab that holds its own edits asks through the one unsaved-edits
            // list (`App::doc_edits`); its text or set stays for the next open.
            // A variant with unsaved edits refuses to close (`App::close_doc`).
            Action::CloseDoc(
                Doc::Rules | Doc::Voice | Doc::Forge | Doc::Skulls | Doc::Campaigns | Doc::GameContent | Doc::SourceAsset(_)
                | Doc::Material(_) | Doc::Sound(_) | Doc::Asset(_),
            ) => None,
            Action::CloseDoc(doc) => doc.holder().and_then(dirty),
            _ => None,
        }
    }
}

/// Tool saves have a shared command; an exit or a map change asks about
/// every unsaved edit it drops in one list (`app/pending_edits.rs`).
enum Unsaved {
    Tool(ToolKind),
    List(pending_edits::PendingList),
}

/// The answer to the unsaved-changes prompt.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// Save to the document's current destination, then go on.
    Save,
    /// Save the edited map or playlist file here first, then go on.
    SaveAs(PathBuf),
    /// Drop the edits and go on.
    Discard,
    /// Do nothing.
    Cancel,
}

/// The whole studio state.
///
/// It is moved by value, and an unoptimised build copies it more than once in
/// each function that hands it on, on a stack of 2 MB in a thread. So what is
/// large is boxed, and `an_app_is_small_enough_to_hand_on` holds the size.
pub struct App {
    pub(crate) campaign_evolved_scan: Option<campaign_evolved_scan::Scan>,
    pub(crate) campaign_evolved_scan_request: Option<Option<PathBuf>>,
    pub(crate) window_menus: commands::menu_bar::WindowMenus,
    /// `shell.capture` asked of the window ([`window_capture`]).
    pub window_capture: window_capture::WindowCapture,
    source: Option<MapSource>,
    pub(crate) maps: Vec<String>,
    h2_map_groups: HashMap<String, MapGroup>,
    /// The map loaded into the scenario session, by name.
    loaded: Option<String>,
    /// The current map's standalone output, if that was its last save.
    saved_path: Option<PathBuf>,
    pub tool: ToolKind,
    fly_speed: f32,
    /// The World camera's lens, in the game's measure ([`crate::camera::DEFAULT_FOV`]).
    camera_fov: f32,
    /// The socket the window's agent API listens on, when it does.
    agent_socket: Option<PathBuf>,
    /// The listener beside it that the assistant's tools call: the owner's
    /// API without the owner's verdicts (`api::scope`).
    pub(crate) chat_socket: Option<PathBuf>,
    /// The Director's listener beside it, the socket the Director's
    /// session is given (`director.act`, `director.obs`).
    director_socket: Option<PathBuf>,
    /// The owner's conversations with Claude or Codex.
    pub assistant: crate::assistant::Assistant,
    /// The Agent requests sent to the assistant, which bound its edits (`app::agent_edit`).
    pub(crate) agent_edits: agent_edit::Requests,
    /// Edits that were made together and are one step (`app::together`).
    pub(crate) together: together::Groups,
    /// How assistants work here (`app::assistants`).
    pub(crate) assistants: assistants::Assistants,
    /// Guilty Spark, who helps (`app::spark`).
    #[cfg(feature = "native")]
    pub(crate) spark: Box<spark::Spark>,
    /// How the change set in History stands (`app::change_sets`).
    compared: change_sets::Compared,
    pub session: Box<Session>,
    /// The level open in flight on its worker thread, and whether opens
    /// run in the background ([`loading`]).
    pub loads: loading::Loads,
    /// The reads beside it: another map's tags, a bitmap, a mesh
    /// ([`side_reads`]).
    pub reads: side_reads::SideReads,
    /// The open map's write in flight ([`saves`]).
    pub saves: saves::Saves,
    /// Whether the open map was built from the disc ([`disc_mark`]).
    open_map_mark: disc_mark::OpenMap,
    /// Whether the game can walk the open map's collision ([`level_tree`]).
    open_map_trees: level_tree::OpenMap,
    /// The action held behind the unsaved-changes prompt, and the tool
    /// whose edits it would drop.
    pending: Option<(Action, Unsaved)>,
    /// The level the held action was asked about, when it leaves one
    /// ([`unsaved_ask`]).
    pending_level: Option<unsaved_ask::LevelMark>,
    /// The runtime data root (`--data`); `None` is the default one.
    data_root: Option<PathBuf>,
    /// The bots' nav mesh and spots loading for the open map
    /// ([`bot_nav`]).
    bot_nav: bot_nav::BotNavLoad,
    /// The BSP `lighting.at` asks the light bake's scene about.
    light_probe: light_probe::LightProbe,
    /// The AI ground's build and what it made ([`ground`]).
    ground: ground::GroundBuild,
    /// The playlist editor.
    pub hoppers: HopperSession,
    /// A playlist save waiting for the user's word on what it replaces.
    pub playlist_table: playlist_table::PlaylistTable,
    /// The open playlists against the ones Live serves.
    pub playlist_live: playlist_live::PlaylistLive,
    /// The playlist shown (0..16).
    pub hopper_selected: usize,
    /// The preset picked for the shown playlist, before it is applied.
    pub hopper_preset: Option<usize>,
    log: Log,
    quit: bool,
    /// Whether a newer Studio or game is on disk, and what waits on a restart.
    pub update: crate::update::Update,
    /// The local device build, deployment or live debug session.
    pub device_build: crate::device_build::DeviceBuild,
    /// The person's devices, and which of them Play goes to.
    pub devices: device_hub::Hub,
    /// What Play does on each level ([`play_way`]).
    pub(crate) play_bar: play_way::PlayBar,
    /// The engine edit loop: `h2` built and its game started again ([`rebuild`]).
    pub rebuild: rebuild::Rebuild,
    /// The outliner's filter text.
    pub filter: String,
    /// Where edits go and what waits for it (`app::edit_target`).
    pub edits: EditState,
    /// The packages under the data root.
    packages: Vec<editor_core::packages::PackageEntry>,
    /// The package entry open in the scenario tool.
    pub(crate) opened_package: Option<String>,
    source_assets: Vec<Option<assets::SourceAsset>>,
    /// The Browser's link view: Where used or Show edits
    /// (`app::assets::browse`).
    pub browse: assets::Browse,
    /// The tag tabs opened as Tag data: each shows the field panel in
    /// place of its group's editor (`Action::OpenFields`).
    pub(crate) fields_only: std::collections::BTreeSet<map::TagId>,
    /// The Forge map variant open as a document (`app::forge_variants`).
    pub forge_variants: Box<forge_variants::ForgeVariants>,
    /// The Live account Studio is signed in to ([`live_account`]).
    pub live_account: live_account::LiveAccount,
    /// Forge mode: the open scenario edited as a map variant.
    pub forge_mode: forge_mode::ForgeMode,
    /// The open Map Pack, beside the Halo 2 source (its maps resolve their
    /// shared caches from that source).
    mappack: Option<MapPack>,
    /// The Map Pack group (the open disc's maps, else the installed
    /// ones), and the problems with the install already logged.
    pack: Vec<map_pack::PackMap>,
    pack_notes: Vec<String>,
    /// The Maps list's cards (names, descriptions, pictures): the Halo 2
    /// source's, the Halo 1 source's, the packages' pictures; each read
    /// on its own thread (`map_cards`).
    h2_cards: map_cards::CardSet,
    h1_cards: map_cards::CardSet,
    /// The Map Pack's, which no main menu lists.
    pack_cards: map_cards::CardSet,
    /// Where a source with no `default.xbe` or shared maps of its own finds
    /// Halo 2's (`set_halo2_fallback`; a Halo 1 level card's built map).
    halo2_fallback: Option<PathBuf>,
    /// How the last [`Action::OpenSource`] went, for the level picker that
    /// asked: it keeps its path and says why when the source did not open
    /// (`App::take_source_outcome`).
    source_outcome: Option<Result<(), String>>,
    pkg_cards: map_cards::CardSet,
    /// The open Halo 1 source and its maps.
    h1: Option<h1_view::view::H1Source>,
    h1_maps: Vec<String>,
    h1_map_groups: HashMap<String, MapGroup>,
    /// The Halo 1 map shown read-only, and its name.
    h1_view: Option<h1_view::view::H1View>,
    h1_loaded: Option<String>,
    /// The Campaign Evolved container shown read-only, and its source.
    campaign_evolved_view: Option<campaign_evolved_view::EvolvedView>,
    campaign_evolved_loaded: Option<(PathBuf, String)>,
    /// The store level shown (`halo3_guardian`), when the open level came from
    /// the tag store (`app::store_levels`).
    store_loaded: Option<String>,
    /// The store level's card: its entry's name and description and its
    /// game's picture (`map_cards`, `App::store_level_card`).
    store_card: Option<map_cards::Card>,
    /// The open converted map's Halo 1 source.
    compare: Option<Compare>,
    pub layers: Layers,
    /// The viewport's tool options: nudge steps, gravity, snaps and
    /// random turns (docs/tools/scenario-edit/scenario-editor.md, "Tool options").
    pub tool_options: crate::viewport::placing::ToolOptions,
    /// Scatter and the launcher (docs/apps/studio/editor-scenario.md,
    /// "Scatter" and "Launchers").
    pub place_tools: Box<place_tools::PlaceTools>,
    /// The Fog tool.
    pub fog: level_fog::FogTool,
    /// What the open level has from other maps.
    pub(crate) place_bring: place_bring::PlaceBring,
    /// The disc's things by palette, favourites and last placed.
    pub(crate) palettes: palettes::Palettes,
    /// What the person is told of a long job while they look at something
    /// else.
    pub notices: notices::Notices,
    /// The models of the pieces Place shows in the level.
    pub(crate) piece_models: piece_models::PieceModels,
    /// What Halo 1 and Halo 3 have to place.
    pub(crate) other_games: other_games::OtherGames,
    pub(crate) building: Box<building::BuildingTool>,
    pub(crate) structure_shelf: structure_shelf::StructureShelf,
    pub(crate) upscale: crate::upscale::Upscale,
    /// The ready-made structures of the open map, moved by hand.
    pub(crate) standing: standing::Standing,
    #[cfg(feature = "native")]
    pub(crate) whole_levels: whole_levels::WholeLevels,
    #[cfg(feature = "native")]
    pub(crate) join: Box<join::JoinDesk>,
    /// The open level's picture as the game lists it.
    pub(crate) map_picture: map_picture::MapPicture,
    pub(crate) object_thumbnails: object_pictures::ObjectPictures,
    /// The Water tool: surfaces placed on the open level (`app::water`).
    pub water: water::Water,
    /// Ground and Paint: the level's height sheet (`app::terrain`).
    pub terrain: Box<terrain::TerrainTool>,
    /// The Path tool: pieces repeated along a curve (`app::path_tool`).
    pub path_tool: path_tool::PathTool,
    /// The tool in hand over the level (`app::world_tool`).
    pub world: world_tool::WorldState,
    /// The package that keeps the open level ([`level_file`]).
    pub level_file: level_file::LevelFile,
    /// What the viewport's level shows: the Lighting menu's look, drawn
    /// by the game's renderer, in the Draft and in the game's picture.
    pub lighting: scenario_edit::native_view::Lighting,
    /// What the viewport's last level frame could not draw, each as `part:
    /// reason` (`viewport::level::Drawn::gaps`): `view.stats`'
    /// `native.gaps` lists them with the BSPs'.
    pub level_gaps: Vec<String>,
    /// The placements `tag.uses highlight` outlines in the viewport
    /// (a frame round each), until the next highlight or selection.
    pub highlighted: BTreeSet<(BlockKind, usize)>,
    /// The tag they are the uses of, when a person asked for them.
    pub(crate) outlined: Option<editing::Outlined>,
    overlay_rev: u64,
    new_map: Option<new_map::Running>,
    new_map_error: Option<String>,
    new_map_written: Option<new_map::Written>,
    sharing: share_map::Sharing,
    /// The level made for the original Xbox.
    pub(crate) xbox: xbox::Xbox,
    /// Seconds the last mesh import took to read its file (`structure.import`'s `read`).
    structure_read: f32,
    /// A map package was written under `<data>/maps` (File > New scenario, a
    /// block-out build, a package saved again): the paired game reads its
    /// map list again (`maps.rescan`, `play::send_maps_rescan`), so the
    /// map is in Custom Maps at once.
    pub(crate) game_maps_stale: bool,
    /// The UI Screens tool.
    pub ui_screens: Box<UiScreens>,
    /// The HUD tool.
    pub hud: Box<HudTool>,
    pub(crate) sandbox_design: Box<crate::ui::sandbox::Desk>,
    /// The Scripts tool: the open map's scripts, read.
    pub scripts: Box<ScriptsTool>,
    /// The Cinematics panel: the open map's cutscenes and camera points.
    pub cinematic_drafts: cinematic_drafts::Drafts,
    /// The Font editor: Halo 2's packed fonts (docs/apps/studio/fonts.md).
    pub font_edit: font_edit::FontEdit,
    pub controls: controls::Desk,
    /// Films & Screenshots (docs/apps/studio/films.md).
    pub films: films::Films,
    /// What the package page shows and has picked.
    pub changes_page: changes_view::ChangesPage,
    pub map_text: map_text::MapText,
    /// Unsaved string edits, kept across a switch of map, language or
    /// package (`app/string_drafts.rs`).
    pub string_drafts: string_drafts::StringDrafts,
    /// The drag of a whole-tag edit (`app/tag_record.rs`).
    pub(crate) tag_run: Option<tag_record::Run>,
    /// Items of an effect, copied (`app/effect_edit.rs`).
    pub(crate) effect_clip: Option<::effect_edit::Clip>,
    /// Where the items of the last edit of an effect are, for its screen to
    /// pick them.
    pub(crate) effect_made: Option<(map::TagId, Vec<::effect_edit::ItemId>)>,
    /// The shader graphs that are open (`app/shader_edit.rs`).
    pub(crate) shader_graphs: shader_edit::ShaderGraphs,
    picture_maker_row: picture_actions::RowPick,
    /// The sounds open on the Sound screen.
    pub(crate) mixes: mixes::Mixes,
    /// The new assets that are open, each a tab with its steps.
    pub(crate) asset_docs: asset_docs::AssetDocs,
    /// The takes of a person's face on a line (docs/apps/studio/face-page.md).
    pub faces: Box<faces::Bench>,
    /// The Lips screen's line and what is in hand on it.
    pub(crate) lips: lips::Bench,
    /// Motion capture: the camera, the takes and what is made of them.
    pub(crate) mocap: Box<mocap::Bench>,
    /// The short film that is open, or the picks for a new one.
    #[cfg(feature = "native")]
    pub(crate) film: Box<film::Bench>,
    /// Pictures and models the art screens are waiting for.
    pub(crate) art_reads: art_reads::ArtReads,
    /// What the objects in the editors' pictures are lit by.
    pub(crate) object_lights: object_lights::ObjectLights,
    /// What moves by itself in the pictures of an object goes by this.
    pub(crate) object_clock: object_clock::Clock,
    pub preview_light: object_light::PreviewLight,
    pub(crate) preview_auto_brightness: f32,
    /// What every object picture shares (`app::object_picture`).
    pub(crate) object_pictures: object_picture::Pictures,
    /// What the pictures a page asks for are drawn with, once one was
    /// (`api::view::with_renderer`).
    pub(crate) page_gpu: Option<crate::api::PageGpu>,
    pub cinematics: Box<CinematicsTool>,
    /// The Encounters editor: the open campaign level's squads and zones.
    pub encounters: EncountersTool,
    /// How near the open level is to what a game holds.
    pub limits: limits::Limits,
    /// The page of the globals in front, and what is picked on it.
    pub globals: globals::Globals,
    /// The level's flocks and herds, and their preview.
    pub creatures: CreaturesTool,
    pub events: EventsTool,
    /// Skull sets, campaigns and the Firefight and Siege tools
    /// (docs/apps/studio/game-setup.md).
    pub game_setup: Box<game_setup::GameSetup>,
    /// Pairing with a running game: what the agent API asks of it and what
    /// it publishes back (`crate::play::pair`).
    pub pairing: Box<crate::play::pair::Bridge>,
    /// The live physics inspector (docs/apps/studio/physics-lab.md).
    pub physics_lab: physics_lab::PhysicsLab,
    /// The Profiler: the game's frames, and the recordings kept of them.
    pub profiler: profiler::Profiler,
    pub vr_desk: Box<vr_desk::VrDesk>,
    /// Where the Game panel's picture shows: docked or in its own window
    /// (`game_window`, docs/apps/studio/game-view.md, "Pop out").
    pub game_window: game_window::GameWindow,
    /// The tag editor's document over the open map.
    pub tags: TagDoc,
    pub disc: disc::DiscState,
    pub(crate) disc_index: std::cell::RefCell<disc_search::DiscCache>,
    pub(crate) favourites: favourites::Favourites,
    /// Whose marks the World keeps drawn, between runs (`app::world_show`).
    world_show: world_show::WorldShow,
    /// The Problems list as last read (`app::problems`).
    pub problems: problems::Problems,
    /// A check of every source under way (`problems::round`).
    checking: Option<Box<problems::round::Round>>,
    /// What the running game says is wrong with the level (`app::game_says`).
    pub(crate) game_says: Box<game_says::GameSays>,
    pub jobs: jobs::Jobs,
    /// The disc folder's sources for Home (`content_sources`).
    content: content_sources::ContentSources,
    /// The Light tool's bakes, the game's reload and the recipe editor (`light_bake`).
    pub light_bake: Box<light_bake::LightBake>,
    /// The Lighting tool: its selection, filters, solo and mute (`lighting`).
    pub lighting_tool: lighting::Editor,
    /// A mesh waiting on the owner's answer (`structure::MeshAsk`).
    pub mesh_ask: Option<structure::MeshAsk>,
    /// What a field asked of the names' window, until it takes it.
    pub(crate) string_ids_asked: Option<string_ids::Ask>,
    /// What was converted of Halo 1 and Halo 3 (`imports`).
    pub imports: imports::Imports,
    /// The Extract tool: the picked tags, the options and a run (`extract`).
    pub extract: extract::Extract,
    /// The playtest result the layers draw and the pages list
    /// (`app::playtest_shown`).
    pub playtest: playtest_shown::Shown,
    pub(crate) play_check: play_check::PlayCheck,
    /// What the next playtest is asked to be (`app::playtest_ask`).
    pub playtest_ask: playtest_ask::Ask,
    /// The Playtest panel's level check, run after each edit
    /// (`app::playtest_static::Readiness`).
    pub readiness: playtest_static::Readiness,
    pub map_review: map_review::Review,
    /// The superbounce simulation of the same panel (`app::simulation`).
    pub sim: simulation::Sim,
    /// Clanker training (docs/apps/studio/design/training.md).
    pub training: Box<training::Training>,
    /// The level that runs with no picture, if one does.
    pub apart: crate::play::apart::Apart,
    /// Each document's preview target and the Preview in game ask
    /// (`app::preview_switch`).
    pub preview: preview_switch::PreviewSwitch,
    /// The Bench stage's Draft, Game and Diff switch and the one capture
    /// behind Game and Diff (`app::bench_stage`).
    pub bench_stage: bench_stage::BenchStage,
    /// What the picture of the HUD or menu in front shows.
    pub board: pieces::Board,
    /// It in every shape of the window and of the split screen at once.
    pub shapes: shapes::Shapes,
    pub menus: Box<menus::Menus>,
    /// The HUDs of packages that were opened.
    pub package_huds: package_hud::PackageHuds,
    /// The fan-out of every write to the Preview, the own game and an
    /// attached game (docs/apps/studio/live-editors.md).
    pub live: live::Fanout,
    /// The Modeling tool: the open map's geometry session.
    pub modeling: modeling::Modeling,
    /// Which BSP area the viewport hovers, selects and edits.
    pub areas: bsp_areas::BspAreas,
    pub(crate) bsp_cache: crate::play::level_view::bsp_cache::Cache,
    /// The BSP tab's settings (`app::bsp_edit`).
    pub bsp: bsp_edit::BspEdit,
    /// BSP surgery's settings (`app::bsp_surgery`).
    pub surgery: bsp_surgery::Surgery,
    /// Inspect's soups and face explanations of the open level (`app::inspect`).
    pub inspect_cache: inspect::Cache,
    /// The rooms and materials of the structure in hand (`app::level_structure`).
    pub(crate) structure_cache: level_structure::Cache,
    /// The World's block-out mode: the level's brushes (`app::blockout`).
    pub blockout: Box<blockout::Blockout>,
    /// The block-out's plan and the proposals generated from it (`app::blockout_plan`).
    pub plan: blockout_plan::Plans,
    /// Block-out to concepts: estimates, sets, the owner's picks (`app::concepts`).
    pub concepts: concepts::Concepts,
    /// Chosen concept to look: drafts, proposals, swatches (`app::look`).
    pub look: look::LookBench,
    /// The open map's bitmaps and their edits.
    pub textures: textures::Textures,
    /// The picture being painted (`app::pixels`).
    pub pixels: pixels::Pixels,
    pub(crate) picture_material: picture_material::PictureMaterial,
    /// The picture's 3D preview: the bitmap on an object that uses it
    /// (`app::bitmap_preview`).
    pub bitmap_preview: bitmap_preview::BitmapPreview,
    /// The level's own pictures in other colours (`app::recolour`).
    pub recolours: recolour::Recolours,
    /// Image generation's jobs and source (`crate::imagegen`).
    pub imagegen: crate::imagegen::ImageGen,
    /// The link to the user's Codex CLI and its account: install, sign-in
    /// and model (`crate::codex_link`). Shared with the image source and
    /// the `codex` AI provider.
    pub codex: std::sync::Arc<crate::codex_link::CodexLink>,
    /// The New asset window and the asset it is making (`app::new_asset`).
    pub new_asset: new_asset::NewAsset,
    pub asset_model_ai: Box<asset_model_ai::State>,
    /// The BSPs' atlas thumbnails in the Light tool (`app::lightmaps_view`).
    pub lightmaps_view: lightmaps_view::LightmapsView,
    /// The section of the Sky or the Light tool that is asked for
    /// (`env.tab`, Content > Sky).
    pub env_tab: env_tab::EnvTab,
    /// The 3D sky's preset library: the drafts `sky.*` edits and the root
    /// its local packages live under (`app::sky_library`).
    pub sky_library: sky_library::SkyLibrary,
    /// What is in the level's sky as a list, and what of it is picked.
    pub sky_list: sky_list::State,
    /// Whose water is made next, once it was picked ([`water_of`]).
    water_of: kept::Kept<Option<water_of::Halo>>,
    /// The ready-made look that is pointed at (`app::looks`).
    looks: looks::Looks,
    /// What the Weather tab has that is no part of the level.
    weather: weather::Desk,
    /// What the Mood tab has that is no part of the level.
    mood: mood::Desk,
    /// The game's own skies, for the pieces of a level's (`app::sky_scene`).
    sky_scene: sky_scene::State,
    /// Where the Skybox screen looks from, and what it has hold of.
    pub sky_screen: Box<sky_screen::State>,
    /// The pieces of every sky on the disc, as they are read.
    pub sky_shelf: sky_shelf::State,
    /// The skies the maker kept (`app::sky_place`).
    my_skies: sky_place::Mine,
    /// The New map dialog and the popups agents open (`app::dialogs`).
    pub dialogs: dialogs::Dialogs,
    /// The shared AI layer: providers, jobs, cache and budget (`crate::ai`).
    pub ai: crate::ai::Hub,
    /// The Director: watch the paired Firefight game, then nudge it (`crate::director`).
    pub director: crate::director::Handle,
    /// The paired Incursion game's Falls Road run, independent of Firefight.
    pub expedition: crate::director::expedition::Handle,
    /// The adaptive Director and the ordinary listener's request queue.
    pub incursion: crate::director::live::Handle,
    pub incursion_door: Option<crate::api::server::IncursionDoor>,
    /// Studio runs with no window (`--serve`, `--screenshot`): how fast the
    /// picture comes says nothing of the game then.
    pub no_window: bool,
    /// The work agents left for the owner's verdict (`app::review`).
    pub reviews: review::Reviews,
    /// "Make one like this" sets and generator script runs (`crate::asset_maker`).
    pub maker: crate::asset_maker::Maker,
    /// The art bible's cards and picks (`app::reference`).
    pub reference: reference::Reference,
    /// How the field panel shows unnamed fields, saved with the layout
    /// (`fields::Settings`).
    pub tag_fields: crate::fields::Settings,
    /// The sets of colours, and many colours changed together
    /// (`app::colours`).
    pub(crate) colours: colours::Colours,
    /// Each tag tab's view: the one in front and the parked ones
    /// (`app::tag_view`).
    pub tag_views: Box<tag_view::TagViews>,
    /// The selected tag's shared-map line, for the tag and revision.
    tag_homes: std::cell::RefCell<Option<(map::TagId, u64, Option<String>, Option<String>)>>,
    /// Another map of the source shown and edited in the Tags tool (a
    /// shared cache, another level), beside the open map's document
    /// ([`Self::tags`]).
    pub(crate) tag_browse: Option<tag_browse::Browse>,
    /// Browses left with unsaved edits, kept until Save files them, their
    /// map is browsed again or the edits are discarded
    /// (`App::keep_browse`).
    pub(crate) browse_kept: Vec<tag_browse::Browse>,
    /// The clipboard (`app::interact`).
    pub(crate) interact: interact::Interact,
    nav: NavHistory,
    /// The documents brought to the front, for the header's Back and Forward.
    doc_trail: navigation::DocTrail,
    /// The levels last opened, for the Tags home's Continue (`app::tags_side`).
    recent_levels: tags_side::RecentLevels,
    /// Every document that was in front (`app::work`).
    work: work::Work,
    /// The list of the Games page (`games`).
    pub games: games::Games,
    /// A level is being opened by [`Action::OpenContent`], whose own `SelectMap`
    /// is not a second one to remember.
    recent_nested: bool,
    /// What the last tag export and import did, for the agent API.
    pub(crate) last_tag_export: Option<(PathBuf, tag_bundle::ExportReport)>,
    pub(crate) last_tag_import: Option<tag_bundle::ImportReport>,
    /// Sound audition: the decoded sound, the audio output and what plays.
    pub audition: Box<audition::Audition>,
    /// Model poses: the graph read, its clips and the models that use it.
    pub anim: anim::Anim,
    /// The Pose page (`app::pose`; docs/apps/studio/pose-studio.md).
    pub pose: pose::PoseStudio,
    /// The Model tab's state (`model_view`), shared with `model.setup.*`
    /// and `anim.play`.
    pub model_view: Box<model_view::ModelView>,
    /// The Announcer: its voice source and the last line made.
    pub announcer: announcer::Announcer,
    /// Voices: the clone's datasets, jobs and sidecar (`voices`).
    pub voices: voices::Voices,
    pub(crate) package_document: package_doc::Document,
    pub(crate) package_share: package_share::Share,
    /// The authoring repository's history (`history`).
    pub history: history::History,
    /// Everything that was done, and what the History page shows of it.
    pub past: past::Past,
    /// The game type script editor (`rules_edit`).
    pub rules: Box<rules_edit::RulesEditor>,
    /// Disposable editor observations served by `rules.view`.
    pub rules_view: rules_view::RulesView,
    /// The Shader tab's WGSL drafts and pushed overrides (`shader_override`).
    pub shader_overrides: shader_override::Overrides,
    /// The document tabs and the one in front (`shell`).
    tabs: shell::Tabs,
    /// Window id requested by shell.panel, consumed after the destination docks draw.
    pub(crate) command_panel: Option<String>,
    /// The tag workspace: the tree's root, the plan, extraction and
    /// prune (`app::workspace`, docs/tools/workspace/tag-workspace.md).
    pub workspace: workspace::Workspace,
    /// The page that shows the disc being read (`app::getting_ready`).
    pub(crate) getting_ready: Box<getting_ready::GettingReady>,
    /// What is made of the disc before it is asked for (`app::ready_work`).
    pub(crate) ready_work: ready_work::ReadyWork,
    /// What was changed during play (`app::play_changes`).
    #[cfg(feature = "native")]
    pub(crate) play_changes: play_changes::PlayChanges,
    /// The Index over the tags tree (`app::graph`).
    pub graph: graph::GraphState,
    pub(crate) objects: graph::objects::Cache,
    /// The frame: the chain of hops (`app::frame`).
    pub frame: Box<frame::Frame>,
    /// Here's share per kind of bench (`app::bench_share`).
    pub bench_share: bench_share::BenchShare,
    /// The patch layer's reads of the tree (`app::patch_store`).
    pub patch_state: patch_store::PatchState,
    /// The package set the window reads each frame, read once per change
    /// (`app::package_set`).
    pub(crate) package_sets: package_set::Cache,
    /// What Play takes along (`app::play_package`).
    pub(crate) play_package: play_package::PlayPackage,
    /// `edit_target` as last read, and when (`edit_target.rs`).
    pub(crate) edit_target_seen: working_package::Seen,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub(crate) fn campaign_evolved_scan(&self) -> Option<&campaign_evolved_scan::Scan> { self.campaign_evolved_scan.as_ref() }
    pub fn new() -> Self {
        ::campaign_evolved_import::register();
        crate::director::obs::register_lab_relay();
        let codex: std::sync::Arc<crate::codex_link::CodexLink> = Default::default();
        let imagegen = crate::imagegen::ImageGen::with_source(crate::imagegen::source_with(|| {
            std::sync::Arc::new(crate::codex_link::Linked(std::sync::Arc::clone(&codex)))
        }));
        let mut app = Self {
            campaign_evolved_scan: None,
            campaign_evolved_scan_request: None,
            codex,
            imagegen,
            new_asset: Default::default(),
            asset_model_ai: Default::default(),
            lightmaps_view: Default::default(),
            env_tab: Default::default(),
            sky_library: Default::default(),
            sky_list: Default::default(),
            water_of: kept::Kept::named(water_of::FILE),
            looks: Default::default(),
            weather: Default::default(),
            mood: Default::default(),
            my_skies: Default::default(),
            sky_scene: Default::default(),
            sky_screen: Default::default(),
            sky_shelf: Default::default(),
            dialogs: Default::default(),
            window_menus: Default::default(),
            window_capture: Default::default(),
            source: None,
            maps: Vec::new(),
            h2_map_groups: HashMap::new(),
            loaded: None,
            saved_path: None,
            tool: ToolKind::Scenario,
            problems: Default::default(),
            checking: None,
            jobs: Default::default(),
            content: Default::default(),
            light_bake: Default::default(),
            lighting_tool: Default::default(),
            mesh_ask: None,
            string_ids_asked: None,
            imports: Default::default(),
            extract: Default::default(),
            playtest: Default::default(),
            play_check: Default::default(),
            playtest_ask: Default::default(),
            readiness: Default::default(),
            map_review: Default::default(),
            sim: Default::default(),
            training: Default::default(),
            apart: Default::default(),
            preview: Default::default(),
            bench_stage: Default::default(),
            board: Default::default(),
            shapes: Default::default(),
            menus: Default::default(),
            package_huds: Default::default(),
            fly_speed: crate::camera::DEFAULT_SPEED,
            camera_fov: crate::camera::DEFAULT_FOV,
            agent_socket: None,
            chat_socket: None,
            director_socket: None,
            assistant: Default::default(),
            agent_edits: Default::default(),
            together: Default::default(),
            assistants: Default::default(),
            #[cfg(feature = "native")]
            spark: Default::default(),
            compared: Default::default(),
            session: {
                let mut session = Box::<Session>::default();
                session.keep_picker_geometry = true;
                session
            },
            loads: Default::default(),
            reads: Default::default(),
            saves: Default::default(),
            open_map_mark: Default::default(),
            open_map_trees: Default::default(),
            pending: None,
            pending_level: None,
            data_root: None,
            bot_nav: Default::default(),
            light_probe: Default::default(),
            ground: Default::default(),
            hoppers: HopperSession::new(),
            playlist_table: Default::default(),
            playlist_live: Default::default(),
            hopper_selected: 0,
            hopper_preset: None,
            log: Log::default(),
            quit: false,
            update: Default::default(),
            device_build: Default::default(),
            devices: Default::default(),
            play_bar: Default::default(),
            rebuild: Default::default(),
            filter: String::new(),
            edits: EditState::default(),
            packages: Vec::new(),
            opened_package: None,
            source_assets: Vec::new(),
            browse: assets::Browse::default(),
            fields_only: Default::default(),
            forge_variants: Default::default(),
            live_account: Default::default(),
            forge_mode: Default::default(),
            mappack: None,
            pack: Vec::new(),
            pack_notes: Vec::new(),
            h2_cards: Default::default(),
            h1_cards: Default::default(),
            pack_cards: Default::default(),
            halo2_fallback: None,
            source_outcome: None,
            pkg_cards: Default::default(),
            h1: None,
            h1_maps: Vec::new(),
            h1_map_groups: HashMap::new(),
            h1_view: None,
            h1_loaded: None,
            campaign_evolved_view: None,
            campaign_evolved_loaded: None,
            store_loaded: None,
            store_card: None,
            compare: None,
            layers: Layers::default(),
            tool_options: Default::default(),
            place_tools: Default::default(),
            fog: Default::default(),
            place_bring: Default::default(),
            palettes: Default::default(),
            notices: Default::default(),
            piece_models: Default::default(),
            other_games: Default::default(),
            building: Default::default(),
            structure_shelf: Default::default(),
            upscale: crate::upscale::Upscale::at(content::store::default_data_root()),
            standing: Default::default(),
            #[cfg(feature = "native")]
            whole_levels: Default::default(),
            #[cfg(feature = "native")]
            join: Default::default(),
            map_picture: Default::default(),
            object_thumbnails: Default::default(),
            water: Default::default(),
            terrain: Default::default(),
            path_tool: Default::default(),
            world: Default::default(),
            level_file: Default::default(),
            lighting: Default::default(),
            level_gaps: Vec::new(),
            highlighted: BTreeSet::new(),
            outlined: None,
            overlay_rev: 0,
            new_map: None,
            new_map_error: None,
            new_map_written: None,
            sharing: Default::default(),
            xbox: Default::default(),
            structure_read: 0.0,
            game_maps_stale: false,
            ui_screens: Default::default(),
            hud: Default::default(),
            sandbox_design: Default::default(),
            scripts: Box::default(),
            game_says: Default::default(),
            cinematic_drafts: cinematic_drafts::Drafts::default(),
            font_edit: font_edit::FontEdit::default(),
            controls: controls::Desk::default(),
            films: films::Films::default(),
            changes_page: changes_view::ChangesPage::default(),
            map_text: map_text::MapText::default(),
            string_drafts: string_drafts::StringDrafts::default(),
            tag_run: None,
            effect_clip: None,
            effect_made: None,
            shader_graphs: shader_edit::ShaderGraphs::default(),
            picture_maker_row: Default::default(),
            mixes: mixes::Mixes::default(),
            asset_docs: asset_docs::AssetDocs::default(),
            faces: Default::default(),
            lips: lips::Bench::default(),
            mocap: Box::default(),
            #[cfg(feature = "native")]
            film: Box::default(),
            art_reads: art_reads::ArtReads::default(),
            object_lights: object_lights::ObjectLights::default(),
            object_clock: object_clock::Clock::default(),
            preview_light: Default::default(),
            preview_auto_brightness: object_light::DEFAULT_BRIGHTNESS,
            object_pictures: object_picture::Pictures::default(),
            page_gpu: None,
            cinematics: Box::default(),
            encounters: EncountersTool::default(),
            limits: Default::default(),
            globals: Default::default(),
            creatures: CreaturesTool::default(),
            events: EventsTool::default(),
            game_setup: Default::default(),
            // Studio's game starts under the game's own lighting
            // (`Engine::lighting` is `None` until one is chosen); an
            // Environment change that needs Dynamic (the live sun) chooses it.
            pairing: Default::default(),
            physics_lab: Default::default(),
            profiler: Default::default(),
            vr_desk: Default::default(),
            game_window: Default::default(),
            tags: TagDoc::default(),
            disc: Default::default(),
            disc_index: Default::default(),
            favourites: Default::default(),
            world_show: Default::default(),
            live: Default::default(),
            modeling: Default::default(),
            areas: Default::default(),
            bsp_cache: Default::default(),
            bsp: Default::default(),
            surgery: Default::default(),
            inspect_cache: Default::default(),
            structure_cache: Default::default(),
            blockout: Default::default(),
            plan: Default::default(),
            concepts: Default::default(),
            look: Default::default(),
            textures: Default::default(),
            pixels: Default::default(),
            picture_material: Default::default(),
            bitmap_preview: Default::default(),
            recolours: Default::default(),
            ai: Default::default(),
            director: Default::default(),
            expedition: Default::default(),
            incursion: Default::default(),
            incursion_door: None,
            no_window: false,
            reviews: Default::default(),
            maker: Default::default(),
            reference: Default::default(),
            tag_fields: Default::default(),
            colours: Default::default(),
            tag_views: Default::default(),
            tag_homes: Default::default(),
            tag_browse: None,
            browse_kept: Vec::new(),
            interact: Default::default(),
            nav: NavHistory::default(),
            doc_trail: Default::default(),
            recent_levels: Default::default(),
            work: Default::default(),
            games: Default::default(),
            recent_nested: false,
            last_tag_export: None,
            last_tag_import: None,
            audition: Default::default(),
            anim: Default::default(),
            pose: pose::PoseStudio::for_previews(),
            model_view: Default::default(),
            announcer: Default::default(),
            voices: Default::default(),
            package_document: Default::default(),
            package_share: Default::default(),
            history: Default::default(),
            past: Default::default(),
            rules: Default::default(),
            rules_view: Default::default(),
            shader_overrides: Default::default(),
            tabs: shell::Tabs::starting(),
            command_panel: None,
            workspace: Default::default(),
            getting_ready: Default::default(),
            ready_work: Default::default(),
            #[cfg(feature = "native")]
            play_changes: Default::default(),
            graph: Default::default(),
            objects: Default::default(),
            frame: Default::default(),
            bench_share: Default::default(),
            patch_state: Default::default(),
            package_sets: Default::default(),
            play_package: Default::default(),
            edit_target_seen: Default::default(),
        };
        app.session.share_steps(app.tags.step_clock());
        app.world_show.apply(&mut app.layers);
        app
    }

    /// Packages are saved to and listed from `<root>/maps`, and variants
    /// to and from the save storage under it.
    pub fn set_data_root(&mut self, root: PathBuf) {
        self.upscale = crate::upscale::Upscale::at(root.clone());
        self.favourites = favourites::Favourites::at(root.clone());
        self.assistants = assistants::Assistants::at(&root);
        #[cfg(feature = "native")]
        {
            self.spark = Box::new(spark::Spark::at(&root));
        }
        self.palettes = palettes::Palettes::at(&root);
        self.ready_work = ready_work::ReadyWork::at(&root);
        self.work = work::Work::at(&root);
        self.games = games::Games::at(&root);
        self.notices = notices::Notices::at(&root);
        self.content.names = level_names::LevelNames::at(&root);
        self.world_show = world_show::WorldShow::at(root.clone());
        self.world_show.apply(&mut self.layers);
        self.map_text = map_text::MapText::default();
        self.session.set_data_root(root.clone());
        self.hoppers.set_data_root(root.clone());
        self.data_root = Some(root);
        self.imports_forget();
        self.refresh_packages();
    }

    /// The placements `tag.uses highlight` outlines in the viewport; an
    /// empty list clears them. A new selection clears them too.
    pub fn set_highlighted_uses(&mut self, placements: Vec<(BlockKind, usize)>) {
        self.outlined = None;
        let next: BTreeSet<_> = placements.into_iter().collect();
        if next != self.highlighted {
            self.highlighted = next;
            self.overlay_rev += 1;
        }
    }

    /// The runtime data root: `--data`, else the default one.
    pub fn data_root(&self) -> PathBuf {
        self.data_root
            .clone()
            .unwrap_or_else(content::store::default_data_root)
    }

    pub fn source(&self) -> Option<&MapSource> {
        self.source.as_ref()
    }
    /// The maps of the opened source, in its order.
    pub fn maps(&self) -> &[String] {
        &self.maps
    }
    /// The open Map Pack, if any: its maps are their own group in the Maps
    /// list and open and save like the disc's.
    pub fn mappack(&self) -> Option<&MapPack> {
        self.mappack.as_ref()
    }
    /// The Map Pack's maps, sorted; empty with none open.
    pub fn mappack_maps(&self) -> Vec<String> {
        self.mappack.as_ref().map(MapPack::map_names).unwrap_or_default()
    }
    /// Whether `name` is a Map Pack map, from the open map pack disc or
    /// the installed copy (and not one of the source's own).
    pub fn is_mappack_map(&self, name: &str) -> bool {
        (self.mappack.as_ref().is_some_and(|p| p.has(name))
            || self.pack.iter().any(|m| m.map.eq_ignore_ascii_case(name)))
            && !self.maps.iter().any(|m| m.eq_ignore_ascii_case(name))
    }
    /// The map open in the scenario tool.
    pub fn loaded_map(&self) -> Option<&str> {
        self.loaded.as_deref()
    }
    /// Name the loaded map without reading one, for tests of the calls
    /// keyed on it.
    #[cfg(test)]
    pub(crate) fn set_loaded_map(&mut self, map: &str) {
        self.loaded = Some(map.to_owned());
    }
    pub fn saved_path(&self) -> Option<&Path> {
        self.saved_path.as_deref()
    }
    /// Decide from the open document's origin, without touching the filesystem.
    pub fn save_target(&self) -> SaveTarget {
        let Some(_map) = self.session.map_name() else {
            return SaveTarget::Nothing;
        };
        if let Some(path) = &self.saved_path {
            SaveTarget::File(path.clone())
        } else if let Some(dir) = self.session.package_dir() {
            SaveTarget::Package(self.session.maps_dir().join(dir))
        } else {
            SaveTarget::EditTarget(self.patch_package(None))
        }
    }

    /// Any tool has unsaved edits.
    pub fn is_dirty(&self) -> bool {
        !self.dirty_names().is_empty()
    }
    /// The open level holds edits it was not saved with.
    pub(crate) fn level_edited(&self) -> bool {
        self.session.is_dirty() || self.paths_unsaved() || self.mouths_unsaved(None) || self.own_shapes_unsaved()
    }

    /// `tool` has unsaved edits.
    pub fn tool_dirty(&self, tool: ToolKind) -> bool {
        match tool {
            ToolKind::Scenario => self.forge_base_dirty(),
            ToolKind::Playlists => self.hoppers.is_dirty(),
            ToolKind::Hud => self.hud.is_dirty(),
            // Our screens' edits are files of the checkout; a retail
            // screen's are the map's, as the tag editor's are.
            ToolKind::UiScreens => self.ui_screens.edit.dirty(),
            // The tag editor's edits of the open map are the map's: the
            // scenario session saves them and its dirty mark counts them.
            // A browsed map's are the Tags tool's own until Save files them.
            ToolKind::Tags => !self.browse_unsaved().is_empty(),
            ToolKind::Scripts | ToolKind::Package => false,
            // Bitmap edits reach the map's save when it runs
            // (`push_bitmap_changes`): unsaved until then, and while the
            // map holds changes it has not written.
            ToolKind::Textures => self.textures.is_unsaved(self.session.is_dirty()),
        }
    }
    /// The action waiting on the unsaved-changes prompt, if any.
    pub fn pending(&self) -> Option<&Action> {
        self.pending.as_ref().map(|(a, _)| a)
    }
    /// The tool whose edits the waiting action would drop.
    pub fn pending_tool(&self) -> Option<ToolKind> {
        match &self.pending {
            Some((_, Unsaved::Tool(tool))) => Some(*tool),
            _ => None,
        }
    }

    /// Drafts can outlive their tabs. Ask about all of them, including
    /// documents outside the current map or the selected editor: the
    /// unsaved-edits list's draft rows, the map layouts and the cutscene
    /// drafts, by name.
    fn unsaved_drafts(&self) -> Vec<String> {
        let rows = self.draft_rows().into_iter().chain(self.map_mode_rows(None)).chain(self.cinematic_draft_rows());
        rows.map(|row| row.label(self)).collect()
    }
    /// The agent API socket the status bar names in a tooltip.
    pub fn agent_socket(&self) -> Option<&std::path::Path> {
        self.agent_socket.as_deref()
    }
    pub fn set_agent_socket(&mut self, socket: Option<PathBuf>) {
        self.agent_socket = socket;
    }
    pub fn set_chat_socket(&mut self, socket: Option<PathBuf>) {
        self.chat_socket = socket;
    }
    pub fn set_director_socket(&mut self, socket: Option<PathBuf>) {
        self.director_socket = socket;
    }
    /// The socket the Director's session is given, when Studio listens.
    pub fn director_socket(&self) -> Option<&std::path::Path> {
        self.director_socket.as_deref()
    }
    pub fn fly_speed(&self) -> f32 {
        self.fly_speed
    }

    pub(crate) fn set_fly_speed(&mut self, speed: f32) {
        if speed.is_finite() {
            self.fly_speed = speed.clamp(crate::camera::MIN_SPEED, crate::camera::MAX_SPEED);
        }
    }

    /// The World camera's lens: horizontal degrees across 4:3, the measure
    /// `render.view` takes ([`crate::camera::DEFAULT_FOV`]).
    pub fn camera_fov(&self) -> f32 {
        self.camera_fov
    }

    /// Sets the World camera's lens and puts it on the camera at once.
    pub(crate) fn set_camera_fov(&mut self, fov: f32) {
        if fov.is_finite() {
            self.camera_fov = fov.clamp(crate::camera::MIN_FOV, crate::camera::MAX_FOV);
            self.apply_camera_lens();
        }
    }

    /// Puts the lens setting on the World camera (once a frame, so a pose
    /// an agent or a framing gave keeps the editor's lens).
    pub(crate) fn apply_camera_lens(&mut self) {
        // The flight out of the Spartan's head blends its own lens.
        if self.pairing.flight.is_some() {
            return;
        }
        let fov = self.camera_fov;
        crate::camera::apply_lens(self.session.camera_mut(), fov);
    }

    /// A failed checkpoint or executable preflight leaves the window open.
    pub fn cancel_window_exit(&mut self) {
        self.quit = false;
        self.update.cancel_relaunch();
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }
    pub fn log(&self) -> &[LogLine] {
        self.log.lines()
    }
    /// The latest log line the status bar shows (a quiet line is only in
    /// the Log).
    pub fn status(&self) -> Option<&Status> {
        self.log.status()
    }

    /// What the status bar shows: [`Self::status`] while it is the current
    /// document's state, never an old result. A line logged with another
    /// tab in front (an open that failed before this one) is left to the
    /// Console, as is an information line older than [`STATUS_INFO_SECS`].
    pub fn status_bar(&self) -> Option<&Status> {
        self.log.status_for(self.tabs.front())
    }

    /// The window title: the front tab's name as the strip shows it, then
    /// the product (`brand::title`).
    pub fn title(&self) -> String {
        crate::brand::title(self.front_tab_name().as_deref())
    }

    /// The log to write to, its lines marked with the tab in front.
    fn log_mut(&mut self) -> &mut Log {
        self.log.front = self.tabs.front();
        &mut self.log
    }
    pub fn info(&mut self, msg: impl Into<String>) {
        self.log_mut().info(msg);
    }
    /// A report for the Log alone: the status bar keeps what it showed.
    pub fn log_only(&mut self, msg: impl Into<String>) {
        self.log_mut().log_only(msg);
    }
    /// A `Debug` line: in the Log only when its filter shows Debug.
    pub fn log_debug(&mut self, msg: impl Into<String>) {
        self.log_mut().log_debug(msg);
    }
    /// An error line ([`Log::error`]): the same text twice in a row is one
    /// line, and [`Self::perform`] still sees the refusal.
    pub fn error(&mut self, msg: impl Into<String>) {
        self.log_mut().error(msg);
    }

    /// The newest error the footer shows: until it is opened in the Console
    /// or dismissed ([`Self::error_seen`]), and no longer than
    /// [`STATUS_ERROR_SECS`].
    pub fn unseen_error(&self) -> Option<&str> {
        self.log.unseen_error()
    }

    /// The footer's error was opened or dismissed: it leaves the footer
    /// and stays in the Console.
    pub fn error_seen(&mut self) {
        self.log.error_seen();
    }
    /// An error line that reports and does not refuse: the action it came
    /// from was done, and the line says what of it is not kept (a tag
    /// change no package line can say). The window shows it as an error;
    /// [`Self::perform`] answers the action as done.
    pub fn notice(&mut self, msg: impl Into<String>) {
        self.log_mut().notice(msg);
    }
    /// A [`Self::notice`] of the open level, which says nothing of the other
    /// pages: their footer leaves it out.
    pub(crate) fn level_notice(&mut self, msg: impl Into<String>) {
        self.log_mut().level_notice(msg);
    }
    /// What the footer of the page in front shows of [`Self::unseen_error`]:
    /// one of the open level only on the level and its own pages.
    pub(crate) fn footer_error(&self) -> Option<&str> {
        let away = match self.front_page() {
            shell::Page::Link(_) => true,
            shell::Page::Doc(doc) => doc != Doc::Map,
            _ => false,
        };
        self.unseen_error().filter(|_| !(away && self.log.unseen_is_of_level()))
    }
    /// Logs an error; the caller logs success its own way.
    fn ok_or_log<T>(&mut self, r: scenario_edit::Result<T>) -> Option<T> {
        r.map_err(|e| self.error(e.to_string())).ok()
    }
    /// Logs the session's status line on success, the error otherwise.
    fn session_result<T>(&mut self, r: scenario_edit::Result<T>) -> Option<T> {
        match r {
            Ok(v) => {
                let msg = self.session.status().to_owned();
                self.info(msg);
                Some(v)
            }
            Err(e) => {
                self.error(e.to_string());
                None
            }
        }
    }

    /// Run an action. One that would drop unsaved edits is held instead,
    /// and [`Self::pending`] asks the user ([`Self::resolve`]).
    pub fn dispatch(&mut self, action: Action) {
        // A test that listens keeps what the hand sent (docs/apps/studio/ui-hits.md).
        #[cfg(all(test, feature = "native"))]
        if heard::takes(&action) {
            return;
        }
        // The Playlists page is a Live admin's: the Live menu shows its
        // row to an admin alone, and a page route asks again.
        let playlists = matches!(&action, Action::OpenPage(key) if key == "playlists")
            || matches!(&action, Action::Show(Surface::Playlists));
        if playlists && let Some(why) = self.playlists_refusal() {
            self.error(why);
            return;
        }
        // It asks, or goes on, once the save in flight is in.
        if self.waits_for_save(&action) {
            return self.hold_for_save(action);
        }
        // Every edit an exit or a map change drops, in one list.
        if let Some(list) = self.pending_list_for(&action) {
            self.ask_unsaved(action, Unsaved::List(list));
            return;
        }
        if let Some(tool) = action.discards(self) {
            self.ask_unsaved(action, Unsaved::Tool(tool));
            return;
        }
        self.run(action);
    }

    /// Answer the unsaved-changes prompt. With the edits saved or
    /// discarded the action runs, or asks again about the next tool with
    /// unsaved edits (quitting).
    pub fn resolve(&mut self, answer: Answer) {
        let Some((action, owner)) = self.pending.take() else {
            return;
        };
        if matches!(&answer, Answer::Cancel) {
            self.discard_prepared_source(&action);
        }
        let tool = match owner {
            Unsaved::Tool(tool) => tool,
            Unsaved::List(list) => return self.resolve_list(action, list, answer),
        };
        match answer {
            Answer::Cancel => return,
            Answer::Discard => self.close_tool(tool),
            Answer::Save => match tool {
                ToolKind::Scenario => self.run(Action::Save),
                ToolKind::Playlists => self.run(Action::SaveHopper),
                ToolKind::Hud => self.error("save the HUD edits with Save as..."),
                ToolKind::UiScreens => {
                    if let Err(e) = self.ui_save_ours() {
                        self.error(e);
                    }
                }
                ToolKind::Textures => self.run(Action::Save),
                ToolKind::Tags | ToolKind::Scripts | ToolKind::Package => {}
            },
            Answer::SaveAs(path) => match tool {
                ToolKind::Scenario => self.run(Action::ExportMap(path)),
                ToolKind::Playlists => self.run(Action::SaveHopperAs(path)),
                ToolKind::Hud => self.run(Action::HudSaveAs(path)),
                ToolKind::Textures => self.run(Action::SaveMapAs(path)),
                ToolKind::UiScreens | ToolKind::Tags | ToolKind::Scripts | ToolKind::Package => {}
            },
        }
        if self.saves.busy() {
            // Written on its worker: the action goes on once it is, or
            // asks again when the save failed.
            self.hold_for_save(action);
        } else if self.tool_dirty(tool) {
            // The save failed (the log says why): ask again.
            self.ask_unsaved(action, Unsaved::Tool(tool));
        } else {
            self.dispatch(action);
        }
    }

    /// Drop a tool's open document and its edits.
    pub(crate) fn close_tool(&mut self, tool: ToolKind) {
        match tool {
            ToolKind::Scenario => {
                self.drop_level_draft();
                // The mode is of the open level. The variant stays open when
                // it holds edits, and shows again over the level's next open.
                if self.forge_mode_on() && let Err(why) = self.forge_mode_set(false) {
                    self.error(why);
                }
                self.level_left(None);
                self.session.close();
                self.loaded = None;
                self.saved_path = None;
                self.forget_library_state();
                // The same level opened again before a frame is drawn is a new one.
                self.see_level();
            }
            ToolKind::Playlists => self.hoppers.close(),
            ToolKind::Hud => self.hud = Default::default(),
            ToolKind::UiScreens => {
                self.ui_screens.edit.ours.discard();
                self.ui_screens.edit.drop_text();
                self.ui_screens.redraw_edits();
            }
            ToolKind::Textures => {
                self.textures.discard_edits();
                // The map no longer holds what they would have written.
                self.push_bitmap_changes();
            }
            // The browsed maps' drafts: the open map's are its session's.
            ToolKind::Tags => self.discard_browsed(),
            ToolKind::Scripts | ToolKind::Package => {}
        }
    }

    /// Run one action, then give the tabs what it opened or closed.
    fn run(&mut self, action: Action) {
        let Some(action) = self.forge_mode_gate(action) else {
            return;
        };
        // Any action may write a package, and what one shows may have been
        // written elsewhere (`app::package_set`).
        self.packages_acted();
        let docked = matches!(action, Action::InLevelPanel(_));
        // An action that needs the level it opens runs again once that
        // level lands, when it loads in the background ([`loading`]).
        let again = match &action {
            Action::OpenAsset { .. } | Action::OpenFields { .. } | Action::TryTag { .. } => Some(action.clone()),
            Action::OpenWork { id, landed: false } => Some(Action::OpenWork { id: id.clone(), landed: true }),
            Action::TryIt { id, landed: false } => Some(Action::TryIt { id: id.clone(), landed: true }),
            _ => None,
        };
        let started = self.loads.generation();
        let open_before: Vec<Doc> = self.tabs().iter().map(|t| t.doc).collect();
        match action {
            Action::InLevelPanel(inner) => self.run_action(*inner),
            action => self.run_action(action),
        }
        if let Some(again) = again {
            self.loads.then_after(started, again);
        }
        self.packages_acted();
        self.sync_tool_tabs(!docked);
        // A level that opened at once has landed: with its events.
        if self.loads.generation() != started && !self.loads.busy() {
            self.open_saved_events();
        }
        // A tool's document the action opened and brought to the front is
        // a page of the strip like any other: Home and the Tags home give
        // way to it rather than hide it (docs/apps/studio/frame.md, "Pages
        // and focus"). The map's tab and a tag's are left to their opens.
        if let Some(front) = self.front_doc()
            && frame::sync::off_chain(front)
            && !open_before.contains(&front)
            // The table of strings is of the same workspace as the screen
            // picked there: it stays the page.
            && !(front == Doc::Ui && self.front_page() == shell::Page::Link(shell::LinkPage::Strings))
        {
            self.leave_home();
            // As `sync_bench` does once the frame sees it: a document with
            // no address shows at Here, unless the link in front brought it.
            if !self.frame.chain.current().is_some_and(|link| frame::brought_by(link, front)) {
                self.frame.chain.restore(None);
            }
        }
        self.sync_pages();
        self.sync_tool_pages();
        self.drop_stale_question();
    }

    fn run_action(&mut self, action: Action) {
        if matches!(&action, Action::SelectMap(_) | Action::SelectHalo1Map(_) | Action::OpenMapPack(_) | Action::OpenPackageEntry(_))
            && let Some(source) = self.loads.source.as_mut()
        {
            source.then = Some(source_open::After::Action(action));
            return;
        }
        if matches!(&action, Action::OpenSource(_) | Action::OpenContent { .. } | Action::SelectEvolvedMap { .. } | Action::SelectMap(_) | Action::SelectHalo1Map(_) | Action::OpenStoreLevel { .. } | Action::OpenMapPack(_)) { if let Some(scan) = self.campaign_evolved_scan.take() { scan.cancel(); } }
        if matches!(&action,
            Action::SelectMap(_) | Action::SelectHalo1Map(_) | Action::SelectEvolvedMap { .. } | Action::OpenMapPack(_) | Action::OpenContent { .. }
            | Action::OpenStoreLevel { .. } | Action::OpenPackageEntry(_) | Action::OpenAsset { .. } | Action::OpenFields { .. } | Action::TryTag { .. }
            | Action::SetTool(_) | Action::Show(_) | Action::OpenDoc(_)
            | Action::OpenText | Action::OpenFonts | Action::OpenForge | Action::OpenFilms | Action::OpenClips | Action::OpenFilm(_) | Action::OpenShot(_) | Action::OpenEngineVr | Action::OpenPage(_) | Action::Go(_) | Action::OpenCinematicDrafts { .. }
        ) && !matches!(&action, Action::OpenPage(key) if key == "tags") {
            self.leave_home();
        }
        match action {
            Action::OpenSource(path) => self.open_source(&path),
            Action::OpenStoreLevel { game, map } => self.open_store_level(game, &map),
            Action::OpenContent { kind, path, map } => {
                self.remember_level(tags_side::Opened::of(&level_catalog::OpenWith::Content {
                    kind,
                    path: path.clone(),
                    map: map.clone(),
                }));
                self.recent_nested = true;
                self.open_content(kind, &path, &map);
                self.recent_nested = false;
            }
            Action::InstallContent(id) => {
                if let Err(e) = self.content_install(&id) {
                    self.error(format!("install: {e}"));
                }
            }
            // Re-picking the open map keeps it (and its edits).
            Action::SelectMap(name)
                if self.loaded.as_deref() == Some(name.as_str())
                    && self.opened_package.is_none() => {}
            Action::SelectMap(name) => {
                if !tag_browse::opens_as_tags(&name) {
                    self.remember_level(tags_side::Opened::Select(name.clone()));
                }
                self.select_map(&name)
            }
            Action::OpenOwnShape => {
                if self.laid_geometry().is_some()
                    && let Some(name) = self.loaded.clone()
                {
                    self.select_map_with(&name, false);
                }
            }
            Action::Save => {
                self.push_bitmap_changes();
                // A browsed map's edits save with the open map's, to the
                // edit target: with no map open, or none edited, they are
                // all Save writes.
                let browsed = !self.browse_unsaved().is_empty();
                if browsed {
                    match self.save_browsed() {
                        Ok(said) => self.info(said),
                        Err(e) => self.error(e),
                    }
                }
                // The mouths given to its lines go to the package: with
                // nothing else changed they are all there is to save.
                let given = match self.mouths_keep() {
                    Ok((0, _)) => false,
                    Ok((n, package)) => {
                        self.info(format!("saved the mouth of {} in {package}", frame::plural(n, "line", "lines")));
                        true
                    }
                    Err(why) => {
                        self.error(format!("not every line's mouth was saved: {why}"));
                        true
                    }
                };
                if !(browsed || given) || self.session.is_dirty() || self.paths_unsaved() || self.own_shapes_unsaved() {
                    self.save_map();
                }
                // The words of its lines are no part of the map.
                match self.lips_keep() {
                    Ok(0) => {}
                    Ok(n) => self.info(format!("saved the words of {}", frame::plural(n, "line", "lines"))),
                    Err(why) => self.error(format!("the words of the lines were not saved: {why}")),
                }
            }
            Action::SaveMapAs(path) => {
                self.push_bitmap_changes();
                self.save_map_as(path);
            }
            Action::ExportMap(path) => self.export_map(&path),
            Action::SaveHopper if self.edits.uses_target() => {
                if !self.playlist_save_asks(&action) {
                    self.save_to_target(action);
                }
            }
            Action::SaveRules | Action::SaveAnimation { .. } | Action::SaveVoiceLines(_)
            | Action::KeepNewLine { .. } => self.save_to_target(action),
            Action::SaveVrGrip(doc) => self.save_vr_grip(doc),
            Action::SavePicture(doc) => self.save_own_picture(doc),
            Action::ChooseEditTarget(choice) => self.choose_edit_target(choice),
            Action::PickEditTarget => self.edits.open_picker(),
            Action::OpenPackageEntry(key) => self.open_package_entry(&key),
            Action::OpenMapPack(key) => self.open_pack_map(&key),
            Action::SelectHalo1Map(name) => {
                self.remember_level(tags_side::Opened::Halo1(name.clone()));
                self.select_halo1_map(&name)
            }
            Action::SelectEvolvedMap { path, map } => {
                if !map.is_empty() {
                    self.remember_level(tags_side::Opened::Evolved { path: path.display().to_string(), map: map.clone() });
                }
                self.select_campaign_evolved_map(&path, &map)
            }
            Action::SetOverlay(on) => self.layers.set(LayerId::Halo1, on),
            Action::SetLayers(layers) => {
                if let Err(e) = self.world_show.keep(&layers) {
                    self.error(format!("What the World shows could not be remembered: {e}"));
                }
                self.layers = layers;
            }
            Action::BlockoutGrid(grid) => self.blockout_set_grid(grid),
            Action::SetLighting(lighting) => self.lighting = lighting,
            Action::OpenLightmaps => {
                if let Err(why) = self.show_lightmaps() {
                    self.error(why);
                }
            }
            Action::LevelColours => {
                if let Err(why) = self.colours_many(crate::ui::kit::colour::swatches::Source::Level) {
                    self.error(why);
                }
            }
            Action::LevelPicture => {
                if let Err(why) = self.show_picture(true).and_then(|()| self.open_world()) {
                    self.info(why);
                }
            }
            Action::OpenSky => {
                if self.level_tab().is_some() {
                    let _ = self.env_tab_show("sky");
                } else {
                    self.error("Open a level first: its sky is its own".to_owned());
                }
            }
            Action::PlaceWater => {
                match self.desk_mut().water_set_tool(true) {
                    // The water is drawn in the game's picture: bring the
                    // World forward, not only the tool.
                    Ok(()) => {
                        if let Some(world) = crate::app::commands::panels::PANELS.iter().find(|p| p.id == "viewport") {
                            world.open(self);
                        }
                    }
                    Err(why) => self.error(why),
                }
            }
            Action::PathTool(on) => match self.desk_mut().path_set_tool(on) {
                Ok(()) if on => {
                    if let Some(world) = crate::app::commands::panels::PANELS.iter().find(|p| p.id == "viewport") {
                        world.open(self);
                    }
                }
                Ok(()) => {}
                Err(why) => self.error(why),
            },
            Action::TakeTool(tool) => {
                let shown = if self.front_page() == shell::Page::World { Ok(()) } else { self.open_page("world") };
                if let Err(why) = shown.and_then(|()| self.take_world_tool(tool)) {
                    self.error(why);
                }
            }
            Action::HandOverController => self.pairing.hands.hand_over(),
            Action::TakeOver(unit) => {
                // Its picture is the World's, or the Game window's.
                let shown = if self.front_page() == shell::Page::World || self.game_window.popped() { Ok(()) } else { self.open_page("world") };
                if let Err(why) = shown.and_then(|()| crate::play::possession::take_over(self, unit)) {
                    self.error(why);
                }
            }
            Action::GetIn(entry) => {
                if let Err(why) = crate::play::possession::get_in(self, entry) {
                    self.error(why);
                }
            }
            Action::GiveBack => {
                if let Err(why) = crate::play::possession::request(self, crate::play::possession::Op::Release) {
                    self.error(why);
                }
            }
            Action::RebuildGame => {
                let done = if self.rebuild.busy() { self.rebuild.cancel() } else { self.start_rebuild(rebuild::Part::Game, None, false, true) };
                if let Err(why) = done {
                    self.error(format!("Rebuild: {why}"));
                }
            }
            // Render is the running game's picture, Edit Studio's own: the
            // switch is instant, the game stays booted.
            Action::NewMap { title, kind, template, replace, bring, modes, saves_to } => {
                self.dialogs.land = true;
                let built = starter_map::Template::named(template).map_err(|why| why.to_string())
                    .and_then(|mut selected| {
                        if kind == starter_map::Kind::Multiplayer && let Some(modes) = modes {
                            selected.multiplayer.modes = modes;
                        }
                        let from = if bring { new_map::StartFrom::Source } else { new_map::StartFrom::Starter };
                        self.start_new_map_from(&title, kind, replace, selected, from)
                    });
                if let Err(e) = built {
                    self.dialogs.land = false;
                    self.error(format!("New map: {e}"));
                    self.new_map_error = Some(e);
                } else if let Some(build) = &mut self.new_map {
                    build.saves_to = saves_to;
                }
            }
            Action::OpenPackage(dir) => {
                let r = self.session.open_package(&dir);
                if self.session_result(r).is_some() {
                    self.saved_path = None;
                    self.forget_to_come();
                    self.opened_package = Some(dir);
                }
            }
            // One owner answers the menu, the key and the API
            // (`app::edit_owner`).
            Action::Undo => self.edit_run(true),
            Action::Redo => self.edit_run(false),
            Action::Steps { undo, count } => self.edit_run_many(undo, count),
            Action::OpenAsset { asset, map } => self.open_asset(&asset, map.as_deref()),
            Action::OpenWork { id, landed } => self.open_work(&id, landed),
            Action::TryIt { id, landed } => self.try_it(&id, landed),
            Action::Practice(act) => {
                if let Err(why) = self.practice_do(act) {
                    self.error(why);
                }
            }
            Action::OpenFields { asset, map } => self.open_fields(&asset, map.as_deref()),
            Action::TryTag { kind, asset, map } => self.try_tag(kind, &asset, &map),
            Action::CreateAsset(request) => self.create_in_target(request),
            Action::DropFile { file, package } => self.drop_file(file, package),
            Action::Clipboard(action) => self.run_clip(action),
            Action::StringIds(ask) => self.string_ids_asked = Some(ask),
            Action::Drop { payload, target } => self.run_drop(payload, target),
            Action::StepOut => self.step_out(),
            Action::LeaveGeometry => self.leave_geometry(),
            Action::WhereUsed { asset } => self.show_where_used(&asset),
            Action::ShowEdits { asset } => self.show_edits(&asset),
            Action::ClearBrowse => self.clear_browse(),
            Action::Forge(action) => self.run_forge(action),
            Action::Live(action) => self.run_live(action),
            Action::PackageCommand { method, params } => self.package_command(method, params),
            Action::New(what) => self.make_new(what),
            Action::Past(ask) => self.run_past(ask),
            Action::HistoryCommand { method, params } => crate::api::history_command(self, method, params),
            Action::ForkAsset { asset } => self.fork_asset(&asset),
            Action::RevertAsset { asset } => self.revert_asset(&asset),
            Action::RefreshProblems(source) => self.check_problems(source.as_deref()),
            Action::OpenProblem(index) => self.open_problem(index),
            Action::RepairProblem(p) => self.repair_problem(&p),
            Action::FixLeftOutFlags => self.fix_left_out_flags(),
            Action::FixBsps(one) => self.fix_bsps(one),
            Action::RevealPath(path) => self.reveal_path(&path),
            Action::PreviewInGame(doc) => self.preview_in_game(doc),
            Action::OpenDoc(doc) => self.open_tab(doc),
            Action::FocusDoc(doc) => self.focus_tab(doc),
            Action::OpenTagBeside(id) => {
                self.open_tag_beside(id);
            }
            Action::ShowHome => self.show_home(),
            Action::CloseDoc(doc) => self.close_doc(doc),
            Action::UndoDoc(doc) => self.undo_redo_doc(doc, true),
            Action::RedoDoc(doc) => self.undo_redo_doc(doc, false),
            Action::UndoIn(tool) => self.undo_redo(tool, true),
            Action::RedoIn(tool) => self.undo_redo(tool, false),
            Action::StepModel { undo } => {
                if !self.model_step(undo) {
                    self.edit_nothing(undo);
                }
            }
            Action::SetField {
                block,
                index,
                field,
                value,
                merge,
            } => self.set_field(block, index, &field, value, merge),
            Action::EditSelection { field, edit, merge } => {
                if let Err(e) = self.session.edit_selection(&field, edit, merge) {
                    self.error(e.to_string());
                }
            }
            Action::SetArea { index, area, merge } => self.set_area(index, area, merge),
            Action::ConvertHill(index) => self.convert_hill(index),
            Action::SnapToGround { align } => self.snap_to_ground(align),
            Action::FacePoint(point) => self.face_point(point),
            Action::SealEdit => self.session.seal(),
            Action::GestureSet { position, ypr } => self.gesture(|s| s.gesture_set(position, ypr)),
            Action::GestureSlide { ray, grab, offsets, opts } => {
                self.gesture(|s| s.slide_selection(&ray, grab, &offsets, opts));
            }
            Action::GestureScale(scale) => self.gesture(|s| s.gesture_scale(scale)),
            Action::EndGesture => {
                self.session.end_gesture();
                self.take_moved_structure();
            }
            Action::MovePlacement {
                block,
                index,
                position,
                ypr,
            } => self.move_placement(block, index, position, ypr),
            Action::EditPlaylist(edit) => self.edit_playlist(edit),
            Action::Select(entry) => self.pick_entry(entry),
            Action::SelectVolume(index) => self.pick_volume(index),
            Action::SelectSurface(index) => self.pick_surface(index),
            Action::SelectNav(pick) => self.pick_nav(pick),
            Action::SelectStructure(id) => self.pick_structure(id),
            Action::ToggleStructure(id) => self.toggle_structure(id),
            Action::Stand(action) => self.run_stand(action),
            Action::SelectLive { object, tag } => crate::play::select::select_live(self, object, tag),
            Action::VolumeGesture(frame) => self.gesture(|s| s.volume_gesture(&frame)),
            Action::SetVolumeFrame {
                index,
                frame,
                merge,
            } => {
                let r = self.session.edit_volume_frame(index, &frame, merge);
                self.ok_or_log(r);
            }
            Action::AddVolume { frame, kill } => self.add_volume(frame, kill),
            Action::LinkKill(index) => {
                let result = self.session.link_kill(index);
                self.ok_or_log(result);
            }
            Action::LinkBsp(link) => {
                let before = self.nav_location();
                let result = self.session.link_bsp(link);
                if self.ok_or_log(result).is_some() {
                    self.info(format!("Linked BSP {} to {}", link.from, link.to));
                    self.record_placement_selection(before);
                }
            }
            Action::NameObject { block, index, name } => {
                let r = self.session.name_object(block, index, name.as_deref());
                self.ok_or_log(r);
            }
            Action::NameVolume { index, name } => {
                let r = self.session.name_volume(index, name.as_deref());
                self.ok_or_log(r);
            }
            Action::RemoveVolume(kind, i) => self.remove_volume(kind, i),
            Action::ToggleSelect(entry) => self.toggle_entry(entry),
            Action::SelectMany(all) => {
                let before = self.nav_location();
                self.session.select_many(all);
                self.record_placement_selection(before);
            }
            Action::Navigate(action) => {
                if let Err(e) = self.navigate(action) {
                    self.error(e);
                }
            }
            Action::GoTo(selection) => self.go_to(selection),
            Action::PlaceAt(kind, like, at) => self.place_at(kind, like, at),
            Action::PlacePiece(asset, placed) => self.run_piece(asset, placed),
            Action::PlaceLabelAt {
                kind,
                at,
                facing,
                team,
                phase,
            } => self.place_label_at(kind, at, facing, team, phase),
            Action::BuildGround => self.build_ground(),
            Action::Delete => self.delete_picked(),
            Action::Duplicate => self.duplicate_picked(),
            Action::DeleteEntry(kind, i) => self.delete_entry(kind, i),
            Action::DuplicateEntry(kind, i) => self.duplicate_entry(kind, i),
            Action::Add(kind) => {
                let r = self.session.add_entry(kind, None);
                if let Some(n) = self.ok_or_log(r) {
                    self.info(format!("added {} {n}", kind.noun()));
                }
            }
            Action::FrameAll => self.frame_level_camera(),
            Action::FocusSelected => self.frame_selection(),
            Action::SetFlySpeed(speed) => self.set_fly_speed(speed),
            Action::SetCameraFov(fov) => self.set_camera_fov(fov),
            Action::SetAllowGrowth(allow) => {
                self.session.set_allow_growth(allow);
                self.tags.allow_growth = allow;
            }
            Action::SetAllowUnverifiedGeometry(allow) => self.set_allow_unverified_geometry(allow),
            Action::ShaderOverride(a) => self.run_shader_override(a),
            Action::Model(a) => self.run_model(a),
            Action::Area(a) => self.run_area(a),
            Action::Bsp(a) => self.run_bsp(a),
            Action::Bitmap(a) => self.run_bitmap(a),
            Action::Image(a) => self.run_image(a),
            Action::OpenPictureMaker { subject, update } => self.open_picture_maker(subject, update),
            Action::Review(a) => self.run_review(a),
            Action::Concept(a) => self.run_concept(a),
            Action::Look(a) => self.run_look(a),
            Action::OpenCinematicDrafts { create } => self.open_cinematic_drafts(create),
            // The old open actions, translated into the page they open
            // (`App::open_page`) until each caller names the page.
            Action::OpenText => self.open_link_page(shell::LinkPage::Strings),
            Action::OpenFonts => self.open_link_page(shell::LinkPage::Fonts),
            Action::OpenFont(name) => self.font_open(&name),
            Action::SaveFont => self.font_save(),
            #[cfg(feature = "native")]
            Action::SaveShortFilm => self.film_save_pressed(),
            #[cfg(feature = "native")]
            Action::NewShortFilm => self.film_new(),
            // The browser says so on the page itself.
            #[cfg(not(feature = "native"))]
            Action::SaveShortFilm | Action::NewShortFilm => self.open_link_page(shell::LinkPage::ShortFilm),
            Action::SavePose => {
                self.save_pose();
            }
            Action::SaveMocap => self.mocap_save(),
            Action::NewMocap => self.mocap_new(),
            Action::SaveControls => {
                if let Err(why) = self.controls_save() {
                    self.error(why);
                }
            }
            Action::SaveHudDesign => {
                let names = self.sandbox_design.unsaved().join(", ");
                match crate::ui::sandbox::save(self) {
                    Ok(()) => self.info(format!("Saved {names}")),
                    Err(why) => self.error(format!("Could not save {names}: {why}")),
                }
            }
            Action::SaveVr => {
                if let Err(why) = self.save_vr() {
                    self.error(format!("VR did not save: {why}"));
                }
            }
            Action::OpenForge => self.open_forge(),
            Action::LeaveForge => {
                if let Err(e) = self.forge_mode_set(false) {
                    self.error(format!("Forge: {e}"));
                }
            }
            Action::OpenFilms => self.open_films(),
            Action::OpenClips => {
                self.open_films();
                self.films.kind = films::Kind::Clips;
            }
            Action::Row(row) => crate::ui::content_rows::run(self, row),
            Action::OpenFilm(path) => self.open_film(&path),
            Action::OpenShot(path) => self.open_shot(&path),
            Action::PlaceMapTextAt(at) => self.place_map_text(at),
            Action::OpenEngineVr => self.open_link_page(shell::LinkPage::Vr),
            Action::OpenPage(key) => {
                if let Err(why) = self.open_page(&key) {
                    self.error(why);
                }
            }
            Action::Go(dest) => {
                if let Err(why) = self.go(dest) {
                    self.error(why);
                }
            }
            Action::CloseBatch(doc, batch) => {
                let Some(doc) = doc.or_else(|| self.tabs.front()) else { return };
                for d in self.batch_close(doc, batch) {
                    self.close_doc(d);
                }
            }
            Action::ReopenClosed => self.reopen_closed(),
            Action::PinDoc(doc, true) => self.pin_doc(doc),
            Action::PinDoc(doc, false) => self.unpin_doc(doc),
            Action::ClosePage => {
                if let Err(why) = self.close_front_page() {
                    self.info(why);
                }
            }
            Action::SaveStrings => self.save_shown_strings(),
            Action::SaveAllStrings => self.save_strings(),
            Action::SaveAll => {
                let edits = self.pending_edits(pending_edits::Scope::Exit);
                for (_, why) in self.save_pending(&edits) {
                    self.error(why);
                }
            }
            Action::SetTool(tool) => {
                self.set_tool(tool);
                self.follow_tool(tool);
                self.leave_script_for(tool);
            }
            // These editors have a page even before a file is picked.
            // Switching the backing tool alone leaves Home in front.
            Action::Show(
                surface @ (Surface::Playlists | Surface::UiScreens | Surface::Hud),
            ) => {
                if let Err(why) = self.go(shell::Dest::Tool(surface.tool())) {
                    self.error(why);
                }
            }
            Action::Show(surface) => {
                let tool = surface.tool();
                self.set_tool(tool);
                self.follow_tool(tool);
                self.leave_script_for(tool);
            }
            Action::Quit => self.quit = true,
            Action::RestartStudio => {
                self.update.request_relaunch();
                self.quit = true;
            }
            Action::Menus(action) => self.run_menus(action),
            Action::UiPick(pick) => {
                self.sync_ui_disc();
                // The text typed into the field is the screen's it was
                // typed on, made an edit there before another shows; the
                // last refusal was about that screen too.
                if self.ui_screens.pick.as_ref() != Some(&pick) {
                    self.clear_picture_maker_row();
                    self.ui_settle_text();
                    self.ui_screens.edit.last_error = None;
                }
                self.leave_screen(Some(&pick));
                if let Err(e) = self.ui_screens.select(pick) {
                    self.error(format!("{e:#}"));
                }
                self.menus_shown();
                // A retail screen shows the open menu map's edits of its
                // tag, saved ones too.
                if let Some(Pick::Retail { tag, .. }) = self.ui_screens.pick.clone() {
                    self.ui_retail_picked(&tag);
                }
            }
            Action::UiBrowse(at) => {
                self.sync_ui_disc();
                if at.is_some() {
                    self.leave_screen(None);
                    if self.front_doc() != Some(Doc::Ui)
                        && let Err(why) = self.open_page("ui")
                    {
                        self.error(why);
                    }
                }
                self.ui_screens.browse_to(at);
            }
            Action::UiPress(input) => {
                if let Some(line) = self.ui_screens.press(input) {
                    self.info(line);
                }
            }
            Action::UiEdit(a) => {
                if matches!(&a, ui_screens::edit::EditAction::Select(_)) {
                    self.clear_picture_maker_row();
                }
                self.run_ui_edit(a);
            }
            Action::UiExport(dir) => match self.ui_screens.export(&dir) {
                Ok(files) => self.info(format!("wrote {} files to {}", files.len(), dir.display())),
                Err(e) => self.error(format!("{e:#}")),
            },
            Action::HudOpenMap(name) => self.hud_open_map(&name),
            Action::HudOpenPackage(key) => self.hud_open_package(&key),
            a @ (Action::HudPick(_) | Action::HudWith(..) | Action::HudSelect(_) | Action::HudPut(..) | Action::HudPutBack(_) | Action::PackageHud(..) | Action::HudState(_)) => self.run_hud(a),
            Action::HudSet(key, field, v, merge) => self.hud_set(key, &field, v, merge),
            Action::HudMove(key, to, merge) => {
                let mode = self.hud.state.mode;
                self.hud_move(key, mode, to, merge);
            }
            Action::Training(action) => {
                if let Err(why) = self.training_act(*action) {
                    self.error(why);
                }
            }
            Action::Apart(op) => {
                if let Err(why) = self.apart_act(op) {
                    self.error(why);
                }
            }
            Action::HudSaveAs(path) => self.hud_save_as(&path),
            Action::HudWrite(w) if self.hud.follows.is_some() => {
                self.run_tag(TagAction::Write(w));
                self.hud_follow();
            }
            Action::HudWrite(w) => self.hud_write_own(&w),
            Action::HudRefused(why) => self.error(why),
            Action::Tag(a) => self.run_tag(a),
            Action::Structure(c) => self.run_structure(c),
            Action::Own(action) => {
                if let Some(tag) = self.own_action(action) {
                    self.open_tab(Doc::Tag(tag));
                }
            }
            Action::Script(a) => self.run_script(a),
            Action::Cinematic(a) => self.run_cinematic(a),
            Action::Encounter(a) => self.run_encounter(a),
            Action::Creature(a) => self.run_creature(a),
            Action::WaterOf(of) => match self.water_all_is(of) {
                Ok(count) => self.info(self.water_all_said(of, count)),
                Err(why) => self.error(why),
            },
            Action::Sky(a) => {
                if let Err(why) = self.sky_act(&a) {
                    self.error(why);
                }
            }
            Action::Fog(a) => {
                let done = self.fog_act(&a);
                self.fog_said(done);
            }
            Action::Event(a) => self.run_event(a),
            Action::GameSetup(a) => self.run_game_setup(a),
            Action::Material(a) => self.run_material(a),
            Action::Mix(a) => self.run_mix(a),
            Action::Asset(a) => self.run_asset(a),
            Action::Effect(a) => self.run_effect(a),
            Action::InspectorTag(action) => {
                self.sync_tags();
                self.run_map_tag(action);
            }
            Action::BrowseSharedTag(tag) => self.browse_shared_tag(tag),
            Action::BrowseTags(name) => self.browse_tags(name.as_deref()),
            Action::Disc(action) => {
                self.disc.error = None;
                if let Err(why) = self.disc_action(action) {
                    self.disc.error = Some(why.clone());
                    self.error(why);
                }
            }
            Action::TagExport { tags, out, options } => {
                self.last_tag_export = None;
                match self.export_tags(&tags, out.as_deref(), &options) {
                    Ok((path, report)) => {
                        let mut msg = format!(
                            "exported {} to {}",
                            match report.tags.as_slice() {
                                [one] => one.clone(),
                                many => format!("{} tags", many.len()),
                            },
                            path.display()
                        );
                        if report.blobs > 0 {
                            msg += &format!(
                                " with {} resources ({} bytes)",
                                report.blobs, report.blob_bytes
                            );
                        }
                        if !report.left_out.is_empty() {
                            msg += &format!("; left out: {}", report.left_out.join("; "));
                        }
                        self.info(msg);
                        self.last_tag_export = Some((path, report));
                    }
                    Err(e) => self.error(format!("export: {e}")),
                }
            }
            Action::TagImport { path, options } => {
                self.last_tag_import = None;
                match self.import_tags(&path, &options) {
                    Ok(report) => {
                        self.push_tag_patches();
                        let mut msg = format!("imported {}", report.replaced.join(", "));
                        if !report.skipped.is_empty() {
                            msg += &format!("; skipped (not in this scenario): {}", report.skipped.join(", "));
                        }
                        if report.raw_kept > 0 {
                            msg += &format!(
                                "; {} resource pointers kept this scenario's (the bundle's are another map's)",
                                report.raw_kept
                            );
                        }
                        if !report.nulled.is_empty() {
                            msg += &format!(
                                "; references to tags the bundle's map lacked set to none: {}",
                                report.nulled.join(", ")
                            );
                        }
                        self.info(msg);
                        self.last_tag_import = Some(report);
                    }
                    Err(e) => self.error(format!("import: {e}")),
                }
            }
            a => self.run_playlist(a),
        }
    }

    fn undo_redo(&mut self, tool: ToolKind, undo: bool) {
        // The Plan tool's draft keeps its marks' steps (app/plan_marks.rs).
        if tool == ToolKind::Scenario && self.plan_takes_undo() {
            return self.plan_undo_redo(undo);
        }
        // Block-out mode's document keeps its own steps (app/blockout.rs).
        if tool == ToolKind::Scenario && self.blockout.takes_undo() {
            return self.blockout_undo_redo(undo);
        }
        // A target in edit mode, or the whole BSP open, takes the map's undo
        // (docs/tools/mesh-edit/modeling.md, docs/apps/studio/bsp-editing.md).
        if tool == ToolKind::Scenario && self.geometry_takes_undo(undo) {
            return self.geometry_step(undo);
        }
        let done = match tool {
            ToolKind::Scenario => self.map_step(undo),
            ToolKind::Playlists => self.step_playlists(undo),
            ToolKind::UiScreens => self.ui_undo_redo(undo),
            // The map's scripts are the map document's while the Scripts
            // surface shows them: a compile is its step, and the action logs
            // its own result.
            ToolKind::Scripts => {
                self.run(Action::Script(ScriptAction::CompileUndo { redo: !undo }));
                return;
            }
            ToolKind::Textures => self.textures_undo(undo),
            ToolKind::Package => false,
            ToolKind::Hud => self.hud_undo_redo(undo),
            // A browsed map's steps are its own draft's.
            ToolKind::Tags if self.tag_browse.is_none() => self.map_step(undo),
            ToolKind::Tags => {
                let doc = self.shown_tags_mut();
                let r = if undo { doc.undo() } else { doc.redo() };
                if let Some(label) = &r {
                    let msg = format!("{} {label}", if undo { "undid" } else { "redid" });
                    self.info(msg);
                }
                r.is_some()
            }
        };
        // The map's unsaved mark counts the tag editor's, the textures' and
        // the scripts' edits as well as the scenario's own steps: the owner
        // lookup (`App::edit_owner`) reaches those stacks before this runs,
        // so an empty stack here only happens for an explicit `UndoIn`.
        match (done, undo) {
            (false, _) => self.edit_nothing(undo),
            (true, _)
                if !matches!(
                    tool,
                    ToolKind::Scenario | ToolKind::Tags | ToolKind::Hud | ToolKind::UiScreens | ToolKind::Playlists
                ) =>
            {
                self.info(if undo { "undone" } else { "redone" })
            }
            _ => {}
        }
    }

    fn set_tool(&mut self, tool: ToolKind) {
        self.tool = tool;
        match tool {
            ToolKind::Scenario | ToolKind::Package => {}
            ToolKind::Playlists => self.refresh_playlist_sources(),
            ToolKind::UiScreens => self.sync_ui_disc(),
            ToolKind::Hud => {}
            ToolKind::Tags => self.sync_tags(),
            ToolKind::Scripts => self.sync_scripts(),
            ToolKind::Textures => self.sync_textures(),
        }
    }

    /// The Scenario inspector's placement or tag selection.
    pub fn selection(&self) -> Option<Selection> {
        self.nav_location().selection()
    }

    /// Load the tag editor's document from the open map when the session
    /// opened another one since (its edits went with that map).
    pub fn sync_tags(&mut self) {
        let _scope = mem_watch::scope("assets.tag_load");
        self.tags.allow_growth = self.session.allow_growth();
        // Placements and tags number their steps together (`app::map_undo`).
        self.session.share_steps(self.tags.step_clock());
        let rev = Some(self.session.world_rev());
        if self.tags.for_rev == rev && self.tags.is_open() == self.session.is_open() {
            return;
        }
        self.tags.close();
        self.tags.for_rev = rev;
        // The file that was looked at was for a tag of the map before.
        self.model_view.mesh = None;
        self.model_view.build = None;
        self.model_view.forget_state();
        let Some(source) = self.session.source().cloned() else {
            return;
        };
        if !self.session.is_open() {
            return;
        }
        let r = source
            .open()
            .map_err(|e| e.to_string())
            .and_then(|mut m| self.tags.load(&mut m).map_err(|e| e.to_string()));
        match r {
            Ok(()) => {
                // Saved: the disc with what the enabled packages give the map.
                self.apply_saved_baseline();
                self.mark_elsewhere();
            }
            Err(e) => {
                self.tags.error = Some(e.clone());
                self.error(format!("tags: {e}"));
            }
        }
    }

    fn run_tag(&mut self, action: TagAction) {
        self.sync_tags();
        if let Some(b) = self.tag_browse.as_mut() {
            // A browsed map's tags are edited as the open map's are, into
            // their own draft (`TagsOf::Browsed`).
            match action {
                TagAction::Select(id) if b.doc.tag(id).is_some() => {
                    b.doc.selected = Some(id);
                    self.disc.browse_field = None;
                    self.remember_tag(id, true);
                }
                TagAction::Select(id) => {
                    let e = format!("no tag {:#010x} in {}", id.0, b.map);
                    self.error(e);
                }
                action => self.run_tag_on(edit_target::TagsOf::Browsed, action),
            }
            return;
        }
        self.run_map_tag(action);
    }

    /// The UI Screens tool draws from the open source when it is a disc
    /// image, else from the synthetic source.
    pub fn sync_ui_disc(&mut self) {
        let disc = match &self.source {
            Some(MapSource::Disc(_)) => self.source.as_ref().map(|s| s.path().to_path_buf()),
            _ => None,
        };
        screen_kit::aside(self.aside());
        self.ui_screens.set_disc(disc.as_deref());
        self.sync_ui_level();
    }

    /// Read the playlist tool's map list and variant choices for the
    /// source (each only when the source changed), and the Forge map
    /// variants there are.
    pub fn refresh_playlist_sources(&mut self) {
        self.hoppers.refresh_catalog(self.source.as_ref());
        self.hoppers.refresh_variants(self.source.as_ref());
        self.refresh_playlist_map_variants();
    }

    fn run_playlist(&mut self, action: Action) {
        // A new file replaces the document: its tab loses the `item:` id
        // it answered.
        if matches!(
            action,
            Action::OpenHopper(_) | Action::NewHopper | Action::NewDefaultHopper
        ) {
            self.set_tab_item(Doc::Playlists, None, None);
        }
        if matches!(action, Action::SaveHopperAs(_) | Action::ExportPlaylist(_)) && self.playlist_save_asks(&action) {
            return;
        }
        match action {
            Action::OpenHopper(path) => match self.hoppers.open_path(&path) {
                Ok((format, left_out)) => {
                    self.hopper_selected = 0;
                    self.hopper_preset = None;
                    self.tool = ToolKind::Playlists;
                    self.refresh_playlist_sources();
                    self.info(format!("opened {} ({})", path.display(), format.describe()));
                    if let Some(why) = left_out {
                        self.info(why);
                    }
                }
                Err(e) => self.error(format!("{}: {e}", path.display())),
            },
            Action::NewHopper => {
                self.hoppers.new_blank();
                self.hopper_selected = 0;
                self.tool = ToolKind::Playlists;
                self.hopper_preset = None;
                self.refresh_playlist_sources();
                self.info("new playlist file: every playlist empty");
            }
            Action::NewDefaultHopper => {
                self.hoppers.new_default_set();
                self.hopper_selected = 0;
                self.tool = ToolKind::Playlists;
                self.hopper_preset = None;
                self.refresh_playlist_sources();
                self.info("new playlist file from the Live server's built-in lineup");
            }
            Action::ExportPlaylist(path) => {
                let result = self.hoppers.build().and_then(|file| {
                    let bytes = hopper_edit::write_file(&file, self.hoppers.format().expect("built"))?;
                    std::fs::write(&path, &bytes)?;
                    self.hoppers.save_map_variants(&path, &bytes)
                });
                match result {
                    Ok(()) => self.info(format!("exported {}", path.display())),
                    Err(why) => self.error(why.to_string()),
                }
            }
            Action::SaveHopper => match self.hoppers.path().map(Path::to_owned) {
                Some(path) => self.run_playlist(Action::SaveHopperAs(path)),
                None => self.error("the playlist file has no path yet: use Save as..."),
            },
            Action::SaveHopperAs(path) => match self.hoppers.save_to(&path) {
                Ok(n) => self.info(format!("saved {} ({n} bytes)", path.display())),
                Err(e) => self.error(e.to_string()),
            },
            Action::SetEntryVariant(h, e, v) => self.give_entry_variant(h, e, &v),
            Action::PlaylistLive(action) => self.run_playlist_live(action),
            Action::LoadVariantFile(path) => {
                self.refresh_playlist_sources();
                match self.hoppers.load_variant_file(&path) {
                    Ok(label) => {
                        self.info(format!("loaded {label}: pick it from an entry's variant"))
                    }
                    Err(e) => self.error(e),
                }
            }
            Action::RefreshPickerVariants => {
                self.hoppers.refresh_saved_variants();
                self.refresh_playlist_map_variants();
                self.info("re-read the saved variants");
            }
            other => unreachable!("not a playlist action: {other:?}"),
        }
    }

    /// The retail tables a map's passes read, from the game's executable
    /// (`exe`: where it was read and its bytes): the scene palette, which
    /// is returned, the wave tables, the sky and object defaults and the
    /// stream formats. A failure is said once on stderr and leaves none.
    fn install_retail_tables(&mut self, exe: Result<(String, Vec<u8>), String>) -> Option<scenario_edit::native_view::ScenePalette> {
        exe.and_then(|(_, bytes)| {
            let xbe = xbe::Xbe::parse(&bytes).map_err(|e| e.to_string())?;
            if let Err(why) = scenario_edit::native_view::install_wave_tables(&xbe) {
                eprintln!("studio: {why}");
            }
            // What the sky model's lit programs and its rows read
            // (docs/engine/native-render/objects/native-objects-sky-host.md).
            self.session.stream_formats = scenario_edit::native_view::stream_formats(&xbe);
            self.session.sky_constants = scenario_edit::native_view::sky_constants(&xbe);
            // What the placed objects' lit programs fall back on
            // (docs/engine/native-render/objects/native-objects-host.md).
            self.session.object_defaults = scenario_edit::native_view::object_defaults(&xbe);
            // What the Pose stage's character answers its emblem names with.
            self.pose.host_emblem = game_render::native_objects_glue::host::HostEmblem::read(|va| {
                xbe.bytes_at(va, 4).ok().map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            });
            scenario_edit::native_view::ScenePalette::read(&xbe)
        })
        .map_err(|why| eprintln!("studio: no scene palette: {why}"))
        .ok()
    }

    pub(crate) fn halo2_fallback(&self) -> Option<&Path> {
        self.halo2_fallback.as_deref()
    }

    /// The Halo 2 disc (an image, an extracted disc folder or its
    /// `default.xbe`) a source with no executable or shared maps of its
    /// own reads them from, until another is given or it is `None`.
    pub(crate) fn set_halo2_fallback(&mut self, disc: Option<PathBuf>) {
        self.halo2_fallback = disc;
    }

    /// Open a map of the source (or the Map Pack) by name: read on a
    /// worker when opens run in the background ([`loading`]).
    fn select_map(&mut self, name: &str) {
        self.select_map_with(name, true);
    }

    /// [`Self::select_map`], with the geometry a package keeps of it laid
    /// over it when `saved`.
    fn select_map_with(&mut self, name: &str, saved: bool) {
        let _scope = mem_watch::scope("studio.map");
        if self.select_shared_cache(name) {
            return;
        }
        let Some(located) = self.map_location(name) else {
            self.error("open a disc, map or folder first");
            return;
        };
        let open = loading::Open::Map { name: name.to_owned() };
        match located {
            Ok(source) => {
                // A loose map or a Map Pack can share a retail name.
                let archive = (matches!(self.source(), Some(MapSource::Disc(_)))
                    && !self.is_mappack_map(name))
                    .then(|| content::store::tags_root(&self.data_root()));
                let saved = if saved { self.kept_geometry(name) } else { None };
                self.start_open(open, loading::Prep::Source { source, archive, saved });
            }
            Err(e) => self.open_failed(open, e),
        }
    }

    /// Where the map `name` is read from: the open source's, or a Map Pack
    /// map's own bytes over the Halo 2 source's caches. `None` with no
    /// source open.
    fn map_location(&mut self, name: &str) -> Option<Result<EditSource, String>> {
        if self.is_mappack_map(name) {
            // A Map Pack map: its own bytes, the Halo 2 source's caches.
            let shared = self.shared_caches();
            if shared.is_none() {
                self.info(format!(
                    "{name} needs the Halo 2 disc's shared maps for its textures and geometry: open the disc too"
                ));
            }
            self.pack_location(name).map(|located| {
                located
                    .map(|(path, region)| EditSource::region(path, region).with_shared(shared))
                    .map_err(|e| e.to_string())
            })
        } else {
            self.source.as_ref().map(|source| {
                source
                    .location(name)
                    .map(|(path, region)| {
                        let own = EditSource::region(path, region);
                        match (&self.halo2_fallback, source) {
                            // A loose map with no shared maps beside it
                            // takes the fallback disc's.
                            (Some(disc), MapSource::Loose(file)) if !halo2_disc::has_shared_beside(file) => {
                                own.with_shared(halo2_disc::shared(disc))
                            }
                            _ => own,
                        }
                    })
                    .map_err(|e| e.to_string())
            })
        }
    }

    fn save_map(&mut self) {
        if let Err(why) = self.settle_pieces() {
            return self.error(why);
        }
        match self.save_target() {
            SaveTarget::File(path) => {
                if let Some(why) = Self::map_output_refusal(&path) {
                    return self.error(why);
                }
                self.run(Action::SaveMapAs(path));
            }
            SaveTarget::Package(dir) => {
                if let Some(why) = Self::map_output_refusal(&dir.join("manifest.toml")) {
                    return self.error(why);
                }
                self.save_map_package_open();
            }
            SaveTarget::EditTarget(id) => self.save_to_edit_target(&id),
            SaveTarget::Nothing => self.error("open an editable map first"),
        }
        // A map with a file of its own: its events go where scripts do.
        if self.events_unsaved() && matches!(self.save_target(), SaveTarget::File(_) | SaveTarget::Package(_)) {
            match self.save_package(None).and_then(|id| self.save_events(&id)) {
                Ok(what) => self.info(format!("saved {what}")),
                Err(why) => self.error(format!("Not saved: {why}")),
            }
        }
        self.bake_after_save();
    }

    /// Save the open map as a map package, as the scenario crate writes it
    /// (the packages the tests open again; Studio's own edits are lines in
    /// the edit target).
    #[cfg(test)]
    pub(crate) fn save_map_package(&mut self, form: &scenario_edit::PackageForm) {
        self.push_bitmap_changes();
        let paths = self.paths_now();
        let r = self.session.save_package(form);
        if self.session_result(r).is_some() {
            self.package_saved(&paths);
        }
    }

    fn package_saved(&mut self, paths: &path_tool::Recipes) {
        self.saved_path = None;
        self.refresh_packages();
        let dir = self
            .session
            .package_dir()
            .expect("the saved package has a directory");
        self.opened_package = self
            .packages
            .iter()
            .any(|e| e.key() == dir)
            .then(|| dir.to_owned());
        let file = self.paths_file_in(&self.session.maps_dir().join(dir));
        if self.paths_saved(&file, paths) {
            self.paths_landed(paths);
        }
    }

    fn map_output_refusal(path: &Path) -> Option<String> {
        let dir = path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let repo = ui_screens::git_checkout(dir).or_else(|| {
            let real_dir = dir.canonicalize().ok()?;
            ui_screens::git_checkout(&real_dir)
        })?;
        Some(format!(
            "save refused: {} is inside {}",
            path.display(),
            repo.display()
        ))
    }

    /// The default file name for "Save map as": the last save, else
    /// `<map>.map`.
    pub fn suggested_save_name(&self) -> String {
        if let Some(name) = self
            .saved_path
            .as_deref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
        {
            return name.to_owned();
        }
        format!("{}.map", self.loaded.as_deref().unwrap_or("untitled"))
    }
}

#[cfg(test)]
pub(crate) mod tag_tests;
#[cfg(test)]
pub(crate) mod tag_data_tests;
#[cfg(test)]
mod audition_tests;
#[cfg(test)]
mod sound_mouth_tests;
#[cfg(test)]
pub(crate) mod map_cards_tests;
#[cfg(test)]
pub(crate) mod content_library_tests;
#[cfg(test)]
mod map_pack_tests;
#[cfg(test)]
pub(crate) mod level_catalog_tests;
#[cfg(test)]
pub(crate) mod shell_tests;
#[cfg(test)]
mod problems_tests;
#[cfg(test)]
mod ground_tests;
#[cfg(test)]
mod tests;
