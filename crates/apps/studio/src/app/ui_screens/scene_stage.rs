//! The renderer of a menu screen's 3D parts (docs/apps/studio/main-menu.md,
//! "The 3D scene"): the menu scenario, loaded with no game and drawn by the
//! game's renderer on a device of its own, read back as pictures the
//! screen's CPU raster lays under and among its bitmaps.
//!
//! ```text
//!  mainmenu.map ─► level_load (worlds, sky) ──────────────┐
//!      ├► object blocks + names ─► HostObjects ───────────┼─► LevelFrame ─► picture
//!      └► mainmenu_flythrough, ui_path_* ─► the camera ───┘
//! ```
//!
//! The load runs off the UI thread. A picture is drawn on the caller's, a
//! frame a call ([`Stage::step`]) until its pipelines are made: a frame's
//! look is state of the whole process.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::app::screen_kit::ui_kit::preview::Image;
use game_render::native_objects_glue::SEAMS;
use game_render::native_objects_glue::host::{HostObjects, HostPlacement, ObjectLight};
use hs::cinematic::Timeline;
use hs::cinematic::level::CameraPoint;
use level_frame::{LevelFrame, Look, SceneLayer, SharedScene, Sun};
use map::TagId;
use native_render::{RenderOptions, Renderer};
use scenario_edit::geometry;
use scenario_edit::layout::{self, BlockKind};
use scenario_edit::render::lock;
use tags::effects::{Ctx, Rec};

use super::menu::Scene;
use crate::App;
use crate::app::cinematics::{self, MENU_MAP, MENU_SCRIPT, Placed};
use crate::app::pose_background::matte;
use crate::app::pose_level::{LEVEL_FAR, PoseLevel, level_load};
use crate::app::scripts::Loaded as Scripts;
use crate::app::stage_light::Rig;
use crate::viewport::level::Loading;

/// The game's picture.
const PICTURE: [u32; 2] = [640, 480];

/// A model scene smaller than this on both sides is drawn larger and
/// averaged down: the frame's passes are made for the game's picture.
const DRAWN: u32 = 480;

/// How long a picture waits for its pipelines. In time and not in frames: a
/// frame with nothing in it yet is over at once, however busy the machine.
const WARM: Duration = Duration::from_secs(120);

/// The model view's planes (`0x00467014`, `0x00467018`) and the lens its
/// draw makes of the tag's (`0x002b0d2b`): clamped to 1 to 359
/// (`0x0045dbc0`, `0x0045e5b0`) and times pi / 360 (`0x0045e5ac`).
const MODEL_NEAR: f32 = 1.0 / 64.0;
const MODEL_FAR: f32 = 1024.0;

/// The vertical field, radians, of a model scene's `fov`.
pub(super) fn model_lens(fov: f32) -> f32 {
    fov.clamp(1.0, 359.0) * std::f32::consts::PI / 360.0
}

/// One block of placed objects: its object type (what an object name's
/// row holds), and where the scenario keeps its rows and palette.
#[derive(Clone, Copy)]
struct Block {
    object_type: i16,
    rows: usize,
    stride: usize,
    palette: usize,
}

/// The bipeds, which the scenario editor has no block for. The menu's
/// characters are placed here (docs/apps/studio/main-menu.md, "Evidence").
const BIPEDS: Block = Block { object_type: 0, rows: 0x60, stride: 0x54, palette: 0x68 };
/// A palette row, a tag reference first.
const PALETTE_STRIDE: usize = 0x28;
/// The scenario root bytes read: past the crates' palette.
const ROOT: usize = 0x3e0;

/// An object the scenario places.
#[derive(Clone, Debug, PartialEq)]
struct Object {
    /// The scenario's object name of it.
    name: Option<String>,
    definition: TagId,
    placement: frame_scene::NodeMatrix,
}

/// The object blocks read: the bipeds and the editor's, less the sounds.
fn blocks() -> Vec<Block> {
    let edited = layout::BLOCKS.iter().filter(|b| b.kind != BlockKind::SoundScenery).filter_map(|b| {
        Some(Block {
            object_type: b.object_type?,
            rows: b.offset as usize,
            stride: b.stride as usize,
            palette: b.palette.as_ref()?.offset as usize,
        })
    });
    std::iter::once(BIPEDS).chain(edited).collect()
}

/// The name of each (object type, placement index) the scenario names.
fn names(rows: &[Vec<u8>]) -> HashMap<(i16, i16), String> {
    rows.iter()
        .filter_map(|row| {
            let r = Rec(row);
            let text = &row[..32];
            let end = text.iter().position(|b| *b == 0).unwrap_or(text.len());
            let name = std::str::from_utf8(&text[..end]).ok().filter(|n| !n.is_empty())?;
            Some(((r.i16(layout::OBJECT_NAME_TYPE), r.i16(layout::OBJECT_NAME_PLACEMENT)), name.to_owned()))
        })
        .collect()
}

/// A placement's row: the palette index first, position `+0x08`, yaw,
/// pitch and roll `+0x14`, scale `+0x20` with 0 for 1 (`scenario_layout`'s
/// common object head). `None` for a row off its palette or not finite.
fn object(row: &[u8], palette: &[TagId], name: Option<String>) -> Option<Object> {
    let r = Rec(row);
    let definition = *palette.get(usize::try_from(r.i16(0)).ok()?)?;
    let vec = |at: usize| [r.f32(at), r.f32(at + 4), r.f32(at + 8)];
    let (position, turn, scale) = (vec(0x08), vec(0x14), r.f32(0x20));
    if definition == TagId::NULL || !position.iter().chain(&turn).chain([&scale]).all(|v| v.is_finite()) {
        return None;
    }
    let [forward, left, up] = geometry::rotation(turn);
    Some(Object {
        name,
        definition,
        placement: frame_scene::NodeMatrix { scale: if scale == 0.0 { 1.0 } else { scale }, forward, left, up, position },
    })
}

/// Every object `map`'s scenario places.
fn objects<R: std::io::Read + std::io::Seek>(map: &mut map::Map<R>) -> Result<Vec<Object>, String> {
    let address = map.scenario().and_then(|s| s.location).ok_or("the map has no scenario")?.address;
    let mut ctx = Ctx::new(map);
    let said = |e: tags::Error| format!("the scenario's objects: {e}");
    let root = ctx.mem.read(address, ROOT).map_err(said)?;
    let root = Rec(&root);
    let named = names(&ctx.block(root.block(layout::OBJECT_NAMES as usize), layout::OBJECT_NAME_STRIDE as usize).map_err(said)?);
    let mut out = Vec::new();
    for b in blocks() {
        let palette: Vec<TagId> =
            ctx.block(root.block(b.palette), PALETTE_STRIDE).map_err(said)?.iter().map(|e| Rec(e).tag_ref(0).id).collect();
        for (i, row) in ctx.block(root.block(b.rows), b.stride).map_err(said)?.iter().enumerate() {
            let name = i16::try_from(i).ok().and_then(|i| named.get(&(b.object_type, i)).cloned());
            out.extend(object(row, &palette, name));
        }
    }
    Ok(out)
}

/// The menu's camera: its script's shots through the scenario's points.
struct Flythrough {
    timeline: Timeline,
    points: Vec<CameraPoint>,
}

impl Flythrough {
    fn read<R: std::io::Read + std::io::Seek>(map: &mut map::Map<R>, executable: Result<(String, Vec<u8>), String>) -> Result<Self, String> {
        let points = cinematics::read(map)?.points;
        let scripts = Scripts::read(MENU_MAP, map, executable, None)?;
        let script = scripts
            .entries
            .iter()
            .find(|e| e.kind != "global" && e.source.name.eq_ignore_ascii_case(MENU_SCRIPT))
            .ok_or_else(|| format!("the map has no script {MENU_SCRIPT}"))?;
        let timeline = hs::cinematic::timeline(&script.source.source, &script.source.name, &|_| false)?;
        Ok(Self { timeline, points })
    }

    /// Where the camera is at `tick`, and its vertical field, radians.
    fn at(&self, tick: u32) -> Option<(Placed, f32)> {
        let placed = cinematics::pose_at(&self.timeline, &self.points, tick)?;
        Some((placed, crate::camera::vertical_of(cinematics::lens_at(&self.timeline, tick))))
    }
}

/// The scenario's objects as a layer of a frame: those in `shown`.
struct Placements {
    objects: HostObjects,
    shown: Vec<HostPlacement>,
    defaults: Option<frame_scene::Defaults>,
    device: wgpu::Device,
    started: Instant,
    error: Option<String>,
    left_out: Vec<String>,
    warming: bool,
}

impl SceneLayer for Placements {
    fn name(&self) -> &'static str {
        "menu objects"
    }

    fn build(&mut self, scene: &mut frame_scene::SceneBuilder, camera: &frame_types::RenderCamera) -> Vec<(frame_types::Slot, Box<dyn native_render::Stage>)> {
        let stage = |(slot, op)| match op {
            native_render::FrameOp::Stage { stage, .. } => Some((slot, stage)),
            _ => None,
        };
        self.build_ops(scene, camera).into_iter().filter_map(stage).collect()
    }

    fn build_ops(&mut self, scene: &mut frame_scene::SceneBuilder, _: &frame_types::RenderCamera) -> Vec<(frame_types::Slot, native_render::FrameOp)> {
        use native_render::frame_graph::targets::{COLOUR_FORMAT, DEPTH_FORMAT};
        let time = Some(self.started.elapsed().as_secs_f64());
        let target = (self.device.clone(), COLOUR_FORMAT, DEPTH_FORMAT);
        match self.objects.stage_sorted(scene, &self.shown, self.defaults, time, target) {
            Ok(mut drawn) => {
                self.error = None;
                self.warming = drawn.warming;
                self.left_out = drawn.placed.take_lines();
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

/// The menu scenario, loaded.
struct Loaded {
    level: PoseLevel,
    rows: Vec<Object>,
    objects: Arc<Mutex<Placements>>,
    /// The sky tag's own sun.
    sun: Option<scenario_edit::scene::Sun>,
    camera: Result<Flythrough, String>,
    gaps: Vec<String>,
}

impl Loaded {
    /// The light an object at `p` takes from the level: its floor's, else
    /// the sky's sun, as the World viewport lights one.
    fn light(&self, p: [f32; 3]) -> Option<ObjectLight> {
        let (colour, way) = self.level.light_at(p).or_else(|| self.sun.map(|s| (s.color.map(|c| c * s.power), s.direction)))?;
        Some(Rig::level(colour, way).object_light(&geometry::Camera::default()))
    }

    /// The objects at `rows`, each lit by `light`.
    fn placements(&self, rows: impl IntoIterator<Item = usize>, light: impl Fn(&Object) -> Option<ObjectLight>) -> Vec<HostPlacement> {
        let held = lock(&self.objects);
        rows.into_iter()
            .map(|i| {
                let o = &self.rows[i];
                HostPlacement {
                    key: i as u32 + 1,
                    definition: o.definition,
                    placement: o.placement,
                    light: light(o).map(Into::into),
                    nodes: None,
                    colours: held.objects.change_colours(o.definition),
                }
            })
            .collect()
    }
}

/// What the load reads of `app`, taken on the UI thread, and the load.
fn load(app: &App, ctx: &gfx::GfxContext) -> Result<impl FnOnce() -> Result<Loaded, String> + Send + 'static, String> {
    let level = level_load(app, MENU_MAP, ctx)?;
    let mut read = app.source_native_map(MENU_MAP)?;
    let host = app.source_native_map(MENU_MAP)?;
    let files = app.source_map_raw_files(MENU_MAP)?;
    let executable = app.source().ok_or("no disc is open")?.executable().map_err(|e| format!("{e:#}"));
    let palettes = scenario_edit::native_view::ScenePalette::stage_palettes(app.session.scene_palette.as_ref());
    let formats = app.session.stream_formats.clone();
    let defaults = app.session.object_defaults;
    let (device, queue) = (ctx.device.clone(), ctx.queue.clone());
    Ok(move || {
        let level = level()?;
        let rows = objects(&mut read)?;
        let camera = Flythrough::read(&mut read, executable);
        let sun = scenario_edit::scene::scenario_skies(&mut read)
            .into_iter()
            .find_map(|id| map::sky::Sky::read_from_map(&mut read, id).ok())
            .and_then(|sky| scenario_edit::scene::atmosphere_of(&sky, "").sun);
        let wanted: Vec<TagId> = rows.iter().map(|o| o.definition).collect();
        let objects = HostObjects::load(host, files, palettes, formats, &wanted, &device, &queue, SEAMS)?;
        let mut gaps = level.gaps.clone();
        gaps.extend(objects.gaps().iter().map(|g| format!("objects: {g}")));
        if let Some(sky) = &level.sky {
            gaps.extend(lock(sky).gaps().into_iter().map(|g| format!("sky: {g}")));
        }
        let objects = Arc::new(Mutex::new(Placements {
            objects,
            shown: Vec::new(),
            defaults,
            device,
            started: Instant::now(),
            error: None,
            left_out: Vec::new(),
            warming: false,
        }));
        Ok(Loaded { level, rows, objects, sun, camera, gaps })
    })
}

/// What a picture is of.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Subject {
    /// The scene behind the shell at a tick of the flythrough.
    Backdrop(u32),
    /// A model scene, over clear.
    Model(Scene),
}

/// A subject's frame: what is in it and from where.
struct Shot {
    camera: frame_types::RenderCamera,
    /// The picture's size, and the size it is drawn at.
    size: [u32; 2],
    drawn: [u32; 2],
    world: bool,
    shown: Vec<HostPlacement>,
}

/// The size a picture of `size` is drawn at: whole times larger until a
/// side is [`DRAWN`].
fn drawn_size(size: [u32; 2]) -> [u32; 2] {
    let k = DRAWN.div_ceil(size[0].max(size[1]).max(1)).clamp(1, 16);
    size.map(|v| v * k)
}

/// The camera at `position` along `forward`, on the guest's view.
fn camera(position: [f32; 3], forward: [f32; 3], up: [f32; 3], fov: f32, near: f32, far: f32) -> frame_types::RenderCamera {
    frame_types::RenderCamera { near, far, ..level_frame::camera(position, forward, up, fov) }
}

/// The portrait light of the Pose stage, seen from a model scene's camera.
/// The game lights the menu's characters by its cinematic lighting, which
/// Studio does not have.
fn portrait(position: [f32; 3]) -> ObjectLight {
    let along = cinematics::camera_at(position, [std::f32::consts::FRAC_PI_2, 0.0, 0.0]).unwrap_or_default();
    Rig { follow_camera: true, ..Rig::default() }.object_light(&along)
}

/// The rows a model scene's names select, and the names with no object:
/// the first row of each non-empty name, in the block's order
/// (`0x0011c0b0`).
fn selected(rows: &[Object], names: &[String]) -> (Vec<usize>, Vec<String>) {
    let (mut found, mut missing) = (Vec::new(), Vec::new());
    for name in names.iter().filter(|n| !n.is_empty()) {
        match rows.iter().position(|o| o.name.as_deref() == Some(name.as_str())) {
            Some(i) => found.push(i),
            None => missing.push(name.clone()),
        }
    }
    (found, missing)
}

fn shot(l: &Loaded, subject: &Subject) -> Result<Shot, String> {
    match subject {
        Subject::Backdrop(tick) => {
            let through = l.camera.as_ref().map_err(|why| format!("the menu's camera: {why}"))?;
            let (at, fov) = through.at(*tick).ok_or("the flythrough names a camera point the map lacks")?;
            let [forward, _, up] = geometry::rotation(at.orientation);
            let far = l.level.sky.as_ref().and_then(|s| lock(s).reach(at.position)).map_or(LEVEL_FAR, |r| r.max(LEVEL_FAR));
            Ok(Shot {
                camera: camera(at.position, forward, up, fov, 0.05, far),
                size: PICTURE,
                drawn: PICTURE,
                world: true,
                shown: l.placements(0..l.rows.len(), |o| l.light(o.placement.position)),
            })
        }
        Subject::Model(s) => {
            let (rows, _) = selected(&l.rows, &s.objects);
            if rows.is_empty() {
                return Err(format!("the menu scenario places no object named {}", s.objects.join(", ")));
            }
            let size = s.pixels().ok_or("its viewport has no pixel")?;
            let light = portrait(s.camera);
            Ok(Shot {
                camera: camera(s.camera, [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], model_lens(s.fov), MODEL_NEAR, MODEL_FAR),
                size,
                drawn: drawn_size(size),
                world: false,
                shown: l.placements(rows, |_| Some(light)),
            })
        }
    }
}

/// `rgba` (`from`) averaged onto `to`, colours weighed by their alpha.
fn fitted(rgba: Vec<u8>, from: [u32; 2], to: [u32; 2]) -> Vec<u8> {
    if from == to {
        return rgba;
    }
    let span = |i: u32, k: usize| {
        let at = |i: u32| (u64::from(i) * u64::from(from[k]) / u64::from(to[k])) as u32;
        let a = at(i).min(from[k].saturating_sub(1));
        a..at(i + 1).max(a + 1).min(from[k])
    };
    let mut out = Vec::with_capacity((to[0] * to[1] * 4) as usize);
    for y in 0..to[1] {
        for x in 0..to[0] {
            let (mut sum, mut alpha, mut n) = ([0u64; 3], 0u64, 0u64);
            for sy in span(y, 1) {
                for sx in span(x, 0) {
                    let p = &rgba[((sy * from[0] + sx) * 4) as usize..][..4];
                    let a = u64::from(p[3]);
                    for (s, c) in sum.iter_mut().zip(p) {
                        *s += u64::from(*c) * a;
                    }
                    alpha += a;
                    n += 1;
                }
            }
            out.extend(sum.map(|s| (s / alpha.max(1)) as u8));
            out.push((alpha / n.max(1)) as u8);
        }
    }
    out
}

/// The menu scenario's renderer: its load, then a frame a call.
pub(super) struct Stage {
    ctx: gfx::GfxContext,
    _watched: mem_watch::gpu::DeviceRegistration,
    load: Loading<Loaded>,
    renderer: Option<Box<Renderer>>,
    tick: u32,
    /// The subject being drawn, and since when.
    warm: Option<(Subject, Instant)>,
}

impl Stage {
    /// A stage of `app`'s source, its load started.
    pub fn start(app: &App) -> Result<Self, String> {
        let ctx = gfx::GfxContext::headless().map_err(|e| format!("no renderer here: {e}"))?;
        let load = Loading::start(load(app, &ctx)?);
        Ok(Self { _watched: ctx.watch_resources(), ctx, load, renderer: None, tick: 0, warm: None })
    }

    /// Whether the scenario is loaded; `Err` when it did not load.
    pub fn poll(&mut self) -> Result<bool, String> {
        match self.load.poll() {
            None => Ok(false),
            Some(Ok(_)) => Ok(true),
            Some(Err(why)) => Err(why.clone()),
        }
    }

    fn loaded(&mut self) -> Option<Arc<Mutex<Loaded>>> {
        self.load.poll()?.as_ref().ok().cloned()
    }

    /// The flythrough's length in ticks, once loaded.
    pub fn length(&mut self) -> Option<u32> {
        let l = self.loaded()?;
        let l = lock(&l);
        l.camera.as_ref().ok().map(|c| c.timeline.ticks)
    }

    /// Where the flythrough's camera is at `tick`: position and yaw,
    /// pitch and roll in radians.
    pub fn camera(&mut self, tick: u32) -> Option<[[f32; 3]; 2]> {
        let l = self.loaded()?;
        let l = lock(&l);
        let (at, _) = l.camera.as_ref().ok()?.at(tick)?;
        Some([at.position, at.orientation])
    }

    /// What the pictures leave out, each named.
    pub fn gaps(&mut self) -> Vec<String> {
        let Some(l) = self.loaded() else { return Vec::new() };
        let l = lock(&l);
        let held = lock(&l.objects);
        let mut gaps = l.gaps.clone();
        gaps.extend(held.error.iter().map(|e| format!("objects: {e}")));
        gaps.extend(held.left_out.iter().map(|e| format!("objects: {e}")));
        gaps
    }

    /// The names of `scene` the menu scenario places no object for.
    pub fn missing(&mut self, scene: &Scene) -> Vec<String> {
        self.loaded().map(|l| selected(&lock(&l).rows, &scene.objects).1).unwrap_or_default()
    }

    fn frame(&mut self, l: &Loaded, shot: &Shot, clear: [f32; 3]) -> Result<(Vec<u8>, bool), String> {
        lock(&l.objects).shown.clone_from(&shot.shown);
        let mut scene: Vec<SharedScene> = vec![Arc::clone(&l.objects) as SharedScene];
        let (mut opaque, mut after_lights) = (Vec::new(), Vec::new());
        let mut look = Look { sky: [clear[0], clear[1], clear[2], 1.0], ..Look::noon() };
        if shot.world {
            opaque.push(Arc::clone(&l.level.layers.0));
            after_lights.push(Arc::clone(&l.level.layers.1));
            scene.extend(l.level.sky.iter().map(|s| Arc::clone(s) as SharedScene));
            look = Look { sun: Sun::Own, tag_sun: l.sun.map(|s| s.direction), ..look };
        }
        let size = (shot.drawn[0], shot.drawn[1]);
        let ctx = self.ctx.clone();
        let renderer = self.renderer.get_or_insert_with(|| Box::new(Renderer::with_options(ctx, size, RenderOptions::default())));
        self.tick = self.tick.wrapping_add(1);
        let hosted = LevelFrame { camera: shot.camera, opaque, after_lights, scene, look }.draw(renderer, size, self.tick);
        let sky = shot.world && l.level.sky.as_ref().is_some_and(|s| lock(s).warming());
        if sky || lock(&l.objects).warming {
            return Ok((Vec::new(), true));
        }
        let mut rgba = crate::headless::read_texture(&self.ctx.device, &self.ctx.queue, &hosted.colour)
            .map_err(|e| format!("the picture did not read back: {e:#}"))?;
        for p in rgba.chunks_exact_mut(4) {
            p[3] = 255;
        }
        Ok((fitted(rgba, [hosted.size.0, hosted.size.1], shot.drawn), false))
    }

    /// One frame of `subject`: its picture once its pipelines are made,
    /// `None` until then or while the scenario loads.
    pub fn step(&mut self, subject: &Subject) -> Result<Option<Image>, String> {
        if !self.poll()? {
            return Ok(None);
        }
        let Some(loaded) = self.loaded() else { return Ok(None) };
        let l = lock(&loaded);
        let shot = shot(&l, subject)?;
        if self.warm.as_ref().is_none_or(|(s, _)| s != subject) {
            self.warm = Some((subject.clone(), Instant::now()));
        }
        let waited = self.warm.as_ref().map_or(Duration::ZERO, |(_, since)| since.elapsed());
        let (black, warming) = self.frame(&l, &shot, [0.0; 3])?;
        if warming {
            if waited >= WARM {
                return Err("its pipelines did not finish compiling".to_owned());
            }
            return Ok(None);
        }
        if let Some(why) = &lock(&l.objects).error
            && !shot.world
        {
            return Err(format!("the object stage: {why}"));
        }
        let rgba = if shot.world {
            black
        } else {
            // Over black and over white: the difference is the alpha.
            let (white, again) = self.frame(&l, &shot, [1.0; 3])?;
            if again {
                return Ok(None);
            }
            matte(&black, &white)
        };
        self.warm = None;
        let lit = |p: &[u8]| if shot.world { p[..3].iter().any(|c| *c != 0) } else { p[3] != 0 };
        if !rgba.chunks_exact(4).any(lit) {
            return Err("nothing of it draws".to_owned());
        }
        Ok(Some(Image { width: shot.size[0], height: shot.size[1], rgba: fitted(rgba, shot.drawn, shot.size) }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(palette: i16, position: [f32; 3], scale: f32) -> Vec<u8> {
        let mut b = vec![0u8; 0x54];
        b[..2].copy_from_slice(&palette.to_le_bytes());
        for (i, v) in position.iter().enumerate() {
            b[8 + i * 4..12 + i * 4].copy_from_slice(&v.to_le_bytes());
        }
        b[0x20..0x24].copy_from_slice(&scale.to_le_bytes());
        b
    }

    fn named(name: &str, position: [f32; 3]) -> Object {
        object(&row(0, position, 0.0), &[TagId(7)], Some(name.to_owned())).unwrap()
    }

    /// The bipeds stand beside the editor's blocks, no block twice, and
    /// every block's rows fit the root read.
    #[test]
    fn the_object_blocks_hold_the_bipeds_and_no_sounds() {
        let all = blocks();
        let mut types: Vec<i16> = all.iter().map(|b| b.object_type).collect();
        assert!(types.contains(&0) && types.contains(&6), "bipeds and scenery: {types:?}");
        types.sort_unstable();
        let n = types.len();
        types.dedup();
        assert_eq!(types.len(), n, "an object type is read once");
        assert!(all.iter().all(|b| b.rows + 8 <= ROOT && b.palette + 8 <= ROOT && b.stride >= 0x24));
    }

    #[test]
    fn a_placement_reads_its_palette_place_and_scale() {
        let palette = [TagId(5), TagId(6)];
        let o = object(&row(1, [1.0, 2.0, 3.0], 0.0), &palette, None).unwrap();
        assert_eq!((o.definition, o.placement.position, o.placement.scale), (TagId(6), [1.0, 2.0, 3.0], 1.0));
        assert_eq!(object(&row(0, [0.0; 3], 0.5), &palette, None).unwrap().placement.scale, 0.5);
        assert_eq!(object(&row(2, [0.0; 3], 1.0), &palette, None), None, "past the palette");
        assert_eq!(object(&row(-1, [0.0; 3], 1.0), &palette, None), None, "no palette row");
        assert_eq!(object(&row(0, [f32::NAN, 0.0, 0.0], 1.0), &palette, None), None);
    }

    #[test]
    fn an_object_name_is_found_by_its_type_and_placement() {
        let entry = |name: &[u8], object_type: i16, placement: i16| {
            let mut b = vec![0u8; layout::OBJECT_NAME_STRIDE as usize];
            b[..name.len()].copy_from_slice(name);
            b[layout::OBJECT_NAME_TYPE..][..2].copy_from_slice(&object_type.to_le_bytes());
            b[layout::OBJECT_NAME_PLACEMENT..][..2].copy_from_slice(&placement.to_le_bytes());
            b
        };
        let n = names(&[entry(b"ring", 6, 2), entry(b"player", 0, 2), entry(b"", 6, 1)]);
        assert_eq!(n.len(), 2);
        assert_eq!(n[&(6, 2)], "ring");
        assert_eq!(n[&(0, 2)], "player");
    }

    #[test]
    fn a_scene_selects_the_first_object_of_each_name() {
        let rows = [named("a", [0.0; 3]), named("b", [1.0; 3]), named("a", [2.0; 3])];
        let want = |n: &[&str]| n.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(selected(&rows, &want(&["b", "", "a", "light"])), (vec![1, 0], want(&["light"])));
    }

    #[test]
    fn a_small_viewport_is_drawn_larger_and_averaged_down() {
        assert_eq!(drawn_size([640, 480]), [640, 480]);
        assert_eq!(drawn_size([110, 126]), [440, 504]);
        // Two clear pixels and two of red: half red, not dark red.
        let px = [[200, 0, 0, 255], [0, 0, 0, 0], [200, 0, 0, 255], [0, 0, 0, 0]].concat();
        assert_eq!(fitted(px.clone(), [2, 2], [1, 1]), [200, 0, 0, 127]);
        assert_eq!(fitted(px.clone(), [2, 2], [2, 2]), px);
    }

    /// The tag's lens is halved, as the draw does.
    #[test]
    fn a_model_scenes_lens_is_half_its_degrees() {
        assert!((model_lens(72.0).to_degrees() - 36.0).abs() < 1e-4);
        assert!((model_lens(0.0).to_degrees() - 0.5).abs() < 1e-4);
    }
}
