//! The guest functions the AI row calls (`sim_ai::x`): one declared callee per address, each
//! reading and writing the stores a callee of the AI can touch. The table is every address a
//! wrapper of `sim-ai/src/x/*.rs` calls (through `call`, `call_mem`, `call_level` or the host's
//! `callout`), and the functions the behaviour descriptors
//! (`0x46eeb8`, 131 entries) hold at `+0x18`, `+0x1c`, `+0x24..=0x34`, `+0x40`
//! and (actions only) `+0x44` and `+0x48`. Small callbacks run directly on the actor and its layers. A
//! callout whose address is not here is skipped as a named gap by the row's host ([`super::row`]),
//! so a port that adds a callout adds its row here.
//!
//! The sets are the AI, the objects and the random stream: the guest functions of the AI, units,
//! objects, collision, weapons and vehicles read and write them, and the seam moves each
//! ([`super::row`]). A callee that reaches another store (the effects its notices make, the
//! sound its dialogue plays) writes the guest's copy of it, which the next row that names it
//! imports; none is declared until a port needs its result in Rust. Two kinds of callee declare
//! less, since the seam's moves cost more than they do: the level lookups ([`level`]: no store)
//! and the getters ([`getter`]: what they read, nothing written).

use sim_world::{StoreId, StoreSet};

use crate::sim_tick::Callee;

const fn callee(entry: u32, name: &'static str) -> Callee {
    Callee {
        entry,
        name,
        reads: StoreSet::of(&[StoreId::Ai, StoreId::Objects]),
        writes: StoreSet::of(&[StoreId::Ai, StoreId::Objects, StoreId::Rng]),
    }
}

/// A callee that reads the level's structure, the tags or its arguments and no store: the seam moves
/// nothing around it. The collision lookups (a point's leaf and cluster, a cluster's flags, planes
/// and matrix bit, the sphere and segment tests), as `sim_ai::x::call_level` marks them.
const fn level(entry: u32, name: &'static str) -> Callee {
    Callee { entry, name, reads: StoreSet::EMPTY, writes: StoreSet::EMPTY }
}

/// A getter: it reads `reads` and writes no store (its result is a register or a scratch block), so
/// the seam puts `reads` before it and reads nothing back after it. The AI calls these for every
/// actor and every thing it notices: an object's position (`b9dd0`) and type (`badc0`), and an
/// actor's character tag elements (`1e4f90`, `1e51a0`, `1e5240`, pointers into the tag data).
const fn getter(entry: u32, name: &'static str, reads: StoreSet) -> Callee {
    Callee { entry, name, reads, writes: StoreSet::EMPTY }
}

const OBJECTS: StoreSet = StoreSet::of(&[StoreId::Objects]);
const ACTOR: StoreSet = StoreSet::of(&[StoreId::Ai, StoreId::Objects]);

/// The free tree `b8460`: its `bee60` ends the object's effects (`177610`) and deletes its
/// lights (`c3260`) in the guest's arrays, so it writes both beside the AI's three.
const FREE_TREE: Callee = Callee {
    entry: 0x000b8460,
    name: "obj_b8460",
    reads: StoreSet::of(&[StoreId::Ai, StoreId::Objects, StoreId::Effects, StoreId::Lights]),
    writes: StoreSet::of(&[StoreId::Ai, StoreId::Objects, StoreId::Rng, StoreId::Effects, StoreId::Lights]),
};

/// Every callee, in address order.
pub const TABLE: &[Callee] = &[
    callee(0x000a7b30, "simulation_action_actor_create"),
    callee(0x000a7bc0, "simulation_action_actor_died"),
    callee(0x000b58c0, "simulation_entity_update"),
    callee(0x000b7360, "object_wake"),
    callee(0x000b7930, "object_placement_data_new"),
    callee(0x000b7b40, "object_new"),
    callee(0x000b83b0, "object_pre_delete_recursive"),
    FREE_TREE,
    callee(0x000b8540, "object_delete"),
    callee(0x000b8d30, "obj_b8d30"),
    callee(0x000b9a90, "object_detach"),
    callee(0x000b9c60, "object_set_hidden"),
    getter(0x000b9dd0, "object_get_origin", OBJECTS),
    callee(0x000b9ef0, "object_get_center_of_mass"),
    callee(0x000b9fc0, "object_get_orientation"),
    callee(0x000ba160, "object_get_world_matrix"),
    callee(0x000ba1d0, "object_get_velocities"),
    getter(0x000badc0, "object_try_and_get_and_verify_type", OBJECTS),
    callee(0x000baeb0, "object_iterator_next"),
    callee(0x000baf80, "object_get_ultimate_parent"),
    callee(0x000bb050, "objects_in_sphere"),
    callee(0x000bba80, "object_visible_to_any_player"),
    callee(0x000c6de0, "unit_control"),
    callee(0x000c6f80, "unit_persistent_control"),
    callee(0x000cb500, "unit_estimate_position"),
    callee(0x000cbd50, "unit_inventory_get_weapon"),
    callee(0x000cbd80, "unit_get_active_primary_weapon"),
    callee(0x000cbf60, "unit_set_actively_controlled"),
    callee(0x000cccd0, "unit_add_grenade_type_to_inventory"),
    callee(0x000ccff0, "unit_delete_all_weapons"),
    callee(0x000cd0c0, "unit_add_weapon_to_inventory"),
    callee(0x000d0620, "unit_d0620"),
    callee(0x000d0690, "unit_d0690"),
    callee(0x000d0e00, "unit_active_camouflage_disable"),
    callee(0x000d5c90, "object_initialize_vitality"),
    callee(0x000df5f0, "biped_get_physics_pill_from_definition"),
    callee(0x000dfdb0, "biped_find_pathfinding_location"),
    callee(0x000e5280, "biped_get_current_weapon"),
    callee(0x000e68c0, "unit_action_submit"),
    callee(0x000e6900, "unit_e6900"),
    callee(0x000f0f90, "veh_f0f90"),
    callee(0x000f1070, "veh_f1070"),
    callee(0x000fa1a0, "math_fa1a0"),
    callee(0x001018b0, "weap_1018b0"),
    callee(0x00101a10, "weap_101a10"),
    callee(0x0010e9f0, "unit_set_emotional_state"),
    callee(0x0010f5f0, "unit_animation_get_state"),
    callee(0x0010f690, "unit_animation_get_animation_time"),
    callee(0x0010f9b0, "unit_animation_build_root_matrix_by_seat_and_state"),
    callee(0x00110ab0, "unit_animation_prevents_impulse"),
    callee(0x00114b60, "unit_scream"),
    callee(0x00118e10, "creature_get_head_position"),
    callee(0x00118e80, "unit_118e80"),
    callee(0x00118f90, "creature_control_clear"),
    level(0x0011bed0, "coll_11bed0"),
    level(0x0011bf30, "coll_11bf30"),
    level(0x0011c010, "coll_11c010"),
    level(0x0011c120, "coll_11c120"),
    callee(0x0011df30, "math_11df30"),
    callee(0x0011dfb0, "vectors3d_from_euler_angles2d"),
    callee(0x0011e000, "math_11e000"),
    callee(0x0011e130, "math_11e130"),
    level(0x0011e5e0, "coll_11e5e0"),
    level(0x0011ea30, "coll_11ea30"),
    // The sight cache (`[0x557c6c]`, an lruv hash `13e1a0` built): insert, find and remove touch
    // the cache's own block and its hash proc, which no store mirrors.
    level(0x0013e270, "cache_13e270"),
    level(0x0013e2d0, "cache_13e2d0"),
    level(0x0013e320, "cache_13e320"),
    callee(0x00141590, "math_141590"),
    callee(0x001420f0, "math_1420f0"),
    callee(0x00142570, "matrix4x3_transform_point"),
    callee(0x00142640, "matrix4x3_transform_vector"),
    callee(0x00142700, "matrix4x3_inverse_transform_point"),
    callee(0x001427f0, "matrix4x3_inverse_transform_vector"),
    callee(0x00142a60, "math_142a60"),
    level(0x0014a280, "coll_14a280"),
    callee(0x0015e020, "game_15e020"),
    // The vector test reads the objects (their collision and pass-through) and writes only its
    // result record, which is the call's block.
    getter(0x001697c0, "coll_1697c0", OBJECTS),
    callee(0x0016a040, "coll_16a040"),
    callee(0x001a6d80, "behaviors_initialize"),
    callee(0x001a79e0, "behaviour_1a79e0"),
    callee(0x001a83b0, "behaviour_1a83b0"),
    callee(0x001a9400, "behaviour_1a9400"),
    callee(0x001a9660, "behaviour_1a9660"),
    callee(0x001a9760, "behaviour_1a9760"),
    callee(0x001aa0d0, "behaviour_1aa0d0"),
    callee(0x001aa990, "behaviour_1aa990"),
    callee(0x001aab50, "behaviour_1aab50"),
    callee(0x001ab380, "behaviour_1ab380"),
    callee(0x001ab4b0, "behaviour_1ab4b0"),
    callee(0x001ab770, "behaviour_1ab770"),
    callee(0x001ab880, "behaviour_1ab880"),
    callee(0x001abcf0, "behaviour_1abcf0"),
    callee(0x001abfa0, "behaviour_1abfa0"),
    callee(0x001ac010, "behaviour_1ac010"),
    callee(0x001ac270, "behaviour_1ac270"),
    callee(0x001ac300, "behaviour_1ac300"),
    callee(0x001ac430, "behaviour_1ac430"),
    callee(0x001acda0, "behaviour_1acda0"),
    callee(0x001acfd0, "behaviour_1acfd0"),
    callee(0x001ad130, "behaviour_1ad130"),
    callee(0x001ad400, "behaviour_1ad400"),
    callee(0x001ad6a0, "behaviour_1ad6a0"),
    callee(0x001ada70, "behaviour_1ada70"),
    callee(0x001aded0, "behaviour_1aded0"),
    callee(0x001adff0, "behaviour_1adff0"),
    callee(0x001aec30, "behaviour_1aec30"),
    callee(0x001af810, "behaviour_1af810"),
    callee(0x001afb30, "behaviour_1afb30"),
    callee(0x001afcf0, "behaviour_1afcf0"),
    callee(0x001afe50, "behaviour_1afe50"),
    callee(0x001aff10, "behaviour_1aff10"),
    callee(0x001b0020, "behaviour_1b0020"),
    callee(0x001b0110, "behaviour_1b0110"),
    callee(0x001b0710, "actor_get_desired_follow_range"),
    callee(0x001b0ab0, "behaviour_1b0ab0"),
    callee(0x001b1f70, "behaviour_1b1f70"),
    callee(0x001b23c0, "behaviour_1b23c0"),
    callee(0x001b2770, "behaviour_1b2770"),
    callee(0x001b2bb0, "behaviour_1b2bb0"),
    callee(0x001b2e00, "behaviour_1b2e00"),
    callee(0x001b2e80, "behaviour_1b2e80"),
    callee(0x001b3360, "behaviour_1b3360"),
    callee(0x001b3380, "behaviour_1b3380"),
    callee(0x001b3600, "behaviour_1b3600"),
    callee(0x001b36e0, "behaviour_1b36e0"),
    callee(0x001b3880, "behaviour_1b3880"),
    callee(0x001b3a80, "behaviour_1b3a80"),
    callee(0x001b3c60, "behaviour_1b3c60"),
    callee(0x001b3e20, "behaviour_1b3e20"),
    callee(0x001b3fd0, "behaviour_1b3fd0"),
    callee(0x001b4240, "behaviour_1b4240"),
    callee(0x001b4390, "behaviour_1b4390"),
    callee(0x001b5700, "behaviour_1b5700"),
    callee(0x001b57c0, "behaviour_1b57c0"),
    callee(0x001b5c00, "behaviour_1b5c00"),
    callee(0x001b5e00, "behaviour_1b5e00"),
    callee(0x001b5f30, "behaviour_1b5f30"),
    callee(0x001b6070, "pursuit_area_discarded"),
    callee(0x001b6930, "behaviour_1b6930"),
    callee(0x001b6d40, "behaviour_1b6d40"),
    callee(0x001b76d0, "behaviour_1b76d0"),
    callee(0x001b79d0, "behaviour_1b79d0"),
    callee(0x001b7c70, "behaviour_1b7c70"),
    callee(0x001b7cc0, "behaviour_1b7cc0"),
    callee(0x001b8540, "behaviour_1b8540"),
    callee(0x001b85a0, "behaviour_1b85a0"),
    callee(0x001b89d0, "behaviour_1b89d0"),
    callee(0x001b8ae0, "behaviour_1b8ae0"),
    callee(0x001b9190, "vehicle_player_occupant"),
    callee(0x001bc4f0, "behaviour_1bc4f0"),
    callee(0x001bc810, "behaviour_1bc810"),
    callee(0x001bc980, "behaviour_1bc980"),
    callee(0x001bcab0, "behaviour_1bcab0"),
    callee(0x001bcd00, "behaviour_1bcd00"),
    callee(0x001bcee0, "behaviour_1bcee0"),
    callee(0x001bcfd0, "behaviour_1bcfd0"),
    callee(0x001bd230, "behaviour_1bd230"),
    callee(0x001bd350, "behaviour_1bd350"),
    callee(0x001be0b0, "behaviour_1be0b0"),
    callee(0x001be120, "behaviour_1be120"),
    callee(0x001be370, "behaviour_1be370"),
    callee(0x001be630, "behaviour_1be630"),
    callee(0x001be840, "behaviour_1be840"),
    callee(0x001be8f0, "behaviour_1be8f0"),
    callee(0x001bf230, "behaviour_1bf230"),
    callee(0x001bf4e0, "behaviour_1bf4e0"),
    callee(0x001bf5c0, "behaviour_1bf5c0"),
    callee(0x001bfb10, "behaviour_1bfb10"),
    callee(0x001bfc30, "behaviour_1bfc30"),
    callee(0x001bff80, "behaviour_1bff80"),
    callee(0x001c0670, "behaviour_1c0670"),
    callee(0x001c0a30, "behaviour_1c0a30"),
    callee(0x001c1320, "behaviour_1c1320"),
    callee(0x001c15c0, "behaviour_1c15c0"),
    callee(0x001c1730, "behaviour_1c1730"),
    callee(0x001c2130, "behaviour_1c2130"),
    callee(0x001c3770, "havok_object_rebuild"),
    callee(0x001caa40, "ai_get_center_of_mass"),
    callee(0x001df950, "game_allegiance_provoke"),
    callee(0x001e1150, "actor_set_team"),
    callee(0x001e1250, "actor_detach_from_unit"),
    callee(0x001e17d0, "actor_handle_deleted_object"),
    callee(0x001e18f0, "actor_handle_weapon_trade"),
    callee(0x001e1de0, "actor_in_combat"),
    callee(0x001e2030, "actor_has_ranged_weapon"),
    callee(0x001e28b0, "actor_handle_stun"),
    callee(0x001e2990, "actor_erase"),
    callee(0x001e3480, "ai_1e3480"),
    callee(0x001e3a00, "actor_input_sample_position"),
    callee(0x001e4290, "actor_unit_control_boost"),
    getter(0x001e4f90, "character_definition_charge_multi_properties_get", ACTOR),
    getter(0x001e51a0, "ai_1e51a0", ACTOR),
    getter(0x001e5240, "actor_weapon_properties_get", ACTOR),
    callee(0x001e5450, "character_vehicle_properties_get"),
    callee(0x001eb640, "ai_1eb640"),
    callee(0x001ec570, "ai_1ec570"),
    callee(0x001efb40, "collision_model_instance_new"),
    callee(0x001f03e0, "ai_1f03e0"),
    callee(0x001f3190, "ai_1f3190"),
    callee(0x001f34b0, "actor_set_persistent_movement_override"),
    callee(0x001f38c0, "actor_move_update"),
    callee(0x001f4280, "actor_move_halt"),
    callee(0x001f4460, "actor_move_to_point"),
    callee(0x001f46f0, "actor_move_to_firing_position_internal"),
    callee(0x001f57f0, "actor_impulse_submit"),
    callee(0x001f8660, "actor_path_executing"),
    callee(0x001f86a0, "actor_path_clear"),
    callee(0x001f90f0, "actor_path_input_new"),
    callee(0x001f9240, "actor_special_movement_new"),
    callee(0x001fa3a0, "coll_1fa3a0"),
    callee(0x001fa6b0, "path_1fa6b0"),
    callee(0x001fa7f0, "global_pathfinding_data_get"),
    callee(0x001fb7e0, "actor_say"),
    callee(0x001fbac0, "handle_sound"),
    callee(0x001fc210, "actor_handle_bump"),
    callee(0x001fc2f0, "ai_1fc2f0"),
    callee(0x001fc350, "ai_1fc350"),
    callee(0x001fc7e0, "actor_combat_update"),
    callee(0x00200240, "actor_handle_projectile_impact"),
    callee(0x00200930, "squads_initialize"),
    callee(0x00200b30, "squads_initialize_for_new_map"),
    callee(0x00201a50, "squad_remove_vehicle"),
    callee(0x00201c80, "squads_update"),
    callee(0x00203360, "squad_update_status"),
    callee(0x002036c0, "major_upgrade_chance"),
    callee(0x00203900, "squad_consider_major_upgrade"),
    callee(0x00203cc0, "squad_deactivate"),
    callee(0x00203d70, "squad_attach_actor"),
    callee(0x00203ed0, "squad_detach_actor"),
    callee(0x00203f60, "squadless_attach_actor"),
    callee(0x00203fb0, "squadless_detach_actor"),
    callee(0x00204390, "squad_runtime_within_structure_bsp"),
    callee(0x00204ca0, "actor_update_squad_status"),
    callee(0x00204d30, "squad_actor_iterator_new"),
    callee(0x00204ec0, "squad_area_iterator_new"),
    callee(0x00205010, "squad_area_iterator_next"),
    callee(0x00205320, "squads_handle_deleted_unit"),
    callee(0x0020b930, "ai_dialogue_initialize"),
    callee(0x0020b9b0, "ai_dialogue_initialize_for_new_map"),
    callee(0x0020ba60, "ai_dialogue_event"),
    // The dialogue pattern's player weighting (`sim_ai::dialogue::player_weighting`, `x::ai`): it reads the actors and
    // units and fills the actor's weighting cache; the players it reads are the guest's copy, which the row leaves
    // current. The speaker searches (`20d8c0`, `20e460`, `20e720`, `20ea60`, `20ec80`, `20eeb0`) are Rust.
    callee(0x0020e190, "dialogue_player_weighting"),
    callee(0x0020f8b0, "queue_remove_record"),
    callee(0x0020fb30, "ai_dialogue_queue_update"),
    callee(0x0020fe20, "multi_deletion_remove_marked"),
    callee(0x0020ff50, "ai_dialogue_queue_handle_unit_death"),
    callee(0x00210310, "coll_210310"),
    callee(0x00210420, "path_210420"),
    callee(0x00210770, "path_210770"),
    callee(0x00210a30, "game_210a30"),
    callee(0x00210be0, "path_210be0"),
    callee(0x00211640, "ai_handle_creature_delete"),
    callee(0x002551f0, "behaviour_2551f0"),
    callee(0x00256af0, "behaviour_256af0"),
    callee(0x002570f0, "behaviour_2570f0"),
    callee(0x00257d00, "cs_initialize"),
    callee(0x00258600, "cs_remove_all"),
    callee(0x00258660, "cs_actor_update"),
    callee(0x0025a380, "cs_apply_persistent_state"),
    callee(0x0025b9f0, "actor_stimulus_damage"),
    callee(0x0025c050, "actor_stimulus_vehicle_eviction"),
    callee(0x0025c170, "props_initialize"),
    callee(0x0025c3a0, "track_prop_ref"),
    callee(0x0025ccd0, "prop_state_refresh"),
    callee(0x0025d770, "prop_ref_get_acknowledged_by_object_index"),
    callee(0x0025d810, "prop_ref_get_by_object_index"),
    callee(0x00262890, "actor_firing_position_discarded"),
    callee(0x002628f0, "actor_set_current_firing_position"),
    callee(0x00262a30, "firing_position_get_owner"),
    callee(0x00262b40, "firing_position_ref_get_definition"),
    callee(0x00262ba0, "actor_perception_update"),
    callee(0x00263810, "actor_visibility_at_point"),
    callee(0x00263d30, "actor_get_perception_knowledge"),
    callee(0x00264210, "force_prop_position_refresh"),
    callee(0x00265d30, "actor_compute_prop_target_weight"),
    callee(0x00266640, "actor_situation_update"),
    callee(0x00267370, "actor_get_inherent_scariness"),
    callee(0x00267840, "actor_perception_friend_prop_is_attacking"),
    callee(0x00267a80, "actor_perception_aiming_vector_test_blockage"),
    callee(0x00267c50, "actor_emotion_update"),
    callee(0x00268510, "clumps_update"),
    callee(0x00268700, "clump_remove_dead_references"),
    callee(0x00268810, "clump_activate"),
    callee(0x00268840, "clumps_update_state"),
    callee(0x00268c60, "clump_mark_relevance"),
    callee(0x002694d0, "clump_remove_actor"),
    callee(0x00269870, "clump_update_perception"),
    callee(0x0026a210, "clump_refresh_props"),
    callee(0x0026ace0, "clump_create_new_prop_ref"),
    callee(0x0026ae30, "clump_handle_deleted_object"),
    callee(0x0026b230, "clump_get_clump_prop"),
    callee(0x0026b290, "clump_update_behavior_state"),
    callee(0x0026ba40, "clump_prop_found_allow_vocalization"),
    callee(0x0026ba60, "clump_prop_search_allow_vocalization"),
    callee(0x0026bf10, "object_pathfinding_immediate"),
    callee(0x0026bfa0, "object_get_pathfinding_location"),
    callee(0x0026c120, "actor_pathfinding_available"),
    callee(0x0026c240, "prop_find_pathfinding_location_internal"),
    callee(0x0026c2d0, "prop_find_pathfinding_location"),
    callee(0x0026c4e0, "path_26c4e0"),
    callee(0x0026c590, "path_26c590"),
    callee(0x0026ccb0, "path_26ccb0"),
    callee(0x0026d0e0, "sector_index_from_point"),
    callee(0x0026d100, "path_26d100"),
    callee(0x0026d290, "sector_index_from_point_and_sector"),
    callee(0x0026e4b0, "behaviour_26e4b0"),
    callee(0x0026e600, "behaviour_26e600"),
    callee(0x0026e650, "behaviour_26e650"),
    callee(0x0026e6d0, "behaviour_26e6d0"),
    callee(0x0026e710, "behaviour_26e710"),
    callee(0x0026e750, "behaviour_26e750"),
    callee(0x0026e8a0, "behaviour_26e8a0"),
    callee(0x00272020, "path_272020"),
    callee(0x00272740, "path_272740"),
    callee(0x00272810, "path_272810"),
    callee(0x00272af0, "path_272af0"),
    callee(0x0028dab0, "swarm_place"),
    callee(0x0028e090, "actor_attach_swarm"),
    callee(0x0028e2b0, "swarm_kill"),
    callee(0x0028e4b0, "swarm_target_get_info"),
    callee(0x0028f0e0, "swarm_creature_infect"),
    callee(0x0028f290, "swarm_action_execute_command_script"),
    callee(0x0028f8d0, "swarm_input_update"),
    callee(0x0028fa60, "swarm_perception_find_sense_position"),
    callee(0x002900b0, "swarm_creature_moving_jump"),
    callee(0x002902b0, "swarm_spawner_new_at_index"),
    callee(0x00290bf0, "swarm_set_team"),
    callee(0x00292f10, "flocks_initialize_for_new_structure_bsp"),
    callee(0x00292f60, "flocks_dispose_from_old_structure_bsp"),
    callee(0x00293130, "flock_create_creature"),
    callee(0x002938c0, "flock_update_activation_status"),
    callee(0x00293a20, "flock_update_danger"),
    callee(0x00294380, "boid_update"),
    callee(0x00295e60, "environment_objects_fix_runtime_references"),
    callee(0x002960e0, "find_runtime_environment_objects"),
    callee(0x00296600, "actor_look_compute_prop_interest"),
    callee(0x00298370, "actor_look_update"),
    callee(0x0029d6c0, "firing_position_get_normal"),
    callee(0x0029d7b0, "path_29d7b0"),
    callee(0x0029db90, "flight_evaluation_cache_add_area"),
    callee(0x0029e050, "path_3d_available"),
    callee(0x002c0d60, "path_2c0d60"),
    callee(0x002c1fb0, "path_2c1fb0"),
];

/// The addresses of [`TABLE`], for the lift's list of guest functions the Rust bodies call.
pub const ADDRESSES: &[u32] = &{
    let mut out = [0; TABLE.len()];
    let mut i = 0;
    while i < out.len() {
        out[i] = TABLE[i].entry;
        i += 1;
    }
    out
};

#[cfg(test)]
mod tests {
    use super::{ADDRESSES, TABLE};

    #[test]
    fn addresses_are_the_table() {
        let table: Vec<u32> = TABLE.iter().map(|c| c.entry).collect();
        assert_eq!(table, ADDRESSES);
        assert!(table.windows(2).all(|w| w[0] < w[1]), "TABLE is in address order, each once");
    }

    #[test]
    fn the_behaviour_callouts_are_exactly_the_long_descriptor_slots() {
        use std::collections::BTreeSet;

        let Some(path) = lifted::image::xbe_path() else { return };
        let data = std::fs::read(path).unwrap();
        let image = xbe::Xbe::parse(&data).unwrap();
        let word = |address: u32| u32::from_le_bytes(image.bytes_at(address, 4).unwrap().try_into().unwrap());
        let mut slots = BTreeSet::new();
        for i in 0..131 {
            let descriptor = word(0x46eeb8 + i * 4);
            if descriptor == 0 { continue; }
            let kind = word(descriptor) >> 16;
            if kind == 0 { continue; } // A ranking descriptor ends after +0x10.
            for offset in [0x18, 0x1c, 0x24, 0x28, 0x2c, 0x30, 0x34, 0x40, 0x44, 0x48] {
                if kind == 1 && offset > 0x40 { continue; } // Selector count and data.
                let function = word(descriptor + offset);
                if function != 0 { slots.insert(function); }
            }
        }
        // Native callbacks in sim_ai::behaviour::{callbacks, action, joint}.
        for native in [
            0xa5750, 0x1a8380, 0x1a94b0, 0x1aa6e0, 0x1ab2c0, 0x1ab300, 0x1ab3a0, 0x1abd70, 0x1ac090,
            0x1ac360, 0x1ac380, 0x1ad4a0, 0x1ad590, 0x1ae350, 0x1aebd0, 0x1aefc0, 0x1b06f0, 0x1b09b0,
            0x1b0c70, 0x1b1eb0, 0x1b21f0, 0x1b22e0, 0x1b2310, 0x1b2de0, 0x1b3540, 0x1b3ee0, 0x1b4480,
            0x1b4490, 0x1b4f10, 0x1b5790, 0x1b5dd0, 0x1b5fe0, 0x1b68b0, 0x1b68f0, 0x1b7650, 0x1b7770,
            0x1b7850, 0x1b7860, 0x1b8460, 0x1bb530, 0x1bca20, 0x1bcc10, 0x1bcc50, 0x1bce80, 0x1bd1e0,
            0x1bdfd0, 0x1be020, 0x1be1e0, 0x1be6b0, 0x1be9d0, 0x1befd0, 0x1bf360, 0x1bf3d0, 0x1c0230,
            0x1c0430, 0x1c04c0, 0x1c0b60, 0x1c10f0, 0x1c14b0, 0x1c1520, 0x1c1640, 0x1c18f0, 0x1c1990,
            0x1c2120, 0x1c22c0, 0x24dc50, 0x255520, 0x255660, 0x256150, 0x2562c0, 0x256460, 0x2564e0,
            0x256680, 0x256b60, 0x257010, 0x2571e0, 0x257cb0, 0x2dae30,
        ] {
            assert!(slots.remove(&native), "missing native callback {native:#x}");
        }
        let declared: BTreeSet<_> = TABLE.iter().filter(|c| c.name.starts_with("behaviour_")).map(|c| c.entry).collect();
        assert_eq!(slots, declared);
        for entry in sim_ai::behaviour::table::ENTRIES {
            assert!(entry.is_replaces_guest());
            assert!(!ADDRESSES.contains(&entry.addr));
        }
    }

    /// Every Rust source under `sim-ai/src/x`, nested modules (`x/obj/origin.rs`) included, as
    /// its path and text, in path order.
    fn wrapper_sources() -> Vec<(std::path::PathBuf, String)> {
        fn walk(dir: &std::path::Path, out: &mut Vec<(std::path::PathBuf, String)>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    out.push((path, text));
                }
            }
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sim-ai/src/x");
        let mut out = Vec::new();
        walk(&dir, &mut out);
        out.sort_by(|a, b| a.0.cmp(&b.0));
        assert!(out.iter().any(|(p, _)| p.ends_with("mod.rs")), "no sources under {}", dir.display());
        out
    }

    /// The walk reads the top-level wrappers and the nested modules' (`x/obj/origin.rs`).
    #[test]
    fn the_wrapper_sources_include_nested_modules() {
        let paths: Vec<_> = wrapper_sources().into_iter().map(|(p, _)| p).collect();
        assert!(paths.iter().any(|p| p.ends_with("x/ai.rs")), "{paths:?}");
        assert!(paths.iter().any(|p| p.ends_with("x/obj/origin.rs")), "{paths:?}");
    }

    /// The literal addresses the wrappers pass: the first argument after `cx` of any helper
    /// (`call`, `call_mem`, `call_level`, a local helper such as `payload_call`, whatever its
    /// name) and the host's `callout(0x…)`, as (address, path) in source order.
    fn wrapper_addresses() -> Vec<(u32, std::path::PathBuf)> {
        let hex = |rest: &str| {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_hexdigit() || *c == '_').filter(|c| *c != '_').collect();
            u32::from_str_radix(&digits, 16).unwrap()
        };
        let mut out = Vec::new();
        for (path, text) in wrapper_sources() {
            for marker in ["(cx, 0x", "callout(0x"] {
                for (i, _) in text.match_indices(marker) {
                    out.push((hex(&text[i + marker.len()..]), path.clone()));
                }
            }
        }
        out
    }

    /// The scan sees each way a wrapper reaches the guest: the plain, block and level calls,
    /// a local helper's (`f1ec570` through `payload_call`) and a direct host callout
    /// (`unit_set_emotional_state`'s float arguments).
    #[test]
    fn the_wrapper_scan_sees_every_call_form() {
        let found: Vec<u32> = wrapper_addresses().into_iter().map(|(a, _)| a).collect();
        for addr in [0xb8540, 0xb9fc0, 0x11bf30, 0x1ec570, 0x10e9f0, 0xd0e00] {
            assert!(found.contains(&addr), "{addr:#x} not seen: {found:x?}");
        }
    }

    /// Every address a `sim_ai::x` wrapper calls has a row, so no port's callout is skipped as
    /// the row host's gap at run time.
    #[test]
    fn every_wrapper_has_a_row() {
        let missing: Vec<String> = wrapper_addresses()
            .into_iter()
            .filter(|(addr, _)| !ADDRESSES.contains(addr))
            .map(|(addr, path)| format!("{addr:#x} ({})", path.display()))
            .collect();
        assert!(missing.is_empty(), "wrappers call addresses with no TABLE row: {missing:?}");
    }

    /// A wrapper that calls through `call_level` (a callee that touches no store) has a row that
    /// moves no store, and each getter writes none: the seam puts what it reads before it and
    /// reads nothing back after it.
    #[test]
    fn the_level_lookups_move_no_store_and_the_getters_write_none() {
        let mut level = Vec::new();
        for (_, text) in wrapper_sources() {
            for (i, _) in text.match_indices("call_level(cx, 0x") {
                let hex: String = text[i + 17..].chars().take_while(|c| c.is_ascii_hexdigit() || *c == '_').filter(|c| *c != '_').collect();
                level.push(u32::from_str_radix(&hex, 16).unwrap());
            }
        }
        assert!(level.contains(&0x11bf30), "perception's cluster lookup is one: {level:x?}");
        for addr in level {
            let row = TABLE.iter().find(|c| c.entry == addr).expect("a row");
            assert!(row.reads.is_empty() && row.writes.is_empty(), "{} moves a store", row.name);
        }
        for addr in [0xb9dd0, 0xbadc0, 0x1e4f90, 0x1e51a0, 0x1e5240] {
            let row = TABLE.iter().find(|c| c.entry == addr).expect("a row");
            assert!(row.writes.is_empty() && !row.reads.is_empty(), "{} is a getter", row.name);
        }
    }
}
