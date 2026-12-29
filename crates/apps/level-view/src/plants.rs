//! The level's plants (its decorators): those its structures ship with and
//! those of `level.plants` (docs/apps/studio/level-view.md, "The plants").
//! They are a layer of the frame's scene, loaded by the reader and drawn by
//! `level_objects::plants`.

use frame_types::{RenderCamera, Slot};
use level_frame::SceneLayer;
use level_objects::plants::{Built, Given, HostPlants};
use native_render::Stage;
use scenario_edit::MapSource;

use crate::scene::{Files, Tables, files, target};

/// The plants of the open level.
pub struct Plants(HostPlants);

impl Plants {
    pub fn load(
        ctx: &gfx::GfxContext,
        source: &MapSource,
        tables: &Tables,
    ) -> Result<Self, String> {
        Self::of(ctx, files(source)?, tables)
    }

    /// Reads what [`Self::of`] reads of the structures ([`HostPlants::touch`]).
    pub fn touch((map, files): Files) -> Result<(), String> {
        HostPlants::touch(map, files)
    }

    /// The plants of the open map `map`, whose raw pointers select `files`.
    pub fn of(
        ctx: &gfx::GfxContext,
        (map, files): Files,
        tables: &Tables,
    ) -> Result<Self, String> {
        let constants = tables.plants.clone()?;
        HostPlants::load(
            map,
            files,
            tables.palettes.clone(),
            tables.formats.clone(),
            constants,
            &target(&ctx.device),
            &ctx.queue,
        )
        .map(Self)
    }

    /// Draws `given` besides the level's own, those of `built` left out. A
    /// list drawn before costs nothing again.
    pub fn lay(&mut self, given: &Given, built: &Built) {
        self.0.set_built(built);
        self.0.set_plants(given);
    }

    /// The last frame waited for a program: a later one draws more.
    pub fn is_compiling(&self) -> bool {
        self.0.is_compiling()
    }

    /// The sets laid here that are drawn.
    pub fn drawn(&self) -> Vec<String> {
        self.0.drawn()
    }

    /// What of them is not drawn, each named.
    pub fn gaps(&self) -> Vec<String> {
        let gaps = self.0.gaps().into_iter();
        gaps.map(|gap| format!("decorators: {gap}")).collect()
    }
}

impl SceneLayer for Plants {
    fn name(&self) -> &'static str {
        "plants"
    }

    fn build(
        &mut self,
        _: &mut frame_scene::SceneBuilder,
        camera: &RenderCamera,
    ) -> Vec<(Slot, Box<dyn Stage>)> {
        self.0.stages(camera)
    }
}
