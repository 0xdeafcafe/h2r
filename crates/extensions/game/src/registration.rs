//! Boot's feature registration, in one place a test can call.
//!
//! It lives in `game`, beside the features it adds, so boot and the
//! browser's runtime build the plan from the same functions (`crate::plan`,
//! docs/apps/web-runtime/web-runtime.md, "The feature plan"); boot re-exports it as
//! `boot::registration` with the plan's checks
//! (`crates/apps/boot/src/registration/`).
//!
//! Boot's `run_hosted_with_live` builds the feature
//! plan from a registry that many installs add to. Two features that hook
//! the same point with no order between them make the plan refuse, and the
//! game stops at boot (docs/hooking/hooks/feature-engine.md, "Hook ordering").
//! Every `features.add` and `install` call lives in [`register_core`] and
//! [`register_late`], in the order boot always made them; boot calls both,
//! with its host-only work (the window, audio, input) between them, and the
//! tests below call both with test inputs and build the plan. A feature added
//! to either function is in the plan the tests build, so an unordered clash
//! fails `cargo test` instead of the game.
//!
//! Host-only pieces (the Live HLE, the input and the agent's socket) come in through the inputs and are `None` in a
//! test unless a test supplies a stand-in.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Context;
use runtime::Runtime;

use crate::run_plan::{compiled_render_hooks, register_telemetry};

use crate::{
    agent_glue, agent_methods, aim_assist, bot_glue, campaign_menu, cheats, clankers, coop_probe, custom_games,
    game_setup_help, h1_options, h1_options_row, head_look_glue, health, hud, hud_swap, layout_glue, level_boot, lockstep_glue, match_sun,
    intro_hold, map_copy, map_select, map_slots, precision, signin_screen, skulls, skulls_custom, skulls_menu,
    skulls_mp, snapshot_probe, telemetry, touch_glue, ui, ui_back, ui_watch, variant_ext, variant_page, variant_teams, variant_weapons, xapi_glue,
};

/// Registers the leaf features' screens with the kit's registry
/// (`crate::ui_kit::screens::register`), so the kit names none of them.
/// [`register_core_film`] calls it before any screen is looked up.
pub fn register_screens() {
    crate::theater_ui::register_screens();
    crate::forge_screens::register_screens();
}


/// Puts the frame writer where the render glue and the presents ask for it
/// (`crate::frame_sink`). [`register_core_film`] calls it before the first
/// present.
#[cfg(feature = "gpu")]
pub fn register_frame_sink() {
    struct Writer;
    impl crate::frame_sink::FrameSink for Writer {
        fn readback(&self, n: u64) -> Option<native_render::Readback> {
            crate::frame_writer::readback(n)
        }
        fn present(&self, n: u64) {
            crate::frame_writer::present(n);
        }
    }
    crate::frame_sink::set_sink(&Writer);
}

/// Points the script builtins `sun_set`, `sun_sweep`, `sun_strength`,
/// `sun_reset` and the `time_of_day_*` ones (the clock `sun.time` and
/// `sun.time.speed` drive) and `cloud_cover_set`/`cloud_cover_fade`
/// (`native_render::cloud_cover`) and the `render_exposure` ones
/// (`native_render::scripted_exposure`) and the `film_light` ones
/// (`native_render::film_lights`) at the render-only live sun (`native_render::sun_live`;
/// docs/formats/hs/haloscript.md, "Host builtins"). Script angles are
/// degrees; the live sun's are radians. Nothing here reaches sim state.
#[cfg(feature = "gpu")]
pub fn register_sun_hook() {
    use engine::hs_runtime::render_calls::{SunCall, set_sun_hook, set_time_hook};
    use native_render::sun_live;
    set_sun_hook(|call| match call {
        SunCall::Set { yaw, pitch } => sun_live::set(yaw.to_radians(), pitch.to_radians()),
        SunCall::Sweep { from, to, seconds } => sun_live::sweep(from.to_radians(), to.to_radians(), seconds),
        SunCall::Strength(scale) => sun_live::set_scale(scale),
        SunCall::Reset => sun_live::reset(),
        SunCall::TimeSet(hours) => sun_live::set_time(hours),
        SunCall::TimeSpeed(speed) => sun_live::set_speed(speed),
        SunCall::TimeFade { hours, seconds } => sun_live::fade_time(hours, seconds),
        SunCall::CoverSet(coverage) => native_render::cloud_cover::set(coverage),
        SunCall::CoverFade { coverage, seconds } => native_render::cloud_cover::fade(coverage, seconds),
        SunCall::Exposure { stops, seconds } => native_render::scripted_exposure::set(stops, seconds),
        SunCall::ExposureRelease(seconds) => native_render::scripted_exposure::release(seconds),
        SunCall::FilmLights(darker) => native_render::film_lights::set(darker),
        SunCall::FilmKeep { object, share } => native_render::film_lights::keep(object, share),
        SunCall::FilmLamp { object, toward, color } => {
            native_render::film_lights::add(object, native_render::film_lights::Lamp { toward, color });
        }
    });
    set_time_hook(sun_live::time_now);
}

/// Puts each mode's functions where core asks for them, so core names no
/// mode (`crate::mode_hooks`, `crate::forge_view`). Each block is beside
/// where the mode installs: Firefight at `install_with`, the Superbounce
/// mode at its `install`, the Forge at `forge_glue::install` (the plan's)
/// and Theater's film with Local Forge. [`register_core_film`] calls it
/// before any feature runs.
pub fn register_mode_hooks() {
    use crate::mode_hooks as mh;
    // Firefight and the rules runtime's census (`game_rules::register_mode_hooks`).
    #[cfg(feature = "rules")]
    game_rules::register_mode_hooks();
    // The Superbounce mode and its verifier (`crate::superbounce_mode::install`).
    mh::set_superbounce(mh::Superbounce {
        pogo_impact: crate::superbounce_mode::pogo_impact,
        collect_awards: crate::superbounce_mode::collect_awards,
        take_awards: crate::superbounce_mode::take_awards,
        keep_waypoint_inset: |mem| {
            let on = crate::superbounce_mode::hud_state().is_some();
            crate::superbounce_readout::keep_waypoint_inset(mem, on);
        },
        verify_calls: crate::superbounce_verify::calls,
    });
    // Local Forge (`crate::forge_glue::install`) and Theater's film of its
    // monitors (`crate::theater::forge_film`).
    mh::set_forge(mh::Forge { staged_nav: crate::forge_glue::nav::staged });
    crate::forge_view::set_monitor(crate::forge_controls::monitor);
    crate::forge_view::set_pieces(crate::forge_view::Pieces {
        active: crate::forge_glue::pieces_world::active,
        published: crate::forge_glue::pieces_world::published,
    });
    #[cfg(feature = "gpu")]
    crate::forge_view::set_render(crate::forge_view::Render {
        hud_biped: crate::forge_controls::hud_biped,
        parked: crate::forge_controls::parked,
        appearance_view: crate::monitor_model::gpu::appearance_view,
        dev_model_path: crate::forge_glue::dev_view::dev_model_path,
        placement_ghost: crate::forge_glue::placement_ghost,
    });
    crate::forge_view::set_film(crate::forge_view::Film {
        active: crate::theater::forge_film::active,
        draws: |bodies, rgb| crate::theater::forge_film::draws(bodies, rgb),
    });
}

/// What the rows that open Theater's Films page call: core names no Theater.
fn films_opener(theater: Option<&crate::theater_ui::Theater>) -> Option<crate::mode_hooks::OpenFilms> {
    theater.cloned().map(|t| -> crate::mode_hooks::OpenFilms { Arc::new(move |controller, player| t.open(controller, player)) })
}

/// The light host's switch defaults.
pub fn profile_switches(mut switches: hooks::Switches, light: bool) -> hooks::Switches {
    if light {
        // The lobby's background map copy, several steps a frame
        // (docs/runtime/cache-slots.md, "Copy speed on the loading screen");
        // `-map-copy.lobby` is its A/B arm.
        let lobby = switches.feature(map_copy::LOBBY, true);
        switches = switches.with(map_copy::LOBBY, lobby);
    }
    switches
}

/// The light profile requires a headless backend and the clock-only DirectSound shim.
pub fn register_viewer_skips(
    features: &mut hooks::Registry,
    host_light: bool,
) -> anyhow::Result<()> {
    if host_light {
        // The map status poll memo (docs/runtime/cache-slots.md, "The status poll").
        features
            .add(&sim_bridge::sim_status_poll::StatusPoll)
            .map_err(anyhow::Error::msg)?;
    }
    Ok(())
}

/// What [`register_core`] needs: the registrations up to the touch glue.
pub struct CoreInputs<'a> {
    pub games: &'a [&'a dyn crate::GameFeatures],
    pub rt: &'a Arc<Runtime>,
    /// The telemetry configuration, or why there is none.
    pub telemetry: Result<telemetry::TelemetryConfig, String>,
    /// The mounted VFS, when there is one (map slots, our skulls' map reads).
    pub vfs: Option<Arc<Mutex<vfs::Vfs>>>,
    /// The Video screen's model (a settings store's, else none).
    pub model: Option<Arc<ui::Model>>,
    pub theater: Option<crate::theater_ui::Theater>,
    pub campaigns: Option<Arc<crate::campaigns::State>>,
    pub settings: Option<Arc<settings::Store>>,
    pub live: Option<Arc<live_hle::Hle>>,
    pub data_root: &'a Path,
    pub packages: &'a Path,
    pub level: Option<level_boot::Request>,
    /// A player run with a renderer can open the campaign loading widget.
    pub show_campaign_loading: bool,
    /// Use the saved local profile on a direct player campaign launch.
    pub level_local_profile: bool,
    /// `H2_PERF_FROM=level`: wait for the level-loaded mark.
    pub perf_level: bool,
    /// Install bots and the Clankers page (requires XAPI pads).
    pub bots: bool,
}

/// What [`register_core`] decided, for the install lines after the plan.
pub struct Core {
    pub editor_sources: Option<Arc<crate::loaded_map::EditorSources>>,
    pub telemetry: Option<Arc<telemetry::Telemetry>>,
    pub ui_navigation: Arc<ui_back::Navigation>,
    pub skulls: Option<Arc<skulls::Tracker>>,
    pub skulls_mp_on: bool,
    pub skulls_custom_on: bool,
    pub health_on: bool,
    /// The bots are installed (their nav meshes may be built at boot).
    pub bots_on: bool,
    /// The slot-17 probe was selected for this plan.
    pub creature_probe: bool,
}

/// A boot without the player's own features (`register_core_film`'s
/// `non_player`: the Custom Game Browser's filters, a link joined with no
/// film): a light host, a sim, or a film that turns them off. With a film
/// the header decides, never whether this boot records or replays it, so a
/// recording and its replay plan the same hooks
/// (docs/live/film/film-format.md, "Recording every game").
pub fn non_player(
    film: Option<&crate::theater::Session>,
    replaying: bool,
    host_light: bool,
    sim: bool,
) -> bool {
    host_light
        || sim
        || match film {
            Some(film) => !film.player_features(),
            None => replaying,
        }
}

/// Local Forge's hooks and controls (`forge_glue::install`): on unless
/// `-forge`, a light host or lockstep. With a film the header decides as
/// in [`non_player`]: a default recording and its replay both plan Forge,
/// any other film neither.
pub fn local_forge(
    switches: &hooks::Switches,
    film: Option<&crate::theater::Session>,
    replaying: bool,
    host_light: bool,
    lockstep: bool,
) -> bool {
    switches.feature(crate::forge_glue::FEATURE, true)
        && !host_light
        && !lockstep
        && match film {
            Some(film) => film.player_features(),
            None => !replaying,
        }
}

/// What decides the lab takeover ([`lab_takeover`]).
#[derive(Clone, Copy, Debug)]
pub struct TakeoverInputs {
    /// The boot has a window (or a Theater observer window).
    pub window: bool,
    /// The guest's own D3D draws.
    pub d3d: bool,
    /// XAPI pads are in.
    pub xapi: bool,
    pub lockstep: bool,
    pub host_light: bool,
    pub sim: bool,
    /// Theater's playback child.
    pub replaying: bool,
}

/// The lab takeover (`lab_takeover`, docs/apps/cli/lab.md, "Player consent
/// before a job"): whether a boot plans its dialog's hooks, and whether it
/// takes a lab's request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Takeover {
    pub plan: bool,
    pub accept: bool,
}

/// A game drawn by its own D3D with XAPI pads, outside lockstep, the light
/// host and the sim, plans the dialog with or without a window and whether
/// it records or plays a film. A film's replay installs its recording's
/// simulation hooks (`theater::compatibility`'s hook digest): the
/// recording is a windowed game, and its replay is Theater's child, with a
/// window or none. Only a windowed game that is not a replay takes a
/// request, so the dialog never opens in a replay; its hooks act on a
/// request only.
pub fn lab_takeover(i: TakeoverInputs) -> Takeover {
    let plan = i.d3d && i.xapi && !i.lockstep && !i.host_light && !i.sim;
    Takeover {
        plan,
        accept: plan && i.window && !i.replaying,
    }
}

/// Registers everything from the telemetry hooks to the touch glue.
pub fn register_core(features: &mut hooks::Registry, i: CoreInputs<'_>) -> anyhow::Result<Core> {
    register_core_film(features, i, None, false, None)
}

pub fn register_core_film(
    features: &mut hooks::Registry,
    i: CoreInputs<'_>,
    film: Option<Arc<crate::theater::Session>>,
    non_player: bool,
    editor: Option<vfs::MapRebind>,
) -> anyhow::Result<Core> {
    let sources = editor.zip(i.vfs.as_ref()).map(|(handle, vfs)| {
        Arc::new(crate::loaded_map::EditorSources::new(vfs, handle))
    });
    register_screens();
    register_mode_hooks();
    #[cfg(feature = "gpu")]
    register_frame_sink();
    // render.frame's recorder, render.capture and the clip, where core's
    // presents and tick marks call them (`crate::capture_hooks`).
    crate::render_agent::install_hooks();
    #[cfg(feature = "gpu")]
    register_sun_hook();
    let rt: &Runtime = i.rt;
    // These runtime overrides are installed outside the hook plan, but
    // their guest callees must be visible to the image lift.
    features
        .add(&crate::community_variants::GuestCalls)
        .map_err(|e| anyhow::anyhow!("community variant guest calls: {e}"))?;
    #[cfg(feature = "desktop-runtime")]
    features
        .add(&crate::keyboard_glue::GuestCalls)
        .map_err(|e| anyhow::anyhow!("keyboard guest calls: {e}"))?;
    // A film turns the player features below off while it records and
    // when it plays back, so both run the same plan. A player session's
    // default recording, and its replay, keep them on
    // (theater::autorecord, docs/live/film/film-format.md "Recording every game").
    let features_off = film.as_ref().is_some_and(|f| !f.player_features());
    // The grown tag arena (docs/formats/map/map-format.md, "The tag arena"):
    // every boot, since maps built for it may need its room.
    features
        .add(&crate::tag_arena::TagArena)
        .map_err(|e| anyhow::anyhow!("tag-arena: {e}"))?;
    // The multiplayer map list's guest arrays hold a list grown past
    // retail's 50 (docs/extensions/game/map-select.md, "The slot list"):
    // every boot, since the list grows for every offer.
    features
        .add(&crate::list_slots::ListSlots)
        .map_err(|e| anyhow::anyhow!("map-list-slots: {e}"))?;
    let creature_probe = features
        .add(&crate::actor_net::creature::CreatureProbe)
        .map_err(|e| anyhow::anyhow!("creature-probe: {e}"))?;
    let replication_version = live_proto::replication::local(creature_probe);
    if film.as_ref().is_none_or(|film| film.uses_replication_admission()) {
        let admission = features
            .add(&crate::replication_admission::ReplicationAdmission::new(replication_version))
            .map_err(|e| anyhow::anyhow!("replication admission: {e}"))?;
        anyhow::ensure!(admission, "replication admission must be enabled");
        if let Some(live) = &i.live {
            live.set_replication_version(replication_version);
        }
    } else {
        anyhow::ensure!(!creature_probe, "creature probe requires replication admission");
    }
    let config = i.telemetry.unwrap_or_else(|error| {
        eprintln!("live telemetry transport disabled: {error}");
        telemetry::TelemetryConfig::default()
    });
    let film_session = film.clone().map(|f| f as Arc<dyn crate::theater_api::FilmSession>);
    let telemetry = register_telemetry(features, &config, film_session.as_ref())?;
    let link = Arc::new(crate::actor_net_link::HostLink::default());
    let reset = Arc::clone(&link);
    let live = i.live.clone();
    let inbox = i.live.clone();
    let capture = crate::actor_net::Capture::new(
        move |m, tick, host| {
            let result = link.post_tick(live.as_deref(), tick, |peer, budget, request_key| {
                // P3 leaves controls off. Tunnel peer IDs are connection IDs.
                match host.schedule(budget, None, request_key) {
                    Ok(packet) => packet,
                    Err(error) => {
                        eprintln!("actor-net: scheduling peer {peer} at tick {tick}: {error}");
                        None
                    }
                }
            });
            if let Err(error) = result {
                eprintln!("actor-net: sending host tick {tick}: {error}");
            }
            // The picks a client's players made, back up the channel into
            // the host's VM (docs/formats/rules/rules-world-api.md, "Pickers").
            #[cfg(feature = "rules")]
            for (bytes, seats) in crate::actor_net_link::take_picks(live.as_deref(), m) {
                crate::actor_net::pick::receive(&bytes, &seats);
            }
            // actors.net's view of each peer's budget.
            crate::actor_net::report::publish_host(tick, link.peers());
        },
        move || reset.reset(),
    )
    // A distributed client's half: drain the tunnel's actor inbox before
    // the tick and ask the host for a key when the replica needs one
    // (docs/live/actor-net/ai-networking.md, "On a client, each tick").
    .with_client(move |client, tick| {
        crate::actor_net_link::pre_tick(inbox.as_deref(), |packet| {
            client.receive(&packet, tick);
        });
        if client.take_key_request() && !crate::actor_net_link::request_key(inbox.as_deref()) {
            eprintln!("actor-net: tick {tick}: no actor tunnel to ask the host for a key");
        }
        // This machine's players' picks, back up the channel
        // (docs/formats/rules/rules-world-api.md, "Pickers"), and whether the
        // tunnel carries them at all.
        #[cfg(feature = "rules")]
        crate::rules::world::pick::client_ready(crate::actor_net_link::pick_upstream(
            inbox.as_deref(),
        ));
        #[cfg(feature = "rules")]
        for bytes in crate::actor_net::pick::take_outbox() {
            if !crate::actor_net_link::send_pick(inbox.as_deref(), &bytes) {
                eprintln!("actor-net: tick {tick}: no actor tunnel carries a pick upstream");
            }
        }
    });
    features
        .add(&capture)
        .map_err(|e| anyhow::anyhow!("actor channel host capture: {e}"))?;
    if let Some(vfs) = i.vfs.clone() {
        features
            .add(&map_slots::MapSlots { vfs })
            .map_err(|e| anyhow::anyhow!("map slots: {e}"))?;
    }
    // Maps copy to their cache slots several steps a loading frame, not one
    // (docs/runtime/cache-slots.md, "Copy speed on the loading screen").
    features
        .add(&map_copy::MapCopy)
        .map_err(|e| anyhow::anyhow!("map copy: {e}"))?;
    // The intro holds the main menu back as retail's loading loop does.
    features
        .add(&intro_hold::IntroHold)
        .map_err(|e| anyhow::anyhow!("intro hold: {e}"))?;
    for game in i.games {
        game.before_layout(features)?;
    }
    layout_glue::install(rt, features, i.model, films_opener(i.theater.as_ref())).context("installing the button layouts")?;
    campaign_menu::install(rt, features, i.campaigns, i.vfs.clone()).context("installing the campaigns")?;
    // Buttons of the game's own menus a package sends elsewhere: no hook
    // when none does (docs/extensions/game/ui-game-buttons.md).
    crate::ui_kit::game_links::install(features)?;
    let ui_navigation = Arc::new(ui_back::Navigation::default());
    features
        .add(&ui_back::RetailBack(Arc::clone(&ui_navigation)))
        .map_err(|e| anyhow::anyhow!("ui-back: {e}"))?;
    map_select::install(features, i.live.clone(), Arc::clone(&ui_navigation))
        .context("installing the map select")?;
    // GAME MENU's Game Setup for the party leader: the map, the rules and
    // Quick Options for a restart, Clanker Options at once
    // (docs/formats/settings/settings-menu.md "Game Setup from the pause menu").
    crate::pause_change_map::install(features, i.settings.clone().filter(|_| i.bots))
        .context("installing the pause menu's Game Setup")?;
    // The Halo 1 / Halo 2 options (docs/games/h1/multiplayer/multiplayer.md "Halo 1
    // options"): the switches follow the settings, the HUD style is picked
    // at each game start, and a custom game's Game Setup gets the Halo 1
    // Options row while its map is a converted Halo 1 map.
    if let Some(store) = i.settings.as_ref() {
        h1_options::install_switches(store);
        // The page (the shared settings dialog, its texts a feature of
        // their own) and the Game Setup row that opens it.
        let page = Arc::new(h1_options::page(Arc::clone(store)));
        if let Err(e) = features.add(&crate::ui_kit::screen::KitTexts(Arc::clone(&page))) {
            eprintln!("h1 options texts: {e}");
        }
        if let Err(e) = features.add(&page.class()) {
            eprintln!("h1 options: {e}");
        }
        features
            .add(&h1_options_row::SetupRow {
                data_root: i.data_root.to_path_buf(),
                page: Arc::clone(&page),
            })
            .map_err(|e| anyhow::anyhow!("h1 options row: {e}"))?;
        // The value picker A opens on a setting row, and our Game Setup
        // rows' picture and description (docs/extensions/game/ui-builder.md).
        crate::ui_kit::picker::install(features).context("installing the value picker")?;
        // Quick Options for a script variant: the dialog its marks fill
        // and the Game Setup row that opens it (docs/formats/variants/rules-variants.md).
        crate::variant_quick::page::install(features).context("installing Quick Options for script variants")?;
        // The row's description on Game Setup: the page's caller help,
        // from the page's own slot.
        game_setup_help::register(
            h1_options_row::OPTIONS_ACTION,
            game_setup_help::image::QUICK_OPTIONS,
            Arc::new(move |m: &mut dyn guest_layout::memory::GuestMemory| {
                use crate::list_class::Rows;
                let id = page.row_help_id()?;
                page.write_texts(m).ok()?;
                Some(id)
            }),
        );
        game_setup_help::install(features).context("installing the Game Setup help")?;
    }
    let live_browser = i.live.as_ref().filter(|_| i.settings.is_some() && !non_player);
    custom_games::browser_filters::install(features, live_browser, i.data_root)
        .context("installing the custom games browser filters")?;
    // The setting setter and getter answer our setting numbers
    // (`content/ui/settings/`; docs/extensions/game/adding-ui.md, "The setter and
    // getter"); retail's numbers keep the retail body.
    match crate::setting_feed::guest::SettingHooks::new(i.settings.clone()) {
        Ok(hooks) => {
            features
                .add(&hooks)
                .map_err(|e| anyhow::anyhow!("setting feed: {e}"))?;
        }
        Err(e) => eprintln!("setting feed: {e}"),
    }
    // The game variant editor's More Options row and page (our options in
    // the record's extension block; docs/extensions/game/game-options.md section 3).
    {
        let page = Arc::new(variant_page::Page::new());
        let class = variant_page::class(page, skulls_menu::DESCRIPTION_TEXT, skulls_menu::LIST_LAYOUT);
        if let Err(e) = features.add(&class) {
            eprintln!("variant options: {e}");
        }
        features
            .add(&variant_page::MoreRow)
            .map_err(|e| anyhow::anyhow!("variant options row: {e}"))?;
    }
    // The game type list's rows of ours after Territories (Party Games,
    // Firefight and Siege), and their variant lists
    // (docs/formats/variants/community-gametypes.md "Tweakers").
    features
        .add(&crate::tweakers::Tweakers)
        .map_err(|e| anyhow::anyhow!("tweakers: {e}"))?;
    features.add(&hud::Hud).map_err(|e| anyhow::anyhow!("hud: {e}"))?;
    features
        .add(&crate::loaded_map::LoadedMap(i.vfs.clone(), sources.clone()))
        .map_err(|e| anyhow::anyhow!("loaded map: {e}"))?;
    // The party privacy as the Live session's visibility (the Live menu's
    // rows are registered with the layouts above;
    // docs/live/live-custom-games.md).
    custom_games::install_privacy(rt, i.live.as_ref(), i.settings.as_ref())
        .context("installing the Live game visibility")?;
    // A Live sign-in that needs a code asks for it in game, on our own
    // screen opened from the logon's polling (docs/live/live.md, "In-game
    // sign-in").
    signin_screen::install(rt, features, i.live.as_ref()).context("installing the sign-in prompt")?;
    let join_off = if film.is_some() { features_off } else { non_player };
    let stop_film = crate::theater::autorecord::stopper(film.as_ref(), "a Live session link was joined", false);
    crate::join_link::install(features, i.live.clone(), join_off, stop_film)
        .context("installing Live join links")?;
    // A campaign level in place of the main menu (`h2 play --level`,
    // H2_LEVEL) and the level-loaded mark H2_PERF_FROM=level waits on
    // (docs/apps/app/level-boot.md).
    let mut level = i.level;
    let preview_script = level
        .as_mut()
        .and_then(|level| level.variant.as_mut())
        .and_then(|variant| variant.script.take());
    level_boot::install(
        rt,
        features,
        level,
        i.perf_level,
        i.show_campaign_loading && !non_player,
        i.level_local_profile,
    )
    .context("installing the level boot")?;
    // Campaign skulls kept per profile: a pickup is remembered and a
    // campaign start turns on the profile's chosen skulls (docs/extensions/game/skulls.md).
    // Headless runs (no settings store) leave skulls as retail. Hooks on
    // the feature plan; the line after the plan installs says where.
    // The packages' skull sets first, one of which a profile may play with.
    crate::skull_sets::prepare(i.data_root);
    let skulls = skulls::install(features, i.settings.clone()).context("installing the skulls")?;
    // Skulls in multiplayer games: the host's set, advertised to guests on
    // our Live service and applied on every machine at game start
    // (docs/extensions/game/skulls.md "In multiplayer").
    let skulls_mp_on = skulls_mp::install(features, i.settings.clone(), i.live.clone(), telemetry.clone())
        .context("installing the multiplayer skulls")?;
    // The game variant's options sent to Live guests at each multiplayer
    // start (docs/extensions/game/game-options.md section 3).
    features
        .add(&variant_ext::Transport { hle: i.live.clone() })
        .map_err(|e| anyhow::anyhow!("variant options transport: {e}"))?;
    // The game-variant store: its variants in the variant list, their
    // options and script on the game at its start, the saved variants
    // ported at boot (docs/formats/rules/rules-engine.md, "Live game variants in the
    // game").
    crate::game_variants::install(
        features,
        crate::game_variants::Boot {
            data_root: i.data_root.to_path_buf(),
            live: i.live.clone(),
        },
    )
    .context("installing the game-variant store")?;
    if let Some(blob) = preview_script {
        crate::game_variants::store()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .add_script(blob)
            .map_err(anyhow::Error::msg)?;
    }
    if let Some(hle) = i.live.clone() {
        features
            .add(&crate::live_hopper::MapPackRotation(hle.clone()))
            .map_err(|e| anyhow::anyhow!("matchmaking map pack rotation: {e}"))?;
        features
            .add(&crate::map_variant::playlist::PlaylistMaps(hle))
            .map_err(|e| anyhow::anyhow!("matchmaking map variants: {e}"))?;
    }
    // Its damage, shield and health scales on each damage instance.
    features
        .add(&variant_ext::Vitality)
        .map_err(|e| anyhow::anyhow!("variant options vitality: {e}"))?;
    // Its movement speed, on the engine's per-player speed step.
    features
        .add(&variant_ext::Speed)
        .map_err(|e| anyhow::anyhow!("variant options speed: {e}"))?;
    // Its time of day, or the running script's, on the live sun.
    features
        .add(&match_sun::Clock)
        .map_err(|e| anyhow::anyhow!("match time of day: {e}"))?;
    // Its team size, on the host's own pass over the lobby's players.
    features
        .add(&variant_teams::Teams)
        .map_err(|e| anyhow::anyhow!("variant options team size: {e}"))?;
    // Our own skulls (from 15): hidden in campaign levels, their effects
    // ours on the tick (docs/extensions/game/skulls.md "Our skulls"). The skull weapon's
    // tag comes from the loaded map's file, found through the VFS.
    let custom_maps: Option<skulls_custom::MapLocator> = i.vfs.clone().map(|vfs| -> skulls_custom::MapLocator {
        Box::new(move |name, path| {
            let mut v = vfs.lock().unwrap_or_else(|e| e.into_inner());
            crate::map_override::map_file_at(&mut v, name, path)
        })
    });
    // The variant's other weapons as the starting and secondary weapon:
    // their tags are read from the same file.
    let weapon_maps: Option<skulls_custom::MapLocator> = i.vfs.clone().map(|vfs| -> skulls_custom::MapLocator {
        Box::new(move |name, path| {
            let mut v = vfs.lock().unwrap_or_else(|e| e.into_inner());
            crate::map_override::map_file_at(&mut v, name, path)
        })
    });
    features
        .add(&variant_weapons::Weapons::new(weapon_maps))
        .map_err(|e| anyhow::anyhow!("variant options weapons: {e}"))?;
    let skulls_custom_on = skulls_custom::install_for_maps(
        features, i.settings.clone(), telemetry.clone(), custom_maps, sources.as_deref(),
    )
        .context("installing our skulls")?;
    // Firefight on a kit map (docs/formats/firefight/firefight.md, "The host runtime"):
    // on by default, `-firefight` turns it off. A film replays the host's
    // entries; a default recording and its replay run the director.
    // Its Game Setup row and options page come with it, where there is a
    // settings store to keep the choices.
    let firefight_options = i.settings.as_ref().map(crate::firefight_options::source);
    // The host's scores and result go to Live and the film through
    // telemetry, and the result to a sim run's report (`sim_glue`).
    let firefight_telemetry = telemetry.clone();
    let firefight_reports = Some(Box::new(move |report: crate::firefight::runtime::Report| {
        if let crate::firefight::runtime::Report::Ended(ended) = &report {
            crate::sim_glue::note_firefight_ended(ended);
        }
        let Some(t) = &firefight_telemetry else {
            return;
        };
        match report {
            crate::firefight::runtime::Report::Score(score) => t.firefight_score(score),
            crate::firefight::runtime::Report::Ended(ended) => t.firefight_ended(ended),
        }
    }) as Box<crate::firefight::runtime::ReportSink>);
    // A Live host names the match in its session data, so its guests and
    // Live's Clanker roster know it (docs/formats/firefight/firefight.md, "Live").
    let firefight_session = i.live.clone().map(|hle| {
        Box::new(move |f: Option<live_proto::session::Firefight>| {
            hle.set_session_firefight(f)
        }) as Box<crate::firefight::runtime::SessionSink>
    });
    // Both rules VMs seed from the game's shared random words, or the
    // played film's (`crate::match_seed`).
    let match_seed = film
        .as_ref()
        .map_or(crate::match_seed::MatchSeed::Guest, |f| f.match_seed());
    let firefight_on = crate::firefight::feature::install_with(
        features,
        features_off,
        match_seed,
        firefight_options,
        firefight_reports,
        firefight_session,
    )
        .context("installing Firefight")?;
    if firefight_on && let Some(store) = i.settings.as_ref() {
        crate::firefight_options::install(features, store)
            .context("installing the Firefight options page")?;
    }
    // The party lobby: its GAME MODE picker and Multiplayer, Forge and
    // Firefight as modes of the lobby (docs/extensions/game/party-lobby.md). It has
    // no switch. It is in every run a settings store is opened for, as
    // Game Setup's other rows of ours are.
    if let Some(store) = i.settings.as_ref() {
        let offer = crate::lobby_start::Offer {
            forge: crate::forge_glue::enabled(features.switches()),
            firefight: firefight_on,
        };
        // The FORGE and FIREFIGHT modes, with their features
        // (docs/extensions/game/party-lobby.md, "Where each mode runs"). CO-OP is
        // retail's co-op lobby and always present; co-op over Xbox Live
        // (`coop_live`, below) is read when the lobby is on Live.
        crate::lobby_tabs::set_present(|p| {
            p.forge = offer.forge;
            p.firefight = offer.firefight;
        });
        crate::lobby_mode::install(
            features,
            crate::lobby_mode::LobbyMode {
                theater: films_opener(i.theater.as_ref()),
                offer,
                store: Some(Arc::clone(store)),
                data: i.data_root.to_path_buf(),
                vfs: i.vfs.clone(),
            },
        )
        .context("installing the party lobby")?;
    }
    // Rules scripts (docs/formats/rules/rules-engine.md, "The host runtime"): on
    // unless H2_FEATURES turns `rules` off. A Live host puts the script's hash
    // on its session. A film replays a game whose host passed the start
    // gate, so the gate does not run in Theater. A default recording runs it.
    #[cfg(feature = "rules")]
    crate::rules::feature::install(
        features,
        i.live.clone(),
        features_off || film.as_ref().is_some_and(|f| f.plays_back()),
        match_seed,
        i.vfs.clone(),
    )
    .context("installing rules scripts")?;
    for game in i.games {
        game.before_script_vm(features)?;
    }
    // The AI's guest arrays at the AI limits' counts (docs/engine/sim-ai/ai-pools.md): after
    // the games, whose features set their reservations as they are built. At retail's counts
    // with no reservation it hooks nothing.
    features
        .add(&crate::ai_pools::AiPools)
        .map_err(|e| anyhow::anyhow!("ai-pools: {e}"))?;
    // Every pool past the original's size, carried with the game-state block
    // (docs/engine/pool-sizes/pool-sizes.md).
    features
        .add(&crate::larger_pools::LargerPools)
        .map_err(|e| anyhow::anyhow!("larger-pools: {e}"))?;
    features
        .add(&crate::order_areas::OrderAreas)
        .map_err(|e| anyhow::anyhow!("AI order areas: {e}"))?;
    features
        .add(&crate::hs_runtime::HsRuntime)
        .map_err(|e| anyhow::anyhow!("HaloScript runtime: {e}"))?;
    // Halo 1's health model on Halo 1 maps (docs/games/h1-runtime/health.md): no body
    // regeneration, health packs, a health meter. Off (Halo 2's) until the
    // map's identity or the H2_HEALTH_MODEL debug override says Halo 1.
    let health_on = health::install(features).context("installing the health model")?;
    for game in i.games {
        game.after_health(features)?;
    }
    // Precision variants on converted Halo 1 maps in the Halo 2 sandbox
    // (docs/games/h1/multiplayer/multiplayer.md): the battle rifle for the SMG at game
    // activation, from the swaps each package's manifest records.
    features
        .add(&crate::data_salts::DataSalts)
        .map_err(|e| anyhow::anyhow!("data salts: {e}"))?;
    features
        .add(&crate::data_salts::ObjectPoolClear)
        .map_err(|e| anyhow::anyhow!("object pool clear: {e}"))?;
    precision::install(features, i.packages).context("installing the precision swaps")?;
    // A Forge spawner's spare clips (docs/extensions/forge/forge-map-variants.md): each
    // weapon the spawner makes takes the session's clips in reserve.
    features
        .add(&crate::forge_spare_clips::SpareClips)
        .map_err(|e| anyhow::anyhow!("forge spare clips: {e}"))?;
    // A Forge starting point's weight: its bias added to the spawn
    // chooser's weight for the location.
    features
        .add(&crate::forge_spawn_weight::SpawnWeight)
        .map_err(|e| anyhow::anyhow!("forge spawn weight: {e}"))?;
    // A Forge spawner's place at start: a held-back item waits its respawn
    // time after each round reset.
    features
        .add(&crate::forge_place_at_start::PlaceAtStart)
        .map_err(|e| anyhow::anyhow!("forge place at start: {e}"))?;
    // A built Forge map's record of the three, read at activation, so a
    // match on the variant has them with no session.
    if let Some(vfs) = i.vfs.clone() {
        features
            .add(&crate::forge_record::Record { vfs })
            .map_err(|e| anyhow::anyhow!("forge record: {e}"))?;
    }
    // Halo 1's or Halo 2's HUD on converted Halo 1 maps (docs/games/h1-runtime/hud.md):
    // the owners' HUD references at game activation, by `hud::style_for_map`.
    hud_swap::install(features, i.packages, i.data_root).context("installing the HUD swap")?;
    for game in i.games {
        game.after_hud_swap(features)?;
    }
    // Stronger aim assist (docs/extensions/game/aim-assist.md): the weapons' aim cone and
    // pull at each map load, from the Aim Assist setting (Auto: Strong
    // while the touch controls show). Headless runs keep retail.
    aim_assist::install(features, i.settings.clone()).context("installing the aim assist")?;
    // The superbounce game type's HUD plate and spot lines
    // (docs/live/superbounce/superbounce.md): idle unless the game's script requires
    // `hud.superbounce`.
    crate::superbounce_mode::install(features, telemetry.clone()).context("installing the superbounce mode")?;
    // Superbounce's Pogo Stick (docs/live/superbounce/pogo-stick.md): the secondary
    // weapon of a game whose script has `pogo` on, on a map with the kit.
    crate::pogo_mode::install(features).context("installing the pogo stick")?;
    // No black overlay over a private playerless view (Forge's monitor,
    // the agent camera, the Pogo chase camera, Theater's cameras).
    features
        .add(&crate::spectator_view::PrivateViewOverlay)
        .map_err(|e| anyhow::anyhow!("private-view-overlay: {e}"))?;
    // Teabags in every game, for the incel medal (docs/extensions/game/teabag.md):
    // recorded to Live and the film on the console that records the game.
    crate::teabag::install(features, telemetry.clone()).context("installing the teabag watch")?;
    // HUD elements of ours drawn by the game's HUD (docs/tools/hud-kit/hud-kit.md),
    // and the superbounce HUD on it, fed from the mode's state; its
    // tutorial's seen flag is a setting.
    crate::hud_kit::install(features).context("installing the HUD kit")?;
    crate::superbounce_hud::install(features, i.settings.clone())
        .context("installing the superbounce HUD")?;
    // The Theater's playback HUD on the kit, fed from the host's transport
    // (docs/live/theater-state/theater.md, "The playback HUD"); hidden outside a film.
    crate::theater_ui::hud::register();
    // The Firefight HUD on the kit, fed from the mode blob
    // (docs/formats/firefight/firefight.md, "The HUD").
    if firefight_on {
        crate::firefight::hud::install(features).context("installing the Firefight HUD")?;
    }
    // The base HUD (score and clock) of a Party game on the script index
    // (docs/formats/rules/game-types-without-carriers.md, "The display"); hidden
    // in every other game, each of which has a score plate of its own.
    #[cfg(feature = "rules")]
    crate::rules::base_hud::install(features, crate::superbounce_mode::personal_bests)
        .context("installing the base HUD")?;
    // The announcer speaks the HUD's medal lines (medal_announcer.rs,
    // docs/platform/audio/audio.md, "Our medals' announcer lines"); boot gives it
    // the mixer once the audio is up.
    crate::medal_announcer::install(features).context("installing the medal announcer")?;
    // Hold X while falling to steer onto a bounce strip, opt in by the
    // superbounce.fall_assist setting
    // (docs/live/superbounce/superbounce.md, "Hold X: the fall assist"). Its input tap
    // goes in with the XAPI input taps (register_late).
    crate::superbounce_assist::install(features, i.settings.clone())
        .context("installing the superbounce assist")?;
    // A Clanker brain on player.0's pad through that tap, by the
    // player.bot setting (player_bot.rs, docs/extensions/agent/agent-api-sim.md,
    // "player.bot").
    if let Some(s) = &i.settings {
        crate::player_bot::follow_setting(s);
    }
    // Skippable cutscenes skipped as a press of A skips them, by the
    // game.skip_cutscenes setting (engine::cinematic_skip,
    // docs/extensions/agent/agent-api-input.md, "`cinematic`: play a cutscene").
    follow_skip_cutscenes(i.settings.as_deref());
    if let Some(live) = &i.live {
        features.add(&crate::live_appearance::Appearance(live.clone()))
            .map_err(anyhow::Error::msg)
            .context("installing Live player appearance")?;
    }
    // Bots (docs/live/bots/bots.md): phantom peers in a session this console
    // hosts. Idle with none.
    let mut bots_on = false;
    if i.bots {
        crate::clanker_card::install(features, i.live.clone())
            .context("installing Clanker player options")?;
        let recorded = film
            .filter(|f| f.has_engine_track())
            .map(|f| f as Arc<dyn crate::theater_api::FilmSession>);
        bots_on = bot_glue::install_for_maps(features, i.data_root, recorded, sources.as_deref())
            .context("installing the bots")?;
        // The Clankers page and its Game Setup row (stage 7).
        if let Some(store) = i.settings.as_ref() {
            clankers::install(features, store, i.live.clone(), telemetry.as_ref()).context("installing the Clankers page")?;
        }
    }
    if let Some(hle) = i.live.as_ref().filter(|_| !features_off) {
        crate::live_glue::install_browser_advertisement(
            features, hle, i.settings.as_ref(), bots_on,
        )
        .context("installing Live browser advertisements")?;
    }
    if let Some(store) = i.settings.as_ref() {
        features
            .add(&crate::lobby_options::LobbyOptions::new(
                Arc::clone(store),
                i.live.clone(),
                bots_on,
            ))
            .map_err(|e| anyhow::anyhow!("lobby options: {e}"))?;
    }
    // The iOS touch controls' game side (docs/apps/h2host/ios.md): direct
    // look into player one's facing, and the layout from player one's
    // seat and weapon. Idle while no touch controls show.
    touch_glue::install(features).context("installing the touch glue")?;
    Ok(Core {
        editor_sources: sources,
        telemetry,
        ui_navigation,
        skulls,
        skulls_mp_on,
        skulls_custom_on,
        health_on,
        bots_on,
        creature_probe,
    })
}

/// The agent API's way in.
pub enum AgentSource {
    /// No agent (H2_AGENT unset and no debug menu).
    None,
    /// An agent with no socket, for the debug menu.
    Local,
    /// Full tick and input observers for film capture, without a listener.
    Recording,
    /// H2_AGENT=<socket or host:port>.
    Socket(PathBuf),
    /// The full agent with no listener; the host carries its connections
    /// itself (`agent::relay`): the browser game, through the dev server
    /// (docs/extensions/agent/agent-api.md, "The browser game").
    Relayed,
}

/// A game's CPU provider for the waves of its loaded structure.
pub use sim_bridge::level_water::Install as LevelWater;

/// What [`register_late`] needs: the registrations after the host's
/// render, audio and input are in.
pub struct LateInputs<'a> {
    pub level_water: Option<LevelWater>,
    pub games: &'a [&'a dyn crate::GameFeatures],
    /// The renderer's output size now, when one draws this run.
    #[cfg(feature = "gpu")]
    pub output: Option<crate::run_opts::NativeSize>,
    #[cfg(feature = "gpu")]
    pub viewer_lod: Option<settings::Setting<u32>>,
    #[cfg(feature = "gpu")]
    pub world_line_present: Option<Arc<dyn render_bridge::scene_step::PresentObserver>>,
    pub rt: &'a Arc<Runtime>,
    pub lockstep: lockstep_glue::Config,
    pub agent: AgentSource,
    pub allow_bot_add: bool,
    /// The headless host: it draws nothing, so it registers the Slim
    /// profile whatever the build's (docs/live/live-server/dedicated-host/dedicated-host.md, "Light host").
    pub host_light: bool,
    /// Theater playback: the HUD and UI path the frame step's one_frame
    /// draws registers whatever the render hook profile is.
    pub playback: bool,
    pub xa: Option<&'a xapi_glue::Shared>,
    /// With no `xa`, plan the agent's controller routes as XAPI pads would
    /// (tests and the sim rig, which have no pads).
    pub plan_agent_routes: bool,
    pub coop_probe: Option<coop_probe::Config>,
    pub live: Option<Arc<live_hle::Hle>>,
    pub settings: Option<Arc<settings::Store>>,
    /// The package gate, with Live on (the Mods screens download through it).
    pub map_gate: Option<Arc<live_hle::maps::MapGate>>,
    pub disc: &'a Path,
    pub data_root: &'a Path,
}

/// What [`register_late`] made, for the run.
pub struct Late {
    pub harness: Option<lockstep_glue::Lockstep>,
    pub agent: Option<agent_glue::AgentGlue>,
    pub snapshot_probe: Option<snapshot_probe::Probe>,
}

/// Registers everything from the lockstep harness to the snapshot probe.
pub fn register_late(features: &mut hooks::Registry, i: LateInputs<'_>) -> anyhow::Result<Late> {
    register_late_for_profile(features, i, compiled_render_hooks())
}

pub fn register_late_for_profile(
    features: &mut hooks::Registry,
    i: LateInputs<'_>,
    render_hooks: film::RenderHooks,
) -> anyhow::Result<Late> {
    anyhow::ensure!(
        compiled_render_hooks().supports(render_hooks),
        "unavailable render hook profile {render_hooks:?}"
    );
    let render_hooks = if i.host_light { film::RenderHooks::Slim } else { render_hooks };
    let lockstep_on = i.lockstep.enabled();
    let input_replay = i.lockstep.replay.is_some();
    let xa = i.xa.map(AsRef::as_ref);
    // H2_LOCKSTEP / H2_INPUT_RECORD / H2_INPUT_REPLAY (lockstep_glue.rs).
    let harness = if lockstep_on {
        let h = lockstep_glue::Lockstep::install(features, i.lockstep, lockstep::TickHook::HALO2, xa)?;
        if let Some(n) = &h.tick_note {
            eprintln!("lockstep: hashing presents only: {n}");
        }
        Some(h)
    } else {
        None
    };
    // The superbounce fall assist's input tap (superbounce_assist.rs): under
    // the agent's tap, over a recording's or replay's, so a recording logs the
    // pad the guest got and a replay overwrites it.
    crate::superbounce_assist::install_tap(xa);
    // The menu pointer's tap (pointer_tap.rs): installed after the assist, so
    // it sits over it and, like it, under the agent's tap and over a
    // recording's or replay's. A recording logs the pad with the pointer's
    // bits in it and a replay overwrites them, so a film replays the same
    // menu presses without the pointer. The assist only steers in a
    // superbounce match, which has no menu, so the two never both act.
    #[cfg(feature = "gpu")]
    let pointer_output = i.output.clone();
    #[cfg(not(feature = "gpu"))]
    let pointer_output = None;
    crate::pointer_tap::install_tap(xa, Box::new(crate::pointer_tap::InputPointer::new(pointer_output)));
    // Direct mouse look (mouse_look.rs, docs/platform/input/input.md "Mouse
    // look"): each read's turn goes to player control, and the keyboard pad
    // reports turns in place of right-stick deflection.
    crate::mouse_look::install_sink(xa);
    // H2_AGENT=<socket>: the agent API (agent_methods.rs, docs/extensions/agent/agent-api.md).
    let agent = match i.agent {
        // Over TCP (the Xbox app) a refused port must not stop the game:
        // it runs on, undriven, and says why.
        AgentSource::Socket(path) if matches!(agent_proto::Endpoint::from(path.clone()), agent_proto::Endpoint::Tcp(_)) => {
            match agent_methods::install(features, path, xa, input_replay, i.allow_bot_add, i.data_root) {
                Ok(a) => Some(a),
                Err(e) => {
                    eprintln!("agent: not listening: {e:#}");
                    None
                }
            }
        }
        AgentSource::Socket(path) => Some(agent_methods::install(
            features, path, xa, input_replay, i.allow_bot_add, i.data_root,
        )?),
        // A recording's observers, or a host that relays its own
        // connections: the full agent, nothing listening.
        AgentSource::Recording | AgentSource::Relayed => Some(agent_methods::with_endpoint(
            features, None, xa, input_replay, i.allow_bot_add, i.data_root,
        )?),
        // The debug menu talks to an agent: a local one, with no socket.
        AgentSource::Local => Some(agent_methods::local()),
        AgentSource::None => None,
    };
    // A boot without agent-calls must also forget any queue from planning.
    crate::superbounce_verify::set_calls(agent.as_ref().and_then(|a| a.sim.as_ref()?.calls()));
    if i.plan_agent_routes
        && xa.is_none()
        && features.switches().feature("agent", true)
        && let Some(a) = &agent
    {
        agent_methods::install_routes_for_plan(a, features, i.data_root)?;
    }
    // Our cheats (cheats.rs): refused in co-op and lockstep runs, and on
    // Live but for the allowed gamertags.
    if let Some(a) = &agent {
        agent_methods::install_matchmaking_trace(a, features)?;
        cheats::install(features, &a.agent, i.rt, lockstep_on, i.live.clone())?;
    }
    // The local player's appearance kept as settings, and
    // `player.appearance` (appearance.rs,
    // docs/extensions/game/player-appearance.md). Under Theater playback,
    // whose players are the film's, it is planned (the film's hook digest
    // names it) but inert; headless runs (no settings store) keep the
    // profile's.
    crate::appearance::install(features, agent.as_ref().map(|a| &a.agent), i.rt, i.settings.clone(), i.playback)
        .context("installing the appearance")?;
    // The VR head-look offset's render side (head_look_glue.rs,
    // docs/extensions/game/vr-head-look.md): turns only the drawn camera
    // of the offset's own view. Off unless H2_FEATURES has head-look=off;
    // with no producer the offset is zero and the drawn camera is the
    // game's own.
    head_look_glue::install(features, agent.as_ref().map(|a| &a.agent))
        .context("installing the head-look glue")?;
    // The Rust datum, tag and locale functions (on unless H2_FEATURES has
    // impl.engine=off).
    features
        .add(&hooks::leaves::EngineLeaves)
        .map_err(|e| anyhow::anyhow!("engine leaves: {e}"))?;
    // The rasterizer's start-up and shutdown with no device
    // (docs/engine/render-bridge/guest-entries.md, "Start-up and shutdown"): every run.
    features
        .add(&render_bridge::rasterizer::Rasterizer)
        .map_err(|e| anyhow::anyhow!("rasterizer: {e}"))?;
    // A new decal's vertex space in the game-state pool, with no device
    // (docs/engine/native-render/objects/native-decals.md, "Creation"): every run, as
    // the decal build runs in the tick.
    features
        .add(&render_bridge::decal_pool::DecalPool)
        .map_err(|e| anyhow::anyhow!("decal pool: {e}"))?;
    // The netgame equipment state for the engine's entry limit, not
    // retail's 100 (docs/engine/engine/netgame-equipment.md): every run,
    // as the game engine globals are allocated at start-up.
    features
        .add(&sim_bridge::netgame_equipment::NetgameEquipment)
        .map_err(|e| anyhow::anyhow!("netgame equipment: {e}"))?;
    // The resource caches' flushes and waits with no device
    // (render_bridge::cache_flush): every run.
    features
        .add(&render_bridge::cache_flush::CacheFlush)
        .map_err(|e| anyhow::anyhow!("cache flush: {e}"))?;
    // The sound table (docs/engine/sim-sound/sound-instances.md): its bodies answer
    // every sound entry and the tick driver runs its phase. Every run.
    features.add(&sim_bridge::sim_sound::entries::SoundTable::process())
        .map_err(|e| anyhow::anyhow!("sound table: {e}"))?;
    // The World that holds the table's sounds: the snapshot's sim section
    // (docs/engine/sim-world/sim-world.md). Every run.
    features.add(&sim_bridge::world::SimWorld::process().with_level_water(i.level_water.clone()))
        .map_err(|e| anyhow::anyhow!("sim world: {e}"))?;
    // The effects phase in Rust (docs/engine/sim-effects/effects-parts.md): the part arm
    // here, the effect walk in the tick driver below.
    features.add(&sim_bridge::sim_effects_parts::SimEffectsParts)
        .map_err(|e| anyhow::anyhow!("effect parts: {e}"))?;
    if let Some(level_water) = &i.level_water {
        features.add(level_water).map_err(|e| anyhow::anyhow!("imported level water: {e}"))?;
    }
    // The tick itself, from Rust; every hook on GAME_TICK stays around it.
    features
        .add(&sim_bridge::tick::TickDriver)
        .map_err(|e| anyhow::anyhow!("tick driver: {e}"))?;
    features.add(&sim_bridge::sim_physics::NativePhysics)
        .map_err(|e| anyhow::anyhow!("simulation physics: {e}"))?;
    // SimExt, the extension records saved with checkpoints and snapshots
    // (docs/engine/sim-rewrite.md section 2). Always on; with no records it
    // saves nothing and leaves the sim hash alone.
    features
        .add(&sim_bridge::sim_ext::SimExtFeature)
        .map_err(|e| anyhow::anyhow!("sim ext: {e}"))?;
    // Render front-end time in the frame stats, when H2_FEATURES has
    // render-timing (off by default).
    features
        .add(&render_bridge::render_timing::RenderTiming::new())
        .map_err(|e| anyhow::anyhow!("render timing: {e}"))?;
    // The view begin (brightness gamma ramp) and the vblank install, in Rust
    // (docs/graphics/d3d-device.md, "Brightness and gamma"). Every run.
    features
        .add(&render_bridge::display::Display)
        .map_err(|e| anyhow::anyhow!("display: {e}"))?;
    // RenderFrame runs on every non-light profile in a GPU build. Its loading
    // callbacks retain their own entries regardless of the HUD feature.
    #[cfg(feature = "gpu")]
    if !i.host_light {
        features
            .add(&render_bridge::native_hud::CampaignLoading)
            .map_err(|e| anyhow::anyhow!("campaign loading: {e}"))?;
    }
    // The render front-end's remaining entries are answered in Rust in every
    // profile. The loading entries are its own wherever the campaign loading
    // widget is not registered.
    #[cfg(feature = "gpu")]
    let loading_here = i.host_light;
    #[cfg(not(feature = "gpu"))]
    let loading_here = true;
    features
        .add(&render_bridge::front_end::FrontEnd { loading: loading_here })
        .map_err(|e| anyhow::anyhow!("render front-end: {e}"))?;
    // The frame step leaves the game-state arena as it found it, under
    // impl.sim.frame-guard (off; docs/engine/sim-bridge/sim-render-split.md, "The proof").
    features
        .add(&lockstep::frame_guard::FrameGuard::default())
        .map_err(|e| anyhow::anyhow!("frame guard: {e}"))?;
    // Theater playback draws with the frame step's one_frame whatever the
    // film's render hook profile is, so the scene seal and the HUD/UI
    // producers it hands the overlay stages to register for it too
    // (docs/engine/engine/render-loop.md, "One frame"). The Gpu profile
    // registers both below.
    #[cfg(feature = "gpu")]
    if i.playback && render_hooks != film::RenderHooks::Gpu {
        features
            .add(&render_bridge::scene_step::FrameSceneStep {
                present: i.world_line_present.clone(),
            })
            .map_err(|e| anyhow::anyhow!("frame scene: {e}"))?;
    }
    #[cfg(feature = "gpu")]
    if render_hooks == film::RenderHooks::Gpu {
        use render_bridge::native_scene_lists::NativeSceneLists;

        let (view_scale, display_lod) = if let Some(output) = i.output.clone() {
            let lod = crate::lod_distance::LodDistance::new(
                i.settings.as_deref(), Some(output), i.viewer_lod,
            )?;
            features.add(&lod).map_err(|e| anyhow::anyhow!("LOD distance: {e}"))?;
            (lod.view_scale(), Some(lod.display_sampler()))
        } else {
            (None, None)
        };
        features
            .add(&render_bridge::native_map_work::NativeMapWork)
            .map_err(|e| anyhow::anyhow!("native map lifecycle: {e}"))?;
        // The frame step's FrameScene: camera, world and objects extracted
        // for the native stages (docs/engine/frame-scene/frame-scene.md).
        features
            .add(&render_bridge::scene_step::FrameSceneStep {
                present: i.world_line_present,
            })
            .map_err(|e| anyhow::anyhow!("frame scene: {e}"))?;
        // The static world on the native GPU renderer
        // (on by default; docs/engine/native-render/native-renderer.md). Its layer-draw observer
        // runs after render-timing's. The world reads its map and resources
        // through the VFS (native_map).
        features
            .add(&render_bridge::native_world::NativeWorld)
            .map_err(|e| anyhow::anyhow!("native world: {e}"))?;
        // Planar fog, layer 16, on the native GPU renderer
        // (on by default since 2026-11-20;
        // docs/engine/native-render/world/native-water-fog.md, "Stage 4b"). Its layer-draw
        // observer sits inside render-timing's and the world's; the fog
        // materials load with the world (native_world_glue's worker,
        // native_fog_glue's load).
        features
            .add(&render_bridge::native_fog::NativeFog)
            .map_err(|e| anyhow::anyhow!("native fog: {e}"))?;
        // Water edge blend (layer 6) and the water, camouflage and hologram
        // census. The layer observer is always on.
        features
            .add(&render_bridge::native_water::NativeWater)
            .map_err(|e| anyhow::anyhow!("native water: {e}"))?;
        // Model decorators (layer 3), instanced on the native GPU renderer
        // (docs/engine/native-render/objects/native-decorators.md). Its layer-draw observer
        // follows the frame scene's; the passes load with the world
        // (native_world_glue's worker, native_decorators_glue's load).
        features
            .add(&render_bridge::native_decorators::NativeDecorators)
            .map_err(|e| anyhow::anyhow!("native decorators: {e}"))?;
        // Objects' render models on the native GPU renderer, skinned on the
        // GPU (on by default since 2026-11-20;
        // docs/engine/native-render/objects/native-objects.md, stage 2). Its observers on the
        // layer draw sit inside render-timing's and the world's; the models
        // load per map through native_objects_glue.
        features
            .add(&render_bridge::native_objects::NativeObjects::with_display_lod(display_lod))
            .map_err(|e| anyhow::anyhow!("native objects: {e}"))?;
        // The first-person arms and weapon on the native GPU renderer
        // (on by default since 2026-11-20): both 0x0003fdf0 layer-3
        // draws, with the light and transparent calls
        // between and after them left in guest order.
        features
            .add(&render_bridge::native_first_person::NativeFirstPerson)
            .map_err(|e| anyhow::anyhow!("native first person: {e}"))?;
        if let Some(scale) = view_scale {
            features.add(&NativeSceneLists::with_lod_scale(scale))
        } else {
            features.add(&NativeSceneLists)
        }.map_err(|e| anyhow::anyhow!("native scene lists: {e}"))?;
        // Submit sorted parts through the native layer-15 geometry sets.
        features
            .add(&render_bridge::native_transparents::NativeTransparents)
            .map_err(|e| anyhow::anyhow!("native transparents: {e}"))?;
        // Dynamic decals in their seven observed pass positions
        // (on by default since 2026-11-20;
        // docs/engine/native-render/objects/native-decals.md). Only a fully resolved callback
        // is replaced; all others keep their D3D draws.
        features
            .add(&render_bridge::native_decals::NativeDecals)
            .map_err(|e| anyhow::anyhow!("native decals: {e}"))?;
        // Submit decal decorators from BSP resources in sorted order.
        features
            .add(&render_bridge::native_decal_decorators::NativeDecalDecorators)
            .map_err(|e| anyhow::anyhow!("native decal decorators: {e}"))?;
        features
            .add(&render_bridge::native_particles::NativeParticles)
            .map_err(|e| anyhow::anyhow!("native particles: {e}"))?;
        // The dynamic lights on the native GPU renderer
        // (on by default since 2026-11-20;
        // docs/engine/native-render/lighting/native-lights.md): the one frame's light pass
        // draws them through its host (native_lights_glue); the feature
        // places no guest hook.
        features
            .add(&render_bridge::native_lights::NativeLights)
            .map_err(|e| anyhow::anyhow!("native lights: {e}"))?;
        features
            .add(&render_bridge::native_shadows::NativeShadows)
            .map_err(|e| anyhow::anyhow!("native shadows: {e}"))?;
    }
    for game in i.games {
        game.before_post(features)?;
    }
    #[cfg(feature = "gpu")]
    if render_hooks == film::RenderHooks::Gpu {
        // The view's post passes on the native GPU renderer
        // (on by default since 2026-11-20;
        // docs/engine/native-render/post/native-post-hud.md, stage 5): a context-only hook at
        // the colour pass's entry. Its host (native_post_glue, installed with
        // the world's) plans the glow, has the device drop exactly its quads
        // and draws the glow natively in place of the last; the game's code
        // runs and leaves every state.
        features
            .add(&render_bridge::native_post::NativePost)
            .map_err(|e| anyhow::anyhow!("native post: {e}"))?;
        // The scene's target select 0x0001cd30 and clear 0x00014b60 made
        // on the device without their guest bodies, one call in 64 checked
        // against the body (native_targets_glue, installed with the device).
        features
            .add(&render_bridge::native_targets::NativeTargets)
            .map_err(|e| anyhow::anyhow!("native targets: {e}"))?;
        // The flares' visibility walker call 0x00020bb0 (from the query
        // pass 0x0002dd30) and reader 0x00020770 made in Rust: one count
        // pass on the device, the bytes carried from it two frames later;
        // one query in 64 checked against the bodies
        // (native_flare_query_glue, installed with the device).
        features
            .add(&render_bridge::native_flare_query::NativeFlareQuery)
            .map_err(|e| anyhow::anyhow!("native flare query: {e}"))?;
        // The flare draw pass's late glows 0x00046ea0 (the post's last
        // calls) drawn on the device, one in 64 checked against the body
        // (native_flare_draw_glue, installed with the device).
        features
            .add(&render_bridge::native_flare_draw::NativeFlareDraw)
            .map_err(|e| anyhow::anyhow!("native flare draw: {e}"))?;
        // The second fog's fans 0x00025dc0 drawn on the device, their
        // called from the frame step (native_fog_fans_glue, installed with the device).
        features
            .add(&render_bridge::native_fog_fans::NativeFogFans)
            .map_err(|e| anyhow::anyhow!("native fog fans: {e}"))?;
        // Native UI producers and the ordered menu, HUD and loading callbacks.
        features
            .add(&render_bridge::native_hud::NativeHud)
            .map_err(|e| anyhow::anyhow!("native hud: {e}"))?;
    } else if i.playback {
        features
            .add(&render_bridge::native_hud::NativeHud)
            .map_err(|e| anyhow::anyhow!("native hud: {e}"))?;
    }
    // A profile with no native stage (the host, a Slim or Desktop film)
    // never reaches the entries those stages replace: the frame step is
    // replaced whole, so none of its passes run. Say so, so the lift leaves
    // them out (render_bridge::render_unreached, lift-pruning.md).
    if render_hooks != film::RenderHooks::Gpu {
        features
            .add(&render_bridge::render_unreached::RenderEntriesUnreached)
            .map_err(|e| anyhow::anyhow!("render entries unreached: {e}"))?;
    }
    // The guest's scene-pass list builders are never called by the Rust
    // frame in any profile: declared, so the lift leaves them out
    // (render_bridge::render_unreached::LIST_BUILDERS).
    features
        .add(&render_bridge::render_unreached::RenderListBuildersGone)
        .map_err(|e| anyhow::anyhow!("render list builders gone: {e}"))?;
    // H2_UI_WATCH=1: the screen player one's input goes to, a line on each
    // change and `ui.screen` (`h2 coop test --drive`; ui_watch.rs).
    ui_watch::install(features, i.disc)?;
    // H2_COOP_PROBE=1: the retail synchronous campaign path over System Link
    // (docs/live/coop/live-coop.md section 9). Added last, so it can see every
    // override placed outside the plan and refuse instead of failing it.
    let probe_on = i.coop_probe.is_some();
    coop_probe::install(i.rt, features, i.coop_probe, i.disc, i.data_root)?;
    // Co-op over Live (docs/live/coop/live-coop.md, "Co-op over Live (built)"):
    // the Xbox Live menu's Co-op Campaign row and screens, and the probe's
    // hooks armed only for a co-op session. With H2_COOP_PROBE on, the
    // probe holds those hooks and the screens only advertise and invite.
    if i.live.is_some() && std::env::var_os("H2_NO_COOP_ROW").is_none() {
        let arm = if probe_on {
            None
        } else {
            coop_probe::install_live(i.rt, features, i.data_root)?
        };
        if let Some(arm) = &arm {
            let look = crate::coop_look::install(features, Arc::clone(arm), i.settings.as_deref())?;
            if let (Some(look), Some(a)) = (look, agent.as_ref()) {
                crate::render_core_methods::add_coop_look(&a.agent, look);
            }
        }
        // coop.max_players: the host's co-op limit (docs/live/coop/live-coop.md 12).
        if let (Some(arm), Some(store)) = (&arm, &i.settings) {
            let n = arm.set_max_players(i64::from(crate::setting_defs::coop_max_players(store)));
            if n != coop_probe::CEILING {
                eprintln!("coop-live: co-op takes up to {n} players (coop.max_players)");
            }
            // coop.join_in_progress: the host lets friends join a running
            // game (docs/live/coop/live-coop.md 14).
            let jip = crate::setting_defs::coop_join_in_progress(store);
            crate::coop_jip::set_enabled(jip);
            if !jip {
                eprintln!("coop-jip: off (coop.join_in_progress)");
            }
        }
        let on = crate::coop_live::install(features, i.live.clone(), arm, i.settings.clone(), i.disc, i.data_root)?;
        custom_games::set_coop_row(on);
    }
    // The mod repository (docs/formats/content/maps.md §5, "Mod downloads"): the Xbox
    // Live menu's last row opens our Mods screens in place of Content
    // Download's Map Pack dialog.
    let mods_on = crate::mods_screen::install(features, i.live.clone(), i.map_gate, i.data_root)?;
    custom_games::set_mods_row(mods_on);
    // Clankermatch (docs/live/bots/bots.md §8): the Live menu's row splits the
    // OptiMatch playlists into the server's clanker hoppers and the rest.
    if i.allow_bot_add {
        crate::clankermatch::install(features, i.live.clone()).context("installing Clankermatch")?;
    }
    // The lobby reads the server's Clanker marks to say whether
    // MULTIPLAYER's playlist is a Clanker one, and marks and reads a Forge
    // lobby's session.
    crate::lobby_tabs::header::set_live(i.live.clone());
    // Back to the Xbox Live menu, the cursor is on the browser or co-op
    // row the player chose, past the four rows retail restores.
    custom_games::install_cursor(features).context("installing the Live menu's cursor")?;
    // H2_SNAPSHOT_PROBE=1: count, per game tick, what would stop a machine
    // snapshot (snapshot_probe.rs, docs/runtime/snapshot/snapshots.md).
    let snapshot_probe = snapshot_probe::Probe::from_env(features)?;
    Ok(Late { harness, agent, snapshot_probe })
}

/// Makes `engine::cinematic_skip` follow the `game.skip_cutscenes` setting
/// in `store`, now and at each change. A run with no store (`h2 run` or
/// `h2 serve` without `--settings`) takes the setting's own variable,
/// `H2_SKIP_CUTSCENES`; a value it cannot read is said and taken as off.
fn follow_skip_cutscenes(store: Option<&settings::Store>) {
    let def = &crate::setting_defs::SKIP_CUTSCENES;
    let Some(store) = store else {
        let env = def.env.and_then(|k| std::env::var(k).ok().map(|v| (k, v)));
        let on = env.is_some_and(|(k, v)| match def.parse_env_text(&v) {
            Ok(value) => value.as_bool() == Some(true),
            Err(e) => {
                logging::warn!(target: "cinematic", "{k}={v:?}: {e}; cutscenes are not skipped");
                false
            }
        });
        engine::cinematic_skip::set_auto(on);
        return;
    };
    engine::cinematic_skip::set_auto(crate::setting_defs::skip_cutscenes(store));
    store.on_change(def.key, |v| engine::cinematic_skip::set_auto(*v == settings::Value::Bool(true)));
}

#[cfg(test)]
mod tests;
