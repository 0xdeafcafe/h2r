//! The agent API's `render.*` and `profile.gpu` wire types and method
//! names (docs/extensions/agent/agent-api.md, "Protocol crates";
//! docs/extensions/agent/agent-api-render.md).
//!
//! Its own crate so a new `render.*` method rebuilds only what speaks
//! the render protocol: `game-render`, which answers these methods, the
//! crates above it, and the clients (`h2 agent`, Studio). The core types
//! (`At`, `RpcError`, the session methods) stay in `agent-proto`, and so
//! does `render.markers`, which `game-core` answers.
//!
//! - [`method`]: the `render.*` names, `profile.gpu` and `head.testcard`.
//! - [`frame_graph`]: the frame graph's pass and GPU-time records.
//! - [`compare`]: `render.compare` over RGBA and PNG files, which
//!   `h2 agent frame compare` runs with no game.
//! - `world.pick`: the pick record and its two-word pick ID ([`PickId`]).

mod gpu;
mod render;
mod render_cluster;
mod render_effects;
mod render_first_person;
mod render_flares;
mod render_sun_coverage;
mod world_pick;
pub mod compare;
pub mod frame_graph;

pub use gpu::*;
pub use render::*;
pub use render_cluster::*;
pub use render_effects::*;
pub use render_first_person::*;
pub use render_flares::*;
pub use render_sun_coverage::*;
pub use world_pick::*;

/// The `render.*` method names, `profile.gpu` and `head.testcard`.
/// `session.methods` lists the ones the game registered.
pub mod method {
    /// GPU time per frame-graph stage and pass over a window
    /// ([`crate::GpuProfileParams`], [`crate::GpuProfile`]).
    pub const PROFILE_GPU: &str = "profile.gpu";
    /// Record the next whole frame's passes, draws and targets, or read
    /// the last one recorded ([`crate::FrameParams`]).
    pub const RENDER_FRAME: &str = "render.frame";
    /// The render pipeline's counters: in-between frames and their hold
    /// reasons, the frame-stats counters ([`crate::RenderStats`]).
    pub const RENDER_STATS: &str = "render.stats";
    /// Where the window drew the world marks on its last presents: the
    /// frame kind, a made frame's blend fraction and camera shift, and the
    /// first anchors' window pixels (no params; the first call arms it).
    pub const RENDER_MARKS: &str = "render.marks";
    /// Two PNG files compared pixel by pixel ([`crate::CompareParams`]).
    pub const RENDER_COMPARE: &str = "render.compare";
    /// The frame of a sim tick as a PNG ([`crate::FrameCaptureParams`]).
    pub const RENDER_CAPTURE: &str = "render.capture";
    /// Position the world camera at a loaded player starting location.
    pub const RENDER_SPAWN_VIEW: &str = "render.spawn_view";
    /// Position the world camera at an explicit eye and heading, or release
    /// it ([`crate::ViewParams`]).
    pub const RENDER_VIEW: &str = "render.view";
    /// Move the placed private view to a new pose at once, on the display
    /// frames too ([`crate::ViewParams`], a pose; no reset). Answered when
    /// received, not at a game boundary.
    pub const RENDER_VIEW_LIVE: &str = "render.view.live";
    /// The pose of the view the game draws for a local player, in
    /// `render.view`'s conventions ([`crate::CurrentViewParams`]).
    pub const RENDER_VIEW_CURRENT: &str = "render.view.current";
    /// Turn the local player's view into a free camera the player flies
    /// with their own input, or give it back ([`crate::FlycamParams`]).
    pub const RENDER_FLYCAM: &str = "render.flycam";
    /// Turn the drawn camera by a view-only head-look offset, or recenter
    /// it ([`crate::HeadParams`]).
    pub const RENDER_HEAD: &str = "render.head";
    /// The head-look offset a producer set, and the game views the last
    /// scene turned by it ([`crate::HeadCurrent`]).
    pub const RENDER_HEAD_CURRENT: &str = "render.head.current";
    /// Stream a known test card through the eye encoder in place of the
    /// eyes ([`crate::HeadTestcardParams`]).
    pub const HEAD_TESTCARD: &str = "head.testcard";
    /// Arm a sequence of headless display presents, including in-between frames.
    pub const RENDER_CAPTURE_CLIP: &str = "render.capture_clip";
    /// Read the number of display frames written by a clip capture.
    pub const RENDER_CAPTURE_CLIP_STATUS: &str = "render.capture_clip.status";
    /// The last sealed `FrameScene`'s counts ([`crate::SceneParams`]).
    pub const RENDER_SCENE: &str = "render.scene";
    /// Whether the game has shown what was written at a tick: no native
    /// refresh queued and a frame past it ([`crate::SettledParams`],
    /// [`crate::SettledReply`]).
    pub const RENDER_SETTLED: &str = "render.settled";
    /// The frame step's guest reads outside its `FrameWorld` snapshot, by
    /// frame-ledger step and region ([`crate::RenderCensusParams`],
    /// [`crate::RenderCensus`]).
    pub const RENDER_CENSUS: &str = "render.census";
    /// Why one object is or is not drawn in the last sealed frame, stage by
    /// stage ([`crate::RenderObjectParams`], [`crate::RenderObject`]).
    pub const RENDER_OBJECT: &str = "render.object";
    /// The particle systems the native renderer holds in the last published
    /// frame ([`crate::RenderParticlesParams`], [`crate::RenderParticles`]).
    pub const RENDER_PARTICLES: &str = "render.particles";
    /// The object-shadow tiles of the last frame: each tile's atlas rect,
    /// caster, light and mesh bounds, optionally as PNGs
    /// ([`crate::RenderSunTilesParams`], [`crate::RenderSunTiles`]).
    pub const RENDER_SUN_TILES: &str = "render.sun_tiles";
    /// Where the dynamic sun shadow's static and moving-caster maps are
    /// ([`crate::RenderSunCoverage`]; no params). Answered when received,
    /// not at a game boundary.
    pub const RENDER_SUN_COVERAGE: &str = "render.sun.coverage";
    /// The loaded map's Dynamic cluster records
    /// ([`crate::RenderClusterInfoParams`], [`crate::RenderClusterInfo`]).
    pub const RENDER_CLUSTER_INFO: &str = "render.cluster.info";
    /// Read, set or clear one cluster's override
    /// ([`crate::RenderClusterOverrideParams`]).
    pub const RENDER_CLUSTER_OVERRIDE: &str = "render.cluster.override";
    /// Fetch or apply the map's whole override file
    /// ([`crate::RenderClusterFileParams`]).
    pub const RENDER_CLUSTER_FILE: &str = "render.cluster.file";
    /// The map's cloud layer: the layer in force, where it came from
    /// (`package`, `level` or `none`), each link to a converted level's
    /// own layer, and what did not read (docs/extensions/agent/agent-api-render.md,
    /// "render.clouds").
    pub const RENDER_CLOUDS: &str = "render.clouds";
    /// What is under one point of the main view: structure and objects
    /// along the camera's ray, nearest first ([`crate::RenderPickParams`],
    /// [`crate::RenderPick`]).
    pub const RENDER_PICK: &str = "render.pick";
    /// The one thing under a point of a view and what is behind it, each
    /// a pick record with its pick ID and the source it stands for
    /// ([`crate::WorldPickParams`], [`crate::WorldPick`]).
    pub const WORLD_PICK: &str = "world.pick";
    /// The pixels one dynamic light touched in the next frame that walks,
    /// as a PNG ([`crate::RenderLightsMaskParams`],
    /// [`crate::RenderLightsMaskReply`]).
    pub const RENDER_LIGHTS_MASK: &str = "render.lights.mask";
    /// The lens flare array: each entry's lens, view, visibility byte, test
    /// counts and what the view's last flare pass made of it
    /// ([`crate::RenderFlaresParams`], [`crate::RenderFlares`]).
    pub const RENDER_FLARES: &str = "render.flares";
    /// What the native first-person draw holds now: each instance's object,
    /// definition and render model with its load state, its parts and
    /// sections, and why nothing drew when nothing did
    /// ([`crate::RenderFirstPerson`]; no params).
    pub const RENDER_FIRST_PERSON: &str = "render.first_person";
    /// The last sealed frame's contrail ribbons, effect quads, billboards
    /// and weather plates, each with its material and first vertex
    /// ([`crate::RenderEffectsParams`], [`crate::RenderEffects`]).
    pub const RENDER_EFFECTS: &str = "render.effects";
    /// One frame-graph target or engine texture of the next frame that
    /// walks, written to a PNG ([`crate::RenderTargetParams`],
    /// [`crate::RenderTargetReply`]).
    pub const RENDER_TARGET: &str = "render.target";
    /// A game view's live environment probe of the next frame that walks,
    /// its faces as a cross PNG ([`crate::RenderReflectionProbeParams`],
    /// [`crate::RenderReflectionProbeReply`]).
    pub const RENDER_REFLECTION_PROBE: &str = "render.reflection_probe";
    /// The native particle path's geometry refusals by named check, each
    /// with the first refused draw's shape (no params).
    pub const RENDER_PARTICLES_REFUSALS: &str = "render.particles.refusals";
    /// Arm the in-process two-path comparison for one frame
    /// ([`crate::ParityParams`]); a diagnostic, deleted with the D3D
    /// backend.
    pub const RENDER_PARITY: &str = "render.parity";
    pub const COOP_LOOK: &str = "render.coop_look";
}
