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
//!  CharacterLayer: HostPlacement { nodes: the pose } -> stage_sorted
//!        |   Opaque: layer 3     AfterLights: layer 15 (the visor)
//!        v
//!  LevelFrame { scene: [character], look: noon over the backdrop }
//!        |   Renderer::draw_hosted (the graph, its post)
//!        v
//!  HostedFrame colour -> the stage's own texture | read back (pose.render)
//! ```

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use game_render::native_objects_glue::host::{HostObjects, HostPlacement, MapReader, NativeMap};
use level_frame::{LevelFrame, Look, SceneLayer, SharedScene};
use map::TagId;
use native_render::{HostedFrame, RenderOptions, Renderer};
use scenario_edit::geometry::Camera;
use scenario_edit::render::lock;

use super::App;
use super::anim::PoseModel;
use super::pose::{Backdrop, Character};
use crate::viewport::level::Loading;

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

/// The scene key of the posed character: the frame holds it alone.
const CHARACTER: u32 = 1;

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
}

impl SceneLayer for CharacterLayer {
    fn name(&self) -> &'static str {
        "pose character"
    }

    fn build(
        &mut self,
        scene: &mut frame_scene::SceneBuilder,
        _: &frame_types::RenderCamera,
    ) -> Vec<(frame_types::Slot, Box<dyn native_render::Stage>)> {
        use native_render::frame_graph::targets::{COLOUR_FORMAT, DEPTH_FORMAT};
        let placement = HostPlacement {
            key: CHARACTER,
            definition: self.definition,
            placement: frame_scene::NodeMatrix::IDENTITY,
            light: None,
            nodes: Some(self.nodes.clone()),
        };
        let time = Some(self.started.elapsed().as_secs_f64());
        let target = (self.device.clone(), COLOUR_FORMAT, DEPTH_FORMAT);
        match self.objects.stage_sorted(scene, &[placement], self.defaults, time, target) {
            Ok(drawn) => {
                self.error = None;
                self.warming = drawn.warming;
                self.left_out = drawn.placed.left_out;
                self.parts = drawn.placed.parts;
                self.sorted = drawn.placed.sorted;
                self.drew = drawn.stage.is_some() || drawn.sorted.is_some();
                let opaque = drawn.stage.map(|s| (frame_types::Slot::Opaque, s));
                let late = drawn.sorted.map(|s| (frame_types::Slot::AfterLights, s));
                opaque.into_iter().chain(late).collect()
            }
            Err(why) => {
                self.error = Some(why);
                self.warming = false;
                self.drew = false;
                Vec::new()
            }
        }
    }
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
}

/// The game's renderer for one stage: the loaded character and the
/// renderer that draws it, kept across frames.
#[derive(Default)]
pub(crate) struct GameStage {
    /// The map and object the load is for.
    key: Option<(Option<String>, TagId)>,
    load: Option<Loading<CharacterLayer>>,
    renderer: Option<Renderer>,
    /// The last frame, kept alive while the stage copies it.
    frame: Option<HostedFrame>,
    tick: u32,
    /// The last frame left a pipeline compiling: the next draws more.
    pub(crate) warming: bool,
}

impl GameStage {
    /// The route for character `c` of `app`'s shown map: its load started
    /// (off the UI thread) when the character or the map changed, then
    /// polled.
    pub(crate) fn route(&mut self, app: &App, c: &Character, ctx: &gfx::GfxContext) -> Route {
        let key = (c.map.clone(), c.object);
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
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
        let key = (c.map.clone(), c.object);
        if self.key.as_ref() != Some(&key) || !matches!(self.load, Some(Loading::Done(_))) {
            self.key = Some(key);
            let loaded = character_load(app, c.object, ctx).and_then(|load| load());
            self.load = Some(Loading::Done(loaded.map(|l| Arc::new(Mutex::new(l)))));
        }
        self.polled()
    }

    fn polled(&mut self) -> Route {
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
    }

    /// Draws `model` (its pose) through `layer` at `camera` over
    /// `backdrop` at `size`, leaving the frame in the renderer's targets
    /// ([`Self::colour`]). `Err` names why nothing of it can draw.
    pub(crate) fn draw(
        &mut self,
        ctx: &gfx::GfxContext,
        layer: &Arc<Mutex<CharacterLayer>>,
        model: &PoseModel,
        camera: &Camera,
        backdrop: Backdrop,
        size: [u32; 2],
    ) -> Result<Drew, String> {
        lock(layer).nodes = model.nodes.clone();
        let renderer = self
            .renderer
            .get_or_insert_with(|| Renderer::with_options(ctx.clone(), (size[0], size[1]), RenderOptions::default()));
        let mut view = scenario_edit::native_view::render_camera(camera, size);
        view.viewport = [0, 0, 480, 640];
        let frame = LevelFrame {
            camera: view,
            opaque: Vec::new(),
            after_lights: Vec::new(),
            scene: vec![Arc::clone(layer) as SharedScene],
            look: look(backdrop),
        };
        self.tick = self.tick.wrapping_add(1);
        self.frame = Some(frame.draw(renderer, (size[0], size[1]), self.tick));
        let l = lock(layer);
        self.warming = l.error.is_none() && l.warming;
        if let Some(why) = &l.error {
            return Err(format!("the game's object stage: {why}"));
        }
        if l.parts == 0 && l.sorted == 0 {
            let first = l.left_out.first().map_or("no part of it has a layer-3 or layer-15 program".to_owned(), Clone::clone);
            return Err(format!("nothing of the character draws: {first}"));
        }
        Ok(Drew { any: l.drew, warming: l.warming, gaps: l.left_out.clone(), opaque: l.parts, sorted: l.sorted })
    }

    /// The last frame's colour (`Rgba8Unorm`, gamma space) and its size.
    pub(crate) fn colour(&self) -> Option<(&wgpu::Texture, (u32, u32))> {
        self.frame.as_ref().map(|f| (&f.colour, f.size))
    }

    /// `model` drawn once its pipelines are made (at most [`WARM_FRAMES`]),
    /// read back as RGBA: `pose.render`'s picture.
    pub(crate) fn capture(
        &mut self,
        ctx: &gfx::GfxContext,
        layer: &Arc<Mutex<CharacterLayer>>,
        model: &PoseModel,
        camera: &Camera,
        backdrop: Backdrop,
        size: [u32; 2],
    ) -> Result<(Vec<u8>, u32, u32, Drew), String> {
        let mut drew = self.draw(ctx, layer, model, camera, backdrop, size)?;
        for _ in 0..WARM_FRAMES {
            if drew.any && !drew.warming {
                break;
            }
            std::thread::sleep(WARM_STEP);
            drew = self.draw(ctx, layer, model, camera, backdrop, size)?;
        }
        if drew.warming {
            drew.gaps.push("a pipeline was still compiling when the picture was taken".to_owned());
        }
        let (texture, (w, h)) = self.colour().ok_or("the renderer made no frame")?;
        let rgba = crate::headless::read_texture(&ctx.device, &ctx.queue, texture).map_err(|e| format!("{e:#}"))?;
        Ok((rgba, w, h, drew))
    }
}

/// The stage's look: the noon sun of the game's Dynamic lighting over the
/// backdrop's colour, no fog and no clouds. The page's light choice is the
/// preview's; the game's route lights the character by the game's default
/// object lighting under that sun.
fn look(backdrop: Backdrop) -> Look {
    let [r, g, b] = backdrop.colour();
    Look { sky: [r as f32, g as f32, b as f32, 1.0], ..Look::noon() }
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
    let (device, queue) = (ctx.device.clone(), ctx.queue.clone());
    Ok(move || {
        let objects = HostObjects::load(map, files, palettes, formats, &[object], &device, &queue)?;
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
        })
    })
}

impl App {
    /// The map the Tags tool shows, opened for the game's loader (which
    /// reads it on a worker thread).
    pub(crate) fn shown_native_map(&self) -> Result<NativeMap, String> {
        if let Some(b) = &self.tag_browse {
            let src = self.source.as_ref().ok_or("open a disc, map or folder first")?;
            let (path, region) = src.location(&b.map).map_err(|e| format!("{e:#}"))?;
            let file = std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let reader: Box<dyn MapReader> = Box::new(std::io::BufReader::new(file));
            return match region {
                None => map::Map::from_reader(reader),
                Some((base, len)) => map::Map::from_region(reader, base, len),
            }
            .map_err(|e| format!("{}: {e}", path.display()));
        }
        let s = self.session.source().ok_or("no scenario is open")?;
        s.open_with(|r| Box::new(r) as Box<dyn MapReader>).map_err(|e| e.to_string())
    }
}
