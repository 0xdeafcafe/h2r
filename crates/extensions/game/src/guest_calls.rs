//! Guest call inventories checked against the boot registration plans.

/// Retail guest targets grouped by the module that calls them.
pub const GUEST_CALL_LISTS: &[(&str, &[u32])] = &[
    ("actor_net::client", crate::actor_net::client::GUEST_CALLS),
    ("actor_net::client::guest", crate::actor_net::client::guest::GUEST_CALLS),
    ("actor_net::creature", crate::actor_net::creature::GUEST_CALLS),
    ("actor_net::creature::definition", crate::actor_net::creature::definition::GUEST_CALLS),
    ("appearance", crate::appearance::GUEST_CALLS),
    ("bot_glue::retail_input::animation", crate::bot_glue::retail_input::animation::GUEST_CALLS),
    ("campaign_menu", crate::campaign_menu::GUEST_CALLS),
    ("campaign_menu::options", crate::campaign_menu::options::GUEST_CALLS),
    ("cheats", crate::cheats::GUEST_CALLS),
    ("clanker_card", crate::clanker_card::GUEST_CALLS),
    ("clankermatch", crate::clankermatch::GUEST_CALLS),
    ("community_variants", crate::community_variants::GUEST_CALLS),
    ("controls_text", crate::controls_text::GUEST_CALLS),
    ("coop_jip", crate::coop_jip::GUEST_CALLS),
    ("coop_live", crate::coop_live::GUEST_CALLS),
    ("coop_players", crate::coop_players::GUEST_CALLS),
    ("coop_players::save", crate::coop_players::save::GUEST_CALLS),
    ("coop_probe", crate::coop_probe::GUEST_CALLS),
    ("custom_games", crate::custom_games::GUEST_CALLS),
    (
        "custom_games::browser_filters::guest",
        crate::custom_games::browser_filters::guest::GUEST_CALLS,
    ),
    ("firefight::guest", crate::firefight::guest::GUEST_CALLS),
    ("firefight::pods", crate::firefight::pods::GUEST_CALLS),
    ("firefight::runtime", crate::firefight::runtime::GUEST_CALLS),
    ("firefight::ship", crate::firefight::ship::GUEST_CALLS),
    ("forge_screens", crate::forge_screens::GUEST_CALLS),
    ("forge_screens::screen", crate::forge_screens::screen::GUEST_CALLS),
    ("game_setup_help", crate::game_setup_help::GUEST_CALLS),
    ("engine::hs_runtime", engine::hs_runtime::GUEST_CALLS),
    ("host_lobby", crate::host_lobby::GUEST_CALLS),
    ("host_lobby::retail", crate::host_lobby::retail::GUEST_CALLS),
    ("hud_kit", crate::hud_kit::GUEST_CALLS),
    ("join_link", crate::join_link::GUEST_CALLS),
    #[cfg(feature = "desktop-runtime")]
    ("keyboard_glue", crate::keyboard_glue::GUEST_CALLS),
    ("lab_takeover", crate::lab_takeover::GUEST_CALLS),
    ("layout_glue", crate::layout_glue::GUEST_CALLS),
    ("list_class", crate::list_class::GUEST_CALLS),
    ("lobby_options", crate::lobby_options::GUEST_CALLS),
    ("lobby_tabs::header", crate::lobby_tabs::header::GUEST_CALLS),
    ("lobby_tabs::switch", crate::lobby_tabs::switch::GUEST_CALLS),
    ("map_copy", crate::map_copy::GUEST_CALLS),
    ("map_select", crate::map_select::GUEST_CALLS),
    ("order_areas", crate::order_areas::GUEST_CALLS),
    ("pause_change_map", crate::pause_change_map::GUEST_CALLS),
    ("pause_change_map::setup", crate::pause_change_map::setup::GUEST_CALLS),
    #[cfg(feature = "rules")]
    ("rules::guest", crate::rules::guest::GUEST_CALLS),
    #[cfg(feature = "rules")]
    ("rules::objectives", crate::rules::objectives::GUEST_CALLS),
    #[cfg(feature = "rules")]
    #[cfg(feature = "rules")]
    ("rules::runtime::work", crate::rules::runtime::work::GUEST_CALLS),
    #[cfg(feature = "rules")]
    ("rules::start_line", crate::rules::start_line::GUEST_CALLS),
    #[cfg(feature = "rules")]
    ("rules::world::audio", crate::rules::world::audio::GUEST_CALLS),
    #[cfg(feature = "rules")]
    ("rules::world::loadout", crate::rules::world::loadout::GUEST_CALLS),
    #[cfg(feature = "rules")]
    ("rules::world::objects", crate::rules::world::objects::GUEST_CALLS),
    #[cfg(feature = "rules")]
    ("rules::world::pick", crate::rules::world::pick::GUEST_CALLS),
    #[cfg(feature = "rules")]
    ("rules::world::vehicles", crate::rules::world::vehicles::GUEST_CALLS),
    ("signin_screen", crate::signin_screen::GUEST_CALLS),
    ("sim_glue::hosted", crate::sim_glue::hosted::GUEST_CALLS),
    ("skulls_custom", crate::skulls_custom::GUEST_CALLS),
    ("skulls_screen", crate::skulls_screen::GUEST_CALLS),
    ("theater_ui::link", crate::theater_ui::link::GUEST_CALLS),
    ("theater_ui::pause_screen", crate::theater_ui::pause_screen::GUEST_CALLS),
    ("tweakers", crate::tweakers::GUEST_CALLS),
    ("ui_back", crate::ui_back::GUEST_CALLS),
    ("ui_kit::card_screen", crate::ui_kit::card_screen::GUEST_CALLS),
    ("ui_kit::dialog_tag", crate::ui_kit::dialog_tag::GUEST_CALLS),
    ("ui_kit::lifecycle", crate::ui_kit::lifecycle::GUEST_CALLS),
    ("ui_kit::picker", crate::ui_kit::picker::GUEST_CALLS),
    ("ui_kit::screen", crate::ui_kit::screen::GUEST_CALLS),
    ("variant_quick::page", crate::variant_quick::page::GUEST_CALLS),
    ("vr_headset", crate::vr_headset::GUEST_CALLS),
];
