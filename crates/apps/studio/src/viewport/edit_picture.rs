//! The level's picture where no game draws it: `level-picture`'s frame of
//! the open level under the editor's own geometry
//! (`scenario_edit::render::Viewport`), as one texture for Dear ImGui
//! (docs/apps/studio-web/viewport-desk.md, "The picture").
//!
//! ```text
//!  App::read_level_art ─> Art ──────┬> LevelPicture::draw ─┐ colour, depth
//!  App::read_level_objects ─> Lit ───┤                      │
//!  App::read_level_scenery ─> Scenery┘                      │
//!  Session ─> grey triangles, collision, nav ───────────────┴> Viewport ─> TextureId
//! ```
//!
//! Until its art is read the level is its grey triangles. An area that has
//! edits is left out of either, and drawn in grey as it is
//! ([`super::edited_surface`]). At an hour of its own the art is drawn in
//! its plain colours, and the light of the hour is laid over it
//! (`Viewport::set_based_surface`). The ground's sheet
//! lies over either ([`super::ground_picture`]), but for a map made here on the
//! ground it was built with: that is among its art, and goes from it as the
//! sheet is changed. Then the sky and the water the
//! level has of its own, the water placed on it ([`super::water_picture`]) and
//! its own air, the clouds with depth ([`level_picture::clouds`]), its mists,
//! then every mark.

use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, LazyLock, Mutex};

use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use ground_edit::sheet::BlockId;
use level_packs::water_authored::Placed;
use level_picture::air::AirLayer;
use level_picture::clouds::CloudLayer;
use level_picture::dress::{DressStage, Dressing};
use level_frame::SharedScene;
use level_objects::ground::draws_built;
use level_picture::mist::MistLayer;
use level_picture::{Attached, Level, LevelLook, LevelPicture};
use level_view::scene::Lit;
use map::TagId;
use native_render::world::Owner;
use scenario_edit::gameplay_view::Batches;
use scenario_edit::geometry::{Camera, Tri};
use scenario_edit::layers::{LayerId, Layers};
use native_render::clouds::Sun;
use native_render::mist::Light;
use scenario_edit::native_view::{Lighting, NativeLoad, render_camera};
use scenario_edit::render::{DEPTH_FORMAT, DayLight, HostedBase, SharedWorlds, UI_FORMAT, Viewport, Wear, lock};
use sky_clouds::SkyClouds;
use timeline::host_clock::Instant;

use crate::app::level_scenery::Scenery;

use super::desk::Desk;
use super::edited_surface::EditedSurface;
use super::worn::Worn;
use super::{Gpu, ground_picture, nav, path_mesh, upload_collision, water_picture};
use crate::app::level_fog::Haze;

/// Mist and clouds drift from here, whichever level is on show.
static DRIFTS_SINCE: LazyLock<Instant> = LazyLock::new(Instant::now);

/// What was uploaded last: the level, its placements and its marks, as the
/// session counts them, and the layers shown.
#[derive(PartialEq)]
struct Shown {
    markers: u64,
    placements: u64,
    layers: Layers,
}

/// The triangles of a level's art, by the part of the structure they are of.
pub(crate) type Surface = Vec<((TagId, Owner), Vec<Tri>)>;

/// The level's art, to be drawn in place of what there was of it.
pub(crate) enum Art {
    /// All of it, by its base maps, and its surface: that of the ground a map
    /// made here was built with is apart.
    Level { loads: Vec<NativeLoad>, surface: Arc<[Surface; 2]> },
    /// What of one structure is still by its base maps, and more of it by its
    /// materials.
    Dressed(Box<[NativeLoad; 2]>),
    /// The game's world of one structure, for the live light.
    Live(Box<NativeLoad>),
}

/// What of the level's own documents lies over it, and how it is shown.
pub(crate) struct Land<'a> {
    /// A frame for the level's listing omits editor glyphs.
    pub(crate) framed: bool,
    /// The level's art, when more of it is read.
    pub(crate) art: Option<Art>,
    /// The objects that stand in it, as far as they are read.
    pub(crate) objects: Option<Arc<Mutex<Lit>>>,
    /// Its sky, its fog and what lies on it, as far as they are read.
    pub(crate) scenery: Scenery,
    /// It is shown in light, not in its plain colours.
    pub(crate) lit: bool,
    /// In the live light, Evolve's, as far as the game's world of it is read;
    /// else in the light it came with.
    pub(crate) evolve: bool,
    /// The blocks of the ground that changed since they were drawn last.
    pub(crate) dug: &'a BTreeSet<BlockId>,
    /// The sky and the water the level has of its own.
    pub(crate) worn: Worn,
    /// The air and the mists it has of its own.
    pub(crate) air: Haze,
    /// Its clouds with depth as the light of the hour has them, and the sun or
    /// moon on them.
    pub(crate) clouds: Option<(SkyClouds, Sun)>,
    /// The light of the sky it wears is in force for mist too
    /// (`native_render::own_light`).
    pub(crate) sky_lights_mist: bool,
    /// The light of the hour it stands at; `None` for the editor's own.
    pub(crate) day: Option<DayLight>,
}

/// The renderers of one level, kept from frame to frame.
struct Open {
    /// Which level: its number and the session's count of what it opened.
    level: (u64, u64),
    vp: Viewport,
    picture: LevelPicture,
    shown: Option<Shown>,
    /// What of the level its art draws; `None` until there is some.
    surface: Option<Arc<[Surface; 2]>>,
    /// The parts of it that are drawn as they are edited instead.
    gone: HashSet<(TagId, Owner)>,
    /// The rest is uploaded for the light of the hour.
    lit_surface: bool,
    /// The areas of the level that have edits.
    edited: EditedSurface,
    /// The built map's own ground is left out: the sheet has it otherwise.
    laid: bool,
    /// How many cells a square of the ground is across, once it is uploaded.
    ground: Option<usize>,
    /// The sheet's count of its changes when its caves were uploaded.
    rock: Option<u64>,
    /// The level's own sky and water.
    own: DressStage,
    /// Its own air, over all of it.
    air: AirLayer,
    /// The clouds with depth.
    clouds: CloudLayer,
    /// Then its mists, as the renderer has them.
    mists: level_mist::LevelMists,
    mist: MistLayer,
    /// The water that is placed, and what it is drawn from.
    placed: (Vec<Placed>, Arc<Dressing>),
    ponds: DressStage,
    /// When drawing structure groups, water belongs in their depth passes.
    grouped: Option<(Worn, Arc<Dressing>)>,
}

/// The picture of the level that is open, and its texture.
#[derive(Default)]
pub(crate) struct EditPicture {
    open: Option<Open>,
    texture: Option<ExternalTextureId>,
    /// What `level-picture` could not draw of the last frame, each named.
    pub(crate) gaps: Vec<String>,
}

impl EditPicture {
    /// The structures of the level as the game draws them, once some are in.
    pub(crate) fn worlds(&self) -> Option<SharedWorlds> {
        self.open.as_ref().filter(|open| open.vp.has_native()).map(|open| open.vp.native_shared().0)
    }

    /// Draws the level of `desk` from `camera` at `size` pixels. `level` is
    /// a number each level opened has of its own. `None` when the texture
    /// could not be made.
    pub(crate) fn draw(
        &mut self,
        gpu: &mut Gpu<'_>,
        desk: &Desk<'_>,
        level: u64,
        land: &Land<'_>,
        camera: &Camera,
        size: [u32; 2],
    ) -> Option<TextureId> {
        let key = (level, desk.session.world_rev());
        if self.open.as_ref().is_none_or(|o| o.level != key) {
            // The level before goes first: two do not fit beside each other.
            self.open = None;
            self.open = Some(Open::read(gpu, desk, key));
        }
        let open = self.open.as_mut()?;
        if let Some(art) = &land.art {
            open.take_art(gpu, art);
        }
        open.follow(gpu, desk);
        open.follow_edits(gpu, desk);
        open.follow_ground(gpu, desk, land.dug);
        let day = land.day.filter(|_| land.lit);
        open.vp.set_day(day);
        open.vp.set_overlays(!land.framed);
        if let Some(preview) = path_mesh::preview(desk) {
            open.vp.set_gameplay(gpu.device, gpu.queue, preview.marks.batches());
        } else {
            open.vp.set_gameplay(gpu.device, gpu.queue, &Batches::default());
        }
        if day.is_some() {
            open.lay_light(gpu);
        }
        let resized = open.draw(gpu, desk, land, camera, size, &mut self.gaps);
        let view = open.vp.ui_view()?;
        let id = match self.texture {
            Some(id) if resized => gpu.renderer.update_external_texture(id, view).map(|()| id),
            Some(id) => Ok(id),
            None => gpu.renderer.register_external_texture(view),
        };
        match id {
            Ok(id) => {
                self.texture = Some(id);
                Some(id.texture_id())
            }
            Err(e) => {
                self.gaps.push(format!("the picture's texture: {e}"));
                None
            }
        }
    }

    /// The same colour target the World shows, before ImGui adds the frame.
    pub(crate) fn level_picture_texture(&self) -> Option<&wgpu::Texture> {
        self.open.as_ref()?.vp.color_texture()
    }

    /// No level is open: its memory goes.
    pub(crate) fn close(&mut self, gpu: &mut Gpu<'_>) {
        self.open = None;
        self.gaps.clear();
        if let Some(id) = self.texture.take() {
            let _ = gpu.renderer.unregister_external_texture(id);
        }
    }
}

impl Open {
    fn read(gpu: &Gpu<'_>, desk: &Desk<'_>, level: (u64, u64)) -> Self {
        let session = desk.session;
        let mut vp = Viewport::new(gpu.device);
        match session.scene() {
            Some(scene) => vp.set_scene(gpu.device, gpu.queue, scene),
            None => vp.set_world(gpu.device, session.world().0),
        }
        // Asking for the native art reads it, which a session that builds no
        // scenes must not.
        if session.build_scenes {
            vp.set_native(gpu.device, gpu.queue, session.native_world().map_or(&[][..], |n| n.as_slice()));
            vp.set_native_models(gpu.device, gpu.queue, session.native_models().cloned().unwrap_or_default());
        }
        vp.set_overlays(true);
        Self {
            level,
            vp,
            picture: LevelPicture::default(),
            shown: None,
            surface: None,
            gone: HashSet::new(),
            lit_surface: false,
            edited: EditedSurface::default(),
            laid: false,
            ground: None,
            rock: None,
            own: DressStage::default(),
            air: AirLayer::default(),
            clouds: CloudLayer::default(),
            mists: Default::default(),
            mist: MistLayer::default(),
            placed: Default::default(),
            grouped: None,
            ponds: DressStage::default(),
        }
    }

    /// Uploads what changed since the last frame.
    fn follow(&mut self, gpu: &Gpu<'_>, desk: &Desk<'_>) {
        let session = desk.session;
        let now = Shown { markers: session.markers_rev(), placements: session.placement_rev(), layers: desk.layers.clone() };
        if self.shown.as_ref() == Some(&now) {
            return;
        }
        self.vp.set_layers(desk.layers);
        upload_collision(&mut self.vp, gpu.device, desk);
        nav::upload(&mut self.vp, gpu.device, desk);
        if let Some(scene) = session.scene() {
            let shown: Vec<_> = session.markers().iter().copied().filter(|m| desk.layers.scene_placement(m.block)).collect();
            self.vp.set_linked_models(gpu.device, scene, &shown, &session.selection(), &Default::default());
        }
        self.shown = Some(now);
    }

    /// Draws `art` in place of the level's grey triangles, or of the art there
    /// was.
    fn take_art(&mut self, gpu: &Gpu<'_>, art: &Art) {
        match art {
            Art::Level { loads, surface } => {
                // What was there goes first: two do not fit beside each other.
                self.vp.set_native(gpu.device, gpu.queue, &[]);
                self.vp.set_native(gpu.device, gpu.queue, loads);
                self.vp.set_world(gpu.device, &[]);
                self.surface = Some(Arc::clone(surface));
                self.lit_surface = false;
            }
            Art::Dressed(loads) => {
                let [rest, dressed] = &**loads;
                self.vp.dress_native(gpu.device, gpu.queue, rest, dressed);
            }
            Art::Live(load) => self.vp.light_native(gpu.device, gpu.queue, load),
        }
        // A new world draws all of itself.
        self.gone.clear();
    }

    /// Uploads what the light of the hour falls on, once.
    fn lay_light(&mut self, gpu: &Gpu<'_>) {
        let Some(surface) = self.surface.as_ref().filter(|_| !self.lit_surface) else { return };
        let parts = surface.iter().take(if self.laid { 1 } else { 2 }).flatten();
        let there = parts.filter(|(part, _)| !self.gone.contains(part));
        let tris: Vec<Tri> = there.flat_map(|(_, tris)| tris.iter().copied()).collect();
        self.vp.set_based_surface(gpu.device, &tris);
        self.lit_surface = true;
    }

    /// Uploads the level's own surface as it is edited. A session that builds
    /// scenes has one of its own, which this does not change.
    fn follow_edits(&mut self, gpu: &Gpu<'_>, desk: &Desk<'_>) {
        if desk.session.scene().is_some() {
            return;
        }
        let new = self.edited.follow(&desk.modeling.session, desk.session.world().0);
        if let Some(level) = new.level.filter(|_| self.surface.is_none()) {
            self.vp.set_world(gpu.device, &level);
        }
        if let Some(edited) = new.edited {
            self.vp.set_edited(gpu.device, &edited);
        }
        if self.surface.is_some() {
            let gone = self.edited.sections(&desk.modeling.session);
            if gone != self.gone {
                self.vp.leave_native_sections(gpu.queue, &gone);
                self.gone = gone;
                self.lit_surface = false;
            }
        }
    }

    /// Uploads the blocks of the ground's sheet that changed, and all of it
    /// when none of it is there.
    fn follow_ground(&mut self, gpu: &Gpu<'_>, desk: &Desk<'_>, dug: &BTreeSet<BlockId>) {
        let sheet = desk.terrain.sheet().filter(|_| !desk.terrain.as_built());
        let laid = sheet.is_some();
        self.lit_surface &= laid == self.laid;
        self.laid = laid;
        self.vp.leave_native_out(gpu.queue, &draws_built, laid);
        let Some(sheet) = sheet else {
            if self.ground.take().is_some() {
                self.vp.keep_ground(&BTreeSet::new());
                self.rock = None;
            }
            return;
        };
        let ground = sheet.ground();
        // The strips at the mouths move with the ground round them.
        if self.rock != Some(sheet.rev()) && (self.rock.is_some() || !ground.caves().is_empty()) {
            self.vp.set_ground(gpu.device, ground_picture::ROCK, &ground_picture::rock(ground));
            self.rock = (!ground.caves().is_empty()).then(|| sheet.rev());
        }
        let step = if ground.block_ids().count() <= ground_picture::FINE { 1 } else { 2 };
        let whole = self.ground.replace(step) != Some(step);
        if !whole && dug.is_empty() {
            return;
        }
        for id in ground.block_ids().filter(|id| whole || dug.contains(id)) {
            if let Some(patch) = ground.patch(id) {
                self.vp.set_ground(gpu.device, patch.at, &ground_picture::vertices(&patch, step));
            }
        }
        let at = ground.at();
        let cells = ground.block_ids().map(|[i, j]| [at[0] + i as i32, at[1] + j as i32]);
        self.vp.keep_ground(&cells.chain([ground_picture::ROCK]).collect());
    }

    /// Whether the target was made again, so its texture is another.
    fn draw(&mut self, gpu: &Gpu<'_>, desk: &Desk<'_>, land: &Land<'_>, camera: &Camera, size: [u32; 2], gaps: &mut Vec<String>) -> bool {
        let fog = desk.layers.visible(LayerId::Fog);
        let own = land.worn.0.as_ref();
        if let Some(own) = own {
            self.own.wear(own, desk.layers.visible(LayerId::Sky));
        }
        let own_air = land.air.veils.as_ref().is_some_and(|air| !air.air_is_drawn);
        let air = land.air.veils.as_ref().filter(|_| fog);
        let seconds = DRIFTS_SINCE.elapsed().as_secs_f32();
        if let Some(air) = air {
            self.air.wear(air, seconds);
        }
        let mists = land.air.mist.as_ref().filter(|_| fog).map(|m| self.mists.shown(m)).unwrap_or_default();
        if fog && land.air.moves() {
            crate::perf::keep_animating("mist that drifts");
        }
        // A view with no perspective has no sky.
        let clouds = land.clouds.as_ref().filter(|_| camera.ortho.is_none() && desk.layers.visible(LayerId::Sky));
        if clouds.is_some_and(|(layer, _)| self.clouds.moves(layer)) {
            crate::perf::keep_animating("clouds that drift");
        }
        // The light of the hour, and the sky's as the renderer has it.
        let light = land.day.map_or_else(Light::noted, |d| match (land.sky_lights_mist, Light::noted()) {
            (true, noted) => Light { to_light: d.to_light, ..noted },
            (false, noted) => Light { to_light: d.to_light, light: d.light, ..noted },
        });
        let placed = desk.water.shown();
        if self.placed.0 != placed {
            let ponds = Dressing { water: water_picture::pools(&placed), ..Dressing::default() };
            self.placed = (placed, Arc::new(ponds));
            self.grouped = None;
        }
        let bsps = desk.areas.rendered.bsp_look();
        let grouped = bsps.is_some() && self.vp.has_native() && gpu.ctx.is_some() && camera.ortho.is_none();
        let dressing = if grouped && !self.placed.0.is_empty() {
            if self.grouped.as_ref().is_none_or(|(last, _)| last != &land.worn) {
                let mut combined = own.map(|d| (**d).clone()).unwrap_or_default();
                combined.water.extend(self.placed.1.water.iter().cloned());
                self.grouped = Some((land.worn.clone(), Arc::new(combined)));
            }
            self.grouped.as_ref().map(|(_, d)| Arc::clone(d))
        } else {
            own.filter(|_| grouped).cloned()
        };
        self.ponds.wear(&self.placed.1, false);
        // A view with no perspective has no sky, and what is worn is drawn by
        // the eye alone.
        let wears = camera.ortho.is_none() && (own.is_some() || air.is_some() || clouds.is_some() || !mists.is_empty() || !self.placed.0.is_empty());
        let eye = render_camera(camera, Viewport::target_size(size));
        let (stage, ponds, veils, heaps, volumes) = (&mut self.own, &mut self.ponds, &self.air, &mut self.clouds, &mut self.mist);
        let mut lay = |encoder: &mut wgpu::CommandEncoder, colour: &wgpu::TextureView, depth: &wgpu::TextureView| {
            let [width, height] = Viewport::target_size(size);
            let on = Attached {
                device: gpu.device.clone(),
                queue: gpu.queue.clone(),
                color: colour.clone(),
                color_format: UI_FORMAT,
                depth: depth.clone(),
                depth_format: DEPTH_FORMAT,
                size: (width, height),
                lighting: native_render::Lighting::Dynamic,
            };
            if !grouped && own.is_some() {
                stage.lay(&on, encoder, &eye);
            }
            if !grouped { ponds.lay(&on, encoder, &eye); }
            if air.is_some() {
                veils.lay(&on, encoder, &eye);
            }
            if let Some((layer, sun)) = clouds {
                heaps.lay(&on, encoder, &eye, layer, *sun, own, seconds);
            }
            volumes.lay(&on, encoder, &eye, mists.clone(), &light, seconds);
        };
        let wear: Option<Wear<'_>> = if wears { Some(&mut lay) } else { None };
        let (true, Some(ctx)) = (self.vp.has_native(), gpu.ctx) else {
            return self.vp.render_worn(gpu.device, gpu.queue, camera, size, None, wear);
        };
        let (worlds, models) = self.vp.native_shared();
        // The light the level came with is in its lightmap: another hour's is
        // laid over its plain colours.
        let baked = land.lit && land.day.is_none();
        let look = LevelLook {
            bsps,
            view: if baked { Lighting::Game } else { Lighting::Flat },
            dynamic: baked && land.evolve && self.vp.has_live(),
            world: desk.layers.visible(LayerId::Structure),
            objects: desk.layers.visible(LayerId::Objects),
            // The level's own document has the fog where it has one.
            fog: fog && !own_air,
            sky: desk.layers.visible(LayerId::Sky),
            transparent: desk.layers.transparent_geometry,
            ..LevelLook::default()
        };
        let objects = land.objects.as_ref().filter(|_| look.objects);
        // The layers `level-view` draws in each look, in its order. The sky
        // that is worn stands in for the level's in every look here.
        let there = &land.scenery;
        let worn_sky = own.is_some_and(|own| own.sky.is_some());
        let decals = there.decals.as_ref().filter(|_| look.world && baked);
        let plants = there.plants.as_ref().filter(|_| look.world && baked);
        let sky = there.sky.as_ref().filter(|_| look.sky && !worn_sky && camera.ortho.is_none());
        let haze = there.fog.as_ref().filter(|_| look.fog && baked);
        let mut scene: Vec<SharedScene> = Vec::new();
        scene.extend(decals.map(|decals| Arc::clone(decals) as SharedScene));
        scene.extend(plants.map(|plants| Arc::clone(plants) as SharedScene));
        scene.extend(objects.map(|lit| Arc::clone(lit) as SharedScene));
        scene.extend(sky.map(|sky| Arc::clone(sky) as SharedScene));
        scene.extend(haze.map(|haze| Arc::clone(haze) as SharedScene));
        let level = Level {
            worlds: &worlds,
            objects: objects.is_none().then_some(&models),
            collision: desk.session.collision(),
            fog: there.view_fog,
            camera: level_picture::camera(camera, size),
            dressing,
            air: None,
            mist: None,
            falling: None,
            scene,
        };
        let drawn = self.picture.draw_parts(ctx, level, &look, size, |indices| {
            if let Some(lit) = objects {
                lock(lit).show_bsps(indices, desk.session.collision());
            }
            if let Some(decals) = decals {
                lock(decals).show_bsps(indices);
            }
        });
        *gaps = drawn.gaps;
        let undrawn = self.vp.settle_live();
        gaps.extend(undrawn.into_iter().map(|why| format!("The level is in the light it came with, and not in the game's: {why}")));
        gaps.extend(there.missing.iter().cloned());
        gaps.extend(decals.map(|decals| lock(decals).gaps()).unwrap_or_default());
        gaps.extend(haze.map(|haze| lock(haze).gaps()).unwrap_or_default());
        if let Some(plants) = plants.map(|plants| lock(plants)) {
            gaps.extend(plants.gaps());
            if plants.is_compiling() {
                crate::perf::keep_drawing("the level's plants compile");
            }
        }
        if let Some(sky) = sky.map(|sky| lock(sky)) {
            gaps.extend(sky.gaps());
            if sky.is_compiling() {
                crate::perf::keep_drawing("the level's sky compiles");
            }
        }
        if let Some(lit) = objects.map(|lit| lock(lit)) {
            gaps.extend(lit.gaps());
            if lit.is_compiling() {
                crate::perf::keep_drawing("the level's objects compile");
            }
        }
        let (width, height) = drawn.frame.size;
        let base = HostedBase { colour: &drawn.frame.colour, depth: &drawn.frame.depth, size: [width, height] };
        self.vp.render_worn(gpu.device, gpu.queue, camera, size, Some(&base), wear)
    }
}
