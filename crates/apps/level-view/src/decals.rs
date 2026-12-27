//! The decals the level's own structures place: signs, stains and the marks
//! under its lights (docs/apps/studio/level-view.md, "The decals"). They are
//! a layer of the frame's scene, loaded by the reader, built and drawn by
//! `level_objects::decals`.

use frame_types::{RenderCamera, Slot};
use level_frame::SceneLayer;
use level_objects::decals::HostDecals;
use native_render::Stage;
use scenario_edit::{MapSource, scene};

use crate::scene::{Tables, open, target};

/// The decals of the open level.
pub struct Decals(HostDecals);

impl Decals {
    pub fn load(
        ctx: &gfx::GfxContext,
        source: &MapSource,
        tables: &Tables,
    ) -> Result<Self, String> {
        let offset = tables.decal_offset.clone()?;
        let files = scene::resource_files(source);
        let target = target(&ctx.device);
        HostDecals::load(open(source)?, files, offset, &target, &ctx.queue).map(Self)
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
