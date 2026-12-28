//! What every object picture has in common: the renderers that draw them, one
//! for each size, and the objects as they were read, once for all the
//! pictures that show them.
//!
//! ```text
//!  picture ─┐                          ┌─ a read: a map as it is, its objects
//!  picture ─┼─> Shared ── by its size, ┤   (geometry, textures, programs)
//!  picture ─┘             a renderer   └─ a read ...
//!     └── its own: what it shows, and the picture it keeps
//! ```
//!
//! A renderer's targets are of one size and are made again at another, so
//! pictures of a few sizes that run at once each find theirs as they left
//! them. Two of one size draw into the same, so a picture is laid into a
//! texture of its own before another is drawn.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};

use game_render::native_objects_glue::SEAMS;
use game_render::native_objects_glue::host::{Dress, HostObjects, HostPlacement, Lacks, LeftOut, ShadowGround};
use level_frame::{LevelFrame, Look, SceneLayer, SharedScene};
use map::{FourCC, Map, TagId};
use native_render::debug_mode::{self, DebugMode};
use native_render::frame_graph::targets::{COLOUR_FORMAT, DEPTH_FORMAT};
use native_render::options::{AntiAliasing, Shadows, TextureFiltering};
use native_render::{HostedFrame, Lighting, RenderOptions, Renderer};
use scenario_edit::GeometryChanges;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview;
use scenario_edit::render::lock;
use tags::object::Context;

use super::painted::Painted;
use super::{Floor, Shot, Stood, Worn};
use super::stood::dressed;
use crate::app::App;
use crate::app::art_reads::MapKey;
use crate::app::object_light::{DEFAULT_BRIGHTNESS, LightKey, read_auto_brightness, studio_light};
use crate::app::picture_lacks::{Lack, What};
use crate::app::pose_backdrop_gpu::{self as backdrop, Scene, stage_view};
use crate::app::pose_background::{Background, Kind, Sweep};
use crate::app::tag_browse::ShownMap;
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

/// How many of one definition in a picture have a key of their own.
const EACH: u32 = 16;

/// The least and the most of a box.
type Bounds = ([f32; 3], [f32; 3]);

/// A map, as it is when objects are read from it.
#[derive(Clone, PartialEq)]
pub(crate) enum Of {
    /// The one the screens show, by its count of changes, the images its
    /// bitmaps gained ([`App::grown_now`]) and the unsaved shapes of its
    /// models.
    Shown { map: MapKey, rev: u64, grown: u64, shapes: Option<Arc<GeometryChanges>> },
    /// One of the caller's own, by a number no other has.
    Own(u64),
}

impl Of {
    pub fn shapes(&self) -> Option<&Arc<GeometryChanges>> {
        match self {
            Self::Shown { shapes, .. } => shapes.as_ref(),
            Self::Own(_) => None,
        }
    }
}

/// Objects read, or being read.
pub(super) struct Read {
    pub of: Of,
    pub objects: Vec<TagId>,
    got: Mutex<Loading<Whole>>,
}

impl Read {
    fn new(of: Of, objects: Vec<TagId>, got: Loading<Whole>) -> Arc<Self> {
        Arc::new(Self { of, objects, got: Mutex::new(got) })
    }

    /// Whether it is of the map as it is in `of` and has all `objects`.
    pub fn holds(&self, of: &Of, objects: &[TagId]) -> bool {
        self.of == *of && objects.iter().all(|object| self.objects.contains(object))
    }

    /// What was read, or why nothing was; none while it is read.
    pub fn got(&self) -> Option<Result<Arc<Mutex<Whole>>, String>> {
        lock(&self.got).poll().cloned()
    }
}

/// How many sizes of picture have a renderer: the document's, a pane's
/// beside it, the card over a tag and one more.
const SIZES: usize = 4;

/// Things made for a size of picture, the last used last.
struct BySize<T> {
    most: usize,
    kept: Vec<([u32; 2], T)>,
}

impl<T> BySize<T> {
    fn new(most: usize) -> Self {
        Self { most, kept: Vec::new() }
    }

    /// The one for `size`. One more is made while there is room; after that
    /// the one that was not used for longest goes over to `size`, which costs
    /// it its targets and not its pipelines.
    fn of(&mut self, size: [u32; 2], make: impl FnOnce() -> T) -> &mut T {
        let one = match self.kept.iter().position(|(of, _)| *of == size) {
            Some(at) => self.kept.remove(at).1,
            None if self.kept.len() < self.most => make(),
            None => self.kept.remove(0).1,
        };
        self.kept.push((size, one));
        &mut self.kept.last_mut().expect("one was just put in").1
    }
}

/// The renderers and the reads the pictures of one device share. The App
/// keeps them, and a capture is a window of its own over the App: at a
/// window on another device all of it is let go, since nothing made on one
/// device can be used with another ([`Self::on`]). A picture, its texture
/// and the read it shows ([`Whole`], its looks with it) are the window's.
pub(crate) struct Shared {
    /// What all of it was made on; none before the first.
    device: Option<wgpu::Device>,
    renderers: BySize<Box<Renderer>>,
    level_renderer: Option<Box<Renderer>>,
    /// Counts the frames of all the pictures.
    tick: u32,
    /// Those a picture still holds.
    reads: Vec<Weak<Read>>,
}

impl Default for Shared {
    fn default() -> Self {
        Self::of_sizes(SIZES)
    }
}

/// A frame of a picture, in the targets of its size until another of that
/// size is drawn.
pub(super) struct Taken {
    gain: f32,
    frame: HostedFrame,
    pub size: [u32; 2],
    background: Background,
    scene: Scene,
    level: Option<(HostedFrame, f32)>,
    /// Some of its pipelines still compile, so it does not show all.
    pub warming: bool,
    /// What of the objects it lacks, each named.
    pub left_out: Vec<Lack>,
}

/// Why there is no frame.
pub(super) enum Missed {
    /// This look cannot be drawn. Another can.
    Look(String),
    /// The object stage refuses the objects.
    Stage(String),
}

impl Missed {
    pub fn why(self) -> String {
        match self {
            Self::Look(why) | Self::Stage(why) => why,
        }
    }
}

impl Shared {
    /// For pictures of `sizes` sizes at once.
    pub(super) fn of_sizes(sizes: usize) -> Self {
        Self { device: None, renderers: BySize::new(sizes.max(1)), level_renderer: None, tick: 0, reads: Vec::new() }
    }

    /// The pictures from here on are on `device`.
    fn on(&mut self, device: &wgpu::Device) {
        if self.device.as_ref() != Some(device) {
            self.renderers.kept.clear();
            self.level_renderer = None;
            self.reads.clear();
            self.device = Some(device.clone());
        }
    }

    /// How many frames were drawn.
    #[cfg(test)]
    pub(super) fn frames(&self) -> u32 {
        self.tick
    }

    /// The read of `objects` of the map as it is in `of`, when a picture
    /// has it.
    pub(super) fn read_of(&mut self, of: &Of, objects: &[TagId]) -> Option<Arc<Read>> {
        self.reads.retain(|read| read.strong_count() > 0);
        self.reads.iter().filter_map(Weak::upgrade).find(|read| read.holds(of, objects))
    }

    fn keep(&mut self, read: Arc<Read>) -> Arc<Read> {
        self.reads.push(Arc::downgrade(&read));
        read
    }

    /// `stood` of `whole` as `shot` has them, in its `light`.
    pub(super) fn take(
        &mut self,
        ctx: &gfx::GfxContext,
        whole: &Arc<Mutex<Whole>>,
        stood: &[Stood],
        shot: &Shot,
        light: LightKey,
        level: Option<&Arc<Mutex<crate::app::pose_level::PoseLevel>>>,
        lighting: Lighting,
    ) -> Result<Taken, Missed> {
        self.on(&ctx.device);
        let (w, h) = (shot.size[0].max(1), shot.size[1].max(1));
        let (light, gain) = light.for_preview();
        let (mut left_out, bounds) = {
            let mut whole = lock(whole);
            whole.seconds = shot.seconds.unwrap_or(0.0);
            let missing = whole.stand(stood, light, &shot.camera).map_err(Missed::Look)?;
            let bounds = shot.bounds(stood.first().and_then(|one| whole.bounds(one.object)));
            let foot = bounds.map(|b| b.0[2]);
            whole.objects.ground = None;
            if let Some(z) = foot.filter(|_| shot.backdrop.is_none()) {
                whole.objects.stand_on(ShadowGround::flat(z, REACH));
            }
            (missing, bounds)
        };
        let (background, on_floor) = behind(shot);
        let clear = on_floor.unwrap_or(background.clear());
        let look = Look {
            sky: [clear[0], clear[1], clear[2], 1.0],
            lighting,
            // The renderer's own flat look is grey on an object.
            debug: DebugMode::default(),
            ..Look::noon()
        };
        let mut options =
            RenderOptions { anti_aliasing: AntiAliasing::Edge, texture_filtering: TextureFiltering::X16, ..look.options() };
        if shot.flat {
            options.shadows = Shadows::Off;
        }
        let renderer = self.renderers.of([w, h], || Box::new(Renderer::with_options(ctx.clone(), (w, h), options)));
        let view = stage_view(&shot.camera, [w, h]);
        let frame = LevelFrame {
            camera: level_frame::fit_aspect(view, w as f32 / h as f32),
            opaque: Vec::new(),
            after_lights: Vec::new(),
            scene: vec![Arc::clone(whole) as SharedScene],
            look: look.clone(),
        };
        self.tick = self.tick.wrapping_add(1);
        let frame = drawn(&frame, renderer, (w, h), self.tick, options);
        let whole = lock(whole);
        if let Some(why) = &whole.error {
            return Err(Missed::Stage(why.clone()));
        }
        left_out.extend(whole.left_out.iter().cloned().map(Lack::from));
        left_out.extend(whole.painted.left_out());
        let level = level.map(|level| {
            let renderer = self.level_renderer.get_or_insert_with(|| Box::new(Renderer::with_options(ctx.clone(), (w, h), options)));
            lock(level).preview_frame(renderer, view, [w, h], self.tick, look, bounds)
        });
        let scene = Scene { view, bounds, key: [0.0, 0.0, 1.0], soles: [None, None], floor: on_floor };
        Ok(Taken { frame, size: [w, h], background, scene, level, gain, warming: whole.warming, left_out })
    }
}

impl Taken {
    /// Lays the frame over its background into `view`, whole: the game
    /// leaves data of its own in the colour's alpha.
    pub fn encode(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
        let Self { frame, size, background, scene, level, gain, .. } = self;
        let behind = level.as_ref().map(|(level, far)| backdrop::Behind::Level { colour: &level.colour, depth: &level.depth, far: *far });
        backdrop::encode_object(device, encoder, &frame.colour, &frame.depth, behind, view, COLOUR_FORMAT, *size, background, scene, *gain);
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The map the screens show, as it is now.
    pub(super) fn shown_objects(&mut self) -> Of {
        self.sync_textures();
        Of::Shown { map: self.art_map(), rev: self.shown_tags().rev(), grown: self.grown_now(), shapes: self.unsaved_shapes() }
    }

    /// The read of `objects` of the shown map as it is in `of`: the one a
    /// picture has, else a new one.
    pub(super) fn read_objects(&mut self, of: Of, objects: Vec<TagId>, ctx: Option<&gfx::GfxContext>) -> Arc<Read> {
        let refused = |of, objects, why: String| Read::new(of, objects, Loading::Done(Err(why)));
        let Some(ctx) = ctx else { return refused(of, objects, "there is no renderer".to_owned()) };
        self.object_pictures.shared.on(&ctx.device);
        if let Some(read) = self.object_pictures.shared.read_of(&of, &objects) {
            return read;
        }
        let map = self.grown_shown_map().map(|map| map.with_shapes(of.shapes().cloned()));
        let got = match map.and_then(|map| load(self, map, &objects, ctx)) {
            Ok(load) if self.aside() => Loading::start(load),
            Ok(load) => Loading::Done(load().map(|whole| Arc::new(Mutex::new(whole)))),
            Err(why) => return refused(of, objects, why),
        };
        self.object_pictures.shared.keep(Read::new(of, objects, got))
    }

    /// The same, read here and now for `shared`.
    pub(super) fn read_objects_now(
        &self,
        of: Of,
        map: ShownMap,
        objects: Vec<TagId>,
        ctx: &gfx::GfxContext,
    ) -> Result<Arc<Read>, String> {
        let whole = load(self, map, &objects, ctx)?()?;
        Ok(Read::new(of, objects, Loading::Done(Ok(Arc::new(Mutex::new(whole))))))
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

/// How many looks of one definition are kept. The Model screen's picture,
/// the Preview pane, the card over a tag and some of the small pictures of
/// a model's versions can each show another.
const LOOKS: usize = 8;

/// A look a definition was dressed in.
struct Dressed<D> {
    /// None is its own.
    wears: Option<Worn>,
    /// Its scene key: what its shadow is kept by.
    key: u32,
    /// What it draws; none for its own.
    dress: Option<D>,
}

/// The looks one definition was dressed in last, the one it has on last.
struct Looks<D = Dress>(Vec<Dressed<D>>);

impl<D> Default for Looks<D> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<D> Looks<D> {
    fn on(&self) -> Option<&Dressed<D>> {
        self.0.last()
    }

    /// Puts `wears` on: as it was made when it is kept, else as `make`
    /// makes it, in the room of the one not worn for longest.
    fn put_on(&mut self, wears: &Option<Worn>, make: impl FnOnce(&Worn) -> Result<D, String>) -> Result<&Dressed<D>, String> {
        let one = match self.0.iter().position(|look| look.wears == *wears) {
            Some(at) => self.0.remove(at),
            None => {
                let dress = wears.as_ref().map(make).transpose()?;
                if self.0.len() == LOOKS {
                    self.0.remove(0);
                }
                let key = OBJECTS | (DRESSED.fetch_add(1, Ordering::Relaxed).wrapping_mul(EACH) & 0xffff);
                Dressed { wears: wears.clone(), key, dress }
            }
        };
        self.0.push(one);
        Ok(self.0.last().expect("one was just put in"))
    }
}

/// The objects as the game's object stage draws them, the one layer of
/// their frame.
pub(super) struct Whole {
    /// Another for each read.
    pub number: u32,
    pub(super) objects: HostObjects,
    /// What its textures hold of the level's paint.
    pub(super) painted: Painted,
    /// The definition each object asked for is drawn as, or why it is not.
    drawn_as: HashMap<TagId, Result<TagId, String>>,
    exposure: HashMap<TagId, f32>,
    /// The box round each definition at rest in its own look.
    bounds: HashMap<TagId, Bounds>,
    /// The looks each definition was dressed in last.
    looks: HashMap<TagId, Looks>,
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
    left_out: Vec<LeftOut>,
}

impl Whole {
    pub(super) fn auto_brightness(&self, object: TagId) -> f32 {
        self.drawn_as.get(&object).and_then(|tag| tag.as_ref().ok())
            .and_then(|tag| self.exposure.get(tag)).copied().unwrap_or(DEFAULT_BRIGHTNESS)
    }

    /// The next frame shows `stood` in `light`. The objects of one definition wear one look in a
    /// picture. Gives why each that is left out is.
    fn stand(&mut self, stood: &[Stood], light: LightKey, camera: &Camera) -> Result<Vec<Lack>, String> {
        self.stands.clear();
        let mut missing = Vec::new();
        for one in stood {
            let definition = match self.drawn_as.get(&one.object) {
                Some(Ok(definition)) => *definition,
                Some(Err(why)) => {
                    missing.push(Lack::new(What::Objects(Lacks::Object), why.as_str()));
                    continue;
                }
                // One that is not read yet comes with the next read.
                None => continue,
            };
            let looks = self.looks.entry(definition).or_default();
            let before = self.stands.iter().filter(|s| s.definition == definition).count() as u32;
            if looks.on().is_none_or(|on| on.wears != one.wears) {
                match &one.wears {
                    // One that says no look of its own takes the first's.
                    None if before > 0 => {}
                    Some(_) if before > 0 => return Err("two of one object are in different looks".to_owned()),
                    wears => {
                        let objects = &mut self.objects;
                        let made = looks.put_on(wears, |wears| objects.dress(definition, |geometry| dressed(geometry, wears)))?;
                        match &made.dress {
                            Some(dress) => objects.wear(definition, dress),
                            None => objects.undress(definition),
                        }
                    }
                }
            }
            let key = looks.on().expect("one was just put on").key;
            self.stands.push(HostPlacement {
                key: key + before.min(EACH - 1),
                definition,
                placement: one.place,
                light: Some(light.resolve(camera, |floor| self.objects.light_over(definition, floor))),
                nodes: one.nodes.clone(),
                colours: self.objects.change_colours(definition),
            });
        }
        Ok(missing)
    }

    /// How long what moves by itself in the materials of `stood` takes to
    /// come round, the slowest of them, in seconds.
    pub fn swing(&self, stood: &[Stood]) -> Option<f64> {
        let swings = stood.iter().filter_map(|one| self.objects.swing(*self.drawn_as.get(&one.object)?.as_ref().ok()?));
        swings.reduce(f64::max)
    }

    /// The box round `object` at rest in its own space and its own look.
    pub fn bounds(&self, object: TagId) -> Option<Bounds> {
        self.bounds.get(self.drawn_as.get(&object)?.as_ref().ok()?).copied()
    }

    /// Whether `object` is drawn, or why it is not.
    pub fn draws(&self, object: TagId) -> Result<(), String> {
        let definition = self.drawn_as.get(&object).ok_or("there is nothing to draw")?.as_ref().map_err(Clone::clone)?;
        if self.bounds.contains_key(definition) {
            return Ok(());
        }
        Err(self.objects.gaps().first().cloned().unwrap_or_else(|| "it has no model to draw".to_owned()))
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

/// Why nothing is drawn as in the game with the executable not read.
pub(super) const NO_TABLES: &str = "the game's own tables did not read, so its renderer cannot draw this";

/// What the load of `objects` of `map` takes of `app` on the UI thread, and
/// the load.
fn load(
    app: &App,
    map: ShownMap,
    objects: &[TagId],
    ctx: &gfx::GfxContext,
) -> Result<impl FnOnce() -> Result<Whole, String> + Send + 'static, String> {
    let palette = app.session.scene_palette.as_ref();
    if palette.is_none() {
        return Err(NO_TABLES.to_owned());
    }
    let palettes = scenario_edit::native_view::ScenePalette::stage_palettes(palette);
    let formats = app.session.stream_formats.clone();
    let defaults = app.session.object_defaults;
    let emblem = app.pose.host_emblem;
    let light = studio_light(&Camera::default());
    let (device, queue) = (ctx.device.clone(), ctx.queue.clone());
    let objects = objects.to_vec();
    Ok(move || {
        let (mut map, mut files) = map.open_native()?;
        let tags = Context::read(&mut map).map_err(|e| e.to_string())?;
        let drawn_as = |object: TagId| {
            let group = map.tag(object).map_err(|e| e.to_string())?.group;
            match &group.0 {
                // One that no object has is drawn by itself.
                b"hlmt" | b"mode" => Ok(wearer(&map, &tags, object, group).unwrap_or(object)),
                // A collection stands for its first entry.
                _ => scenario_edit::object_collision::resolve(&tags, object).map(|(definition, _)| definition),
            }
        };
        let drawn_as: HashMap<TagId, Result<TagId, String>> = objects.iter().map(|&object| (object, drawn_as(object))).collect();
        let mut wanted: Vec<TagId> = drawn_as.values().flatten().copied().collect();
        wanted.sort_unstable_by_key(|tag| tag.0);
        wanted.dedup();
        let exposure = wanted.iter().map(|&tag| (tag, read_auto_brightness(&mut map, &mut files, &tags, tag))).collect();
        let mut read = HostObjects::load_to_dress(map, files, palettes, formats, &wanted, &device, &queue, SEAMS)?;
        read.set_emblem(emblem);
        let round = |&definition: &TagId| {
            let (at, _) = read.sphere_of(definition).filter(|(_, radius)| *radius > 0.0)?;
            let half = read.half_extent_of(definition)?;
            Some((definition, (std::array::from_fn(|a| at[a] - half[a]), std::array::from_fn(|a| at[a] + half[a]))))
        };
        let bounds = wanted.iter().filter_map(round).collect();
        for &definition in &wanted {
            let at_rest = HostPlacement {
                key: OBJECTS,
                definition,
                placement: preview::Matrix::IDENTITY,
                light: Some(light.into()),
                nodes: None,
                colours: read.change_colours(definition),
            };
            // One that does not build is said by the frame that wants it.
            let _ = read.build_pipelines(&at_rest, defaults, Some(0.0), (device.clone(), COLOUR_FORMAT, DEPTH_FORMAT));
        }
        Ok(Whole {
            number: DRESSED.fetch_add(1, Ordering::Relaxed),
            objects: read,
            painted: Painted::default(),
            drawn_as,
            exposure,
            bounds,
            looks: HashMap::new(),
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

/// What is behind the objects of `shot`, and the colour of its floor.
fn behind(shot: &Shot) -> (Background, Option<[f32; 3]>) {
    if shot.backdrop.is_some() {
        return (shot.behind(), None);
    }
    let wall = shot.background.map(|v| v as f32);
    if shot.flat || shot.floor == Floor::None {
        return (Background::colour(wall), None);
    }
    let floor = wall.map(|v| v + (PALE - v) * FLOOR);
    let sweep = Sweep { floor, wall, floor_shown: true, shadow: 0.0 };
    (Background { kind: Kind::Studio, sweep, ..Background::default() }, Some(floor))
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
    use scenario_edit::geometry::Camera;

    use super::*;

    fn shot(flat: bool, floor: Floor) -> Shot {
        Shot { camera: Camera::default(), size: [64, 48], seconds: None, flat, background: [0.1, 0.1, 0.12], floor, backdrop: None }
    }

    /// An object stands on a floor paler than what is behind it, so that its
    /// shadow shows. By its colours alone, or in a hand, it has neither.
    #[test]
    fn the_floor_is_paler_than_the_wall() {
        let (background, floor) = behind(&shot(false, Floor::Under));
        let floor = floor.unwrap();
        assert_eq!(background.sweep.floor, floor);
        assert!((0..3).all(|c| floor[c] > background.sweep.wall[c] + 0.2), "{background:?}");
        for bare in [shot(true, Floor::Under), shot(false, Floor::None)] {
            let (background, floor) = behind(&bare);
            assert_eq!((background.kind, floor), (Kind::Colour, None));
        }
    }


    /// Pictures of two sizes that both run each keep their own, and one that
    /// is dragged from size to size takes neither a new one each time nor
    /// that of a picture that runs beside it.
    #[test]
    fn a_picture_that_runs_keeps_the_targets_of_its_size() {
        let mut made = 0;
        let mut sizes = BySize::new(3);
        let mut of = |size| {
            *sizes.of(size, || {
                made += 1;
                made
            })
        };
        let (big, small) = ([900, 700], [300, 200]);
        for _ in 0..5 {
            assert_eq!((of(big), of(small)), (1, 2));
        }
        for width in 400..420 {
            assert_eq!(of([width, 700]), 3, "the dragged one's goes from size to size");
            assert_eq!((of(big), of(small)), (1, 2));
        }
        assert_eq!(made, 3);
    }

    /// What was made on one device is not used with another, and a window
    /// and what is drawn beside it are never taken for one device.
    #[test]
    fn what_the_pictures_share_is_of_one_device() {
        let window = pollster::block_on(gfx::GfxContext::new(gfx::GfxContext::shared_instance(), None));
        let (Ok(window), Ok(beside)) = (window, gfx::GfxContext::headless()) else { return };
        assert_ne!(window.device, beside.device);
        let mut shared = Shared::default();
        shared.on(&window.device);
        let read = shared.keep(Read::new(Of::Own(1), vec![TagId(1)], Loading::Done(Err("not read".to_owned()))));
        let options = Look::noon().options();
        shared.renderers.of([64, 48], || Box::new(Renderer::with_options(window.clone(), (64, 48), options)));
        shared.on(&window.device);
        assert!(shared.read_of(&read.of, &read.objects).is_some());
        assert_eq!(shared.renderers.kept.len(), 1, "it is kept on its own device");
        shared.on(&beside.device);
        assert!(shared.read_of(&read.of, &read.objects).is_none());
        assert!(shared.renderers.kept.is_empty());
    }

    /// Pictures of one object in different looks that run at once make each
    /// look once, and its shadow is kept by the same key. Past the looks
    /// kept, the one not worn for longest is made again.
    #[test]
    fn a_look_is_made_once_while_it_is_shown() {
        let look = |name: &str| Some(Worn { picks: vec![("hull".to_owned(), Some(name.to_owned()))], far: None });
        let mut made = Vec::new();
        let mut looks = Looks::default();
        let mut wear = |looks: &mut Looks<String>, wears: Option<Worn>| {
            let on = looks.put_on(&wears, |wears| {
                let name = wears.picks[0].1.clone().unwrap();
                made.push(name.clone());
                Ok(name)
            });
            let on = on.unwrap();
            (on.key, on.dress.clone())
        };
        let first = [look("red"), None, look("blue")].map(|wears| wear(&mut looks, wears));
        assert_eq!(first.each_ref().map(|(_, dress)| dress.as_deref()), [Some("red"), None, Some("blue")]);
        assert!(first[0].0 != first[1].0 && first[1].0 != first[2].0);
        for _ in 0..3 {
            let again = [look("red"), None, look("blue")].map(|wears| wear(&mut looks, wears));
            assert_eq!(again, first);
        }
        for n in 0..LOOKS {
            wear(&mut looks, look(&format!("look {n}")));
        }
        assert_eq!(looks.0.len(), LOOKS);
        let red = wear(&mut looks, look("red"));
        assert_ne!(red.0, first[0].0);
        assert_eq!(made.iter().filter(|name| *name == "red").count(), 2);
        assert_eq!(made.len(), LOOKS + 3);
    }

    /// A look that cannot be made leaves the one that is on.
    #[test]
    fn a_look_that_is_not_made_is_not_put_on() {
        let mut looks = Looks::<()>::default();
        looks.put_on(&None, |_| Ok(())).unwrap();
        let wears = Some(Worn::default());
        assert!(looks.put_on(&wears, |_| Err("no such region".to_owned())).is_err());
        assert!(looks.on().is_some_and(|on| on.wears.is_none()));
    }

    /// Pictures of the same objects of the same map share one read while
    /// one of them has it, and one that asks for more has its own.
    #[test]
    fn pictures_of_the_same_objects_share_what_was_read() {
        let read = |of: u64, objects: &[u32]| {
            let objects = objects.iter().map(|&id| TagId(id)).collect();
            Read::new(Of::Own(of), objects, Loading::Done(Err("not read".to_owned())))
        };
        let mut shared = Shared::default();
        let held = shared.keep(read(1, &[7, 8]));
        for asked in [&[TagId(7), TagId(8)][..], &[TagId(8)]] {
            assert!(shared.read_of(&Of::Own(1), asked).is_some_and(|found| Arc::ptr_eq(&found, &held)));
        }
        assert!(shared.read_of(&Of::Own(1), &[TagId(9)]).is_none());
        assert!(shared.read_of(&Of::Own(2), &[TagId(7)]).is_none(), "another map");
        drop(held);
        assert!(shared.read_of(&Of::Own(1), &[TagId(8)]).is_none(), "nobody has it");
    }
}
