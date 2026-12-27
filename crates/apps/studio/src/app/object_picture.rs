//! Objects as the game draws them, for a pane beside a document
//! (docs/apps/studio/level-lights.md, "The light of an object's picture"):
//! the Model screen's and the Tag screen's model, the object a material is
//! on, and the hover card's. The game's object loader reads them from the
//! shown map with its unsaved edits laid over it, its object stage plans
//! every part, and the frame goes through the game's renderer and its post
//! chain into a picture of its own.
//!
//! ```text
//!  app::object_lights: a floor's texels ─> HostObjects::light_over
//!                                          (the map's own light rules)
//!  Stood: the object, its look, its pose ─> stage_sorted ─┐
//!  ShadowGround::flat, at its foot ──────> its shadow ────┴─> the picture
//! ```
//!
//! An edit reads the objects again, one read at a time. The picture stays as
//! it was until the new objects have all their pipelines.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use game_render::native_objects_glue::SEAMS;
use game_render::native_objects_glue::host::{FloorTexels, HostLight, HostObjects, HostPlacement, ShadowGround};
use level_frame::{LevelFrame, Look, SceneLayer, SharedScene};
use map::{FourCC, Map, TagId};
use native_render::debug_mode::{self, DebugMode};
use native_render::frame_graph::targets::{COLOUR_FORMAT, DEPTH_FORMAT};
use native_render::options::{AntiAliasing, Shadows, TextureFiltering};
use native_render::{HostedFrame, Lighting, RenderOptions, Renderer};
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::{self, Lamp, Matrix, ShapeLight};
use scenario_edit::render::lock;
use tags::object::Context;

use super::App;
use super::anim::BACKGROUND;
use super::art_reads::MapKey;
use super::model_view::{Posed, Shading, UNSAVED};
use super::pose_backdrop_gpu::{self as backdrop, Scene};
use super::pose_background::{Background, Kind, Sweep};
use super::pose_stage::stage_view;
use crate::viewport::Gpu;
use crate::viewport::level::Loading;

/// The scene keys of the objects, past any placement's of a level: another
/// for each time an object is dressed, since a shadow is kept by its
/// object's key and pose (`native_render::sun_tiles`).
const OBJECTS: u32 = 0x6d74_0000;
static DRESSED: AtomicU32 = AtomicU32::new(1);

/// The floor is this much of the way from the background to a pale grey.
const FLOOR: f32 = 0.35;
const PALE: f32 = 0.8;
/// How far the floor goes each way, in world units: past any object's
/// shadow.
const REACH: f32 = 200.0;

/// `light` on a shape that is not an object.
pub(crate) fn shape_light(light: &HostLight) -> ShapeLight {
    let lamp = |colour, from: [f32; 3]| Lamp { colour, toward: from.map(|v| -v) };
    let light = &light.light;
    ShapeLight {
        ambient: light.ambient,
        lamps: [lamp(light.primary, light.primary_direction), lamp(light.secondary, light.secondary_direction)],
    }
}

/// What a region of a model draws, by its name: a permutation, or nothing.
pub(crate) type Picks = Vec<(String, Option<String>)>;

/// One object of a picture, in the space of the picture.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stood {
    /// An object, or the model or the render model of one, which stands for
    /// the first object that has it.
    pub object: TagId,
    /// Its look; none is the one it was read in, the object's own first.
    pub picks: Option<Picks>,
    pub place: Matrix,
    /// Its pose, a matrix a node in its own space; none is at rest.
    pub nodes: Option<Vec<Matrix>>,
}

impl Stood {
    pub(crate) fn alone(object: TagId) -> Self {
        Self { object, picks: None, place: Matrix::IDENTITY, nodes: None }
    }
}

/// The word of tag `id` at `offset`.
fn word(ctx: &Context, at: Option<u32>, offset: u32) -> Option<u32> {
    let bytes = ctx.meta.slice(at?.checked_add(offset)?, 4).ok()?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// The first object of `map` whose model, or whose model's render model, is
/// `tag`: what lights and shadows a model the game never draws by itself.
fn wearer<R: std::io::Read + std::io::Seek>(map: &Map<R>, ctx: &Context, tag: TagId, group: FourCC) -> Option<TagId> {
    let of = |id: TagId| map.tags().iter().find(|t| t.id == id)?.location.map(|l| l.address);
    let mode = group == FourCC(*b"mode");
    let wears = |object: &&map::Tag| {
        let Some(model) = word(ctx, object.location.map(|l| l.address), 0x38) else { return false };
        if mode { model != u32::MAX && word(ctx, of(TagId(model)), 4) == Some(tag.0) } else { model == tag.0 }
    };
    map.tags().iter().filter(|t| tags::object::is_object_group(t.group)).find(wears).map(|t| t.id)
}

/// The objects as the game's object stage draws them, the one layer of
/// their frame.
struct Whole {
    /// Another for each read.
    number: u32,
    objects: HostObjects,
    /// The definition each object asked for is drawn as.
    drawn_as: HashMap<TagId, TagId>,
    /// The look each definition was last dressed in, and the key it has
    /// since.
    worn: HashMap<TagId, (Option<Picks>, u32)>,
    defaults: Option<frame_scene::Defaults>,
    device: wgpu::Device,
    /// What the next frame shows.
    stands: Vec<HostPlacement>,
    /// Where the materials' clock stands.
    seconds: f64,
    /// What came of the last frame: why it drew nothing, whether some of
    /// its pipelines still compile, and what of the objects it left out.
    error: Option<String>,
    warming: bool,
    left_out: Vec<String>,
}

impl Whole {
    /// The next frame shows `stood` over `floor`.
    fn stand(&mut self, stood: &[Stood], floor: &FloorTexels) -> Result<(), String> {
        self.stands.clear();
        for one in stood {
            // One that is not read yet comes with the next read.
            let Some(&definition) = self.drawn_as.get(&one.object) else { continue };
            let next = || OBJECTS | (DRESSED.fetch_add(1, Ordering::Relaxed) & 0xffff);
            let worn = self.worn.entry(definition).or_insert_with(|| (None, next()));
            if one.picks.is_some() && worn.0 != one.picks {
                let picks = one.picks.as_deref().unwrap_or_default();
                self.objects.dress(definition, |geometry| preview::picked_model(geometry, picks))?;
                *worn = (one.picks.clone(), next());
            }
            self.stands.push(HostPlacement {
                key: worn.1,
                definition,
                placement: one.place,
                light: Some(self.objects.light_over(definition, floor)),
                nodes: one.nodes.clone(),
                colours: self.objects.change_colours(definition),
            });
        }
        Ok(())
    }

    /// The box round `object` at rest in its own space.
    fn bounds(&self, object: TagId) -> Option<([f32; 3], [f32; 3])> {
        let definition = *self.drawn_as.get(&object)?;
        let (at, _) = self.objects.sphere_of(definition)?;
        let half = self.objects.half_extent_of(definition)?;
        Some((std::array::from_fn(|a| at[a] - half[a]), std::array::from_fn(|a| at[a] + half[a])))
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
        match self.objects.stage_sorted(scene, &self.stands, self.defaults, Some(self.seconds), target) {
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

/// What the load of `objects` takes of `app` on the UI thread, and the load.
/// The first of them has to be drawn; another that is not is named.
fn load(
    app: &App,
    objects: &[TagId],
    ctx: &gfx::GfxContext,
) -> Result<impl FnOnce() -> Result<Whole, String> + Send + 'static, String> {
    let palette = app.session.scene_palette.as_ref();
    if palette.is_none() {
        return Err("the game's own tables did not read, so its renderer cannot draw this".to_owned());
    }
    let map = app.shown_map()?;
    let palettes = scenario_edit::native_view::ScenePalette::stage_palettes(palette);
    let formats = app.session.stream_formats.clone();
    let defaults = app.session.object_defaults;
    let emblem = app.pose.host_emblem;
    let (device, queue) = (ctx.device.clone(), ctx.queue.clone());
    let objects = objects.to_vec();
    Ok(move || {
        let (mut map, files) = map.open_native()?;
        let tags = Context::read(&mut map).map_err(|e| e.to_string())?;
        let mut drawn_as = HashMap::new();
        for (n, &object) in objects.iter().enumerate() {
            let group = map.tag(object).map_err(|e| e.to_string())?.group;
            let own = match &group.0 {
                b"hlmt" | b"mode" => wearer(&map, &tags, object, group).ok_or_else(|| "no object of this map has this model".to_owned()),
                // A collection stands for its first entry.
                _ => scenario_edit::object_collision::resolve(&tags, object).map(|(definition, _)| definition),
            };
            match own {
                Ok(definition) => {
                    drawn_as.insert(object, definition);
                }
                Err(why) if n == 0 => return Err(why),
                Err(_) => {}
            }
        }
        let mut wanted: Vec<TagId> = drawn_as.values().copied().collect();
        wanted.sort_unstable_by_key(|tag| tag.0);
        wanted.dedup();
        let mut read = HostObjects::load_to_dress(map, files, palettes, formats, &wanted, &device, &queue, SEAMS)?;
        read.set_emblem(emblem);
        let first = objects.first().and_then(|o| drawn_as.get(o)).copied().ok_or("there is nothing to draw")?;
        if read.sphere_of(first).is_none_or(|(_, radius)| radius <= 0.0) {
            return Err(read.gaps().first().cloned().unwrap_or_else(|| "it has no model to draw".to_owned()));
        }
        Ok(Whole {
            number: DRESSED.fetch_add(1, Ordering::Relaxed),
            objects: read,
            drawn_as,
            worn: HashMap::new(),
            defaults,
            device,
            stands: Vec::new(),
            seconds: 0.0,
            error: None,
            warming: false,
            left_out: Vec::new(),
        })
    })
}

/// Where the objects asked for are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stands<'a> {
    Reading,
    /// They are drawn. `fresh` when that is with their newest edits.
    Ready {
        fresh: bool,
    },
    /// Why the game's renderer does not draw the first.
    Refused(&'a str),
}

/// How the picture is taken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shot {
    pub camera: Camera,
    pub size: [u32; 2],
    pub seconds: f64,
    /// By their base maps alone.
    pub flat: bool,
    /// Behind them, as the screen shows it.
    pub background: [f64; 3],
    /// How high the floor is they stand on; none is under the first.
    pub foot: Option<f32>,
}

/// What is behind the objects of `shot`, and the colour of its floor.
fn behind(shot: &Shot) -> (Background, Option<[f32; 3]>) {
    let wall = shot.background.map(|v| v as f32);
    if shot.flat {
        return (Background::colour(wall), None);
    }
    let floor = wall.map(|v| v + (PALE - v) * FLOOR);
    let sweep = Sweep { floor, wall, floor_shown: true, shadow: 0.0 };
    (Background { kind: Kind::Studio, sweep, ..Background::default() }, Some(floor))
}

/// Everything a picture is of: the read, the shot, the objects and the floor
/// their light is from.
#[derive(Clone, Debug, PartialEq)]
struct Shows {
    number: u32,
    shot: Shot,
    stood: Vec<Stood>,
    floor: FloorTexels,
}

struct Target {
    view: wgpu::TextureView,
    size: [u32; 2],
}

/// The objects read, and what they were read from.
struct Read {
    /// The count of the document's changes.
    rev: u64,
    objects: Vec<TagId>,
}

/// A picture of one object and what it carries, and the renderer that draws
/// it.
#[derive(Default)]
pub(crate) struct ObjectPicture {
    /// The first object: the picture of another starts empty.
    of: Option<(MapKey, TagId)>,
    load: Option<(Read, Loading<Whole>)>,
    whole: Option<(Read, Arc<Mutex<Whole>>)>,
    refused: Option<(Read, String)>,
    renderer: Option<Box<Renderer>>,
    frame: Option<HostedFrame>,
    tick: u32,
    target: Option<Target>,
    id: Option<ExternalTextureId>,
    /// What the picture shows; none before the object's first.
    shows: Option<Shows>,
    /// It was asked for the last time a screen drew.
    asked: bool,
}

impl ObjectPicture {
    /// The objects to draw are `objects` of the shown map as it is now, the
    /// first the one the picture is of.
    pub(crate) fn follow(&mut self, app: &mut App, objects: &[TagId], ctx: Option<&gfx::GfxContext>) -> Stands<'_> {
        self.asked = true;
        app.follow_object_lights();
        let Some(&first) = objects.first() else { return Stands::Refused("there is nothing to draw") };
        let of = (app.art_map(), first);
        if self.of.as_ref() != Some(&of) {
            self.of = Some(of);
            (self.load, self.whole, self.refused, self.shows) = (None, None, None, None);
        }
        let mut wanted = objects.to_vec();
        wanted[1..].sort_unstable_by_key(|tag| tag.0);
        wanted.dedup();
        let now = Read { rev: app.shown_tags().rev(), objects: wanted };
        let done = self.load.as_mut().and_then(|(_, loading)| loading.poll().cloned());
        if let Some(done) = done
            && let Some((read, _)) = self.load.take()
        {
            match done {
                Ok(whole) => (self.whole, self.refused) = (Some((read, whole)), None),
                Err(why) => (self.whole, self.refused) = (None, Some((read, why))),
            }
        }
        let same = |read: &Read| read.rev == now.rev && read.objects == now.objects;
        let read = self.whole.as_ref().map(|w| &w.0).or(self.refused.as_ref().map(|r| &r.0));
        let fresh = read.is_some_and(same);
        if self.load.is_none() && !fresh {
            let started = match ctx.ok_or_else(|| "there is no renderer".to_owned()).and_then(|ctx| load(app, &now.objects, ctx)) {
                Ok(load) if app.aside() => Loading::start(load),
                Ok(load) => Loading::Done(load().map(|w| Arc::new(Mutex::new(w)))),
                Err(why) => Loading::Done(Err(why)),
            };
            self.load = Some((now, started));
        }
        if self.load.is_some() {
            crate::perf::keep_drawing("object read");
        }
        match (&self.whole, &self.refused) {
            (Some(_), _) => Stands::Ready { fresh },
            (None, Some((_, why))) => Stands::Refused(why),
            (None, None) => Stands::Reading,
        }
    }

    /// The box of the object the picture is of at rest, once it is read.
    pub(crate) fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        lock(&self.whole.as_ref()?.1).bounds(self.of.as_ref()?.1)
    }

    /// What the last frame left out, each named.
    pub(crate) fn left_out(&self) -> Vec<String> {
        self.whole.as_ref().map(|(_, w)| lock(w).left_out.clone()).unwrap_or_default()
    }

    /// The model of `tag` in the look `picks` as `posed` has it, with what
    /// it carries. None too for what the map does not hold (a shape that is
    /// worked on, geometry not saved yet, a far copy in place of the near)
    /// and for a shading that is not the game's.
    pub(crate) fn model(
        &mut self,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        (tag, picks): (TagId, Picks),
        posed: &Posed,
        camera: Camera,
        size: [u32; 2],
    ) -> Option<TextureId> {
        let state = &app.model_view.state;
        self.asked = state.shading == Shading::Textured && !state.shape && state.far.is_none() && !posed.notes.iter().any(|n| n == UNSAVED);
        if !self.asked {
            return None;
        }
        let model = Stood { picks: Some(picks), nodes: Some(posed.nodes.clone()), ..Stood::alone(tag) };
        let things = posed.things.iter().map(|t| Stood { place: t.place, ..Stood::alone(t.piece.model.object) });
        let stood: Vec<Stood> = std::iter::once(model).chain(things).collect();
        let objects: Vec<TagId> = stood.iter().map(|s| s.object).collect();
        self.follow(app, &objects, gpu.ctx);
        let foot = Some(posed.bounds.0[2]);
        let shot = Shot { camera, size, seconds: 0.0, flat: !app.lit(), background: BACKGROUND, foot };
        self.draw(app, gpu, shot, &stood)
    }

    /// What a screen says under its picture: why it shows a plainer one in
    /// place of this, which [`Self::draw`] has not `drawn`, or what the
    /// picture leaves out.
    pub(crate) fn said(&self, drawn: bool) -> Option<String> {
        if !self.asked {
            return None;
        }
        let left = self.left_out();
        match (&self.refused, drawn) {
            (Some((_, why)), _) => Some(format!("Shown plainly: {why}")),
            (None, true) => (!left.is_empty()).then(|| format!("Not as in the game: {}", left.join(", "))),
            (None, false) => Some(left.first().map_or_else(
                || "Shown plainly while the game's picture is made".to_owned(),
                |why| format!("Shown plainly: {why}"),
            )),
        }
    }

    /// The size of the picture as it is.
    pub(crate) fn size(&self) -> Option<[u32; 2]> {
        self.target.as_ref().filter(|_| self.shows.is_some()).map(|t| t.size)
    }

    /// The picture, taken again when it is not of `stood` as `shot` has
    /// them. None before they have drawn once, or when the object stage
    /// refuses them, which the next [`Self::follow`] says.
    pub(crate) fn draw(&mut self, app: &App, gpu: &mut Gpu<'_>, shot: Shot, stood: &[Stood]) -> Option<TextureId> {
        let (Some((_, whole)), Some(ctx)) = (&self.whole, gpu.ctx) else { return None };
        let whole = Arc::clone(whole);
        let floor = app.object_light().floor;
        let number = lock(&whole).number;
        let same = |s: &Shows| s.number == number && s.shot == shot && s.floor == floor && s.stood == stood;
        if !self.shows.as_ref().is_some_and(same) {
            let (w, h) = (shot.size[0].max(1), shot.size[1].max(1));
            {
                let mut whole = lock(&whole);
                whole.seconds = shot.seconds;
                if let Err(why) = whole.stand(stood, &floor) {
                    whole.left_out = vec![why];
                    return None;
                }
                let foot = shot.foot.or_else(|| Some(whole.bounds(stood.first()?.object)?.0[2]));
                whole.objects.stand_on(ShadowGround::flat(foot.unwrap_or(0.0), REACH));
            }
            let (background, on_floor) = behind(&shot);
            let clear = on_floor.unwrap_or(background.clear());
            let look = Look {
                sky: [clear[0], clear[1], clear[2], 1.0],
                lighting: Lighting::Retail,
                debug: if shot.flat { DebugMode::Flat } else { DebugMode::default() },
                ..Look::noon()
            };
            let mut options =
                RenderOptions { anti_aliasing: AntiAliasing::Edge, texture_filtering: TextureFiltering::X16, ..look.options() };
            if shot.flat {
                options.shadows = Shadows::Off;
            }
            let renderer =
                self.renderer.get_or_insert_with(|| Box::new(Renderer::with_options(ctx.clone(), (w, h), options)));
            let view = stage_view(&shot.camera, [w, h]);
            let frame = LevelFrame {
                camera: level_frame::fit_aspect(view, w as f32 / h as f32),
                opaque: Vec::new(),
                after_lights: Vec::new(),
                scene: vec![Arc::clone(&whole) as SharedScene],
                look,
            };
            self.tick = self.tick.wrapping_add(1);
            self.frame = Some(drawn(&frame, renderer, (w, h), self.tick, options));
            let (error, warming) = {
                let whole = lock(&whole);
                (whole.error.clone(), whole.warming)
            };
            if let Some(why) = error {
                self.refused = self.whole.take().map(|(read, _)| (read, why));
                self.shows = None;
                return None;
            }
            if warming {
                // Half an object is no picture of it: the last one stays.
                crate::perf::keep_drawing("object pipelines");
            } else {
                let scene = Scene { view, bounds: None, key: [0.0, 0.0, 1.0], soles: [None, None], floor: on_floor };
                self.keep(gpu, &background, &scene, [w, h]);
                self.shows = Some(Shows { number, shot, stood: stood.to_vec(), floor });
            }
        }
        self.id.filter(|_| self.shows.is_some()).map(|id| id.texture_id())
    }

    /// Lays the frame over the background, whole: the game leaves data of
    /// its own in the colour's alpha.
    fn keep(&mut self, gpu: &mut Gpu<'_>, background: &Background, scene: &Scene, size: [u32; 2]) {
        let Some(frame) = &self.frame else { return };
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("object picture"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: COLOUR_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let kept = self.id.filter(|id| gpu.renderer.update_external_texture(*id, &view).is_ok());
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

/// `frame` drawn with `options`: [`LevelFrame::draw`] has only those of its
/// look, which smooth no edge and sample as retail does.
fn drawn(frame: &LevelFrame, renderer: &mut Renderer, size: (u32, u32), tick: u32, options: RenderOptions) -> HostedFrame {
    frame.look.put_in_force();
    let before = debug_mode::current();
    debug_mode::set(frame.look.debug);
    let out = renderer.draw_hosted(&mut frame.build(tick), size, options);
    debug_mode::set(before);
    out
}

#[cfg(test)]
mod tests {
    use game_render::native_objects_glue::host::LightRules;

    use super::*;

    fn shot(flat: bool) -> Shot {
        Shot { camera: Camera::default(), size: [64, 48], seconds: 0.0, flat, background: [0.1, 0.1, 0.12], foot: None }
    }

    /// A shape takes the very light an object does.
    #[test]
    fn a_shape_is_lit_as_an_object_is() {
        let light = LightRules::default().over(&App::new().object_light().floor, 1);
        let shape = shape_light(&light);
        assert_eq!(shape.ambient, light.light.ambient);
        assert_eq!(shape.lamps[0].colour, light.light.primary);
        assert!(shape.lamps[0].toward[2] > 0.5, "{shape:?} is lit from above");
    }

    /// An object stands on a floor paler than what is behind it, so that its
    /// shadow shows. By its colours alone it has neither.
    #[test]
    fn the_floor_is_paler_than_the_wall() {
        let (background, floor) = behind(&shot(false));
        let floor = floor.unwrap();
        assert_eq!(background.sweep.floor, floor);
        assert!((0..3).all(|c| floor[c] > background.sweep.wall[c] + 0.2), "{background:?}");
        let (background, floor) = behind(&shot(true));
        assert_eq!((background.kind, floor), (Kind::Colour, None));
    }

    #[test]
    fn an_object_with_no_map_is_refused_and_says_why() {
        let mut app = App::new();
        let mut picture = ObjectPicture::default();
        assert_eq!(picture.said(false), None, "nobody asked for it");
        let asked = [TagId(0xe000_0001)];
        // The answer is there the next time it is asked.
        assert_eq!(picture.follow(&mut app, &asked, None), Stands::Reading);
        assert_eq!(picture.said(false).as_deref(), Some("Shown plainly while the game's picture is made"));
        assert_eq!(picture.follow(&mut app, &asked, None), Stands::Refused("there is no renderer"));
        assert!(picture.bounds().is_none() && picture.left_out().is_empty());
        assert_eq!(picture.said(false).as_deref(), Some("Shown plainly: there is no renderer"));
        assert_eq!(picture.follow(&mut app, &[], None), Stands::Refused("there is nothing to draw"));
    }
}
