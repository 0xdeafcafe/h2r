//! Names for builtins no retail script calls, each found by reading the
//! executable (docs/formats/hs/haloscript.md, "Builtin names from the
//! executable"). Halo 2's descriptors carry no names, so a scenario's
//! calls name only the ones scripts use.
//!
//! Every row gives the builtin's index and the signature it must have, by
//! type name; a row that does not fit the executable at hand names nothing.
//!
//! - [`IDENTIFIED`], [`UNIT_BUILTINS`], [`HUD_BUILTINS`] and [`HALO1`]
//!   carry Halo 1's name. Halo 1's executable names every one of its
//!   builtins, and Halo 2's table keeps Halo 1's order with entries
//!   inserted between.
//! - [`CODE`] carries the name the engine's Rust body has
//!   (`sim_script::natives`, `engine::hs_runtime::builtins`). No game file
//!   spells it: the function's own name may be another.
//!
//! `h1_campaign::scripts` compiles Halo 1's calls onto the first three.
//!
//! What tells the recordings apart: the evaluators of 138, 139 and 140 call
//! one function (`0x001fb360`) with play flags 0, 8 and 0x10, which bounds
//! the recording index by `scnr +0x110` and reads `0x34`-byte elements at
//! `+0x114` (the scenario's recorded animations). Kill searches by unit at
//! `0x1fb760`; time queries `0x1fb4c0`. Hover calls the same function
//! (`0xf0fd0`) as completion of a play-and-hover recording.

use crate::Catalog;

/// One identification: the name, the index, and the signature by type name
/// (return type, parameters) it must have.
pub struct Identified {
    pub name: &'static str,
    pub index: u16,
    pub returns: &'static str,
    pub parameters: &'static [&'static str],
}

/// A row, short.
pub const fn id(
    name: &'static str,
    index: u16,
    returns: &'static str,
    parameters: &'static [&'static str],
) -> Identified {
    Identified {
        name,
        index,
        returns,
        parameters,
    }
}

/// Halo 1 builtins found by position and signature: each is the only unnamed
/// builtin between its named neighbours whose types are Halo 1's (or castable
/// from them, where noted). E: evaluator evidence. Halo 1's order is its
/// executable's table's.
pub const IDENTIFIED: &[Identified] = &[
    // After object_teleport (105), as in Halo 1 (34, 35).
    id(
        "object_set_facing",
        106,
        "void",
        &["object", "cutscene_flag"],
    ),
    // Halo 1 66..70, between physics_disable_character_ground_follow_forces
    // (129) and texture_camera_set_object_marker (144); E above.
    id(
        "recording_play",
        138,
        "boolean",
        &["unit", "cutscene_recording"],
    ),
    id(
        "recording_play_and_delete",
        139,
        "boolean",
        &["unit", "cutscene_recording"],
    ),
    id(
        "recording_play_and_hover",
        140,
        "boolean",
        &["vehicle", "cutscene_recording"],
    ),
    id("recording_kill", 141, "void", &["unit"]),
    id("recording_time", 142, "short", &["unit"]),
    // Halo 1 90, 91; before scenery_animation_start_loop (185) and after
    // scenery_animation_start_relative (186) and its loop (187).
    id(
        "scenery_animation_start",
        184,
        "void",
        &["scenery", "animation_graph", "string_id"],
    ),
    id(
        "scenery_animation_start_at_frame",
        188,
        "void",
        &["scenery", "animation_graph", "string_id", "short"],
    ),
    // Halo 1 94, 95 (unit_can_blink, unit_open, unit_close, unit_kill);
    // before unit_kill (196).
    id("unit_open", 194, "void", &["unit"]),
    id("unit_close", 195, "void", &["unit"]),
    // Halo 1 100..103; after custom_animation_relative_loop (204).
    id(
        "custom_animation_list",
        205,
        "boolean",
        &["object_list", "animation_graph", "string_id", "boolean"],
    ),
    id(
        "unit_custom_animation_at_frame",
        206,
        "boolean",
        &["unit", "animation_graph", "string_id", "boolean", "short"],
    ),
    id(
        "unit_is_playing_custom_animation",
        207,
        "boolean",
        &["unit"],
    ),
    // Halo 1 107, after unit_set_enterable_by_player (213), before
    // vehicle_test_seat_list (223) as in Halo 1 (108).
    id(
        "unit_enter_vehicle",
        216,
        "void",
        &["unit", "vehicle", "string_id"],
    ),
    // 0x002a3b70 passes the short as the facial-expression selector to
    // 0x0010e9f0, also called by unit_set_emotional_state (220).
    id("unit_set_emotion", 218, "void", &["unit", "short"]),
    // After unit_has_weapon (242), as in Halo 1's table (a30's sniper
    // tutorial).
    id(
        "unit_has_weapon_readied",
        243,
        "boolean",
        &["unit", "object_definition"],
    ),
    // Halo 1 131, right after unit_impervious (248) as in Halo 1 (130).
    id("unit_suspended", 249, "void", &["unit", "boolean"]),
    // Between device_set_power (254) and device_set_position (256); E: its
    // evaluator (0x002a4780) returns the device's float at +0x134 (d40's
    // control rooms wait on it).
    id("device_get_power", 255, "real", &["device"]),
    id(
        "cs_stack_command_script",
        367,
        "void",
        &["ai", "ai_command_script"],
    ),
    id(
        "cs_command_script_running",
        370,
        "boolean",
        &["ai", "ai_command_script"],
    ),
    id(
        "cs_command_script_queued",
        371,
        "boolean",
        &["ai", "ai_command_script"],
    ),
    id("cs_look_object", 394, "void", &["boolean", "object"]),
    id("cs_face_object", 400, "void", &["boolean", "object"]),
    // The shared browser extraction lacks the scenario that names slot 407.
    // Match the command evaluator in sim-script::natives::cs_commands.
    id("cs_grenade", 407, "void", &["point reference", "short"]),
    id(
        "cs_approach",
        429,
        "void",
        &["object", "real", "real", "real"],
    ),
    // Halo 1 247..250 after camera_set (450); camera_set_dead takes an
    // object in Halo 2 (a unit casts to it).
    id(
        "camera_set_relative",
        451,
        "void",
        &["cutscene_camera_point", "short", "object"],
    ),
    id(
        "camera_set_animation",
        452,
        "void",
        &["animation_graph", "string_id"],
    ),
    id("camera_set_first_person", 456, "void", &["unit"]),
    id("camera_set_dead", 457, "void", &["object"]),
    // Halo 1 86, between pvs_set_object (470) and pvs_clear (472) as in
    // Halo 1 (85, 87).
    id(
        "object_pvs_set_camera",
        471,
        "void",
        &["cutscene_camera_point"],
    ),
    // Halo 1 300, right after cinematic_set_title (560) as in Halo 1 (299).
    id(
        "cinematic_set_title_delayed",
        561,
        "void",
        &["cutscene_title", "real"],
    ),
    // Halo 1 336, after sound_class_set_gain (615) as in Halo 1 (335): the
    // only (vehicle, boolean) builtin there.
    id("vehicle_hover", 621, "void", &["vehicle", "boolean"]),
    // Halo 1 356, 357 (show_hud, show_hud_help_text, both boolean ->
    // boolean): the first of the three such builtins after
    // hud_cinematic_fade (624). The first is the one Halo 1's order gives.
    id("show_hud", 625, "boolean", &["boolean"]),

];

/// Halo 1's unit, object and miscellaneous builtins, identified by reading
/// their evaluators (docs/games/h1-runtime/script-builtins.md).
pub const UNIT_BUILTINS: &[Identified] = &[
    // Halo 1 22, between wake (22) and unit (24) as in Halo 1 (21, 23). E:
    // the evaluator 0x208e10 is the one hs_vm.md documents as inspect (the
    // console thread's value printer), and its descriptor's usage text is
    // "<expression>".
    id("inspect", 23, "void", &[]),
    // Halo 1 44, between object_destroy_containing (53) and
    // object_destroy_type_mask (55). E: its evaluator 0x2a1570 pushes -1
    // (every type) into the same destroy core (0x29fe10) the type-mask
    // builtin uses: "destroys all non player objects".
    id("object_destroy_all", 54, "void", &[]),
    // Halo 1 71, 72, between object_hide (57) and object_get_parent (73):
    // the two (object, boolean) setters of the object flag byte's lowest
    // bits, as Halo 1's pair set the two attack-inhibition flag bits (71's
    // evaluator 0xf1cc0 sets +0xb7 bit 0; 72's 0xf1c40, +0xb6 bit 7). Halo
    // 2's table keeps Halo 1's order, so 66 is ranged (its evaluator
    // 0x2a1920 sets +0x19 bit 1) and 67 melee (0x2a19a0, bit 0).
    id(
        "object_set_ranged_attack_inhibited",
        66,
        "void",
        &["object", "boolean"],
    ),
    id(
        "object_set_melee_attack_inhibited",
        67,
        "void",
        &["object", "boolean"],
    ),
    // Halo 1 74. E: the evaluator 0x2a1b50 sets the object's +0xc0 byte bit
    // 0x80 when false and clears it when true — Halo 1's collideable sets
    // its flag word's bit 0x1000000 the same way round (0xf1ba0). The
    // region is one Halo 2 reordered (set_scale sits past detach), so the
    // position gives the family and the polarity the member.
    id("object_set_collideable", 72, "void", &["object", "boolean"]),
    // Halo 1 81, between object_can_take_damage (91) and objects_predict
    // (99). E: the evaluator 0x2a2190 calls 0xbc100, which sets the object
    // header's flags word +4 bit 0x100000 from the boolean (clearing it
    // when false, then redrawing) — the same one-bit beautify the Halo 1
    // evaluator 0xf1a20 performs on the same word (its bit 0x400000).
    id("object_beautify", 93, "void", &["object", "boolean"]),
    // Halo 1 65, between real_random_range (125) and recording_play (138).
    // E: the evaluator 0x2a2c70 stores the boolean byte into one global
    // (0x4ed280) — byte for byte Halo 1's 0xf1f10 (into 0x27824c).
    id("breakable_surfaces_enable", 136, "void", &["boolean"]),
    // Halo 1 148, the pair of the one above. E: the evaluator 0x2a2cb0
    // fills the same global's breakable-surface array with -1 (rep stosl),
    // as Halo 1's reset (0xed670 via 0x88f90) restores every surface.
    id("breakable_surfaces_reset", 137, "void", &[]),
    // The same dynamic-light switch: H1 0x0f18b0 stores the boolean and
    // returns it, as H2 0x2a2ea0 does. H2 0x0c1859 checks the resulting
    // flag before collecting the object's dynamic lights.
    id("render_lights", 143, "boolean", &["boolean"]),
    // Halo 1 119, between vehicle_unload (233) and vehicle_driver (237). E:
    // the evaluator 0x2a41a0 none-checks and sets the animation mode ID.
    // Halo 1's 0xf11d0 looks up a pose in the six-name table at 0x1f7684.
    id("unit_set_seat", 234, "void", &["unit", "string_id"]),
    // Halo 1 121, in the same window. E: the evaluator 0x2a4230 builds the
    // rider list through one call (0x11b040), exactly Halo 1's shape
    // (0xf1190 via 0x3de10).
    id("vehicle_riders", 236, "object_list", &["unit"]),
    // Halo 1 123, right after vehicle_driver (237). E: the evaluator
    // 0x2a42c0 pushes seat type 3 into the occupant getter (0xbadc0), as
    // Halo 1's 0xf10f0 does (0x8b910).
    id("vehicle_gunner", 238, "unit", &["unit"]),
    // Halo 1 126, between unit_get_shield (240) and unit_has_weapon (242).
    id("unit_get_total_grenade_count", 241, "short", &["unit"]),
    // H1 0x0edab0 clears zoom across all four local controls. H2 0x2a8e90
    // does the same for the four zoom values and their associated latches.
    id("players_unzoom_all", 473, "void", &[]),
    // Halo 1 341, between player_action_test_reset (479) and
    // player_action_test_primary_trigger (481). E: the evaluator 0x2a9040
    // tests bit 1 of the action-test field (0x4ed284's word), the bit
    // Halo 1's jump reads (bit 1 of 0x276794's word, 0xed4f0).
    id("player_action_test_jump", 480, "boolean", &[]),
    // H1 0x0ed460 checks its zoom latch. H2 0x2a9100 reads the
    // same action from bit 9, latched by the zoom command at 0x187b8c.
    id("player_action_test_zoom", 484, "boolean", &[]),
    // Halo 1 345. E: the evaluator 0x2a91c0 latches the consumed bit and
    // tests the flag word's bit 0 through the object at 0x4ed284 — the
    // same shape as Halo 1's action test (0xed420 on 0x276794), unique in
    // the family (every other member is a plain bit test).
    id("player_action_test_action", 488, "boolean", &[]),
    // Both games latch the signed pitch and yaw deltas into the action
    // test flags. H1 0x0f8aed..0x0f8b4f, H2 0x187bda..0x187c25.
    id("player_action_test_look_relative_up", 491, "boolean", &[]),
    id("player_action_test_look_relative_down", 492, "boolean", &[]),
    id("player_action_test_look_relative_left", 493, "boolean", &[]),
    id("player_action_test_look_relative_right", 494, "boolean", &[]),
    // H1 0x0ef220 sets the cinematic spawn suppression bit. In H2
    // 0x0d4e4a checks the byte set by 0x2a9910 to skip BSP object creation.
    id("cinematic_suppress_bsp_object_creation", 562, "void", &["boolean"]),
    // H1 0x0ed200/0x108880 and H2 0x2a9bd0 both check nearby enemy
    // threats and player state before allowing incidental dialogue.
    id("game_safe_to_speak", 586, "boolean", &[]),
    // H1 0x0f2430/0x108b50 and H2 0x2a9c10/0x225fe0 both check
    // five danger conditions (enemies, projectiles, etc.).
    id("game_all_quiet", 587, "boolean", &[]),
    // Both retail console builds discard this debug operation. H1
    // 0x0ec730 returns void immediately, as H2 slot 644 does at 0x2ab130.
    id("cls", 644, "void", &[]),
    // Halo 1 371, between deactivate_team_nav_point_object (643) and
    // player_effect_set_max_rotation (652). E: the evaluator 0x2aac10
    // stores the three reals into the player-effect global (0x510c5c
    // +0x8..+0x10) — Halo 1's 0xeea20 into 0x2f9130 +0x3c4..+0x3cc — one
    // slot before set_max_rotation, as in Halo 1's table.
    id(
        "player_effect_set_max_translation",
        651,
        "void",
        &["real", "real", "real"],
    ),
    // Halo 1 406, right after cinematic_screen_effect_stop (709) and one
    // before cinematic_set_far_clip_distance (711). E: the evaluator
    // 0x2ab3b0 stores the real into the rasterizer global's +0x190, as
    // Halo 1's 0xee0b0 stores into its own.
    id("cinematic_set_near_clip_distance", 710, "void", &["real"]),
];

/// The HUD builtins kept from Halo 1 (docs/games/h1/campaign/text.md): name,
/// index, evaluator address, return type and parameter types.
pub const HUD_BUILTINS: &[(&str, u16, u32, &str, &[&str])] = &[
    ("show_hud", 625, 0x002a_a5e0, "boolean", &["boolean"]),
    (
        "show_hud_help_text",
        626,
        0x002a_a640,
        "boolean",
        &["boolean"],
    ),
    (
        "enable_hud_help_flash",
        628,
        0x002a_a700,
        "void",
        &["boolean"],
    ),
    ("hud_help_flash_restart", 629, 0x002a_a770, "void", &[]),
    ("hud_clear_messages", 664, 0x002a_ae20, "void", &[]),
    (
        "hud_set_help_text",
        665,
        0x002a_ae40,
        "void",
        &["hud_message"],
    ),
    (
        "hud_set_objective_text",
        666,
        0x002a_ae90,
        "void",
        &["hud_message"],
    ),
    (
        "hud_set_timer_time",
        667,
        0x002a_aee0,
        "void",
        &["short", "short"],
    ),
    (
        "hud_set_timer_warning_time",
        668,
        0x002a_af30,
        "void",
        &["short", "short"],
    ),
    (
        "hud_set_timer_position",
        669,
        0x002a_af90,
        "void",
        &["short", "short", "hud_corner"],
    ),
    ("show_hud_timer", 670, 0x002a_b010, "void", &["boolean"]),
    ("pause_hud_timer", 671, 0x002a_b060, "void", &["boolean"]),
    ("hud_get_timer_ticks", 672, 0x002a_b0a0, "short", &[]),
];

/// More of Halo 1's builtins, with the evaluator each has. A row has Halo 1's
/// exact signature, and is one of these:
///
/// - the only builtin with it between its named neighbours in both tables;
/// - one of a run that is as long, with the same signatures in the same
///   order, in both tables (270 to 273, 300 and 301, 317 to 320, 463 and
///   464);
/// - matched by its evaluator (278, 280: docs/games/h1-runtime/ai-control.md).
///
/// Most evaluators here are [`DISCARDED`]: the game keeps the entry and does
/// nothing. `cond` has none.
#[rustfmt::skip]
pub const HALO1: &[(u32, Identified)] = &[
    (0x0000_0000, id("cond", 3, "passthrough", &[])),
    (0x0020_84c0, id("!=", 14, "boolean", &[])),
    (0x002a_15d0, id("objects_delete_by_definition", 56, "void", &["object_definition"])),
    (0x002a_b130, id("render_effects", 191, "void", &["boolean"])),
    (0x002a_3200, id("unit_can_blink", 192, "void", &["unit", "boolean"])),
    (0x002a_4210, id("magic_melee_attack", 235, "void", &[])),
    (0x002a_b130, id("cheat_all_powerups", 270, "void", &[])),
    (0x002a_b130, id("cheat_all_weapons", 271, "void", &[])),
    (0x002a_b130, id("cheat_all_vehicles", 272, "void", &[])),
    (0x002a_b130, id("cheat_teleport_to_camera", 273, "void", &[])),
    (0x002a_b130, id("cheats_load", 276, "void", &[])),
    (0x002a_4d00, id("ai", 278, "void", &["boolean"])),
    (0x002a_4d70, id("ai_grenades", 280, "void", &["boolean"])),
    (0x002a_4e80, id("ai_attach", 286, "void", &["unit", "ai"])),
    (0x002a_4f20, id("ai_detach", 288, "void", &["unit"])),
    (0x002a_b6c0, id("ai_select", 300, "void", &["ai"])),
    (0x002a_b130, id("ai_deselect", 301, "void", &[])),
    (0x002a_5540, id("ai_allegiance_remove", 310, "void", &["team", "team"])),
    (0x002a_55f0, id("ai_braindead_by_unit", 312, "void", &["object_list", "boolean"])),
    (0x002a_5760, id("ai_force_active", 317, "void", &["ai", "boolean"])),
    (0x002a_57b0, id("ai_force_active_by_unit", 318, "void", &["unit", "boolean"])),
    (0x002a_b6c0, id("ai_playfight", 319, "void", &["ai", "boolean"])),
    (0x002a_b130, id("ai_reconnect", 320, "void", &[])),
    (0x002a_5850, id("ai_set_team", 322, "void", &["ai", "team"])),
    (0x002a_59a0, id("ai_living_fraction", 327, "real", &["ai"])),
    (0x002a_5b70, id("ai_allegiance_broken", 332, "boolean", &["team", "team"])),
    (0x002a_b130, id("debug_camera_load", 463, "void", &[])),
    (0x002a_b130, id("debug_camera_save", 464, "void", &[])),
    (0x002a_a0b0, id("sound_looping_predict", 605, "void", &["looping_sound"])),
    (0x002a_a1c0, id("sound_looping_set_scale", 609, "void", &["looping_sound", "real"])),
    (0x002a_a8f0, id("activate_nav_point_flag", 636, "void", &["navpoint", "unit", "cutscene_flag", "real"])),
    (0x002a_a970, id("activate_nav_point_object", 637, "void", &["navpoint", "unit", "object", "real"])),
    (0x002a_aab0, id("deactivate_nav_point_flag", 640, "void", &["unit", "cutscene_flag"])),
    (0x002a_ab10, id("deactivate_nav_point_object", 641, "void", &["unit", "object"])),
    (0x002a_b130, id("error_overflow_suppression", 645, "void", &["boolean"])),
    (0x002a_b140, id("script_screen_effect_set_value", 704, "void", &["short", "real"])),
];

/// Builtins with a Rust body, by the name the body has. Left out: a body
/// named for what it does to a bit, one whose evaluator two builtins share,
/// and the sound bodies, whose names are not the maps' for the same indices.
#[rustfmt::skip]
pub const CODE: &[(u32, Identified)] = &[
    (0x002a_1430, id("object_create_clone_containing", 50, "void", &["string"])),
    (0x002a_1660, id("object_set_shadowless", 58, "void", &["object", "boolean"])),
    (0x002a_16b0, id("scripted_object_function_set", 59, "void", &["long", "real"])),
    (0x002a_1b00, id("object_scripting_set_shield_effect", 71, "void", &["object", "real", "real"])),
    (0x002a_1e80, id("object_model_target_destroyed", 82, "boolean", &["object", "string_id"])),
    (0x002a_2010, id("object_vitality_pinned", 86, "boolean", &["object"])),
    (0x002a_23c0, id("objects_predict_low", 101, "void", &["object_list"])),
    (0x002a_2470, id("object_type_predict_low", 103, "void", &["object_definition"])),
    (0x002a_2610, id("object_set_shield_stun", 108, "void", &["object", "real"])),
    (0x002a_28c0, id("position_predict", 117, "void", &["real", "real", "real"])),
    (0x002a_2910, id("shader_predict", 118, "void", &["shader"])),
    (0x002a_2970, id("bitmap_predict", 119, "void", &["bitmap"])),
    (0x002a_29b0, id("game_engine_get_game_object_list", 123, "object_list", &[])),
    (0x002a_2ad0, id("physics_constants_reset", 126, "void", &[])),
    (0x002a_3bd0, id("unit_set_emotion_animation", 219, "void", &["unit", "string_id"])),
    (0x002a_3ca0, id("unit_enable_eye_tracking", 221, "void", &["unit", "boolean"])),
    (0x002a_4440, id("unit_lower_weapon", 244, "void", &["unit", "short"])),
    (0x002a_4490, id("unit_raise_weapon", 245, "void", &["unit", "short"])),
    (0x002a_58a0, id("ai_scripting_is_attacking", 324, "boolean", &["ai"])),
    (0x002a_60f0, id("ai_vehicle_overturned", 350, "boolean", &["vehicle"])),
    (0x002a_68d0, id("cs_number_queued", 372, "short", &["ai"])),
    (0x002a_7040, id("cs_go_by", 387, "void", &["point reference", "point reference", "real"])),
    (0x002a_7a00, id("cs_vocalize", 410, "void", &["short"])),
    (0x002a_7d70, id("cs_die", 418, "void", &["short"])),
    (0x002a_80c0, id("cs_formation", 427, "void", &["short", "ai", "point reference", "point reference"])),
    (0x002a_8830, id("cs_set_style", 446, "void", &["style"])),
    (0x002a_8c70, id("camera_set_pan", 461, "void", &["cutscene_camera_point", "short"])),
    (0x002a_8cc0, id("camera_pan", 462, "void", &["cutscene_camera_point", "cutscene_camera_point", "short", "short", "real", "short", "real"])),
    (0x002a_95f0, id("game_time_set_rate_scale", 530, "void", &["real", "real", "real"])),
    (0x002a_99d0, id("game_lost", 567, "void", &["boolean"])),
    (0x002a_a430, id("scripted_game_sound_player_effects_set_global_effect_scale", 620, "void", &["string_id", "real"])),
    (0x002a_a4c0, id("vehicle_count_bipeds_killed", 622, "long", &["vehicle"])),
    (0x002a_a6a0, id("scripted_show_hud_messages", 627, "boolean", &["boolean"])),
    (0x002a_a8b0, id("player_training_activate_crouch", 634, "void", &[])),
    (0x002a_b2f0, id("rasterizer_screen_effect_set_crossfade2", 708, "void", &["real", "real"])),
    (0x002a_b450, id("rasterizer_set_cinematic_environment_map_attenuation", 712, "void", &["real", "real", "real"])),
    (0x002a_b4e0, id("rasterizer_set_cinematic_environment_map_bitmap", 713, "void", &["bitmap"])),
    (0x002a_b520, id("rasterizer_reset_cinematic_environment_map_bitmap", 714, "void", &[])),
    (0x002a_b540, id("rasterizer_set_cinematic_environment_map_tint", 715, "void", &["real", "real", "real", "real", "real", "real", "real", "real"])),
    (0x002a_b600, id("rasterizer_reset_cinematic_environment_map_tint", 716, "void", &[])),
    (0x002a_b620, id("rasterizer_set_cinematic_layer", 717, "void", &["long", "real", "real"])),
    (0x002a_b670, id("rasterizer_dynamic_reflect_set_state", 718, "void", &["boolean", "boolean"])),
    (0x002a_b880, id("input_feedback_suppress", 753, "void", &["boolean"])),
    (0x002a_b980, id("object_list_children_by_definition", 836, "object_list", &["object", "object_definition"])),
    (0x002a_ba10, id("hs_interpolator_start_smooth", 848, "long", &["string_id", "real", "real"])),
    (0x002a_ba60, id("hs_interpolator_stop", 849, "long", &["string_id"])),
    (0x002a_bac0, id("hs_interpolator_restart", 850, "long", &["string_id"])),
    (0x002a_bb50, id("hs_interpolator_set_current_value", 853, "long", &["string_id", "real"])),
    (0x002a_bbc0, id("hs_interpolator_get_current_value", 854, "real", &["string_id", "boolean"])),
    (0x002a_bc10, id("hs_interpolator_get_start_value", 855, "real", &["string_id", "boolean"])),
    (0x002a_bca0, id("hs_interpolator_get_final_value", 856, "real", &["string_id", "boolean"])),
    (0x002a_bd30, id("hs_interpolator_get_current_phase", 857, "real", &["string_id"])),
    (0x002a_bd80, id("hs_interpolator_get_current_time_fraction", 858, "real", &["string_id"])),
    (0x002a_bdd0, id("hs_interpolator_get_start_time", 859, "real", &["string_id"])),
    (0x002a_be20, id("hs_interpolator_get_final_time", 860, "real", &["string_id"])),
    (0x002a_be70, id("hs_interpolator_evaluate_at", 861, "real", &["string_id", "real", "boolean"])),
    (0x002a_bf00, id("hs_interpolator_evaluate_at_time_fraction", 862, "real", &["string_id", "real", "boolean"])),
    (0x002a_bf60, id("hs_interpolator_evaluate_at_time", 863, "real", &["string_id", "real", "boolean"])),
    (0x002a_bfc0, id("hs_interpolator_evaluate_at_time_delta", 864, "real", &["string_id", "real", "boolean"])),
    (0x002a_c020, id("hs_interpolator_stop_all", 865, "void", &[])),
    (0x002a_c040, id("hs_interpolator_restart_all", 866, "void", &[])),
    (0x002a_c060, id("hs_interpolator_flip_last_interpolator", 867, "void", &[])),
    (0x002a_c1f0, id("vehicle_enable_ghost_effects", 875, "void", &["boolean"])),
    (0x002a_c450, id("rasterizer_cinematics_set_gamma_power", 883, "void", &["real"])),
    (0x002a_c550, id("predict_lightmap_bucket", 886, "void", &["structure_bsp", "long"])),
    (0x002a_c660, id("rasterizer_bloom_override_reset", 890, "void", &["boolean"])),
    (0x002a_c6b0, id("rasterizer_bloom_override_blur_amount", 891, "void", &["real"])),
    (0x002a_c7a0, id("rasterizer_bloom_override_box_factor", 894, "void", &["real"])),
    (0x002a_c7f0, id("rasterizer_bloom_override_max_factor", 895, "void", &["real"])),
    (0x002a_c840, id("rasterizer_bloom_override_silver_bullet", 896, "void", &["boolean"])),
    (0x002a_c890, id("rasterizer_bloom_override_only", 897, "void", &["boolean"])),
    (0x002a_c8e0, id("rasterizer_bloom_override_high_res", 898, "void", &["boolean"])),
    (0x002a_c930, id("rasterizer_bloom_override_brightness_alpha", 899, "void", &["real"])),
    (0x002a_c980, id("rasterizer_bloom_override_max_factor_alpha", 900, "void", &["real"])),
];

/// The evaluator retail gives a builtin whose work it left out: it takes the
/// arguments and does nothing.
pub const DISCARDED: u32 = 0x002a_b130;

impl Identified {
    /// Whether the catalog's builtin at this index has this signature.
    pub fn fits(&self, catalog: &Catalog) -> bool {
        let ty = |t: u16| catalog.type_name(t).ok();
        catalog.function(self.index).is_ok_and(|f| {
            ty(f.return_type()) == Some(self.returns)
                && f.parameters().iter().map(|&p| ty(p)).eq(self.parameters.iter().copied().map(Some))
        })
    }
}

fn with_evaluator(rows: &'static [(u32, Identified)], catalog: &Catalog) -> impl Iterator<Item = (usize, &'static str)> {
    let fits = |(evaluate, row): &&(u32, Identified)| {
        row.fits(catalog) && catalog.function(row.index).is_ok_and(|f| f.evaluate() == *evaluate)
    };
    rows.iter().filter(fits).map(|(_, row)| (usize::from(row.index), row.name))
}

/// The builtins of `catalog` that Halo 1 names, by index. None in an
/// executable that any row of [`HALO1`] does not fit: the rows with no
/// evaluator are only sure in the one they were read in.
pub fn by_halo1(catalog: &Catalog) -> Vec<(usize, &'static str)> {
    let mut out: Vec<_> = with_evaluator(HALO1, catalog).collect();
    if out.len() != HALO1.len() {
        return Vec::new();
    }
    let rows = IDENTIFIED.iter().chain(UNIT_BUILTINS).filter(|row| row.fits(catalog));
    out.extend(rows.map(|row| (usize::from(row.index), row.name)));
    for &(name, index, evaluate, returns, parameters) in HUD_BUILTINS {
        let row = Identified { name, index, returns, parameters };
        if row.fits(catalog) && catalog.function(index).is_ok_and(|f| f.evaluate() == evaluate) {
            out.push((usize::from(index), name));
        }
    }
    out
}

/// The builtins of `catalog` with a named Rust body, by index.
pub fn by_code(catalog: &Catalog) -> Vec<(usize, &'static str)> {
    with_evaluator(CODE, catalog).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::fixture::Exe;

    #[test]
    fn a_builtin_is_identified_once() {
        let mut slots = std::collections::HashMap::new();
        let evaluated = HALO1.iter().chain(CODE).map(|(_, row)| (row.index, row.name));
        let read = IDENTIFIED.iter().chain(UNIT_BUILTINS).map(|row| (row.index, row.name));
        let hud = HUD_BUILTINS.iter().map(|row| (row.1, row.0));
        for (index, name) in evaluated.chain(read).chain(hud) {
            let was = slots.insert(index, name).unwrap_or(name);
            assert_eq!(was, name, "{index}");
            assert!(usize::from(index) < crate::RETAIL_BUILTINS, "{name}");
        }
        for rows in [HALO1, CODE] {
            assert!(rows.windows(2).all(|w| w[0].1.index < w[1].1.index), "in index order");
        }
        // The show_hud of the HUD's rows is the one found by position.
        assert_eq!(slots.len(), IDENTIFIED.len() + UNIT_BUILTINS.len() + HUD_BUILTINS.len() - 1 + HALO1.len() + CODE.len());
    }

    /// An invented executable's catalog, its builtins taking and answering
    /// nothing, with `rows` where they say.
    pub(crate) fn catalog<'a>(rows: impl IntoIterator<Item = &'a (u32, Identified)>) -> Catalog {
        let mut catalog = Exe { types: vec!["void".into()], ..Exe::default() }.catalog();
        for (evaluate, row) in rows {
            let mut ty = |name: &str| {
                let types = &mut catalog.types;
                let at = types.iter().position(|t| t == name).unwrap_or_else(|| {
                    let free = types.iter().position(|t| t.starts_with("invented")).expect("a type is free");
                    types[free] = name.to_owned();
                    free
                });
                at as u16
            };
            let returns = ty(row.returns);
            let parameters = row.parameters.iter().map(|p| ty(p)).collect();
            let f = &mut catalog.functions[usize::from(row.index)];
            (f.evaluate, f.return_type, f.parameters) = (*evaluate, returns, parameters);
        }
        catalog
    }

    /// `object_destroy_all` takes and answers nothing, as every invented
    /// builtin does, and none of those is it.
    #[test]
    fn another_executables_builtins_are_not_named() {
        let none = catalog([]);
        assert!(UNIT_BUILTINS.iter().any(|row| row.fits(&none)));
        assert!(by_halo1(&none).is_empty() && by_code(&none).is_empty());
        assert!(by_halo1(&catalog(&HALO1[1..])).is_empty(), "one row does not fit");
    }

    #[test]
    fn every_row_that_fits_names_its_builtin() {
        let c = catalog(HALO1.iter().chain(CODE));
        let (halo1, code) = (by_halo1(&c), by_code(&c));
        assert!(halo1.contains(&(14, "!=")) && halo1.contains(&(54, "object_destroy_all")));
        assert!(!halo1.iter().any(|&(i, _)| i == 194), "unit_open takes a unit, and this one takes nothing");
        assert_eq!(code.len(), CODE.len());
    }
}
