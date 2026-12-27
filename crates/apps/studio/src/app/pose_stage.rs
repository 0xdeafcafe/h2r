//! The Pose stage's picture through the game's renderer
//! (docs/apps/studio/pose-studio.md, "Renderer"): the character loaded by
//! the game's object loader with no game (`HostObjects`), placed at the
//! origin in its pose ([`HostPlacement::nodes`]), its opaque parts and its
//! sorted (transparent) parts planned by the game's planners
//! ([`HostObjects::stage_sorted`]), and the frame drawn by
//! `native_render::Renderer` through the graph and its post chain into a
//! target of the stage's own. When the game's renderer cannot draw the
//! character the stage draws it with the native preview (`Portrait`) and
//! says why ([`Route::Preview`]).
//!
//! ```text
//!  the shown map + default.xbe's tables
//!        |  HostObjects::load (off the UI thread)
//!        v
//!  CharacterLayer: HostPlacement { nodes: the pose, light: the rig's,
//!        |                  colours: the definition's } -> stage_sorted
//!        |   Opaque: layer 1 (depth, accumulation), layer 3
//!        |   AfterLights: layer 2 (the emblem); Transparents: layer 15
//!        v
//!  LevelFrame { scene: [character], look: noon over the background's clear }
//!        |   Renderer::draw_hosted (the graph, its post)
//!        v
//!  HostedFrame colour + depth -> backdrop pass (app::pose_backdrop_gpu)
//!        -> the stage's own texture | read back (pose.render)
//!                  ^
//!  Sky background: LevelFrame { scene: [sky], its own far } -> the
//!        sky's HostedFrame, the backdrop where the frame's depth is clear
//!  Level background: LevelFrame { the level's worlds, its sky } from the
//!        stage's camera carried to the spot (app::pose_level) -> the nearer
//!        of it and the character per pixel
//! ```
//!
//! The sky is a frame of its own ([`sky_view`]): the pose camera's near
//! and far fit the character, and the sky's model stands hundreds to
//! thousands of units out: in the character's frame its far parts would
//! be cut away.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use game_render::native_objects_glue::SEAMS;
use game_render::native_objects_glue::host::{HostObjects, HostPlacement, HostSky, MapReader, NativeMap, ObjectLight};
use level_frame::{LevelFrame, Look, SceneLayer, SharedScene};
use map::TagId;
use native_render::{HostedFrame, RenderOptions, Renderer};
use scenario_edit::geometry::Camera;
use scenario_edit::render::lock;

use super::App;
use super::anim::PoseModel;
use super::pose::{Character, RigBench};
use super::pose_backdrop_gpu::{self as backdrop, Behind, Scene};
use super::pose_background::{self as bg, Background, Kind};
use super::pose_level::{LEVEL_FAR, PoseLevel, cut_near, level_load, level_point, level_view};
use super::pose_spots::{Spot, SpotKind};
use super::stage_light::Rig;
use crate::viewport::level::{Loading, SkyLayer};

/// Which renderer drew the stage's picture: what `pose.render` answers as
/// `quality`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    /// The game's own object draw.
    Game,
    /// The native preview: base maps and one key light.
    Preview,
}

impl Quality {
    pub fn name(self) -> &'static str {
        match self {
            Quality::Game => "game",
            Quality::Preview => "preview",
        }
    }
}

/// What drew the page's stage last: what its renderer's chip says, and
/// what the page's shots wait on.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Shown {
    /// Nothing drawn yet.
    #[default]
    None,
    /// The game's renderer, and the parts not as in the game, each named.
    Game(Vec<String>),
    /// The preview while the game's renderer loads the character or
    /// compiles its pipelines.
    Loading,
    /// The preview, and why the game's renderer cannot draw the character.
    Preview(String),
}

impl Shown {
    /// The quality the picture is in; `None` before the first.
    pub fn quality(&self) -> Option<Quality> {
        match self {
            Shown::None => None,
            Shown::Game(_) => Some(Quality::Game),
            Shown::Loading | Shown::Preview(_) => Some(Quality::Preview),
        }
    }
}

/// The scene key of the posed character: the frame holds it alone. It is
/// the handle the probe arms the object tap with
/// (`native_render::object_tap`), so it is one no World placement takes.
const CHARACTER: u32 = 0x7053_0001;

/// How long a one-shot picture (`pose.render`) waits for the character's
/// pipelines to compile, a frame every [`WARM_STEP`].
const WARM_FRAMES: usize = 1500;
const WARM_STEP: Duration = Duration::from_millis(20);

/// The character as the game's object stage draws it, a layer of the
/// stage's frame.
pub(crate) struct CharacterLayer {
    objects: HostObjects,
    definition: TagId,
    defaults: Option<frame_scene::Defaults>,
    device: wgpu::Device,
    /// The material clock's zero.
    started: Instant,
    /// This frame's pose: one model-space matrix per node.
    nodes: Vec<frame_scene::NodeMatrix>,
    /// The last frame's outcome.
    error: Option<String>,
    left_out: Vec<String>,
    warming: bool,
    /// The last frame's layer-3 and layer-15 parts, and whether each made
    /// a stage.
    parts: usize,
    sorted: usize,
    drew: bool,
    /// The last frame's layer-1 parts, and each drawn section's parts by
    /// layer (`Placed::sections`).
    first: usize,
    sections: Vec<String>,
    /// The last frame's layer-2 parts (Chief's emblem).
    overlay: usize,
    /// The lighting record of the page's rig at the stage's camera
    /// (`stage_light::Rig::object_light`): the lighting record an object
    /// takes from its level (`HostPlacement::light`), which also carries
    /// the change colours a record-less object cannot.
    light: ObjectLight,
    /// The draws the last frame's opaque and sorted stages carried.
    issued: [usize; 2],
    /// Draw at rest, not in [`Self::nodes`]: the probe's second frame.
    at_rest: bool,
}

impl SceneLayer for CharacterLayer {
    fn name(&self) -> &'static str {
        "pose character"
    }

    /// The stages alone; the frame takes [`Self::build_ops`], which binds
    /// layer 1's target around its stage.
    fn build(
        &mut self,
        scene: &mut frame_scene::SceneBuilder,
        camera: &frame_types::RenderCamera,
    ) -> Vec<(frame_types::Slot, Box<dyn native_render::Stage>)> {
        self.build_ops(scene, camera)
            .into_iter()
            .filter_map(|(slot, op)| match op {
                native_render::FrameOp::Stage { stage, .. } => Some((slot, stage)),
                _ => None,
            })
            .collect()
    }

    /// Layer 1's ops (the accumulation target over the scene's depth),
    /// then layer 3's stage, in the `Opaque` slot; the sorted layer's stage
    /// in `Transparents` (`HostObjects::stage_sorted`).
    fn build_ops(
        &mut self,
        scene: &mut frame_scene::SceneBuilder,
        _: &frame_types::RenderCamera,
    ) -> Vec<(frame_types::Slot, native_render::FrameOp)> {
        use native_render::frame_graph::targets::{COLOUR_FORMAT, DEPTH_FORMAT};
        let placement = HostPlacement {
            key: CHARACTER,
            definition: self.definition,
            placement: frame_scene::NodeMatrix::IDENTITY,
            light: Some(self.light.into()),
            nodes: (!self.at_rest).then(|| self.nodes.clone()),
            colours: self.objects.change_colours(self.definition),
        };
        let time = Some(self.started.elapsed().as_secs_f64());
        let target = (self.device.clone(), COLOUR_FORMAT, DEPTH_FORMAT);
        match self.objects.stage_sorted(scene, &[placement], self.defaults, time, target) {
            Ok(mut drawn) => {
                self.error = None;
                self.warming = drawn.warming;
                self.left_out = std::mem::take(&mut drawn.placed.left_out);
                self.parts = drawn.placed.parts;
                self.sorted = drawn.placed.sorted;
                self.first = drawn.placed.first;
                self.overlay = drawn.placed.overlay;
                self.sections = std::mem::take(&mut drawn.placed.sections);
                self.issued = drawn.issued;
                self.drew = drawn.stage.is_some() || !drawn.after.is_empty() || drawn.sorted.is_some();
                drawn.into_ops()
            }
            Err(why) => {
                self.error = Some(why);
                self.warming = false;
                self.drew = false;
                self.issued = [0, 0];
                Vec::new()
            }
        }
    }
}

/// Where the Sky background's sky is ([`GameStage::sky_route`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SkyRoute {
    Loading,
    Ready,
    Failed(String),
}

/// What the sky's load reads of `app` for map `map`, taken on the UI
/// thread (the map, its resource files, the executable's tables), and the
/// load itself, which finds the scenario's first sky and loads its model.
fn sky_load(app: &App, map: &str, ctx: &gfx::GfxContext) -> Result<impl FnOnce() -> Result<SkyLayer, String> + Send + 'static, String> {
    let constants = app.session.sky_constants.clone().map_err(|why| format!("the sky's rows: {why}"))?;
    let mut native = app.source_native_map(map)?;
    let files = app.source_map_raw_files(map)?;
    let palettes = scenario_edit::native_view::ScenePalette::stage_palettes(app.session.scene_palette.as_ref());
    let formats = app.session.stream_formats.clone();
    let defaults = app.session.object_defaults;
    let (device, queue) = (ctx.device.clone(), ctx.queue.clone());
    Ok(move || {
        let sky = *scenario_edit::scene::scenario_skies(&mut native).first().ok_or("its scenario names no sky")?;
        let host = HostSky::load(native, files, palettes, formats, sky, constants, &device, &queue, SEAMS)?;
        Ok(SkyLayer::new(host, &device, defaults))
    })
}

/// Where the stage's picture comes from this frame.
pub(crate) enum Route {
    /// The game's renderer, loaded.
    Game(Arc<Mutex<CharacterLayer>>),
    /// The game's renderer is loading the character: the preview stands in.
    Loading,
    /// The preview, and why the game's renderer cannot draw the character.
    Preview(String),
}

/// What one draw of the game's route made.
pub(crate) struct Drew {
    /// Some part drew.
    pub any: bool,
    /// A pipeline is still compiling: a later frame draws more.
    pub warming: bool,
    /// What of the character is not as in the game, each named.
    pub gaps: Vec<String>,
    /// The layer-3 (opaque) and layer-15 (sorted) parts the frame planned.
    pub opaque: usize,
    pub sorted: usize,
    /// The layer-3 parts with a layer-1 pass (the depth and accumulation
    /// pass drawn before layer 3), and each drawn section's parts by
    /// layer (`Placed::sections`): where a part such as an emblem lies.
    pub first: usize,
    pub sections: Vec<String>,
    /// The layer-2 parts (drawn after the lights: Chief's emblem).
    pub overlay: usize,
    /// The change colours the character drew with; `None`: the default colour.
    pub colours: Option<[[f32; 3]; 4]>,
    /// The frames drawn for the picture (`pose.render`), and the last
    /// one's stages, draws and render passes (`FrameReport`).
    pub frames: usize,
    pub report: [u64; 3],
    /// The pixels of the frame, as drawn, that are not the clear.
    pub covered: usize,
}

/// The game's renderer for one stage: the loaded character and the
/// renderer that draws it, kept across frames.
#[derive(Default)]
pub(crate) struct GameStage {
    /// The map and object the load is for.
    key: Option<(Option<String>, TagId)>,
    load: Option<Loading<CharacterLayer>>,
    /// Boxed, as is the sky's: a renderer is some 75 KB, and the stage
    /// lives inside the page's state.
    renderer: Option<Box<Renderer>>,
    /// The last frame, kept alive while the stage copies it.
    frame: Option<HostedFrame>,
    /// The Sky background's renderer and its last frame: the sky alone,
    /// seen from the character's camera reaching past the sky
    /// ([`sky_view`]).
    sky_renderer: Option<Box<Renderer>>,
    sky_frame: Option<HostedFrame>,
    /// The view the last sky frame took.
    sky_seen: Option<frame_types::RenderCamera>,
    /// The loaded sky (by identity) and the way about up a level view sees
    /// most of it (`HostSky::best_yaw`), radians.
    sky_best: Option<(usize, Option<f32>)>,
    tick: u32,
    /// The last frame left a pipeline compiling: the next draws more.
    pub(crate) warming: bool,
    /// The size the picture was checked at ([`Self::check`]): the stage
    /// checks the first finished picture of a load and of a size.
    checked: Option<[u32; 2]>,
    /// Why the game's picture failed its check: the preview stands in
    /// until [`Self::retry`].
    failed: Option<String>,
    /// The Sky background's sky: the map it is of and its load.
    sky: Option<(String, Loading<SkyLayer>)>,
    /// The loaded sky the next draws put around the character under the
    /// Sky background ([`Self::sky_route`]).
    sky_on: Option<Arc<Mutex<SkyLayer>>>,
    /// The Level background's level: the map it is of and its load
    /// (`app::pose_level`).
    level: Option<(String, Loading<PoseLevel>)>,
    /// The loaded level the next draws stand the character in.
    level_on: Option<Arc<Mutex<PoseLevel>>>,
    /// The Level background's renderer and its last frame: the level from
    /// the stage's camera carried to the spot (`pose_level::level_view`).
    level_renderer: Option<Box<Renderer>>,
    level_frame: Option<HostedFrame>,
    level_seen: Option<frame_types::RenderCamera>,
    /// The spot the page asked for (`PoseStudio::spot`) and the one the
    /// level stands the character on: on the floor under it, else the
    /// level's first; with the light under it (`PoseLevel::light_at`).
    spot_asked: Option<Spot>,
    spot: Option<Spot>,
    spot_light: Option<([f32; 3], [f32; 3])>,
}

/// Why the game's renderer cannot draw him with bones his file has not.
fn new_bones(app: &App, c: &Character) -> Option<Route> {
    let why = "the game's picture is of the bones in the map: these are edited";
    app.bones_rebuilt(c.graph).then(|| Route::Preview(why.to_owned()))
}

impl GameStage {
    /// The route for character `c` of `app`'s shown map: its load started
    /// (off the UI thread) when the character or the map changed, then
    /// polled.
    pub(crate) fn route(&mut self, app: &App, c: &Character, ctx: &gfx::GfxContext) -> Route {
        // At rest he looks the same on any bones.
        if app.pose.bench != RigBench::Bones
            && let Some(preview) = new_bones(app, c)
        {
            return preview;
        }
        let key = (c.map.clone(), c.object);
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            self.checked = None;
            self.failed = None;
            self.load = Some(match character_load(app, c.object, ctx) {
                Ok(load) => Loading::start(load),
                Err(why) => Loading::Done(Err(why)),
            });
        }
        self.polled()
    }

    /// [`Self::route`] waiting for the load: `pose.render`'s one-shot
    /// picture loads on the calling thread.
    pub(crate) fn route_now(&mut self, app: &App, c: &Character, ctx: &gfx::GfxContext) -> Route {
        if let Some(preview) = new_bones(app, c) {
            return preview;
        }
        let key = (c.map.clone(), c.object);
        if self.key.as_ref() != Some(&key) || !matches!(self.load, Some(Loading::Done(_))) {
            self.key = Some(key);
            self.checked = None;
            self.failed = None;
            let loaded = character_load(app, c.object, ctx).and_then(|load| load());
            self.load = Some(Loading::Done(loaded.map(|l| Arc::new(Mutex::new(l)))));
        }
        self.polled()
    }

    fn polled(&mut self) -> Route {
        if let Some(why) = &self.failed {
            return Route::Preview(why.clone());
        }
        match self.load.as_mut().and_then(Loading::poll) {
            None => Route::Loading,
            Some(Ok(layer)) => Route::Game(Arc::clone(layer)),
            Some(Err(why)) => Route::Preview(why.clone()),
        }
    }

    /// Forgets the load, so the next frame tries the game's renderer again.
    pub(crate) fn retry(&mut self) {
        self.key = None;
        self.load = None;
        self.checked = None;
        self.failed = None;
    }

    /// The Sky background's sky of `map` (its scenario's first sky, loaded
    /// by the game's loader with no game, `HostSky`): its load started off
    /// the UI thread when the map changed, or, `now`, on the calling
    /// thread (`pose.render`), then polled. Once loaded, the next draws
    /// put it around the character.
    pub(crate) fn sky_route(&mut self, app: &App, map: &str, ctx: &gfx::GfxContext, now: bool) -> SkyRoute {
        let fresh = self.sky.as_ref().is_none_or(|(m, _)| m != map);
        if fresh || (now && !matches!(self.sky, Some((_, Loading::Done(_))))) {
            self.sky_on = None;
            let load = sky_load(app, map, ctx);
            let loading = if now {
                Loading::Done(load.and_then(|load| load()).map(|l| Arc::new(Mutex::new(l))))
            } else {
                match load {
                    Ok(load) => Loading::start(load),
                    Err(why) => Loading::Done(Err(why)),
                }
            };
            self.sky = Some((map.to_owned(), loading));
        }
        let polled = self.sky.as_mut().and_then(|(_, l)| l.poll());
        match polled {
            None => SkyRoute::Loading,
            Some(Ok(layer)) => {
                let id = Arc::as_ptr(layer) as usize;
                if self.sky_best.is_none_or(|(of, _)| of != id) {
                    self.sky_best = Some((id, lock(layer).best_yaw([0.0, 0.0, 1.0])));
                }
                self.sky_on = Some(Arc::clone(layer));
                SkyRoute::Ready
            }
            Some(Err(why)) => SkyRoute::Failed(why.clone()),
        }
    }

    /// The sky the draws put around the character, by identity (0 for
    /// none): a picture drawn before the sky loaded is drawn again.
    pub(crate) fn sky_id(&self) -> usize {
        self.sky_on.as_ref().map_or(0, |s| Arc::as_ptr(s) as usize)
    }

    /// The Sky kind's turn when `pose.background` leaves it to the sky:
    /// degrees that bring the way a level view sees most of the loaded sky
    /// (`HostSky::best_yaw`) in front of the stage's own three-quarter
    /// view. `None` before a sky loads or with none to see.
    pub(crate) fn sky_auto_turn(&self) -> Option<f32> {
        let (id, best) = self.sky_best?;
        if id != self.sky_id() {
            return None;
        }
        let (orbit, _) = super::pose::Angle::ThreeQuarter.yaw_pitch();
        // The orbit's eye stands at its yaw and looks back at the target.
        let ahead = orbit + std::f32::consts::PI;
        best.map(|b| ((b - ahead).to_degrees() + 180.0).rem_euclid(360.0) - 180.0)
    }

    /// The turn the sky's view takes under `background`, radians: its own,
    /// else [`Self::sky_auto_turn`], else none.
    fn sky_turn(&self, background: Background) -> f32 {
        background.sky_turn.or_else(|| self.sky_auto_turn()).unwrap_or(0.0).to_radians()
    }

    /// The last sky frame as `pose.render` reports it: what the sky is
    /// drawn from (`HostSky::facts`), the planes its view took
    /// ([`sky_view`]) and how many of its pixels the sky drew (not
    /// `background`'s clear). `None` with no sky frame.
    pub(crate) fn sky_report(&self, ctx: &gfx::GfxContext, background: Background) -> Option<serde_json::Value> {
        let (frame, sky, seen) = (self.sky_frame.as_ref()?, self.sky_on.as_ref()?, self.sky_seen?);
        let facts = lock(sky).facts();
        let aspect = f32::from(seen.viewport[3].max(1)) / f32::from(seen.viewport[2].max(1));
        let survey = lock(sky).survey(seen.position, seen.forward, seen.up, seen.fov, aspect);
        let drawn = crate::headless::read_texture(&ctx.device, &ctx.queue, &frame.colour).ok().map(|mut rgba| {
            for p in rgba.chunks_exact_mut(4) {
                p[3] = 255;
            }
            covered(&rgba, background)
        });
        let parts: Vec<serde_json::Value> = facts
            .parts
            .iter()
            .map(|(section, parts)| serde_json::json!({"section": section, "parts": parts.iter().map(|(i, n)| serde_json::json!({"part": i, "shader": n})).collect::<Vec<_>>()}))
            .collect();
        Some(serde_json::json!({
            "model": format!("{:#010x}", facts.model),
            "scale": facts.scale,
            "camera_share": facts.camera_share,
            "angle": facts.angle,
            "extent": facts.extent,
            "offset": facts.offset,
            "horizon": facts.horizon,
            "turn": self.sky_turn(background).to_degrees(),
            "turn_auto": self.sky_auto_turn(),
            "near": seen.near,
            "far": seen.far,
            "eye": seen.position,
            "forward": seen.forward,
            "survey": {"points": survey.points, "unposed": survey.unposed, "min": survey.min, "max": survey.max, "in_view": survey.in_view, "around": survey.around},
            "drawn": drawn,
            "pixels": frame.size.0 * frame.size.1,
            "sections": parts,
        }))
    }

    /// The Level background's level of `map` (`pose_level::level_load`): its
    /// load started off the UI thread when the map changed, or, `now`, on
    /// the calling thread (`pose.render`), then polled. Once loaded, the
    /// spot the page asks for (`asked`, else the level's first) is put on
    /// the floor under it and the light there read, and the next draws
    /// stand the character in the level.
    pub(crate) fn level_route(&mut self, app: &App, map: &str, asked: Option<&Spot>, ctx: &gfx::GfxContext, now: bool) -> SkyRoute {
        let fresh = self.level.as_ref().is_none_or(|(m, _)| m != map);
        if fresh || (now && !matches!(self.level, Some((_, Loading::Done(_))))) {
            self.level_on = None;
            self.spot_asked = None;
            self.spot = None;
            let load = level_load(app, map, ctx);
            let loading = if now {
                Loading::Done(load.and_then(|load| load()).map(|l| Arc::new(Mutex::new(l))))
            } else {
                match load {
                    Ok(load) => Loading::start(load),
                    Err(why) => Loading::Done(Err(why)),
                }
            };
            self.level = Some((map.to_owned(), loading));
        }
        let polled = self.level.as_mut().and_then(|(_, l)| l.poll());
        match polled {
            None => SkyRoute::Loading,
            Some(Ok(layer)) => {
                let layer = Arc::clone(layer);
                let changed = self.level_on.as_ref().is_none_or(|on| !Arc::ptr_eq(on, &layer)) || self.spot_asked.as_ref() != asked;
                if changed {
                    let l = lock(&layer);
                    let spot = match asked {
                        Some(s) => Spot { position: l.floor_under(s.position), ..s.clone() },
                        None => l.spots.first().cloned().unwrap_or(Spot { name: "The origin".to_owned(), kind: SpotKind::World, position: l.floor_under([0.0; 3]), facing: 0.0 }),
                    };
                    self.spot_light = l.light_at(spot.position);
                    self.spot = Some(spot);
                    self.spot_asked = asked.cloned();
                }
                self.level_on = Some(layer);
                SkyRoute::Ready
            }
            Some(Err(why)) => SkyRoute::Failed(why.clone()),
        }
    }

    /// The loaded level's spots: the scenario's own, each on the floor
    /// under it. Empty before the level loads.
    pub(crate) fn level_spots(&self) -> Vec<Spot> {
        self.level_on.as_ref().map_or_else(Vec::new, |l| lock(l).spots.clone())
    }

    /// The spot the level stands the character on, once loaded.
    pub(crate) fn spot(&self) -> Option<&Spot> {
        self.spot.as_ref().filter(|_| self.level_on.is_some())
    }

    /// The level and the spot the draws stand the character on, as a key
    /// (0 for none): a picture drawn before either changed is drawn again.
    pub(crate) fn level_id(&self) -> usize {
        let Some(level) = &self.level_on else { return 0 };
        let spot = self.spot.as_ref().map_or(0, |s| s.position.iter().chain([&s.facing]).fold(0usize, |h, v| h.rotate_left(7) ^ v.to_bits() as usize));
        (Arc::as_ptr(level) as usize) ^ spot
    }

    /// The last level frame as `pose.render` reports it: the spot, the
    /// light under it, the view the level was seen from, how many of its
    /// pixels the level drew (not `background`'s clear) and what of it does
    /// not draw. `None` with no level frame.
    pub(crate) fn level_report(&self, ctx: &gfx::GfxContext, background: Background) -> Option<serde_json::Value> {
        let (frame, level, seen) = (self.level_frame.as_ref()?, self.level_on.as_ref()?, self.level_seen?);
        let read = crate::headless::read_texture(&ctx.device, &ctx.queue, &frame.colour).ok().map(|mut rgba| {
            for p in rgba.chunks_exact_mut(4) {
                p[3] = 255;
            }
            (covered(&rgba, background), black_cells(&rgba, frame.size.0, frame.size.1))
        });
        let (drawn, black) = (read.map(|r| r.0), read.map(|r| r.1));
        let l = lock(level);
        let mut gaps = l.gaps.clone();
        if let Some(sky) = &l.sky {
            gaps.extend(lock(sky).gaps().into_iter().map(|g| format!("sky: {g}")));
        }
        Some(serde_json::json!({
            "spot": self.spot.as_ref().map(Spot::json),
            "facing": background.level_facing.or(self.spot.as_ref().map(|s| s.facing)),
            "light": self.spot_light.map(|l| l.0),
            "light_way": self.spot_light.map(|l| l.1),
            "lit_by_level": background.level_light && self.spot_light.is_some(),
            "spots": l.spots.len(),
            "sky": l.sky.is_some(),
            "eye": seen.position,
            "forward": seen.forward,
            "far": seen.far,
            "drawn": drawn,
            "pixels": frame.size.0 * frame.size.1,
            "gaps": gaps,
            "black_cells": black,
        }))
    }

    /// Draws `model` (its pose) through `layer` at `camera` over
    /// `background`'s clear at `size`, leaving the frame in the renderer's targets
    /// ([`Self::colour`]). `Err` names why nothing of it can draw.
    pub(crate) fn draw(
        &mut self,
        ctx: &gfx::GfxContext,
        layer: &Arc<Mutex<CharacterLayer>>,
        model: &PoseModel,
        camera: &Camera,
        background: Background,
        light: Rig,
        size: [u32; 2],
    ) -> Result<Drew, String> {
        // Under the Level background, the level's light under the spot
        // lights the character (`Rig::level`), unless the page keeps its own.
        let level = self.level_on.clone().filter(|_| background.kind == Kind::Level);
        let facing = background.level_facing.or(self.spot.as_ref().map(|s| s.facing)).unwrap_or(0.0);
        let light = match self.spot_light {
            Some((l, way)) if level.is_some() && background.level_light => Rig::level(l, super::pose_level::stage_way(way, facing)),
            _ => light,
        };
        {
            let mut l = lock(layer);
            l.nodes = model.nodes.clone();
            l.light = light.object_light(camera);
        }
        let renderer = self
            .renderer
            .get_or_insert_with(|| Box::new(Renderer::with_options(ctx.clone(), (size[0], size[1]), RenderOptions::default())));
        let view = stage_view(camera, size);
        let scene = vec![Arc::clone(layer) as SharedScene];
        let frame = LevelFrame { camera: view, opaque: Vec::new(), after_lights: Vec::new(), scene, look: look(background.clear()) };
        self.tick = self.tick.wrapping_add(1);
        self.frame = Some(frame.draw(renderer, (size[0], size[1]), self.tick));
        // Under the Sky background, the sky's model ([`Self::sky_route`])
        // in a frame of its own from the same eye, level and turned, its far
        // plane past the sky ([`sky_view`]), drawn by the game's sky stage; the backdrop
        // pass puts it where the character's frame is clear.
        let sky = self.sky_on.clone().filter(|_| background.kind == Kind::Sky);
        let turn = self.sky_turn(background);
        self.sky_frame = sky.as_ref().map(|s| {
            let reach = lock(s).reach(view.position);
            let renderer = self
                .sky_renderer
                .get_or_insert_with(|| Box::new(Renderer::with_options(ctx.clone(), (size[0], size[1]), RenderOptions::default())));
            let scene = vec![Arc::clone(s) as SharedScene];
            let seen = sky_view(view, reach, turn);
            self.sky_seen = Some(seen);
            let frame = LevelFrame { camera: seen, opaque: Vec::new(), after_lights: Vec::new(), scene, look: look(background.clear()) };
            frame.draw(renderer, (size[0], size[1]), self.tick)
        });
        // Under the Level background, the level in a frame of its own from
        // the stage's camera carried to the spot (`pose_level::level_view`),
        // its sky in its scene; the backdrop pass keeps whichever of it and
        // the character is nearer.
        self.level_frame = level.as_ref().map(|lv| {
            let spot = self.spot.clone().unwrap_or(Spot { name: String::new(), kind: SpotKind::World, position: [0.0; 3], facing: 0.0 });
            let facing = background.level_facing.unwrap_or(spot.facing);
            let feet = model.bounds.map_or(0.0, |b| b.0[2]);
            let seen = level_view(view, spot.position, facing, feet);
            // A wall between the eye and the character is cut away.
            let centre = level_point(model.sphere.0, spot.position, facing, feet);
            let between = lock(lv).between(centre, seen.position);
            let seen = between.map_or(seen, |p| cut_near(seen, p));
            self.level_seen = Some(seen);
            let (opaque, after, sky) = {
                let l = lock(lv);
                (Arc::clone(&l.layers.0), Arc::clone(&l.layers.1), l.sky.clone())
            };
            let scene: Vec<SharedScene> = sky.into_iter().map(|s| s as SharedScene).collect();
            let renderer = self
                .level_renderer
                .get_or_insert_with(|| Box::new(Renderer::with_options(ctx.clone(), (size[0], size[1]), RenderOptions::default())));
            let frame = LevelFrame { camera: seen, opaque: vec![opaque], after_lights: vec![after], scene, look: look(background.clear()) };
            frame.draw(renderer, (size[0], size[1]), self.tick)
        });
        let level_warming = level.as_ref().is_some_and(|lv| lock(lv).sky.as_ref().is_some_and(|s| lock(s).warming()));
        let level_gaps: Vec<String> = level.map_or_else(Vec::new, |lv| {
            let l = lock(&lv);
            let mut gaps: Vec<String> = l.gaps.iter().map(|g| format!("level: {g}")).collect();
            if let Some(sky) = &l.sky {
                gaps.extend(lock(sky).gaps().into_iter().map(|g| format!("level sky: {g}")));
            }
            gaps
        });
        let report = self.frame.as_ref()
.map_or([0; 3], |f| [u64::from(f.report.stages), f.report.draws, f.report.render_passes]);
        let (sky_warming, sky_gaps) = sky.map_or((false, Vec::new()), |s| {
            let s = lock(&s);
            (s.warming(), s.gaps().into_iter().map(|g| format!("sky: {g}")).collect())
        });
        let sky_warming = sky_warming || level_warming;
        let sky_gaps: Vec<String> = sky_gaps.into_iter().chain(level_gaps).collect();
        let l = lock(layer);
        self.warming = l.error.is_none() && (l.warming || sky_warming);
        if let Some(why) = &l.error {
            return Err(format!("the game's object stage: {why}"));
        }
        if l.parts == 0 && l.sorted == 0 {
            let first = l.left_out.first().map_or("no part of it has a layer-3 or layer-15 program".to_owned(), Clone::clone);
            return Err(format!("nothing of the character draws: {first}"));
        }
        Ok(Drew { any: l.drew, warming: l.warming || sky_warming, gaps: l.left_out.iter().cloned().chain(sky_gaps).collect(), opaque: l.parts, sorted: l.sorted, first: l.first, sections: l.sections.clone(), overlay: l.overlay, colours: l.objects.change_colours(l.definition), frames: 1, report, covered: 0 })
    }

    /// The last frame's colour (`Rgba8Unorm`, gamma space) and its size.
    pub(crate) fn colour(&self) -> Option<(&wgpu::Texture, (u32, u32))> {
        self.frame.as_ref().map(|f| (&f.colour, f.size))
    }

    /// `model` drawn once its pipelines are made (at most [`WARM_FRAMES`]),
    /// checked as drawn (it must hold some of the character, [`covered`])
    /// and read back as RGBA with `background` behind: `pose.render`'s
    /// picture. The backdrop pass puts a Studio or Colour background behind
    /// ([`Self::read_over`]); Transparent is two more frames, cleared black
    /// and white, whose difference is the alpha (`pose_background::matte`).
    /// `Err` names why the game's picture is not the character.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn capture(
        &mut self,
        ctx: &gfx::GfxContext,
        layer: &Arc<Mutex<CharacterLayer>>,
        model: &PoseModel,
        camera: &Camera,
        background: Background,
        light: Rig,
        size: [u32; 2],
    ) -> Result<(Vec<u8>, u32, u32, Drew), String> {
        let mut drew = self.draw(ctx, layer, model, camera, background, light, size)?;
        let mut frames = 1;
        for _ in 0..WARM_FRAMES {
            if drew.any && !drew.warming {
                break;
            }
            std::thread::sleep(WARM_STEP);
            drew = self.draw(ctx, layer, model, camera, background, light, size)?;
            frames += 1;
        }
        if !drew.any {
            return Err("the character's pipelines did not finish compiling in 30 s".to_owned());
        }
        drew.frames = frames;
        if drew.warming {
            drew.gaps.push("a pipeline was still compiling when the picture was taken".to_owned());
        }
        // The character is counted over its clear: the frame holds no
        // background (a sky is a frame of its own).
        let (rgba, ..) = self.read(ctx)?;
        drew.covered = covered(&rgba, background);
        if drew.covered == 0 {
            self.explain(ctx, layer, model, camera, background, light, size)?;
            // A later frame holds the character: that is the picture.
            let (rgba, ..) = self.read(ctx)?;
            drew.covered = covered(&rgba, background);
        }
        if background.kind == Kind::Transparent {
            self.draw(ctx, layer, model, camera, Background::colour([0.0; 3]), light, size)?;
            let (black, w, h) = self.read(ctx)?;
            self.draw(ctx, layer, model, camera, Background::colour([1.0; 3]), light, size)?;
            let (white, ..) = self.read(ctx)?;
            return Ok((bg::matte(&black, &white), w, h, drew));
        }
        let scene = backdrop_scene(camera, size, model, &light);
        let (rgba, w, h) = self.read_over(ctx, &background, &scene)?;
        Ok((rgba, w, h, drew))
    }

    /// The last frame with `background` behind it ([`Self::encode_over`])
    /// read back as RGBA, and its size.
    pub(crate) fn read_over(&self, ctx: &gfx::GfxContext, background: &Background, scene: &Scene) -> Result<(Vec<u8>, u32, u32), String> {
        let (_, (w, h)) = self.colour().ok_or("the renderer made no frame")?;
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("pose picture"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        self.encode_over(&ctx.device, &mut encoder, &view, wgpu::TextureFormat::Rgba8Unorm, [w, h], background, scene)?;
        ctx.queue.submit([encoder.finish()]);
        let rgba = crate::headless::read_texture(&ctx.device, &ctx.queue, &texture).map_err(|e| format!("the game's picture did not read back: {e:#}"))?;
        Ok((rgba, w, h))
    }

    /// The backdrop pass (`app::pose_backdrop_gpu`) on `encoder`: the last
    /// frame with `background` behind it into `target` (`format`, `size`
    /// no bigger than the frame), opaque.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn encode_over(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        size: [u32; 2],
        background: &Background,
        scene: &Scene,
    ) -> Result<(), String> {
        let frame = self.frame.as_ref().ok_or("the renderer made no frame")?;
        let size = [size[0].min(frame.size.0), size[1].min(frame.size.1)];
        let behind = match background.kind {
            Kind::Sky => {
                let horizon = self.sky_on.as_ref().and_then(|s| lock(s).horizon());
                self.sky_frame.as_ref().filter(|s| s.size == frame.size).map(|s| Behind::Sky(&s.colour, horizon))
            }
            Kind::Level => self
                .level_frame
                .as_ref()
                .filter(|l| l.size == frame.size)
                .map(|l| Behind::Level { colour: &l.colour, depth: &l.depth, far: self.level_seen.map_or(LEVEL_FAR, |v| v.far) }),
            _ => None,
        };
        backdrop::encode(device, encoder, &frame.colour, &frame.depth, behind, target, format, size, background, scene);
        Ok(())
    }

    /// Checks the stage's first finished picture of a load and of a size:
    /// read back, it must hold some of the character. `Err` (kept until
    /// [`Self::retry`], so the preview stands in) names the step that
    /// failed ([`Self::explain`]). Later pictures of the same load and size
    /// are not read back.
    pub(crate) fn check(
        &mut self,
        ctx: &gfx::GfxContext,
        layer: &Arc<Mutex<CharacterLayer>>,
        model: &PoseModel,
        camera: &Camera,
        background: Background,
        light: Rig,
        size: [u32; 2],
    ) -> Result<(), String> {
        if self.checked == Some(size) {
            return Ok(());
        }
        let (rgba, _, _) = self.read(ctx).inspect_err(|why| self.failed = Some(why.clone()))?;
        if covered(&rgba, background) == 0 {
            if let Err(why) = self.explain(ctx, layer, model, camera, background, light, size) {
                self.failed = Some(why.clone());
                return Err(why);
            }
        }
        self.checked = Some(size);
        Ok(())
    }

    /// The last frame read back as RGBA, opaque, and its size. The game
    /// leaves its own data in the colour's alpha (a character's pixels
    /// under 1, some at 0); the picture is the RGB, as the
    /// page shows it.
    pub(crate) fn read(&self, ctx: &gfx::GfxContext) -> Result<(Vec<u8>, u32, u32), String> {
        let (texture, (w, h)) = self.colour().ok_or("the renderer made no frame")?;
        let mut rgba = crate::headless::read_texture(&ctx.device, &ctx.queue, texture).map_err(|e| format!("the game's picture did not read back: {e:#}"))?;
        for p in rgba.chunks_exact_mut(4) {
            p[3] = 255;
        }
        Ok((rgba, w, h))
    }

    /// Why a finished frame holds no pixel of the character: the probe.
    /// It draws the frame again with the object tap armed on the
    /// character (`native_render::object_tap`, what `render.object` reads),
    /// then once at rest, and names the first step that failed:
    ///
    /// ```text
    ///  plan issued no draw ─► stage never encoded ─► every draw dropped
    ///   ─► the camera does not see the character ─► the pose moves it away
    ///   ─► encoded but nothing reached the target (the draws' states)
    /// ```
    ///
    /// with the counts of every step after it. A frame drawn again that
    /// holds the character (the first finished frame was a frame early) is
    /// no failure: `Ok`, that frame kept as the last.
    fn explain(
        &mut self,
        ctx: &gfx::GfxContext,
        layer: &Arc<Mutex<CharacterLayer>>,
        model: &PoseModel,
        camera: &Camera,
        background: Background,
        light: Rig,
        size: [u32; 2],
    ) -> Result<(), String> {
        use native_render::object_tap;
        let before = object_tap::armed();
        object_tap::arm(CHARACTER);
        let drawn = self.draw(ctx, layer, model, camera, background, light, size);
        let taps = object_tap::snapshot();
        match before {
            Some(handle) => object_tap::arm(handle),
            None => object_tap::disarm(),
        }
        let again = self.read(ctx).map(|(rgba, _, _)| covered(&rgba, background)).unwrap_or(0);
        if drawn.is_ok() && again > 0 {
            // The first finished frame was a frame early: this one is the
            // character's.
            return Ok(());
        }
        let report = self.frame.as_ref().map(|f| (f.report.stages, f.report.draws, f.report.render_passes));
        let (issued, first, sections, refused, rest_nodes) = {
            let l = lock(layer);
            // The layer-1 passes the planner refused (`plan_items`' notes).
            let refused: Vec<&String> = l.left_out.iter().filter(|g| g.contains("(layer 1)")).collect();
            let refused = match refused.first() {
                Some(why) => format!("{} refused, the first: {why}", refused.len()),
                None => "none refused".to_owned(),
            };
            (l.issued, l.first, l.sections.join("; "), refused, l.objects.rest_nodes(l.definition))
        };
        // The same frame at rest: does the pose move the mesh away?
        lock(layer).at_rest = true;
        let at_rest = self.draw(ctx, layer, model, camera, background, light, size).ok().and_then(|_| self.read(ctx).ok()).map(|(rgba, _, _)| covered(&rgba, background));
        lock(layer).at_rest = false;
        let encoded: Vec<_> = taps.iter().filter(|t| t.outcome == "encoded").collect();
        let dropped: Vec<_> = taps.iter().filter(|t| t.outcome == "dropped").collect();
        let packets: usize = encoded.iter().map(|t| t.packets).sum();
        // Where the character stands for the camera.
        let view = stage_view(camera, size);
        let (centre, radius) = model.sphere;
        let ahead: f32 = (0..3).map(|k| (centre[k] - view.position[k]) * view.forward[k]).sum();
        let seen = ahead + radius > view.near && ahead - radius < view.far;
        // How far the page's pose lies from the loaded model's rest.
        let apart = rest_nodes.as_ref().filter(|r| r.len() == model.nodes.len()).map(|rest| {
            rest.iter().zip(&model.nodes).map(|(r, n)| (0..3).map(|k| (r.position[k] - n.position[k]).powi(2)).sum::<f32>().sqrt()).fold(0.0, f32::max)
        });
        let step = if let Err(why) = &drawn {
            why.clone()
        } else if issued[0] + issued[1] == 0 {
            "the plan issued no draw of the character's parts".to_owned()
        } else if taps.is_empty() {
            "the objects stage was never encoded: the object tap saw no draw of the character".to_owned()
        } else if encoded.is_empty() {
            let first = dropped.first().and_then(|t| t.reason.clone()).unwrap_or_else(|| "no reason given".to_owned());
            format!("every draw was dropped in the encode ({first})")
        } else if !seen {
            format!("the camera does not see the character: its centre is {ahead:.2} ahead of the eye (radius {radius:.2}, near {:.2}, far {:.0})", view.near, view.far)
        } else if at_rest.is_some_and(|n| n > 0) {
            format!("the page's pose moves the mesh out of the picture (at rest {} pixels draw)", at_rest.unwrap_or(0))
        } else {
            let first = encoded.first().map(|t| {
                format!(
                    "depth {} write {}, colour writes {:#x}, blend {}, cull {}, palette rows {:?}",
                    t.depth_compare, t.depth_write, t.color_writes, t.blend, t.cull, t.palette
                )
            });
            format!("the draws were encoded but no pixel reached the stage's target (first draw: {})", first.unwrap_or_default())
        };
        let report = report.map_or("no frame".to_owned(), |(s, d, p)| format!("{s} stages, {d} draws, {p} passes"));
        Err(format!(
            "the game's picture holds none of the character: {step} [plan: {first} layer-1 parts ({refused}), {} opaque and {} layer-2 and sorted draws; frame: {report}; encode: {} encoded ({packets} packets), {} dropped; centre {ahead:.2} ahead, radius {radius:.2}; at rest: {}; pose from rest: {}; parts by section: {sections}]",
            issued[0],
            issued[1],
            encoded.len(),
            dropped.len(),
            at_rest.map_or("not drawn".to_owned(), |n| format!("{n} pixels")),
            apart.map_or("not compared".to_owned(), |d| format!("up to {d:.3}")),
        ))
    }
}

/// The pixels of `rgba` (a frame as drawn, before the backdrop pass) that
/// are not `background`'s clear: how much of the picture the character
/// covers.
fn covered(rgba: &[u8], background: Background) -> usize {
    scenario_edit::native_view::preview::covered(rgba, background.clear_f64())
}

/// The stage's look: the noon sun of the game's Dynamic lighting over
/// `clear` (gamma space), no fog and no clouds. The character is lit by
/// the page's rig (`stage_light::Rig::object_light`).
fn look(clear: [f32; 3]) -> Look {
    Look { sky: [clear[0], clear[1], clear[2], 1.0], ..Look::noon() }
}

/// How far the sky's frame reaches when its sky keeps no box to measure
/// (`HostSky::reach`): past every retail sky's model at its scale.
const SKY_FAR: f32 = 100_000.0;

/// The Sky background's view: from `view`'s eye (the character's) with its
/// lens, its way about up turned by `turn` (radians) and held level, tilted
/// up so the horizon stands a third up the frame whatever the orbit's
/// pitch (a sky's model has no surface far below the horizon, where the
/// level's ground stands in the game); reaching past the sky (`reach`,
/// `HostSky::reach`; else [`SKY_FAR`]), its near plane a ten-thousandth of
/// that, so none of the sky is cut at the far plane and the depth keeps the
/// sky's layers apart. Up is +z, the game's.
pub(crate) fn sky_view(view: frame_types::RenderCamera, reach: Option<f32>, turn: f32) -> frame_types::RenderCamera {
    let far = reach.map_or(SKY_FAR, |r| r * 1.1 + 1.0).max(view.far);
    let yaw = view.forward[1].atan2(view.forward[0]) + turn;
    // A level ray falls a third of the way down from the middle to the
    // foot: tan(tilt) is a third of tan(half the field).
    let tilt = ((view.fov * 0.5).tan() / 3.0).atan();
    let (s, c) = (tilt.sin(), tilt.cos());
    let forward = [c * yaw.cos(), c * yaw.sin(), s];
    let up = [-s * yaw.cos(), -s * yaw.sin(), c];
    frame_types::RenderCamera { near: (far * 1e-4).max(view.near), far, forward, up, projection_xy: None, ..view }
}

/// The game's view of `camera` on a `size` stage, as the stage draws it.
pub(crate) fn stage_view(camera: &Camera, size: [u32; 2]) -> frame_types::RenderCamera {
    let mut view = scenario_edit::native_view::render_camera(camera, size);
    view.viewport = [0, 0, 480, 640];
    view
}

/// What the backdrop pass needs of a picture of `model` at `camera` lit by
/// `light`: the frame's view, the posed bounds and the key's way.
pub(crate) fn backdrop_scene(camera: &Camera, size: [u32; 2], model: &PoseModel, light: &Rig) -> Scene {
    let nodes: Vec<[f32; 3]> = model.nodes.iter().map(|n| n.position).collect();
    Scene { view: stage_view(camera, size), bounds: model.bounds, key: light.main_toward(camera), soles: backdrop::soles(&nodes, model.bounds), floor: None }
}

/// What the character's load reads of `app`, taken on the UI thread (the
/// shown map, its resource files, the executable's tables), and the load
/// itself, which reads the map and compiles the programs.
fn character_load(
    app: &App, object: TagId, ctx: &gfx::GfxContext,
) -> Result<impl FnOnce() -> Result<CharacterLayer, String> + Send + 'static, String> {
    if app.session.scene_palette.is_none() {
        return Err("the game's executable tables did not read (no default.xbe for this source)".to_owned());
    }
    let map = app.shown_native_map()?;
    let files = app.shown_raw_files()?;
    let palettes = scenario_edit::native_view::ScenePalette::stage_palettes(app.session.scene_palette.as_ref());
    let formats = app.session.stream_formats.clone();
    let defaults = app.session.object_defaults;
    let emblem = app.pose.host_emblem;
    let (device, queue) = (ctx.device.clone(), ctx.queue.clone());
    Ok(move || {
        let mut objects = HostObjects::load(map, files, palettes, formats, &[object], &device, &queue, SEAMS)?;
        objects.set_emblem(emblem);
        if let Some(gap) = objects.gaps().first() {
            return Err(format!("the game's loader: {gap}"));
        }
        Ok(CharacterLayer {
            objects,
            definition: object,
            defaults,
            device,
            started: Instant::now(),
            nodes: Vec::new(),
            error: None,
            left_out: Vec::new(),
            warming: false,
            parts: 0,
            sorted: 0,
            drew: false,
            first: 0,
            sections: Vec::new(),
            overlay: 0,
            light: Rig::default().object_light(&Camera::default()),
            issued: [0, 0],
            at_rest: false,
        })
    })
}

impl App {
    /// The map the Tags tool shows, opened for the game's loader (which
    /// reads it on a worker thread).
    pub(crate) fn shown_native_map(&self) -> Result<NativeMap, String> {
        if let Some(b) = &self.tag_browse {
            return self.source_native_map(&b.map);
        }
        let s = self.session.source().ok_or("no scenario is open")?;
        s.open_with(|r| Box::new(r) as Box<dyn MapReader>).map_err(|e| e.to_string())
    }
}

/// How many of a frame's 16 by 16 cells (`w` by `h` RGBA) are black: nine
/// in ten of their pixels with no channel over 24. Of the level's own
/// frame, where it left a hole (`pose.render`'s `level.black_cells`).
fn black_cells(rgba: &[u8], w: u32, h: u32) -> usize {
    let mut black = 0;
    for cy in 0..16 {
        for cx in 0..16 {
            let (mut dark, mut n) = (0usize, 0usize);
            for y in (cy * h / 16)..((cy + 1) * h / 16) {
                for x in (cx * w / 16)..((cx + 1) * w / 16) {
                    let k = ((y * w + x) * 4) as usize;
                    dark += usize::from(rgba.get(k..k + 3).is_some_and(|p| p.iter().all(|&c| c <= 24)));
                    n += 1;
                }
            }
            black += usize::from(n > 0 && dark * 10 >= n * 9);
        }
    }
    black
}
