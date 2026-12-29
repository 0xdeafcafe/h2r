//! A level the stage stands in, read by level-view's reader and drawn with
//! the film's people in it.

use std::sync::{Arc, Mutex};

use film_stage::math::{Frame, Vec3};
use film_stage::{Solid, View, What};
use level_frame::SharedScene;
use level_picture::{Level, LevelLook, LevelPicture};
#[cfg(feature = "levels")]
use level_view::read::{self, Kept, Step, Steps};
use level_view::scene::Lit;
#[cfg(feature = "levels")]
use level_view::scene::Part;
#[cfg(feature = "levels")]
use level_view::state::Shared;
#[cfg(feature = "levels")]
use level_view::wire::OpenParams;
use native_render::HostedFrame;
#[cfg(feature = "levels")]
use scenario_edit::collision_view::LevelCollision;
use scenario_edit::geometry::Camera;
#[cfg(feature = "levels")]
use scenario_edit::geometry::Marker;
use scenario_edit::render::{SharedWorlds, lock};

pub struct Place {
    pub map: String,
    #[cfg(feature = "levels")]
    steps: Option<Steps>,
    #[cfg(feature = "levels")]
    _shared: Arc<Shared>,
    /// More of it is on its way.
    #[cfg(not(feature = "levels"))]
    reading: bool,
    picture: LevelPicture,
    /// The placements that stand in it until they are put there.
    #[cfg(feature = "levels")]
    markers: Option<Arc<Vec<Marker>>>,
    view_fog: frame_scene::ViewFog,
    sun: Option<Vec3>,
    #[cfg(not(feature = "levels"))]
    faces: Option<Arc<[[Vec3; 3]]>>,
    #[cfg(feature = "levels")]
    collision: Option<Arc<LevelCollision>>,
    /// The world, and whether it is the game's own and not a sketch of it.
    worlds: Option<(SharedWorlds, bool)>,
    lit: Option<Arc<Mutex<Lit>>>,
    sky: Option<Arc<Mutex<level_view::scene::Sky>>>,
    decals: Option<SharedScene>,
    #[cfg(feature = "levels")]
    plants: Option<Arc<Mutex<level_view::plants::Plants>>>,
    #[cfg(not(feature = "levels"))]
    plants: Option<SharedScene>,
    #[cfg(feature = "levels")]
    water: Option<Arc<Mutex<level_view::water::Water>>>,
    #[cfg(feature = "levels")]
    imported: Option<Arc<Mutex<level_view::imported::Imported>>>,
    fog: Option<SharedScene>,
    /// The view the level opens on.
    opening: Option<Camera>,
    #[cfg(feature = "levels")]
    placed: bool,
    failed: Option<String>,
    gaps: Vec<String>,
    ground: Option<(Vec3, f32, Solid)>,
}

impl Place {
    #[cfg(feature = "levels")]
    pub fn open(ctx: &gfx::GfxContext, open: OpenParams) -> Result<Self, String> {
        let shared = Arc::new(Shared::default());
        let map = open.name.clone();
        let serial = shared.open(open.clone()).map_err(|e| e.message)?;
        let steps = read::start(ctx.clone(), Arc::clone(&shared), Arc::new(Kept::default()), serial, open);
        Ok(Self {
            map,
            steps: Some(steps),
            _shared: shared,
            picture: LevelPicture::default(),
            markers: None,
            view_fog: frame_scene::ViewFog::NONE,
            sun: None,
            collision: None,
            worlds: None,
            lit: None,
            sky: None,
            decals: None,
            plants: None,
            water: None,
            imported: None,
            fog: None,
            opening: None,
            placed: false,
            failed: None,
            gaps: Vec::new(),
            ground: None,
        })
    }

    #[cfg(feature = "levels")]
    fn part<T>(&mut self, what: &str, part: Part<T>) -> Option<Arc<Mutex<T>>> {
        part.map_err(|why| self.gaps.push(format!("{}: its {what}: {why}", self.map))).ok()
    }

    /// What the page has of the level `map`.
    #[cfg(not(feature = "levels"))]
    pub fn given(map: &str, given: Result<crate::page::Behind, String>) -> Self {
        let (b, failed) = match given {
            Ok(b) => (b, None),
            Err(why) => (crate::page::Behind::default(), Some(why)),
        };
        Self {
            map: map.to_owned(),
            reading: b.reading,
            picture: LevelPicture::default(),
            view_fog: b.fog,
            sun: b.sun,
            faces: b.faces,
            worlds: b.worlds.map(|w| (w, true)),
            lit: b.lit,
            sky: b.sky,
            decals: b.decals,
            plants: b.plants,
            fog: b.haze,
            opening: b.opening,
            failed,
            gaps: b.gaps,
            ground: None,
        }
    }

    /// The same level as it is read now, in the renderer it has.
    #[cfg(not(feature = "levels"))]
    pub fn take(&mut self, given: Result<crate::page::Behind, String>) {
        let now = Self::given(&self.map, given);
        let was = std::mem::replace(self, now);
        self.picture = was.picture;
        let same = match (&was.faces, &self.faces) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        self.ground = was.ground.filter(|_| same);
    }

    #[cfg(not(feature = "levels"))]
    pub fn poll(&mut self) {}

    /// Takes in what the reader has done.
    #[cfg(feature = "levels")]
    pub fn poll(&mut self) {
        while let Some(steps) = &self.steps {
            let step = match steps.try_recv() {
                Ok(Ok(step)) => step,
                Ok(Err(why)) => {
                    self.failed = Some(format!("{}: {why}", self.map));
                    self.steps = None;
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.steps = None;
                    if self.worlds.is_none() && self.failed.is_none() {
                        self.failed = Some(format!("{}: its reader stopped before it had the level", self.map));
                    }
                    break;
                }
            };
            match step {
                Step::Facts(facts) => {
                    self.gaps.extend(facts.gaps.iter().map(|g| format!("{}: {g}", self.map)));
                    (self.markers, self.view_fog, self.sun) = (Some(Arc::clone(&facts.markers)), facts.fog, facts.sun);
                }
                Step::Collision(collision) => self.collision = Some(collision),
                Step::Camera(camera) => self.opening = Some(camera),
                Step::Objects(_) => {}
                Step::Sketch(worlds) => self.worlds = Some((worlds, false)),
                Step::World { worlds, fog, gaps } => {
                    self.worlds = Some((worlds, true));
                    self.fog = self.part("fog", fog).map(|f| f as SharedScene);
                    self.gaps.extend(gaps.into_iter().map(|g| format!("{}: {g}", self.map)));
                }
                Step::Sky(sky) => self.sky = self.part("sky", sky),
                Step::Lit(lit) => self.lit = self.part("objects", lit),
                Step::Decals(decals) => self.decals = self.part("decals", decals).map(|d| d as SharedScene),
                Step::Plants(plants) => self.plants = self.part("plants", plants),
                Step::Water(water) => self.water = self.part("water", water),
                Step::Imported(imported) => {
                    self.imported = self.part("imported world", imported);
                    let gaps = self.imported.as_ref().map(|i| lock(i).gaps()).unwrap_or_default();
                    self.gaps.extend(gaps.into_iter().map(|g| format!("{}: {g}", self.map)));
                }
            }
        }
        if let (false, Some(lit), Some(markers)) = (self.placed, &self.lit, &self.markers) {
            lock(lit).place(markers);
            self.placed = true;
        }
    }

    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    pub fn gaps(&self) -> &[String] {
        &self.gaps
    }

    #[cfg(feature = "levels")]
    pub fn is_reading(&self) -> bool {
        self.steps.is_some()
    }

    #[cfg(not(feature = "levels"))]
    pub fn is_reading(&self) -> bool {
        self.reading
    }

    #[cfg(feature = "levels")]
    fn faces(&self) -> Option<Vec<[Vec3; 3]>> {
        Some(self.collision.as_ref()?.surfaces.iter().flat_map(|s| s.triangles()).collect())
    }

    #[cfg(not(feature = "levels"))]
    fn faces(&self) -> Option<Vec<[Vec3; 3]>> {
        Some(self.faces.as_ref()?.to_vec())
    }

    #[cfg(feature = "levels")]
    fn plants_compile(&self) -> bool {
        self.plants.as_ref().is_some_and(|p| lock(p).is_compiling())
    }

    /// A page keeps drawing while they do, by the frame's own report.
    #[cfg(not(feature = "levels"))]
    fn plants_compile(&self) -> bool {
        false
    }

    pub fn is_compiling(&self) -> bool {
        self.lit.as_ref().is_some_and(|l| lock(l).is_compiling())
            || self.sky.as_ref().is_some_and(|s| lock(s).is_compiling())
            || self.plants_compile()
            || gfx::compile::Compiler::global().queued() > 0
    }

    pub fn lit(&self) -> Option<&Arc<Mutex<Lit>>> {
        self.lit.as_ref()
    }

    /// The floor in the middle of the view the level opens on, and the way a
    /// stage there is turned to have that view before it. None until both
    /// are read.
    pub fn opening(&self) -> Option<Result<(Vec3, f32), String>> {
        let (camera, faces) = (self.opening.as_ref()?, self.faces()?);
        let level = film_stage::Bodies { solids: vec![Solid::new(What::Ground, faces)], floor: false };
        let ahead = camera.forward();
        let view = View { eye: camera.eye(), axes: film_stage::math::facing(ahead), fov_y: camera.fov_y, aspect: 1.0 };
        // Below the middle: a view that opens on the sky has floor there.
        let place = [0.5, 0.6, 0.7, 0.8, 0.9].into_iter().find_map(|y| level.stand(&view, [0.5, y], None));
        let facing = ahead[1].atan2(ahead[0]).to_degrees() - 90.0;
        Some(place.map(|hit| (hit.place, facing)).ok_or_else(|| format!("{}: no floor in the view it opens on", self.map)))
    }

    /// The level's faces on the stage that stands at `at` in it, for the
    /// mouse.
    pub fn ground(&mut self, at: Vec3, facing: f32) -> Option<Solid> {
        if let Some((a, f, solid)) = &self.ground
            && (*a, *f) == (at, facing)
        {
            return Some(solid.clone());
        }
        let stage = Frame::standing(at, facing, [0.0; 2], 1.0);
        let faces = self.faces()?;
        let solid = Solid::new(What::Ground, faces.into_iter().map(|t| t.map(|p| stage.within(p))).collect());
        self.ground = Some((at, facing, solid.clone()));
        Some(solid)
    }

    /// The level with `cast` in it from `camera`; none before there is any
    /// of its world.
    pub fn draw(&mut self, ctx: &gfx::GfxContext, camera: frame_types::RenderCamera, cast: SharedScene, seconds: f64, size: [u32; 2]) -> Option<HostedFrame> {
        #[cfg_attr(not(feature = "levels"), allow(unused_variables))]
        let (worlds, whole) = self.worlds.as_ref()?;
        if let Some(lit) = &self.lit {
            lock(lit).at(Some(seconds));
        }
        if let Some(sky) = &self.sky {
            lock(sky).at(Some(seconds));
        }
        #[cfg(feature = "levels")]
        if let Some(water) = &self.water {
            let mut water = lock(water);
            water.at(Some(seconds));
            water.take_from(&mut lock(worlds));
        }
        #[cfg(feature = "levels")]
        if let Some(imported) = &self.imported {
            lock(imported).at(Some(seconds));
        }
        let own = [
            #[cfg(feature = "levels")]
            self.imported.clone().filter(|_| *whole).map(|i| i as SharedScene),
            self.decals.clone(),
            self.plants.clone().map(|p| p as SharedScene),
            self.lit.clone().map(|l| l as SharedScene),
            Some(cast),
            self.sky.clone().map(|s| s as SharedScene),
            #[cfg(feature = "levels")]
            self.imported.clone().filter(|_| *whole).map(|i| Arc::new(Mutex::new(level_view::imported::Over(i))) as SharedScene),
            #[cfg(feature = "levels")]
            self.water.clone().map(|w| w as SharedScene),
            self.fog.clone(),
        ];
        let look = LevelLook { tag_sun: self.sun, ..LevelLook::default() };
        let level = Level {
            worlds,
            objects: None,
            #[cfg(feature = "levels")]
            collision: self.collision.as_deref(),
            // It is for a look a film does not have.
            #[cfg(not(feature = "levels"))]
            collision: None,
            fog: self.view_fog,
            camera,
            dressing: None,
            air: None,
            mist: None,
            falling: None,
            scene: own.into_iter().flatten().collect(),
        };
        Some(self.picture.draw(ctx, level, &look, size).frame)
    }
}
