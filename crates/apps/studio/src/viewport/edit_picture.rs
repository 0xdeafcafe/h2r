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
//! its grey triangles. The ground's sheet and the water lie over either
//! ([`super::ground_picture`], [`super::water_picture`]).

use std::collections::BTreeSet;

use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use ground_edit::sheet::BlockId;
use level_packs::water_authored::Placed;
use level_picture::{Level, LevelLook, LevelPicture};
use scenario_edit::geometry::Camera;
use scenario_edit::layers::{LayerId, Layers};
use scenario_edit::render::{HostedBase, Viewport};

use super::desk::Desk;
use super::worn::Worn;
use super::{Gpu, ground_picture, nav, upload_collision, upload_overlays, water_picture};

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
    /// The water the level has of its own.
    pub(crate) worn: Worn,
}

/// The renderers of one level, kept from frame to frame.
struct Open {
    /// Which level: its number and the session's count of what it opened.
    level: (u64, u64),
    vp: Viewport,
    picture: LevelPicture,
    shown: Option<Shown>,
    /// How many cells a square of the ground is across, once it is uploaded.
    ground: Option<usize>,
    /// The water that was uploaded: the level's own, and the placed.
    water: (Worn, Vec<Placed>),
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
        open.follow_ground(gpu, desk, land.dug);
        open.follow_water(gpu, desk, &land.worn);
        let resized = open.draw(gpu, desk, camera, size, &mut self.gaps);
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
        Self { level, vp, picture: LevelPicture::default(), shown: None, ground: None, water: Default::default() }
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

    /// Uploads the water when any of it changed.
    fn follow_water(&mut self, gpu: &Gpu<'_>, desk: &Desk<'_>, worn: &Worn) {
        let now = (worn.clone(), desk.water.shown());
        if self.water == now {
            return;
        }
        let own = now.0.0.as_ref().map_or(&[][..], |dressing| &dressing.water);
        self.vp.set_water(gpu.device, &water_picture::vertices(own, &now.1));
        self.water = now;
    }

    /// Whether the target was made again, so its texture is another.
    fn draw(&mut self, gpu: &Gpu<'_>, desk: &Desk<'_>, camera: &Camera, size: [u32; 2], gaps: &mut Vec<String>) -> bool {
        let (true, Some(ctx)) = (self.vp.has_native(), gpu.ctx) else {
            return self.vp.render(gpu.device, gpu.queue, camera, size);
        };
        let (worlds, objects) = self.vp.native_shared();
        let look = LevelLook {
            world: desk.layers.visible(LayerId::Structure),
            objects: desk.layers.visible(LayerId::Objects),
            fog: desk.layers.visible(LayerId::Fog),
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
            scene: Vec::new(),
        };
        let drawn = self.picture.draw(ctx, level, &look, size);
        *gaps = drawn.gaps;
        let (width, height) = drawn.frame.size;
        let base = HostedBase { colour: &drawn.frame.colour, depth: &drawn.frame.depth, size: [width, height] };
        self.vp.render_over(gpu.device, gpu.queue, camera, size, Some(&base))
    }
}
