//! The remaining lifted callers enter the typed simulation here.
use guest_callback::site::{Family, Site, site};

mod port24;
mod port72;
mod mixed29;
mod mixed30;
mod mixed26;
mod mixed25;
mod mixed01;
mod mixed33;
mod mixed31;
mod mixed24;
mod mixed17;
mod mixed13;
mod mixed09;
mod behavior;
mod channels;
mod collision;
mod hud;
mod leaf03;
mod leaf04;
mod leaf05;
mod leaf07;
mod leaf09;
mod leaf11;
mod leaf13;
mod leaf14;
mod leaf15;
mod leaf17;
mod leaf19;
mod leaf21;
mod leaf23;
mod leaf25;
mod leaf27;
mod leaf29;
mod leaf31;
mod leaf33;
mod leaf34;
mod leaf35;
mod leaf36;
mod leaf37;
mod leaf40;
mod mixed07;
mod mixed12;
mod mixed21;
mod mixed28;
mod movement;
mod payloads;
mod rules;
mod sessions;
mod simulation;

pub static SITES: &[Site] = &[
    site(0x001995a0, 407, 0x47db1cf70aef3331, payloads::pack, &[]),
    site(0x00199740, 319, 0x9d962b92ed1d4a9b, payloads::unpack, &[]),
    site(0x00214ed0, 60, 0x525ca14d5e103f30, port24::cache_file_get_maximum_size, &[]),
    site(0x002ddcc0, 6, 0x2c69e90c0e4b72b5, port24::get_collision_spheres, &[]),
    site(0x00320c24, 34, 0x4b23975ac6aa35ef, port24::unwind_handler, &[]),
    site(0x00320cd1, 33, 0x6c23e63ca25b9f08, port24::nlg_notify1, &[]),
    site(0x00320cda, 24, 0x49f039b8a09feb3d, port24::nlg_notify, &[]),
    site(0x00379650, 21, 0x54d67266bd46f9b4, port24::register_debug_display_factory, &[]),
    site(0x002bd9d0, 131, 0xf2f79903b90c41d6, port72::king_test_trait, &[]),
    site(0x002c02e0, 5, 0x3bdc0f3b12d70a78, port72::territories_test_trait, &[]),
    site(0x0023e400, 89, 0x399322fe63f4ce55, mixed29::input_any_controller_button_down, &[]),
    site(0x00246c60, 108, 0xe58a6d3652dce3cb, mixed29::collision_bsp_physics_fixup, &[]),
    site(0x0024cdaf, 41, 0xa00bd14f82cd7237, mixed30::scripted_hud_messages_clear, &[]),
    site(0x0020f8b0, 88, 0x349c333e858ebcac, mixed26::queue_remove_record, &[]),
    site(0x001f03e0, 111, 0x19c313692a7af549, mixed25::initialize_ground, &[]),
    site(0x001fc2f0, 95, 0xf4e6ec3cced37769, mixed25::initialize_sentinel, &[]),
    site(0x00013d50, 35, 0x74cceb59bdc352df, mixed01::set_dirty_message, &[]),
    site(0x0001c7f0, 32, 0x2e7b570d7ed9aab0, mixed01::release_vertex_shader, &[]),
    site(0x00020e50, 96, 0xf83b4992a7adb83e, mixed01::clear_occlusion, &[]),
    site(0x002797a0, 179, 0x313c8310888c58c6, mixed33::entity_iterator_next, &[]),
    site(0x00263d30, 54, 0x590bd8035bdfa9a3, mixed31::actor_get_perception_knowledge, &[]),
    site(0x0026bf10, 137, 0x6bab75ec42e843a6, mixed31::object_pathfinding_immediate, &[]),
    site(0x001eb5f0, 76, 0xb98da8d0f59f25f3, mixed24::reset_physics_constants, &[]),
    site(0x001ec480, 37, 0xb13b24bb5eabe5d1, mixed24::start_kill_volumes, &[]),
    site(0x001ec4b0, 10, 0x47a97dbc280875a1, mixed24::end_kill_volumes, &[]),
    site(0x0016da90, 58, 0xbcd0017e977c007b, mixed17::model_find_node, &[]),
    site(0x0013e210, 82, 0x542ffc634079bb2d, mixed13::reset_hash_table, &[]),
    site(0x0010f890, 87, 0xeb9b7b7362009c6d, mixed09::unit_animation_is_running_damage_overlay, &[]),
    site(0x00030cd0, 61, 0x9c0e65d188a77ade, leaf03::shadow_buffer_generate, &[]),
    site(0x00030d10, 129, 0x7208b4cf30b55927, leaf03::shadow_buffer_apply, &[]),
    site(0x00030da0, 86, 0x493d379566c34711, leaf03::light_accumulation, &[]),
    site(0x00030e00, 34, 0x9b3b8c2183d035e2, leaf03::light_accumulation_specular, &[]),
    site(0x00048e70, 112, 0xfb35bfd27cef1c52, leaf04::long_ceiling, &[]),
    site(0x00052020, 24, 0x44032e3a54e3c30f, leaf04::screen_quad_vertices, &[]),
    site(0x0005a620, 92, 0xe8c5b088011952b6, sessions::secure_key, &[]),
    site(0x0005b1a0, 54, 0xfc61cc2e61af9af1, sessions::remote_join_data, &[]),
    site(0x0005c1c0, 116, 0xc6b42600ee953f75, sessions::set_round_id, &[]),
    site(0x0005f760, 81, 0x630cb41bf5c5dd13, sessions::peer_by_address, &[]),
    site(0x000632e0, 81, 0x983ea24697bd4c20, sessions::squad_by_nonce, &[]),
    site(0x00064820, 28, 0x37a492043fc3fab9, sessions::set_local_identifier, &[]),
    site(0x00064d30, 60, 0x69f8eb39318cf798, sessions::status_precedes, &[]),
    site(0x00067e10, 22, 0x4c341e806c43f761, simulation::is_authority, &[]),
    site(0x00067eb0, 33, 0x8f51e7c5459bd1a0, simulation::simulation_dispose, &[]),
    site(0x00067fb0, 10, 0xeeb202e295e427ed, simulation::simulation_prepare_to_load_saved_game, &[]),
    site(0x000682c0, 27, 0x7837dadf155fc846, simulation::simulation_aborted, &[]),
    site(0x0006b7e0, 22, 0x0de4a79420eee186, leaf05::online_task_get_type, &[]),
    site(0x0006b800, 129, 0x72c725fe7acb3495, leaf05::online_task_find_by_type_and_controller, &[]),
    site(0x0006b890, 124, 0x53ee336648a0e87a, leaf05::online_task_count_by_type_and_controller, &[]),
    site(0x0006b910, 64, 0x8296a90f1a56c120, leaf05::online_task_try_and_get, &[]),
    site(0x00074a60, 63, 0xe8caa85ce44ebfdc, leaf07::set_maximum_statistic, &[]),
    site(0x00075800, 100, 0x685e9eea35d2630a, sessions::session_by_identifier, &[]),
    site(0x00075910, 23, 0x0804cc0287e1cf77, channels::simulation_is_authority, &[]),
    site(0x00075930, 52, 0xf5283b6bbe21ca97, channels::get_remote_address, &[]),
    site(0x00075a90, 82, 0xc6119c5066ff258e, channels::set_owner_secure_key, &[]),
    site(0x00075ce0, 67, 0xb9b8cca1faf214e7, channels::observer_channel_find_by_network_channel, &[]),
    site(0x00076640, 40, 0xff85398f5261552d, channels::notify_channel_packet_received, &[]),
    site(0x00078a90, 36, 0xf3446358663ccf90, channels::stream_expansion_compare_candidates, &[]),
    site(0x00081310, 118, 0xca35c89e7d810679, sessions::reset_network_link, &[]),
    site(0x00081410, 35, 0xe4bfa084c88952a8, sessions::connection_lost, &[]),
    site(0x000814c0, 35, 0xd826d2cecf1df2d5, sessions::message_queue_lost, &[]),
    site(0x000814f0, 96, 0x580c825b98598be1, sessions::reset_simulation_world, &[]),
    site(0x00081550, 60, 0x7bfaa4d5790e54ba, sessions::reset_simulation_view, &[]),
    site(0x00082240, 398, 0xd4d4c4f4e8151f62, simulation::simulation_game_register_types, &[]),
    site(0x000880b0, 93, 0x93b32c5f0bcfc8ab, channels::valid_channel_flags, &[]),
    site(0x00088fd0, 36, 0x106524e3fb85e9e8, channels::get_connection_window_size_bytes, &[]),
    site(0x00089000, 42, 0x39c8488562725d3f, channels::get_connection_window_size_packets, &[]),
    site(0x00089030, 50, 0x1beb7d999f1d51c7, channels::get_connection_safe_sequence_range_remaining, &[]),
    site(0x00089070, 53, 0x8dc5ac4286f46456, channels::get_message_space_available, &[]),
    site(0x0008b760, 136, 0xb6bfd6b554856560, leaf09::initialize_control_view, &[]),
    site(0x0008b870, 26, 0x89ae16af7a77659e, leaf09::control_has_data, &[]),
    site(0x0008bbc0, 10, 0x285bf1556064d913, leaf09::write_packet_terminator, &[]),
    site(0x0008ca50, 25, 0x960c9bbd6b7aaaf2, leaf09::daily_message_ready, &[]),
    site(0x0008cc00, 31, 0x82a1c23cbe9fb091, leaf09::initialize_match_faq, &[]),
    site(0x0008cf80, 81, 0x303f37724eb4fe77, leaf09::friend_state_from_presence, &[]),
    site(0x0008d770, 71, 0x58a7729ff36ba69c, leaf09::register_transport_listener, &[]),
    site(0x0008e1e0, 40, 0xd9461d99cb84c12c, sessions::free_storage_request, &[]),
    site(0x0008e210, 47, 0x9bc8ed9153737494, sessions::clear_storage_queue, &[]),
    site(0x000936c0, 110, 0x44daea1d6790a27c, channels::compute_size_on_wire, &[]),
    site(0x00095dc0, 45, 0xb85763cd931b9aea, channels::has_data_to_transmit, &[]),
    site(0x000966d0, 59, 0x8ad75d4cbb272805, channels::get_outgoing_packet, &[]),
    site(0x00096810, 65, 0x30ba09008b3d944c, channels::notify_packet_sent, &[]),
    site(0x000979f0, 64, 0x3cade1f48bdbfbd4, leaf11::telemetry_entity_deletion, &[]),
    site(0x00097a70, 6, 0x0bb4752db90128f7, leaf11::scheduler_required_space, &[]),
    site(0x00097a80, 44, 0x735959e23ad1b72f, leaf11::compare_replication_requests, &[]),
    site(0x000980d0, 73, 0x0ea08540f598a879, leaf11::entity_view_set_dirty, &[]),
    site(0x00098120, 47, 0x9a06bb11f92154ba, leaf11::entity_view_has_pending, &[]),
    site(0x000a09b0, 57, 0x20b1f30c5ebcdde2, leaf13::object_required_to_join, &[]),
    site(0x000a3c70, 92, 0xa11ae317b41ec9ff, leaf13::rotate_turret_indices, &[]),
    site(0x000a3d60, 74, 0x63882b814146c555, leaf13::build_object_creation_data, &[]),
    site(0x000ada90, 31, 0xcfcc5ec1c730f81b, leaf14::compare_time_synchronize, &[]),
    site(0x000b3cf0, 62, 0xe1e4fe335b48cab5, leaf14::static_string_length, &[]),
    site(0x000b4a20, 31, 0x3ee4cb8437aedd0d, leaf14::online_error_condition, &[]),
    site(0x000b4a40, 67, 0x3b659cbe82dd248a, leaf14::reported_attributes, &[]),
    site(0x000b4a90, 232, 0x97337d0e7081bd9a, leaf14::search_parameters, &[]),
    site(0x000b4b80, 455, 0x92f8b830dacb64c5, leaf14::session_attributes, &[]),
    site(0x000b4da0, 71, 0xd9eaa056f2e87de3, leaf14::platform_socket_option, &[]),
    site(0x000b5470, 239, 0x2ef6d05371707ccf, leaf14::socket_address, &[]),
    site(0x000b5560, 232, 0x3678ee6cc67a4b37, leaf14::transport_address, &[]),
    site(0x000c4210, 54, 0x5e198f19336628be, leaf15::liquid_arc_state, &[]),
    site(0x000c4250, 47, 0xc02009f325050d0d, leaf15::liquid_object_index, &[]),
    site(0x000d4e20, 11, 0x30245569148ce96b, mixed07::reset_placement_state, &[]),
    site(0x0010a0b0, 50, 0x95e5df577e8c3feb, leaf15::scenery_lightmapping_policy, &[]),
    site(0x00121060, 50, 0x1e2ed2669da76239, leaf17::set_campaign_difficulty, &[]),
    site(0x001210a0, 28, 0xc13d274fcde64df3, leaf17::get_campaign_difficulty, &[]),
    site(0x001210c0, 50, 0xd438d124124713fd, leaf17::set_coop_difficulty, &[]),
    site(0x00121220, 87, 0x57726471412cb559, leaf17::create_default_preferences, &[]),
    site(0x001249d0, 26, 0x0b2b186615e269ab, leaf17::get_gamepad_type, &[]),
    site(0x00124a40, 96, 0x106395956fda5503, leaf17::set_gamepad_rumble, &[]),
    site(0x00134950, 46, 0x09ff936f15bd2690, leaf19::compare_region_cluster_indices, &[]),
    site(0x00134de0, 22, 0xba5c11fceb2a492b, mixed12::reset_screen_interpolators, &[]),
    site(0x001392a9, 28, 0xac5fa97fcb29314a, leaf19::get_global_hud_fade, &[]),
    site(0x00146650, 9, 0x7dd55f30c694fed3, leaf21::game_time_get, &[]),
    site(0x0018eea0, 16, 0x4a776db9f3342d50, leaf23::map_memory_configuration_is_online_campaign, &[]),
    site(0x001a1c8e, 39, 0x6b14d39378f6ad9a, hud::add_non_player_object, &[]),
    site(0x001a3269, 43, 0xc6227a148d2ffe91, mixed21::driver_clan, &[]),
    site(0x001bdd70, 262, 0x84598a7e70243700, behavior::vehicle_flip_control, &[]),
    site(0x001c2460, 32, 0xf4df40692e7bc41e, leaf25::get_character_shape, &[]),
    site(0x001c5e10, 111, 0xcc373c804cca8c01, leaf25::load_game_variant, &[]),
    site(0x001c5e80, 74, 0x2deb93b362c2a2c9, leaf25::load_player_appearance, &[]),
    site(0x001c61c0, 72, 0x5ded16c481375e50, leaf25::load_controller_settings, &[]),
    site(0x001ddda0, 110, 0x4435f60af62f8059, collision::surface_polygon, &[]),
    site(0x001dfaa0, 50, 0x7db3ab58c50882db, leaf27::set_allegiance_flag, &[]),
    site(0x001e3480, 86, 0x8c3b41f5842774c1, leaf27::actor_index_from_object, &[]),
    site(0x001ec3f0, 41, 0xbc3594ee7ca09b2f, leaf27::update_melee_animation, &[]),
    site(0x001efbd0, 197, 0x5d992a0fef40e636, collision::bsp_iterator_new, &[]),
    site(0x001efca0, 220, 0xd818ee270dcd79b1, collision::bsp_iterator_next, &[]),
    site(0x00210e20, 89, 0x56c73de0fa83a4fc, leaf29::deactivate_no_way_portals, &[]),
    site(0x00217c20, 17, 0x93d9964024a6602d, leaf29::dispose_input, &[]),
    site(0x00218420, 120, 0xab2f4320ccff43af, leaf29::default_gamepad_preferences, &[]),
    site(0x00218510, 183, 0xef9e685a3413b3db, leaf29::aircraft_pilot, &[]),
    site(0x0022ca70, 135, 0x32ff488e146702a8, leaf31::runtime_pool_synopsis, &[]),
    site(0x0022cbd0, 91, 0x75f66e5b4380f6fb, leaf31::second_overflow_pool_usage, &[]),
    site(0x0022cc30, 94, 0x5bedcb5cd863b8b6, leaf31::overflow_pool_usage, &[]),
    site(0x002323ab, 12, 0x7495b5ad124949c6, mixed28::confirm_save_and_exit, &[]),
    site(0x0023ecd0, 81, 0x9daded21b6a73cda, leaf33::rasterizer_particle_group_setup, &[]),
    site(0x00244bb0, 48, 0x9d33e59fcee46454, collision::instance_child, &[]),
    site(0x0024b5bc, 49, 0x9ae0335bcbc7fcf5, leaf33::static_string_is_equal, &[]),
    site(0x0024cd7a, 53, 0xcd9609e7cd6ba2c5, hud::compare_messages, &[]),
    site(0x0024dd40, 7, 0xde69de1e89675934, rules::time_left_in_ticks, &[]),
    site(0x0024dd70, 18, 0x839eb267c31c46c8, rules::team_is_enemy, &[]),
    site(0x0024dda0, 80, 0x160b0c54f2a43905, rules::test_trait, &[]),
    site(0x0024de40, 13, 0x36645e5c291831e5, rules::player_state_index, &[]),
    site(0x0024de50, 40, 0x9d4d646b1564ce22, rules::build_player_baseline, &[]),
    site(0x0024e320, 58, 0xc60f445746ef543d, rules::build_global_baseline, &[]),
    site(0x0024e554, 75, 0x6e7ee0e9088e470d, leaf33::waypoint_group_cares_about_occlusion, &[]),
    site(0x00258cc0, 44, 0x31cf5e4ec3e36042, leaf34::reset_individual_control, &[]),
    site(0x0025c4e0, 138, 0x5cee9493acfb776c, leaf34::reset_prop_search, &[]),
    site(0x0026f2d0, 132, 0xad4fac71d8a8658c, movement::ai_hint_hoist_range_valid, &[]),
    site(0x0026f360, 129, 0x71d9896baae29af2, movement::ai_hint_vault_range_valid, &[]),
    site(0x0026f8f0, 57, 0xd95c35bbfef72b31, movement::ai_hint_marker_valid, &[]),
    site(0x00270600, 63, 0x16bda87cdb86a164, movement::path_error_info_contains_link, &[]),
    site(0x00278a70, 103, 0xf164933d4fc05a70, leaf34::leave_broad_phase_border, &[]),
    site(0x00295970, 69, 0x7209c90467305e89, leaf35::gravemind_initialize_for_new_map, &[]),
    site(0x002b419f, 29, 0x0c8745570b45df3c, leaf36::get_message_summaries, &[]),
    site(0x002ba65f, 7, 0xbd3e951b2f38498c, leaf36::get_list_item_array, &[]),
    site(0x002bc1a0, 14, 0x1797d4097cd517c7, leaf36::test_flag, &[]),
    site(0x002c0d00, 95, 0x72669d0d1e23e4e5, movement::obstacles_add_disc, &[]),
    site(0x002cac1a, 299, 0xc31dd5ae10573d24, leaf37::custom_game_profile_loader, &[]),
    site(0x002d5809, 10, 0x407dd3832f3b0c3f, leaf40::section_size, &[]),
    site(0x002d6c00, 4, 0xe6fee5abd6a89cd2, leaf40::lowest_set_bit, &[]),
];

pub static FAMILY: Family = Family {
    feature: "host:simulation_boundary",
    name: "Simulation boundary",
    sites: SITES,
    callees: &[],
    references: &[0x3726f0],
};
