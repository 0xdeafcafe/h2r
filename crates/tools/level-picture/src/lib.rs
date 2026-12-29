//! One frame of an open level, drawn by `native_render::Renderer` with no
//! game (docs/apps/studio/level-view.md): what Studio's viewport, the
//! `level-view` process and the browser editor share.
//!
//! ```text
//!  LevelLook ──────────────┐
//!  Level: worlds, objects, ├─> LevelPicture::draw ─> LevelFrame ─> Renderer
//!   collision, fog, camera,│                                          │
//!   air and mist,          │                                          │
//!   the caller's layers ───┘                 Drawn: HostedFrame, gaps <┘
//! ```
//!
//! The caller reads the level and adds the stages of `level-objects` (the
//! sky model, the lit objects) as [`Level::scene`] layers: a tool crate may
//! not depend on an extension.

use std::sync::{Arc, Mutex};

use frame_scene::ViewFog;
use frame_types::RenderCamera;
pub use level_frame::Attached;
use level_frame::{LevelFrame, Look, Shared, SharedScene, share};
use native_render::mist::Volume;
use native_render::{HostedFrame, RenderOptions, Renderer};
use scenario_edit::collision_view::LevelCollision;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::{self, Lighting as View, NativeWorld};
use scenario_edit::render::{SharedObjects, SharedWorlds, Viewport, lock};
use sky_edit::Veils;

pub mod air;
mod bsp_mix;
mod bsps;
pub mod clouds;
pub mod dress;
pub mod layers;
mod look;
pub mod mist;

pub use look::{BspLook, LevelLook};

use air::AirLayer;
use dress::{DressStage, Dressing};
use layers::{NO_COLLISION_GAP, object_layer, subset_layers};

/// What a level lacks with no sky layer of the caller's.
pub const NO_SKY_GAP: &str = "sky model: it is not loaded";
/// What a level lacks with no layer of lit objects.
pub const NO_OBJECTS_GAP: &str =
    "lit objects and their shadows: they are not loaded; the model pass draws the objects";
/// What a level lacks with no layer of its own decals.
pub const NO_DECALS_GAP: &str = "decals: the level's own are not loaded";
/// What a level lacks with no layer of its decorators.
pub const NO_DECORATORS_GAP: &str = "decorators: the level's own are not loaded";
/// What a level lacks with no layer of its own water.
pub const NO_WATER_GAP: &str = "water: the level's own pools and lakes are not loaded";
/// What every level lacks here, each with its cause: the page's table
/// (docs/apps/studio/level-view.md, "What the renderer alone does not
/// draw").
pub const GAPS: &[&str] = &[
    "animated objects and cloth: the simulation poses them",
    "effects, particles and a level's own weather: the simulation spawns them",
    "dynamic lights: read from the game's memory",
    "open water: the sea round a level is drawn from the game's memory",
];

/// The level a frame is drawn of.
#[derive(Clone)]
pub struct Level<'a> {
    pub worlds: &'a SharedWorlds,
    /// The placed objects for the model pass; none when a layer of `scene`
    /// draws them.
    pub objects: Option<&'a SharedObjects>,
    /// What the Collision look draws in place of the world.
    pub collision: Option<&'a LevelCollision>,
    pub fog: ViewFog,
    pub camera: RenderCamera,
    /// What the map wears over it, in the Game look: a sky here stands in
    /// for the level's own, which the caller leaves out of `scene`.
    pub dressing: Option<Arc<Dressing>>,
    /// The map's own fog and mist, in the Game look, and how many seconds
    /// the mist has drifted. They stand in for `fog` and for a layer of the
    /// caller's that draws the level's, unless they say those draw the air
    /// (`Veils::air_is_drawn`); with none of either the air is clear.
    pub air: Option<(Arc<Veils>, f32)>,
    /// Its mists as volumes, in the Game look, and how many seconds they have
    /// drifted. Nothing of them is drawn under Retail, whose mist is a plane
    /// of `air`.
    pub mist: Option<(Vec<Volume>, f32)>,
    /// What falls in its air, and its lightning, in the Game look at the moment
    /// it says ([`native_render::falling::Level::at`]). Nothing of it is drawn
    /// under Retail.
    pub falling: Option<native_render::falling::Level>,
    /// The caller's own layers of the frame's scene.
    pub scene: Vec<SharedScene>,
}

/// A frame, and what is known of it.
pub struct Drawn {
    pub frame: HostedFrame,
    /// The stages it ran, in order.
    pub names: Vec<&'static str>,
    /// Whether the worlds drew the game's world programs
    /// (`level_world::GameWorldDraw`).
    pub game_world: bool,
    /// What of the level's own stages the renderer could not draw, each
    /// named.
    pub gaps: Vec<String>,
}

/// The renderer that draws a level, kept from frame to frame.
#[derive(Default)]
pub struct LevelPicture {
    /// Large, and moved about with the picture: a picture is handed from the
    /// thread that makes it to the one that shows it.
    renderer: Option<Box<Renderer>>,
    other: [Option<Box<LevelPicture>>; 2],
    mixer: bsp_mix::Mixer,
    pools: Option<bsps::Pools>,
    tick: u32,
    /// The collision stage, kept while the level's collision is the same
    /// (its address, its surface count and its changes) so its upload is made
    /// once.
    collision: Option<((usize, usize, u64, Vec<usize>), Shared)>,
    /// The dressing's stage, whose pipelines outlive a dressing.
    dress: Option<Arc<Mutex<DressStage>>>,
    /// The dressing whose sky the clouds are lit by.
    lit_by: Option<Arc<Dressing>>,
    /// The clouds of the last picture that had some.
    clouds: Option<sky_clouds::SkyClouds>,
    air: Option<Arc<Mutex<AirLayer>>>,
    /// Nobody looks at its frames ([`LevelPicture::out_of_sight`]).
    unseen: bool,
}

impl LevelPicture {
    /// Whether its frames only make ready what later ones draw with. They
    /// have no mist and no light of the map's own by right, and wait for no
    /// picture that has.
    pub fn out_of_sight(&mut self, unseen: bool) {
        self.unseen = unseen;
        for other in self.other.iter_mut().flatten() {
            other.out_of_sight(unseen);
        }
    }

    /// Makes the renderer before there is a level, for a caller whose first
    /// picture must not wait for it.
    pub fn prepare(&mut self, ctx: &gfx::GfxContext, size: [u32; 2]) {
        let [width, height] = Viewport::target_size(size);
        self.renderer(ctx, (width, height));
    }

    fn renderer(&mut self, ctx: &gfx::GfxContext, size: (u32, u32)) -> &mut Renderer {
        self.renderer
            .get_or_insert_with(|| Box::new(Renderer::with_options(ctx.clone(), size, RenderOptions::default())))
    }

    /// Another level is drawn next: nothing of the last one is kept.
    pub fn level_changed(&mut self) {
        self.other = Default::default();
        self.pools = None;
        self.collision = None;
        self.sky_changed();
    }

    /// Another sky model is drawn next: the clouds are lit by the last one
    /// until a frame draws it.
    pub fn sky_changed(&mut self) {
        for other in self.other.iter_mut().flatten() {
            other.sky_changed();
        }
        if let Some(renderer) = &mut self.renderer {
            renderer.set_hosted_sky(None);
        }
    }

    /// Has the clouds take their light from the sky of `under`. It is no stage
    /// of the sky model's, which they take it from by themselves.
    fn light_clouds(&mut self, ctx: &gfx::GfxContext, size: (u32, u32), under: Option<&Arc<Dressing>>) {
        let same = match (&self.lit_by, under) {
            (Some(had), Some(now)) => Arc::ptr_eq(had, now),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.lit_by = under.cloned();
        let faces = clouds::faces(under.and_then(|d| d.sky.as_ref()));
        self.renderer(ctx, size).set_hosted_sky(Some(&faces));
    }

    /// Draws `level` in `look` at `size` ([`Viewport::target_size`]).
    pub fn draw(
        &mut self,
        ctx: &gfx::GfxContext,
        level: Level<'_>,
        look: &LevelLook,
        size: [u32; 2],
    ) -> Drawn {
        self.draw_parts(ctx, level, look, size, |_| {})
    }

    fn draw_subset(
        &mut self,
        ctx: &gfx::GfxContext,
        level: Level<'_>,
        look: &LevelLook,
        size: [u32; 2],
        subset: &[usize],
    ) -> Drawn {
        let [width, height] = Viewport::target_size(size);
        let Level {
            worlds,
            objects,
            collision,
            fog,
            camera,
            dressing,
            air,
            mist,
            falling,
            mut scene,
        } = level;
        let dressing = dressing.map(|d| bsps::Pools::select(&mut self.pools, d, collision, subset));
        let dressing = dressing.filter(|d| {
            (look.view == View::Game || !subset.is_empty() && look.view == View::Flat) && !d.is_empty()
        });
        let air = air.filter(|_| look.view == View::Game);
        // The map's own is laid over the finished picture.
        let own_air = air.as_ref().is_some_and(|(veils, _)| !veils.air_is_drawn);
        let fog = if own_air { ViewFog::NONE } else { fog };
        if let Some((veils, seconds)) = air.filter(|_| look.fog) {
            let layer = self.air.get_or_insert_with(Arc::default);
            lock(layer).wear(&veils, seconds);
            scene.push(Arc::clone(layer) as SharedScene);
        }
        // Each world names its own gap for the look (`NativeWorld::gap`).
        let mut gaps = Vec::new();
        for world in lock(worlds).iter_mut() {
            world.set_transparent_geometry(look.transparent);
            world.set_lighting(look.view);
            gaps.extend(world.gap().map(|g| format!("world: {g}")));
        }

        let mut opaque: Vec<Shared> = Vec::new();
        let mut after_lights: Vec<Shared> = Vec::new();
        if look.world {
            if look.view.draws_world() {
                // An unread structure can leave a hole in the upload.
                let mut indices = Vec::new();
                if !subset.is_empty() {
                    let uploaded = lock(worlds);
                    for (i, world) in uploaded.iter().enumerate() {
                        // A browser BSP can have both a base and a dressed upload.
                        let owner = collision.and_then(|c| c.bsps.iter().position(|&id| id == world.bsp())).unwrap_or(i);
                        if subset.contains(&owner) { indices.push(i); }
                    }
                    // The empty list means no filter, including before the
                    // structure requested by the client has been uploaded.
                    if indices.is_empty() { indices.push(usize::MAX); }
                }
                let (world, after) = subset_layers(worlds, &indices);
                opaque.push(world);
                after_lights.push(after);
            } else {
                opaque.push(self.collision_stage(collision, subset, &mut gaps));
            }
        }
        if let Some(dressing) = &dressing {
            let stage = self.dress.get_or_insert_with(Arc::default);
            stage.lock().unwrap_or_else(|e| e.into_inner()).wear(dressing, look.sky);
            after_lights.push(Arc::clone(stage) as Shared);
        }
        if let Some(objects) = objects.filter(|_| look.objects) {
            if let Some(uploaded) = lock(objects).as_mut() {
                uploaded.show_bsps(subset, collision);
            }
            opaque.push(object_layer(objects));
        }
        let mut names: Vec<&'static str> = opaque
            .iter()
            .chain(&after_lights)
            .map(|l| l.lock().unwrap_or_else(|e| e.into_inner()).name())
            .collect();
        names.extend(
            scene
                .iter()
                .map(|l| l.lock().unwrap_or_else(|e| e.into_inner()).name()),
        );
        let game_world = lock(worlds).iter().any(NativeWorld::draws_game_world);

        if look.clouds.is_some() {
            self.light_clouds(ctx, (width, height), dressing.as_ref().filter(|d| d.sky.is_some()));
            if self.clouds != look.clouds {
                self.clouds = look.clouds;
                self.renderer(ctx, (width, height)).clouds_start_over();
            }
        }
        let frame = LevelFrame {
            camera,
            opaque,
            after_lights,
            scene,
            look: Look {
                sun: look.sun,
                sun_scale: look.sun_scale,
                tag_sun: look.tag_sun,
                clouds: look.clouds,
                painted: look.painted.clone(),
                fog: look.fog.then_some(fog),
                sky: Viewport::background(),
                lighting: look.lighting(),
                debug: look.view.debug_mode(),
            },
        };
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        // The frame graph draws the mist in force, as it does the game's:
        // after the clouds and before what one sees through.
        let mist = mist.filter(|_| look.view == View::Game && look.fog);
        let mist = mist.map(|(volumes, seconds)| mist::drifted(volumes, seconds, tick));
        let falling = falling.filter(|_| look.view == View::Game && look.fog);
        // As a map load puts them in force in the game.
        let _in_force = (!self.unseen).then(|| mist::InForce::new(mist, look.own_light, falling));
        let frame = frame.draw(self.renderer(ctx, (width, height)), (width, height), tick);
        Drawn {
            frame,
            names,
            game_world,
            gaps,
        }
    }

    /// The collision BSP in place of the world, by the game's model pass
    /// (`level_frame::collision`).
    fn collision_stage(
        &mut self,
        collision: Option<&LevelCollision>,
        subset: &[usize],
        gaps: &mut Vec<String>,
    ) -> Shared {
        let surfaces = collision.map_or(0, |c| c.surfaces.len());
        if surfaces == 0 {
            gaps.push(NO_COLLISION_GAP.to_owned());
        }
        let key = (collision.map_or(0, |c| std::ptr::from_ref(c) as usize), surfaces, collision.map_or(0, LevelCollision::changes), subset.to_owned());
        if let Some((held, stage)) = &self.collision
            && *held == key
        {
            return Arc::clone(stage);
        }
        let triangles = collision.into_iter().flat_map(|c| &c.surfaces)
            .filter(|s| subset.is_empty() || subset.contains(&s.bsp))
            .flat_map(|s| s.triangles()).collect();
        let stage = share(level_frame::collision::CollisionStage::new(triangles));
        self.collision = Some((key, Arc::clone(&stage)));
        stage
    }
}

/// The editor's camera as a frame of `size` takes it: the frame graph draws
/// every view on the guest's 640 by 480 and scales it to the target.
pub fn camera(camera: &Camera, size: [u32; 2]) -> RenderCamera {
    let mut view = native_view::render_camera(camera, Viewport::target_size(size));
    view.viewport = [0, 0, 480, 640];
    view
}

#[cfg(test)]
mod sketch_tests;
