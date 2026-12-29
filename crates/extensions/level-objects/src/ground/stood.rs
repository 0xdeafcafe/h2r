//! Triangles that stand in the level at a place of their own, in one plain
//! colour: a structure the map is not built with yet
//! (docs/apps/studio/level-view.md, "What is not built yet"). They are lit,
//! hide what is behind them, and move without being made again.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use frame_types::RenderCamera;
use native_render::bodies::{Body, BodyModel, InstanceGroup, SectionVisibility, Set};
use native_render::gpu::Image;
use native_render::model_gpu::Lighting;
use native_render::world::Aabb;

use super::host::{CHANGES, GroundStage, Lining, ROCK_CORNER, ROCK_SECTION};

/// Pale steel, as nothing in a level is painted.
const COLOUR: [u8; 4] = [150, 158, 168, 255];
const NAME: &str = "not built yet";

/// The triangles of one structure about its own middle, ready to stand
/// anywhere.
pub struct StoodShape {
    models: Vec<Arc<BodyModel>>,
    /// How far its farthest corner is from the middle.
    reach: f32,
}

impl std::fmt::Debug for StoodShape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoodShape").field("models", &self.models.len()).field("reach", &self.reach).finish()
    }
}

impl StoodShape {
    /// Of three corners to a triangle.
    pub fn new(corners: &[[f32; 3]]) -> Self {
        let image = Image::solid(COLOUR);
        let reach = corners.iter().map(|[x, y, z]| x * x + y * y + z * z).fold(0.0, f32::max).sqrt();
        let lit: Vec<[f32; ROCK_CORNER]> = corners.chunks_exact(3).flat_map(faced).collect();
        let models = lit.chunks(ROCK_SECTION).map(|some| Lining::of(some, 0, Some(image.clone()), 1.0).model).collect();
        Self { models, reach }
    }
}

/// A triangle's corners with the way it faces.
fn faced(t: &[[f32; 3]]) -> [[f32; ROCK_CORNER]; 3] {
    let [u, v] = [t[1], t[2]].map(|p| [p[0] - t[0][0], p[1] - t[0][1], p[2] - t[0][2]]);
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let length = n.iter().map(|k| k * k).sum::<f32>().sqrt().max(f32::MIN_POSITIVE);
    [0, 1, 2].map(|k| [t[k][0], t[k][1], t[k][2], n[0] / length, n[1] / length, n[2] / length, 0.0, 0.0])
}

/// A shape where it stands.
#[derive(Clone, Debug)]
pub struct Stands {
    pub shape: Arc<StoodShape>,
    pub at: [f32; 3],
    /// Radians from +x towards +y.
    pub yaw: f32,
}

/// All that stand, and the group that draws them.
#[derive(Default)]
pub struct HostStood {
    group: Option<Arc<InstanceGroup>>,
}

impl HostStood {
    pub fn stand(&mut self, all: &[Stands], to_light: [f32; 3]) {
        let mut set = Set::default();
        let mut sections: Vec<SectionVisibility> = Vec::new();
        for s in all {
            let around = Aabb { min: s.at.map(|v| v - s.shape.reach), max: s.at.map(|v| v + s.shape.reach) };
            for model in &s.shape.models {
                set.bodies.push(Body {
                    model: set.models.len(),
                    position: s.at,
                    yaw: s.yaw,
                    pitch: 0.0,
                    highlight: [0; 4],
                    sphere: (s.at, s.shape.reach),
                });
                set.models.push(Arc::clone(model));
                sections.push(Arc::new(move |frustum, _| frustum.may_see(&around)));
            }
        }
        self.group = (!set.models.is_empty()).then(|| {
            Arc::new(InstanceGroup {
                rev: CHANGES.fetch_add(1, Ordering::Relaxed),
                materials: vec![NAME.into()],
                glazing: None,
                sections,
                set,
                lighting: Lighting { direction: to_light, ..Lighting::DEFAULT },
                terrain_frequency: Some(1.0),
                built: None,
                lights: Vec::new(),
                lamp: None,
                fixtures: Default::default(),
                formation: Default::default(),
                depth_offset: None,
            })
        });
    }

    /// The stage that draws them, for the frame's `Slot::Opaque`.
    pub fn stage(&self, camera: RenderCamera) -> Option<GroundStage> {
        Some(GroundStage::of(Arc::clone(self.group.as_ref()?), camera))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shape_is_made_once_and_stands_wherever_it_is_put() {
        let shape = Arc::new(StoodShape::new(&[[0.0; 3], [3.0, 0.0, 0.0], [0.0, 4.0, 0.0]]));
        assert_eq!(shape.reach, 4.0);
        assert_eq!(shape.models[0].model.vertices[0].normal, [0.0, 0.0, 1.0]);
        let mut all = HostStood::default();
        let at = |x| Stands { shape: Arc::clone(&shape), at: [x, 0.0, 0.0], yaw: 1.0 };
        all.stand(&[at(1.0), at(9.0)], [0.0, 0.0, 1.0]);
        let two = all.group.clone().unwrap();
        assert_eq!((two.set.models.len(), two.sections.len(), two.set.bodies[1].position), (2, 2, [9.0, 0.0, 0.0]));
        all.stand(&[at(2.0)], [0.0, 0.0, 1.0]);
        let one = all.group.clone().unwrap();
        assert!(Arc::ptr_eq(&one.set.models[0], &two.set.models[0]) && one.rev != two.rev);
        all.stand(&[], [0.0, 0.0, 1.0]);
        assert!(all.group.is_none());
    }
}
