//! The decals the level's own structures place: signs, stains and the marks
//! under its lights (docs/apps/studio/level-view.md, "The decals"). They are
//! a layer of the frame's scene, loaded by the reader, built and drawn by
//! `level_objects::decals`.

use frame_types::{RenderCamera, Slot};
use level_frame::SceneLayer;
use level_objects::decals::HostDecals;
use native_render::Stage;
use scenario_edit::MapSource;

use crate::scene::{Files, Tables, files, target};

/// The decals of the open level.
pub struct Decals(HostDecals);

impl Decals {
    pub fn load(
        ctx: &gfx::GfxContext,
        source: &MapSource,
        tables: &Tables,
    ) -> Result<Self, String> {
        Self::of(ctx, files(source)?, tables)
    }

    /// Reads the tags [`Self::of`] walks ([`HostDecals::touch`]).
    pub fn touch((map, _): &mut Files) -> Result<(), String> {
        HostDecals::touch(map)
    }

    /// The decals of the open map `map`, whose raw pointers select `files`.
    pub fn of(
        ctx: &gfx::GfxContext,
        (map, files): Files,
        tables: &Tables,
    ) -> Result<Self, String> {
        let offset = tables.decal_offset.clone()?;
        let target = target(&ctx.device);
        HostDecals::load(map, files, offset, &target, &ctx.queue).map(Self)
    }

    /// Limit the next draws to these scenario BSPs, or show all for an empty slice.
    pub fn show_bsps(&mut self, bsps: &[usize]) {
        self.0.show_bsps(bsps);
    }

    /// What of them is not drawn, each named.
    pub fn gaps(&self) -> Vec<String> {
        let gaps = self.0.gaps().iter();
        gaps.map(|gap| format!("decals: {gap}")).collect()
    }
}

impl SceneLayer for Decals {
    fn name(&self) -> &'static str {
        "decals"
    }

    fn build(
        &mut self,
        _: &mut frame_scene::SceneBuilder,
        _: &RenderCamera,
    ) -> Vec<(Slot, Box<dyn Stage>)> {
        self.0.stages()
    }
}
