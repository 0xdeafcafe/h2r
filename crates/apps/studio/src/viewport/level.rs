//! The World viewport's picture through the game's renderer
//! (docs/apps/studio/frame.md, "One World"): the open map's world, layers,
//! objects and collision are stages of a [`level_frame::LevelFrame`],
//! which `native_render::Renderer` draws on the UI's own device with the
//! graph's sun, clouds, volumes, sky bodies, shadows and post. The picture
//! is left in the renderer's targets and copied, GPU to GPU, under the
//! edit view's gizmos, markers, selection and overlays
//! (`scenario_edit::render::Viewport::render_over`). Both views and every
//! Lighting look draw this frame; nothing else draws the level.
//!
//! ```text
//!  Studio's time of day, sky tag, cloud layer, Lighting look
//!        |  (the look's debug mode: lit, flat, lightmap)
//!        v
//!  LevelFrame:  Opaque       world (layer 1, 3) or collision -> objects
//!               AfterLights  layers 5, 8, 20, 7, 15 (Game look) -> sky model
//!        |   Renderer::draw_hosted (the graph: sun, clouds, volumes, post)
//!        v
//!  HostedFrame (colour, depth) -> Viewport::render_over -> edit overlays, SMAA
//! ```
//!
//! What the game's renderer cannot draw here is a named gap ([`gaps`]),
//! shown over the picture and in `view.stats`.

use std::sync::Arc;
use std::time::Instant;

use std::sync::Mutex;

use game_render::native_objects_glue::host::{HostObjects, HostPlacement, HostSky, HostStage, MapReader};
use level_frame::{LevelFrame, LevelLayer, Look, SceneLayer, Shared, SharedScene, Sun, share};
use native_render::program::ViewInputs;
use native_render::{HostedFrame, RenderOptions, Renderer};
use scenario_edit::layers::{LayerId, Layers};
use scenario_edit::native_view::{Lighting as WorldLook, NativeWorld, Phase};
use scenario_edit::render::{SharedObjects, SharedWorlds, Viewport, lock};

use crate::app::App;
use crate::app::environment::{self as env, SunAt};

/// What a frame's look needs from the document, read before the frame.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Inputs {
    pub sun: Sun,
    /// The Sun strip's strength (`world.sun` `scale`), 1 the tag's.
    pub sun_scale: f32,
    pub tag_sun: Option<[f32; 3]>,
    pub clouds: Option<sky_clouds::SkyClouds>,
    pub lighting: native_render::Lighting,
    /// The Lighting look: the game's picture or one of its renderer's
    /// debug views ([`WorldLook::debug_mode`]).
    pub look: WorldLook,
}

impl Default for Inputs {
    fn default() -> Self {
        Self { sun: Sun::Own, sun_scale: 1.0, tag_sun: None, clouds: None, lighting: native_render::Lighting::Dynamic, look: WorldLook::Game }
    }
}

impl Inputs {
    /// The time of day (the Environment's draft, which the bar drives), the
    /// sky tag's sun, the map's cloud layer and the Lighting the game would
    /// start under.
    pub(crate) fn of(app: &mut App, now: Instant) -> Self {
        let sun = match app.pairing.environment.sun_at(now) {
            SunAt::Own => Sun::Own,
            SunAt::Hour(h) => Sun::Hour(h),
            SunAt::Angles(a) => Sun::Angles(a),
        };
        let tag_sun = env::tag_sun(app).map(|(dir, _)| dir);
        // The layer in force: `clouds::sync` makes it the panels' layer.
        // The loaded layer, not `sky_clouds::get` (which has the render
        // overrides over it): the frame puts the look's layer back in the
        // global state (`Look::put_in_force`), and the overrides, which the
        // renderer applies itself, must not be written into it.
        let clouds = sky_clouds::loaded();
        let lighting = match app.pairing.engine.lighting_shown() {
            crate::play::engine::Lighting::Retail => native_render::Lighting::Retail,
            crate::play::engine::Lighting::Dynamic => native_render::Lighting::Dynamic,
        };
        // The Sun strip (`world.sun`) is the game's `render.sun` under
        // Dynamic: once set, the Draft takes the same sun, so both pictures
        // stand under one clock (docs/apps/studio/game-view.md, "Sun").
        let live = &app.pairing.engine.sun;
        let (sun, sun_scale) = if lighting == native_render::Lighting::Dynamic && live.touched {
            let at = if live.by_time {
                Sun::Hour(crate::play::sun::time_to_hours(live.time))
            } else {
                Sun::Angles([live.yaw, live.pitch])
            };
            (at, live.scale)
        } else {
            (sun, 1.0)
        };
        Self { sun, sun_scale, tag_sun, clouds, lighting, look: app.lighting }
    }
}

/// What the last frame drew, for `view.stats`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Drawn {
    pub stages: u32,
    pub draws: u64,
    pub passes: u64,
    pub size: [u32; 2],
    /// CPU milliseconds the frame took to record and submit.
    pub ms: f32,
    /// The stages the frame ran, in order.
    pub names: Vec<&'static str>,
    /// Whether the worlds drew the game's world programs
    /// (`level_world::GameWorldDraw`).
    pub game_world: bool,
    /// The gaps: what the game's renderer could not draw and nothing stood
    /// in for ([`gaps`]), each named; shown over the picture and in
    /// `view.stats`.
    pub gaps: Vec<String>,
    /// The Lighting look the frame drew.
    pub look: WorldLook,
}

/// How many frames a one-shot picture (`view.snapshot`) draws at most while
/// the sky and the objects load and their pipelines compile (20 ms apart).
pub(crate) const WARM_FRAMES: usize = 1500;

/// The renderer and the stages Studio's level feeds it.
#[derive(Default)]
pub(crate) struct LevelView {
    renderer: Option<Renderer>,
    tick: u32,
    pub(crate) drawn: Option<Drawn>,
    /// The base the last frame left for the viewport (kept alive here).
    frame: Option<HostedFrame>,
    /// The collision stage, kept while the level's collision is the same
    /// (its triangle count and its address) so its upload is made once.
    collision: Option<((usize, Option<usize>), Shared)>,
    /// The scenario's sky model, loaded once per map ([`sky_key`]), or why
    /// it did not load.
    sky: Option<(String, Loading<SkyLayer>)>,
    /// The placed objects' definitions, loaded once per map and set of
    /// placed definitions ([`objects_key`]), or why they did not load.
    objects: Option<(String, Loading<ObjectsLayer>)>,
    /// The last frame left the sky or an object out while its pipelines
    /// compiled, or while they loaded.
    pub(crate) warming: bool,
}

/// The placed objects as the game's object stage draws them (game-render
/// `native_objects_glue::host::HostObjects`): each placement at rest in
/// the frame's scene, its layer-3 parts planned by the game's planner and
/// drawn by its objects stage in the `Opaque` slot, after the world.
pub(crate) struct ObjectsLayer {
    objects: HostObjects,
    /// Each placed object tag's definition (a collection's entry), or
    /// none when it places nothing drawn.
    definitions: std::collections::HashMap<map::TagId, Option<map::TagId>>,
    /// This frame's placements ([`ObjectsLayer::place`]).
    placements: Vec<HostPlacement>,
    placement_key: Option<(u64, u64, Option<scenario_edit::scene::Sun>)>,
    defaults: Option<frame_scene::Defaults>,
    device: wgpu::Device,
    /// The material clock's zero.
    started: Instant,
    /// Why the last frame drew no object, when the stage refused them.
    error: Option<String>,
    /// What the last frame's placement left out, each named.
    left_out: Vec<String>,
    /// The last frame's object pipelines were still compiling.
    warming: bool,
}

impl ObjectsLayer {
    /// This frame's placements: each marker whose object tag places a
    /// loaded definition, keyed by its order (one past its index).
    fn place(&mut self, session: &scenario_edit::Session) {
        let sun = session.scene().and_then(|s| s.atmosphere.sun);
        let key = (session.world_rev(), session.placement_rev(), sun);
        if self.placement_key == Some(key) {
            return;
        }
        let loads = session.native_world().map_or(&[][..], |v| v.as_slice());
        self.placements = session.markers()
            .iter()
            .enumerate()
            .filter_map(|(i, m)| {
                let definition = (*self.definitions.get(&m.object?)?)?;
                Some(HostPlacement {
                    key: i as u32 + 1,
                    definition,
                    placement: scenario_edit::native_view::placement_matrix(m),
                    light: placement_light(loads, m.position, sun),
                    nodes: None,
                    colours: self.objects.change_colours(definition),
                })
            })
            .collect();
        self.placement_key = Some(key);
    }
}

/// World space is the stage frame at zero facing. Pose's level rig stays
/// fixed when the camera turns. A map with no vector uses its own sun,
/// which also lights placements outside the lightmapped floor.
fn placement_light(
    loads: &[scenario_edit::native_view::NativeLoad],
    position: [f32; 3],
    sun: Option<scenario_edit::scene::Sun>,
) -> Option<game_render::native_objects_glue::host::ObjectLight> {
    let (colour, mut way) = scenario_edit::native_view::NativeLoad::level_light(loads, position)
        .or_else(|| sun.map(|s| (s.color.map(|c| c * s.power), s.direction)))?;
    if way.iter().all(|v| v.abs() < 1e-3) && let Some(s) = sun {
        way = s.direction;
    }
    let rig = crate::app::stage_light::Rig::level(colour, way);
    Some(rig.object_light(&scenario_edit::geometry::Camera::default()))
}

impl SceneLayer for ObjectsLayer {
    fn name(&self) -> &'static str {
        "objects"
    }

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

    fn build_ops(
        &mut self,
        scene: &mut frame_scene::SceneBuilder,
        _: &frame_types::RenderCamera,
    ) -> Vec<(frame_types::Slot, native_render::FrameOp)> {
        use native_render::frame_graph::targets::{COLOUR_FORMAT, DEPTH_FORMAT};
        let time = Some(self.started.elapsed().as_secs_f64());
        let target = (self.device.clone(), COLOUR_FORMAT, DEPTH_FORMAT);
        match self.objects.stage_sorted(scene, &self.placements, self.defaults, time, target) {
            Ok(mut drawn) => {
                self.error = None;
                self.warming = drawn.warming;
                self.left_out = std::mem::take(&mut drawn.placed.left_out);
                drawn.into_ops()
            }
            Err(why) => {
                self.error = Some(why);
                self.warming = false;
                Vec::new()
            }
        }
    }
}

/// Which map and which placed object tags loaded objects are for.
fn objects_key(session: &scenario_edit::Session) -> String {
    let mut tags: Vec<u32> = session.markers().iter().filter_map(|m| m.object.map(|o| o.0)).collect();
    tags.sort_unstable();
    tags.dedup();
    format!("{}|{tags:?}", session.source().map(sky_key).unwrap_or_default())
}

/// Loads the placed objects' definitions with the game's loader, on
/// `ctx`'s device: each marker's object tag resolved as the editor
/// resolves it (`object_collision::resolve`, a collection to its entry).
#[cfg(test)]
fn load_objects(session: &scenario_edit::Session, ctx: &gfx::GfxContext) -> Result<ObjectsLayer, String> {
    objects_load(session, ctx)?()
}

/// What [`load_objects`] reads of the session, taken on the UI thread,
/// and the load itself, which reads the map and compiles the programs:
/// run off the UI thread ([`Loading`]).
fn objects_load(
    session: &scenario_edit::Session, ctx: &gfx::GfxContext,
) -> Result<impl FnOnce() -> Result<ObjectsLayer, String> + Send + 'static, String> {
    let source = session.source().ok_or("no map is open")?.clone();
    let objects: Vec<map::TagId> = session.markers().iter().filter_map(|m| m.object).collect();
    let palettes = scenario_edit::native_view::ScenePalette::stage_palettes(session.scene_palette.as_ref());
    let formats = session.stream_formats.clone();
    let defaults = session.object_defaults;
    let (device, queue) = (ctx.device.clone(), ctx.queue.clone());
    Ok(move || {
        let mut map = source.open_with(|r| Box::new(r) as Box<dyn MapReader>).map_err(|e| e.to_string())?;
        let tags = tags::object::Context::read(&mut map).map_err(|e| e.to_string())?;
        let mut definitions = std::collections::HashMap::new();
        for object in objects {
            definitions.entry(object).or_insert_with(|| scenario_edit::object_collision::resolve(&tags, object).ok().map(|(d, _)| d));
        }
        let wanted: Vec<map::TagId> = definitions.values().flatten().copied().collect();
        let files = scenario_edit::scene::resource_files(&source);
        let objects = HostObjects::load(map, files, palettes, formats, &wanted, &device, &queue)?;
        Ok(ObjectsLayer {
            objects,
            definitions,
            placements: Vec::new(),
            placement_key: None,
            defaults,
            device,
            started: Instant::now(),
            error: None,
            left_out: Vec::new(),
            warming: false,
        })
    })
}

/// A layer loading off the UI thread (its map reads and program compiles
/// would hold the window), then loaded or why not.
pub(crate) enum Loading<T> {
    Waiting(std::sync::mpsc::Receiver<Result<T, String>>),
    Done(Result<Arc<Mutex<T>>, String>),
}

impl<T: Send + 'static> Loading<T> {
    /// Starts `load` on a thread of its own.
    pub(crate) fn start(load: impl FnOnce() -> Result<T, String> + Send + 'static) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        // A thread that does not start drops `tx`: the poll answers why.
        let _ = std::thread::Builder::new().name("studio level load".into()).spawn(move || {
            let _ = tx.send(load());
        });
        Self::Waiting(rx)
    }

    /// The loaded layer or why it did not load; `None` while it loads.
    pub(crate) fn poll(&mut self) -> Option<&Result<Arc<Mutex<T>>, String>> {
        if let Self::Waiting(rx) = self {
            let done = match rx.try_recv() {
                Ok(loaded) => loaded.map(|l| Arc::new(Mutex::new(l))),
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("its load stopped".to_owned()),
            };
            *self = Self::Done(done);
        }
        match self {
            Self::Done(done) => Some(done),
            Self::Waiting(_) => None,
        }
    }
}

/// The scenario's sky model as the game's sky stage draws it
/// (game-render `native_objects_glue::host::HostSky`): its layer-15 parts
/// in the frame's scene, drawn by the objects' late run in the
/// `AfterLights` slot, after the world's layers.
pub(crate) struct SkyLayer {
    sky: HostSky,
    device: wgpu::Device,
    /// The inputs' defaults the layer pass carries, from the executable
    /// (`object_lighting::defaults_from_image`), as the game's walk reads
    /// them from memory (`layer_inputs::read`): without them every pass
    /// refuses (`LayerPlanRefusal::Defaults`).
    defaults: Option<frame_scene::Defaults>,
    /// The material clock's zero.
    started: Instant,
    /// Why the last frame drew no sky, when a stage refused it.
    error: Option<String>,
    /// The last frame's sky pipelines were still compiling: a later frame
    /// draws it.
    warming: bool,
}

impl SceneLayer for SkyLayer {
    fn name(&self) -> &'static str {
        "sky"
    }

    fn build(
        &mut self,
        scene: &mut frame_scene::SceneBuilder,
        camera: &frame_types::RenderCamera,
    ) -> Vec<(frame_types::Slot, Box<dyn native_render::Stage>)> {
        use native_render::frame_graph::targets::{COLOUR_FORMAT, DEPTH_FORMAT};
        let inputs = frame_scene::LayerInputs {
            time: Some(self.started.elapsed().as_secs_f64()),
            defaults: self.defaults,
            ..Default::default()
        };
        let target = (self.device.clone(), COLOUR_FORMAT, DEPTH_FORMAT);
        let stage = self.sky.stage(scene, camera.position, inputs, target);
        self.warming = matches!(stage, Ok(HostStage::Warming));
        match stage {
            Ok(HostStage::Draw(stages)) => {
                self.error = None;
                stages.into_iter().map(|stage| (frame_types::Slot::AfterLights, stage)).collect()
            }
            Ok(HostStage::Nothing | HostStage::Warming) => {
                self.error = None;
                Vec::new()
            }
            Err(why) => {
                self.error = Some(why);
                Vec::new()
            }
        }
    }
}

/// Store levels can share the same disc anchor and have different skies.
fn sky_key(source: &scenario_edit::MapSource) -> String {
    format!("{:?}|{:?}|{:?}|{:?}", source.path, source.region, source.bytes.as_ref().map(|b| b.len()), source.store_hash())
}

/// Loads the scenario's first sky ([`scenario_edit::scene::scenario_skies`])
/// with the game's loader: what it reads of the session, taken on the UI
/// thread, and the load, run off it ([`Loading`]).
fn sky_load(
    session: &scenario_edit::Session, ctx: &gfx::GfxContext,
) -> Result<impl FnOnce() -> Result<SkyLayer, String> + Send + 'static, String> {
    let source = session.source().ok_or("no map is open")?.clone();
    let constants = session.sky_constants.clone()?;
    let palettes = scenario_edit::native_view::ScenePalette::stage_palettes(session.scene_palette.as_ref());
    let formats = session.stream_formats.clone();
    let defaults = session.object_defaults;
    let (device, queue) = (ctx.device.clone(), ctx.queue.clone());
    Ok(move || {
        let mut map = source.open_with(|r| Box::new(r) as Box<dyn MapReader>).map_err(|e| e.to_string())?;
        let sky = *scenario_edit::scene::scenario_skies(&mut map).first().ok_or("the scenario names no sky")?;
        let files = scenario_edit::scene::resource_files(&source);
        let sky = HostSky::load(map, files, palettes, formats, sky, constants, &device, &queue)?;
        Ok(SkyLayer::new(sky, &device, defaults))
    })
}

impl SkyLayer {
    /// `sky` (loaded by `HostSky::load`) as a layer of a frame's scene: the
    /// level's, or the Pose stage's Sky background (`app::pose_stage`).
    pub(crate) fn new(sky: HostSky, device: &wgpu::Device, defaults: Option<frame_scene::Defaults>) -> Self {
        SkyLayer { sky, device: device.clone(), defaults, started: Instant::now(), error: None, warming: false }
    }

    /// What of the sky does not draw here: the model's gaps, and why the
    /// last frame's stage refused it.
    pub(crate) fn gaps(&self) -> Vec<String> {
        self.sky.gaps().iter().cloned().chain(self.error.clone()).collect()
    }

    /// The last frame's sky pipelines were still compiling.
    pub(crate) fn warming(&self) -> bool {
        self.warming
    }

    /// The farthest the sky's geometry lies from a camera at `camera`
    /// (`HostSky::reach`).
    pub(crate) fn reach(&self, camera: [f32; 3]) -> Option<f32> {
        self.sky.reach(camera)
    }

    /// What the sky is drawn from (`HostSky::facts`).
    pub(crate) fn facts(&self) -> game_render::native_objects_glue::host::SkyFacts {
        self.sky.facts()
    }

    /// The way a level view sees most of the sky (`HostSky::best_yaw`).
    pub(crate) fn best_yaw(&self, eye: [f32; 3]) -> Option<f32> {
        self.sky.best_yaw(eye)
    }

    /// The sky's horizon colour (`HostSky::horizon`).
    pub(crate) fn horizon(&self) -> Option<[f32; 3]> {
        self.sky.horizon()
    }

    /// Where the sky's drawn corners stand for a view (`HostSky::survey`).
    pub(crate) fn survey(&self, eye: [f32; 3], forward: [f32; 3], up: [f32; 3], fov_y: f32, aspect: f32) -> game_render::native_objects_glue::host::SkySurvey {
        self.sky.survey(eye, forward, up, fov_y, aspect)
    }
}

/// The world's phases as a stage.
struct WorldStage {
    worlds: SharedWorlds,
    phase: Phase,
}

/// `worlds` as a frame's opaque and after-lights layers, as the World
/// viewport draws its level: the Pose stage's Level background
/// (`app::pose_level`).
pub(crate) fn world_layers(worlds: &SharedWorlds) -> (Shared, Shared) {
    (share(WorldStage { worlds: Arc::clone(worlds), phase: Phase::Opaque }), share(WorldStage { worlds: Arc::clone(worlds), phase: Phase::After }))
}

impl LevelLayer for WorldStage {
    fn name(&self) -> &'static str {
        match self.phase {
            Phase::After => "world layers",
            _ => "world",
        }
    }

    /// The world stage's own call when Dynamic finds no sun bake: the live
    /// sky term follows the clock and the light is noted for the clouds and
    /// the volumes later in the frame.
    fn note(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if self.phase == Phase::Opaque
            && let Some(first) = lock(&self.worlds).first().filter(|w| !w.draws_game_world())
        {
            first.sky_frame(device, queue);
        }
    }

    /// The game's world's sun frame casts the frame's object shadows.
    fn set_casters(&mut self, map_epoch: u64, casters: Vec<frame_scene::NearbyCaster>) {
        if self.phase != Phase::After {
            for world in lock(&self.worlds).iter_mut() {
                world.set_casters(map_epoch, casters.clone());
            }
        }
    }

    fn draw(&mut self, on: &level_frame::Attached, encoder: &mut wgpu::CommandEncoder, camera: &frame_types::RenderCamera, view: &ViewInputs) -> usize {
        let size = [on.size.0, on.size.1];
        NativeWorld::record_worlds(
            &mut lock(&self.worlds), self.phase, &on.device, &on.queue, encoder, &on.color, on.color_format, &on.depth,
            on.depth_format, size, camera, view, on.lighting,
        )
    }
}

/// The placed objects' native models as a stage: the debug views' (Flat,
/// Lightmap only, Collision), drawn by the game's model pass in the
/// frame's debug mode.
struct ObjectStage(SharedObjects);

impl LevelLayer for ObjectStage {
    fn name(&self) -> &'static str {
        "objects"
    }

    fn draw(&mut self, on: &level_frame::Attached, encoder: &mut wgpu::CommandEncoder, camera: &frame_types::RenderCamera, _: &ViewInputs) -> usize {
        let size = [on.size.0, on.size.1];
        match lock(&self.0).as_mut() {
            Some(objects) => objects.record(&on.device, &on.queue, encoder, &on.color, on.color_format, &on.depth, on.depth_format, size, camera),
            None => 0,
        }
    }
}

/// The collision look's gap: the level has no collision surfaces read.
pub(crate) const NO_COLLISION_GAP: &str = "collision: the level's collision BSP did not read, so the collision stage draws nothing";

/// What the game's renderer draws nothing of in `look`, nothing standing
/// in: each BSP the game's world cannot draw (`bsp_gaps`, in the Game
/// look). The sky model's and the objects' are their own
/// ([`LevelView::draw`]).
pub(crate) fn gaps(look: WorldLook, bsp_gaps: impl IntoIterator<Item = String>) -> Vec<String> {
    if look == WorldLook::Game { bsp_gaps.into_iter().collect() } else { Vec::new() }
}

/// The level's collision surfaces as the collision stage's triangles.
pub(crate) fn collision_triangles(collision: &scenario_edit::collision_view::LevelCollision) -> Vec<[[f32; 3]; 3]> {
    collision.surfaces.iter().flat_map(|s| s.triangles()).collect()
}

impl LevelView {
    /// Whether the viewport has a level for the game's renderer: the map
    /// has a native world (and the caller has a device context). Without
    /// one no level is drawn.
    pub(crate) fn applies(vp: &Viewport) -> bool {
        vp.has_native()
    }

    /// Draws the level at `size` (the viewport target's size) in the
    /// inputs' look and returns the frame to compose under the overlays,
    /// or `None` when the renderer could not be made. `collision` is the
    /// level's collision BSP, which the Collision look draws in place of
    /// the world. `session` gives the map and the executable's data the
    /// sky model loads from.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &mut self,
        ctx: &gfx::GfxContext,
        session: &scenario_edit::Session,
        vp: &Viewport,
        layers: &Layers,
        inputs: &Inputs,
        camera: &scenario_edit::geometry::Camera,
        size: [u32; 2],
        collision: Option<&scenario_edit::collision_view::LevelCollision>,
    ) -> Option<&HostedFrame> {
        let started = Instant::now();
        let size = Viewport::target_size(size);
        let renderer = self
            .renderer
            .get_or_insert_with(|| Renderer::with_options(ctx.clone(), (size[0], size[1]), RenderOptions::default()));
        let (worlds, objects) = vp.native_shared();
        let mut world_gaps = Vec::new();
        for world in lock(&worlds).iter_mut() {
            world.set_transparent_geometry(layers.transparent_geometry);
            world.set_lighting(inputs.look);
            world_gaps.extend(world.gap().map(|g| format!("world: {g}")));
        }
        // Each world named its own gap for the look (`NativeWorld::gap`).
        let mut gaps = gaps(WorldLook::Game, world_gaps);

        let mut opaque: Vec<Shared> = Vec::new();
        let mut after_lights: Vec<Shared> = Vec::new();
        if layers.visible(LayerId::Structure) {
            if inputs.look == WorldLook::Collision {
                // The collision BSP in place of the world, by the game's
                // model pass (`level_frame::collision`).
                let triangles = collision.map(collision_triangles).unwrap_or_default();
                if triangles.is_empty() {
                    gaps.push(NO_COLLISION_GAP.to_owned());
                }
                let key = (triangles.len(), collision.map(|c| c as *const _ as usize));
                if self.collision.as_ref().is_none_or(|(k, _)| *k != key) {
                    self.collision = Some((key, share(level_frame::collision::CollisionStage::new(triangles))));
                }
                if let Some((_, stage)) = &self.collision {
                    opaque.push(Arc::clone(stage));
                }
            } else {
                opaque.push(share(WorldStage { worlds: Arc::clone(&worlds), phase: Phase::Opaque }));
                after_lights.push(share(WorldStage { worlds: Arc::clone(&worlds), phase: Phase::After }));
            }
        }
        // The sky model and the objects fill the frame's scene.
        let mut scene: Vec<SharedScene> = Vec::new();
        let mut placed = None;
        // The sky or the objects are still loading off the UI thread.
        let mut loading = false;
        if layers.visible(LayerId::Objects) {
            if inputs.look == WorldLook::Game {
                // The game's object stage: lit object programs, the sun's
                // cascades cast into and received.
                let key = objects_key(session);
                if self.objects.as_ref().is_none_or(|(k, _)| *k != key) {
                    let load = objects_load(session, ctx).map(Loading::start).unwrap_or_else(|why| Loading::Done(Err(why)));
                    self.objects = Some((key, load));
                }
                let objects = self.objects.as_mut().map(|(_, o)| o.poll());
                loading |= matches!(objects, Some(None));
                match objects.flatten() {
                    Some(Ok(layer)) => {
                        let mut l = lock(layer);
                        l.place(session);
                        gaps.extend(l.objects.gaps().iter().map(|g| format!("objects: {g}")));
                        let unlit = l.placements.iter().filter(|p| p.light.is_none()).count();
                        if unlit != 0 {
                            gaps.push(format!("object lighting: {unlit} placements have no lightmapped floor or sky sun"));
                        }
                        drop(l);
                        scene.push(Arc::clone(layer) as SharedScene);
                        placed = Some(Arc::clone(layer));
                    }
                    Some(Err(why)) => gaps.push(format!("objects: {why}")),
                    None => {}
                }
            } else {
                opaque.push(share(ObjectStage(objects)));
            }
        }

        // The sky model, by the game's sky stage, behind the level.
        let mut sky = None;
        if layers.visible(LayerId::Sky) {
            let key = session.source().map(sky_key).unwrap_or_default();
            if self.sky.as_ref().is_none_or(|(k, _)| *k != key) {
                let load = sky_load(session, ctx).map(Loading::start).unwrap_or_else(|why| Loading::Done(Err(why)));
                self.sky = Some((key, load));
            }
            let loaded = self.sky.as_mut().map(|(_, s)| s.poll());
            loading |= matches!(loaded, Some(None));
            match loaded.flatten() {
                Some(Ok(layer)) => {
                    gaps.extend(lock(layer).sky.gaps().iter().cloned());
                    scene.push(Arc::clone(layer) as SharedScene);
                    sky = Some(Arc::clone(layer));
                }
                Some(Err(why)) => gaps.push(format!("sky model: {why}")),
                None => {}
            }
        }

        let fog = layers.visible(LayerId::Fog).then(|| vp.atmosphere().view_fog);
        let look = Look {
            sun: inputs.sun,
            sun_scale: inputs.sun_scale,
            tag_sun: inputs.tag_sun,
            fog,
            clouds: inputs.clouds,
            sky: Viewport::background(),
            lighting: inputs.lighting,
            debug: inputs.look.debug_mode(),
        };
        let mut view = scenario_edit::native_view::render_camera(camera, size);
        view.viewport = [0, 0, 480, 640];
        let mut names: Vec<&'static str> = opaque.iter().chain(&after_lights).map(|l| l.lock().unwrap_or_else(|e| e.into_inner()).name()).collect();
        names.extend(scene.iter().map(|l| l.lock().unwrap_or_else(|e| e.into_inner()).name()));
        let game_world = lock(&worlds).iter().any(NativeWorld::draws_game_world);
        let frame = LevelFrame { camera: view, opaque, after_lights, scene, look };
        self.tick = self.tick.wrapping_add(1);
        let hosted = frame.draw(renderer, (size[0], size[1]), self.tick);
        if let Some(why) = sky.as_ref().and_then(|l| lock(l).error.clone()) {
            gaps.push(format!("sky model: {why}"));
        }
        if let Some(l) = &placed {
            let l = lock(l);
            if let Some(why) = &l.error {
                gaps.push(format!("objects: {why}"));
            }
            if let Some(first) = l.left_out.first() {
                gaps.push(format!("objects: {first} ({} left out in all)", l.left_out.len()));
            }
        }
        self.warming = loading || sky.as_ref().is_some_and(|l| lock(l).warming) || placed.as_ref().is_some_and(|l| lock(l).warming);
        if self.warming {
            // The next frame draws what its pipelines were compiling for.
            crate::perf::keep_drawing("level");
        }
        self.drawn = Some(Drawn {
            stages: hosted.report.stages,
            draws: hosted.report.draws,
            passes: hosted.report.render_passes,
            size,
            ms: started.elapsed().as_secs_f32() * 1000.0,
            names,
            game_world,
            gaps,
            look: inputs.look,
        });
        self.frame = Some(hosted);
        self.frame.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frame's inputs default to the game's picture.
    #[test]
    fn the_inputs_default_to_the_game_look() {
        assert_eq!(Inputs::default().look, WorldLook::Game);
    }

    #[test]
    fn placed_object_uses_the_sky_outside_the_lightmapped_floor() {
        let sun = scenario_edit::scene::Sun { color: [0.8, 0.5, 0.2], power: 1.0, direction: [0.6, 0.0, 0.8] };
        let light = placement_light(&[], [0.0; 3], Some(sun)).unwrap();
        assert!(light.ambient[0] > light.ambient[2] && light.ambient[2] > 0.0);
        assert!(light.primary_direction[0] < -0.5 && light.primary_direction[2] < -0.7);
        assert_eq!(placement_light(&[], [0.0; 3], None), None);
    }

    /// A BSP the game's world cannot draw is a gap in the Game look only
    /// (the debug views draw the same world through the debug pass). The
    /// sky model and the objects are no gap: the game's stages draw them.
    #[test]
    fn the_gaps_name_what_the_game_renderer_cannot_draw() {
        let bsp = || ["BSP 0x7: no material".to_owned()];
        assert_eq!(gaps(WorldLook::Game, bsp()), vec![bsp()[0].clone()]);
        assert!(gaps(WorldLook::Flat, bsp()).is_empty());
    }

    /// Coagulation's sky model, loaded and planned by the game's sky stage
    /// with no game (`HostSky`), draws over the frame's own sky: looking up
    /// past the horizon, the frame with the sky layer differs from the one
    /// without over a tenth of the picture, and the stage names no gap.
    #[test]
    #[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
    fn the_coagulation_sky_model_draws_over_the_frames_sky() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let iso = std::env::var_os("H2_DISC")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"));
        let mut disc = xiso::Xiso::open(std::io::BufReader::new(std::fs::File::open(&iso).unwrap())).unwrap();
        let entry = disc.find("default.xbe").unwrap();
        let bytes = disc.read(&entry).unwrap();
        let xbe = xbe::Xbe::parse(&bytes).unwrap();
        let palette = scenario_edit::native_view::ScenePalette::read(&xbe).unwrap();
        let maps = scenario_edit::MapSource::disc_maps(&iso).unwrap();
        let (_, source) = maps.into_iter().find(|(n, _)| n == "coagulation").unwrap();
        let mut map = source.open_with(|r| Box::new(r) as Box<dyn MapReader>).unwrap();
        let sky = scenario_edit::scene::scenario_skies(&mut map)[0];
        let host = HostSky::load(
            map,
            scenario_edit::scene::resource_files(&source),
            scenario_edit::native_view::ScenePalette::stage_palettes(Some(&palette)),
            scenario_edit::native_view::stream_formats(&xbe),
            sky,
            scenario_edit::native_view::sky_constants(&xbe).unwrap(),
            &ctx.device,
            &ctx.queue,
        )
        .unwrap();
        assert!(host.gaps().is_empty(), "{:?}", host.gaps());
        let defaults = scenario_edit::native_view::object_defaults(&xbe);
        assert!(defaults.is_some(), "the executable's inputs' defaults read");
        let layer = Arc::new(Mutex::new(SkyLayer { sky: host, device: ctx.device.clone(), defaults, started: Instant::now(), error: None, warming: false }));
        let mut renderer = Renderer::new(ctx, (640, 480));
        let frame = |scene: Vec<SharedScene>| LevelFrame {
            camera: level_frame::camera([0.0, 0.0, 20.0], [0.8, 0.0, 0.6], [0.0, 0.0, 1.0], 1.2),
            opaque: Vec::new(),
            after_lights: Vec::new(),
            scene,
            look: Look::noon(),
        };
        let bare = frame(Vec::new()).capture(&mut renderer, (640, 480), 1);
        // The sky's pipelines compile off the frame: it draws once they are made.
        let mut differing = 0;
        for tick in 2..200 {
            let with = frame(vec![Arc::clone(&layer) as SharedScene]).capture(&mut renderer, (640, 480), tick);
            assert_eq!(lock(&layer).error, None);
            differing = with.rgba.chunks_exact(4).zip(bare.rgba.chunks_exact(4)).filter(|(a, b)| a.iter().zip(*b).any(|(p, q)| p.abs_diff(*q) > 8)).count();
            if differing > 640 * 480 / 10 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(differing > 640 * 480 / 10, "the sky model drew {differing} pixels over the frame's sky");
    }

    /// Coagulation's placed objects, loaded by the game's loader with no
    /// game (`HostObjects`) through the Draft's own layer, draw: the
    /// frame looking at the first placed object differs from the one
    /// without them, the stage names no error, and placed objects cast
    /// into the sun's cascades (the shadow list keeps some, above the draw
    /// threshold, and the scene carries them).
    #[test]
    #[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
    fn the_coagulation_objects_draw_and_cast() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let iso = std::env::var_os("H2_DISC")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"));
        let mut disc = xiso::Xiso::open(std::io::BufReader::new(std::fs::File::open(&iso).unwrap())).unwrap();
        let entry = disc.find("default.xbe").unwrap();
        let bytes = disc.read(&entry).unwrap();
        let xbe = xbe::Xbe::parse(&bytes).unwrap();
        let mut session = scenario_edit::Session::new();
        session.scene_palette = Some(scenario_edit::native_view::ScenePalette::read(&xbe).unwrap());
        session.stream_formats = scenario_edit::native_view::stream_formats(&xbe);
        session.object_defaults = scenario_edit::native_view::object_defaults(&xbe);
        let maps = scenario_edit::MapSource::disc_maps(&iso).unwrap();
        let (_, source) = maps.into_iter().find(|(n, _)| n == "coagulation").unwrap();
        session.open_named(source, "coagulation").unwrap();
        let mut layer = load_objects(&session, &ctx).unwrap();
        assert!(layer.objects.gaps().is_empty(), "{:?}", layer.objects.gaps());
        layer.place(&session);
        assert!(!layer.placements.is_empty(), "Coagulation places objects");
        // Some placed object casts, seen from just behind and above it.
        let looking_at = |at: [f32; 3]| level_frame::camera([at[0] - 6.0, at[1], at[2] + 3.0], [0.9, 0.0, -0.44], [0.0, 0.0, 1.0], 1.2);
        let casting = layer.placements.iter().find(|p| !layer.objects.casters(&layer.placements, &looking_at(p.placement.position)).is_empty());
        let first = casting.expect("a placed object casts an object shadow").placement.position;
        let camera = looking_at(first);
        let layer = Arc::new(Mutex::new(layer));
        let mut renderer = Renderer::new(ctx, (640, 480));
        let frame = |scene: Vec<SharedScene>| LevelFrame { camera, opaque: Vec::new(), after_lights: Vec::new(), scene, look: Look::noon() };
        let bare = frame(Vec::new()).capture(&mut renderer, (640, 480), 1);
        // The objects' pipelines compile off the frame: they draw once made.
        let mut differing = 0;
        for tick in 2..200 {
            let with = frame(vec![Arc::clone(&layer) as SharedScene]).capture(&mut renderer, (640, 480), tick);
            assert_eq!(lock(&layer).error, None);
            differing = with.rgba.chunks_exact(4).zip(bare.rgba.chunks_exact(4)).filter(|(a, b)| a.iter().zip(*b).any(|(p, q)| p.abs_diff(*q) > 8)).count();
            if differing > 640 * 480 / 50 && !lock(&layer).warming {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(differing > 640 * 480 / 50, "the objects drew {differing} pixels");
        let left_out = lock(&layer).left_out.clone();
        eprintln!("left out: {} ({:?})", left_out.len(), left_out.first());
        // A settled frame of the same scene makes no bind group: what each
        // label made over three more frames, none.
        let labels = || -> std::collections::BTreeMap<String, u64> {
            mem_watch::probe_values().into_iter().filter(|(k, _)| k.starts_with(gfx::churn::BY_LABEL_PREFIX)).collect()
        };
        frame(vec![Arc::clone(&layer) as SharedScene]).capture(&mut renderer, (640, 480), 300);
        let before = labels();
        for tick in 301..304 {
            frame(vec![Arc::clone(&layer) as SharedScene]).capture(&mut renderer, (640, 480), tick);
        }
        let grew: Vec<_> = labels().into_iter().filter(|(k, v)| before.get(k).is_none_or(|b| v > b)).collect();
        assert!(grew.is_empty(), "settled frames made bind groups: {grew:?}");
    }
}
