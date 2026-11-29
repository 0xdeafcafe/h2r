//! The feature plan boot and the browser share (docs/runtime/web-runtime.md,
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
/// every frame (docs/graphics/high-resolution.md, "Determinism";
/// docs/engine/sim-render-split.md, "6. Render scratch and stamps" and
/// "4. The flare visibility byte"). Boot adds them to a run that draws with
/// the guest's D3D and is not the light host.
pub fn register_render_stream(features: &mut hooks::Registry) -> anyhow::Result<()> {
    crate::render_rng::install(features)?;
    crate::render_scratch::install(features)?;
    crate::flare_store::install(features)
}

/// The Rust simulation every profile runs (the played game, `h2 sim`, the
/// headless host; docs/engine/sim-rewrite.md), and the simulation's
/// lightmap sample, the tick's effect tint (docs/engine/sim-render-split.md,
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
}

/// What [`register_game`] made, kept for the run.
pub struct Game {
    pub core: Core,
    pub late: Late,
}

/// A host's settings store, as [`Host::settings`] and
/// `render_glue::frame_rate` take it.
pub type Settings = Arc<settings::Store>;

/// The settings store of a host that keeps none: every setting at its
/// default, in memory.
pub fn memory_settings() -> Settings {
    Arc::new(settings::Store::defaults(crate::setting_defs::ALL))
}

/// A player's game on `host`, in boot's order: `register_core`, the render
/// stream, `register_late`, Forge, the simulation, the viewer skips and, in
/// a `gpu` build that presents, the frame step. No film, no lockstep, no
/// agent socket and no light host: those are boot's alone.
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
    } = host;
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
            agent: AgentSource::None,
            allow_bot_add: true,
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
    // renderer on (docs/graphics/retire-d3d-display.md, "The frame step").
    #[cfg(feature = "gpu")]
    if presents {
        features
            .add(&render_bridge::render_frame::RenderFrame::default())
            .map_err(anyhow::Error::msg)?;
    }
    Ok(Game { core, late })
}
