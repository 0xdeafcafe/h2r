//! The browser's `app::object_picture`: a whole object as the game draws it,
//! for a pane beside a document (docs/apps/studio/design/material.md,
//! "Preview"). The page reads the disc in the frame that asks, again until
//! its bytes are here, so it has no workers' reads to share. The game's object
//! loader reads it from the shown map with its unsaved edits laid over it,
//! its object stage plans every part (the opaque ones, the lights' and the
//! sorted ones), and the frame goes through the game's renderer and its post
//! chain into a picture of its own. It stands at rest, or as an animation
//! has its bones ([`Stood::nodes`]), in its own colours, in the light of the
//! level's sun and sky ([`level_light`]).
//!
//! An edit reads the object again, one read at a time. The picture stays as
//! it was until the new object has all its pipelines, which the read builds:
//! the compile workers have the lowest priority there is, and a level that
//! loads leaves them next to nothing. The last few objects are kept, so one
//! that is gone back to is there at once.
//!
//! It draws the first object asked for alone, in its own look. A model in
//! another is drawn plainly ([`ObjectPicture::model`]).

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
use scenario_edit::native_view::preview::Matrix;
use scenario_edit::render::lock;

use super::App;
use super::art_reads::{Again, MapKey};
use super::model_view::Posed;
use super::object_light::{by_its_colours, level_light};
use super::picture_lacks::Lack;
use super::pose_backdrop_gpu::{self as backdrop, Scene, stage_view};
use super::pose_background::Background;
use crate::viewport::Gpu;

#[path = "../object_picture/stood.rs"]
mod stood;
pub(crate) use stood::{Floor, Shot, Stood};

/// No game runs beside the page to answer the stage's questions of one.
const SEAMS: level_objects::Seams = level_objects::Seams::ALONE;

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
    defaults: Option<frame_scene::Defaults>,
    device: wgpu::Device,
    light: ObjectLight,
    /// Its pose, a matrix a node; none is at rest.
    nodes: Option<Vec<Matrix>>,
    /// Where the materials' clock stands.
    seconds: f64,
    /// What came of the last frame: why it drew nothing, whether some of
    /// its pipelines still compile, and what of the object it left out.
    error: Option<String>,
    warming: bool,
    left_out: Vec<LeftOut>,
}

impl Whole {
    fn placement(&self) -> HostPlacement {
        HostPlacement {
            key: OBJECT,
            definition: self.definition,
            placement: frame_scene::NodeMatrix::IDENTITY,
            light: Some(self.light.into()),
            nodes: self.nodes.clone(),
            colours: self.objects.change_colours(self.definition),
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
        let placement = self.placement();
        let target = (self.device.clone(), COLOUR_FORMAT, DEPTH_FORMAT);
        match self.objects.stage_sorted(
            scene,
            &[placement],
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
    object: TagId,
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
    let light = level_light(app);
    let (device, queue) = (ctx.device.clone(), ctx.queue.clone());
    Ok(move || {
        let (mut map, files) = map.open_native()?;
        // A collection stands for its first entry.
        let tags = tags::object::Context::read(&mut map).map_err(|e| e.to_string())?;
        let (definition, _) = scenario_edit::object_collision::resolve(&tags, object)?;
        let objects = HostObjects::load(
            map,
            files,
            palettes,
            formats,
            &[definition],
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
            defaults,
            device,
            light,
            nodes: None,
            seconds: 0.0,
            error: None,
            warming: false,
            left_out: Vec::new(),
        };
        // One that does not build is said by the frame that wants it.
        let target = (whole.device.clone(), COLOUR_FORMAT, DEPTH_FORMAT);
        let _ = whole.objects.build_pipelines(
            &whole.placement(),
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
    of: Option<(MapKey, TagId)>,
    load: Again<Whole>,
    /// The count of the document's changes each was read at.
    whole: Option<(u64, Arc<Mutex<Whole>>)>,
    refused: Option<(u64, String)>,
    /// The ones shown before it, of the same map, the last one last.
    kept: Kept<(MapKey, TagId), (u64, Arc<Mutex<Whole>>)>,
    renderer: Option<Box<Renderer>>,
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
type Shows = (u64, Shot, Option<Vec<Matrix>>, Option<SetKey>);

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
        let Some(&object) = objects.first() else { return Stands::Refused("there is nothing to draw") };
        let of = (app.art_map(), object);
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
                load(app, object, ctx)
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
    pub(crate) fn left_out(&self) -> &[Lack] {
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
        let (Some((rev, whole)), Some(ctx)) = (&self.whole, gpu.ctx) else {
            return None;
        };
        let rev = *rev;
        self.swing = {
            let whole = lock(whole);
            whole.objects.swing(whole.definition)
        };
        if self.swing.is_some() && shot.seconds.is_none() && app.object_clock.runs() {
            crate::perf::keep_drawing("a material moves");
        }
        // One in which nothing moves is the same at any time.
        let seconds = self.swing.map_or(0.0, |_| shot.seconds.unwrap_or_else(|| app.object_clock.now()));
        let shot = Shot { seconds: Some(seconds), ..shot };
        let nodes = stood.first().and_then(|one| one.nodes.as_ref());
        let set = self.set;
        let stands = set.as_ref().map(Set::key);
        if !self.shows.as_ref().is_some_and(|(of, taken, posed, was)| (*of, *taken) == (rev, shot) && posed.as_ref() == nodes && *was == stands) {
            let (w, h) = (shot.size[0].max(1), shot.size[1].max(1));
            {
                let mut whole = lock(whole);
                whole.light = match set {
                    Some(set) => set.light,
                    None if shot.flat => by_its_colours(),
                    None => level_light(app),
                };
                whole.seconds = seconds;
                whole.nodes = nodes.cloned();
            }
            let options = RenderOptions::default();
            let renderer = self.renderer.get_or_insert_with(|| {
                Box::new(Renderer::with_options(ctx.clone(), (w, h), options))
            });
            let clear = shot.background.map(|v| v as f32);
            let look = Look {
                sky: [clear[0], clear[1], clear[2], 1.0],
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
                look,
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
                let plain = Scene { view, bounds: None, key: [0.0, 0.0, 1.0], soles: [None, None], floor: None };
                let (background, scene) = set.map_or_else(|| (Background::colour(clear), plain), |set| (set.background, set.scene));
                self.keep(gpu, &scene, &background, [w, h]);
                self.shows = Some((rev, shot, nodes.cloned(), stands));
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

    /// The page draws a model's look and its pose plainly.
    pub(crate) fn model(
        &mut self, _: &mut App, _: &mut Gpu<'_>, _: (TagId, Vec<(String, Option<String>)>), _: &Posed, _: Camera, _: [u32; 2],
    ) -> Option<TextureId> {
        None
    }

    /// And a part by itself.
    pub(crate) fn part(&mut self, _: &mut App, _: &mut Gpu<'_>, _: &Posed, _: Camera, _: [u32; 2]) -> Option<TextureId> {
        None
    }

    /// No picture by the game's renderer comes of [`Self::model`] and
    /// [`Self::part`].
    pub(crate) fn is_refused(&self) -> bool {
        true
    }

    /// Nothing is said of a plain picture, as every one is.
    pub(crate) fn said(&self, _: bool) -> Option<String> {
        None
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
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let kept = self
                .id
                .filter(|id| gpu.renderer.update_external_texture(*id, &view).is_ok());
            self.id = kept.or_else(|| gpu.renderer.register_external_texture(&view).ok());
            self.target = Some(Target { view, size });
        }
        let Some(target) = &self.target else { return };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        backdrop::encode(
            gpu.device,
            &mut encoder,
            &frame.colour,
            &frame.depth,
            None,
            &target.view,
            COLOUR_FORMAT,
            size,
            background,
            scene,
        );
        gpu.queue.submit([encoder.finish()]);
    }
}

/// A light an object can stand in.
pub(crate) struct Light {
    pub name: String,
}

/// The page reads no floor of the level, so the sun and the sky are the one
/// light there is ([`super::object_light`]).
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
        Light { name: "Daylight".to_owned() }
    }

    pub(crate) fn object_light_choices(&self) -> Vec<Light> {
        vec![self.object_light()]
    }

    pub(crate) fn object_lights_wait(&self) -> Option<&str> {
        Some("the browser reads no floor of the level")
    }

    pub(crate) fn pick_object_light(&mut self, _: Option<&str>) -> Result<(), String> {
        Err("the browser has one light".to_owned())
    }

    pub(crate) fn step_object_light(&mut self, _: bool) {}
}
