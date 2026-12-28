//! The browser's `app::object_picture`: a whole object as the game draws it,
//! for a pane beside a document (docs/apps/studio/design/material.md,
//! "Preview"). The page reads the disc in the frame that asks, again until
//! its bytes are here, so it has no workers' reads to share. The game's object
//! loader reads it from the shown map with its unsaved edits laid over it,
//! its object stage plans every part (the opaque ones, the lights' and the
//! sorted ones), and the frame goes through the game's renderer and its post
//! chain into a picture of its own. It stands at rest, or as an animation
//! has its bones ([`Stood::nodes`]), with the selected preview light.
//!
//! An edit reads the object again, one read at a time. The picture stays as
//! it was until the new object has all its pipelines, which the read builds:
//! the compile workers have the lowest priority there is, and a level that
//! loads leaves them next to nothing. The last few objects are kept, so one
//! that is gone back to is there at once.
//!
//! It draws the first object asked for alone, in its own look. A model in
//! another is drawn plainly ([`ObjectPicture::model`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use level_frame::{LevelFrame, Look, SceneLayer, SharedScene};
use level_objects::host::{HostObjects, HostPlacement, LeftOut, ObjectLight};
use map::TagId;
use native_render::debug_mode::DebugMode;
use native_render::frame_graph::targets::{COLOUR_FORMAT, DEPTH_FORMAT};
use native_render::{HostedFrame, RenderOptions, Renderer};
use scenario_edit::geometry::Camera;
use scenario_edit::render::lock;

use super::App;
use super::art_reads::{Again, MapKey};
use super::model_view::{Posed, Shading, framing};
use super::object_light::{DAYLIGHT, DEFAULT_BRIGHTNESS, LightKey, STUDIO, daylight, level_light, read_auto_brightness, studio_light};
use super::picture_lacks::Lack;
use super::pose_backdrop_gpu::{self as backdrop, Scene, stage_view};
use super::pose_background::{Background, Backdrop, Kind};
use crate::viewport::Gpu;

#[path = "../object_picture/stood.rs"]
mod stood;
pub(crate) use stood::{Floor, Shot, Stood};

/// No game runs beside the page to answer the stage's questions of one.
const SEAMS: level_objects::Seams = level_objects::Seams::ALONE;

/// The browser reads the level only when the preview asks to stand in it.
#[derive(Default)]
pub(crate) struct PreviewLevel {
    key: Option<(MapKey, wgpu::Device)>,
    load: Again<WorldBackdrop>,
    world: Option<Result<Arc<Mutex<WorldBackdrop>>, String>>,
}

pub(super) struct WorldBackdrop {
    pub(super) opaque: level_frame::Shared,
    pub(super) after: level_frame::Shared,
    spot: [f32; 3],
}

impl App {
    pub(super) fn preview_world(&mut self, ctx: &gfx::GfxContext) -> Option<Result<Arc<Mutex<WorldBackdrop>>, String>> {
        let key = (self.art_map(), ctx.device.clone());
        let mut state = std::mem::take(&mut self.preview_level);
        if state.key.as_ref() != Some(&key) {
            state = PreviewLevel { key: Some(key), ..PreviewLevel::default() };
        }
        let rev = self.session.world_rev();
        if let Some((_, got)) = state.load.poll(self, rev, state.world.is_none(), || {
            use scenario_edit::{BlockKind, native_view};
            let map = self.shown_map()?;
            let spot = self.session.scenario().and_then(|s| s.get(BlockKind::StartingLocations, 0, "position").ok())
                .and_then(|v| v.as_vec3()).unwrap_or(self.session.camera().target);
            let palette = self.session.scene_palette.clone();
            let device = ctx.device.clone();
            let queue = ctx.queue.clone();
            Ok(move || {
                let (mut map, mut files) = map.open_native()?;
                let (loads, issues) = native_view::read_all_with_palette(&mut map, &mut files, palette.as_ref());
                if loads.is_empty() {
                    return Err(issues.into_iter().next().map_or_else(|| "The level has no BSP".to_owned(), |(_, why)| why));
                }
                let worlds = loads.iter().map(|load| native_view::NativeWorld::new(&device, &queue, load, native_view::Lighting::Game)).collect();
                let (opaque, after) = level_picture::layers::world_layers(&Arc::new(Mutex::new(worlds)));
                Ok(WorldBackdrop { opaque, after, spot })
            })
        }) {
            state.world = Some(got);
        }
        let world = state.world.clone();
        self.preview_level = state;
        world
    }
}

/// The scene key of the object: the frame holds it alone.
const OBJECT: u32 = 0x6d74_0001;

/// How many objects are kept besides the one that shows. Each holds its
/// model and its pictures on the device.
const KEPT: usize = 3;

/// The object as the game's object stage draws it, the one layer of its
/// frame.
struct Whole {
    objects: HostObjects,
    definition: TagId,
    definitions: HashMap<TagId, TagId>,
    wearing: Option<stood::Worn>,
    draws: Vec<HostPlacement>,
    defaults: Option<frame_scene::Defaults>,
    device: wgpu::Device,
    light: ObjectLight,
    exposure: f32,
    /// Where the materials' clock stands.
    seconds: f64,
    /// What came of the last frame: why it drew nothing, whether some of
    /// its pipelines still compile, and what of the object it left out.
    error: Option<String>,
    warming: bool,
    left_out: Vec<LeftOut>,
}

impl Whole {
    fn placement(&self, key: u32, definition: TagId, at: &Stood) -> HostPlacement {
        HostPlacement {
            key,
            definition,
            placement: at.place,
            light: Some(self.light.into()),
            nodes: at.nodes.clone(),
            colours: self.objects.change_colours(definition),
        }
    }
}

impl SceneLayer for Whole {
    fn name(&self) -> &'static str {
        "object picture"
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
        let target = (self.device.clone(), COLOUR_FORMAT, DEPTH_FORMAT);
        match self.objects.stage_sorted(
            scene,
            &self.draws,
            self.defaults,
            Some(self.seconds),
            target,
        ) {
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

/// What the load of `object` takes of `app` on the UI thread, and the load.
fn load(
    app: &App,
    wanted: &[TagId],
    ctx: &gfx::GfxContext,
) -> Result<impl FnOnce() -> Result<Whole, String> + Send + 'static, String> {
    let palette = app.session.scene_palette.as_ref();
    if palette.is_none() {
        return Err(
            "the game's own tables did not read, so its renderer cannot draw this".to_owned(),
        );
    }
    let map = app.shown_map()?;
    let palettes = scenario_edit::native_view::ScenePalette::stage_palettes(palette);
    let formats = app.session.stream_formats.clone();
    let defaults = app.session.object_defaults;
    let light = studio_light(&Camera::default());
    let (device, queue) = (ctx.device.clone(), ctx.queue.clone());
    let wanted = wanted.to_vec();
    Ok(move || {
        let (mut map, mut files) = map.open_native()?;
        // A collection stands for its first entry.
        let tags = tags::object::Context::read(&mut map).map_err(|e| e.to_string())?;
        let resolve = |object| -> Result<TagId, String> {
            let tag = tags.catalog.get(object).ok_or("the object is missing")?;
            if matches!(&tag.group.0, b"mode" | b"hlmt") {
                Ok(object)
            } else {
                scenario_edit::object_collision::resolve(&tags, object).map(|(id, _)| id)
            }
        };
        let definition = resolve(wanted[0])?;
        let definitions: HashMap<_, _> = wanted.into_iter().filter_map(|object| resolve(object).ok().map(|id| (object, id))).collect();
        let mut wanted: Vec<_> = definitions.values().copied().collect();
        wanted.sort_unstable_by_key(|tag| tag.0);
        wanted.dedup();
        let exposure = read_auto_brightness(&mut map, &mut files, &tags, definition);
        let objects = HostObjects::load_to_dress(
            map,
            files,
            palettes,
            formats,
            &wanted,
            &device,
            &queue,
            SEAMS,
        )?;
        if let Some(gap) = objects.gaps().first() {
            return Err(gap.clone());
        }
        if objects
            .sphere_of(definition)
            .is_none_or(|(_, radius)| radius <= 0.0)
        {
            return Err("it has no model to draw".to_owned());
        }
        let whole = Whole {
            objects,
            definition,
            definitions,
            wearing: None,
            draws: Vec::new(),
            defaults,
            device,
            light,
            exposure,
            seconds: 0.0,
            error: None,
            warming: false,
            left_out: Vec::new(),
        };
        // One that does not build is said by the frame that wants it.
        let target = (whole.device.clone(), COLOUR_FORMAT, DEPTH_FORMAT);
        let _ = whole.objects.build_pipelines(
            &whole.placement(OBJECT, definition, &Stood::alone(definition)),
            defaults,
            Some(whole.seconds),
            target,
        );
        Ok(whole)
    })
}

/// Where the object asked for is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stands<'a> {
    Reading,
    /// It is drawn. `fresh` when that is with its newest edits.
    Ready {
        fresh: bool,
    },
    /// Why the game's renderer does not draw it.
    Refused(&'a str),
}

struct Target {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: [u32; 2],
}

/// The last few things that were let go, by what they are of.
struct Kept<K, V>(Vec<(K, V)>);

impl<K, V> Default for Kept<K, V> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<K: PartialEq, V> Kept<K, V> {
    /// Keeps `last`, and gives back the one of `key`.
    fn swap(&mut self, last: Option<(K, V)>, key: &K) -> Option<V> {
        self.0.extend(last);
        let back = self.0.iter().position(|(k, _)| k == key);
        let back = back.map(|at| self.0.remove(at).1);
        let over = self.0.len().saturating_sub(KEPT);
        self.0.drain(..over);
        back
    }
}

/// One object's picture, and the renderer that draws it.
#[derive(Default)]
pub(crate) struct ObjectPicture {
    of: Option<(MapKey, Vec<TagId>)>,
    load: Again<Whole>,
    /// The count of the document's changes each was read at.
    whole: Option<(u64, Arc<Mutex<Whole>>)>,
    refused: Option<(u64, String)>,
    /// The ones shown before it, of the same map, the last one last.
    kept: Kept<(MapKey, Vec<TagId>), (u64, Arc<Mutex<Whole>>)>,
    renderer: Option<Box<Renderer>>,
    level_renderer: Option<Box<Renderer>>,
    level_issue: Option<String>,
    frame: Option<HostedFrame>,
    tick: u32,
    target: Option<Target>,
    id: Option<ExternalTextureId>,
    /// What the picture shows; none before the object's first.
    shows: Option<Shows>,
    /// How long what moves in it takes to come round, in seconds.
    swing: Option<f64>,
    /// What it lacks, in words, and as its renderer tells it.
    lacks: Vec<String>,
    left_out: Vec<Lack>,
    /// What a character on the Rig screen stands in; none in the light of
    /// the level.
    set: Option<Set>,
}

type SetKey = ([[f32; 3]; 5], Background);
/// The read it is of, how it was taken, the pose and what it stands in.
type Shows = (u64, Shot, Vec<Stood>, Option<SetKey>, Option<LightKey>, native_render::Lighting);

/// The lamps the character on the Rig screen stands in, and what is behind
/// him.
#[derive(Clone, Copy)]
pub(crate) struct Set {
    pub light: ObjectLight,
    pub background: Background,
    pub scene: Scene,
}

impl Set {
    /// What a picture shows of it. The rest follows from the camera and the
    /// pose.
    fn key(&self) -> SetKey {
        let l = &self.light;
        ([l.ambient, l.primary, l.primary_direction, l.secondary, l.secondary_direction], self.background)
    }
}

impl ObjectPicture {
    /// The object to draw is the first of `objects` of the shown map as it
    /// is now.
    pub(crate) fn follow(&mut self, app: &mut App, objects: &[TagId], ctx: Option<&gfx::GfxContext>) -> Stands<'_> {
        let log = app;
        let app = &*log;
        if objects.is_empty() { return Stands::Refused("there is nothing to draw") }
        let of = (app.art_map(), objects.to_vec());
        if self.of.as_ref() != Some(&of) {
            // Tags of another map have other numbers.
            self.kept.0.retain(|((map, _), _)| *map == of.0);
            let last = self.of.take().zip(self.whole.take());
            let last = last.filter(|((map, _), _)| *map == of.0);
            let back = self.kept.swap(last, &of);
            self.of = Some(of);
            (self.whole, self.refused, self.shows) = (back, None, None);
            self.lacks.clear();
            self.left_out.clear();
            self.swing = None;
            self.load = Again::default();
        }
        let now = app.shown_tags().rev();
        let mut raw = None;
        // Twice, so the next is started in the frame the last comes in.
        for _ in 0..2 {
            let read = self
                .whole
                .as_ref()
                .map(|w| w.0)
                .or(self.refused.as_ref().map(|r| r.0));
            let wanted = read != Some(now) && app.tables_in();
            let done = self.load.poll(app, now, wanted, || {
                let ctx = ctx.ok_or_else(|| "there is no renderer".to_owned())?;
                load(app, objects, ctx)
            });
            match done {
                Some((rev, Ok(whole))) => (self.whole, self.refused) = (Some((rev, whole)), None),
                Some((rev, Err(why))) => {
                    raw = Some(why.clone());
                    (self.whole, self.refused) = (None, Some((rev, why)));
                }
                None => break,
            }
        }
        if let Some(why) = raw {
            log.log_mut().log_debug(format!("object picture: {why}"));
        }
        if self.load.busy() {
            crate::perf::keep_drawing("object read");
        }
        match (&self.whole, &self.refused) {
            (Some((rev, _)), _) => Stands::Ready { fresh: *rev == now },
            (None, Some((_, why))) => Stands::Refused(why),
            (None, None) => Stands::Reading,
        }
    }

    /// The object's box, once it is read.
    pub(crate) fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let whole = lock(&self.whole.as_ref()?.1);
        let (at, _) = whole.objects.sphere_of(whole.definition)?;
        let half = whole.objects.half_extent_of(whole.definition)?;
        Some((
            std::array::from_fn(|a| at[a] - half[a]),
            std::array::from_fn(|a| at[a] + half[a]),
        ))
    }

    /// What the picture lacks, in words.
    pub(crate) fn lacks(&self) -> &[String] {
        &self.lacks
    }

    /// The same, as its renderer tells it.
    pub(crate) fn lacked(&self) -> &[Lack] {
        &self.left_out
    }

    /// An object that was refused is read again.
    pub(crate) fn retry(&mut self) {
        self.refused = None;
    }

    /// The picture of a character on the Rig screen, in the lamps and before
    /// the background of `set`.
    pub(crate) fn draw_in(&mut self, app: &mut App, gpu: &mut Gpu<'_>, shot: Shot, stood: &[Stood], set: Set) -> Option<TextureId> {
        self.set = Some(set);
        self.draw(app, gpu, shot, stood)
    }

    /// How long what moves by itself in it takes to come round, the slowest
    /// of it, in seconds; none when nothing does, or it is not drawn yet.
    pub(crate) fn swing(&self) -> Option<f64> {
        self.swing.filter(|_| self.shows.is_some() && self.refused.is_none())
    }

    /// The size of the picture as it is.
    pub(crate) fn size(&self) -> Option<[u32; 2]> {
        self.target
            .as_ref()
            .filter(|_| self.shows.is_some())
            .map(|t| t.size)
    }

    /// The picture, taken again when it is not of `shot`. None before the
    /// object has drawn once, or when the object stage refuses it, which the
    /// next [`Self::follow`] says.
    pub(crate) fn draw(&mut self, app: &mut App, gpu: &mut Gpu<'_>, shot: Shot, stood: &[Stood]) -> Option<TextureId> {
        let metered = self.metered();
        if self.set.is_none() {
            app.preview_auto_brightness = metered;
        }
        let light = app.preview_light_key(shot.backdrop.unwrap_or(app.model_view.backdrop), shot.flat, metered);
        self.draw_lit(app, gpu, shot, stood, light)
    }

    pub(crate) fn draw_thumbnail(&mut self, app: &mut App, gpu: &mut Gpu<'_>, shot: Shot, stood: &[Stood]) -> Option<TextureId> {
        let shot = Shot { backdrop: Some(Backdrop::Plain), flat: false, ..shot };
        let light = LightKey::studio(self.metered());
        self.draw_lit(app, gpu, shot, stood, light)
    }

    fn metered(&self) -> f32 {
        self.whole.as_ref().map_or(DEFAULT_BRIGHTNESS, |(_, whole)| lock(whole).exposure)
    }

    fn draw_lit(&mut self, app: &mut App, gpu: &mut Gpu<'_>, shot: Shot, stood: &[Stood], light: LightKey) -> Option<TextureId> {
        let (Some((rev, whole)), Some(ctx)) = (&self.whole, gpu.ctx) else {
            return None;
        };
        let rev = *rev;
        self.swing = {
            let whole = lock(whole);
            whole.objects.swing(whole.definition)
        };
        if self.swing.is_some() && shot.seconds.is_none() && app.object_clock.runs() {
            crate::perf::keep_animating("a material moves");
        }
        // One in which nothing moves is the same at any time.
        let seconds = self.swing.map_or(0.0, |_| shot.seconds.unwrap_or_else(|| app.object_clock.now()));
        let mut shot = Shot { seconds: Some(seconds), ..shot };
        let bounds = shot.bounds(self.bounds());
        let set = self.set;
        self.level_issue = None;
        let level = if shot.backdrop == Some(Backdrop::Level) || set.is_some_and(|s| s.background.kind == Kind::Level) {
            match app.preview_world(ctx) {
                Some(Ok(level)) => Some(level),
                Some(Err(why)) => {
                    self.level_issue = Some(format!("Level backdrop unavailable: {why}"));
                    shot.backdrop = Some(Backdrop::Plain);
                    None
                }
                None => {
                    self.level_issue = Some("Loading the level backdrop".to_owned());
                    crate::perf::keep_drawing("preview level backdrop");
                    return self.id.filter(|_| self.shows.is_some()).map(|id| id.texture_id());
                }
            }
        } else { None };
        let stands = set.as_ref().map(Set::key);
        let light_key = set.is_none().then_some(light);
        let lighting = match app.pairing.engine.lighting_shown() {
            crate::play::engine::Lighting::Retail => native_render::Lighting::Retail,
            crate::play::engine::Lighting::Dynamic => native_render::Lighting::Dynamic,
        };
        if !self.shows.as_ref().is_some_and(|(of, taken, posed, was, key, lit)| (*of, *taken) == (rev, shot) && posed.as_slice() == stood && *was == stands && *key == light_key && *lit == lighting) {
            let (w, h) = (shot.size[0].max(1), shot.size[1].max(1));
            let (light, gain) = light_key.unwrap_or(LightKey::Flat).for_preview();
            {
                let mut whole = lock(whole);
                whole.light = set.map_or_else(|| light.resolve(&shot.camera), |set| set.light);
                whole.seconds = seconds;
                let wearing = stood.first().and_then(|one| one.wears.as_ref());
                if whole.wearing.as_ref() != wearing {
                    let definition = whole.definition;
                    if let Some(wear) = wearing {
                        if let Ok(dress) = whole.objects.dress(definition, |g| stood::dressed(g, wear)) {
                            whole.objects.wear(definition, &dress);
                        } else {
                            return None;
                        }
                    } else {
                        whole.objects.undress(definition);
                    }
                    whole.wearing = wearing.cloned();
                }
                whole.draws = stood.iter().enumerate().filter_map(|(i, at)| {
                    Some(whole.placement(OBJECT + i as u32, *whole.definitions.get(&at.object)?, at))
                }).collect();
            }
            let options = RenderOptions::default();
            let renderer = self.renderer.get_or_insert_with(|| {
                Box::new(Renderer::with_options(ctx.clone(), (w, h), options))
            });
            let background = shot.behind();
            let clear = set.map_or(background.clear(), |set| set.background.clear());
            let look = Look {
                sky: [clear[0], clear[1], clear[2], 1.0],
                lighting,
                // The renderer's own flat look is grey on an object.
                debug: DebugMode::default(),
                ..Look::noon()
            };
            let view = stage_view(&shot.camera, [w, h]);
            let scene = vec![Arc::clone(whole) as SharedScene];
            let frame = LevelFrame {
                camera: view,
                opaque: Vec::new(),
                after_lights: Vec::new(),
                scene,
                look: look.clone(),
            };
            self.tick = self.tick.wrapping_add(1);
            self.frame = Some(frame.draw(renderer, (w, h), self.tick));
            let (error, warming, lacks) = {
                let whole = lock(whole);
                let lacks: Vec<Lack> = whole.left_out.iter().cloned().map(Lack::from).collect();
                (whole.error.clone(), whole.warming, lacks)
            };
            if let Some(why) = error {
                (self.whole, self.refused, self.shows) = (None, Some((rev, why)), None);
                return None;
            }
            if warming {
                // Half an object is no picture of it: the last one stays.
                crate::perf::keep_drawing("object pipelines");
            } else {
                let plain = Scene { view, bounds, key: [0.0, 0.0, 1.0], soles: [None, None], floor: None };
                let (background, scene) = set.map_or_else(|| (background, plain), |set| (set.background, set.scene));
                let under = level.map(|level| {
                    let level = lock(&level);
                    let (centre, foot) = scene.bounds.map_or(([0.0; 3], 0.0), |b| (framing::middle(b), b.0[2]));
                    let anchor = [centre[0], centre[1], foot];
                    let camera = frame_types::RenderCamera {
                        position: std::array::from_fn(|i| view.position[i] + level.spot[i] - anchor[i]),
                        far: view.far.max(4000.0),
                        ..view
                    };
                    let r = self.level_renderer.get_or_insert_with(|| Box::new(Renderer::with_options(ctx.clone(), (w, h), options)));
                    let frame = LevelFrame { camera, opaque: vec![level.opaque.clone()], after_lights: vec![level.after.clone()], scene: Vec::new(), look };
                    (frame.draw(r, (w, h), self.tick), camera.far)
                });
                let behind = under.as_ref().map(|(frame, far)| backdrop::Behind::Level { colour: &frame.colour, depth: &frame.depth, far: *far });
                self.keep(gpu, &scene, &background, [w, h], behind, gain);
                self.shows = Some((rev, shot, stood.to_vec(), stands, light_key, lighting));
                let words = app.lack_words(&lacks);
                if self.lacks != words {
                    self.lacks = words;
                    for lack in &lacks {
                        app.log_mut().log_debug(format!("object picture: {}", lack.text));
                    }
                    self.left_out = lacks;
                }
            }
        }
        self.id
            .filter(|_| self.shows.is_some())
            .map(|id| id.texture_id())
    }

    /// Clean RGBA8 output. A loading level may still show the last picture.
    pub(crate) fn stage_texture(&self) -> Option<&wgpu::Texture> {
        self.shows.as_ref()?;
        self.level_issue.is_none().then_some(&self.target.as_ref()?.texture)
    }

    /// The picture as it last was.
    pub(crate) fn last(&self) -> Option<TextureId> {
        self.id.filter(|_| self.shows.is_some()).map(|id| id.texture_id())
    }

    /// The first of `stood` as `shot` has it, read again as its map is
    /// edited.
    pub(crate) fn stands(&mut self, app: &mut App, gpu: &mut Gpu<'_>, shot: Shot, stood: &[Stood]) -> Option<TextureId> {
        let objects: Vec<TagId> = stood.iter().map(|s| s.object).collect();
        self.follow(app, &objects, gpu.ctx);
        self.draw(app, gpu, shot, stood)
    }

    /// A model's selected permutations, fitted objects and pose.
    pub(crate) fn model(
        &mut self, app: &mut App, gpu: &mut Gpu<'_>, (object, picks): (TagId, stood::Picks), posed: &Posed,
        camera: Camera, size: [u32; 2],
    ) -> Option<TextureId> {
        if app.model_view.state.shading != Shading::Textured {
            return None;
        }
        let wears = stood::Worn { picks, far: app.model_view_far() };
        let main = Stood { wears: Some(wears), nodes: Some(posed.nodes.clone()), ..Stood::alone(object) };
        let fitted = posed.things.iter().map(|t| Stood { place: t.place, ..Stood::alone(t.piece.model.object) });
        let staged: Vec<_> = std::iter::once(main).chain(fitted).collect();
        let bounds = posed.visible_bounds();
        let shot = Shot {
            camera, size, seconds: None, flat: !app.lit(), background: super::anim::BACKGROUND,
            floor: Floor::Fitted(bounds), backdrop: Some(app.model_view.backdrop),
        };
        self.stands(app, gpu, shot, &staged)
    }

    /// And a part by itself.
    pub(crate) fn part(&mut self, _: &mut App, _: &mut Gpu<'_>, _: &Posed, _: Camera, _: [u32; 2]) -> Option<TextureId> {
        None
    }

    /// No picture by the game's renderer comes of [`Self::model`] and
    /// [`Self::part`].
    pub(crate) fn is_refused(&self) -> bool {
        self.refused.is_some()
    }

    pub(crate) fn said(&self, drawn: bool) -> Option<String> {
        self.level_issue.clone().or_else(|| self.refused.as_ref().map(|(_, why)| super::picture_lacks::plainly(why)))
            .or_else(|| (!drawn && self.load.busy()).then(|| "Shown plainly while the game's picture is made".to_owned()))
    }

    /// The page has no list of what is wrong to go to.
    pub(crate) fn left_out(&self, _: bool) -> &[String] {
        &[]
    }

    /// Lets go of the picture's texture.
    pub(crate) fn free(self, gpu: &mut Gpu<'_>) {
        if let Some(id) = self.id {
            let _ = gpu.renderer.unregister_external_texture(id);
        }
    }

    /// Lays the frame over the background, whole: the game leaves data of
    /// its own in the colour's alpha.
    fn keep(
        &mut self,
        gpu: &mut Gpu<'_>,
        scene: &Scene,
        background: &Background,
        size: [u32; 2],
        behind: Option<backdrop::Behind<'_>>,
        gain: f32,
    ) {
        let Some(frame) = &self.frame else { return };
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("object picture"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: COLOUR_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let kept = self
                .id
                .filter(|id| gpu.renderer.update_external_texture(*id, &view).is_ok());
            self.id = kept.or_else(|| gpu.renderer.register_external_texture(&view).ok());
            self.target = Some(Target { texture, view, size });
        }
        let Some(target) = &self.target else { return };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        backdrop::encode_object(
            gpu.device,
            &mut encoder,
            &frame.colour,
            &frame.depth,
            behind,
            &target.view,
            COLOUR_FORMAT,
            size,
            background,
            scene,
            gain,
        );
        gpu.queue.submit([encoder.finish()]);
    }
}

/// A light an object can stand in.
pub(crate) struct Light {
    pub name: String,
}

const LEVEL_SUN: &str = "Level sun";

/// The page uses the level's sun and sky for a Level backdrop.
impl App {
    /// What a picture lacks, in words. The log has it in full
    /// ([`ObjectPicture::draw`]).
    pub(crate) fn tell_lacks(&mut self, _: TagId, lacks: &[Lack]) -> Vec<String> {
        self.lack_words(lacks)
    }

    /// And why an object is refused ([`ObjectPicture::follow`]).
    pub(crate) fn log_refused(&mut self, _: &str) {}

    pub(crate) fn follow_object_lights(&mut self) {}

    pub(crate) fn object_light(&self) -> Light {
        Light { name: self.light_name(self.model_view.backdrop).to_owned() }
    }

    fn light_name(&self, backdrop: Backdrop) -> &str {
        self.preview_light.picked.as_deref().unwrap_or(match backdrop {
            Backdrop::Level => LEVEL_SUN,
            Backdrop::Grid | Backdrop::Plain => STUDIO,
        })
    }

    pub(crate) fn object_light_choices(&self) -> Vec<Light> {
        [STUDIO, DAYLIGHT, LEVEL_SUN].map(|name| Light { name: name.to_owned() }).into()
    }

    pub(crate) fn object_lights_wait(&self) -> Option<&str> {
        Some("The browser uses the sun for level lighting")
    }

    pub(crate) fn pick_object_light(&mut self, name: Option<&str>) -> Result<(), String> {
        self.preview_light.picked = name.map(|name| {
            [STUDIO, DAYLIGHT, LEVEL_SUN].into_iter().find(|l| l.eq_ignore_ascii_case(name))
                .map(str::to_owned).ok_or_else(|| format!("no light is called {name:?}"))
        }).transpose()?;
        Ok(())
    }

    pub(crate) fn step_object_light(&mut self, back: bool) {
        let choices = [STUDIO, DAYLIGHT, LEVEL_SUN];
        let now = self.light_name(self.model_view.backdrop);
        let at = choices.iter().position(|&l| l == now).unwrap_or(0);
        let to = (at + if back { choices.len() - 1 } else { 1 }) % choices.len();
        self.preview_light.picked = Some(choices[to].to_owned());
    }

    pub(crate) fn light_key(&self) -> LightKey {
        self.preview_light_key(self.model_view.backdrop, !self.lit(), DEFAULT_BRIGHTNESS)
    }

    fn preview_light_key(&self, backdrop: Backdrop, flat: bool, metered: f32) -> LightKey {
        if flat {
            return LightKey::Flat;
        }
        let brightness = self.preview_light.brightness.resolve(metered);
        match self.light_name(backdrop) {
            LEVEL_SUN => LightKey::direct(level_light(self), brightness),
            DAYLIGHT => LightKey::direct(daylight(), brightness),
            _ => LightKey::studio(brightness),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_lighting_follows_the_backdrop_and_ignores_brightness_with_the_light_off() {
        let mut app = App::new();
        assert_eq!(app.object_light().name, STUDIO);
        assert_eq!(app.light_name(Backdrop::Level), LEVEL_SUN);
        assert_eq!(app.light_name(Backdrop::Plain), STUDIO);
        assert_eq!(app.object_light_choices()[1].name, DAYLIGHT);
        app.pick_object_light(Some("daylight")).unwrap();
        assert_eq!(app.light_name(Backdrop::Level), DAYLIGHT);
        let previous = app.preview_light_key(Backdrop::Grid, false, 100.0);
        app.preview_light.brightness = crate::app::object_light::Brightness::Manual(200.0);
        assert_ne!(app.preview_light_key(Backdrop::Grid, false, 100.0), previous);
        assert_eq!(app.preview_light_key(Backdrop::Grid, true, 100.0), LightKey::Flat);
    }
}
