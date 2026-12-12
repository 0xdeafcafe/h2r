//! The agent's `render.frame` and `render.stats` (docs/extensions/agent/agent-api-render.md,
//! "`render`: the frame and the pipeline"), and the FrameScene methods.
//! They live here, not in the `agent` crate, so the agent and `game-core`
//! don't depend on `agent-proto-render`: core's presents, tick marks and
//! the memory recorder reach [`PROBE`], [`CAPTURE`], [`HOSTED`] and
//! [`clip::CLIPS`] through `game_core::capture_hooks` ([`install_hooks`]).
//!
//! [`FrameProbe`] holds the recorder's arming and its last report. The
//! producer is the native frame graph: when the frame owner draws a sealed
//! frame (`native_render::frame_graph`), the game's observer begins a
//! [`private_graph::GraphRecording`] if the probe is armed, tells it each
//! pass, slot, stage, draw, clear and copy of the walk, reads the passes
//! asked for as they end, and publishes the report when the walk is done.
//! Unarmed, a frame costs one relaxed load ([`FrameProbe::armed`]). A pass
//! is a run of work on one pair of attachments; going back to a target
//! makes a new pass.
//!
//! The FrameScene methods (docs/engine/frame-scene/frame-scene.md, sections 9 and 10):
//!
//! - `render.compare`: two PNG files compared ([`agent_proto_render::compare`]).
//! - `render.capture`: the frame of a sim tick as a PNG. [`FrameCapture`]
//!   ([`CAPTURE`]) is told each tick that ends and each present (one
//!   relaxed load each when nothing is asked); the present after the tick
//!   asked for is the frame, which the host's frame writer (the native
//!   frame owner's readback of the presented frame, the game's
//!   `frame_writer`) writes, or which [`FrameProbe`] reads a pass of.
//! - `render.scene`: the host's [`SceneSource`] ([`set_scene_source`]).
//! - `render.object`: why one object is or is not drawn, the host's
//!   [`ObjectSource`] ([`set_object_source`]) over the guest's memory.
//! - `render.particles`: the particle systems of the last published set, the
//!   host's [`ParticlesSource`] ([`set_particles_source`]); CPU only.
//! - `render.sun_tiles`: the object-shadow tiles of the last frame, the host's
//!   [`SunTilesSource`] ([`set_sun_tiles_source`]); `png` reads the atlas back.
//! - `render.pick`: what is under a point of the main view, the host's
//!   [`PickSource`] ([`set_pick_source`]) over the guest's memory.
//! - `render.effects`: the last sealed frame's contrail ribbons, effect
//!   quads, billboards and weather plates with their materials, the host's
//!   [`EffectsSource`] ([`set_effects_source`]); CPU only.
//! - `render.flares`: the lens flare array's entries, their tests and the
//!   last flare pass, the host's [`FlaresSource`] ([`set_flares_source`])
//!   over the guest's memory.
//! - `render.parity`: compares one presented reference frame to a private
//!   rendering of its sealed scene, through the host's [`ParitySource`].
//!
//! `render.picture.*`: the presented frames, live, in a shared-memory ring
//! or a JPEG stream, stays in the agent (`agent::picture`): it names no
//! render type.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use timeline::host_clock::Instant;

use agent_proto::{RpcError, code};
use agent_proto_render::{CaptureCamera, CaptureLighting, CaptureReply, CaptureSource, CompareParams, DrawRecord, FrameCaptureParams, FrameParams, FrameRecord, FrameReply, ParityParams, PassRecord, RenderStats, RenderObject, RenderObjectParams, RenderPickParams, SceneParams, SceneReply, method};
use live_proto::maps::{MapId, Sha256};
use serde_json::{Map, Value};

use agent::{Access, Agent};

pub mod clip;
pub mod private_graph;

/// One draw, as the walk of the frame graph describes it
/// ([`private_graph::GraphRecording::draw`]).
#[derive(Debug, Clone, Default)]
pub struct DrawInfo {
    pub color: String,
    pub depth: Option<String>,
    /// `640x480 Rgba8Unorm`.
    pub target: String,
    /// The stage that made the draw.
    pub entry: String,
    pub primitive: String,
    /// The draw's vertices, or its indices when `indices` is not 0.
    pub vertices: u32,
    pub indices: u32,
    /// `drawn`, or why not.
    pub outcome: String,
    /// Each bound texture's format.
    pub textures: Vec<String>,
    pub program: bool,
    pub blend: bool,
    pub depth_write: bool,
    /// The shader, as [`DrawRecord::vs`].
    pub vs: String,
    /// The depth comparison, as [`DrawRecord::depth_func`].
    pub depth_func: Option<String>,
    /// The view's constant block the draw's stage was given, register
    /// order (`c[0]`..): the probe copies out the ones asked for.
    pub constants: Option<Arc<[[f32; 4]]>>,
    /// The frame-graph targets the draw's stage samples in place, as
    /// [`DrawRecord::samples`].
    pub samples: Vec<String>,
}

/// The recorder. One per process ([`PROBE`]); tests make their own.
pub struct FrameProbe {
    armed: AtomicBool,
    /// The present the host last counted ([`note_present`](Self::note_present)).
    presents: AtomicU64,
    state: Mutex<ProbeState>,
}

struct ProbeState {
    next_seq: u64,
    stage: Stage,
    last: Option<FrameRecord>,
}

enum Stage {
    Idle,
    /// Armed: the next walk records.
    Waiting(Arming),
    /// A walk is recording.
    Graph(Arming),
}

#[derive(Clone)]
struct Arming {
    seq: u64,
    at_present: u64,
    /// Only the frame of this present records (a pass capture's frame);
    /// `None` for the next frame walked.
    only_present: Option<u64>,
    draws: bool,
    max_draws: usize,
    snap: BTreeSet<usize>,
    constants: Vec<i32>,
}

struct Recording {
    arming: Arming,
    // Snapshots become public with their report. A rearm or a reset
    // discards any files still held by this recording.
    files: Vec<private_capture::Written>,
    began: Instant,
    rec: FrameRecord,
    targets: BTreeSet<String>,
}

/// The game's probe.
pub static PROBE: FrameProbe = FrameProbe::new();

impl Default for FrameProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameProbe {
    pub const fn new() -> FrameProbe {
        FrameProbe {
            armed: AtomicBool::new(false),
            presents: AtomicU64::new(0),
            state: Mutex::new(ProbeState {
                next_seq: 1,
                stage: Stage::Idle,
                last: None,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ProbeState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether a frame is wanted: the one check on the frame path.
    #[inline]
    pub fn armed(&self) -> bool {
        self.armed.load(Ordering::Relaxed)
    }

    /// The host counted present `n`; an arming reports the count it saw.
    pub fn note_present(&self, n: u64) {
        self.presents.store(n, Ordering::Relaxed);
    }

    /// Arms for the next frame walked; forgets the last one.
    pub fn arm(&self, p: &FrameParams) -> Result<FrameReply, String> {
        self.arm_at(p, None)
    }

    /// [`arm`](Self::arm), for the frame of present `only` when given.
    fn arm_at(&self, p: &FrameParams, only: Option<u64>) -> Result<FrameReply, String> {
        let draws = p.draws;
        let max_draws = p.max_draws.unwrap_or(FrameParams::DEFAULT_DRAWS);
        if max_draws > FrameParams::MAX_DRAWS {
            return Err(format!("max_draws is at most {}", FrameParams::MAX_DRAWS));
        }
        if p.snap.len() > FrameParams::MAX_SNAPS {
            return Err(format!("snap at most {} passes", FrameParams::MAX_SNAPS));
        }
        if p.constants.len() > FrameParams::MAX_CONSTANTS {
            return Err(format!(
                "constants: at most {} registers",
                FrameParams::MAX_CONSTANTS
            ));
        }
        if let Some(r) = p
            .constants
            .iter()
            .find(|r| !FrameParams::CONSTANT_REGISTERS.contains(r))
        {
            return Err(format!(
                "constants: c{r} is not a register ({}..={})",
                FrameParams::CONSTANT_REGISTERS.start(),
                FrameParams::CONSTANT_REGISTERS.end()
            ));
        }
        if !p.constants.is_empty() && !draws {
            return Err("constants go with draws".into());
        }
        let mut s = self.lock();
        let seq = s.next_seq;
        s.next_seq += 1;
        let at_present = self.presents.load(Ordering::Relaxed);
        let old = std::mem::replace(&mut s.stage, Stage::Waiting(Arming {
            seq,
            at_present,
            only_present: only,
            draws,
            max_draws,
            snap: p.snap.iter().copied().collect(),
            constants: p.constants.clone(),
        }));
        s.last = None;
        self.armed.store(true, Ordering::Relaxed);
        let answer = reply(&s);
        drop(s);
        drop(old);
        Ok(answer)
    }

    /// A superseded pass capture owns only its own display arming. An
    /// independent render.frame request may already have replaced it.
    fn cancel_capture_pass(&self, job: Option<&CaptureJob>) {
        let Some(seq) = job.and_then(|j| j.probe_seq) else { return };
        let mut s = self.lock();
        if s.stage.arming().is_some_and(|a| a.seq == seq) {
            let old = std::mem::replace(&mut s.stage, Stage::Idle);
            self.armed.store(false, Ordering::Relaxed);
            drop(s);
            drop(old);
        }
    }

    /// The last frame, and whether one is still to come.
    pub fn reply(&self) -> FrameReply {
        reply(&self.lock())
    }
}

impl Recording {
    fn draw(&mut self, d: DrawInfo) {
        self.targets.insert(d.color.clone());
        let index = self.rec.totals.draws;
        let pass_index = self.rec.passes.len() - 1;
        let p = self.pass();
        p.target.get_or_insert_with(|| d.target.clone());
        p.draws += 1;
        p.vertices += u64::from(d.vertices);
        p.first_draw.get_or_insert(index);
        *p.outcomes.entry(d.outcome.clone()).or_default() += 1;
        *p.primitives.entry(d.primitive.clone()).or_default() += 1;
        *p.entries.entry(d.entry.clone()).or_default() += 1;
        for t in &d.textures {
            *p.textures.entry(t.clone()).or_default() += 1;
        }
        p.programs += u64::from(d.program);
        p.blended += u64::from(d.blend);
        p.depth_writes += u64::from(d.depth_write);
        let t = &mut self.rec.totals;
        t.draws += 1;
        t.vertices += u64::from(d.vertices);
        *t.outcomes.entry(d.outcome.clone()).or_default() += 1;
        if self.arming.draws {
            if self.rec.draws.len() < self.arming.max_draws {
                let constants = picked_constants(&self.arming.constants, d.constants.as_deref());
                self.rec.draws.push(DrawRecord {
                    index,
                    pass: pass_index,
                    entry: d.entry,
                    primitive: d.primitive,
                    vertices: d.vertices,
                    indices: d.indices,
                    outcome: d.outcome,
                    textures: d.textures,
                    program: d.program,
                    blend: d.blend,
                    depth_write: d.depth_write,
                    vs: d.vs,
                    depth_func: d.depth_func,
                    constants,
                    samples: d.samples,
                });
            } else {
                self.rec.truncated = true;
            }
        }
    }

    fn pass(&mut self) -> &mut PassRecord {
        self.rec.passes.last_mut().expect("a pass begins before its work")
    }
}

impl Stage {
    fn arming(&self) -> Option<&Arming> {
        match self {
            Self::Idle => None,
            Self::Waiting(a) | Self::Graph(a) => Some(a),
        }
    }
}

fn reply(s: &ProbeState) -> FrameReply {
    let arming = s.stage.arming();
    FrameReply {
        armed: arming.is_some(),
        seq: arming.map(|a| a.seq),
        armed_at_present: arming.map(|a| a.at_present),
        frame: s.last.clone(),
    }
}

/// What `render.stats` reads, each `None` where that piece isn't running.
pub struct RenderSources {
    pub display_rate: Box<dyn Fn() -> Option<agent_proto_render::DisplayRateStats> + Send>,
    pub ui: Box<dyn Fn() -> Option<agent_proto_render::UiStats> + Send>,
    pub effects: Box<dyn Fn() -> Option<agent_proto_render::EffectStats> + Send>,
    pub counters: Box<dyn Fn() -> Option<Value> + Send>,
    pub vr_cull: Box<dyn Fn() -> Option<agent_proto_render::VrCullStats> + Send>,
    pub water: Box<dyn Fn() -> Option<agent_proto_render::WaterStats> + Send>,
    pub uploads: Box<dyn Fn() -> Option<agent_proto_render::UploadStats> + Send>,
    pub targets: Box<dyn Fn() -> Option<std::collections::BTreeMap<String, agent_proto_render::TargetKindStats>> + Send>,
    pub reflections: Box<dyn Fn() -> Option<agent_proto_render::ReflectionStats> + Send>,
}

/// Adds the frame recorders (over `probe`) and `render.stats` (over `sources`).
pub fn add_methods(agent: &Agent, probe: &'static FrameProbe, sources: RenderSources) {
    {
        agent.add_method(method::RENDER_FRAME, Access::Read, move |v| {
            let p: FrameParams = if v.is_null() {
                FrameParams::default()
            } else {
                serde_json::from_value(v)
                    .map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))?
            };
            let probe = if p.source == Some(agent_proto_render::frame_graph::Source::Private) {
                if !private_capture_available() {
                    return Err(RpcError::new(code::UNAVAILABLE, "no private-target scene renderer registered"));
                }
                &private_graph::PROBE
            } else {
                probe
            };
            let r = if p.arm {
                probe
                    .arm(&p)
                    .map_err(|e| RpcError::new(code::INVALID_PARAMS, e))?
            } else {
                if p.draws || p.max_draws.is_some() || !p.snap.is_empty() || !p.constants.is_empty() {
                    return Err(RpcError::new(
                        code::INVALID_PARAMS,
                        "draws, max_draws, snap and constants go with arm",
                    ));
                }
                probe.reply()
            };
            serde_json::to_value(r).map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))
        });
    }
    agent.add_method(method::RENDER_STATS, Access::Read, move |v| {
        if !(v.is_null() || v.as_object().is_some_and(Map::is_empty)) {
            return Err(RpcError::new(
                code::INVALID_PARAMS,
                "render.stats takes no params",
            ));
        }
        let s = RenderStats {
            display_frame: private_graph::display_stats(),
            private_frame: private_graph::last_stats(),
            display_rate: (sources.display_rate)(),
            ui: (sources.ui)(),
            effects: (sources.effects)(),
            vr_cull: (sources.vr_cull)(),
            counters: (sources.counters)().unwrap_or(Value::Null),
            water: (sources.water)(),
            uploads: (sources.uploads)(),
            targets: (sources.targets)(),
            reflections: (sources.reflections)(),
        };
        serde_json::to_value(s).map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))
    });
}

/// The shape of `render.pick`'s params: a finite point, a known unit, a
/// limit above 0.
fn validate_pick(p: &RenderPickParams) -> Result<(), RpcError> {
    let bad = |m: String| RpcError::new(code::INVALID_PARAMS, m);
    if !(p.x.is_finite() && p.y.is_finite()) || p.x < 0.0 || p.y < 0.0 {
        return Err(bad("x and y are window pixels or 0..1 fractions: finite and not negative".into()));
    }
    match p.unit.as_deref() {
        None | Some("pixels") | Some("fraction") => {}
        Some(other) => return Err(bad(format!("unit {other:?} is not pixels or fraction"))),
    }
    if p.unit.as_deref() == Some("fraction") && (p.x > 1.0 || p.y > 1.0) {
        return Err(bad("a fraction is 0..1".into()));
    }
    if p.limit == Some(0) {
        return Err(bad("limit is at least 1".into()));
    }
    Ok(())
}

// ---- render.scene and render.parity: filled by the host ----

/// Fills `render.scene` (boot's scene glue registers it).
pub type SceneSource = fn(dump: bool) -> Result<agent_proto_render::SceneReply, String>;

/// Fills `render.object`: the object stages for `handle` in `view` (`None`
/// the first game view) at the last sealed frame, read with the guest's
/// memory. The agent sets `id`.
pub type ObjectSource =
    fn(&mut dyn guest_layout::GuestMemory, handle: u32, view: Option<&str>) -> Result<RenderObject, String>;

/// Fills `render.particles`: the systems of the last published set, as the
/// params ask. Reads CPU-side state only.
pub type ParticlesSource = fn(&agent_proto_render::RenderParticlesParams) -> Result<agent_proto_render::RenderParticles, String>;

/// Fills `render.pick`: what is under a point of a view at the last sealed
/// frame, read with the guest's memory (the objects' spheres, the world's
/// ray). The agent has checked the params' shape.
pub type PickSource =
    fn(&mut dyn guest_layout::GuestMemory, &agent_proto_render::RenderPickParams) -> Result<agent_proto_render::RenderPick, String>;

/// Fills `render.effects`: the effect items of the last sealed frame as the
/// params ask.
pub type EffectsSource = fn(&agent_proto_render::RenderEffectsParams) -> Result<agent_proto_render::RenderEffects, String>;

/// Fills `render.flares`: the flare array's entries as the params ask, read
/// with the guest's memory.
pub type FlaresSource =
    fn(&mut dyn guest_layout::GuestMemory, &agent_proto_render::RenderFlaresParams) -> Result<agent_proto_render::RenderFlares, String>;

/// Fills `render.first_person`: the native first-person draw's record.
pub type FirstPersonSource = fn() -> agent_proto_render::RenderFirstPerson;

mod parity;
pub use parity::{ParityRequest, ParitySource};

/// What the light probe is asked
/// (docs/extensions/agent/agent-api-render-checks.md, "render.pick" and
/// "render.lights.mask").
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightsRequest {
    /// The lights at a point, as fractions of the window.
    Point { u: f32, v: f32 },
    /// The pixels light `n` touched.
    Mask { n: u32 },
}

/// The probe's answer.
pub enum LightsAnswer {
    Point { lights: Vec<agent_proto_render::PickLight>, skipped: u32 },
    Mask { n: u32, position: [f32; 3], size: (u32, u32), lit: Vec<u8>, skipped: u32 },
}

/// Fills `pick`'s `lights` and `render.lights.mask`: the renderer arms its
/// next walking frame for the request, answers the arming's number, and
/// hands the answer over when that frame has walked and been read back
/// (`None` until then).
#[derive(Clone, Copy)]
pub struct LightsSource {
    pub arm: fn(&LightsRequest) -> Result<u64, String>,
    pub take: fn(u64) -> Option<Result<LightsAnswer, String>>,
}

/// Registers the light probe's source (the game's renderer glue).
pub fn set_lights_source(f: LightsSource) {
    HOSTED.set_lights_source(f);
}

/// A render target's pixels, tightly packed RGBA8 rows.
pub struct TargetImage {
    pub size: (u32, u32),
    /// The texture's format as the renderer holds it.
    pub format: String,
    pub rgba: Vec<u8>,
}

/// Fills `render.target`: the renderer arms its next walking frame for the
/// params' source, answers the arming's number, and hands the image over
/// when that frame has walked (`None` until then).
#[derive(Clone, Copy)]
pub struct TargetSource {
    pub arm: fn(&agent_proto_render::RenderTargetParams) -> Result<u64, String>,
    pub take: fn(u64) -> Option<Result<TargetImage, String>>,
}

/// Fills `render.reflection_probe`: the renderer arms its next walking
/// frame for the view's probe, answers the arming's number, and hands the
/// cross over when that frame has walked (`None` until then).
#[derive(Clone, Copy)]
pub struct ReflectionProbeSource {
    pub arm: fn(&agent_proto_render::RenderReflectionProbeParams) -> Result<u64, String>,
    pub take: fn(u64) -> Option<Result<TargetImage, String>>,
}

/// Writes the probe's cross `image` to `path` and describes it: four
/// faces across, three down, so a face is a third of its height.
fn write_probe(path: &Path, image: TargetImage) -> Result<agent_proto_render::RenderReflectionProbeReply, RpcError> {
    let (width, height) = image.size;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| RpcError::new(code::UNAVAILABLE, format!("{}: {e}", dir.display())))?;
    }
    agent_proto_render::compare::write_png(path, &agent_proto_render::compare::Rgba { width, height, pixels: image.rgba })
        .map_err(|e| RpcError::new(code::UNAVAILABLE, e.to_string()))?;
    Ok(agent_proto_render::RenderReflectionProbeReply { path: path.display().to_string(), width, height, face: height / 3, format: image.format })
}

/// Writes `image` as `target-<seq>.png` under `dir` and describes it.
fn write_target(dir: &Path, seq: u64, image: TargetImage) -> Result<agent_proto_render::RenderTargetReply, RpcError> {
    let path = dir.join(format!("target-{}-{seq}.png", std::process::id()));
    let (width, height) = image.size;
    agent_proto_render::compare::write_png(&path, &agent_proto_render::compare::Rgba { width, height, pixels: image.rgba })
        .map_err(|e| RpcError::new(code::UNAVAILABLE, e.to_string()))?;
    Ok(agent_proto_render::RenderTargetReply { path: path.display().to_string(), width, height, format: image.format })
}

/// The window fractions `(u, v)` of a pick's point, as the pick reads it.
fn pick_fraction(p: &RenderPickParams, window: [u32; 2]) -> (f32, f32) {
    let fraction = match p.unit.as_deref() {
        Some("fraction") => true,
        Some("pixels") => false,
        _ => p.x <= 1.0 && p.y <= 1.0,
    };
    if fraction || window[0] == 0 || window[1] == 0 {
        (p.x, p.y)
    } else {
        (p.x / window[0] as f32, p.y / window[1] as f32)
    }
}

/// Writes a light's mask as `lights-<seq>.png` under `dir` and describes it.
fn write_mask(
    dir: &Path,
    seq: u64,
    n: u32,
    position: [f32; 3],
    size: (u32, u32),
    lit: &[u8],
    skipped: u32,
) -> Result<agent_proto_render::RenderLightsMaskReply, RpcError> {
    let path = dir.join(format!("lights-{}-{seq}.png", std::process::id()));
    let (width, height) = size;
    let pixels: Vec<u8> = lit.iter().flat_map(|&l| [l, l, l, 255]).collect();
    agent_proto_render::compare::write_png(&path, &agent_proto_render::compare::Rgba { width, height, pixels })
        .map_err(|e| RpcError::new(code::UNAVAILABLE, e.to_string()))?;
    Ok(agent_proto_render::RenderLightsMaskReply {
        n,
        position,
        path: path.display().to_string(),
        width,
        height,
        lit: lit.iter().filter(|&&l| l != 0).count() as u64,
        skipped,
    })
}

/// One tile's atlas region as grey pixels, 255 the cleared far plane.
pub struct SunTilePng {
    /// The tile's key ([`agent_proto_render::RenderSunTile::id`]).
    pub id: u64,
    pub size: (u32, u32),
    pub gray: Vec<u8>,
}

/// Fills `render.sun_tiles`: the last frame's tiles, and for `png` the
/// atlas read back by the next walking frame (the arming's number, then
/// the regions when that frame has walked; `None` until then).
#[derive(Clone, Copy)]
pub struct SunTilesSource {
    pub tiles: fn() -> Result<agent_proto_render::RenderSunTiles, String>,
    pub arm_png: fn() -> Result<u64, String>,
    pub take_png: fn(u64) -> Option<Result<Vec<SunTilePng>, String>>,
}

/// Registers `render.sun_tiles`' source (the game's renderer glue).
pub fn set_sun_tiles_source(f: SunTilesSource) {
    HOSTED.set_sun_tiles_source(f);
}

/// Writes each tile's region as `sun-tile-<pid>-<seq>-<id>.png` under `dir`
/// and names it in the tile's `path`.
fn write_sun_tiles(
    dir: &Path,
    seq: u64,
    pngs: Vec<SunTilePng>,
    answer: &mut agent_proto_render::RenderSunTiles,
) -> Result<(), RpcError> {
    for png in pngs {
        let Some(tile) = answer.tiles.iter_mut().find(|t| t.id == png.id) else { continue };
        let path = dir.join(format!("sun-tile-{}-{seq}-{:x}.png", std::process::id(), png.id));
        let (width, height) = png.size;
        let pixels: Vec<u8> = png.gray.iter().flat_map(|&g| [g, g, g, 255]).collect();
        agent_proto_render::compare::write_png(&path, &agent_proto_render::compare::Rgba { width, height, pixels })
            .map_err(|e| RpcError::new(code::UNAVAILABLE, e.to_string()))?;
        tile.path = Some(path.display().to_string());
    }
    Ok(())
}

/// Fills `render.sun.coverage`: the sun shadow's coverage as of the last
/// planned frame, `None` when there is none. Called on a connection's
/// thread, so it reads only what the renderer published.
pub type SunCoverageSource = fn() -> Option<agent_proto_render::SunShadowCoverage>;

/// Registers `render.sun.coverage`' source (the game's renderer glue).
pub fn set_sun_coverage_source(f: SunCoverageSource) {
    HOSTED.set_sun_coverage_source(f);
}

/// Registers `render.cluster.*`'s source (the game's renderer glue).
pub fn set_cluster_source(f: crate::render_cluster::ClusterSource) {
    HOSTED.set_cluster_source(f);
}

/// The host's scene and parity sources, and the last tick that ended.
pub struct Hosted {
    scene: Mutex<Option<SceneSource>>,
    object: Mutex<Option<ObjectSource>>,
    pick: Mutex<Option<PickSource>>,
    flares: Mutex<Option<FlaresSource>>,
    first_person: Mutex<Option<FirstPersonSource>>,
    effects: Mutex<Option<EffectsSource>>,
    particles: Mutex<Option<ParticlesSource>>,
    sun_tiles: Mutex<Option<SunTilesSource>>,
    sun_coverage: Mutex<Option<SunCoverageSource>>,
    cluster: Mutex<Option<crate::render_cluster::ClusterSource>>,
    target: Mutex<Option<TargetSource>>,
    reflection_probe: Mutex<Option<ReflectionProbeSource>>,
    parity: Mutex<Option<ParitySource>>,
    lights: Mutex<Option<LightsSource>>,
    /// The last tick that ended; `u64::MAX` before the first.
    last_tick: AtomicU64,
}

/// The game's.
pub static HOSTED: Hosted = Hosted::new();

impl Default for Hosted {
    fn default() -> Self {
        Self::new()
    }
}

impl Hosted {
    pub const fn new() -> Hosted {
        Hosted {
            scene: Mutex::new(None),
            object: Mutex::new(None),
            pick: Mutex::new(None),
            flares: Mutex::new(None),
            first_person: Mutex::new(None),
            effects: Mutex::new(None),
            particles: Mutex::new(None),
            sun_tiles: Mutex::new(None),
            sun_coverage: Mutex::new(None),
            cluster: Mutex::new(None),
            target: Mutex::new(None),
            reflection_probe: Mutex::new(None),
            parity: Mutex::new(None),
            lights: Mutex::new(None),
            last_tick: AtomicU64::new(u64::MAX),
        }
    }

    pub fn set_scene_source(&self, f: SceneSource) {
        *self.scene.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    pub fn set_parity_source(&self, f: Option<ParitySource>) {
        *self.parity.lock().unwrap_or_else(|e| e.into_inner()) = f;
    }

    pub fn set_object_source(&self, f: ObjectSource) {
        *self.object.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    pub fn set_particles_source(&self, f: ParticlesSource) {
        *self.particles.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    fn particles_source(&self) -> Option<ParticlesSource> {
        *self.particles.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_sun_tiles_source(&self, f: SunTilesSource) {
        *self.sun_tiles.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    fn sun_tiles_source(&self) -> Option<SunTilesSource> {
        *self.sun_tiles.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_sun_coverage_source(&self, f: SunCoverageSource) {
        *self.sun_coverage.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    fn sun_coverage_source(&self) -> Option<SunCoverageSource> {
        *self.sun_coverage.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_cluster_source(&self, f: crate::render_cluster::ClusterSource) {
        *self.cluster.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    pub(crate) fn cluster_source(&self) -> Option<crate::render_cluster::ClusterSource> {
        *self.cluster.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_pick_source(&self, f: PickSource) {
        *self.pick.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    pub fn set_target_source(&self, f: TargetSource) {
        *self.target.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    pub fn set_lights_source(&self, f: LightsSource) {
        *self.lights.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    fn lights_source(&self) -> Option<LightsSource> {
        *self.lights.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn target_source(&self) -> Option<TargetSource> {
        *self.target.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_reflection_probe_source(&self, f: ReflectionProbeSource) {
        *self.reflection_probe.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    fn reflection_probe_source(&self) -> Option<ReflectionProbeSource> {
        *self.reflection_probe.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn pick_source(&self) -> Option<PickSource> {
        *self.pick.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_effects_source(&self, f: EffectsSource) {
        *self.effects.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    fn effects_source(&self) -> Option<EffectsSource> {
        *self.effects.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_flares_source(&self, f: FlaresSource) {
        *self.flares.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    pub fn set_first_person_source(&self, f: FirstPersonSource) {
        *self.first_person.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    fn first_person_source(&self) -> Option<FirstPersonSource> {
        *self.first_person.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn flares_source(&self) -> Option<FlaresSource> {
        *self.flares.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn object_source(&self) -> Option<ObjectSource> {
        *self.object.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn scene_source(&self) -> Option<SceneSource> {
        *self.scene.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn parity_source(&self) -> Option<ParitySource> {
        *self.parity.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The last tick that ended, as the host's tick observer said
    /// ([`FrameCapture::tick_ended`]).
    pub fn last_tick(&self) -> Option<u64> {
        let t = self.last_tick.load(Ordering::Relaxed);
        (t != u64::MAX).then_some(t)
    }

    fn note_tick(&self, tick: u64) {
        self.last_tick.store(tick, Ordering::Relaxed);
    }

    /// `render.scene`: the source's answer, or why there is none.
    pub fn scene(&self, dump: bool) -> Result<SceneReply, RpcError> {
        let f = self.scene_source().ok_or_else(|| {
            RpcError::new(
                code::UNAVAILABLE,
                "no scene has been built: render.scene reads the native renderer's FrameScene \
                 (docs/engine/frame-scene/frame-scene.md, slice 1), and nothing registered one",
            )
        })?;
        f(dump).map_err(|e| RpcError::new(code::UNAVAILABLE, e))
    }

    /// The sealed scene's summary hash, when there is a source and a sealed
    /// scene.
    fn scene_hash(&self) -> Option<String> {
        let f = self.scene_source()?;
        f(false).ok().filter(|s| s.sealed).map(|s| s.hash)
    }
}

/// Registers `render.object`'s source (boot's scene glue).
pub fn set_object_source(f: ObjectSource) {
    HOSTED.set_object_source(f);
}

/// Registers `render.particles`' source (the game's particle host).
pub fn set_particles_source(f: ParticlesSource) {
    HOSTED.set_particles_source(f);
}

/// Registers `render.reflection_probe`'s source (the game's renderer glue).
pub fn set_reflection_probe_source(f: ReflectionProbeSource) {
    HOSTED.set_reflection_probe_source(f);
}

/// Registers `render.target`'s source (the game's renderer glue).
pub fn set_target_source(f: TargetSource) {
    HOSTED.set_target_source(f);
}

/// Registers `render.pick`'s source (boot's scene glue).
pub fn set_pick_source(f: PickSource) {
    HOSTED.set_pick_source(f);
}

/// Registers `render.effects`' source (boot's scene glue).
pub fn set_effects_source(f: EffectsSource) {
    HOSTED.set_effects_source(f);
}

/// Registers `render.first_person`'s source (boot's scene glue).
pub fn set_first_person_source(f: FirstPersonSource) {
    HOSTED.set_first_person_source(f);
}

/// Registers `render.flares`' source (boot's scene glue).
pub fn set_flares_source(f: FlaresSource) {
    HOSTED.set_flares_source(f);
}

/// Registers `render.scene`'s source (boot's scene glue).
pub fn set_scene_source(f: SceneSource) {
    HOSTED.set_scene_source(f);
}

/// Registers the reference and private rendering pair for `render.parity`.
pub fn set_parity_source(source: Option<ParitySource>) {
    HOSTED.set_parity_source(source);
}

// ---- render.capture ----

mod private_capture;
pub use private_capture::{PrivateCaptureScene, PrivateCaptureSource, PrivateCaptureWrite, private_capture_available, set_private_capture_source};

fn capture_interrupted() -> RpcError {
    RpcError::new(code::INTERRUPTED, "a later render.capture or a renderer reset replaced this one")
}

/// Asks Lighting Dynamic's live bounce for its fixed point
/// (`render.capture {gi: "converged"}`).
fn gi_request_converged() {
    #[cfg(feature = "gpu")]
    native_render::live_bounce::request_converged();
}

/// Whether the live bounce has no request pending; true without a renderer.
fn gi_converged() -> bool {
    #[cfg(feature = "gpu")]
    return native_render::live_bounce::converged();
    #[cfg(not(feature = "gpu"))]
    true
}

/// `render.capture`'s state: the frame of a tick, by tick. One per process
/// ([`CAPTURE`]); tests make their own.
///
/// The host calls [`tick_ended`](Self::tick_ended) after each game tick and
/// [`present`](Self::present) at each present (both on the game thread;
/// one relaxed load each when nothing is asked). The first present after
/// the tick asked for has ended is the tick's frame. Its image comes from
/// the host's frame writer ([`wanted`](Self::wanted),
/// [`written`](Self::written), on whatever thread presents), or, with
/// `pass`, from [`FrameProbe`]'s snapshot of that pass: the probe is armed
/// at that present for the frame sealed after it, and only that frame's
/// walk records.
pub struct FrameCapture {
    /// A capture waits for its present: the tick and present calls look.
    pending: AtomicBool,
    source_armed: AtomicBool,
    /// The present whose image the frame writer should write; 0 for none.
    want: AtomicU64,
    probe: &'static FrameProbe,
    hosted: &'static Hosted,
    state: Mutex<CaptureState>,
    map_source: Mutex<Option<Arc<CaptureMapSource>>>,
}

type CaptureMapSource = dyn Fn(&str) -> Option<(MapId, String)> + Send + Sync;

struct CaptureState {
    /// The host can write presented frames.
    writer: bool,
    next_seq: u64,
    job: Option<CaptureJob>,
    private: private_capture::PrivateState,
}

struct CaptureJob {
    seq: u64,
    /// None selects the next sealed present during boot, before there is a simulation tick.
    target: Option<u64>,
    pass: Option<usize>,
    /// The probe's arming, with `pass`.
    probe_seq: Option<u64>,
    /// The tick and present it became.
    bound: Option<(u64, u64)>,
    /// `gi: "converged"`: the presents still to wait for the live bounce.
    gi_wait: Option<u32>,
    /// The timeout's answer.
    gi_error: Option<String>,
    scene_hash: Option<String>,
    path: PathBuf,
    source: Option<CaptureSourceJob>,
    /// The frame writer's result, or why it failed before.
    outcome: Option<Result<Option<Sha256>, String>>,
}

struct CaptureSourceJob {
    game_id: String,
    drawn: Option<(String, CaptureCamera)>,
    frame: Option<(String, MapId, CaptureCamera)>,
}

/// The frame writer's destination and whether the exact PNG needs a digest.
#[derive(Debug, PartialEq, Eq)]
pub struct CaptureWrite {
    pub path: PathBuf,
    pub digest: bool,
}

/// The game's.
pub static CAPTURE: FrameCapture = FrameCapture::new(&PROBE, &HOSTED);

/// Puts the game's recorder, capture and clip where core's presents, tick
/// marks and memory recorder call them (`game_core::capture_hooks`). The
/// game's registration calls it before the first present.
pub fn install_hooks() {
    crate::capture_hooks::set(crate::capture_hooks::CaptureHooks {
        present: |n| {
            PROBE.note_present(n);
            CAPTURE.present(n);
            #[cfg(feature = "gpu")]
            clip::CLIPS.present(n);
        },
        tick_ended: |tick| CAPTURE.tick_ended(tick),
        last_tick: || HOSTED.last_tick(),
    });
}

impl FrameCapture {
    pub const fn new(probe: &'static FrameProbe, hosted: &'static Hosted) -> FrameCapture {
        FrameCapture {
            pending: AtomicBool::new(false),
            source_armed: AtomicBool::new(false),
            want: AtomicU64::new(0),
            probe,
            hosted,
            map_source: Mutex::new(None),
            state: Mutex::new(CaptureState {
                writer: false,
                next_seq: 1,
                job: None,
                private: private_capture::PrivateState::new(),
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, CaptureState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The host writes presented frames (the game's `frame_writer`, once a
    /// native renderer presents them): whole-frame captures are possible.
    pub fn set_writer(&self) {
        self.lock().writer = true;
    }

    /// The host resolves a drawn map's cache alias to its installed package and base name.
    pub fn set_map_source(
        &self,
        source: impl Fn(&str) -> Option<(MapId, String)> + Send + Sync + 'static,
    ) {
        *self.map_source.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(source));
    }

    /// The renderer applied this spawn view to the frame in progress.
    /// Resolves the map and the pose only for an armed provenance capture.
    pub fn note_drawn_camera(&self, read: impl FnOnce() -> Option<(String, CaptureCamera)>) {
        if self.source_armed.load(Ordering::Relaxed)
            && let Some(source) = self.lock().job.as_mut().and_then(|j| j.source.as_mut())
        {
            source.drawn = read();
        }
    }

    /// The old map's draw can no longer be used for a provenance capture.
    pub fn clear_drawn_camera(&self) {
        self.note_drawn_camera(|| None);
    }

    /// Arms for `p.tick` (default: the tick after the last one ended); the
    /// image goes under `dir`. Replaces a capture still waiting. Answers
    /// the arming's number for [`finish`](Self::finish).
    pub fn arm(&self, p: &FrameCaptureParams, dir: &Path) -> Result<u64, RpcError> {
        if let Some(id) = &p.game_id
            && (p.pass.is_some() || !live_proto::game::valid_id(id))
        {
            return Err(RpcError::new(
                code::INVALID_PARAMS,
                "game_id must be a valid Live id and can only accompany a whole-frame capture",
            ));
        }
        if p.gi.is_some() && p.is_private() {
            return Err(RpcError::new(code::INVALID_PARAMS, "gi captures the displayed frame and cannot be combined with lighting or options"));
        }
        if p.is_private() {
            if p.pass.is_some() {
                return Err(RpcError::new(code::INVALID_PARAMS, "lighting and options select a whole scene and cannot be combined with pass"));
            }
            if p.game_id.is_some() {
                return Err(RpcError::new(code::INVALID_PARAMS, "game_id captures the displayed frame and cannot be combined with lighting or options"));
            }
            let options = p.options.clone().unwrap_or_default();
            options.check().map_err(|e| RpcError::new(code::INVALID_PARAMS, e))?;
            // The mode the capture draws: `lighting`, else the options'
            // own, else retail.
            let named = options.lighting.as_deref().map(|name| {
                serde_json::from_value::<CaptureLighting>(serde_json::Value::String(name.into()))
                    .map_err(|e| RpcError::new(code::INVALID_PARAMS, format!("options.lighting: {e}")))
            });
            let lighting = match (p.lighting, named.transpose()?) {
                (Some(a), Some(b)) if a != b => {
                    return Err(RpcError::new(code::INVALID_PARAMS, "lighting and options.lighting name different modes"));
                }
                (Some(l), _) | (None, Some(l)) => l,
                (None, None) => CaptureLighting::Retail,
            };
            return self.arm_private(lighting, p.options.is_some().then_some(options), p.tick, dir);
        }
        let target = if let Some(last) = self.hosted.last_tick() {
            let target = p.tick.unwrap_or(last + 1);
            if target <= last {
                return Err(RpcError::new(
                    code::INVALID_PARAMS,
                    format!("tick {target} has ended (the last was {last}); ask for a later one"),
                ));
            }
            if target - last > FrameCaptureParams::MAX_AHEAD {
                return Err(RpcError::new(
                    code::INVALID_PARAMS,
                    format!("tick {target} is more than {} ticks ahead of {last}", FrameCaptureParams::MAX_AHEAD),
                ));
            }
            Some(target)
        } else if p.tick.is_none() && p.pass.is_none() && p.game_id.is_none() {
            None
        } else {
            return Err(RpcError::new(code::UNAVAILABLE, "no game tick has ended yet"));
        };
        let mut s = self.lock();
        if p.pass.is_none() && !s.writer {
            return Err(RpcError::new(
                code::UNAVAILABLE,
                "no frame writer: this run has no renderer to read a presented frame back from",
            ));
        }
        let seq = s.next_seq;
        s.next_seq += 1;
        let job = CaptureJob {
            seq,
            target,
            pass: p.pass,
            probe_seq: None,
            bound: None,
            gi_wait: p.gi.map(|_| FrameCaptureParams::GI_WAIT_PRESENTS),
            gi_error: None,
            scene_hash: None,
            path: dir.join(match target {
                Some(tick) => format!("capture-{}-{seq}-tick-{tick}.png", std::process::id()),
                None => format!("capture-{}-{seq}-boot.png", std::process::id()),
            }),
            source: p.game_id.clone().map(|game_id| CaptureSourceJob {
                game_id,
                drawn: None,
                frame: None,
            }),
            outcome: None,
        };
        self.probe.cancel_capture_pass(s.job.as_ref());
        s.private.active = None;
        s.job = Some(job);
        if p.gi.is_some() {
            gi_request_converged();
        }
        self.want.store(0, Ordering::Relaxed);
        self.source_armed.store(p.game_id.is_some(), Ordering::Relaxed);
        self.pending.store(true, Ordering::Relaxed);
        Ok(seq)
    }

    /// Arms the probe for pass `pass` of the frame of present `n`, which
    /// the frame step seals after the present hook that calls this.
    fn arm_probe(&self, pass: usize, n: u64) -> Result<u64, RpcError> {
        let r = self
            .probe
            .arm_at(
                &FrameParams {
                    arm: true,
                    snap: vec![pass],
                    ..Default::default()
                },
                Some(n),
            )
            .map_err(|e| RpcError::new(code::INVALID_PARAMS, e))?;
        r.seq
            .ok_or_else(|| RpcError::new(code::UNAVAILABLE, "the frame recorder didn't arm"))
    }

    /// After each game tick, on the game thread: the tick that ended (the
    /// game's own count, as `at.tick`).
    pub fn tick_ended(&self, tick: u64) {
        self.hosted.note_tick(tick);
    }

    /// Present `n` begins (as `render.frame` and `frame-N.png` number
    /// them), on the game thread before the frame step seals its frame.
    pub fn present(&self, n: u64) {
        self.bind(n, false);
    }

    /// The frame writer has a sealed frame for this present. A boot without a
    /// simulation tick can have empty swaps between its loading frames.
    pub fn sealed_present(&self, n: u64) {
        self.bind(n, true);
    }

    fn bind(&self, n: u64, sealed: bool) {
        self.bind_gi(n, sealed, gi_converged);
    }

    /// [`bind`](Self::bind) with the live bounce's answer to "converged?"
    /// given, so a test can hold it.
    fn bind_gi(&self, n: u64, sealed: bool, converged: impl Fn() -> bool) {
        if !self.pending.load(Ordering::Relaxed) {
            return;
        }
        let last = self.hosted.last_tick();
        let (seq, drawn) = {
            let mut s = self.lock();
            let Some(j) = &mut s.job else {
                return;
            };
            if sealed != j.target.is_none() || j.bound.is_some() || j.outcome.is_some() {
                return;
            }
            // A view belongs only to this present. Dropping a draw from an
            // early present prevents a later, camera-less frame using it.
            let drawn = j.source.as_mut().and_then(|source| source.drawn.take());
            if j.target.is_some_and(|target| last.is_none_or(|tick| tick < target)) {
                return;
            }
            let tick = last.unwrap_or(0);
            if j.source.is_some() && drawn.is_none() {
                return;
            }
            // `gi: "converged"`: this present waits while the bounce's burst
            // is pending, up to the limit.
            if let Some(left) = j.gi_wait
                && !converged()
            {
                if left == 0 {
                    j.gi_error = Some(format!(
                        "gi converged: the live bounce had not converged after {} presents (is Lighting Dynamic's live mode drawing?)",
                        FrameCaptureParams::GI_WAIT_PRESENTS
                    ));
                    self.pending.store(false, Ordering::Relaxed);
                    self.source_armed.store(false, Ordering::Relaxed);
                } else {
                    j.gi_wait = Some(left - 1);
                }
                return;
            }
            j.bound = Some((tick, n));
            self.pending.store(false, Ordering::Relaxed);
            self.source_armed.store(false, Ordering::Relaxed);
            (j.seq, drawn)
        };
        // The sources are the host's. Call them without the capture lock.
        let frame = drawn.and_then(|(map, camera)| {
            let source = self.map_source.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
            let (id, base) = source(&map)?;
            Some((id, base, camera))
        });
        let hash = self.hosted.scene_hash();
        if let Some(j) = &mut self.lock().job
            && j.seq == seq
        {
            j.scene_hash = hash;
            if let Some(source) = &mut j.source {
                let Some((map_id, map, camera)) = frame else {
                    j.outcome = Some(Err("the drawn map is not an installed package".into()));
                    return;
                };
                source.frame = Some((map, map_id, camera));
            }
            match j.pass {
                None => self.want.store(n, Ordering::Relaxed),
                Some(pass) => match self.arm_probe(pass, n) {
                    Ok(seq) => j.probe_seq = Some(seq),
                    Err(e) => j.outcome = Some(Err(e.message)),
                },
            }
        }
    }

    /// The frame writer, at present `present`: where to write its image,
    /// when it is wanted (one relaxed load when not). Call
    /// [`written`](Self::written) after.
    pub fn wanted(&self, present: u64) -> Option<CaptureWrite> {
        if present == 0 || self.want.load(Ordering::Relaxed) != present {
            return None;
        }
        let s = self.lock();
        s.job
            .as_ref()
            .filter(|j| j.bound.map(|b| b.1) == Some(present) && j.outcome.is_none())
            .map(|j| CaptureWrite {
                path: j.path.clone(),
                digest: j.source.is_some(),
            })
    }

    /// The frame writer wrote present `present`'s image where
    /// [`wanted`](Self::wanted) said, with a digest if requested, or failed.
    pub fn written(&self, present: u64, result: Result<Option<Sha256>, String>) {
        let _ = self
            .want
            .compare_exchange(present, 0, Ordering::Relaxed, Ordering::Relaxed);
        let mut s = self.lock();
        if let Some(j) = &mut s.job
            && j.bound.map(|b| b.1) == Some(present)
            && j.outcome.is_none()
        {
            j.outcome = Some(result);
        }
    }

    /// The answer for arming `seq`; `None` while it waits.
    pub fn finish(&self, seq: u64) -> Option<Result<CaptureReply, RpcError>> {
        let mut s = self.lock();
        if let Some((active, job)) = &s.private.active
            && *active == seq
        {
            let job = Arc::clone(job);
            drop(s);
            return self.finish_private(seq, job);
        }
        let out = {
            let Some(j) = s.job.as_ref().filter(|j| j.seq == seq) else {
                return Some(Err(capture_interrupted()));
            };
            if let Some(e) = &j.gi_error {
                Err(RpcError::new(code::UNAVAILABLE, e.clone()))
            } else {
                match j.pass {
                    None => self.frame_outcome(j)?,
                    Some(pass) => self.pass_outcome(j, pass)?,
                }
            }
        };
        s.job = None;
        self.pending.store(false, Ordering::Relaxed);
        self.source_armed.store(false, Ordering::Relaxed);
        self.want.store(0, Ordering::Relaxed);
        Some(out)
    }

    fn frame_outcome(&self, j: &CaptureJob) -> Option<Result<CaptureReply, RpcError>> {
        match j.outcome.as_ref()? {
            Err(e) => Some(Err(RpcError::new(
                code::UNAVAILABLE,
                format!("writing the frame: {e}"),
            ))),
            Ok(digest) => {
                let (tick, present) = j.bound?;
                let source = if let Some(source) = &j.source {
                    let (Some((map, map_id, camera)), Some(digest)) = (&source.frame, digest) else {
                        return Some(Err(RpcError::new(
                            code::UNAVAILABLE,
                            "the capture writer did not supply complete provenance",
                        )));
                    };
                    Some(CaptureSource {
                        game_id: source.game_id.clone(),
                        map_id: map_id.to_string(),
                        map: map.clone(),
                        camera: *camera,
                        digest: digest.to_string(),
                    })
                } else {
                    None
                };
                Some(Ok(CaptureReply {
                    path: j.path.display().to_string(),
                    tick,
                    present,
                    pass: None,
                    lighting: None,
                    options: None,
                    scene_hash: j.scene_hash.clone(),
                    source,
                }))
            }
        }
    }

    fn pass_outcome(&self, j: &CaptureJob, pass: usize) -> Option<Result<CaptureReply, RpcError>> {
        let fail = |m: String| Some(Err(RpcError::new(code::UNAVAILABLE, m)));
        if let Some(Err(e)) = &j.outcome {
            return fail(format!("arming the frame recorder: {e}"));
        }
        let (tick, present) = j.bound?;
        let Some(probe_seq) = j.probe_seq else {
            return fail("the frame recorder wasn't armed before the frame began".into());
        };
        // The probe stays armed after the frame until the last pass's
        // snapshot is in (its reply already says not armed): read that first.
        let snapping = self.probe.armed();
        let r = self.probe.reply();
        let Some(f) = r.frame.as_ref().filter(|f| f.seq == probe_seq) else {
            if r.armed && r.seq == Some(probe_seq) {
                return None;
            }
            return Some(Err(RpcError::new(
                code::INTERRUPTED,
                "render.frame was armed again before the frame was recorded",
            )));
        };
        if f.present != present {
            return fail(format!(
                "the frame recorded ended at present {}, not {present} (more than one tick in a frame?)",
                f.present
            ));
        }
        match f.snaps.iter().find(|s| s.pass == pass) {
            Some(snap) => match (&snap.file, &snap.error) {
                (Some(file), _) => Some(Ok(CaptureReply {
                    path: file.clone(),
                    tick,
                    present,
                    pass: Some(pass),
                    lighting: None,
                    options: None,
                    scene_hash: j.scene_hash.clone(),
                    source: None,
                })),
                (None, e) => fail(format!(
                    "reading pass {pass} back: {}",
                    e.as_deref().unwrap_or("no file")
                )),
            },
            None if snapping => None,
            None => fail(format!(
                "the frame had {} passes; no pass {pass}",
                f.passes.len()
            )),
        }
    }
}

/// `render.census`' answer from the census (`engine::read_census`) and
/// the frame world's live reads.
pub fn census_reply(c: &engine::read_census::Census, live_reads: u64) -> agent_proto_render::RenderCensus {
    let per = |n: u64| if c.frames == 0 { 0.0 } else { n as f64 / c.frames as f64 };
    agent_proto_render::RenderCensus {
        frames: c.frames,
        reads: c.reads(),
        per_frame: per(c.reads()),
        off_thread: c.off_thread,
        live_reads,
        rows: c
            .rows
            .iter()
            .map(|r| agent_proto_render::RenderCensusRow {
                step: r.step.to_owned(),
                region: r.region.name().to_owned(),
                reads: r.reads,
                bytes: r.bytes,
                per_frame: per(r.reads),
            })
            .collect(),
        pages_armed: c.pages_armed,
        pages: c
            .pages
            .iter()
            .map(|&(page, reads)| agent_proto_render::RenderCensusPage {
                page: format!("{page:#010x}"),
                region: engine::read_census::region_of(page, None).name().to_owned(),
                reads,
            })
            .collect(),
    }
}

/// The native consumers with live edits still queued, by name.
fn settle_pending() -> Vec<String> {
    use render_bridge::native_edits::{Consumer, pending};
    [
        (Consumer::World, "world"),
        (Consumer::Objects, "objects"),
        (Consumer::FirstPerson, "first_person"),
        (Consumer::Lights, "lights"),
        (Consumer::Decorators, "decorators"),
    ]
    .into_iter()
    .filter(|&(c, _)| pending(c))
    .map(|(_, name)| name.to_owned())
    .collect()
}

/// Adds `render.compare`, `render.capture` (over `capture`), and
/// `render.scene`, `render.settled` and `render.parity` (over `hosted`).
pub fn add_frame_methods(agent: &Agent, capture: &'static FrameCapture, hosted: &'static Hosted) {
    let invalid = |e: serde_json::Error| RpcError::new(code::INVALID_PARAMS, e.to_string());
    let reply = |v: Result<Value, serde_json::Error>| {
        v.map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))
    };
    agent.add_method(method::RENDER_COMPARE, Access::Read, move |v| {
        let p: CompareParams = serde_json::from_value(v).map_err(invalid)?;
        let r = agent_proto_render::compare::compare_files(&p).map_err(|e| e.rpc())?;
        reply(serde_json::to_value(r))
    });
    agent.add_game_method(method::RENDER_CAPTURE, Access::Read, move |v, ctx| {
        let p: FrameCaptureParams = if v.is_null() {
            FrameCaptureParams::default()
        } else {
            serde_json::from_value(v).map_err(invalid)?
        };
        let seq = capture.arm(&p, &agent_proto::cache_dir().join("frames"))?;
        let encode = move |result: Result<CaptureReply, RpcError>| result.and_then(|r| reply(serde_json::to_value(r)));
        if p.is_private() {
            let lease = private_capture::Lease::new(capture, seq);
            ctx.defer_host(move || lease.finish().map(encode));
        } else {
            ctx.defer_host(move || capture.finish(seq).map(encode));
        }
        Ok(Value::Null)
    });
    agent.add_method(method::RENDER_SCENE, Access::Read, move |v| {
        let p: SceneParams = if v.is_null() {
            SceneParams::default()
        } else {
            serde_json::from_value(v).map_err(invalid)?
        };
        reply(serde_json::to_value(hosted.scene(p.dump)?))
    });
    // Whether a live edit taken at `since_tick` shows: no native refresh
    // queued and a tick and sealed scene past it (Studio's `live.apply`
    // waits on it; docs/extensions/agent/agent-api-edit.md, "Settled").
    agent.add_game_method(method::RENDER_SETTLED, Access::Read, move |v, ctx| {
        let p: agent_proto_render::SettledParams = serde_json::from_value(v).map_err(invalid)?;
        let scene_tick = hosted
            .scene_source()
            .and_then(|f| f(false).ok())
            .filter(|s| s.sealed)
            .map(|s| u64::from(s.tick));
        reply(serde_json::to_value(agent_proto_render::SettledReply::of(
            p.since_tick,
            ctx.at.tick,
            scene_tick,
            settle_pending(),
        )))
    });
    agent.add_method(method::RENDER_CENSUS, Access::Read, move |v| {
        let p: agent_proto_render::RenderCensusParams = if v.is_null() {
            Default::default()
        } else {
            serde_json::from_value(v).map_err(invalid)?
        };
        if let Some(on) = p.pages {
            engine::read_census::arm_pages(on);
        }
        let census = engine::read_census::snapshot(p.top.unwrap_or(16) as usize);
        let answer = census_reply(&census, sim_bridge::frame_world::live_reads());
        if p.reset {
            engine::read_census::reset();
        }
        reply(serde_json::to_value(answer))
    });
    agent.add_game_method(method::RENDER_OBJECT, Access::Read, move |v, ctx| {
        let p: RenderObjectParams = serde_json::from_value(v).map_err(invalid)?;
        let source = hosted.object_source().ok_or_else(|| {
            RpcError::new(
                code::UNAVAILABLE,
                "render.object reads the native renderer's gather, and nothing registered one",
            )
        })?;
        let datum = agent::raw::datum(ctx, &p.id)?;
        let mut reply_object = ctx.with_guest(|m| {
            source(m, datum, p.view.as_deref()).map_err(|e| RpcError::new(code::UNAVAILABLE, e))
        })?;
        reply_object.id = p.id;
        reply(serde_json::to_value(reply_object))
    });
    agent.add_method(method::RENDER_PARTICLES, Access::Read, move |v| {
        let p: agent_proto_render::RenderParticlesParams = if v.is_null() {
            Default::default()
        } else {
            serde_json::from_value(v).map_err(invalid)?
        };
        if p.limit == Some(0) {
            return Err(RpcError::new(code::INVALID_PARAMS, "limit is at least 1"));
        }
        let source = hosted.particles_source().ok_or_else(|| {
            RpcError::new(code::UNAVAILABLE, "render.particles reads the native renderer's particle set, and nothing registered one")
        })?;
        let r = source(&p).map_err(|e| RpcError::new(code::UNAVAILABLE, e))?;
        reply(serde_json::to_value(r))
    });
    crate::render_cluster::add_methods(agent, hosted);
    agent.add_connection_read(method::RENDER_SUN_COVERAGE, move |v| {
        if !(v.is_null() || v.as_object().is_some_and(Map::is_empty)) {
            return Err(RpcError::new(code::INVALID_PARAMS, "render.sun.coverage takes no params"));
        }
        let source = hosted.sun_coverage_source().ok_or_else(|| {
            RpcError::new(code::UNAVAILABLE, "render.sun.coverage reads the native renderer's sun shadow, and nothing registered a source")
        })?;
        reply(serde_json::to_value(agent_proto_render::RenderSunCoverage { coverage: source() }))
    });
    agent.add_game_method(method::RENDER_SUN_TILES, Access::Read, move |v, ctx| {
        let p: agent_proto_render::RenderSunTilesParams = if v.is_null() {
            Default::default()
        } else {
            serde_json::from_value(v).map_err(invalid)?
        };
        let source = hosted.sun_tiles_source().ok_or_else(|| {
            RpcError::new(code::UNAVAILABLE, "render.sun_tiles reads the native renderer's object shadows, and nothing registered a source")
        })?;
        let unavailable = |e: String| RpcError::new(code::UNAVAILABLE, e);
        if !p.png {
            return reply(serde_json::to_value((source.tiles)().map_err(unavailable)?));
        }
        let seq = (source.arm_png)().map_err(unavailable)?;
        // Wall time, as render.target: the atlas is read by the render thread's frame.
        ctx.defer_host_wall(std::time::Duration::from_secs(30), move || {
            let taken = (source.take_png)(seq)?;
            let dir = agent_proto::cache_dir().join("frames");
            Some(
                taken
                    .map_err(unavailable)
                    .and_then(|pngs| {
                        let mut answer = (source.tiles)().map_err(unavailable)?;
                        write_sun_tiles(&dir, seq, pngs, &mut answer)?;
                        Ok(answer)
                    })
                    .and_then(|a| serde_json::to_value(a).map_err(invalid)),
            )
        });
        Ok(Value::Null)
    });
    agent.add_method(method::RENDER_EFFECTS, Access::Read, move |v| {
        let p: agent_proto_render::RenderEffectsParams = if v.is_null() {
            Default::default()
        } else {
            serde_json::from_value(v).map_err(invalid)?
        };
        if p.limit == Some(0) {
            return Err(RpcError::new(code::INVALID_PARAMS, "limit is at least 1"));
        }
        const KINDS: [&str; 5] = ["ribbon", "quad", "light_volume", "reflection", "weather_plate"];
        if let Some(k) = &p.kind
            && !KINDS.contains(&k.as_str())
        {
            return Err(RpcError::new(code::INVALID_PARAMS, format!("kind is one of {}", KINDS.join(", "))));
        }
        let source = hosted.effects_source().ok_or_else(|| {
            RpcError::new(code::UNAVAILABLE, "render.effects reads the native renderer's sealed frame, and nothing registered a source")
        })?;
        let r = source(&p).map_err(|e| RpcError::new(code::UNAVAILABLE, e))?;
        reply(serde_json::to_value(r))
    });
    agent.add_game_method(method::RENDER_TARGET, Access::Read, move |v, ctx| {
        let p: agent_proto_render::RenderTargetParams = serde_json::from_value(v).map_err(invalid)?;
        p.check().map_err(|e| RpcError::new(code::INVALID_PARAMS, e))?;
        let source = hosted.target_source().ok_or_else(|| {
            RpcError::new(
                code::UNAVAILABLE,
                "render.target reads the native renderer's targets, and nothing registered a source",
            )
        })?;
        let seq = (source.arm)(&p).map_err(|e| RpcError::new(code::INVALID_PARAMS, e))?;
        // Wall time, not ticks: a headless game ticks far faster than the
        // render thread draws, and `take` fails a request no frame answers.
        ctx.defer_host_wall(std::time::Duration::from_secs(30), move || {
            let taken = (source.take)(seq)?;
            let dir = agent_proto::cache_dir().join("frames");
            Some(
                taken
                    .map_err(|e| RpcError::new(code::UNAVAILABLE, e))
                    .and_then(|image| write_target(&dir, seq, image))
                    .and_then(|r| serde_json::to_value(r).map_err(invalid)),
            )
        });
        Ok(Value::Null)
    });
    agent.add_game_method(method::RENDER_REFLECTION_PROBE, Access::Read, move |v, ctx| {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let p: agent_proto_render::RenderReflectionProbeParams =
            if v.is_null() { Default::default() } else { serde_json::from_value(v).map_err(invalid)? };
        let source = hosted.reflection_probe_source().ok_or_else(|| {
            RpcError::new(
                code::UNAVAILABLE,
                "render.reflection_probe reads the native renderer's probe, and nothing registered a source",
            )
        })?;
        let seq = (source.arm)(&p).map_err(|e| RpcError::new(code::INVALID_PARAMS, e))?;
        let path = match p.out {
            Some(out) => std::path::PathBuf::from(out),
            None => agent_proto::cache_dir()
                .join("frames")
                .join(format!("probe-{}-{}.png", std::process::id(), SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1)),
        };
        // Wall time, as render.target: the answer is the render thread's.
        ctx.defer_host_wall(std::time::Duration::from_secs(30), move || {
            let taken = (source.take)(seq)?;
            Some(
                taken
                    .map_err(|e| RpcError::new(code::UNAVAILABLE, e))
                    .and_then(|image| write_probe(&path, image))
                    .and_then(|r| serde_json::to_value(r).map_err(invalid)),
            )
        });
        Ok(Value::Null)
    });
    agent.add_game_method(method::RENDER_PICK, Access::Read, move |v, ctx| {
        let p: RenderPickParams = serde_json::from_value(v).map_err(invalid)?;
        validate_pick(&p)?;
        let source = hosted.pick_source().ok_or_else(|| {
            RpcError::new(
                code::UNAVAILABLE,
                "render.pick reads the sealed scene's camera and the native world, and nothing registered a source",
            )
        })?;
        let answer = ctx.with_guest(|m| source(m, &p).map_err(|e| RpcError::new(code::UNAVAILABLE, e)))?;
        if !p.lights {
            return reply(serde_json::to_value(answer));
        }
        let lights = hosted.lights_source().ok_or_else(|| {
            RpcError::new(code::UNAVAILABLE, "render.pick lights reads the native renderer's light passes, and nothing registered a source")
        })?;
        let (u, v) = pick_fraction(&p, answer.window);
        let seq = (lights.arm)(&LightsRequest::Point { u, v }).map_err(|e| RpcError::new(code::UNAVAILABLE, e))?;
        // Wall time, as render.target: the answer is the render thread's.
        let mut held = Some(answer);
        ctx.defer_host_wall(std::time::Duration::from_secs(30), move || {
            let taken = (lights.take)(seq)?;
            let mut answer = held.take()?;
            Some(match taken {
                Ok(LightsAnswer::Point { lights, skipped }) => {
                    if skipped > 0 {
                        answer.notes.push(format!(
                            "{skipped} light draw(s) write depth or stencil and are not in `lights`"
                        ));
                    }
                    answer.lights = Some(lights);
                    serde_json::to_value(answer).map_err(invalid)
                }
                Ok(LightsAnswer::Mask { .. }) => Err(RpcError::new(code::UNAVAILABLE, "the probe answered a mask")),
                Err(e) => Err(RpcError::new(code::UNAVAILABLE, e)),
            })
        });
        Ok(Value::Null)
    });
    agent.add_game_method(method::RENDER_LIGHTS_MASK, Access::Read, move |v, ctx| {
        let p: agent_proto_render::RenderLightsMaskParams = serde_json::from_value(v).map_err(invalid)?;
        let source = hosted.lights_source().ok_or_else(|| {
            RpcError::new(code::UNAVAILABLE, "render.lights.mask reads the native renderer's light passes, and nothing registered a source")
        })?;
        let seq = (source.arm)(&LightsRequest::Mask { n: p.n }).map_err(|e| RpcError::new(code::INVALID_PARAMS, e))?;
        ctx.defer_host_wall(std::time::Duration::from_secs(30), move || {
            let taken = (source.take)(seq)?;
            Some(match taken {
                Ok(LightsAnswer::Mask { n, position, size, lit, skipped }) => {
                    let dir = agent_proto::cache_dir().join("frames");
                    write_mask(&dir, seq, n, position, size, &lit, skipped)
                        .and_then(|r| serde_json::to_value(r).map_err(invalid))
                }
                Ok(LightsAnswer::Point { .. }) => Err(RpcError::new(code::UNAVAILABLE, "the probe answered a point")),
                Err(e) => Err(RpcError::new(code::UNAVAILABLE, e)),
            })
        });
        Ok(Value::Null)
    });
    agent.add_game_method(method::RENDER_FLARES, Access::Read, move |v, ctx| {
        let p: agent_proto_render::RenderFlaresParams = if v.is_null() {
            Default::default()
        } else {
            serde_json::from_value(v).map_err(invalid)?
        };
        if p.view.is_some_and(|v| v >= 4) {
            return Err(RpcError::new(code::INVALID_PARAMS, "view is 0 to 3"));
        }
        let source = hosted.flares_source().ok_or_else(|| {
            RpcError::new(
                code::UNAVAILABLE,
                "render.flares reads the native flare query and pass, and nothing registered a source",
            )
        })?;
        let answer = ctx.with_guest(|m| source(m, &p).map_err(|e| RpcError::new(code::UNAVAILABLE, e)))?;
        reply(serde_json::to_value(answer))
    });
    agent.add_method(method::RENDER_FIRST_PERSON, Access::Read, move |_| {
        let source = hosted.first_person_source().ok_or_else(|| {
            RpcError::new(
                code::UNAVAILABLE,
                "render.first_person reads the native first-person draw, and nothing registered a source",
            )
        })?;
        reply(serde_json::to_value(source()))
    });
    agent.add_game_method(method::RENDER_PARITY, Access::Act, move |v, ctx| {
        let p: ParityParams = serde_json::from_value(v).map_err(invalid)?;
        if !p.arm {
            return Err(RpcError::new(
                code::INVALID_PARAMS,
                "render.parity {\"arm\": true} arms the next frame step",
            ));
        }
        let source = hosted.parity_source().ok_or_else(|| RpcError::new(
            code::UNAVAILABLE,
            "render.parity needs both the displayed frame and the sealed scene's private renderer",
        ))?;
        parity::arm(ctx, source);
        Ok(Value::Null)
    });
}

/// The registers `wanted` out of a draw's constants (`c[0]`..): those the
/// block has.
fn picked_constants(wanted: &[i32], block: Option<&[[f32; 4]]>) -> BTreeMap<i32, [f32; 4]> {
    let Some(block) = block else {
        return BTreeMap::new();
    };
    wanted
        .iter()
        .filter_map(|&r| {
            let i = usize::try_from(r).ok()?;
            block.get(i).map(|v| (r, *v))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arming_checks_its_limits_and_forgets_the_last_frame() {
        let p = FrameProbe::new();
        let bad = FrameParams {
            arm: true,
            max_draws: Some(FrameParams::MAX_DRAWS + 1),
            ..Default::default()
        };
        assert!(p.arm(&bad).is_err());
        let bad = FrameParams {
            arm: true,
            snap: vec![0, 1, 2, 3, 4],
            ..Default::default()
        };
        assert!(p.arm(&bad).is_err());
        let ok = FrameParams {
            arm: true,
            ..Default::default()
        };
        p.note_present(10);
        let r = p.arm(&ok).unwrap();
        assert_eq!(
            (r.armed, r.seq, r.armed_at_present),
            (true, Some(1), Some(10))
        );
        // A recorded frame is kept until the next arming forgets it.
        {
            let mut s = p.lock();
            s.last = Some(FrameRecord { seq: 1, ..Default::default() });
            s.stage = Stage::Idle;
        }
        p.armed.store(false, Ordering::Relaxed);
        assert!(p.reply().frame.is_some() && !p.reply().armed);
        let r = p.arm(&ok).unwrap();
        assert_eq!((r.seq, r.frame), (Some(2), None));
    }

    #[test]
    fn constants_are_checked_when_arming() {
        let p = FrameProbe::new();
        let arm = |constants: Vec<i32>, draws: bool| {
            p.arm(&FrameParams {
                arm: true,
                draws,
                constants,
                ..Default::default()
            })
        };
        assert!(arm(vec![18], true).is_err(), "c18 is past the last register");
        assert!(arm(vec![-1], true).is_err());
        assert!(arm((0..33).collect(), true).is_err(), "at most 32");
        assert!(arm(vec![0], false).is_err(), "only on listed draws");
        assert!(arm(vec![0, 17], true).is_ok());
    }

    #[test]
    fn picked_constants_are_the_registers_asked_for_that_the_block_has() {
        let mut block = vec![[0.0f32; 4]; 18];
        block[0] = [1.0, 2.0, 3.0, 4.0];
        block[10] = [320.0, -240.0, 1.0, 1.0];
        block[17] = [9.0; 4];
        let got = picked_constants(&[0, 10, 17, 40, -1], Some(&block));
        assert_eq!(got.len(), 3, "c40 and c-1 are not in the block");
        assert_eq!(got[&0], [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(got[&10], [320.0, -240.0, 1.0, 1.0]);
        assert_eq!(got[&17], [9.0; 4]);
        assert!(picked_constants(&[0], None).is_empty());
    }
}

#[cfg(test)]
mod frame_scene_tests {
    use super::*;
    use serde_json::json;
    use std::sync::mpsc::{Receiver, sync_channel};
    use std::time::Duration;

    fn leak<T>(t: T) -> &'static T {
        Box::leak(Box::new(t))
    }

    fn rigs() -> (&'static FrameProbe, &'static Hosted, &'static FrameCapture) {
        let probe = leak(FrameProbe::new());
        let hosted = leak(Hosted::new());
        (probe, hosted, leak(FrameCapture::new(probe, hosted)))
    }

    fn whole(tick: u64) -> FrameCaptureParams {
        FrameCaptureParams {
            tick: Some(tick),
            ..Default::default()
        }
    }

    const DIR: &str = "/nowhere/frames";

    #[test]
    fn a_capture_is_the_present_after_its_tick() {
        let (_, _, c) = rigs();
        let dir = Path::new(DIR);
        assert_eq!(
            c.arm(&whole(12), dir).unwrap_err().code,
            code::UNAVAILABLE,
            "no tick has ended"
        );
        c.tick_ended(10);
        assert_eq!(
            c.arm(&whole(12), dir).unwrap_err().code,
            code::UNAVAILABLE,
            "no frame writer"
        );
        c.set_writer();
        assert_eq!(c.arm(&whole(10), dir).unwrap_err().code, code::INVALID_PARAMS);
        assert_eq!(
            c.arm(&whole(11 + FrameCaptureParams::MAX_AHEAD), dir)
                .unwrap_err()
                .code,
            code::INVALID_PARAMS,
            "too far ahead"
        );
        let seq = c.arm(&whole(12), dir).unwrap();
        // The frame of tick 10, then of 11: not it.
        c.present(40);
        assert_eq!(c.wanted(40), None);
        c.tick_ended(11);
        c.present(41);
        assert_eq!(c.wanted(41), None);
        assert_eq!(c.finish(seq), None);
        c.tick_ended(12);
        c.present(42);
        assert_eq!(c.wanted(41), None, "only the bound present");
        let write = c.wanted(42).unwrap();
        assert!(!write.digest);
        let path = write.path;
        assert_eq!(path, dir.join(format!("capture-{}-{seq}-tick-12.png", std::process::id())));
        assert_eq!(c.finish(seq), None, "not written yet");
        c.written(42, Ok(None));
        assert_eq!(c.wanted(42), None);
        let r = c.finish(seq).unwrap().unwrap();
        assert_eq!(r.path, path.display().to_string());
        assert_eq!((r.tick, r.present, r.pass), (12, 42, None));
        assert_eq!(r.scene_hash, None, "no scene source");
        // Nothing waits now.
        c.tick_ended(13);
        c.present(43);
        assert_eq!(c.wanted(43), None);
    }

    fn spawn_camera() -> CaptureCamera {
        CaptureCamera {
            position: [1.0, 2.0, 3.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
        }
    }

    #[test]
    fn a_converged_capture_waits_for_the_bounce_then_times_out() {
        let (_, _, c) = rigs();
        let dir = Path::new(DIR);
        c.tick_ended(10);
        c.set_writer();
        let gi = FrameCaptureParams { gi: Some(agent_proto_render::CaptureGi::Converged), ..whole(11) };
        let seq = c.arm(&gi, dir).unwrap();
        c.tick_ended(11);
        c.bind_gi(40, false, || false);
        assert_eq!(c.wanted(40), None, "the bounce is still running");
        c.bind_gi(41, false, || true);
        assert!(c.wanted(41).is_some(), "converged: this present is the frame");
        c.written(41, Ok(None));
        assert_eq!(c.finish(seq).unwrap().unwrap().present, 41);
        // Never converging: an error naming the wait, after the limit.
        let seq = c.arm(&FrameCaptureParams { tick: Some(12), ..gi.clone() }, dir).unwrap();
        c.tick_ended(12);
        for n in 50..=(50 + u64::from(FrameCaptureParams::GI_WAIT_PRESENTS)) {
            assert_eq!(c.finish(seq), None);
            c.bind_gi(n, false, || false);
        }
        let e = c.finish(seq).unwrap().unwrap_err();
        assert!(e.message.contains("gi converged") && e.message.contains("120"), "{}", e.message);
        // gi is for the displayed frame.
        let private = FrameCaptureParams { lighting: Some(CaptureLighting::Dynamic), ..gi };
        assert_eq!(c.arm(&private, dir).unwrap_err().code, code::INVALID_PARAMS);
    }

    #[test]
    fn live_capture_binds_the_drawn_map_camera_and_png_to_one_present() {
        let (_, _, c) = rigs();
        let map = MapId([0x1f; 32]);
        c.set_map_source(move |name| (name == "package-alias").then(|| (map, "lockout".into())));
        c.set_writer();
        c.tick_ended(10);
        let params = FrameCaptureParams {
            tick: Some(12),
            game_id: Some("private-game-id".into()),
            ..Default::default()
        };
        let seq = c.arm(&params, Path::new(DIR)).unwrap();
        let camera = spawn_camera();
        c.note_drawn_camera(|| Some(("earlier-map".into(), camera)));
        c.present(40); // Tick 10's draw must not carry forward.
        c.tick_ended(12);
        c.present(41);
        assert_eq!(c.wanted(41), None);
        assert_eq!(c.finish(seq), None);
        c.note_drawn_camera(|| Some(("package-alias".into(), camera)));
        c.tick_ended(13);
        c.present(42);
        let write = c.wanted(42).unwrap();
        assert!(write.digest);
        assert_eq!(c.finish(seq), None);
        let digest = Sha256::of(b"synthetic PNG");
        c.written(42, Ok(Some(digest)));
        let capture = c.finish(seq).unwrap().unwrap();
        assert_eq!((capture.tick, capture.present), (13, 42));
        assert_eq!(capture.path, write.path.display().to_string());
        let source = capture.source.unwrap();
        assert_eq!(source.game_id, "private-game-id");
        assert_eq!(source.map_id, map.to_string());
        assert_eq!(source.map, "lockout");
        assert_eq!(source.camera, camera);
        assert_eq!(source.digest, digest.to_string());
    }

    #[test]
    fn live_capture_requires_a_whole_frame_installed_map_and_writer_digest() {
        let (_, _, c) = rigs();
        c.set_writer();
        c.tick_ended(10);
        let mut params = FrameCaptureParams {
            game_id: Some("private-game-id".into()),
            pass: Some(0),
            ..Default::default()
        };
        let dir = Path::new(DIR);
        assert_eq!(c.arm(&params, dir).unwrap_err().code, code::INVALID_PARAMS);
        params.pass = None;
        let seq = c.arm(&params, dir).unwrap();
        c.note_drawn_camera(|| Some(("package-alias".into(), spawn_camera())));
        c.tick_ended(11);
        c.present(40);
        assert_eq!(c.wanted(40), None);
        assert_eq!(c.finish(seq).unwrap().unwrap_err().code, code::UNAVAILABLE);

        c.set_map_source(|_| Some((MapId([0x1f; 32]), "lockout".into())));
        let seq = c.arm(&params, dir).unwrap();
        c.note_drawn_camera(|| Some(("package-alias".into(), spawn_camera())));
        c.clear_drawn_camera();
        c.tick_ended(12);
        c.present(41);
        assert_eq!(c.wanted(41), None);
        c.note_drawn_camera(|| Some(("package-alias".into(), spawn_camera())));
        c.present(42);
        assert!(c.wanted(42).unwrap().digest);
        c.written(42, Ok(None));
        assert_eq!(c.finish(seq).unwrap().unwrap_err().code, code::UNAVAILABLE);
    }

    fn sealed(dump: bool) -> Result<SceneReply, String> {
        Ok(SceneReply {
            sealed: true,
            map_epoch: 1,
            frame: 7,
            tick: 3,
            hash: "00ff00ff".into(),
            views: vec![agent_proto_render::SceneViewRecord {
                key: "game:0:0".into(),
                instances: 12,
                ..Default::default()
            }],
            counters: BTreeMap::from([("scenes_sealed".to_owned(), 4)]),
            dump: dump.then(|| "/nowhere/scene.json".to_owned()),
            ..Default::default()
        })
    }

    #[test]
    fn two_ticks_in_one_frame_report_the_later_and_a_new_arming_replaces_the_old() {
        let (_, hosted, c) = rigs();
        hosted.set_scene_source(sealed);
        c.set_writer();
        c.tick_ended(10);
        let first = c.arm(&whole(12), Path::new(DIR)).unwrap();
        let seq = c.arm(&whole(12), Path::new(DIR)).unwrap();
        assert_eq!(c.finish(first).unwrap().unwrap_err().code, code::INTERRUPTED);
        c.tick_ended(11);
        c.tick_ended(12);
        c.tick_ended(13);
        c.present(50);
        assert!(c.wanted(50).is_some());
        c.written(50, Err("readback failed".into()));
        let e = c.finish(seq).unwrap().unwrap_err();
        assert_eq!(e.code, code::UNAVAILABLE);
        assert!(e.message.contains("readback failed"), "{}", e.message);
        // Default tick: the next one; the scene's hash comes along.
        let seq = c.arm(&FrameCaptureParams::default(), Path::new(DIR)).unwrap();
        c.tick_ended(14);
        c.present(51);
        c.written(51, Ok(None));
        let r = c.finish(seq).unwrap().unwrap();
        assert_eq!((r.tick, r.present), (14, 51));
        assert_eq!(r.scene_hash.as_deref(), Some("00ff00ff"));
    }

    fn draw(color: &str) -> DrawInfo {
        DrawInfo {
            color: color.into(),
            target: "640x480 Rgba8Unorm".into(),
            outcome: "drawn".into(),
            vertices: 3,
            ..DrawInfo::default()
        }
    }

    #[test]
    fn a_pass_capture_reads_the_pass_of_that_presents_frame_through_the_frame_recorder() {
        let _guard = private_graph::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (probe, _, c) = rigs();
        c.tick_ended(20);
        let p = FrameCaptureParams {
            tick: Some(22),
            pass: Some(1),
            ..Default::default()
        };
        let seq = c.arm(&p, Path::new(DIR)).unwrap();
        assert!(!probe.armed(), "armed at the present of its frame");
        c.tick_ended(21);
        c.present(61);
        assert!(!probe.armed());
        c.tick_ended(22);
        c.present(62);
        assert!(probe.armed());
        assert_eq!(c.finish(seq), None, "the frame is not walked yet");
        // The frame of an earlier present still in the pipeline is not it.
        assert!(!private_graph::test_walk(probe, 61, |_| {}));
        assert!(probe.armed());
        // The walk of present 62's frame: pass 1 is asked for and fails.
        assert!(private_graph::test_walk(probe, 62, |g| {
            g.pass(|| "SceneColour".into(), || None);
            g.draw(|| draw("SceneColour"));
            g.pass(|| "Aux(0)".into(), || None);
            g.draw(|| draw("Aux(0)"));
            g.snapshot(1, || Err("no gpu in this test".into()));
        }));
        let e = c.finish(seq).unwrap().unwrap_err();
        assert!(e.message.contains("reading pass 1 back: no gpu in this test"), "{}", e.message);
        assert_eq!(c.wanted(62), None, "no frame writer involved");

        // A published snapshot is the capture's file.
        let seq = c
            .arm(&FrameCaptureParams { tick: Some(23), pass: Some(0), ..Default::default() }, Path::new(DIR))
            .unwrap();
        c.tick_ended(23);
        c.present(63);
        let armed = probe.reply().seq.unwrap();
        {
            let mut s = probe.lock();
            s.last = Some(FrameRecord {
                seq: armed,
                present: 63,
                snaps: vec![agent_proto_render::SnapRecord {
                    pass: 0,
                    file: Some("/nowhere/frame-1-pass-0.png".into()),
                    error: None,
                }],
                ..Default::default()
            });
            s.stage = Stage::Idle;
        }
        probe.armed.store(false, Ordering::Relaxed);
        let r = c.finish(seq).unwrap().unwrap();
        assert_eq!(r.path, "/nowhere/frame-1-pass-0.png");
        assert_eq!((r.tick, r.present, r.pass), (23, 63, Some(0)));

        // A pass the frame doesn't have.
        let seq = c
            .arm(&FrameCaptureParams { tick: Some(24), pass: Some(5), ..Default::default() }, Path::new(DIR))
            .unwrap();
        c.tick_ended(24);
        c.present(64);
        assert!(private_graph::test_walk(probe, 64, |g| {
            g.pass(|| "SceneColour".into(), || None);
            g.draw(|| draw("SceneColour"));
        }));
        let e = c.finish(seq).unwrap().unwrap_err();
        assert!(e.message.contains("no such graph pass"), "{}", e.message);
    }

    struct Ticking(u64);

    impl agent::Reader for Ticking {
        fn status(&mut self) -> agent::GameStatus {
            agent::GameStatus {
                tick: Some(self.0),
                ..Default::default()
            }
        }
        fn objects(&mut self) -> Result<Vec<agent_proto::Object>, String> {
            Ok(Vec::new())
        }
    }

    struct Rig {
        agent: Agent,
        conn: agent::ConnId,
        rx: Receiver<String>,
        hosted: &'static Hosted,
        capture: &'static FrameCapture,
    }

    impl Rig {
        fn new() -> Rig {
            let (_, hosted, capture) = rigs();
            let agent = Agent::new();
            add_frame_methods(&agent, capture, hosted);
            let (tx, rx) = sync_channel(16);
            let conn = agent.connect(tx);
            Rig {
                agent,
                conn,
                rx,
                hosted,
                capture,
            }
        }

        fn send(&self, m: &str, p: Value) {
            self.agent.submit(
                self.conn,
                &json!({"jsonrpc": "2.0", "id": 1, "method": m, "params": p}).to_string(),
            );
        }

        fn tick(&self, tick: u64) -> Option<Value> {
            self.agent.on_tick(&mut Ticking(tick));
            self.rx
                .recv_timeout(Duration::from_millis(200))
                .ok()
                .map(|l| serde_json::from_str(&l).unwrap())
        }

        fn call(&self, m: &str, p: Value, tick: u64) -> Value {
            self.send(m, p);
            self.tick(tick).expect("an answer")
        }
    }

    fn parity(request: ParityRequest) {
        request.finish(Ok(agent_proto_render::ParityReply {
            tick: Some(6),
            compare: agent_proto_render::CompareReply {
                size: [4, 4],
                max_channel: 6,
                within_bar: true,
                ..Default::default()
            },
        }));
    }

    struct WithGuest(guest_layout::testing::FakeGuest);

    impl agent::Reader for WithGuest {
        fn status(&mut self) -> agent::GameStatus {
            agent::GameStatus { tick: Some(5), ..Default::default() }
        }
        fn objects(&mut self) -> Result<Vec<agent_proto::Object>, String> {
            Ok(vec![agent_proto::Object {
                id: "scenery.e591027a".into(),
                kind: agent_proto::Kind::Scenery,
                ..Default::default()
            }])
        }
        fn with_guest(&mut self, f: &mut dyn FnMut(&mut dyn guest_layout::GuestMemory)) -> bool {
            f(&mut self.0);
            true
        }
    }

    fn explained(_: &mut dyn guest_layout::GuestMemory, handle: u32, view: Option<&str>) -> Result<RenderObject, String> {
        if view == Some("game:9:9") {
            return Err("the sealed scene has no view game:9:9".into());
        }
        Ok(RenderObject {
            handle: format!("{handle:#010x}"),
            outcome: "not_drawn".into(),
            stopped_at: Some("object_list".into()),
            reason: Some("not referenced by any of the view's 2 reached clusters".into()),
            ..Default::default()
        })
    }

    #[test]
    fn render_object_names_an_id_or_a_handle_and_says_why_without_a_source() {
        let r = Rig::new();
        let ask = |p: Value| {
            r.send(method::RENDER_OBJECT, p);
            r.agent.on_tick(&mut WithGuest(guest_layout::testing::FakeGuest::new()));
            serde_json::from_str::<Value>(&r.rx.recv_timeout(Duration::from_millis(200)).unwrap()).unwrap()
        };
        let e = ask(json!({"id": "0xe3d00161"}));
        assert_eq!(e["error"]["code"], code::UNAVAILABLE, "{e}");
        assert!(e["error"]["message"].as_str().unwrap().contains("nothing registered"));

        r.hosted.set_object_source(explained);
        // A bare handle, and a listed id, reach the source as their handle.
        let by_handle = ask(json!({"id": "0xe3d00161"}));
        assert_eq!(by_handle["result"]["handle"], "0xe3d00161", "{by_handle}");
        assert_eq!(by_handle["result"]["id"], "0xe3d00161");
        assert_eq!(by_handle["result"]["stopped_at"], "object_list");
        let by_id = ask(json!({"id": "scenery.e591027a"}));
        assert_eq!(by_id["result"]["handle"], "0xe591027a", "{by_id}");
        assert_eq!(by_id["result"]["id"], "scenery.e591027a");
        let bad = ask(json!({"id": "0xe3d00161", "view": "game:9:9"}));
        assert_eq!(bad["error"]["code"], code::UNAVAILABLE, "{bad}");
        assert!(bad["error"]["message"].as_str().unwrap().contains("no view game:9:9"));
        let strange = ask(json!({"id": "0xe3d00161", "views": 1}));
        assert_eq!(strange["error"]["code"], code::INVALID_PARAMS, "{strange}");
    }

    fn two_systems(p: &agent_proto_render::RenderParticlesParams) -> Result<agent_proto_render::RenderParticles, String> {
        let one = |path: &str| agent_proto_render::RenderParticleSystem { prt3: Some(path.into()), live: 3, ..Default::default() };
        let all = [one("fx\\a"), one("fx\\b")];
        let kept: Vec<_> = all
            .into_iter()
            .filter(|s| p.filter.as_deref().is_none_or(|f| s.prt3.as_deref().unwrap_or("").contains(f)))
            .take(p.limit.unwrap_or(50) as usize)
            .collect();
        Ok(agent_proto_render::RenderParticles { total: 2, systems: kept })
    }

    #[test]
    fn render_particles_needs_a_source_and_passes_the_filter_and_limit() {
        let r = Rig::new();
        let ask = |p: Value| {
            r.send(method::RENDER_PARTICLES, p);
            r.agent.on_tick(&mut WithGuest(guest_layout::testing::FakeGuest::new()));
            serde_json::from_str::<Value>(&r.rx.recv_timeout(Duration::from_millis(200)).unwrap()).unwrap()
        };
        assert_eq!(ask(json!({}))["error"]["code"], code::UNAVAILABLE);
        r.hosted.set_particles_source(two_systems);
        let all = ask(json!(null));
        assert_eq!(all["result"]["systems"].as_array().unwrap().len(), 2, "{all}");
        let b = ask(json!({"filter": "b"}));
        assert_eq!(b["result"]["systems"][0]["prt3"], "fx\\b");
        assert_eq!(b["result"]["total"], 2);
        assert_eq!(ask(json!({"limit": 1}))["result"]["systems"].as_array().unwrap().len(), 1);
        assert_eq!(ask(json!({"limit": 0}))["error"]["code"], code::INVALID_PARAMS);
    }

    fn one_sun_tile() -> Result<agent_proto_render::RenderSunTiles, String> {
        Ok(agent_proto_render::RenderSunTiles {
            frame: 3,
            atlas_edge: 4096,
            tiles: vec![agent_proto_render::RenderSunTile {
                id: 7,
                handle: "0xe3d00161".into(),
                rect: [0, 0, 128, 128],
                redrawn: true,
                ..Default::default()
            }],
        })
    }

    static SUN_READY: AtomicBool = AtomicBool::new(false);

    fn arm_sun_png() -> Result<u64, String> {
        Ok(5)
    }

    fn take_sun_png(_: u64) -> Option<Result<Vec<SunTilePng>, String>> {
        SUN_READY
            .load(Ordering::Relaxed)
            .then(|| Ok(vec![SunTilePng { id: 7, size: (2, 1), gray: vec![0, 255] }, SunTilePng { id: 99, size: (1, 1), gray: vec![9] }]))
    }

    #[test]
    fn render_sun_tiles_needs_a_source_answers_the_tiles_and_with_png_waits_for_the_atlas() {
        let r = Rig::new();
        let e = r.call(method::RENDER_SUN_TILES, Value::Null, 1);
        assert_eq!(e["error"]["code"], code::UNAVAILABLE, "{e}");
        r.hosted.set_sun_tiles_source(SunTilesSource { tiles: one_sun_tile, arm_png: arm_sun_png, take_png: take_sun_png });
        let plain = r.call(method::RENDER_SUN_TILES, json!({}), 2);
        assert_eq!(plain["result"]["atlas_edge"], 4096, "{plain}");
        assert_eq!(plain["result"]["tiles"][0]["handle"], "0xe3d00161");
        assert!(plain["result"]["tiles"][0].get("path").is_none(), "no png asked: {plain}");
        let e = r.call(method::RENDER_SUN_TILES, json!({"bogus": 1}), 3);
        assert_eq!(e["error"]["code"], code::INVALID_PARAMS, "{e}");

        SUN_READY.store(false, Ordering::Relaxed);
        r.send(method::RENDER_SUN_TILES, json!({"png": true}));
        assert_eq!(r.tick(4), None, "waits for the frame that reads the atlas");
        SUN_READY.store(true, Ordering::Relaxed);
        let done = r.tick(5).expect("the frame walked");
        let path = done["result"]["tiles"][0]["path"].as_str().unwrap_or_else(|| panic!("{done}")).to_owned();
        assert!(path.contains("sun-tile-"), "{path}");
        assert!(std::fs::read(&path).unwrap().starts_with(b"\x89PNG"), "a PNG at {path}");
        let _ = std::fs::remove_file(&path);
    }

    fn no_sun_shadow() -> Option<agent_proto_render::SunShadowCoverage> {
        None
    }

    fn redrawing_sun_shadow() -> Option<agent_proto_render::SunShadowCoverage> {
        Some(agent_proto_render::SunShadowCoverage {
            half: 128.0,
            redraw: Some(agent_proto_render::SunShadowRedraw { bands_done: 1, bands: 4, to_light: [0.0, 0.0, 1.0] }),
            ..Default::default()
        })
    }

    #[test]
    fn render_sun_coverage_needs_a_source_and_answers_without_a_game_tick() {
        let r = Rig::new();
        let call = |p: Value| -> Value {
            r.send(method::RENDER_SUN_COVERAGE, p);
            serde_json::from_str(&r.rx.recv_timeout(Duration::from_secs(5)).expect("an answer")).unwrap()
        };
        let e = call(Value::Null);
        assert_eq!(e["error"]["code"], code::UNAVAILABLE, "{e}");
        r.hosted.set_sun_coverage_source(no_sun_shadow);
        let none = call(json!({}));
        assert_eq!(none["result"], json!({ "coverage": null }), "{none}");
        r.hosted.set_sun_coverage_source(redrawing_sun_shadow);
        let some = call(Value::Null);
        assert_eq!(some["result"]["coverage"]["half"], 128.0, "{some}");
        assert_eq!(some["result"]["coverage"]["redraw"]["bands_done"], 1, "{some}");
        let e = call(json!({"bogus": 1}));
        assert_eq!(e["error"]["code"], code::INVALID_PARAMS, "{e}");
    }

    fn picked(_: &mut dyn guest_layout::GuestMemory, p: &RenderPickParams) -> Result<agent_proto_render::RenderPick, String> {
        Ok(agent_proto_render::RenderPick {
            view: p.view.clone().unwrap_or_else(|| "game:0:0".into()),
            hits: vec![agent_proto_render::PickHit {
                kind: agent_proto_render::pick_kind::STRUCTURE.into(),
                distance: p.x + p.y,
                tested: "triangles".into(),
                ..Default::default()
            }],
            ..Default::default()
        })
    }

    fn one_flare(_: &mut dyn guest_layout::GuestMemory, p: &agent_proto_render::RenderFlaresParams) -> Result<agent_proto_render::RenderFlares, String> {
        let entry = agent_proto_render::FlareEntry { view: p.view.unwrap_or(0), lens: Some("needle".into()), byte: 200, ..Default::default() };
        let keep = p.lens.as_deref().is_none_or(|l| "needle".contains(l));
        Ok(agent_proto_render::RenderFlares { on: true, entries: if keep { vec![entry] } else { Vec::new() }, ..Default::default() })
    }

    fn one_effect(p: &agent_proto_render::RenderEffectsParams) -> Result<agent_proto_render::RenderEffects, String> {
        let item = agent_proto_render::RenderEffect { kind: "light_volume".into(), blend: 3, view: p.view.unwrap_or(0), ..Default::default() };
        let keep = p.kind.as_deref().is_none_or(|k| k == "light_volume");
        Ok(agent_proto_render::RenderEffects { frame: Some(7), total: u32::from(keep), items: if keep { vec![item] } else { Vec::new() } })
    }

    #[test]
    fn render_effects_needs_a_source_and_checks_the_kind_and_limit() {
        let r = Rig::new();
        let ask = |p: Value| {
            r.send(method::RENDER_EFFECTS, p);
            r.agent.on_tick(&mut WithGuest(guest_layout::testing::FakeGuest::new()));
            serde_json::from_str::<Value>(&r.rx.recv_timeout(Duration::from_millis(200)).unwrap()).unwrap()
        };
        let e = ask(json!(null));
        assert_eq!(e["error"]["code"], code::UNAVAILABLE, "{e}");
        assert!(e["error"]["message"].as_str().unwrap().contains("nothing registered"));
        r.hosted.set_effects_source(one_effect);
        let all = ask(json!(null));
        assert_eq!(all["result"]["items"][0]["blend"], 3, "{all}");
        assert_eq!(ask(json!({"view": 1}))["result"]["items"][0]["view"], 1);
        assert!(ask(json!({"kind": "ribbon"}))["result"]["items"].as_array().unwrap().is_empty());
        assert_eq!(ask(json!({"kind": "sprite"}))["error"]["code"], code::INVALID_PARAMS);
        assert_eq!(ask(json!({"limit": 0}))["error"]["code"], code::INVALID_PARAMS);
        assert_eq!(ask(json!({"object": 1}))["error"]["code"], code::INVALID_PARAMS);
    }

    fn nothing_first_person() -> agent_proto_render::RenderFirstPerson {
        agent_proto_render::RenderFirstPerson { seen: true, outcome: "no_pose".into(), detail: Some("no_user".into()), ..Default::default() }
    }

    #[test]
    fn render_first_person_needs_a_source_and_answers_it() {
        let r = Rig::new();
        let ask = || {
            r.send(method::RENDER_FIRST_PERSON, json!(null));
            r.agent.on_tick(&mut WithGuest(guest_layout::testing::FakeGuest::new()));
            serde_json::from_str::<Value>(&r.rx.recv_timeout(Duration::from_millis(200)).unwrap()).unwrap()
        };
        let e = ask();
        assert_eq!(e["error"]["code"], code::UNAVAILABLE, "{e}");
        assert!(e["error"]["message"].as_str().unwrap().contains("nothing registered"));
        r.hosted.set_first_person_source(nothing_first_person);
        let a = ask();
        assert_eq!(a["result"]["outcome"], "no_pose", "{a}");
        assert_eq!(a["result"]["detail"], "no_user");
        assert_eq!(a["result"]["instances"], json!([]));
    }

    #[test]
    fn render_flares_needs_a_source_and_passes_the_view_and_lens() {
        let r = Rig::new();
        let ask = |p: Value| {
            r.send(method::RENDER_FLARES, p);
            r.agent.on_tick(&mut WithGuest(guest_layout::testing::FakeGuest::new()));
            serde_json::from_str::<Value>(&r.rx.recv_timeout(Duration::from_millis(200)).unwrap()).unwrap()
        };
        let e = ask(json!(null));
        assert_eq!(e["error"]["code"], code::UNAVAILABLE, "{e}");
        assert!(e["error"]["message"].as_str().unwrap().contains("nothing registered"));
        r.hosted.set_flares_source(one_flare);
        let all = ask(json!(null));
        assert_eq!(all["result"]["entries"][0]["byte"], 200, "{all}");
        assert_eq!(ask(json!({"view": 2}))["result"]["entries"][0]["view"], 2);
        assert!(ask(json!({"lens": "rocket"}))["result"]["entries"].as_array().unwrap().is_empty());
        assert_eq!(ask(json!({"view": 4}))["error"]["code"], code::INVALID_PARAMS);
        assert_eq!(ask(json!({"object": 1}))["error"]["code"], code::INVALID_PARAMS);
    }

    #[test]
    fn render_pick_checks_its_params_and_says_why_without_a_source() {
        let r = Rig::new();
        let ask = |p: Value| {
            r.send(method::RENDER_PICK, p);
            r.agent.on_tick(&mut WithGuest(guest_layout::testing::FakeGuest::new()));
            serde_json::from_str::<Value>(&r.rx.recv_timeout(Duration::from_millis(200)).unwrap()).unwrap()
        };
        let e = ask(json!({"x": 0.5, "y": 0.5}));
        assert_eq!(e["error"]["code"], code::UNAVAILABLE, "{e}");
        assert!(e["error"]["message"].as_str().unwrap().contains("nothing registered"));
        r.hosted.set_pick_source(picked);
        let ok = ask(json!({"x": 400, "y": 300, "view": "game:0:1"}));
        assert_eq!(ok["result"]["view"], "game:0:1", "{ok}");
        assert_eq!(ok["result"]["hits"][0]["kind"], "structure");
        assert_eq!(ok["result"]["hits"][0]["distance"], 700.0);
        for bad in [
            json!({"x": -1, "y": 0}),
            json!({"x": 2, "y": 0.5, "unit": "fraction"}),
            json!({"x": 1, "y": 1, "unit": "feet"}),
            json!({"x": 1, "y": 1, "limit": 0}),
            json!({"x": 1}),
            json!({"x": 1, "y": 1, "z": 1}),
        ] {
            let e = ask(bad.clone());
            assert_eq!(e["error"]["code"], code::INVALID_PARAMS, "{bad}: {e}");
        }
    }

    #[test]
    fn the_census_answers_reads_per_frame_by_step_and_region() {
        use engine::read_census::{Census, Region, Row};
        let c = Census {
            frames: 4,
            rows: vec![
                Row { step: "draw_view", region: Region::Image, reads: 8, bytes: 32 },
                Row { step: "none", region: Region::Physical, reads: 2, bytes: 2 },
            ],
            off_thread: 0,
            pages: vec![(0x004b_9000, 6)],
            pages_armed: true,
        };
        let a = census_reply(&c, 3);
        assert_eq!((a.frames, a.reads, a.per_frame, a.live_reads), (4, 10, 2.5, 3));
        assert_eq!((a.rows[0].step.as_str(), a.rows[0].region.as_str(), a.rows[0].per_frame), ("draw_view", "image", 2.0));
        assert_eq!(a.pages[0].page, "0x004b9000");
        assert_eq!(a.pages[0].region, "image");
        assert_eq!(census_reply(&Census::default(), 0).per_frame, 0.0, "no frames: no division");
    }

    #[test]
    fn render_census_answers_without_a_game_and_refuses_unknown_fields() {
        let r = Rig::new();
        let c = r.call(method::RENDER_CENSUS, Value::Null, 1);
        assert!(c["result"]["rows"].is_array(), "{c}");
        assert!(c["result"]["off_thread"].is_u64(), "{c}");
        let e = r.call(method::RENDER_CENSUS, json!({"bogus": 1}), 2);
        assert_eq!(e["error"]["code"], code::INVALID_PARAMS, "{e}");
    }

    #[test]
    fn scene_and_parity_say_why_without_a_source_and_pass_one_through() {
        let r = Rig::new();
        let e = r.call(method::RENDER_SCENE, Value::Null, 1);
        assert_eq!(e["error"]["code"], code::UNAVAILABLE, "{e}");
        assert!(
            e["error"]["message"]
                .as_str()
                .unwrap()
                .contains("no scene has been built")
        );
        let e = r.call(method::RENDER_PARITY, json!({"arm": true}), 2);
        assert_eq!(e["error"]["code"], code::UNAVAILABLE, "{e}");
        assert!(e["error"]["message"].as_str().unwrap().contains("private renderer"));
        let e = r.call(method::RENDER_PARITY, json!({"arm": false}), 3);
        assert_eq!(e["error"]["code"], code::INVALID_PARAMS, "{e}");

        r.hosted.set_scene_source(sealed);
        let s = r.call(method::RENDER_SCENE, Value::Null, 4);
        assert_eq!(s["result"]["sealed"], true, "{s}");
        assert_eq!(s["result"]["hash"], "00ff00ff");
        assert_eq!(s["result"]["views"][0]["key"], "game:0:0");
        assert_eq!(s["result"]["stalled"], json!([]), "no stage named stalled");
        assert!(s["result"].get("dump").is_none());
        let s = r.call(method::RENDER_SCENE, json!({"dump": true}), 5);
        assert_eq!(s["result"]["dump"], "/nowhere/scene.json");

        r.hosted.set_parity_source(Some(parity));
        r.capture.tick_ended(6);
        r.send(method::RENDER_PARITY, json!({"arm": true}));
        assert_eq!(r.tick(6), None, "answered after the frame step");
        r.capture.tick_ended(7);
        let p = r.tick(7).expect("the comparison");
        assert_eq!(p["result"]["tick"], 6, "{p}");
        assert_eq!(p["result"]["max_channel"], 6);
        assert_eq!(p["result"]["within_bar"], true);
    }

    static TARGET_READY: AtomicBool = AtomicBool::new(false);

    fn arm_target(p: &agent_proto_render::RenderTargetParams) -> Result<u64, String> {
        match p.target.as_deref() {
            Some("nowhere") => Err("nowhere is not a target".into()),
            _ => Ok(7),
        }
    }

    fn take_target(_: u64) -> Option<Result<TargetImage, String>> {
        TARGET_READY
            .load(Ordering::Relaxed)
            .then(|| Err("the frame took no scene snapshot".to_string()))
    }

    #[test]
    fn render_target_checks_its_params_arms_the_source_and_answers_when_the_frame_walked() {
        let r = Rig::new();
        let e = r.call(method::RENDER_TARGET, json!({"engine_texture": 17}), 1);
        assert_eq!(e["error"]["code"], code::UNAVAILABLE, "{e}");
        r.hosted.set_target_source(TargetSource { arm: arm_target, take: take_target });
        for bad in [json!({}), json!({"engine_texture": 17, "target": "scene_colour"}), json!({"nth": 1}), json!({"layer": 3})] {
            let e = r.call(method::RENDER_TARGET, bad.clone(), 2);
            assert_eq!(e["error"]["code"], code::INVALID_PARAMS, "{bad}: {e}");
        }
        let e = r.call(method::RENDER_TARGET, json!({"target": "nowhere"}), 3);
        assert_eq!(e["error"]["message"], "nowhere is not a target", "{e}");
        r.send(method::RENDER_TARGET, json!({"engine_texture": 17}));
        assert_eq!(r.tick(4), None, "waits for its frame");
        TARGET_READY.store(true, Ordering::Relaxed);
        let e = r.tick(5).expect("the frame walked");
        assert_eq!(e["error"]["code"], code::UNAVAILABLE, "{e}");
        assert!(e["error"]["message"].as_str().unwrap().contains("no scene snapshot"));
    }

    #[test]
    fn render_target_waits_in_wall_time_not_ticks() {
        let r = Rig::new();
        r.hosted.set_target_source(TargetSource { arm: arm_target, take: take_target });
        TARGET_READY.store(false, Ordering::Relaxed);
        r.send(method::RENDER_TARGET, json!({"engine_texture": 17}));
        for tick in [1, agent::DEFER_TICKS_MAX + 100] {
            assert_eq!(r.tick(tick), None, "tick {tick}: the renderer has not drawn yet");
        }
        TARGET_READY.store(true, Ordering::Relaxed);
        let e = r.tick(agent::DEFER_TICKS_MAX + 102).expect("the frame walked");
        assert_eq!(e["error"]["code"], code::UNAVAILABLE, "{e}");
    }

    static PROBE_READY: AtomicBool = AtomicBool::new(false);

    fn arm_probe(p: &agent_proto_render::RenderReflectionProbeParams) -> Result<u64, String> {
        match p.view {
            3 => Err("game view 3 has no reflection probe".into()),
            _ => Ok(11),
        }
    }

    fn take_probe(_: u64) -> Option<Result<TargetImage, String>> {
        PROBE_READY.load(Ordering::Relaxed).then(|| {
            // A 1-texel face: four across, three down.
            Ok(TargetImage { size: (4, 3), format: "Rgba8Unorm".into(), rgba: vec![9; 4 * 4 * 3] })
        })
    }

    #[test]
    fn render_reflection_probe_is_listed_checks_its_params_and_writes_the_cross() {
        let r = Rig::new();
        let m = r.call(agent_proto::method::METHODS, Value::Null, 1);
        assert!(m["result"].as_array().unwrap().contains(&json!(method::RENDER_REFLECTION_PROBE)), "{m}");
        let e = r.call(method::RENDER_REFLECTION_PROBE, json!({}), 2);
        assert_eq!(e["error"]["code"], code::UNAVAILABLE, "no source: {e}");
        r.hosted.set_reflection_probe_source(ReflectionProbeSource { arm: arm_probe, take: take_probe });
        let e = r.call(method::RENDER_REFLECTION_PROBE, json!({"face": 1}), 3);
        assert_eq!(e["error"]["code"], code::INVALID_PARAMS, "{e}");
        let e = r.call(method::RENDER_REFLECTION_PROBE, json!({"view": 3}), 4);
        assert_eq!(e["error"]["message"], "game view 3 has no reflection probe", "{e}");
        let dir = std::env::temp_dir().join(format!("h2-reflection-probe-{}", std::process::id()));
        let out = dir.join("probe.png");
        r.send(method::RENDER_REFLECTION_PROBE, json!({"view": 0, "out": out.display().to_string()}));
        assert_eq!(r.tick(5), None, "waits for its frame");
        PROBE_READY.store(true, Ordering::Relaxed);
        let ok = r.tick(6).expect("the frame walked");
        assert_eq!(ok["result"]["path"], out.display().to_string(), "{ok}");
        assert_eq!((&ok["result"]["width"], &ok["result"]["height"], &ok["result"]["face"]), (&json!(4), &json!(3), &json!(1)));
        let back = agent_proto_render::compare::read_png(&out).unwrap();
        assert_eq!((back.width, back.height), (4, 3));
        let _ = std::fs::remove_dir_all(&dir);
    }

    static LIGHTS_READY: AtomicBool = AtomicBool::new(false);

    fn arm_lights(r: &LightsRequest) -> Result<u64, String> {
        match r {
            LightsRequest::Mask { n: 9 } => Err("no light 9".into()),
            _ => Ok(5),
        }
    }

    fn take_lights(_: u64) -> Option<Result<LightsAnswer, String>> {
        LIGHTS_READY.load(Ordering::Relaxed).then(|| {
            Ok(LightsAnswer::Point {
                lights: vec![agent_proto_render::PickLight { n: 2, position: [1.0, 2.0, 3.0], layer: 12, contribution: 0.25, rgb: [0.25; 3], source: None }],
                skipped: 1,
            })
        })
    }

    #[test]
    fn render_pick_lights_arms_the_probe_and_answers_with_the_pick_when_the_frame_walked() {
        let r = Rig::new();
        r.hosted.set_pick_source(picked);
        r.send(method::RENDER_PICK, json!({"x": 400, "y": 300, "lights": true}));
        r.agent.on_tick(&mut WithGuest(guest_layout::testing::FakeGuest::new()));
        let e: Value = serde_json::from_str(&r.rx.recv_timeout(Duration::from_millis(200)).unwrap()).unwrap();
        assert_eq!(e["error"]["code"], code::UNAVAILABLE, "no source: {e}");
        r.hosted.set_lights_source(LightsSource { arm: arm_lights, take: take_lights });
        r.send(method::RENDER_PICK, json!({"x": 400, "y": 300, "lights": true}));
        r.agent.on_tick(&mut WithGuest(guest_layout::testing::FakeGuest::new()));
        assert!(r.rx.recv_timeout(Duration::from_millis(50)).is_err(), "waits for the frame");
        LIGHTS_READY.store(true, Ordering::Relaxed);
        let e = r.tick(2).expect("the frame walked");
        assert_eq!(e["result"]["hits"][0]["kind"], "structure", "{e}");
        assert_eq!(e["result"]["lights"][0]["n"], 2, "{e}");
        assert_eq!(e["result"]["lights"][0]["layer"], 12);
        assert!(e["result"]["notes"][0].as_str().unwrap().contains("write depth or stencil"));
        let e = r.call(method::RENDER_LIGHTS_MASK, json!({"n": 9}), 3);
        assert_eq!(e["error"]["code"], code::INVALID_PARAMS, "{e}");
    }

    #[test]
    fn a_light_mask_is_written_white_where_the_light_is() {
        let dir = std::env::temp_dir().join(format!("h2-lights-mask-{}", std::process::id()));
        let reply = write_mask(&dir, 4, 1, [1.0, 2.0, 3.0], (2, 1), &[255, 0], 0).unwrap();
        assert_eq!((reply.width, reply.height, reply.lit), (2, 1, 1));
        let back = agent_proto_render::compare::read_png(Path::new(&reply.path)).unwrap();
        assert_eq!(back.pixels, vec![255, 255, 255, 255, 0, 0, 0, 255]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_target_is_written_as_an_rgba_png() {
        let dir = std::env::temp_dir().join(format!("h2-render-target-{}", std::process::id()));
        let image = TargetImage { size: (2, 1), format: "Rgba8Unorm".into(), rgba: vec![255, 0, 0, 255, 0, 255, 0, 255] };
        let reply = write_target(&dir, 3, image).unwrap();
        assert_eq!((reply.width, reply.height, reply.format.as_str()), (2, 1, "Rgba8Unorm"));
        let back = agent_proto_render::compare::read_png(Path::new(&reply.path)).unwrap();
        assert_eq!((back.width, back.height), (2, 1));
        assert_eq!(back.pixels, vec![255, 0, 0, 255, 0, 255, 0, 255]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_lighting_capture_needs_a_private_renderer_even_with_a_present_writer() {
        let r = Rig::new();
        r.capture.set_writer();
        r.capture.tick_ended(7);
        for (tick, params, code) in [
            (7, json!({"lighting": "vibey"}), code::UNAVAILABLE),
            (8, json!({"pass": 1, "lighting": "retail"}), code::INVALID_PARAMS),
            (9, json!({"lighting": "sharp"}), code::INVALID_PARAMS),
        ] {
            let out = r.call(method::RENDER_CAPTURE, params, tick);
            assert_eq!(out["error"]["code"], code, "{out}");
        }
        r.capture.present(30);
        assert!(r.capture.wanted(30).is_none());

        // The renderer can answer while the guest is held on this
        // boundary. A private draw should not need a simulation step.
        r.capture.set_private_source(Some(|_| Err(RpcError::new(code::UNAVAILABLE, "tick expired"))));
        let out = r.call(method::RENDER_CAPTURE, json!({"lighting": "retail", "tick": 3}), 10);
        assert_eq!(out["error"]["message"], "tick expired", "{out}");
    }

    #[test]
    fn capture_compare_and_the_method_list_through_the_agent() {
        let r = Rig::new();
        let m = r.call(agent_proto::method::METHODS, Value::Null, 1);
        for name in [
            method::RENDER_COMPARE,
            method::RENDER_CAPTURE,
            method::RENDER_SCENE,
            method::RENDER_SETTLED,
            method::RENDER_PARITY,
        ] {
            assert!(m["result"].as_array().unwrap().contains(&json!(name)), "{name}");
        }
        let e = r.call(
            method::RENDER_COMPARE,
            json!({"a": "/nowhere/a.png", "b": "/nowhere/b.png"}),
            2,
        );
        assert_eq!(e["error"]["code"], code::INVALID_PARAMS, "{e}");
        assert_eq!(e["error"]["data"]["error"], "read");

        r.capture.set_writer();
        r.capture.tick_ended(7);
        r.send(method::RENDER_CAPTURE, json!({}));
        assert_eq!(r.tick(7), None, "waits for its frame");
        r.capture.tick_ended(8);
        r.capture.present(30);
        assert!(r.capture.wanted(30).is_some());
        r.capture.written(30, Ok(None));
        let c = r.tick(8).expect("the capture");
        assert_eq!(c["result"]["tick"], 8, "{c}");
        assert_eq!(c["result"]["present"], 30);
        assert_eq!(c["result"]["scene_hash"], Value::Null);
        assert!(c["result"]["at"].is_object(), "stamped");
    }
}
