//! Layer 3's object draws, planned where the render thread takes the
//! sealed scene (docs/rewrites/frame-scene/frame-scene.md, "6.1 Object
//! planning on the render thread").
//!
//! The frame step extracts the objects into the scene (instances, parts,
//! rows) and takes by value what planning reads beyond them
//! ([`frame_scene::ObjectPlanInputs`]: the render clock, the reflection
//! tint, `c[20]`, the fade rows, the structure-lit streams and their
//! bytes); it pushes an [`ObjectsPlan`] where the opaque pass draws.
//! `native_render::Frame::plan` runs it on the render thread: each part's
//! draw, its structure-lit gather, its stipple, and the pipelines' check.
//! Nothing here names guest memory or the sim's tables
//! (`render_bridge::frame_world_ratchet`); the frame's `FrameWorld` rides
//! along so the tables the frame step read live as long as the plan.

use std::sync::Arc;

use frame_scene::{FrameScene, Instance, ObjectPlanInputs, View};
use native_render::object_program_gpu::{LitObjects, PlannedDraw};
use native_render::object_streams::StreamFormats;
use native_render::stage::{FrameOp, Plan};
use native_render::structure_lit::{NO_PLACEMENT, adds_streams};
use scene_extract::layout::structure_lit::{Stream, Streams};

use super::frame::{log_render_gap, opaque_states, tap_held};
use super::{Models, ObjectsPass, frame_accumulation, objects_op};

/// One view's layer 3, to plan from the sealed scene, with the ops the
/// frame step made around it.
pub(super) struct ObjectsPlan {
    /// The models the plan was made against: held to the draw.
    pub models: Arc<Models>,
    /// The inputs' index in the scene's `object_plans`.
    pub plan: u32,
    /// The guest's view index the stage draws in.
    pub view: u8,
    /// Layer 1's ops, which fill the accumulation target layer 3 samples.
    pub before: Vec<FrameOp>,
    /// The Halo 1 opaque parts' and the later layers' ops.
    pub after: Vec<FrameOp>,
    /// The frame step's copy of the sim's tables, kept for the plan.
    pub world: Option<Arc<sim_bridge::frame_world::FrameWorld>>,
}

/// What planning a view's layer 3 came to.
pub(super) enum Opaque {
    /// Every part's draw, in the scene's instance and part order.
    Draws(Vec<(u32, PlannedDraw)>),
    /// A pipeline is still compiling: the objects are held for the frame.
    Held,
    /// The objects draw nothing this frame (logged).
    Dropped,
}

impl Plan for ObjectsPlan {
    fn name(&self) -> &'static str {
        "objects"
    }

    fn plan(self: Box<Self>, scene: &FrameScene) -> Vec<FrameOp> {
        let ObjectsPlan { models, plan, view, mut before, after, world } = *self;
        let frame = scene.id.frame;
        let Some((scene_view, instances, inputs)) = scene.object_plan(plan) else {
            log_render_gap(format!("objects: plan {plan} is not in frame {frame}'s scene"));
            return Vec::new();
        };
        let ops = match opaque(&models, scene, scene_view, instances, inputs) {
            Opaque::Draws(draws) => {
                render_bridge::frame_wait::planned(frame, "objects", false);
                if !draws.is_empty() {
                    let texaccum = frame_accumulation(&draws);
                    let pass = ObjectsPass {
                        slot: frame_scene::ViewSlot::OpaqueBase,
                        view: 0,
                        models: Arc::clone(&models),
                        draws,
                        texaccum,
                    };
                    before.push(objects_op(u32::from(view), pass));
                }
                before.extend(after);
                before
            }
            Opaque::Held => {
                render_bridge::frame_wait::planned(frame, "objects", true);
                Vec::new()
            }
            Opaque::Dropped => {
                render_bridge::frame_wait::planned(frame, "objects", false);
                Vec::new()
            }
        };
        drop(world);
        ops
    }
}

/// Plans `instances` (`view`'s, the objects stage's) from `scene` and
/// `inputs`: each part's draw from its instance and rows, the structure's
/// streams for a structure-lit part, the fade's stipple rows, `c[20]`
/// carried from draw to draw; then every pipeline the draws take is asked
/// for, and a set not resident yet is held.
pub(super) fn opaque(
    models: &Models, scene: &FrameScene, view: &View, instances: &[Instance], inputs: &ObjectPlanInputs,
) -> Opaque {
    let entry = opaque_states();
    let mut lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
    let Some(lit) = lit.as_mut() else {
        render_bridge::gap::once("one_frame: mounted object geometry unavailable");
        return Opaque::Dropped;
    };
    let formats = inputs.stream_formats.as_deref().map(StreamFormats::from_bytes);
    let mut row20 = inputs.row20;
    let mut draws = Vec::new();
    native_render::object_tap::begin_frame(scene.id.frame);
    for instance in instances {
        if native_render::object_tap::armed() == Some(instance.key.0) {
            // Every part the scene holds for it: kept as planned until an
            // encode's packet replaces it.
            for part in scene.parts_of(instance) {
                native_render::object_tap::note_planned(
                    &format!("objects:view{}:planned", view.key.view),
                    part.key.part as usize,
                    part.key.implementation,
                );
            }
        }
        let model = Some(models.drawn_model(instance.model, inputs.tint))
            .filter(|&m| lit.has(m))
            .unwrap_or(instance.model);
        for part in scene.parts_of(instance) {
            let section = inputs.structure_lit(instance.key.0, part.key.section);
            let placement = section.map_or(NO_PLACEMENT, |s| s.placement);
            let structure_lit = adds_streams(part.key.implementation, placement);
            let planned = lit
                .plan_part_of(
                    model,
                    scene,
                    instance,
                    part,
                    &entry,
                    inputs.time,
                    view.structure_parameters.as_ref(),
                    structure_lit,
                    row20,
                )
                .and_then(|mut draw| {
                    if structure_lit {
                        gather(lit, model, &mut draw, inputs, section, formats.as_ref())?;
                    }
                    Ok(draw)
                });
            let mut draw = match planned {
                Ok(draw) => draw,
                Err(why) => {
                    if native_render::object_tap::armed() == Some(instance.key.0) {
                        native_render::object_tap::note_plan_refusal(
                            &format!("objects:view{}:plan", view.key.view),
                            format!("part {} implementation {}: the plan refused it: {why}", part.key.part, part.key.implementation),
                        );
                    }
                    log_render_gap(format!("model {:#x} part {:?}: {why}", instance.model, part.key));
                    continue;
                }
            };
            draw.stipple = inputs.fade(instance.key.0, part.key.section);
            row20 = lit.row20_after(model, row20, &draw);
            draws.push((model, draw));
        }
    }
    if draws.is_empty() {
        return Opaque::Draws(draws);
    }
    let (gpu, colour, depth) = crate::native_world_glue::pipeline_target();
    match lit.frame_pipelines_ready(&gpu, colour, depth, &draws) {
        Ok(true) => Opaque::Draws(draws),
        Ok(false) => {
            tap_held(&draws, view.key.view, "an object pipeline is not resident yet: the whole objects pass is held for the frame");
            Opaque::Held
        }
        Err(why) => {
            tap_held(&draws, view.key.view, &format!("object pipeline: {why}: the whole objects pass is dropped for the frame"));
            log_render_gap(format!("object pipeline: {why}"));
            Opaque::Dropped
        }
    }
}

/// The structure streams a structure-lit part's draw adds
/// (`LitObjects::fill_structure_lit`), from what the frame step took: the
/// section's streams, the format table and the streams' bytes.
fn gather(
    lit: &LitObjects, model: u32, draw: &mut PlannedDraw, inputs: &ObjectPlanInputs,
    section: Option<&frame_scene::StructureLitSection>, formats: Option<&StreamFormats>,
) -> Result<(), String> {
    let section = section.ok_or("its lightmap placement was not taken")?;
    let taken = section.streams.clone()?;
    let stream = |s: frame_scene::StructureStream| Stream { kind: s.kind, stride: s.stride, data: s.data };
    let streams = Streams { colour: taken.colour.map(stream), lighting: taken.lighting.map(stream) };
    let formats = formats.ok_or("the stream format table does not read")?;
    lit.fill_structure_lit(model, draw, streams, formats, &|at, len| inputs.bytes(at, len).map(<[u8]>::to_vec))
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_scene::{SceneBuilder, SceneId, Stamp, ViewKey, ViewKind};
    use frame_types::TargetRef;

    fn bind() -> FrameOp {
        FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth }
    }

    /// A sealed scene of one game view and its (empty) object plan.
    fn scene() -> (Arc<FrameScene>, u32) {
        let mut b = SceneBuilder::default();
        b.begin(SceneId { frame: 4, ..SceneId::default() });
        let key = ViewKey { kind: ViewKind::Game, player: 0, view: 0 };
        let camera = frame_scene::RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 70f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        };
        b.open_view(key, camera).unwrap();
        let plan = b.push_object_plan(ObjectPlanInputs::default()).unwrap();
        (b.seal(Stamp::default()).unwrap(), plan)
    }

    fn objects(plan: u32, models: Models) -> Box<ObjectsPlan> {
        Box::new(ObjectsPlan {
            models: Arc::new(models),
            plan,
            view: 0,
            before: vec![bind()],
            after: vec![bind(), bind()],
            world: None,
        })
    }

    /// With the mounted geometry gone the objects draw nothing, the layers
    /// around them included, as the frame step's return did.
    #[test]
    fn a_plan_without_mounted_geometry_draws_nothing() {
        let (scene, plan) = scene();
        assert!(objects(plan, Models::default()).plan(&scene).is_empty());
    }

    /// A plan its scene does not hold draws nothing, and says so.
    #[test]
    fn a_plan_missing_from_its_scene_draws_nothing() {
        let (scene, plan) = scene();
        assert!(objects(plan + 1, Models::default()).plan(&scene).is_empty());
    }
}
