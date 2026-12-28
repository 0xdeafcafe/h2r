//! A level the stage stands in, read by level-view's reader and drawn with
//! the film's people in it.

use std::sync::{Arc, Mutex};

use film_stage::math::{Frame, Vec3};
use film_stage::{Solid, View, What};
use level_frame::SharedScene;
use level_picture::{Level, LevelLook, LevelPicture};
use level_view::read::{self, Facts, Kept, Step, Steps};
use level_view::scene::{Lit, Part};
use level_view::state::Shared;
use level_view::wire::OpenParams;
use native_render::HostedFrame;
use scenario_edit::collision_view::LevelCollision;
use scenario_edit::geometry::Camera;
use scenario_edit::render::{SharedWorlds, lock};

pub struct Place {
    pub map: String,
    steps: Option<Steps>,
    _shared: Arc<Shared>,
    picture: LevelPicture,
    facts: Option<Arc<Facts>>,
    collision: Option<Arc<LevelCollision>>,
    /// The world, and whether it is the game's own and not a sketch of it.
    worlds: Option<(SharedWorlds, bool)>,
    lit: Option<Arc<Mutex<Lit>>>,
    sky: Option<Arc<Mutex<level_view::scene::Sky>>>,
    decals: Option<SharedScene>,
    plants: Option<Arc<Mutex<level_view::plants::Plants>>>,
    water: Option<Arc<Mutex<level_view::water::Water>>>,
    fog: Option<SharedScene>,
    /// The view the level opens on.
    opening: Option<Camera>,
    placed: bool,
    failed: Option<String>,
    gaps: Vec<String>,
    ground: Option<(Vec3, f32, Solid)>,
}

impl Place {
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
            facts: None,
            collision: None,
            worlds: None,
            lit: None,
            sky: None,
            decals: None,
            plants: None,
            water: None,
            fog: None,
            opening: None,
            placed: false,
            failed: None,
            gaps: Vec::new(),
            ground: None,
        })
    }

    fn part<T>(&mut self, what: &str, part: Part<T>) -> Option<Arc<Mutex<T>>> {
        part.map_err(|why| self.gaps.push(format!("{}: its {what}: {why}", self.map))).ok()
    }

    /// Takes in what the reader has done.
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
                    self.facts = Some(facts);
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
            }
        }
        if let (false, Some(lit), Some(facts)) = (self.placed, &self.lit, &self.facts) {
            lock(lit).place(&facts.markers);
            self.placed = true;
        }
    }

    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    pub fn gaps(&self) -> &[String] {
        &self.gaps
    }

    pub fn is_reading(&self) -> bool {
        self.steps.is_some()
    }

    pub fn is_compiling(&self) -> bool {
        self.lit.as_ref().is_some_and(|l| lock(l).is_compiling())
            || self.sky.as_ref().is_some_and(|s| lock(s).is_compiling())
            || self.plants.as_ref().is_some_and(|p| lock(p).is_compiling())
            || gfx::compile::Compiler::global().queued() > 0
    }

    pub fn lit(&self) -> Option<&Arc<Mutex<Lit>>> {
        self.lit.as_ref()
    }

    /// The floor in the middle of the view the level opens on, and the way a
    /// stage there is turned to have that view before it. None until both
    /// are read.
    pub fn opening(&self) -> Option<Result<(Vec3, f32), String>> {
        let (camera, collision) = (self.opening.as_ref()?, self.collision.as_ref()?);
        let faces = collision.surfaces.iter().flat_map(|s| s.triangles()).collect();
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
        let faces = self.collision.as_ref()?.surfaces.iter().flat_map(|s| s.triangles());
        let solid = Solid::new(What::Ground, faces.map(|t| t.map(|p| stage.within(p))).collect());
        self.ground = Some((at, facing, solid.clone()));
        Some(solid)
    }

    /// The level with `cast` in it from `camera`; none before there is any
    /// of its world.
    pub fn draw(&mut self, ctx: &gfx::GfxContext, camera: frame_types::RenderCamera, cast: SharedScene, seconds: f64, size: [u32; 2]) -> Option<HostedFrame> {
        let (worlds, _) = self.worlds.as_ref()?;
        if let Some(lit) = &self.lit {
            lock(lit).at(Some(seconds));
        }
        if let Some(sky) = &self.sky {
            lock(sky).at(Some(seconds));
        }
        if let Some(water) = &self.water {
            let mut water = lock(water);
            water.at(Some(seconds));
            water.take_from(&mut lock(worlds));
        }
        let own = [
            self.decals.clone(),
            self.plants.clone().map(|p| p as SharedScene),
            self.lit.clone().map(|l| l as SharedScene),
            Some(cast),
            self.sky.clone().map(|s| s as SharedScene),
            self.water.clone().map(|w| w as SharedScene),
            self.fog.clone(),
        ];
        let facts = self.facts.as_deref();
        let look = LevelLook { tag_sun: facts.and_then(|f| f.sun), ..LevelLook::default() };
        let level = Level {
            worlds,
            objects: None,
            collision: self.collision.as_deref(),
            fog: facts.map_or(frame_scene::ViewFog::NONE, |f| f.fog),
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
