//! The core of our additions to the game: menus and settings screens, skulls, variants,
//! the campaign picker, settings, lobbies and the glue to the platform crates. Every leaf
//! crate depends on it and it depends on none of them.
//!
//! `game` is the façade above this crate and the leaf crates; `boot` re-exports it.
#![recursion_limit = "256"]

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

#[cfg(test)]
mod test_games;

/// The games whose models, store places and campaign levels a sandbox word
/// or a map name finds (`game_registry`), as boot registers them: stand-ins
/// with the same answers ([`test_games`]). Idempotent; every test that
/// resolves a model word or a game of a map calls it first.
#[cfg(test)]
pub(crate) fn register_games() {
    test_games::register();
}

// Build and load: `crate::fallback`, `crate::tier`, `stamp_path` and the
// rest are `recomp`'s.
pub use recomp::*;
pub use live_telemetry as telemetry;
pub use live_hle::{HostPublisher, LiveConfig};
pub use run_opts::{BetweenSlices, Host, RunOpts, RunReport, VfsReady};

/// Contributions to a host's hook plan, in registry order. Each host supplies
/// the same games to both halves of the plan and to its pruning fixtures.
/// The positions matter for guest allocation and hook ordering.
pub trait GameFeatures {
    fn before_layout(&self, features: &mut hooks::Registry) -> anyhow::Result<()>;
    fn before_script_vm(&self, features: &mut hooks::Registry) -> anyhow::Result<()>;
    fn after_health(&self, features: &mut hooks::Registry) -> anyhow::Result<()>;
    fn after_hud_swap(&self, features: &mut hooks::Registry) -> anyhow::Result<()>;
    fn before_post(&self, features: &mut hooks::Registry) -> anyhow::Result<()>;
}

/// Prints `line` to stderr the first time this process says it. Install
/// notes repeat on every feature-plan build; this keeps them to one line.
pub fn say_once(line: String) {
    static SAID: std::sync::Mutex<Option<std::collections::HashSet<String>>> =
        std::sync::Mutex::new(None);
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.get_or_insert_with(Default::default).insert(line.clone()) {
        eprintln!("{line}");
    }
}

pub mod dialog_text;
pub mod appearance;
pub mod agent_frames;
pub mod coverage_ledger;
pub mod profile_entries;
pub mod spectator_view;
pub mod tag_arena;
pub mod agent_glue;
// The markers Forge and the rules runtime draw, below both.
pub mod markers_world;
pub mod feature_ids;
pub mod forge_view;
pub mod ai_pools;
pub mod larger_pools;
pub mod order_areas;
pub mod aim_assist;
pub mod attract;
pub mod audio_loop_agent;
pub mod audio_loops;
pub mod campaign_cache;
pub mod campaign_cards;
pub mod campaign_info;
pub mod campaign_menu;
pub mod campaigns;
pub mod cheats;
pub mod community_variants;
// Game variants as bundles: the store, the list, porting (docs/formats/rules/rules-engine.md).
pub mod game_variants;
pub mod map_variants_live;
pub mod controls_text;
pub mod coop_jip;
pub mod coop_latency;
pub mod coop_live;
pub mod coop_look;
pub mod coop_players;
pub mod coop_probe;
pub mod coop_roster;
pub mod custom_games;
pub mod debug_menu_glue;
pub mod png_out;
pub mod presents;
// Where the presents and tick marks reach game-render's capture state.
pub mod capture_hooks;
#[cfg(feature = "gpu")]
pub mod frame_sink;
pub mod vr_headset;
pub mod debug_readout;
pub mod settings_line;
pub mod dsound_glue;
pub mod editor_glue;
// The Game Setup row and page, below the Firefight runtime (docs/formats/firefight/firefight.md).
pub mod firefight_options;
/// The match seed the rules VMs start with (`film::start::match_seed`).
pub mod match_seed;
// The lobby's start gate and what a script's header asks, below the lobby modules that read them.
#[cfg(feature = "rules")]
pub mod rules_builtins;
#[cfg(feature = "rules")]
pub mod rules_gate;
#[cfg(feature = "rules")]
pub mod rules_header;
pub mod fov_row;
pub mod render_counters;
pub mod render_rng;
// The main loop's items as frame ledger rows (docs/extensions/agent/agent-api-sim.md, "Frame rows").
pub mod frame_items;
// The simulation mounted or not: no ticks, every frame drawn (docs/apps/studio/game-view.md, "The game at rest").
pub mod sim_mount;
#[cfg(feature = "gpu")]
pub mod render_aspect;
/// Without a window (the headless host) the UI lays out at the guest's
/// own 640x480.
#[cfg(not(feature = "gpu"))]
pub mod render_aspect {
    pub fn layout_output() -> (u32, u32) {
        (640, 480)
    }
    /// No UI is laid out in a window here.
    pub fn layout_report() -> Option<((u32, u32), [f32; 4], bool)> {
        None
    }
}
pub mod game_code;
pub mod game_load;
pub mod game_menu;
pub mod game_setup_help;
pub mod game_type_picture;
pub mod h1_options;
pub mod h1_options_row;
pub mod sandbox;
pub mod sky_tag_store;
mod map_tags;
pub mod pogo_camera_tag;
pub mod health;
pub mod hires;
pub mod weapon_origin;
pub mod host_audit;
pub mod host_lobby;
pub mod host_metrics;
pub mod host_mem;
pub mod host_perf;
pub mod hot_glue;
pub mod hud;
#[cfg(feature = "desktop-runtime")]
pub mod hud_damage;
pub mod hud_inputs_set;
pub mod hud_kit;
pub mod hud_kit_world;
pub mod hud_swap;
pub mod icons;
pub mod title_prompt;
pub mod join_link;
pub mod replication_admission;
pub mod keyboard_glue;
pub mod lab_takeover;
pub mod layout_glue;
pub mod level_boot;
pub mod level_imports;
pub mod incursion_menu;
pub mod lobby_mode;
pub mod lobby_start;
pub mod lobby_tabs;
pub mod map_variant;
pub mod list_class;
pub mod list_slots;
#[cfg(feature = "gpu")]
pub mod lod_distance;
pub mod lobby_quality;
pub mod lobby_status;
pub mod live_glue;
pub mod live_appearance;
pub mod live_hopper;
pub mod live_notice;
pub mod lobby_options;
pub mod intro_hold;
pub mod menu_music;
pub mod match_sun;
pub mod loaded_map;
pub mod lockstep_glue;
pub mod map_bases;
pub mod map_copy;
pub mod map_copy_direct;
pub mod maps_coming;
pub mod map_override;
pub mod map_modes;
pub mod map_select;
pub mod map_areas;
pub mod map_slots;
pub mod medal_announcer;
pub mod mod_slots;
pub mod mods_screen;
pub mod movies_glue;
#[cfg(feature = "gpu")]
pub mod native_map;
#[cfg(feature = "gpu")]
pub mod world_read;
#[cfg(feature = "gpu")]
pub mod wide_collision;
#[cfg(feature = "gpu")]
pub mod preview_targets;
pub mod new_maps;
#[cfg(feature = "test-maps")]
pub mod test_maps;
pub mod pad_lightbar;
pub mod pad_speaker;
pub mod data_salts;
pub mod precision;
pub mod retail_rows;
#[cfg(feature = "gpu")]
pub mod return_to_menu;
pub mod run_plan;
pub mod sampling;
pub mod bot_accuracy;
pub mod bot_glue;
pub mod mode_hooks;
pub mod bot_mark;
pub mod finish_stamp;
pub mod bots_nav_auto;
pub mod clanker_card;
pub mod clankermatch;
pub mod clankers;
pub mod editor_bots;
pub mod pause_change_map;
pub mod pause_menu;
pub mod graphics_options;
pub mod setting_defs;
pub mod setting_feed;
pub mod sha;
pub mod signin_keyboard;
pub mod signin_screen;
pub mod sim_bots;
pub mod sim_bounces;
pub mod sim_census;
pub mod sim_drops;
pub mod sim_glue;
pub mod sim_rounds;
pub mod sim_rules;
pub mod sim_pages;
pub mod skull_glyphs;
pub mod skull_sets;
pub mod skulls;
pub mod skulls_custom;
pub mod skulls_menu;
pub mod skulls_model;
pub mod skulls_mp;
pub mod skulls_mp_row;
pub mod skulls_screen;
pub mod snapshot_glue;
pub mod speaker_row;
pub mod speaker_setting;
#[cfg(feature = "local-io")]
pub mod steam_speaker;
pub mod stopgaps;
pub mod pogo_loadout;
#[cfg(feature = "gpu")]
pub mod sound_feed;
pub mod bounce_model;
pub mod superbounce_font;
pub mod superbounce_options;
pub mod theater_api;
pub mod touch_glue;
pub mod mouse_look;
pub mod trace;
pub mod tweakers;
pub mod ui;
pub mod ui_audit;
pub mod pointer_agent;
pub mod pointer_cursor;
pub mod pointer_tap;
pub mod ui_art;
pub mod ui_back;
pub mod ui_kit;
pub mod ui_open;
pub mod ui_press;
pub mod ui_reload;
pub mod ui_stack;
pub mod ui_transition;
pub mod ui_watch;
pub mod variant_ext;
pub mod variant_lobby;
pub mod variant_options;
pub mod variant_page;
pub mod variant_quick;
pub mod variant_teams;
pub mod variant_weapons;
pub mod video_screen;
#[cfg(feature = "local-io")]
pub mod voice_glue;
pub mod voice_settings;
pub mod world_lines;
pub mod xapi_glue;
#[cfg(test)]
pub mod string_ids;
pub mod run_opts;

/// What a test calls where boot would have registered the leaves' screens and
/// the modes' hooks. Core names no leaf: `game`'s test binary sets
/// [`LEAF_INSTALL`] when it starts, and a core test binary has none, so it
/// sees no leaf registered.
#[cfg(any(test, feature = "testing"))]
pub fn register_leaf_screens() {
    if let Some(install) = LEAF_INSTALL.get() {
        install();
    }
}

/// The leaves' install for tests, set by `game`'s test binary at start-up.
#[cfg(any(test, feature = "testing"))]
pub static LEAF_INSTALL: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();
