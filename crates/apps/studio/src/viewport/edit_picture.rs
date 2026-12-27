//! The level's picture where no game draws it: `level-picture`'s frame of
//! the open level under the editor's own geometry
//! (`scenario_edit::render::Viewport`), as one texture for Dear ImGui
//! (docs/apps/studio-web/viewport-desk.md, "The picture").
//!
//! ```text
//!  Session ─> native worlds ─> LevelPicture::draw ─┐ colour, depth
//!          └> grey triangles, collision, nav ──────┴> Viewport ─> TextureId
//! ```
//!
//! A session that builds no scenes has no native worlds, and the level is
//! its grey triangles, in the light of the time of day, with the areas that
//! have edits as they are ([`super::edited_surface`]). The ground's sheet
//! lies over either ([`super::ground_picture`]), then the sky and the water the
//! level has of its own, the water placed on it ([`super::water_picture`]) and
//! its own air, then every mark.

use std::collections::BTreeSet;
use std::sync::{Arc, LazyLock};

use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use ground_edit::sheet::BlockId;
use level_packs::water_authored::Placed;
use level_picture::air::AirLayer;
use level_picture::dress::{DressStage, Dressing};
use level_picture::mist::MistLayer;
use level_picture::{Attached, Level, LevelLook, LevelPicture};
use scenario_edit::geometry::Camera;
use scenario_edit::layers::{LayerId, Layers};
use scenario_edit::native_view::render_camera;
use native_render::mist::Light;
use scenario_edit::render::{DEPTH_FORMAT, DayLight, HostedBase, UI_FORMAT, Viewport, Wear};
use timeline::host_clock::Instant;

use super::desk::Desk;
use super::edited_surface::EditedSurface;
use super::worn::Worn;
use super::{Gpu, ground_picture, nav, upload_collision, upload_overlays, water_picture};
use crate::app::level_fog::Haze;

/// Mist drifts from here, whichever level is on show.
static DRIFTS_SINCE: LazyLock<Instant> = LazyLock::new(Instant::now);

/// What was uploaded last: the level, its placements and its marks, as the
/// session counts them, and the layers shown.
#[derive(PartialEq)]
struct Shown {
    markers: u64,
    placements: u64,
    layers: Layers,
}

/// What of the level's own documents lies over it.
pub(crate) struct Land<'a> {
    /// The blocks of the ground that changed since they were drawn last.
    pub(crate) dug: &'a BTreeSet<BlockId>,
    /// The sky and the water the level has of its own.
    pub(crate) worn: Worn,
    /// The air and the mists it has of its own.
    pub(crate) air: Haze,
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
    /// The areas of the level that have edits.
    edited: EditedSurface,
    /// How many cells a square of the ground is across, once it is uploaded.
    ground: Option<usize>,
    /// The level's own sky and water.
    own: DressStage,
    /// Its own air, over all of it.
    air: AirLayer,
    /// Then its mists, as the renderer has them.
    mists: level_mist::LevelMists,
    mist: MistLayer,
    /// The water that is placed, and what it is drawn from.
    placed: (Vec<Placed>, Arc<Dressing>),
    ponds: DressStage,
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
        open.follow(gpu, desk);
        open.follow_edits(gpu, desk);
        open.follow_ground(gpu, desk, land.dug);
        open.vp.set_day(land.day);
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
            edited: EditedSurface::default(),
            ground: None,
            own: DressStage::default(),
            air: AirLayer::default(),
            mists: Default::default(),
            mist: MistLayer::default(),
            placed: Default::default(),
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
        upload_overlays(&mut self.vp, gpu.device, desk, &[]);
        if let Some(scene) = session.scene() {
            let shown: Vec<_> = session.markers().iter().copied().filter(|m| desk.layers.scene_placement(m.block)).collect();
            self.vp.set_linked_models(gpu.device, scene, &shown, &session.selection(), &Default::default());
        }
        self.shown = Some(now);
    }

    /// Uploads the level's own surface as it is edited. The native art has a
    /// scene of its own, which this does not change.
    fn follow_edits(&mut self, gpu: &Gpu<'_>, desk: &Desk<'_>) {
        if desk.session.scene().is_some() {
            return;
        }
        let new = self.edited.follow(&desk.modeling.session, desk.session.world().0);
        if let Some(level) = new.level {
            self.vp.set_world(gpu.device, &level);
        }
        if let Some(edited) = new.edited {
            self.vp.set_edited(gpu.device, &edited);
        }
    }

    /// Uploads the blocks of the ground's sheet that changed, and all of it
    /// when none of it is there.
    fn follow_ground(&mut self, gpu: &Gpu<'_>, desk: &Desk<'_>, dug: &BTreeSet<BlockId>) {
        let Some(sheet) = desk.terrain.sheet() else {
            if self.ground.take().is_some() {
                self.vp.keep_ground(&BTreeSet::new());
            }
            return;
        };
        let ground = sheet.ground();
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
        self.vp.keep_ground(&ground.block_ids().map(|[i, j]| [at[0] + i as i32, at[1] + j as i32]).collect());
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
            crate::perf::keep_drawing("mist that drifts");
        }
        // The light of the hour, and the sky's as the renderer has it.
        let light = land.day.map_or_else(Light::noted, |d| Light { to_light: d.to_light, light: d.light, ..Light::noted() });
        let placed = desk.water.shown();
        if self.placed.0 != placed {
            let ponds = Dressing { water: water_picture::pools(&placed), ..Dressing::default() };
            self.placed = (placed, Arc::new(ponds));
        }
        self.ponds.wear(&self.placed.1, false);
        // A view with no perspective has no sky, and what is worn is drawn by
        // the eye alone.
        let wears = camera.ortho.is_none() && (own.is_some() || air.is_some() || !mists.is_empty() || !self.placed.0.is_empty());
        let eye = render_camera(camera, Viewport::target_size(size));
        let (stage, ponds, veils, volumes) = (&mut self.own, &mut self.ponds, &self.air, &mut self.mist);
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
            if own.is_some() {
                stage.lay(&on, encoder, &eye);
            }
            ponds.lay(&on, encoder, &eye);
            if air.is_some() {
                veils.lay(&on, encoder, &eye);
            }
            volumes.lay(&on, encoder, &eye, mists.clone(), &light, seconds);
        };
        let wear: Option<Wear<'_>> = if wears { Some(&mut lay) } else { None };
        let (true, Some(ctx)) = (self.vp.has_native(), gpu.ctx) else {
            return self.vp.render_worn(gpu.device, gpu.queue, camera, size, None, wear);
        };
        let (worlds, objects) = self.vp.native_shared();
        let look = LevelLook {
            world: desk.layers.visible(LayerId::Structure),
            objects: desk.layers.visible(LayerId::Objects),
            // The level's own document has the fog where it has one.
            fog: fog && !own_air,
            sky: desk.layers.visible(LayerId::Sky),
            transparent: desk.layers.transparent_geometry,
            ..LevelLook::default()
        };
        let level = Level {
            worlds: &worlds,
            objects: Some(&objects),
            collision: desk.session.collision(),
            fog: self.vp.atmosphere().view_fog,
            camera: level_picture::camera(camera, size),
            dressing: None,
            air: None,
            mist: None,
            scene: Vec::new(),
        };
        let drawn = self.picture.draw(ctx, level, &look, size);
        *gaps = drawn.gaps;
        let (width, height) = drawn.frame.size;
        let base = HostedBase { colour: &drawn.frame.colour, depth: &drawn.frame.depth, size: [width, height] };
        self.vp.render_worn(gpu.device, gpu.queue, camera, size, Some(&base), wear)
    }
}
