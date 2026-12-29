//! Reads a level in the order its pictures need it, on a thread of its own
//! (docs/apps/studio/level-view.md, "The order of the pictures").
//!
//! ```text
//!  reader   geometry, lightmap ─> coarse textures ─> objects ─> textures ─> the game's world
//!               │ Sketch              │ Sketch         │ Objects   │ Sketch      │ World
//!                                                      ├─> the sky model ─> Sky
//!                                                      ├─> the lit objects ─> Lit
//!                                                      ├─> the decals ─> Decals
//!                                                      ├─> the plants ─> Plants
//!                                                      └─> the water ─> Water
//!  imported geometry, light, materials of another game ── Imported, before World
//!  facts    placements, sun and fog ── Facts ─> the camera ── Camera ─> collision ── Collision
//! ```
//!
//! Textures and materials are read on every core but two. Each stage's time
//! goes to the log.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::ScopedJoinHandle;
use std::time::{Instant, SystemTime};

use level_objects::ShadowGround;
use scenario_edit::MapSource;
use scenario_edit::collision_view::{CollisionRead, LevelCollision, RenderIndex};
use scenario_edit::geometry::{self, Camera, Marker, RawFiles};
use scenario_edit::native_view::sketch::{self, Decoded, Readers, Shape};
use scenario_edit::native_view::{
    self, LevelLights, Lighting as View, NativeLoad, NativeModels, NativeObjects, NativeWorld,
    ScenePalette,
};
use scenario_edit::render::{AtmosphereUniforms, SharedObjects, SharedWorlds, lock};
use scenario_edit::session::{BakeRoots, FRAME_ASPECT, OpeningPoses};
use tags::repo::StoreFile;
use tags::repo::skeleton::ImageFiles;

use crate::decals::Decals;
use crate::fog::{Fog, Haze};
use crate::imported::Imported;
use crate::plants::Plants;
use crate::scene::{Light, Lit, Part, Sky, Tables, files};
use crate::state::Shared;
use crate::water::Water;
use crate::wire::{ImageAt, OpenParams};

/// What the scenario says of a level: nothing of the structure is read for it.
pub struct Facts {
    /// The map's own placements, drawn until a client gives others.
    pub markers: Arc<Vec<Marker>>,
    /// The fog the materials draw with.
    pub fog: frame_scene::ViewFog,
    /// The fogs the screen fog is made of.
    haze: Option<scene_extract::fog_screen::SkyScreen>,
    /// Toward the sky tag's sun.
    pub sun: Option<[f32; 3]>,
    sunlight: Option<Light>,
    pub gaps: Vec<String>,
    /// The object tags a placement can name.
    objects: Vec<map::TagId>,
}

/// What is worked out from the structure and no picture waits for.
#[derive(Clone)]
struct Survey {
    camera: Camera,
    collision: Arc<LevelCollision>,
}

/// The placed objects' models, read and uploaded.
#[derive(Clone)]
pub struct Objects {
    pub uploaded: SharedObjects,
    pub models: Arc<NativeModels>,
}

/// A part of the level, ready to draw.
pub enum Step {
    Facts(Arc<Facts>),
    /// The view the level opens on, for a client that gave none.
    Camera(Camera),
    /// What the collision look draws; empty when nothing of it read.
    Collision(Arc<LevelCollision>),
    Objects(Objects),
    /// The world by its base maps and lightmap, each better than the last.
    Sketch(SharedWorlds),
    /// The game's own world: nothing better comes after it.
    World {
        worlds: SharedWorlds,
        fog: Part<Fog>,
        gaps: Vec<String>,
    },
    /// The sky model, whenever it is loaded.
    Sky(Part<Sky>),
    /// The objects with their lights, whenever they are loaded.
    Lit(Part<Lit>),
    /// The structures' own decals, whenever they are built.
    Decals(Part<Decals>),
    /// The level's decorators, whenever they are loaded.
    Plants(Part<Plants>),
    /// The level's own water, whenever its shaders are read.
    Water(Part<Water>),
    /// The structure of a level another game's was made into, before the world
    /// it stands in for. One of Halo 2's has nothing in it.
    Imported(Part<Imported>),
}

/// A read's steps, or why it stopped.
pub type Steps = mpsc::Receiver<Result<Step, String>>;

/// Why a read stops when a newer open takes its place; nobody is told.
const SUPERSEDED: &str = "a newer open took its place";
/// Why a level has no picture here: neither its materials nor an imported
/// structure in their place can be drawn without the game.
const NO_MATERIAL: &str = "The renderer can draw none of this level's materials without the game";

/// One line of the log: what took how long, and when it was done.
pub fn log(shared: &Shared, name: &str, what: &str, since: Instant) {
    eprintln!(
        "level-view: {name}: {what}: {} ms, {} ms after the open",
        since.elapsed().as_millis(),
        shared.opening_for().as_millis()
    );
}

/// Reads open `serial`. A newer open stops it at its next stage.
pub fn start(
    ctx: gfx::GfxContext,
    shared: Arc<Shared>,
    kept: Arc<Kept>,
    serial: u64,
    open: OpenParams,
) -> Steps {
    /// Wakes the draw loop when the reader has gone, however it went.
    struct Wake(Arc<Shared>);
    impl Drop for Wake {
        fn drop(&mut self) {
            self.0.poke();
        }
    }
    let (steps, answer) = mpsc::channel();
    let failed = steps.clone();
    let started = std::thread::Builder::new()
        .name("level-view read".into())
        .spawn(move || {
            let _wake = Wake(Arc::clone(&shared));
            background::load_current();
            let job = Job {
                ctx,
                shared,
                kept,
                serial,
                open,
                steps,
                whole: Mutex::default(),
            };
            if let Err(why) = job.run()
                && job.is_current()
            {
                let _ = job.steps.send(Err(format!("{}: {why}", job.open.name)));
            }
        });
    if let Err(e) = started {
        let _ = failed.send(Err(format!("starting the reader: {e}")));
    }
    answer
}

/// How many threads read the level: a person waits for it, so all but two of
/// the cores, unless [`background::ENV`] holds the process to fewer.
fn readers() -> usize {
    let cpus = std::thread::available_parallelism().map_or(4, usize::from);
    match std::env::var(background::ENV) {
        Ok(set) => background::workers_from(Some(&set), cpus),
        Err(_) => background::load_workers(cpus),
    }
}

fn joined<T>(thread: ScopedJoinHandle<'_, T>) -> T {
    thread
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

struct Job {
    ctx: gfx::GfxContext,
    shared: Arc<Shared>,
    kept: Arc<Kept>,
    serial: u64,
    open: OpenParams,
    steps: mpsc::Sender<Result<Step, String>>,
    /// The whole world was told of: a sketch still uploading then is late,
    /// and would take its place.
    whole: Mutex<bool>,
}

impl Job {
    fn is_current(&self) -> bool {
        self.shared.is_current(self.serial)
    }

    fn timed<T>(&self, what: &str, work: impl FnOnce() -> T) -> T {
        let started = Instant::now();
        let out = work();
        log(&self.shared, &self.open.name, what, started);
        out
    }

    /// `work`, named in the status while it runs, unless a newer open has
    /// taken this one's place.
    fn stage<T>(&self, what: &str, work: impl FnOnce() -> T) -> Result<T, String> {
        if !self.is_current() {
            return Err(SUPERSEDED.into());
        }
        self.shared
            .say(self.serial, |s| s.stage = Some(what.to_owned()));
        Ok(self.timed(what, work))
    }

    fn send(&self, step: Step) {
        // The loop may have moved on to a newer level.
        let _ = self.steps.send(Ok(step));
        self.shared.poke();
    }

    fn upload(&self, loads: &[NativeLoad]) -> Vec<NativeWorld> {
        loads
            .iter()
            .map(|load| {
                let world = NativeWorld::new(&self.ctx.device, &self.ctx.queue, load, View::Game);
                self.hand_over();
                world
            })
            .collect()
    }

    /// Submits what was uploaded, which the next frame would do otherwise and
    /// wait for, and gives way to that frame before there is more.
    fn hand_over(&self) {
        self.ctx.queue.submit([]);
        self.shared.give_way();
    }

    fn sketch(&self, what: &str, loads: &[NativeLoad]) {
        let worlds = self.timed(what, || self.upload(loads));
        let whole = lock(&self.whole);
        if *whole {
            return;
        }
        self.send(Step::Sketch(Arc::new(Mutex::new(worlds))));
    }

    fn objects(&self, models: &Arc<NativeModels>) {
        let uploaded = self.timed("the objects' upload", || {
            NativeObjects::new(&self.ctx.device, &self.ctx.queue, models)
        });
        self.hand_over();
        self.send(Step::Objects(Objects {
            uploaded: Arc::new(Mutex::new(Some(uploaded))),
            models: Arc::clone(models),
        }));
    }

    /// `load`, sent as the step `step` makes of it.
    fn part<T>(
        &self,
        what: &str,
        load: impl FnOnce() -> Result<T, String>,
        step: impl FnOnce(Part<T>) -> Step,
    ) -> Part<T> {
        if !self.is_current() {
            return Err(SUPERSEDED.into());
        }
        background::load_current();
        let part = self
            .timed(what, load)
            .map(|layer| Arc::new(Mutex::new(layer)));
        self.hand_over();
        self.send(step(part.clone()));
        part
    }

    /// The world's steps: our light as it stands on the disk, and the upload.
    fn world(
        &self,
        source: &MapSource,
        loads: &mut [NativeLoad],
        haze: &Haze,
        imported: &Part<Imported>,
        mut gaps: Vec<String>,
    ) -> Result<(), String> {
        let theirs = imported.as_ref().map(|i| lock(i).draws()).unwrap_or_default();
        if let Some(bakes) = &self.open.bakes {
            let roots = BakeRoots {
                checkout: bakes.checkout.clone(),
                data: bakes.data.clone(),
            };
            let taken = self.stage("the baked light", || {
                sketch::take_bakes(source, loads, self.open.custom, &roots)
            })?;
            if let Err(why) = taken {
                gaps.push(format!("the baked light: {why}"));
            }
        }
        let mut worlds = self.stage("the upload", || self.upload(loads))?;
        // Here, not in the first frame: the draw loop would wait for them
        // with the picture and its camera standing still.
        self.stage("the world's programs", || {
            for world in worlds.iter_mut().take_while(|_| self.is_current()) {
                world.compile(&self.ctx.device);
            }
        })?;
        gaps.extend(
            worlds
                .iter()
                .filter(|world| !theirs.contains(&world.bsp()))
                .filter_map(NativeWorld::gap)
                .map(|gap| format!("world: {gap}")),
        );
        // Every BSP's shaders name the same ramp.
        let ramp = loads
            .iter()
            .map(NativeLoad::fog_ramp)
            .reduce(Result::or)
            .unwrap_or_else(|| Err("no world".into()));
        let fog = Fog::load(&self.ctx, haze, ramp).map(|fog| Arc::new(Mutex::new(fog)));
        let mut whole = lock(&self.whole);
        *whole = true;
        self.send(Step::World {
            worlds: Arc::new(Mutex::new(worlds)),
            fog,
            gaps,
        });
        Ok(())
    }

    fn run(&self) -> Result<(), String> {
        let key = Key::of(&self.open);
        let source = &source(&self.open)?;
        if let Some(data) = self.open.data() {
            level_objects::set_data_root(data.to_owned());
        }
        if let Some(level) = key.as_ref().and_then(|key| self.kept.get(key)) {
            return self.again(source, &level);
        }
        if self.kept.make_room(mem_watch::footprint(std::process::id())) {
            mem_watch::relieve();
        }
        std::thread::scope(|threads| {
            let facts = threads.spawn(move || {
                background::load_current();
                let (facts, poses) = self.facts(source)?;
                let markers = Arc::clone(&facts.markers);
                let survey = threads.spawn(move || self.survey(source, &markers, poses));
                Ok::<_, String>((facts, survey))
            });
            let executable =
                threads.spawn(|| self.timed("the executable's tables", || tables(&self.open)));
            let imported = threads.spawn(move || {
                let load = || Imported::of(&self.ctx, files(source)?, self.open.data(), &|| self.current());
                self.part("the imported world", load, Step::Imported)
            });
            let readers = self.stage("the map", || {
                Readers::open(source, readers(), background::load_current)
            })??;
            let (shapes, errors) =
                self.stage("the geometry and its lightmap", || readers.shapes())?;
            let mut gaps: Vec<String> = errors
                .iter()
                .map(|(bsp, why)| format!("BSP {bsp}: {why}"))
                .collect();
            if shapes.is_empty() {
                return Err(if gaps.is_empty() {
                    "the map has no structure to draw".into()
                } else {
                    gaps.join("; ")
                });
            }

            let drawn = |images: &HashMap<map::TagId, native_render::gpu::Image>| {
                shapes
                    .iter()
                    .map(|shape: &Shape| sketched(shape, images))
                    .collect::<Vec<_>>()
            };
            let (seen, hidden) = sketch::base_maps(&shapes, self.shared.view_from());
            // With no base map a sketch is an empty picture, not a grey one.
            let bare = seen.is_empty() && hidden.is_empty();
            // A level read again keeps its picture until the whole new one.
            let sketches = !self.open.keep && !bare;
            // The sketches' textures, whose colours light the objects too.
            let mut coarse = HashMap::new();
            if sketches {
                self.sketch("the grey picture's upload", &drawn(&coarse));
                for (what, part) in [
                    ("the coarse textures in view", &seen),
                    ("the other coarse textures", &hidden),
                ] {
                    if !part.is_empty() {
                        coarse.extend(self.stage(what, || readers.images(part, sketch::coarse))?);
                        self.sketch("the coarse picture's upload", &drawn(&coarse));
                    }
                }
            } else {
                let every = [seen.as_slice(), &hidden].concat();
                let read = || readers.images(&every, sketch::coarse);
                coarse = self.stage("the floors' colours", read)?;
            }

            let (facts, survey) = joined(facts)?;
            let models = self.stage("the objects", || readers.models(facts.objects.clone()))?;
            let models = Arc::new(models);
            self.objects(&models);

            let (palette, tables, missing) = joined(executable);
            gaps.extend(missing);
            let haze = Haze {
                image: tables.fog.clone(),
                sky: facts.haze,
            };
            let sky = {
                let tables = tables.clone();
                threads.spawn(move || {
                    let load = || Sky::load(&self.ctx, source, &tables);
                    self.part("the sky model", load, Step::Sky)
                })
            };
            let decals = {
                let tables = tables.clone();
                threads.spawn(move || {
                    let load = || Decals::load(&self.ctx, source, &tables);
                    self.part("the decals", load, Step::Decals)
                })
            };
            let plants = {
                let tables = tables.clone();
                threads.spawn(move || {
                    let load = || Plants::load(&self.ctx, source, &tables);
                    self.part("the plants", load, Step::Plants)
                })
            };
            // What is seen through goes with it: the shapes are the world's.
            let water = {
                let palette = palette.clone();
                let parts: Vec<_> = shapes.iter().map(Shape::see_through).collect();
                threads.spawn(move || {
                    let load = || Water::load(&self.ctx, source, palette.as_ref(), parts, self.open.data());
                    self.part("the water", load, Step::Water)
                })
            };
            // The picture's pages are doubled for the eye; the game lights an
            // object by the page as it is stored.
            let lights = self.stage("the floors' light", || LevelLights::of_shapes(&shapes, &coarse))?;
            let lit = {
                let (facts, floors) = (Arc::clone(&facts), drawn(&coarse));
                threads.spawn(move || {
                    let load = || {
                        let ground = ShadowGround::of(floors.iter().map(NativeLoad::world));
                        drop(floors);
                        let (placed, sun) = (&facts.objects, facts.sunlight);
                        let mut lit = Lit::load(&self.ctx, source, &tables, placed, lights, sun)?;
                        lit.stand_on(ground);
                        Ok(lit)
                    };
                    self.part("the lit objects", load, Step::Lit)
                })
            };
            let layers = || {
                self.stage("the sky, the objects, the decals, the plants and the water", || {
                    (joined(sky), joined(lit), joined(decals), joined(plants), joined(water))
                })
            };

            let whole = self.stage("the textures", || {
                readers.images(&[seen.as_slice(), &hidden].concat(), sketch::whole)
            })?;
            if sketches {
                let loads = drawn(&whole);
                threads.spawn(move || {
                    background::load_current();
                    self.sketch("the whole textures' upload", &loads);
                });
            }
            let stages = self.stage("the materials' textures", || {
                readers.stages(&shapes, palette.as_ref())
            })?;
            let decoded = Decoded {
                base: whole,
                stages: Some(stages),
            };
            let mut loads = self.stage("the materials", || {
                readers.worlds(shapes, palette.as_ref(), &decoded)
            })?;
            drop(decoded);
            // A level read again is shown once, with all that stands in it.
            // A new one is not kept waiting for that.
            let survey = || self.stage("the camera and the collision", || joined(survey))?;
            // It draws what the world of an imported level leaves out: with the
            // world on show first there would be nothing but the objects.
            let imported = self.stage("the imported world", || joined(imported))?;
            // An imported level's own structures draw in the world's place.
            let stands_in = imported.as_ref().is_ok_and(|i| !lock(i).draws().is_empty());
            if bare && !stands_in && loads.iter().all(|load| load.render_gap().is_some()) {
                return Err(NO_MATERIAL.into());
            }
            let ((sky, lit, decals, plants, water), survey) = if self.open.keep {
                let read = (layers()?, survey()?);
                self.world(source, &mut loads, &haze, &imported, gaps.clone())?;
                read
            } else {
                self.world(source, &mut loads, &haze, &imported, gaps.clone())?;
                (layers()?, survey()?)
            };
            // What an import had not written may be there the next time.
            let is_all_there = imported.as_ref().is_ok_and(|i| lock(i).gaps().is_empty());
            if let Some(key) = key.filter(|_| is_all_there) {
                self.kept.put(
                    key,
                    KeptLevel {
                        loads: Mutex::new(loads),
                        models,
                        facts,
                        survey,
                        haze,
                        gaps,
                        sky,
                        lit,
                        decals,
                        plants,
                        water,
                        imported,
                    },
                );
            }
            Ok(())
        })
    }

    /// A level this process has read: only its uploads are made again.
    fn again(&self, source: &MapSource, level: &KeptLevel) -> Result<(), String> {
        self.send(Step::Facts(Arc::clone(&level.facts)));
        self.send(Step::Camera(level.survey.camera));
        self.send(Step::Collision(Arc::clone(&level.survey.collision)));
        let mut loads = lock(&level.loads);
        let sketches: Vec<_> = loads.iter().map(NativeLoad::sketched).collect();
        self.sketch("the kept textures' upload", &sketches);
        drop(sketches);
        self.objects(&level.models);
        self.send(Step::Sky(level.sky.clone()));
        self.send(Step::Lit(level.lit.clone()));
        self.send(Step::Decals(level.decals.clone()));
        self.send(Step::Plants(level.plants.clone()));
        self.send(Step::Water(level.water.clone()));
        self.send(Step::Imported(level.imported.clone()));
        self.world(source, &mut loads, &level.haze, &level.imported, level.gaps.clone())
    }

    fn facts(&self, source: &MapSource) -> Result<(Arc<Facts>, OpeningPoses), String> {
        let mut placed = self.timed("the placements", || sketch::Placed::read(source))?;
        let mut gaps = Vec::new();
        for found in named(source, &self.open.objects)? {
            match found {
                Ok(object) => placed.objects.push(object),
                Err(why) => gaps.push(why),
            }
        }
        let atmosphere = self
            .timed("the sun and fog", || sketch::atmosphere(source))
            .map_err(|why| gaps.push(format!("the sky's sun and fog: {why}")))
            .ok();
        let uniforms = atmosphere
            .as_ref()
            .map_or(AtmosphereUniforms::NONE, AtmosphereUniforms::of);
        let facts = Arc::new(Facts {
            markers: Arc::new(placed.markers),
            fog: uniforms.view_fog,
            haze: uniforms.screen_sky,
            sun: atmosphere
                .as_ref()
                .and_then(|a| a.sun)
                .map(|sun| sun.direction),
            sunlight: atmosphere.and_then(|a| a.sun).map(|sun| sun.light()),
            gaps,
            objects: placed.objects,
        });
        self.send(Step::Facts(Arc::clone(&facts)));
        Ok((facts, placed.opening))
    }

    /// Fails once another level, or this one again, is asked for.
    fn current(&self) -> Result<(), String> {
        self.is_current().then_some(()).ok_or_else(|| SUPERSEDED.to_owned())
    }

    /// The opening camera and the collision, each sent when it is worked
    /// out. With no structure to read the camera frames the placements.
    fn survey(&self, source: &MapSource, markers: &[Marker], poses: OpeningPoses) -> Result<Survey, String> {
        background::load_current();
        let current = || self.current();
        let mut open = source.open().ok();
        let parts = self.timed("the structure, for the camera and collision", || {
            let map = open.as_mut()?;
            let mut raw = RawFiles::open(source).ok()?;
            geometry::world_parts_for_open(map, &mut raw).ok()
        });
        let (lit, leaves) = parts.unwrap_or_default();
        let parts = lit.parts;
        drop(lit.lightmaps);
        current()?;
        let (world, mut index) = self.timed("the structure index", || {
            let world = geometry::opaque_triangles(&parts);
            let index = RenderIndex::new(&world, leaves);
            (world, index)
        });
        current()?;
        let camera = self.timed("the opening camera", || {
            poses.choose(&mut index, &world, markers, None, FRAME_ASPECT)
        });
        self.send(Step::Camera(camera));
        current()?;
        let collision = self.timed("the collision", || {
            let map = open.as_mut()?;
            let bsps = geometry::scenario_bsps(map).unwrap_or_default();
            let mut read = CollisionRead::new(index, Arc::new(world), parts, bsps);
            while self.is_current() {
                if let Some(level) = read.step(map) { return Some(level); }
            }
            None
        });
        current()?;
        let collision = Arc::new(collision.unwrap_or_default());
        self.send(Step::Collision(Arc::clone(&collision)));
        Ok(Survey { camera, collision })
    }
}

/// Which bytes a level was read from.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    map: PathBuf,
    region: Option<(u64, u64)>,
    shared: Option<PathBuf>,
    /// The store image's hash.
    store: Option<String>,
    /// The size and time of a map that is a file.
    file: Option<(u64, SystemTime)>,
    /// The objects read besides its own.
    objects: Vec<String>,
}

impl Key {
    /// None for an edited copy, which is read once.
    fn of(open: &OpenParams) -> Option<Self> {
        if open.keep {
            return None;
        }
        let store = open.store.as_ref().map(|store| store.hash.clone());
        let file = match store {
            Some(_) => None,
            None => {
                let file = std::fs::metadata(&open.map).ok()?;
                Some((file.len(), file.modified().ok()?))
            }
        };
        Some(Self {
            map: open.map.clone(),
            region: open.region,
            shared: open.shared.clone(),
            store,
            file,
            objects: open.objects.clone(),
        })
    }
}

struct KeptLevel {
    loads: Mutex<Vec<NativeLoad>>,
    models: Arc<NativeModels>,
    facts: Arc<Facts>,
    survey: Survey,
    haze: Haze,
    gaps: Vec<String>,
    sky: Part<Sky>,
    lit: Part<Lit>,
    decals: Part<Decals>,
    plants: Part<Plants>,
    water: Part<Water>,
    imported: Part<Imported>,
}

/// A shape by its base maps. One with none at all, which only another game's
/// materials make, is grey in its lightmap until those are read.
fn sketched(shape: &Shape, images: &HashMap<map::TagId, native_render::gpu::Image>) -> NativeLoad {
    if shape.base_bitmaps().is_empty() {
        return shape.plain_sketch(images);
    }
    shape.sketch(images)
}

/// The last levels read, decoded and compiled, so opening one again costs
/// its upload.
#[derive(Default)]
pub struct Kept(Mutex<Vec<(Key, Arc<KeptLevel>)>>);

/// The open level and the one before it.
const KEPT: usize = 2;

/// The most this process holds with levels kept while it reads another one. A
/// mission of Halo 3 takes as much by itself.
const ROOM: u64 = 4 << 30;

impl Kept {
    pub fn count(&self) -> usize {
        lock(&self.0).len()
    }

    /// Lets go of every level. What is on show has its own.
    pub fn clear(&self) {
        let levels = std::mem::take(&mut *lock(&self.0));
        // Dropped with the list open to the next read.
        drop(levels);
    }

    /// Lets go of every level before another is read, when this process holds
    /// more than [`ROOM`]. Whether it did.
    fn make_room(&self, holds: Option<u64>) -> bool {
        let is_full = holds.is_some_and(|bytes| bytes > ROOM) && self.count() > 0;
        if is_full {
            self.clear();
        }
        is_full
    }

    fn get(&self, key: &Key) -> Option<Arc<KeptLevel>> {
        let mut levels = lock(&self.0);
        let at = levels.iter().position(|(k, _)| k == key)?;
        let level = levels.remove(at);
        levels.push(level);
        levels.last().map(|(_, level)| Arc::clone(level))
    }

    fn put(&self, key: Key, level: KeptLevel) {
        let mut levels = lock(&self.0);
        levels.retain(|(k, _)| *k != key);
        levels.push((key, Arc::new(level)));
        if levels.len() > KEPT {
            levels.remove(0);
        }
    }
}

/// The tags `names` say, each `group:path`, or that the map has none such.
fn named(source: &MapSource, names: &[String]) -> Result<Vec<Result<map::TagId, String>>, String> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let map = source.open().map_err(|e| e.to_string())?;
    let find = |name: &String| {
        let (group, path) = name.split_once(':').unwrap_or_default();
        let is_it = |tag: &&map::Tag| {
            let own = tag.name.as_deref();
            tag.group.0 == *group.as_bytes() && own.is_some_and(|n| n.eq_ignore_ascii_case(path))
        };
        let tag = map.tags().iter().find(is_it);
        tag.map(|tag| tag.id)
            .ok_or_else(|| format!("object {name}: the level does not have it"))
    };
    Ok(names.iter().map(find).collect())
}

/// The executable's tables the materials, the sky and the objects are read
/// with, and what is missing of them. Each is one part of the picture: the
/// rest draws without it.
pub fn tables(open: &OpenParams) -> (Option<ScenePalette>, Tables, Vec<String>) {
    let read = executable(open);
    let parsed = read.as_ref().map_err(Clone::clone).and_then(|bytes| {
        let xbe = xbe::Xbe::parse(bytes).map_err(|e| e.to_string())?;
        Ok((bytes, xbe))
    });
    let (bytes, xbe) = match parsed {
        Ok(parsed) => parsed,
        Err(why) => {
            let gap = format!("the executable's tables: {why}");
            return (None, Tables::missing(&why), vec![gap]);
        }
    };
    let mut gaps = Vec::new();
    if let Err(why) = native_view::install_wave_tables(&xbe) {
        gaps.push(format!("wave tables: {why}"));
    }
    let palette = ScenePalette::read(&xbe)
        .map_err(|why| gaps.push(format!("scene palette: {why}")))
        .ok();
    let tables = Tables::read(bytes, &xbe, palette.as_ref());
    (palette, tables, gaps)
}

/// Where the level's bytes are read. A store image is taken only when it is
/// the one the client named.
pub fn source(open: &OpenParams) -> Result<MapSource, String> {
    let source = MapSource::region(&open.map, open.region).with_shared(open.shared.clone());
    let Some(store) = &open.store else {
        return Ok(source);
    };
    let file = match store.image.clone() {
        Some(ImageAt { skeleton, extents }) => {
            StoreFile::open_image(&store.map, ImageFiles { skeleton, extents }, store.root.join("raw"))
        }
        None => StoreFile::open(&store.root, &store.map),
    }
    .map_err(|e| e.to_string())?;
    if file.file_hash() != store.hash {
        return Err(format!(
            "the store's {} is not the image that is open in Studio",
            store.map
        ));
    }
    Ok(source.with_store(file))
}

/// The `default.xbe` of the first disc that has one.
fn executable(open: &OpenParams) -> Result<Vec<u8>, String> {
    let mut whys = Vec::new();
    for disc in &open.discs {
        match executable_of(disc) {
            Ok(bytes) => return Ok(bytes),
            Err(why) => whys.push(why),
        }
    }
    Err(if whys.is_empty() {
        "no disc was given".into()
    } else {
        whys.join("; ")
    })
}

/// The `default.xbe` of `disc`: the file itself, an extracted disc's folder
/// or its `maps`, or a disc image.
fn executable_of(disc: &Path) -> Result<Vec<u8>, String> {
    let is_xbe = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xbe"));
    let within = |dir: &Path| {
        std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.is_file()
                    && p.file_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case("default.xbe"))
            })
    };
    let found = if disc.is_file() && is_xbe(disc) {
        Some(disc.to_owned())
    } else if disc.is_dir() {
        within(disc).or_else(|| disc.parent().and_then(within))
    } else {
        None
    };
    match found {
        Some(p) => std::fs::read(&p).map_err(|e| format!("reading {}: {e}", p.display())),
        None if disc.is_dir() => Err(format!("no default.xbe in {}", disc.display())),
        None => editor_core::MapSource::open(disc)
            .and_then(|s| s.executable())
            .map(|(_, bytes)| bytes)
            .map_err(|e| format!("{e:#}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::StoreAt;
    use tags::repo::skeleton::{Extents, Skeleton};

    /// A level built from the store (an imported Halo 1 or Halo 3 level) has
    /// no files of its own among the store's maps: it is read from the two
    /// files of its image, and another image there is refused.
    #[test]
    fn a_level_built_from_the_store_is_read_from_its_image() {
        let dir = std::env::temp_dir().join(format!("level-view-image-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bytes = scenario_edit::fixture::fixture();
        let len = bytes.len() as u64;
        let table = Extents { file: "a".repeat(64), len, extents: Vec::new() };
        let skeleton = Skeleton { len, ranges: vec![(0, len)], bytes: bytes.clone() };
        let image = ImageAt { skeleton: dir.join("level.img"), extents: dir.join("level.extents") };
        std::fs::write(&image.skeleton, skeleton.encode().unwrap()).unwrap();
        std::fs::write(&image.extents, table.to_text()).unwrap();
        let mut open = OpenParams {
            name: "halo1_fixture".into(),
            map: dir.join("disc.iso"),
            region: None,
            store: Some(StoreAt { root: dir.join("tags"), map: "halo1_fixture".into(), hash: table.file, image: Some(image) }),
            shared: None,
            discs: Vec::new(),
            bakes: None,
            data: None,
            custom: false,
            objects: Vec::new(),
            keep: false,
        };
        let read = source(&open).unwrap();
        assert_eq!(read.store_name(), Some("halo1_fixture"));
        assert_eq!(read.read_base().unwrap()[..], bytes[..]);
        assert!(read.store_image().is_some(), "a second process is told the same files");

        open.store.as_mut().unwrap().hash = "b".repeat(64);
        assert!(source(&open).unwrap_err().contains("not the image that is open"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A read's steps in order, by name.
    fn steps(
        ctx: &gfx::GfxContext,
        shared: &Arc<Shared>,
        kept: &Arc<Kept>,
        open: &OpenParams,
    ) -> Vec<&'static str> {
        let serial = shared.open(open.clone()).unwrap();
        start(
            ctx.clone(),
            Arc::clone(shared),
            Arc::clone(kept),
            serial,
            open.clone(),
        )
        .iter()
        .map(|step| match step.unwrap() {
            Step::Facts(_) => "facts",
            Step::Camera(_) => "camera",
            Step::Collision(_) => "collision",
            Step::Objects(_) => "objects",
            Step::Sketch(_) => "sketch",
            Step::World { .. } => "world",
            Step::Sky(_) => "sky",
            Step::Lit(_) => "lit",
            Step::Decals(_) => "decals",
            Step::Plants(_) => "plants",
            Step::Water(_) => "water",
            Step::Imported(_) => "imported",
        })
        .collect()
    }

    /// A picture comes before anything it can do without, the game's world
    /// is the last of them, an edited copy shows no sketch and comes whole,
    /// and a level opened again is not read again.
    #[test]
    fn the_pictures_come_in_order() {
        let ctx = match gfx::GfxContext::headless() {
            Ok(ctx) => ctx,
            Err(why) => return eprintln!("SKIPPED (no GPU adapter, not a pass): {why:?}"),
        };
        let map = std::env::temp_dir().join(format!("level-view-order-{}", std::process::id()));
        std::fs::write(&map, scenario_edit::fixture::fixture_with_textured_bsp()).unwrap();
        let open = OpenParams {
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
        };
        let (shared, kept) = (Arc::new(Shared::default()), Arc::new(Kept::default()));
        // The imported world is read beside all the rest: it may come at any
        // time before the world does.
        let without_imported = |mut all: Vec<&'static str>| {
            let at = all.iter().position(|s| *s == "imported").expect("the imported world is told of");
            assert!(at + 1 < all.len(), "the world leaves its place empty: {all:?}");
            all.remove(at);
            all
        };
        let first = without_imported(steps(&ctx, &shared, &kept, &open));
        // The facts come from a thread of their own, and what is worked out
        // from the structure from another after it.
        let beside = ["facts", "camera", "collision"];
        let (beside_it, pictures): (Vec<_>, Vec<_>) =
            first.iter().copied().partition(|s| beside.contains(s));
        assert_eq!(beside_it, beside, "{first:?}");
        assert_eq!(pictures[..3], ["sketch", "sketch", "objects"], "{first:?}");
        for layer in ["sky", "lit", "decals", "plants", "water"] {
            assert_eq!(
                first.iter().filter(|s| **s == layer).count(),
                1,
                "{first:?}"
            );
        }
        assert_eq!(first.iter().filter(|s| **s == "world").count(), 1);
        assert_eq!(first.last(), Some(&"world"), "{first:?}");
        // The last sketch is left out when the world is there before it.
        let sketches = first.iter().filter(|s| **s == "sketch").count();
        assert!((2..=3).contains(&sketches), "{first:?}");

        let again = without_imported(steps(&ctx, &shared, &kept, &open));
        assert!(!kept.make_room(None) && !kept.make_room(Some(ROOM)) && kept.count() == 1, "there is room beside it");
        let drawn = [
            "sketch", "objects", "sky", "lit", "decals", "plants", "water", "world",
        ];
        assert_eq!(again, [&beside[..], &drawn].concat());

        let copy = OpenParams { keep: true, ..open };
        let mut edited = without_imported(steps(&ctx, &shared, &kept, &copy));
        assert_eq!(edited.len(), 10, "{edited:?}");
        assert!(kept.make_room(Some(ROOM + 1)) && kept.count() == 0, "a large one goes before another is read");
        // All of it is there before the world is.
        assert_eq!((edited[0], edited[9]), ("facts", "world"), "{edited:?}");
        edited[1..9].sort_unstable();
        assert_eq!(
            edited[1..9],
            [
                "camera",
                "collision",
                "decals",
                "lit",
                "objects",
                "plants",
                "sky",
                "water"
            ]
        );
        std::fs::remove_file(&map).unwrap();
    }

    #[test]
    fn an_object_is_named_by_its_group_and_path() {
        let file = std::env::temp_dir().join(format!("level-view-named-{}", std::process::id()));
        std::fs::write(&file, scenario_edit::fixture::fixture_with_textured_bsp()).unwrap();
        let names = [
            r"itmc:objects\test\Spare_kit",
            r"scen:objects\test\spare_kit",
            "itmc",
        ];
        let found = named(&MapSource::file(&file), &names.map(String::from)).unwrap();
        assert!(found[0].is_ok(), "{found:?}");
        assert!(found[1].as_ref().unwrap_err().contains("does not have it"));
        assert!(found[2].is_err());
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_folder_with_no_executable_says_so() {
        let dir = std::env::temp_dir().join(format!("level-view-no-xbe-{}", std::process::id()));
        let maps = dir.join("disc").join("maps");
        std::fs::create_dir_all(&maps).unwrap();
        assert!(executable_of(&maps).unwrap_err().contains("no default.xbe"));
        std::fs::write(dir.join("disc").join("Default.xbe"), b"xbe").unwrap();
        assert_eq!(
            executable_of(&maps).unwrap(),
            b"xbe",
            "a maps folder reads the disc's above it"
        );
        assert_eq!(executable_of(&dir.join("disc")).unwrap(), b"xbe");
        let _ = std::fs::remove_dir_all(dir);
    }
}
