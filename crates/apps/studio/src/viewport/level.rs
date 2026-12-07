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

use game_render::native_objects_glue::host::{HostSky, MapReader, SkyStage};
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
    pub tag_sun: Option<[f32; 3]>,
    pub clouds: Option<sky_clouds::SkyClouds>,
    pub lighting: native_render::Lighting,
    /// The Lighting look: the game's picture or one of its renderer's
    /// debug views ([`WorldLook::debug_mode`]), in both views.
    pub look: WorldLook,
}

impl Default for Inputs {
    fn default() -> Self {
        Self { sun: Sun::Own, tag_sun: None, clouds: None, lighting: native_render::Lighting::Dynamic, look: WorldLook::Game }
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
        let lighting = match app.pairing.engine.lighting.unwrap_or(crate::play::engine::Lighting::Dynamic) {
            crate::play::engine::Lighting::Retail => native_render::Lighting::Retail,
            crate::play::engine::Lighting::Evolved => native_render::Lighting::Vibey,
            crate::play::engine::Lighting::Dynamic => native_render::Lighting::Dynamic,
        };
        Self { sun, tag_sun, clouds, lighting, look: app.lighting }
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

impl Drawn {
    /// The gaps line the viewport shows over the picture, `None` with none.
    pub(crate) fn gap_line(&self) -> Option<String> {
        match self.gaps.as_slice() {
            [] => None,
            [one] => Some(format!("Not drawn by the game's renderer: {one}")),
            [first, rest @ ..] => Some(format!("Not drawn by the game's renderer: {first} (and {} more, see view.stats)", rest.len())),
        }
    }
}

/// How many frames a one-shot picture (`view.snapshot`) draws at most while
/// the sky's pipelines compile.
pub(crate) const WARM_FRAMES: usize = 100;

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
    sky: Option<(String, Result<Arc<Mutex<SkyLayer>>, String>)>,
    /// The last frame left the sky out while its pipelines compiled.
    pub(crate) warming: bool,
}

/// The scenario's sky model as the game's sky stage draws it
/// (game-render `native_objects_glue::host::HostSky`): its layer-15 parts
/// in the frame's scene, drawn by the objects' late run in the
/// `AfterLights` slot, after the world's layers.
pub(crate) struct SkyLayer {
    sky: HostSky,
    device: wgpu::Device,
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
        let inputs = frame_scene::LayerInputs { time: Some(self.started.elapsed().as_secs_f64()), ..Default::default() };
        let target = (self.device.clone(), COLOUR_FORMAT, DEPTH_FORMAT);
        let stage = self.sky.stage(scene, camera.position, inputs, target);
        self.warming = matches!(stage, Ok(SkyStage::Warming));
        match stage {
            Ok(SkyStage::Draw(stage)) => {
                self.error = None;
                vec![(frame_types::Slot::AfterLights, stage)]
            }
            Ok(SkyStage::Nothing | SkyStage::Warming) => {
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

/// Which map a loaded sky is the sky of: the source's file, region and
/// in-memory length.
fn sky_key(source: &scenario_edit::MapSource) -> String {
    format!("{:?}|{:?}|{:?}", source.path, source.region, source.bytes.as_ref().map(|b| b.len()))
}

/// Loads the scenario's first sky ([`scenario_edit::scene::scenario_skies`])
/// with the game's loader, on `ctx`'s device.
fn load_sky(session: &scenario_edit::Session, ctx: &gfx::GfxContext) -> Result<SkyLayer, String> {
    let source = session.source().ok_or("no map is open")?;
    let constants = session.sky_constants.clone()?;
    let mut map = source.open_with(|r| Box::new(r) as Box<dyn MapReader>).map_err(|e| e.to_string())?;
    let sky = *scenario_edit::scene::scenario_skies(&mut map).first().ok_or("the scenario names no sky")?;
    let files = scenario_edit::scene::resource_files(source);
    let palettes = scenario_edit::native_view::ScenePalette::stage_palettes(session.scene_palette.as_ref());
    let sky = HostSky::load(map, files, palettes, session.stream_formats.clone(), sky, constants, &ctx.device, &ctx.queue)?;
    Ok(SkyLayer { sky, device: ctx.device.clone(), started: Instant::now(), error: None, warming: false })
}

/// The world's phases as a stage.
struct WorldStage {
    worlds: SharedWorlds,
    phase: Phase,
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

    fn draw(&mut self, on: &level_frame::Attached, encoder: &mut wgpu::CommandEncoder, camera: &frame_types::RenderCamera, view: &ViewInputs) -> usize {
        let size = [on.size.0, on.size.1];
        NativeWorld::record_worlds(
            &mut lock(&self.worlds), self.phase, &on.device, &on.queue, encoder, &on.color, on.color_format, &on.depth,
            on.depth_format, size, camera, view, on.lighting,
        )
    }
}

/// The placed objects' native models as a stage.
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

/// The objects' gap: the game's object stage reads guest memory, so the
/// placements draw through its model pass alone.
pub(crate) const OBJECTS_GAP: &str = "objects: the game's object stage (game-render `native_objects_glue`, lit object programs, shadows cast and received) reads nodes and the scene walk from the running game; the placements draw through the game's model pass at rest (`model_gpu::GpuModels`), unshadowed";
/// The collision look's gap: the level has no collision surfaces read.
pub(crate) const NO_COLLISION_GAP: &str = "collision: the level's collision BSP did not read, so the collision stage draws nothing";

/// What the game's renderer draws nothing of in `look`, nothing standing
/// in: each BSP the game's world cannot draw (`bsp_gaps`, in the Game
/// look) and the objects' stage when there are objects. The sky model's
/// are its own ([`LevelView::draw`]).
pub(crate) fn gaps(look: WorldLook, bsp_gaps: impl IntoIterator<Item = String>, objects: bool) -> Vec<String> {
    let mut out: Vec<String> = if look == WorldLook::Game { bsp_gaps.into_iter().collect() } else { Vec::new() };
    if objects {
        out.push(OBJECTS_GAP.to_owned());
    }
    out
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
            world_gaps.extend(world.gap());
        }
        let has_objects = lock(&objects).as_ref().is_some_and(|o| o.placed() > 0);
        // Each world named its own gap for the look (`NativeWorld::gap`).
        let mut gaps = gaps(WorldLook::Game, world_gaps, has_objects);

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
        if layers.visible(LayerId::Objects) {
            opaque.push(share(ObjectStage(objects)));
        }

        // The sky model, by the game's sky stage, behind the level.
        let mut scene: Vec<SharedScene> = Vec::new();
        let mut sky = None;
        if layers.visible(LayerId::Sky) {
            let key = session.source().map(sky_key).unwrap_or_default();
            if self.sky.as_ref().is_none_or(|(k, _)| *k != key) {
                self.sky = Some((key, load_sky(session, ctx).map(|l| Arc::new(Mutex::new(l)))));
            }
            match self.sky.as_ref().map(|(_, s)| s) {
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
            tag_sun: inputs.tag_sun,
            fog,
            clouds: inputs.clouds,
            sky: Viewport::background(),
            lighting: inputs.lighting,
            bounds: vp.world_bounds(),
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
        self.warming = sky.as_ref().is_some_and(|l| lock(l).warming);
        if self.warming {
            // The next frame draws the sky its pipelines were compiling for.
            crate::perf::keep_drawing("sky");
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

    /// Whether the level has drawn through the game's renderer.
    pub(crate) fn drew(&self) -> bool {
        self.drawn.is_some()
    }
}

/// The gaps over the picture at `rect` (origin and size): one
/// line at the bottom left, warning-coloured, naming what the game's
/// renderer did not draw ([`Drawn::gap_line`]). Nothing with no gap.
pub(crate) fn gap_overlay(ui: &dear_imgui_rs::Ui, drawn: Option<&Drawn>, rect: [f32; 4]) {
    let Some(text) = drawn.and_then(Drawn::gap_line) else { return };
    let dl = ui.get_window_draw_list();
    let [w, h] = ui.calc_text_size(&text);
    let a = [rect[0] + 10.0, rect[1] + rect[3] - h - 34.0];
    dl.add_rect([a[0] - 5.0, a[1] - 3.0], [a[0] + w + 5.0, a[1] + h + 3.0], crate::theme::faded(crate::theme::SHADOW, 0.85))
        .rounding(crate::theme::CONTROL_R)
        .filled(true)
        .build();
    dl.add_text(a, crate::theme::WARN, &text);
    crate::ui::controls::record_overlay(&text, a, [w, h]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A gap is shown, named, in place of a stand-in look; with none the
    /// picture has no line.
    #[test]
    fn the_gaps_are_named_over_the_picture() {
        let mut drawn = Drawn::default();
        assert_eq!(drawn.gap_line(), None);
        drawn.gaps.push("BSP 0x7: the game's world compiles no material here".into());
        let line = drawn.gap_line().unwrap();
        assert!(line.starts_with("Not drawn by the game's renderer: BSP 0x7"), "{line}");
        drawn.gaps.push("BSP 0x8: the same".into());
        assert!(drawn.gap_line().unwrap().ends_with("(and 1 more, see view.stats)"));
    }

    /// The frame's inputs default to the game's picture.
    #[test]
    fn the_inputs_default_to_the_game_look() {
        assert_eq!(Inputs::default().look, WorldLook::Game);
    }

    /// The objects' stage is a gap with objects; a BSP the game's world
    /// cannot draw is one in the Game look only (the debug views draw the
    /// same world through the debug pass). The sky model is no gap: the
    /// game's sky stage draws it.
    #[test]
    fn the_gaps_name_what_the_game_renderer_cannot_draw() {
        let bsp = || ["BSP 0x7: no material".to_owned()];
        assert_eq!(gaps(WorldLook::Game, bsp(), false), vec![bsp()[0].clone()]);
        assert_eq!(gaps(WorldLook::Flat, bsp(), true), vec![OBJECTS_GAP.to_owned()]);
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
        let layer = Arc::new(Mutex::new(SkyLayer { sky: host, device: ctx.device.clone(), started: Instant::now(), error: None, warming: false }));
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
}
