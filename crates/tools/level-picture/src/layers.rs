//! The level's own stages of a [`level_frame::LevelFrame`]: the BSPs'
//! worlds, the placed objects in the model pass and the collision BSP.
//! Studio's World viewport and Pose stage draw these too, so the pictures
//! cannot drift apart (docs/apps/studio/frame.md, "One World").

use std::sync::Arc;

use level_frame::{LevelLayer, Shared, share};
use native_render::program::ViewInputs;
use scenario_edit::native_view::{NativeWorld, Phase};
use scenario_edit::render::{SharedObjects, SharedWorlds, lock};

/// The world's phases as a stage.
struct WorldStage {
    worlds: SharedWorlds,
    phase: Phase,
    subset: Vec<usize>,
}

/// `worlds` as a frame's opaque and after-lights layers.
pub fn world_layers(worlds: &SharedWorlds) -> (Shared, Shared) {
    subset_layers(worlds, &[])
}

pub(super) fn subset_layers(worlds: &SharedWorlds, subset: &[usize]) -> (Shared, Shared) {
    (
        share(WorldStage {
            worlds: Arc::clone(worlds),
            subset: subset.to_owned(),
            phase: Phase::Opaque,
        }),
        share(WorldStage {
            worlds: Arc::clone(worlds),
            subset: subset.to_owned(),
            phase: Phase::After,
        }),
    )
}

impl LevelLayer for WorldStage {
    fn name(&self) -> &'static str {
        match self.phase {
            Phase::After => "world layers",
            _ => "world",
        }
    }

    /// The world stage's own call when Dynamic finds no sun bake: the live
    /// sky term follows the clock and the light is noted for the clouds and
    /// the volumes later in the frame.
    fn note(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if self.phase == Phase::Opaque
            && let Some(first) = lock(&self.worlds).first().filter(|w| !w.draws_game_world())
        {
            first.sky_frame(device, queue);
        }
    }

    /// The game's world's sun frame casts the frame's object shadows.
    fn set_casters(&mut self, map_epoch: u64, casters: Vec<frame_scene::NearbyCaster>) {
        if self.phase != Phase::After {
            for world in lock(&self.worlds).iter_mut() {
                world.set_casters(map_epoch, casters.clone());
            }
        }
    }

    fn draw(
        &mut self,
        on: &level_frame::Attached,
        encoder: &mut wgpu::CommandEncoder,
        camera: &frame_types::RenderCamera,
        view: &ViewInputs,
    ) -> usize {
        let size = [on.size.0, on.size.1];
        let mut worlds = lock(&self.worlds);
        let mut record = |selected: &mut [NativeWorld]| NativeWorld::record_worlds(
            selected,
            self.phase,
            &on.device,
            &on.queue,
            encoder,
            &on.color,
            on.color_format,
            &on.depth,
            on.depth_format,
            size,
            camera,
            view,
            on.lighting,
        );
        if self.subset.is_empty() {
            return record(&mut worlds);
        }
        worlds.iter_mut().enumerate()
            .filter(|(i, _)| self.subset.contains(i))
            .map(|(_, world)| record(std::slice::from_mut(world)))
            .sum()
    }
}

/// The placed objects' native models as a stage, drawn by the game's model
/// pass in the frame's debug mode.
struct ObjectStage(SharedObjects);

/// `objects` as a frame's opaque layer.
pub fn object_layer(objects: &SharedObjects) -> Shared {
    share(ObjectStage(Arc::clone(objects)))
}

impl LevelLayer for ObjectStage {
    fn name(&self) -> &'static str {
        "objects"
    }

    fn draw(
        &mut self,
        on: &level_frame::Attached,
        encoder: &mut wgpu::CommandEncoder,
        camera: &frame_types::RenderCamera,
        _: &ViewInputs,
    ) -> usize {
        let size = [on.size.0, on.size.1];
        match lock(&self.0).as_mut() {
            Some(objects) => objects.record(
                &on.device,
                &on.queue,
                encoder,
                &on.color,
                on.color_format,
                &on.depth,
                on.depth_format,
                size,
                camera,
            ),
            None => 0,
        }
    }
}

/// The collision look's gap: the level has no collision surfaces read.
pub const NO_COLLISION_GAP: &str =
    "collision: the level's collision BSP did not read, so the collision stage draws nothing";

/// The level's collision surfaces as the collision stage's triangles.
pub fn collision_triangles(
    collision: &scenario_edit::collision_view::LevelCollision,
) -> Vec<[[f32; 3]; 3]> {
    collision
        .surfaces
        .iter()
        .flat_map(|s| s.triangles())
        .collect()
}
