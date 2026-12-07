//! The feature plan boot and the browser share (docs/runtime/web-runtime/web-runtime.md,
//! "The feature plan").
//!
//! Boot's `run_hosted_with_live` builds its plan from
//! [`crate::registration`] with its host's work (the window, audio, input,
//! the agent's socket, Theater) between the calls. The rows here are the
//! ones it adds outside `register_core` and `register_late` that every
//! player's game runs: the render's own random stream and scratch
//! ([`register_render_stream`]) and the Rust simulation
//! ([`register_sim`]). Boot calls both.
//!
//! [`register_game`] is a player's game from those same functions, in
//! boot's order, over the host services a [`Host`] names: the files, the
//! network, the pads and whether the host shows frames. The browser's
//! runtime (`web_runtime::services`) builds its plan with it; only the
//! services it passes differ from the native host's.

use std::path::Path;
use std::sync::{Arc, Mutex};

use runtime::Runtime;

use crate::registration::{
    AgentSource, Core, CoreInputs, Late, LateInputs, local_forge, register_core, register_late, register_viewer_skips,
};

/// Every world frame renders on its own random stream, with the render's
/// own copy of its scratch in the arena and the flare state put back after
/// every frame (docs/engine/native-render/post/high-resolution.md, "Determinism";
/// docs/engine/sim-bridge/sim-render-split.md, "6. Render scratch and stamps" and
/// "4. The flare visibility byte"). Boot adds them to a run that draws with
/// the guest's D3D and is not the light host.
pub fn register_render_stream(features: &mut hooks::Registry) -> anyhow::Result<()> {
    crate::render_rng::install(features)?;
    crate::render_scratch::install(features)?;
    crate::flare_store::install(features)?;
    // The lightmap rebuild at launch: the game's phase, the start and its
    // card (docs/engine/native-render/lighting/gpu-lightmaps.md, "Rebuild at launch").
    #[cfg(feature = "gpu")]
    crate::auto_rebake::install(features)?;
    // The main loop's items as frame ledger rows (agent-api-sim.md,
    // "Frame rows"): a played game has them, not only boot's test plans.
    crate::frame_items::install(features)?;
    // The simulation's gate: an editor-mode game at rest runs no tick and
    // draws every frame (docs/apps/studio/game-view.md, "The game at rest").
    crate::sim_mount::install(features)
}

/// The Rust simulation every profile runs (the played game, `h2 sim`, the
/// headless host; docs/engine/sim-rewrite.md), and the simulation's
/// lightmap sample, the tick's effect tint (docs/engine/sim-bridge/sim-render-split.md,
/// "6. Render scratch and stamps").
pub fn register_sim(features: &mut hooks::Registry, rt: &Arc<Runtime>) -> anyhow::Result<()> {
    features
        .add(&sim_bridge::sim_native::SimNative::new(rt))
        .map_err(anyhow::Error::msg)?;
    features
        .add(&sim_bridge::sim_lightmap::LightmapStore)
        .map_err(anyhow::Error::msg)?;
    Ok(())
}

/// The host services a player's game takes. Each is the host's own: the
/// native boot's, or the page's in the browser.
pub struct Host<'a> {
    pub rt: &'a Arc<Runtime>,
    /// The mounted VFS (files): the disc, the partitions, the maps.
    pub vfs: Option<Arc<Mutex<vfs::Vfs>>>,
    /// The settings store (files); [`memory_settings`] where the host
    /// keeps none.
    pub settings: Option<Arc<settings::Store>>,
    /// Our data directory and the content packages under it (files); an
    /// empty path where the host has none.
    pub data_root: &'a Path,
    pub packages: &'a Path,
    pub disc: &'a Path,
    /// The Live HLE (network); `None` plays offline.
    pub live: Option<Arc<live_hle::Hle>>,
    /// The telemetry transport (network), or why there is none.
    pub telemetry: Result<crate::telemetry::TelemetryConfig, String>,
    /// XAPI with the host's pads.
    pub xa: Option<&'a crate::xapi_glue::Shared>,
    /// The host shows frames (a window, the page's canvas): the frame step
    /// in Rust in a `gpu` build, and the campaign loading widget.
    pub presents: bool,
    /// The agent API with the host carrying its connections
    /// ([`AgentSource::Relayed`]): the browser on the dev server
    /// (docs/extensions/agent/agent-api.md, "The browser game"). Off, no
    /// agent.
    pub agent: bool,
}

/// What [`register_game`] made, kept for the run.
pub struct Game {
    pub core: Core,
    pub late: Late,
    /// The map sources the native world, objects and edits read
    /// (`native_map::mount` over the host's VFS), kept for the run.
    #[cfg(feature = "gpu")]
    pub native_sources: Option<Arc<crate::native_map::MountedVfs>>,
}

/// The presented view a host with a renderer gives [`register_view`]: the
/// size the UI fits to (the window's drawable, the page's canvas) and the
/// renderer's UI layout sink (`render_glue::Installed::ui_layout`).
#[cfg(feature = "gpu")]
pub struct View {
    pub size: crate::run_opts::NativeSize,
    pub ui_layout: Arc<dyn crate::render_aspect::UiLayoutSink>,
}

/// The render aspect over `view` (`render_aspect::install`), as boot adds
/// it for a window: the guest camera fits the view (no lockstep here) and
/// the HUD sits where the HUD Position setting puts it.
#[cfg(feature = "gpu")]
pub fn register_view(features: &mut hooks::Registry, settings: Option<&Settings>, view: View) -> anyhow::Result<()> {
    let def = &crate::setting_defs::HUD_POSITION;
    let hud: Arc<dyn Fn() -> u32 + Send + Sync> = match settings {
        Some(store) => {
            let setting = store.handle::<u32>(def.key);
            Arc::new(move || setting.get())
        }
        None => {
            let position = def.default.as_int().expect("HUD Position is a choice") as u32;
            Arc::new(move || position)
        }
    };
    crate::render_aspect::install(features, view.size, true, hud, view.ui_layout)
}

/// A host's settings store, as [`Host::settings`] and
/// `render_glue::frame_rate` take it.
pub type Settings = Arc<settings::Store>;

/// The settings store of a host that keeps none: every setting at its
/// default, in memory.
pub fn memory_settings() -> Settings {
    Arc::new(settings::Store::defaults(crate::setting_defs::ALL))
}

/// The settings store of a host that keeps the settings file as text
/// rather than a file (the browser's page): every setting loaded from
/// `text` (`settings.toml`'s TOML; empty for none), each save made into
/// the text (`settings::Store::text`, `settings::Store::revision`), no
/// environment and no flags. Returns the problems met, each a line.
pub fn text_settings(text: &str) -> (Settings, Vec<String>) {
    let (store, problems) = settings::Store::load_text(crate::setting_defs::ALL, text, &|_| None, &[]);
    (Arc::new(store), problems.into_iter().map(|p| p.message).collect())
}

/// The browser's switches over `switches`: Firefight and Forge off. Each
/// needs a kit built from the disc into a data root (Firefight's ground,
/// Forge's session map), which the page has none of, and no pre-built kit
/// comes from Live; so their lobby modes, the main menu's FIREFIGHT row,
/// their pages and their content packages are not offered there
/// (`web_runtime::services::page_switches`). Native hosts never call it.
pub fn browser_switches(switches: hooks::Switches) -> hooks::Switches {
    switches
        .with(crate::firefight::feature::FEATURE, false)
        .with(crate::forge_glue::FEATURE, false)
}

/// Audible-audio setup on DirectSound's mixer, every host's that plays
/// sound (boot's audible path, the browser's `install_dsound`): the audio
/// switches (`audio.hrtf`, `audio.distance_reverb`), then the game
/// extensions that play into it (our medals' announcer lines,
/// medal_announcer.rs; the Pogo Stick's piston sounds, pogo_sound.rs) or
/// meter it (`audio.meter`, mixer_meter.rs).
///
/// The mixer guard never spans a `connect` call: one that locked the mixer
/// again on this thread would hang the boot for good (std mutexes are not
/// re-entrant; cd68951b6 hung every audible boot until the guard was dropped
/// first). `audible_mixer_setup_never_deadlocks` guards it.
pub fn setup_audible_mixer(mixer: &Arc<Mutex<audio::Mixer>>, switches: &hooks::Switches) {
    {
        let mut m = mixer.lock().unwrap_or_else(|e| e.into_inner());
        m.set_hrtf(switches.audio_hrtf());
        m.set_distance_reverb(switches.distance_reverb());
    }
    crate::medal_announcer::connect(Arc::clone(mixer));
    crate::pogo_sound::connect(Arc::clone(mixer));
    crate::mixer_meter::connect(Arc::clone(mixer));
}

/// A player's game on `host`, in boot's order: `register_core`, the render
/// stream, `register_late`, Forge, the simulation, the viewer skips and, in
/// a `gpu` build that presents, the frame step. No film, no lockstep, no
/// agent socket and no light host: those are boot's alone. With
/// [`Host::agent`] the agent is in the plan with no listener; the host
/// relays its connections.
pub fn register_game(features: &mut hooks::Registry, host: Host<'_>) -> anyhow::Result<Game> {
    let Host {
        rt,
        vfs,
        settings,
        data_root,
        packages,
        disc,
        live,
        telemetry,
        xa,
        presents,
        agent,
    } = host;
    // The native stages read the maps through these, as boot mounts them.
    #[cfg(feature = "gpu")]
    let native_sources = vfs.clone().map(|vfs| crate::native_map::mount(vfs, None, data_root));
    let core = register_core(
        features,
        CoreInputs {
            rt,
            telemetry,
            vfs: vfs.clone(),
            model: None,
            theater: None,
            campaigns: None,
            settings: settings.clone(),
            live: live.clone(),
            data_root,
            packages,
            level: None,
            show_campaign_loading: presents,
            level_local_profile: false,
            perf_level: false,
            bots: xa.is_some(),
        },
    )?;
    register_render_stream(features)?;
    let late = register_late(
        features,
        LateInputs {
            #[cfg(feature = "gpu")]
            output: None,
            #[cfg(feature = "gpu")]
            viewer_lod: None,
            #[cfg(feature = "gpu")]
            world_line_present: None,
            rt,
            lockstep: crate::lockstep_glue::Config::default(),
            agent: if agent { AgentSource::Relayed } else { AgentSource::None },
            allow_bot_add: true,
            plan_agent_routes: false,
            host_light: false,
            playback: false,
            xa,
            coop_probe: None,
            live: live.clone(),
            settings: settings.clone(),
            map_gate: None,
            disc,
            data_root,
        },
    )?;
    if local_forge(features.switches(), None, false, false, false) {
        crate::forge_glue::install(features, late.agent.as_ref(), vfs, data_root, settings, live)?;
    }
    register_sim(features, rt)?;
    register_viewer_skips(features, false)?;
    // The frame step: render_frame_and_present as Rust, with the native
    // renderer on (docs/engine/render-bridge/display.md, "The frame step").
    #[cfg(feature = "gpu")]
    if presents {
        features
            .add(&render_bridge::render_frame::RenderFrame::default())
            .map_err(anyhow::Error::msg)?;
    }
    Ok(Game {
        core,
        late,
        #[cfg(feature = "gpu")]
        native_sources,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// cd68951b6: the audible path locked the mixer and then called
    /// `mixer_meter::connect`, which locked the same mutex again, and every
    /// audible boot hung forever. Run the real setup with a real mixer on a
    /// thread with a timeout: a deadlock fails the test instead of hanging
    /// it. The switches reach the mixer.
    #[test]
    fn audible_mixer_setup_never_deadlocks() {
        let mixer = Arc::new(Mutex::new(audio::Mixer::new(48_000)));
        let switches = hooks::Switches::default().with("audio.distance_reverb", false);
        let (done, rx) = std::sync::mpsc::channel();
        let m = Arc::clone(&mixer);
        std::thread::spawn(move || {
            setup_audible_mixer(&m, &switches);
            done.send(()).unwrap();
        });
        rx.recv_timeout(std::time::Duration::from_secs(5))
            .expect("the audible mixer setup deadlocked");
        assert!(!mixer.lock().unwrap().distance_reverb());
    }

    /// The browser's switches have Firefight and Forge off, so the lobby
    /// offers neither mode; the native defaults have both on.
    #[test]
    fn the_browser_switches_turn_firefight_and_forge_off() {
        let native = crate::registration::profile_switches(hooks::Switches::defaults(), false);
        assert!(crate::firefight::feature::enabled(&native));
        assert!(crate::forge_glue::enabled(&native));
        let browser = browser_switches(native);
        assert!(!crate::firefight::feature::enabled(&browser));
        assert!(!crate::forge_glue::enabled(&browser));
        assert!(!local_forge(&browser, None, false, false, false));
    }

    /// The browser's settings (`web_runtime::page_settings`): the page's
    /// text in, a settings page's save into the store's text, and that text
    /// loads back with the save, for every setting the game defines.
    #[test]
    fn text_settings_round_trip_a_save() {
        let (store, problems) = text_settings("");
        assert!(problems.is_empty(), "{problems:?}");
        let key = crate::setting_defs::HUD_POSITION.key;
        let before = store.state(key).unwrap().saved;
        store.step(key).unwrap();
        let after = store.state(key).unwrap().saved;
        assert_ne!(after, before);
        assert_eq!(store.revision(), 1);
        let (back, problems) = text_settings(&store.text().unwrap());
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(back.state(key).unwrap().saved, after);
        assert_eq!(back.get(key), Some(after));
    }

    /// The browser's plan (`web_runtime::services::install_plan`): the
    /// page's switches, no data root, packages or disc, no telemetry, and
    /// a Live HLE signed in to a server. It registers, and the features
    /// Live turns on keep off the filesystem with no data root.
    #[test]
    fn the_browser_plan_registers_with_live_and_no_data_root() {
        let rt = Runtime::new(runtime::Guest::new(), runtime::Dispatch::default());
        let live = live_hle::Hle::new(live_hle::LiveConfig {
            enabled: true,
            server_url: Some("https://live.example".into()),
            ..Default::default()
        })
        .unwrap();
        let switches = browser_switches(crate::registration::profile_switches(hooks::Switches::defaults(), false));
        let mut features = hooks::Registry::new(switches);
        let nowhere = Path::new("");
        let game = register_game(
            &mut features,
            Host {
                rt: &rt,
                vfs: None,
                settings: Some(memory_settings()),
                data_root: nowhere,
                packages: nowhere,
                disc: nowhere,
                live: Some(live),
                telemetry: Err("the browser has no telemetry transport".to_owned()),
                xa: None,
                presents: false,
                agent: false,
            },
        );
        assert!(game.is_ok(), "{:#}", game.err().unwrap());
        let store = crate::game_variants::store();
        assert!(store.lock().unwrap().root().is_none(), "the game variant store is in memory");
    }

    /// The browser's plan on the dev server (`agent=1`): the agent and its
    /// tick observer are in it.
    #[test]
    fn the_browser_plan_with_the_agent_has_its_tick_observer() {
        let rt = Runtime::new(runtime::Guest::new(), runtime::Dispatch::default());
        let switches = crate::registration::profile_switches(hooks::Switches::defaults(), false);
        let mut features = hooks::Registry::new(switches);
        let nowhere = Path::new("");
        let game = register_game(
            &mut features,
            Host {
                rt: &rt,
                vfs: None,
                settings: Some(memory_settings()),
                data_root: nowhere,
                packages: nowhere,
                disc: nowhere,
                live: None,
                telemetry: Err("the browser has no telemetry transport".to_owned()),
                xa: None,
                presents: false,
                agent: true,
            },
        )
        .unwrap();
        assert!(game.late.agent.is_some(), "the agent is in the plan");
        let plan = features.build(&hooks::Base).map_err(|c| format!("{c:?}")).unwrap();
        assert!(
            plan.features.iter().any(|f| f.id == "agent" && f.off.is_none()),
            "the tick observer is planned"
        );
    }
}
