//! The remaining lifted callers enter the typed simulation here.
use guest_callback::site::{Family, Site, site};

mod behavior;
mod channels;
mod hud;
mod movement;
mod rules;
mod sessions;
mod simulation;

pub static SITES: &[Site] = &[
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
    site(0x0008e1e0, 40, 0xd9461d99cb84c12c, sessions::free_storage_request, &[]),
    site(0x0008e210, 47, 0x9bc8ed9153737494, sessions::clear_storage_queue, &[]),
    site(0x000936c0, 110, 0x44daea1d6790a27c, channels::compute_size_on_wire, &[]),
    site(0x00095dc0, 45, 0xb85763cd931b9aea, channels::has_data_to_transmit, &[]),
    site(0x000966d0, 59, 0x8ad75d4cbb272805, channels::get_outgoing_packet, &[]),
    site(0x00096810, 65, 0x30ba09008b3d944c, channels::notify_packet_sent, &[]),
    site(0x001a1c8e, 39, 0x6b14d39378f6ad9a, hud::add_non_player_object, &[]),
    site(0x001bdd70, 262, 0x84598a7e70243700, behavior::vehicle_flip_control, &[]),
    site(0x0024cd7a, 53, 0xcd9609e7cd6ba2c5, hud::compare_messages, &[]),
    site(0x0024dd40, 7, 0xde69de1e89675934, rules::time_left_in_ticks, &[]),
    site(0x0024dd70, 18, 0x839eb267c31c46c8, rules::team_is_enemy, &[]),
    site(0x0024dda0, 80, 0x160b0c54f2a43905, rules::test_trait, &[]),
    site(0x0024de40, 13, 0x36645e5c291831e5, rules::player_state_index, &[]),
    site(0x0024de50, 40, 0x9d4d646b1564ce22, rules::build_player_baseline, &[]),
    site(0x0024e320, 58, 0xc60f445746ef543d, rules::build_global_baseline, &[]),
    site(0x0026f2d0, 132, 0xad4fac71d8a8658c, movement::ai_hint_hoist_range_valid, &[]),
    site(0x0026f360, 129, 0x71d9896baae29af2, movement::ai_hint_vault_range_valid, &[]),
    site(0x0026f8f0, 57, 0xd95c35bbfef72b31, movement::ai_hint_marker_valid, &[]),
    site(0x00270600, 63, 0x16bda87cdb86a164, movement::path_error_info_contains_link, &[]),
    site(0x002c0d00, 95, 0x72669d0d1e23e4e5, movement::obstacles_add_disc, &[]),
];

pub static FAMILY: Family = Family {
    feature: "host:simulation_boundary",
    name: "Simulation boundary",
    sites: SITES,
    callees: &[],
    references: &[],
};
