//! Live instances in the native renderer (docs/apps/studio/blockout.md,
//! "Into the running game"; docs/rewrites/native-render/objects/native-objects.md,
//! "Live instances"): once a frame the agent's instance set
//! (`agent::hot::instances::latest`, `world.instance.set`) goes to the
//! frame graph's bodies stage as one model per light model
//! (`native_render::instance_models`, `native_render::bodies::publish_instances`),
//! lit by the level's sun. The first frame says `drawn: true` in every
//! `world.instance.*` answer.
//!
//! Faces draw white where their material's base map is not read yet: the
//! model's materials are named (`InstanceGroup::materials`) and the bodies'
//! stage binds a base map per material when the group carries one.

use std::sync::{Arc, Mutex};

use agent::hot::instances::{self, Instance};
use native_render::bodies::{self, Body, BodyModel, InstanceGroup, Set};
use native_render::instance_models::{self, Face, Solid};
use native_render::model_gpu::Lighting;

/// What `quick` lights with: the sun's direction when the world has one,
/// the model path's ambient and diffuse (`Lighting::DEFAULT`); `draft` is
/// flat.
pub fn lighting(light: &str, to_sun: Option<[f32; 3]>) -> Lighting {
    match light {
        "draft" => Lighting { ambient: [1.0; 3], direction: Lighting::DEFAULT.direction, diffuse: 0.0 },
        _ => Lighting { direction: to_sun.unwrap_or(Lighting::DEFAULT.direction), ..Lighting::DEFAULT },
    }
}

/// The groups to draw for `all` (change count `rev`): one model of every
/// instance of each light model, its body at the origin.
pub fn groups(rev: u64, all: &[Instance], to_sun: Option<[f32; 3]>) -> Vec<(&'static str, InstanceGroup)> {
    instances::LIGHTS
        .iter()
        .filter_map(|light| {
            let solids: Vec<Solid> = all
                .iter()
                .filter(|i| i.light == *light)
                .map(|i| Solid {
                    faces: i
                        .hulls
                        .iter()
                        .flat_map(|h| h.faces.iter())
                        .map(|f| Face { ring: f.ring.clone(), material: f.material.clone() })
                        .collect(),
                })
                .collect();
            if solids.is_empty() {
                return None;
            }
            let built = instance_models::build(&solids);
            built.model.bounds?;
            let model = Arc::new(BodyModel { model: built.model, bases: Vec::new() });
            Some((*light, InstanceGroup {
                rev,
                materials: built.materials,
                set: Set {
                    models: vec![model],
                    bodies: vec![Body {
                        model: 0,
                        position: [0.0; 3],
                        yaw: 0.0,
                        pitch: 0.0,
                        highlight: [0; 4],
                        sphere: built.sphere,
                    }],
                },
                lighting: lighting(light, to_sun),
            }))
        })
        .collect()
}

/// The models of the set as of change count `rev`, built once per change.
static BUILT: Mutex<Option<(u64, Vec<(&'static str, InstanceGroup)>)>> = Mutex::new(None);

/// Once a frame: publishes the live instances to the frame graph, and says
/// the renderer draws them. The sun is the world's, as the frame's sun pass
/// last noted it.
pub fn frame() {
    instances::consumers().set_drawn(true);
    let (rev, all) = instances::latest();
    let to_sun = native_render::glamour::sun();
    let mut held = BUILT.lock().unwrap_or_else(|e| e.into_inner());
    if held.as_ref().is_none_or(|(r, _)| *r != rev) {
        *held = Some((rev, groups(rev, &all, to_sun)));
    }
    let out = held
        .as_ref()
        .map(|(_, g)| {
            g.iter()
                .map(|(light, group)| InstanceGroup { lighting: lighting(light, to_sun), ..group.clone() })
                .collect()
        })
        .unwrap_or_default();
    drop(held);
    bodies::publish_instances(out);
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent::hot::instances::{Face as F, Hull};

    fn one_box(material: &str, light: &str) -> Instance {
        let q = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| F { ring: vec![a, b, c, d], material: material.into() };
        Instance {
            id: "box".into(),
            light: light.into(),
            hulls: vec![Hull {
                faces: vec![
                    q([0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]),
                    q([0., 1., 0.], [1., 1., 0.], [1., 0., 0.], [0., 0., 0.]),
                    q([1., 0., 0.], [1., 1., 0.], [1., 1., 1.], [1., 0., 1.]),
                    q([0., 1., 0.], [0., 0., 0.], [0., 0., 1.], [0., 1., 1.]),
                    q([1., 1., 0.], [0., 1., 0.], [0., 1., 1.], [1., 1., 1.]),
                    q([0., 0., 0.], [1., 0., 0.], [1., 0., 1.], [0., 0., 1.]),
                ],
                planes: Vec::new(),
            }],
        }
    }

    #[test]
    fn a_snapshot_with_one_box_draws_its_material() {
        let g: Vec<_> = groups(7, &[one_box("starter/human_floor", "quick")], Some([0.0, 0.0, 1.0])).into_iter().map(|(_, g)| g).collect();
        assert_eq!(g.len(), 1);
        assert_eq!((g[0].rev, g[0].materials.as_slice()), (7, ["starter/human_floor".to_owned()].as_slice()));
        let model = &g[0].set.models[0].model;
        assert_eq!((model.draws.len(), model.draws[0].material, model.draws[0].index_count), (1, 0, 36));
        assert_eq!(g[0].set.bodies.len(), 1);
        assert_eq!(g[0].lighting.direction, [0.0, 0.0, 1.0], "lit by the level's sun");
    }

    #[test]
    fn each_light_model_is_a_group_and_draft_is_flat() {
        let mut flat = one_box("dev", "draft");
        flat.id = "flat".into();
        let g: Vec<_> = groups(1, &[one_box("dev", "quick"), flat], None).into_iter().map(|(_, g)| g).collect();
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].lighting, Lighting::DEFAULT);
        assert_eq!(g[1].lighting.diffuse, 0.0);
        assert!(groups(1, &[], None).is_empty());
    }

    #[test]
    fn the_first_frame_turns_the_drawn_switch_on() {
        // The one test that publishes: it owns the global set and switch.
        instances::consumers().set_drawn(false);
        frame();
        assert!(instances::consumers().drawn());
        assert!(bodies::instances_registered());
        instances::consumers().set_drawn(false);
    }
}
