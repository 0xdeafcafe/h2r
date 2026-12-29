//! The open level: the parts [`read`](crate::read) has sent so far, drawn
//! by [`level_picture`] as Studio's World viewport draws them
//! (docs/apps/studio/level-view.md, "The order of the pictures").
//!
//! ```text
//!  Sketch ─────────────────────> backstage: one frame ─────────> on show
//!  World, its programs compiled ─> backstage: until none waits ─> on show
//!  Objects, Facts, Camera, Collision, Sky, Lit, Decals, Plants, Water,
//!  Imported
//!                              ─> in the picture they come to, and the next
//!
//!  look, placements, pose, size ─> LevelPicture ─> Frame (own texture, alpha 1)
//! ```
//!
//! The thread that draws the level on show makes no renderer, meets no new
//! world and lets go of none: [`backstage`] does.

mod backstage;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock, Mutex, mpsc};
use std::time::{Duration, Instant};

use backstage::{Backstage, Easel, Word};

use agent_proto::picture::PictureCamera;
use level_frame::SharedScene;
use level_mist::LevelMists;
use level_picture::layers::NO_COLLISION_GAP;
use level_picture::{
    GAPS, LevelLook, LevelPicture, NO_DECALS_GAP, NO_DECORATORS_GAP, NO_OBJECTS_GAP, NO_SKY_GAP, NO_WATER_GAP,
};
use native_render::HostedFrame;
use scenario_edit::collision_view::LevelCollision;
use scenario_edit::geometry::{Camera, Marker};
use scenario_edit::native_view::Lighting;
use scenario_edit::render::{AtmosphereUniforms, SharedWorlds, Viewport, lock};

use crate::bodies::Bodies;
use crate::decals::Decals;
use crate::desk::{Drawing, Progress};
use crate::fog::Fog;
use crate::ground::Ground;
use crate::imported::{Imported, Over};
use crate::picture::Frame;
use crate::plants::Plants;
use crate::read::{self, Facts, Kept, Objects, Step, Steps};
use crate::scene::{self, Lit, Part, Sky};
use crate::state::{Image, Pose, Shared, Wanted};
use crate::water::Water;
use crate::weather::{InTheAir, Weather};
use crate::wire::{Eye, State};

/// The clip planes of a pose's picture, the ones Studio unprojects a pick
/// with (`studio::play::camera`).
pub const NEAR: f32 = 0.05;
pub const FAR: f32 = 4000.0;

/// Mist drifts from here, whichever level is on show.
static DRIFTS_SINCE: LazyLock<Instant> = LazyLock::new(Instant::now);

/// The height sheet, which is the client's and no part of the read.
type SharedGround = Arc<Mutex<Ground>>;

/// What a run of the simulation has in the level, the client's too.
type SharedBodies = Arc<Mutex<Bodies>>;

/// What there is of a level to draw. A copy shares every part.
#[derive(Clone, Default)]
struct Loaded {
    worlds: Option<SharedWorlds>,
    /// `worlds` are the game's own, not a sketch of them.
    whole: bool,
    objects: Option<Objects>,
    facts: Option<Arc<Facts>>,
    /// The view the level opens on.
    camera: Option<Camera>,
    collision: Option<Arc<LevelCollision>>,
    sky: Option<Part<Sky>>,
    lit: Option<Part<Lit>>,
    decals: Option<Part<Decals>>,
    plants: Option<Part<Plants>>,
    water: Option<Part<Water>>,
    /// The structure of a level made from another game's, which the worlds
    /// leave out.
    imported: Option<Part<Imported>>,
    /// The worlds leave to `water` what it draws.
    parted: bool,
    /// The sets of `level.plants` in the last frame that waited for nothing.
    laid: Vec<String>,
    /// The last frame wore a sky of the map's own ([`Wanted::dressing`]).
    own_sky: bool,
    /// The last frame wore an air of the map's own in the place of the
    /// level's fog ([`Wanted::air`]).
    own_air: bool,
    /// The map's mists as the renderer has them ([`Wanted::mist`]).
    mists: LevelMists,
    /// The weather of what it wears under Retail: the original's sheets.
    weather: Arc<Mutex<Weather>>,
    /// And under Evolve, whose is ours.
    in_the_air: Arc<Mutex<InTheAir>>,
    /// The screen fog, which comes with the game's own worlds.
    fog: Option<Part<Fog>>,
    /// What the read could not bring.
    gaps: Vec<String>,
    /// The images drawn into the worlds' textures, and how many took each.
    painted: HashMap<u32, (Arc<Image>, usize)>,
    /// The placements the objects were last given, and those of them whose
    /// models were not read.
    placed: Option<Arc<Vec<Marker>>>,
    unread: Vec<u32>,
    /// The client knows what of `painted` and `placed` is not drawn, and
    /// what of `laid` is.
    told: bool,
}

impl Loaded {
    fn put(&mut self, worlds: SharedWorlds, whole: bool) {
        self.worlds = Some(worlds);
        self.whole = whole;
        self.painted.clear();
        self.parted = false;
        self.told = false;
    }

    /// Its own copy for a thread that draws it beside `shown`: what is on
    /// show already needs no first frame, and is not drawn by two at once.
    fn beside(&self, shown: &Loaded) -> Loaded {
        fn part<T>(own: &Option<Part<T>>, shown: &Option<Part<T>>) -> Option<Part<T>> {
            let same = matches!((own, shown), (Some(Ok(own)), Some(Ok(shown))) if Arc::ptr_eq(own, shown));
            own.clone().filter(|_| !same)
        }
        let same = |shown: &Objects| self.objects.as_ref().is_some_and(|own| Arc::ptr_eq(&own.uploaded, &shown.uploaded));
        Loaded {
            objects: self.objects.clone().filter(|_| !shown.objects.as_ref().is_some_and(same)),
            sky: part(&self.sky, &shown.sky),
            lit: part(&self.lit, &shown.lit),
            decals: part(&self.decals, &shown.decals),
            plants: part(&self.plants, &shown.plants),
            water: part(&self.water, &shown.water),
            imported: part(&self.imported, &shown.imported),
            fog: part(&self.fog, &shown.fog),
            weather: Arc::default(),
            ..self.clone()
        }
    }

    /// Takes over what `from` did to the parts both have.
    fn carry(&mut self, from: &Loaded) {
        fn same<T>(a: &Option<Part<T>>, b: &Option<Part<T>>) -> bool {
            match (a, b) {
                (Some(Ok(a)), Some(Ok(b))) => Arc::ptr_eq(a, b),
                (None | Some(Err(_)), None | Some(Err(_))) => true,
                _ => false,
            }
        }
        let worlds = match (&self.worlds, &from.worlds) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if worlds {
            self.painted.clone_from(&from.painted);
            // The water of a copy that had none is still the worlds' own.
            self.parted = from.parted;
        }
        let objects = match (&self.objects, &from.objects) {
            (Some(a), Some(b)) => Arc::ptr_eq(&a.uploaded, &b.uploaded),
            _ => false,
        };
        let placed = objects && same(&self.lit, &from.lit);
        self.placed = from.placed.clone().filter(|_| placed);
        self.unread.clone_from(&from.unread);
        self.mists = from.mists.clone();
        self.told = false;
    }

    /// Takes in what may come after the world. Any other step is given back.
    fn layer(&mut self, step: Step) -> Result<(), Step> {
        match step {
            Step::Camera(camera) => self.camera = Some(camera),
            Step::Collision(collision) => self.collision = Some(collision),
            Step::Sky(sky) => self.sky = Some(sky),
            Step::Lit(lit) => {
                self.lit = Some(lit);
                self.placed = None;
            }
            Step::Decals(decals) => self.decals = Some(decals),
            Step::Plants(plants) => self.plants = Some(plants),
            Step::Water(water) => {
                self.water = Some(water);
                self.parted = false;
            }
            Step::Imported(imported) => self.imported = Some(imported),
            step => return Err(step),
        }
        Ok(())
    }

    /// What the picture lacks, each with its cause.
    fn gaps(&self) -> Vec<String> {
        let mut gaps = self.gaps.clone();
        gaps.extend(self.facts.iter().flat_map(|facts| facts.gaps.clone()));
        if self
            .collision
            .as_ref()
            .is_some_and(|c| c.surfaces.is_empty())
        {
            gaps.push(NO_COLLISION_GAP.to_owned());
        }
        match &self.sky {
            // What the map wears stands in for it.
            _ if self.own_sky => {}
            Some(sky) => gaps.extend(scene::gaps(sky, "sky model", Sky::gaps)),
            None => gaps.push(NO_SKY_GAP.to_owned()),
        }
        match &self.lit {
            Some(lit) => gaps.extend(scene::gaps(lit, "objects", Lit::gaps)),
            None => gaps.push(NO_OBJECTS_GAP.to_owned()),
        }
        match &self.decals {
            Some(decals) => gaps.extend(scene::gaps(decals, "decals", Decals::gaps)),
            None => gaps.push(NO_DECALS_GAP.to_owned()),
        }
        match &self.plants {
            Some(plants) => gaps.extend(scene::gaps(plants, "decorators", Plants::gaps)),
            None => gaps.push(NO_DECORATORS_GAP.to_owned()),
        }
        match &self.water {
            Some(water) => gaps.extend(scene::gaps(water, "water", Water::gaps)),
            None => gaps.push(NO_WATER_GAP.to_owned()),
        }
        if let Some(imported) = &self.imported {
            gaps.extend(scene::gaps(imported, "imported world", Imported::gaps));
        }
        if let Some(fog) = &self.fog {
            gaps.extend(scene::gaps(fog, "screen fog", Fog::gaps));
        }
        gaps.extend(lock(&self.weather).gaps());
        gaps.extend(lock(&self.in_the_air).gaps());
        gaps.extend(GAPS.iter().map(|gap| (*gap).to_owned()));
        gaps
    }

    /// The lit objects, when `look` draws them: the debug views' objects are
    /// the model pass's.
    fn lit_in(&self, look: &LevelLook) -> Option<&Arc<Mutex<Lit>>> {
        let lit = self.lit.as_ref()?.as_ref().ok()?;
        (look.objects && look.view == Lighting::Game).then_some(lit)
    }

    /// The sky model, when `look` draws it. A sky the map wears stands in for
    /// it in the game's light.
    fn sky_in(&self, look: &LevelLook) -> Option<&Arc<Mutex<Sky>>> {
        let sky = self.sky.as_ref()?.as_ref().ok()?;
        let worn = self.own_sky && look.view == Lighting::Game;
        (look.sky && !worn).then_some(sky)
    }

    /// The structure of an imported level, when `look` draws the world: the
    /// debug views of it too. A sketch shows it by its shapes.
    fn imported_in(&self, look: &LevelLook) -> Option<&Arc<Mutex<Imported>>> {
        let imported = self.imported.as_ref()?.as_ref().ok()?;
        let drawn = self.whole && look.world && look.view.draws_world();
        (drawn && !lock(imported).is_empty()).then_some(imported)
    }

    /// The world's own decals, when `look` draws them: a debug view has none.
    fn decals_in(&self, look: &LevelLook) -> Option<&Arc<Mutex<Decals>>> {
        let decals = self.decals.as_ref()?.as_ref().ok()?;
        (look.world && look.view == Lighting::Game).then_some(decals)
    }

    /// The decorators, when `look` draws them: a debug view has none.
    fn plants_in(&self, look: &LevelLook) -> Option<&Arc<Mutex<Plants>>> {
        let plants = self.plants.as_ref()?.as_ref().ok()?;
        (look.world && look.view == Lighting::Game).then_some(plants)
    }

    /// The level's own water, when `look` draws it: a debug view has none.
    fn water_in(&self, look: &LevelLook) -> Option<&Arc<Mutex<Water>>> {
        let water = self.water.as_ref()?.as_ref().ok()?;
        (look.world && look.view == Lighting::Game).then_some(water)
    }

    /// Lays the water in the styles and with the shores `wanted` has, and has the worlds leave it
    /// to its layer.
    fn lay_water(&mut self, wanted: &Wanted) {
        if let Some(Ok(imported)) = &self.imported {
            self.told &= !lock(imported).choose(&wanted.water);
        }
        let (Some(Ok(water)), Some(worlds)) = (&self.water, &self.worlds) else {
            return;
        };
        let mut water = lock(water);
        water.lay(&wanted.water, wanted.ground.as_ref(), wanted.rock.as_ref());
        if !self.parted {
            water.take_from(&mut lock(worlds));
            self.parted = true;
        }
        // Before the frame is made: a style chosen for the open sea takes the
        // foam along it, and the original brings it back.
        water.part_sea(&mut lock(worlds));
    }

    /// Notes which sets of `level.plants` the last frame drew in `look`. One
    /// that left some out for a program says nothing yet.
    fn note_laid(&mut self, look: &LevelLook) {
        let laid = match self.plants_in(look).map(|plants| lock(plants)) {
            Some(plants) if plants.is_compiling() => return,
            Some(plants) => plants.drawn(),
            None => Vec::new(),
        };
        self.told &= laid == self.laid;
        self.laid = laid;
    }

    /// The screen fog, when `look` draws it and the map wears no air that
    /// stands in for it: a debug view has none.
    fn fog_in(&self, look: &LevelLook) -> Option<&Arc<Mutex<Fog>>> {
        let fog = self.fog.as_ref()?.as_ref().ok()?;
        (look.fog && !self.own_air && look.view == Lighting::Game).then_some(fog)
    }

    /// The layers of the frame's scene in `look`, over the level's `ground`
    /// and with a run's `bodies`, and whether the lit objects are among them
    /// with nothing of them missing.
    fn layers(&self, look: &LevelLook, ground: &SharedGround, bodies: &SharedBodies) -> (Vec<SharedScene>, bool) {
        let mut layers: Vec<SharedScene> = Vec::new();
        let mut whole = false;
        // Part of the world: every view that draws the world draws it.
        if look.world && look.view.draws_world() && !lock(ground).is_empty() {
            layers.push(Arc::clone(ground) as SharedScene);
        }
        if let Some(imported) = self.imported_in(look) {
            layers.push(Arc::clone(imported) as SharedScene);
        }
        // On the world, and under what stands in it.
        if let Some(decals) = self.decals_in(look) {
            layers.push(Arc::clone(decals) as SharedScene);
        }
        if let Some(plants) = self.plants_in(look) {
            layers.push(Arc::clone(plants) as SharedScene);
        }
        if let Some(lit) = self.lit_in(look) {
            whole = lock(lit).is_whole();
            layers.push(Arc::clone(lit) as SharedScene);
            if lock(bodies).any() {
                layers.push(Arc::clone(bodies) as SharedScene);
            }
        }
        if let Some(sky) = self.sky_in(look) {
            layers.push(Arc::clone(sky) as SharedScene);
        }
        // Seen through to all of that, and under the fog.
        if let Some(imported) = self.imported_in(look).filter(|_| look.view == Lighting::Game) {
            layers.push(Arc::new(Mutex::new(Over(Arc::clone(imported)))));
        }
        if let Some(water) = self.water_in(look) {
            layers.push(Arc::clone(water) as SharedScene);
        }
        // Over the sky, as the game draws it.
        if let Some(fog) = self.fog_in(look) {
            layers.push(Arc::clone(fog) as SharedScene);
        }
        if look.fog && look.view.draws_world() && lock(&self.weather).moves() {
            layers.push(Arc::clone(&self.weather) as SharedScene);
        }
        (layers, whole)
    }

    /// How many of the layers left something out of the last frame for a
    /// program still compiling, or a shore still measured: they draw it in a
    /// later one.
    fn compiling(&self, look: &LevelLook) -> usize {
        let lit = self.lit_in(look).is_some_and(|l| lock(l).is_compiling());
        let sky = self.sky_in(look).is_some_and(|s| lock(s).is_compiling());
        let plants = self.plants_in(look).is_some_and(|p| lock(p).is_compiling());
        let water = self.water_in(look).is_some_and(|w| lock(w).is_measuring());
        usize::from(lit) + usize::from(sky) + usize::from(plants) + usize::from(water)
    }

    /// Draws each new image into the textures of the worlds made from its
    /// bitmap. A sketch's textures are its own.
    fn paint(&mut self, queue: &wgpu::Queue, images: &BTreeMap<u32, Arc<Image>>) {
        let Some(worlds) = self.worlds.as_ref().filter(|_| self.whole) else {
            return;
        };
        let held = self.painted.len();
        self.painted.retain(|tag, _| images.contains_key(tag));
        self.told &= held == self.painted.len();
        for (&tag, image) in images {
            if self
                .painted
                .get(&tag)
                .is_some_and(|(drawn, _)| Arc::ptr_eq(drawn, image))
            {
                continue;
            }
            let written: usize = lock(worlds)
                .iter()
                .map(|w| {
                    w.repaint_base(
                        queue,
                        map::TagId(tag),
                        image.width,
                        image.height,
                        &image.rgba,
                    )
                })
                .sum();
            self.painted.insert(tag, (Arc::clone(image), written));
            self.told = false;
        }
    }

    /// The images no texture took.
    fn undrawn(&self) -> Vec<u32> {
        let mut undrawn: Vec<u32> = self
            .painted
            .iter()
            .filter(|(_, (_, written))| *written == 0)
            .map(|(tag, _)| *tag)
            .collect();
        undrawn.sort_unstable();
        undrawn
    }

    /// Puts the objects where `given` has them, else where the map does.
    fn place(&mut self, given: Option<&Arc<Vec<Marker>>>) {
        let own = self.facts.as_ref().map(|facts| &facts.markers);
        let (Some(objects), Some(markers)) = (&self.objects, given.or(own)) else {
            return;
        };
        if self
            .placed
            .as_ref()
            .is_some_and(|placed| Arc::ptr_eq(placed, markers))
        {
            return;
        }
        if let Some(uploaded) = lock(&objects.uploaded).as_mut() {
            uploaded.place(&objects.models, markers.iter(), &[]);
        }
        if let Some(Ok(lit)) = &self.lit {
            lock(lit).place(markers);
        }
        let unread: std::collections::BTreeSet<u32> = markers
            .iter()
            .filter_map(|m| m.object)
            .filter(|&o| o != map::TagId::NULL && !objects.models.has_read(o))
            .map(|o| o.0)
            .collect();
        self.unread = unread.into_iter().collect();
        self.placed = Some(Arc::clone(markers));
        self.told = false;
    }

    /// What `wanted` is drawn from: each eye of a headset, or the camera,
    /// else the one the level opens on. And the size of each of its pictures.
    fn cameras(&self, wanted: &Wanted) -> Option<(Vec<frame_types::RenderCamera>, [u32; 2])> {
        let across = (wanted.eyes.len() as u32).max(1);
        let size = Viewport::target_size([wanted.size.0 / across, wanted.size.1]);
        if !wanted.eyes.is_empty() {
            return Some((wanted.eyes.iter().map(eye_camera).collect(), size));
        }
        let camera = match (wanted.pose, &self.camera) {
            (Some(pose), _) => pose_camera(&pose, (size[0], size[1])),
            (None, Some(camera)) => level_picture::camera(camera, size),
            (None, None) => return None,
        };
        Some((vec![camera], size))
    }

    /// One frame as `wanted` has it: a picture for each camera, all of the
    /// same moment.
    fn draw(
        &mut self,
        ctx: &gfx::GfxContext,
        pictures: &mut [LevelPicture; 2],
        ground: &SharedGround,
        bodies: &SharedBodies,
        wanted: &Wanted,
    ) -> Option<Vec<(HostedFrame, frame_types::RenderCamera)>> {
        let (cameras, size) = self.cameras(wanted)?;
        let now = Instant::now();
        cameras
            .into_iter()
            .zip(pictures)
            .map(|(camera, picture)| {
                let frame = self.draw_from(ctx, picture, ground, bodies, wanted, camera, size, now)?;
                Some((frame, camera))
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_from(
        &mut self,
        ctx: &gfx::GfxContext,
        picture: &mut LevelPicture,
        ground: &SharedGround,
        bodies: &SharedBodies,
        wanted: &Wanted,
        camera: frame_types::RenderCamera,
        size: [u32; 2],
        now: Instant,
    ) -> Option<HostedFrame> {
        self.place(wanted.placements.as_ref());
        {
            let lit = self.lit.as_ref().and_then(|lit| lit.as_ref().ok()).map(|lit| lock(lit));
            lock(bodies).follow(wanted.open.as_ref(), wanted.bodies.as_ref(), lit.as_deref(), now);
        }
        if let Some(Ok(plants)) = &self.plants {
            lock(plants).lay(&wanted.plants, &wanted.built);
        }
        self.lay_water(wanted);
        self.own_sky = wanted.dressing.as_ref().is_some_and(|d| d.sky.is_some());
        self.own_air = wanted.air.as_ref().is_some_and(|air| !air.air_is_drawn);
        // One kind at a time, as in the game.
        let falls = wanted.dressing.as_ref().and_then(|d| d.weather.as_ref());
        let (ours, sheets) = if wanted.look.dynamic { (falls, None) } else { (None, falls) };
        lock(&self.weather).wear(sheets, wanted.open.as_ref());
        lock(&self.in_the_air).wear(ours, self.collision.as_ref());
        // A map built with a ground of its own is drawn without it while
        // the sheet it was built from lies there.
        let laid = !lock(ground).is_empty();
        for world in lock(self.worlds.as_ref()?).iter_mut() {
            world.leave_out(&ctx.queue, &level_objects::ground::draws_built, laid);
        }
        let facts = self.facts.as_deref();
        let look = LevelLook {
            tag_sun: wanted.look.tag_sun.or(facts.and_then(|f| f.sun)),
            ..wanted.look.clone()
        };
        let seconds = now.saturating_duration_since(*DRIFTS_SINCE).as_secs_f32();
        let mist = wanted.mist.as_ref().map(|m| (self.mists.shown(m), seconds));
        let falling = lock(&self.in_the_air).at(now.saturating_duration_since(*DRIFTS_SINCE).as_secs_f64());
        // The model pass stands in for the lit objects until all of them
        // are drawn.
        let (scene, whole) = self.layers(&look, ground, bodies);
        if self.imported_in(&look).is_none() {
            level_imported::hide();
        }
        let level = level_picture::Level {
            worlds: self.worlds.as_ref()?,
            objects: self
                .objects
                .as_ref()
                .filter(|_| !whole)
                .map(|o| &o.uploaded),
            collision: self.collision.as_deref(),
            fog: facts.map_or(AtmosphereUniforms::NONE.view_fog, |f| f.fog),
            camera,
            dressing: wanted.dressing.as_ref().map(|worn| match &self.water {
                Some(Ok(water)) => lock(water).lit(worn),
                _ => Arc::clone(worn),
            }),
            air: wanted.air.clone().map(|air| (air, seconds)),
            mist,
            falling,
            scene,
        };
        let frame = picture.draw_parts(ctx, level, &look, size, |indices| {
            if let Some(lit) = self.lit_in(&look) {
                lock(lit).show_bsps(indices, self.collision.as_deref());
            }
            if let Some(decals) = self.decals_in(&look) {
                lock(decals).show_bsps(indices);
            }
            if let Some(water) = self.water_in(&look) {
                lock(water).show_bsps(indices);
            }
            if let Some(imported) = self.imported_in(&look) {
                lock(imported).show_bsps(indices);
            }
        }).frame;
        self.note_laid(&look);
        Some(frame)
    }
}

/// How long a level drawn out of sight has had nothing left to compile
/// before it is shown: a program one frame asks for shows in a later one.
const CLEAR: Duration = Duration::from_millis(200);
/// How long it may compile there. It shows with holes after that, and fills
/// them as its programs come.
const WARM_LIMIT: Duration = Duration::from_secs(20);

/// Whether a level drawn out of sight can go on show. Only programs are
/// waited for: the light volume Evolve traces joins its frames when it is
/// done.
#[derive(Clone, Copy, Debug, Default)]
struct Warming {
    /// When its first frame was drawn.
    since: Option<Instant>,
    /// Since when nothing has waited to compile.
    clear: Option<Instant>,
}

impl Warming {
    /// A frame was drawn with `queued` programs waiting to compile.
    fn drew(&mut self, now: Instant, queued: usize) -> bool {
        let since = *self.since.get_or_insert(now);
        if queued > 0 {
            self.clear = None;
        } else {
            self.clear.get_or_insert(now);
        }
        self.clear
            .is_some_and(|clear| now.saturating_duration_since(clear) >= CLEAR)
            || now.saturating_duration_since(since) >= WARM_LIMIT
    }
}

/// How long the decoded levels are kept once the whole of the open one is
/// on show: long enough to go back to the one before, or to open it again.
const KEPT_FOR: Duration = Duration::from_secs(30);

/// When the decoded levels go.
#[derive(Debug, Default)]
struct Spare {
    /// Since when nothing of the level has been on its way.
    rested: Option<Instant>,
    /// `level.spare` waits for that.
    asked: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Goes {
    /// Not before something changes.
    No,
    At(Instant),
    Now,
}

impl Spare {
    fn step(&mut self, now: Instant, asked: bool, kept: usize, whole: bool) -> Goes {
        self.asked |= asked;
        if kept == 0 {
            *self = Self::default();
            return Goes::No;
        }
        if !whole {
            self.rested = None;
            return Goes::No;
        }
        let due = *self.rested.get_or_insert(now) + KEPT_FOR;
        if !self.asked && now < due {
            return Goes::At(due);
        }
        *self = Self::default();
        Goes::Now
    }
}

/// A world drawn out of sight, and all that is read of its level so far.
struct Next {
    token: u64,
    loaded: Loaded,
    whole: bool,
}

/// The renderer and the level it draws.
pub struct Level {
    ctx: gfx::GfxContext,
    shared: Arc<Shared>,
    kept: Arc<Kept>,
    backstage: Backstage,
    /// What `loaded` is drawn on, once there is some of it to draw.
    easel: Option<Easel>,
    /// Draws the pictures of single structures, once one was asked for.
    postcard: Option<LevelPicture>,
    ground: SharedGround,
    bodies: SharedBodies,
    /// How many of `bodies` were drawn and which were not, as last told.
    ran: (usize, Vec<u32>),
    /// The open last followed, and the one its level began with
    /// (`Wanted::base`).
    serial: u64,
    base: u64,
    name: String,
    /// The level is on show already: only the whole of the new read takes
    /// its place.
    again: bool,
    reading: Option<Steps>,
    /// The parts of the read so far, until its world came.
    coming: Loaded,
    /// The read's world came: what still comes joins it.
    whole: bool,
    /// What `backstage` draws.
    next: Option<Next>,
    /// The token of the last [`Next`].
    token: u64,
    /// What is on show.
    loaded: Loaded,
    /// The open `loaded` was read for.
    shown: u64,
    /// `loaded` has another world than the last frame.
    fresh: bool,
    /// The gaps the client was last told of `loaded`.
    gaps: Vec<String>,
    drawn: u64,
    spare: Spare,
}

impl Level {
    /// Returns at once: the renderer is made behind it, before the first
    /// level is read.
    pub fn new(ctx: gfx::GfxContext, shared: Arc<Shared>) -> Self {
        let backstage = Backstage::new(ctx.clone(), Arc::clone(&shared));
        let ground = Arc::new(Mutex::new(Ground::new(Arc::clone(&shared))));
        let bodies = Arc::new(Mutex::new(Bodies::new(ctx.clone(), Arc::clone(&shared))));
        Self {
            ctx,
            shared,
            kept: Arc::default(),
            backstage,
            easel: None,
            postcard: None,
            ground,
            bodies,
            ran: Default::default(),
            serial: 0,
            base: 0,
            name: String::new(),
            again: false,
            reading: None,
            coming: Loaded::default(),
            whole: false,
            next: None,
            token: 0,
            loaded: Loaded::default(),
            shown: 0,
            fresh: false,
            gaps: Vec::new(),
            drawn: 0,
            spare: Spare::default(),
        }
    }

    /// Follows `wanted` to its level: the last one is let go before the
    /// new one is read, and the same one read again is drawn until then.
    /// Returns true when there is something new to draw.
    pub fn follow(&mut self, wanted: &Wanted) -> bool {
        if wanted.serial != self.serial {
            self.serial = wanted.serial;
            self.again = wanted.base == self.base;
            if !self.again {
                self.base = wanted.base;
                self.let_go_of_shown();
                lock(&self.ground).another_level();
                lock(&self.bodies).another_level();
                self.ran = Default::default();
            }
            self.coming = Loaded::default();
            self.whole = false;
            self.next = None;
            self.backstage.stop();
            self.reading = wanted.open.clone().map(|open| {
                self.name.clone_from(&open.name);
                read::start(
                    self.ctx.clone(),
                    Arc::clone(&self.shared),
                    Arc::clone(&self.kept),
                    wanted.serial,
                    open,
                )
            });
        }
        let mut new = {
            let mut ground = lock(&self.ground);
            ground.follow(wanted.ground.as_ref(), wanted.rock.as_ref(), wanted.open.as_ref());
            ground.stand(&wanted.stood);
            ground.take_pictures()
        };
        while let Some(reading) = &self.reading {
            match reading.try_recv() {
                Ok(Ok(step)) => new |= self.take(step),
                Ok(Err(why)) => self.failed(why),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) if self.whole => {
                    self.reading = None;
                    self.finished();
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.failed(format!("{}: the reader stopped", self.name));
                }
            }
        }
        if self.next.is_some() {
            self.backstage.look(wanted);
        }
        while let Some(word) = self.backstage.word() {
            new |= self.hear(word);
        }
        new
    }

    /// Takes what [`backstage`] has done. Returns true when another world is
    /// on show.
    fn hear(&mut self, word: Word) -> bool {
        match word {
            // As if this thread had drawn it: whoever minds this one minds
            // that one too.
            Word::Broke(panic) => std::panic::resume_unwind(panic),
            Word::Ready { token, drawn, easel, took } => {
                let Some(next) = self.next.take_if(|next| next.token == token) else {
                    self.backstage.take_back(Some(easel), drawn);
                    return false;
                };
                let mut loaded = next.loaded;
                loaded.carry(&drawn);
                let what = if next.whole { "the whole level, out of sight" } else { "a sketch, out of sight" };
                eprintln!("level-view: {}: {what}: {} ms", self.name, took.as_millis());
                self.let_go_of_shown();
                self.easel = Some(easel);
                self.fresh = true;
                self.show(loaded);
                self.finished();
                true
            }
        }
    }

    /// The picture on show is another world's from here.
    fn let_go_of_shown(&mut self) {
        let shown = std::mem::take(&mut self.loaded);
        self.backstage.take_back(self.easel.take(), shown);
        if let Some(postcard) = &mut self.postcard {
            postcard.level_changed();
        }
    }

    /// Has `loaded` drawn out of sight until it can go on show.
    fn warm(&mut self, loaded: Loaded, whole: bool) {
        self.token += 1;
        let token = self.token;
        self.backstage.warm(token, loaded.beside(&self.loaded), whole);
        self.next = Some(Next { token, loaded, whole });
    }

    /// `next` has more of its layers.
    fn warm_on(&self) {
        if let Some(next) = &self.next {
            self.backstage.warm(next.token, next.loaded.beside(&self.loaded), next.whole);
        }
    }

    /// Takes in a part of the level. Returns true when it is on show.
    fn take(&mut self, step: Step) -> bool {
        if self.whole {
            return match &mut self.next {
                Some(next) => {
                    let _ = next.loaded.layer(step);
                    self.warm_on();
                    false
                }
                None => {
                    let _ = self.loaded.layer(step);
                    true
                }
            };
        }
        let step = match self.coming.layer(step) {
            Ok(()) => return self.show_coming(),
            Err(step) => step,
        };
        match step {
            Step::Camera(_)
            | Step::Collision(_)
            | Step::Sky(_)
            | Step::Lit(_)
            | Step::Decals(_)
            | Step::Water(_)
            | Step::Imported(_)
            | Step::Plants(_) => {}
            Step::Facts(facts) => self.coming.facts = Some(facts),
            Step::Objects(objects) => self.coming.objects = Some(objects),
            // Late: it would take the whole world's place.
            Step::Sketch(_) if self.whole => return false,
            Step::Sketch(worlds) => self.coming.put(worlds, false),
            Step::World { worlds, fog, gaps } => {
                self.coming.put(worlds, true);
                self.coming.fog = Some(fog);
                self.coming.gaps = gaps;
                self.whole = true;
                let whole = std::mem::take(&mut self.coming);
                self.warm(whole, true);
                return false;
            }
        }
        self.show_coming()
    }

    /// Shows the read so far, unless the level is on show already. A world
    /// not on show yet is drawn out of sight first.
    fn show_coming(&mut self) -> bool {
        if self.again {
            return false;
        }
        let mut coming = self.coming.clone();
        let same = match (&self.loaded.worlds, &coming.worlds) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            coming.carry(&self.loaded);
            self.show(coming);
            return true;
        }
        let next = self.next.as_ref().and_then(|next| next.loaded.worlds.as_ref());
        let drawn = next.zip(coming.worlds.as_ref()).is_some_and(|(a, b)| Arc::ptr_eq(a, b));
        match &mut self.next {
            Some(next) if drawn => {
                next.loaded = coming;
                self.warm_on();
            }
            _ => self.warm(coming, false),
        }
        false
    }

    /// The whole level is on show, and nothing of it is on its way.
    fn finished(&self) {
        if self.reading.is_none() && self.next.is_none() {
            self.backstage.rest();
            self.shared.say(self.serial, |s| {
                s.reading = false;
                s.stage = None;
            });
        }
    }

    fn show(&mut self, loaded: Loaded) {
        self.loaded = loaded;
        self.shown = self.serial;
        if self.loaded.worlds.is_none() {
            return;
        }
        self.gaps = self.gaps();
        let took = self.shared.opening_for().as_millis() as u64;
        self.shared.say(self.serial, |s| {
            s.state = State::Ready;
            s.gaps.clone_from(&self.gaps);
            s.first_ms.get_or_insert(took);
            if self.loaded.whole {
                s.whole_ms.get_or_insert(took);
            }
        });
    }

    /// Lets go of the decoded levels [`KEPT_FOR`] after the whole of the
    /// open one came on show, or as soon as it has when `at_once` was asked
    /// for: the picture has its own copy of all it draws. Returns when to
    /// look again.
    pub fn let_go(&mut self, now: Instant, at_once: bool) -> Option<Instant> {
        let kept = self.kept.count();
        self.shared.say(self.serial, |s| s.kept = kept);
        let whole = !self.is_reading() && self.loaded.worlds.is_some();
        match self.spare.step(now, at_once, kept, whole) {
            Goes::No => return None,
            Goes::At(due) => return Some(due),
            Goes::Now => {}
        }
        self.kept.clear();
        mem_watch::relieve();
        eprintln!("level-view: let go of {kept} decoded levels");
        self.shared.say(self.serial, |s| s.kept = 0);
        None
    }

    /// What the picture lacks, each with its cause.
    fn gaps(&self) -> Vec<String> {
        let mut gaps = self.loaded.gaps();
        gaps.extend(lock(&self.ground).gaps());
        gaps.extend(lock(&self.bodies).gaps());
        gaps
    }

    /// Tells the client what the last frame lacks, when that changed.
    fn tell_gaps(&mut self) {
        let gaps = self.gaps();
        if self.shown == self.serial && gaps != self.gaps {
            self.shared.say(self.serial, |s| s.gaps.clone_from(&gaps));
            self.gaps = gaps;
        }
    }

    /// The read stopped. What it showed so far stays, with the reason among
    /// its gaps, and so does the level it was to take the place of.
    fn failed(&mut self, why: String) {
        eprintln!("level-view: {why}");
        self.reading = None;
        let ready = self.loaded.worlds.is_some();
        let gap = format!("the level's own materials: {why}");
        // A sketch out of sight comes on show all the same, and says it then.
        let coming = self.next.as_mut().filter(|next| !next.whole);
        let comes = coming.is_some();
        if let Some(next) = coming {
            next.loaded.gaps.push(gap.clone());
        }
        let sketch = ready && self.shown == self.serial;
        if sketch {
            self.loaded.gaps.push(gap);
            self.tell_gaps();
        }
        self.shared.say(self.serial, |s| {
            s.reading = comes;
            s.stage = None;
            if ready {
                s.state = State::Ready;
            } else if !comes {
                s.state = State::Failed;
            }
            if !sketch && !comes {
                s.why = Some(why);
            }
        });
    }

    /// Whether something falls in the picture of `wanted`, so that it changes
    /// with nothing asked.
    pub fn weather_moves(&self, wanted: &Wanted) -> bool {
        wanted.dressing.as_ref().is_some_and(|d| d.weather.is_some()) && (lock(&self.loaded.weather).moves() || lock(&self.loaded.in_the_air).moves())
    }

    /// How many layers of the picture on show wait for a program.
    pub fn compiling(&self, wanted: &Wanted) -> usize {
        self.loaded.compiling(&wanted.look) + usize::from(lock(&self.bodies).is_compiling())
    }

    /// Tells the client which bodies of a run the last frame lacked, when
    /// that changed.
    fn tell_bodies(&mut self) {
        let ran = {
            let bodies = lock(&self.bodies);
            (bodies.count(), bodies.missing().to_vec())
        };
        if ran != self.ran {
            self.shared.say(self.serial, |s| (s.bodies, s.missing) = ran.clone());
            self.ran = ran;
        }
    }

    /// Draws each new image into the level on show.
    pub fn paint(&mut self, wanted: &Wanted) {
        self.loaded.paint(&self.ctx.queue, &wanted.images);
        self.tell();
    }

    /// Tells the client which images and objects the whole level lacks and
    /// which plants it has, when that changed. A sketch lacks them only for
    /// now.
    fn tell(&mut self) {
        if !self.loaded.whole || self.loaded.told {
            return;
        }
        self.loaded.told = true;
        let (undrawn, unread) = (self.loaded.undrawn(), self.loaded.unread.clone());
        let plants = self.loaded.laid.clone();
        self.shared.say(self.serial, |s| {
            s.plants = plants;
            s.undrawn = undrawn;
            s.unread = unread;
        });
    }

    /// Whether there is a picture to draw for `wanted`.
    pub fn is_ready(&self, wanted: &Wanted) -> bool {
        let from = wanted.pose.is_some() || !wanted.eyes.is_empty() || self.loaded.camera.is_some();
        self.easel.is_some() && self.loaded.worlds.is_some() && from
    }

    /// The open the picture is of, once there is one.
    pub fn shown(&self) -> Option<u64> {
        self.loaded.worlds.is_some().then_some(self.shown)
    }

    /// More of the level is on its way to the picture.
    pub fn is_reading(&self) -> bool {
        self.reading.is_some() || self.next.is_some()
    }

    /// The ground's pictures are on their way: it draws white until then.
    pub fn is_ground_reading(&self) -> bool {
        lock(&self.ground).is_reading()
    }

    /// One off-screen view of a single structure, and its size. Never publish
    /// this lens or its render targets to the viewport or the headset. The
    /// next one is drawn over it.
    pub fn bsp_frame(
        &mut self,
        wanted: &Wanted,
        request: &crate::wire::BspPicture,
    ) -> Result<(wgpu::Texture, (u32, u32)), String> {
        if self.shown != wanted.serial || self.name != request.name || !self.loaded.whole {
            return Err("the requested level is not on show".into());
        }
        let loaded = &mut self.loaded;
        let worlds = lock(loaded.worlds.as_ref().ok_or("no uploaded structures")?);
        let present = match loaded.collision.as_deref().filter(|c| !c.bsps.is_empty()) {
            Some(c) => c.bsps.get(request.bsp).is_some_and(|tag| worlds.iter().any(|w| w.bsp() == *tag)),
            None => request.bsp < worlds.len(),
        };
        drop(worlds);
        if !present {
            return Err(format!("BSP {} is not loaded", request.bsp));
        }
        let (camera, size) = bsp_camera(request);
        let mut single = wanted.clone();
        let plan = request.overhead.is_some();
        single.look = LevelLook {
            bsps: Some(level_picture::BspLook { full: vec![request.bsp], ..Default::default() }),
            dynamic: false,
            sky: !plan,
            fog: !plan,
            ..Default::default()
        };
        let postcard = self.postcard.get_or_insert_with(LevelPicture::default);
        let frame = loaded.draw_from(
            &self.ctx, postcard, &self.ground, &self.bodies,
            &single, camera, size, Instant::now(),
        ).ok_or("the structure is unavailable")?;
        Ok((frame.colour, frame.size))
    }

    /// Draws the level as `wanted` has it. A headset's eyes lie side by side,
    /// and the frame's camera is the left one's.
    pub fn draw(&mut self, wanted: &Wanted) -> Option<Frame> {
        let started = Instant::now();
        let easel = self.easel.as_mut()?;
        if wanted.eyes.len() < 2 {
            // The right eye's targets go with the headset.
            easel.pictures[1] = LevelPicture::default();
        }
        let (ctx, ground, bodies) = (&self.ctx, &self.ground, &self.bodies);
        let drawn = self.loaded.draw(ctx, &mut easel.pictures, ground, bodies, wanted)?;
        let camera = drawn.first()?.1;
        self.tell();
        self.tell_bodies();
        self.tell_gaps();
        let colours: Vec<&wgpu::Texture> = drawn.iter().map(|(hosted, _)| &hosted.colour).collect();
        let (texture, size) = self.easel.as_mut()?.opaque.take(&self.ctx, &colours);
        if std::mem::take(&mut self.fresh) {
            let what = if self.loaded.whole {
                "the whole level's first frame on show"
            } else {
                "a sketch's first frame"
            };
            read::log(&self.shared, &self.name, what, started);
        }
        self.drawn += 1;
        Some(Frame {
            seq: self.drawn,
            serial: self.shown,
            texture,
            size,
            camera: PictureCamera {
                position: camera.position,
                forward: camera.forward,
                up: camera.up,
                fov: camera.fov,
                near: camera.near,
                far: camera.far,
            },
        })
    }
}

impl Drawing for Level {
    fn follow(&mut self, wanted: &Wanted) -> bool {
        let new = Level::follow(self, wanted);
        self.paint(wanted);
        new
    }

    fn progress(&self, wanted: &Wanted) -> Progress {
        let mist = wanted.mist.as_ref().filter(|_| wanted.look.dynamic);
        let drifts = wanted.air.as_ref().is_some_and(|a| a.moves()) || mist.is_some_and(|m| m.moves());
        // A sketch does not change with the programs the level out of sight
        // waits for.
        let compiling = if self.next.is_some() {
            0
        } else {
            gfx::compile::Compiler::global().queued() + self.compiling(wanted)
        };
        Progress {
            ready: self.is_ready(wanted),
            reading: self.is_reading() || self.is_ground_reading(),
            compiling,
            moves: wanted.look.fog && (drifts || self.weather_moves(wanted)),
            runs: lock(&self.bodies).moves(Instant::now()),
            shown: self.shown(),
        }
    }

    fn draw(&mut self, wanted: &Wanted) -> Option<Frame> {
        Level::draw(self, wanted)
    }

    fn let_go(&mut self, now: Instant, at_once: bool) -> Option<Instant> {
        Level::let_go(self, now, at_once)
    }

    fn bsp_frame(
        &mut self,
        wanted: &Wanted,
        picture: &crate::wire::BspPicture,
    ) -> Result<(wgpu::Texture, (u32, u32)), String> {
        Level::bsp_frame(self, wanted, picture)
    }
}

/// The pixels of a [`Level::bsp_frame`], once the GPU has drawn it.
pub fn read_bsp(ctx: &gfx::GfxContext, texture: &wgpu::Texture, size: (u32, u32)) -> Result<Vec<u8>, String> {
    let mut rgba = gfx::readback::try_read_texture(ctx, texture, wgpu::TextureAspect::All, 4, size)?;
    for pixel in rgba.chunks_exact_mut(4) {
        pixel[3] = 255;
    }
    Ok(rgba)
}

fn bsp_camera(request: &crate::wire::BspPicture) -> (frame_types::RenderCamera, [u32; 2]) {
    if let Some([x, y, span, cut]) = request.overhead {
        // A long lens keeps parallax below a pixel across ordinary changes
        // in floor height. The near plane slices off this BSP's roof.
        let height = span * 128.;
        let scale = 2. * height / span;
        let mut camera = level_frame::camera(
            [x, y, cut + height], [0., 0., -1.], [0., 1., 0.], 2. * scale.recip().atan(),
        );
        camera.projection_xy = Some([scale, scale, 0., 0.]);
        camera.near = height;
        camera.far = height + FAR;
        return (camera, [crate::atlas::SIDE as u32; 2]);
    }
    let [x, y, z] = request.forward;
    let pose = Pose {
        eye: request.eye, yaw: y.atan2(x), pitch: z.atan2(x.hypot(y)), fov: 80.,
    };
    (pose_camera(&pose, (192, 108)), [192, 108])
}

/// The renderer's camera for a pose in a picture of `size`: the lens is the
/// 4:3 view's, widened by the game's one widescreen rule
/// ([`canvas_fit::Lens::for_window`]).
pub fn pose_camera(pose: &Pose, size: (u32, u32)) -> frame_types::RenderCamera {
    let (sy, cy) = pose.yaw.sin_cos();
    let (sp, cp) = pose.pitch.sin_cos();
    let half = (pose.fov.to_radians() * 0.5).tan() * 0.75 / canvas_fit::Lens::for_window(size).y;
    let forward = pose.forward();
    let up = [-cy * sp, -sy * sp, cp];
    frame_types::RenderCamera {
        near: NEAR,
        far: FAR,
        ..level_frame::camera(pose.eye, forward, up, 2.0 * half.atan())
    }
}

/// The renderer's camera for one lens of a headset.
fn eye_camera(eye: &Eye) -> frame_types::RenderCamera {
    let [left, right, up, down] = eye.lens;
    frame_types::RenderCamera {
        near: NEAR,
        far: FAR,
        projection_xy: Some([
            2.0 / (right - left),
            2.0 / (up - down),
            (right + left) / (right - left),
            (up + down) / (up - down),
        ]),
        ..level_frame::camera(eye.at, eye.forward, eye.up, up.atan() - down.atan())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scenario_edit::MapSource;
    use scenario_edit::native_view::sketch::Readers;
    use scenario_edit::native_view::{Lighting, NativeWorld};

    /// The first picture waits for no texture, program or trace: here the
    /// reader never gets past the sketch.
    #[test]
    fn a_sketch_is_drawn_while_the_rest_is_still_read() {
        let ctx = match gfx::GfxContext::headless() {
            Ok(ctx) => ctx,
            Err(why) => return eprintln!("SKIPPED (no GPU adapter, not a pass): {why:?}"),
        };
        let map = std::env::temp_dir().join(format!("level-view-sketch-{}", std::process::id()));
        std::fs::write(&map, scenario_edit::fixture::fixture_with_textured_bsp()).unwrap();
        let shared = Arc::new(Shared::default());
        shared
            .open(crate::wire::OpenParams {
                name: "fixture".into(),
                map: map.clone(),
                region: None,
                store: None,
                shared: None,
                discs: Vec::new(),
                bakes: None,
                data: None,
                custom: false,
                objects: Vec::new(),
                keep: false,
            })
            .unwrap();
        shared.resize((64, 64));
        let half = scenario_edit::fixture::TEX_FLOOR / 2.0;
        shared
            .view(&agent_proto_render::ViewParams {
                eye: Some([half, -2.0, 3.5]),
                yaw: Some(std::f32::consts::FRAC_PI_2),
                pitch: Some(-0.75),
                fov: Some(70.0),
                reset: false,
            })
            .unwrap();
        let wanted = shared.wait(0, None).wanted;

        /// What the level shows once it was drawn out of sight.
        fn shown(level: &mut Level, wanted: &Wanted) {
            let since = Instant::now();
            while !level.follow(wanted) {
                assert!(since.elapsed() < Duration::from_secs(60), "nothing came on show");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let mut level = Level::new(ctx.clone(), Arc::clone(&shared));
        let (steps, reading) = mpsc::channel();
        (level.serial, level.base, level.reading) = (1, 1, Some(reading));
        assert!(!level.follow(&wanted));
        assert!(level.draw(&wanted).is_none(), "there is nothing yet");

        let readers = Readers::open(&MapSource::file(&map), 1, || {}).unwrap();
        let load = readers.shapes().0[0].sketch(&HashMap::new());
        let world = NativeWorld::new(&ctx.device, &ctx.queue, &load, Lighting::Game);
        let worlds = Arc::new(std::sync::Mutex::new(vec![world]));
        steps.send(Ok(Step::Sketch(worlds))).unwrap();
        assert!(level.is_reading() && !level.is_ready(&wanted));
        shown(&mut level, &wanted);
        let frame = level.draw(&wanted).expect("a picture");
        let pixels = crate::picture::read_rgba(&ctx, &frame).unwrap();
        let colours: std::collections::HashSet<_> =
            pixels.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect();
        assert!(colours.len() > 1, "the floor shows over the sky");
        assert!(level.is_reading());
        let said = shared.status();
        assert_eq!((said.state, said.reading), (State::Ready, true));

        // Through a headset the picture is the left eye's and the right's,
        // each its own half and not the same.
        let eye = |x: f32| Eye { at: [half + x, -2.0, 3.5], forward: [0.0, 0.73, -0.68], up: [0.0, 0.68, 0.73], lens: [-1.0, 0.8, 0.9, -1.0] };
        shared.eyes(crate::wire::EyesParams { eyes: vec![eye(-0.3), eye(0.3)] }).unwrap();
        let through = shared.wait(0, None).wanted;
        let frame = level.draw(&through).expect("a picture");
        assert_eq!((frame.size, frame.camera.position), ((64, 64), [half - 0.3, -2.0, 3.5]));
        let pixels = crate::picture::read_rgba(&ctx, &frame).unwrap();
        let rows = pixels.chunks_exact(64 * 4);
        assert!(rows.clone().any(|row| row[..32 * 4] != row[32 * 4..]));
        assert!(rows.flat_map(|row| row[32 * 4..].chunks_exact(4)).map(|p| [p[0], p[1], p[2]]).collect::<std::collections::HashSet<_>>().len() > 1);
        assert_eq!(level.draw(&wanted).expect("a picture").camera.position, [half, -2.0, 3.5]);

        // What it showed stays when the reader gives up.
        steps.send(Err("fixture: no materials".into())).unwrap();
        level.follow(&wanted);
        assert!(level.draw(&wanted).is_some() && !level.is_reading());
        let said = shared.status();
        assert_eq!((said.state, said.reading), (State::Ready, false));
        assert!(said.gaps.iter().any(|gap| gap.contains("no materials")));
        assert!(said.gaps.iter().any(|gap| gap == NO_SKY_GAP));

        // A layer that does not load is a gap with its reason.
        let sky = Step::Sky(Err("the scenario names no sky".into()));
        assert!(level.loaded.layer(sky).is_ok());
        assert!(!level.loaded.gaps().iter().any(|gap| gap == NO_SKY_GAP));
        let gap = "sky model: the scenario names no sky";
        assert!(level.loaded.gaps().iter().any(|g| g == gap));

        // The plants are one, and a set is told as drawn only by them.
        let gap = |level: &Level, gap: &str| level.loaded.gaps().iter().any(|g| g == gap);
        assert!(gap(&level, NO_DECORATORS_GAP));
        let why = "the executable: there is none";
        let plants = Step::Plants(Err(why.into()));
        assert!(level.loaded.layer(plants).is_ok());
        assert!(!gap(&level, NO_DECORATORS_GAP));
        assert!(gap(&level, &format!("decorators: {why}")));
        (level.loaded.laid, level.loaded.told) = (vec!["reeds".into()], true);
        level.loaded.note_laid(&wanted.look);
        assert!(level.loaded.laid.is_empty() && !level.loaded.told);

        // The level's own view is waited for only by a client that gave none.
        let mut own = wanted.clone();
        own.pose = None;
        assert!(level.is_ready(&wanted) && !level.is_ready(&own));
        let none_read = || level.loaded.gaps().iter().any(|g| g == NO_COLLISION_GAP);
        assert!(!none_read(), "it is not read yet");
        for step in [
            Step::Camera(Camera::default()),
            Step::Collision(Arc::default()),
        ] {
            assert!(level.loaded.layer(step).is_ok());
        }
        assert!(level.is_ready(&own));
        let none_read = level.loaded.gaps().iter().any(|g| g == NO_COLLISION_GAP);
        assert!(none_read, "it read, and there is none");
        std::fs::remove_file(&map).unwrap();
    }

    fn pose(yaw: f32, pitch: f32, fov: f32) -> Pose {
        Pose {
            eye: [1.0, 2.0, 3.0],
            yaw,
            pitch,
            fov,
        }
    }

    /// The whole level goes on show once its programs are compiled, whatever
    /// is still traced for Evolve, and after the limit with some missing.
    #[test]
    fn a_whole_level_waits_for_its_programs_only() {
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        let mut w = Warming::default();
        assert!(!w.drew(at(10), 4));
        assert!(!w.drew(at(900), 1));
        assert!(
            !w.drew(at(950), 0),
            "the last program may show a frame later"
        );
        assert!(!w.drew(at(1000), 2), "it asked for more");
        assert!(!w.drew(at(1100), 0));
        assert!(w.drew(at(1300), 0));

        let mut slow = Warming::default();
        assert!(
            !slow.drew(at(5000), 9),
            "the wait starts with its first frame"
        );
        assert!(!slow.drew(at(24_000), 9));
        assert!(slow.drew(at(25_000), 9));
    }

    /// The camera's axes and lens are the game's for `render.view`
    /// (`spectator_view::vertical_fov`, the widescreen rule).
    #[test]
    fn a_pose_draws_with_the_games_axes_and_lens() {
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        let c = pose_camera(&pose(0.0, 0.0, 90.0), (640, 480));
        assert!(near(c.forward, [1.0, 0.0, 0.0]) && near(c.up, [0.0, 0.0, 1.0]));
        assert!((c.fov - 2.0 * 0.75f32.atan()).abs() < 1e-5);
        assert_eq!((c.near, c.far, c.position), (NEAR, FAR, [1.0, 2.0, 3.0]));
        // Looking up tips the up axis back.
        let c = pose_camera(&pose(std::f32::consts::FRAC_PI_2, 0.5, 70.0), (1280, 720));
        assert!(
            near(c.forward, [0.0, 0.5f32.cos(), 0.5f32.sin()])
                && near(c.up, [0.0, -0.5f32.sin(), 0.5f32.cos()])
        );
        // A wider picture keeps the vertical lens, a narrower one grows it.
        let vertical = |size| pose_camera(&pose(0.0, 0.0, 70.0), size).fov;
        assert_eq!(vertical((640, 480)), vertical((1920, 1080)));
        let (narrow, own) = (vertical((480, 480)), vertical((640, 480)));
        assert!(((narrow * 0.5).tan() - (own * 0.5).tan() * 4.0 / 3.0).abs() < 1e-5);
    }

    /// Decoded levels stay for a while after the whole of the open one is on
    /// show, and never while something is still to be read from them.
    #[test]
    fn decoded_levels_go_after_a_while_or_when_asked_for() {
        let t0 = Instant::now();
        let at = |s| t0 + Duration::from_secs(s);
        let mut spare = Spare::default();
        assert_eq!(spare.step(at(0), false, 0, true), Goes::No, "none is kept");
        assert_eq!(spare.step(at(1), false, 1, false), Goes::No, "it is being read");
        assert_eq!(spare.step(at(5), false, 1, true), Goes::At(at(5) + KEPT_FOR));
        assert_eq!(spare.step(at(20), false, 1, true), Goes::At(at(5) + KEPT_FOR));
        assert_eq!(spare.step(at(21), false, 2, false), Goes::No, "another level opens");
        assert_eq!(spare.step(at(22), false, 2, true), Goes::At(at(22) + KEPT_FOR));
        assert_eq!(spare.step(at(22) + KEPT_FOR, false, 2, true), Goes::Now);

        assert_eq!(spare.step(at(100), true, 1, false), Goes::No, "asked for while it is read");
        assert_eq!(spare.step(at(101), false, 1, true), Goes::Now, "it is remembered");
        assert_eq!(spare.step(at(102), false, 1, true), Goes::At(at(102) + KEPT_FOR), "and once is enough");
    }
}

#[cfg(test)]
mod disc_bsp {
    use super::*;
    use crate::atlas::{Atlas, SIDE};
    use scenario_edit::native_view::{NativeWorld, sketch::Readers};

    // Independent of the renderer's depth and of the map's navigation masks.
    // Include a half pixel along triangle edges for GPU subpixel rounding.
    fn project(coverage: &mut [bool], camera: &frame_types::Mat4, triangle: [[f32; 3]; 3]) {
        let p = triangle.map(|[x, y, z]| {
            let [u, v, _, w] = frame_types::transform(camera, [x, y, z, 1.]);
            [(1. + u / w) * SIDE as f32 * 0.5, (1. - v / w) * SIDE as f32 * 0.5]
        });
        let edges = [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])].map(|(a,b)| {
            let [dx,dy] = [b[0] - a[0], b[1] - a[1]];
            (a, dx, dy, 0.5 * dx.hypot(dy))
        });
        let range = |k: usize| {
            let coords = p.map(|a| a[k]);
            let low = coords.into_iter().fold(f32::INFINITY, f32::min);
            let high = coords.into_iter().fold(f32::NEG_INFINITY, f32::max);
            (low - 0.5) as usize..((high + 1.5) as usize).min(SIDE)
        };
        for y in range(1) {
            for x in range(0) {
                let mut signs = [true, true];
                for (a, dx, dy, epsilon) in edges {
                    let d = dx * (y as f32 + 0.5 - a[1]) - dy * (x as f32 + 0.5 - a[0]);
                    signs[0] &= d >= -epsilon;
                    signs[1] &= d <= epsilon;
                }
                coverage[y * SIDE + x] |= signs[0] || signs[1];
            }
        }
    }

    #[test]
    #[ignore = "reads the Halo 2 disc and draws the structures on a GPU"]
    fn bsp_highlight_stays_inside_each_oldmombasa_structure() {
        let path = std::env::var_os("H2_DISC").map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"));
        let mut session = scenario_edit::Session::new();
        session.build_scenes = false;
        session.open_disc(&path).unwrap();
        let name = "03a_oldmombasa";
        let source = session.disc_maps().iter().find(|(n, _)| n == name).unwrap().1.clone();
        let (shapes, errors) = Readers::open(&source, 1, || {}).unwrap().shapes();
        assert!(errors.is_empty(), "{errors:?}");
        session.open(source).unwrap();
        let atlas = Atlas::new(&session);
        assert!(atlas.parts.len() > 1);
        assert_eq!(atlas.parts.len(), shapes.len());
        let ctx = gfx::GfxContext::headless().unwrap();
        let worlds = Arc::new(Mutex::new(shapes.iter().map(|shape| {
            NativeWorld::new(&ctx.device, &ctx.queue, &shape.plain_sketch(&HashMap::new()), Lighting::Flat)
        }).collect::<Vec<_>>()));
        let mut picture = LevelPicture::default();
        for (i, part) in atlas.parts.iter().enumerate() {
            let [x, y] = atlas.centre;
            let (camera, size) = bsp_camera(&crate::wire::BspPicture {
                name: name.into(), bsp: i, eye: part.eye, forward: part.forward,
                overhead: Some([x, y, atlas.span, part.cut]),
            });
            let mut coverage = vec![false; SIDE * SIDE];
            let matrix = camera.view_projection();
            let tag = session.collision().unwrap().bsps[i];
            let shape = shapes.iter().find(|s| s.bsp() == tag).unwrap();
            let [surface, _] = shape.surface(&|_| false);
            for (_, triangles) in surface {
                for triangle in triangles { project(&mut coverage, &matrix, triangle.p); }
            }
            let mut pixels = |highlight| {
                let level = level_picture::Level {
                    worlds: &worlds, objects: None, collision: session.collision(),
                    camera, fog: AtmosphereUniforms::NONE.view_fog, dressing: None,
                    scene: Vec::new(), mist: None, falling: None, air: None,
                };
                let look = LevelLook {
                    view: Lighting::Flat, dynamic: false, sky: false, fog: false,
                    bsps: Some(level_picture::BspLook {
                        full: if highlight { vec![] } else { vec![i] },
                        faded: vec![], highlight: highlight.then_some(i),
                    }),
                    ..Default::default()
                };
                let frame = picture.draw(&ctx, level, &look, size).frame;
                gfx::readback::read_texture(&ctx, &frame.colour, wgpu::TextureAspect::All, 4, frame.size)
            };
            let plain = pixels(false);
            let lit = pixels(true);
            let mut count = 0;
            for (p, (a, b)) in plain.chunks_exact(4).zip(lit.chunks_exact(4)).enumerate() {
                if a[..3] == b[..3] { continue; }
                assert!(coverage[p], "BSP {i} highlighted ({},{}) outside its mesh", p % SIDE, p / SIDE);
                count += 1;
            }
            assert!(count > 0, "BSP {i} never lit up");
        }
    }
}
