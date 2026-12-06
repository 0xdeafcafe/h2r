//! A view's object draws, every layer's, planned where the render thread
//! takes the sealed scene (docs/rewrites/frame-scene/frame-scene.md, "6.1
//! Object planning on the render thread").
//!
//! The frame step extracts the objects into the scene (instances, parts,
//! rows, and the layer passes and items of layers 1, 5, 8, 20, 7, 2, 17
//! and the sorted list's) and takes by value what planning reads beyond
//! them ([`frame_scene::ObjectPlanInputs`]: the render clock, the
//! reflection tint, `c[20]`, the fade rows, the structure-lit streams and
//! their bytes; [`LayerPlans`]: the layers' entry state and `c[18]` row);
//! it pushes an [`ObjectsPlan`] where the opaque pass draws.
//! `native_render::Frame::plan` runs it on the render thread: each layer
//! item's passes with `c[18]` carried from item to item through the layers
//! in order, layer 3's parts with their structure-lit gather, the
//! stipple, and the pipelines' check. The sorted list's draws go to the
//! view's layer 15 (`native_layers_glue::SortedCell`), planned after this
//! in the same frame. Nothing here names guest memory or the sim's tables
//! (`render_bridge::frame_world_ratchet`); the frame's `FrameWorld` rides
//! along so the tables the frame step read live as long as the plan.

use std::sync::Arc;

use frame_scene::{FrameScene, Instance, LayerOwner, ObjectPlanInputs, View};
use native_render::object_program_gpu::{LayerPlanRefusal, LitObjects, ObjectLayerEntry, PipelineState, PlannedDraw};
use native_render::object_streams::StreamFormats;
use native_render::stage::{FrameOp, Plan};
use native_render::structure_lit::{NO_PLACEMENT, adds_streams};
use scene_extract::layout::structure_lit::{Stream, Streams};

use super::frame::{is_sorted, log_render_gap, opaque_states, sorted_draws, tap_held};
use super::{Models, ObjectsPass, frame_accumulation, objects_op};

/// One view's object layers, to plan from the sealed scene, with the
/// Halo 1 opaque parts' ops the frame step made.
pub(super) struct ObjectsPlan {
    /// The models the plan was made against: held to the draw.
    pub models: Arc<Models>,
    /// The inputs' index in the scene's `object_plans`.
    pub plan: u32,
    /// The guest's view index the stage draws in.
    pub view: u8,
    /// The view in its frame (`native_world_glue::view_token`).
    pub token: u64,
    /// The layers besides 3.
    pub layers: LayerPlans,
    /// The Halo 1 opaque parts' ops, drawn after layer 3's.
    pub h1: Vec<FrameOp>,
    /// The frame step's copy of the sim's tables, kept for the plan.
    pub world: Option<Arc<sim_bridge::frame_world::FrameWorld>>,
}

/// The object layers besides 3 a view's plan makes draws of.
pub(super) struct LayerPlans {
    /// Each layer's pass in the order its stages are pushed
    /// (`frame::ITEM_LAYERS`): the layer, its index in the scene's
    /// `layer_passes`, and the candidate each of its items came from.
    pub passes: Vec<(u8, u32, Vec<usize>)>,
    /// The state the layers enter with: the opaque pass's and the
    /// material bank's `c[18]` row, which a pass that writes it leaves to
    /// the items after it.
    pub entry: ObjectLayerEntry,
    /// Each candidate's entry in the sorted list (`frame::sorted_entries`).
    pub sorted_of: Vec<Option<usize>>,
    /// Where the sorted list's draws go, by entry, for the view's layer
    /// 15; `None` without an entry.
    pub sorted: Option<Arc<crate::native_layers_glue::SortedCell>>,
}

/// Each layer's draws with the candidate each came from, in pass order.
type Layered = Vec<(u8, Vec<(u32, PlannedDraw)>, Vec<usize>)>;

/// What planning a view's layer 3 came to.
pub(super) enum Opaque {
    /// The draws whose pipelines are resident, in the scene's instance and
    /// part order, and whether others wait on a pipeline still compiling.
    Draws(Vec<(u32, PlannedDraw)>, bool),
    /// The objects draw nothing this frame (logged).
    Dropped,
}

impl Plan for ObjectsPlan {
    fn name(&self) -> &'static str {
        "objects"
    }

    fn plan(self: Box<Self>, scene: &FrameScene) -> Vec<FrameOp> {
        let ObjectsPlan { models, plan, view, token, layers, h1, world } = *self;
        let LayerPlans { passes, entry, sorted_of, sorted } = layers;
        let frame = scene.id.frame;
        let Some((scene_view, instances, inputs)) = scene.object_plan(plan) else {
            log_render_gap(format!("objects: plan {plan} is not in frame {frame}'s scene"));
            return Vec::new();
        };
        // The layers besides 3 first: a set not resident holds the whole
        // objects pass, the sorted list's entries with it, as it did when
        // the frame step planned them.
        let (layered, pending) = match layered(&models, scene, &passes, entry, inputs, view) {
            Outcome::Draws(layered, pending) => (layered, pending),
            Outcome::Dropped => {
                render_bridge::frame_wait::planned(frame, "objects", false);
                return Vec::new();
            }
        };
        let layer_models: Arc<dyn crate::native_layers_glue::LayerModels> = Arc::<Models>::clone(&models);
        // The ops layer 3 draws between: layer 1 before it (it fills the
        // accumulation target layer 3 samples), the Halo 1 opaque parts and
        // the later layers after it.
        let mut before = Vec::new();
        let mut after = h1;
        // The sorted layers (15, 18, 19, 21) are one list in slot 9.
        let mut sorted_planned = Vec::new();
        let mut sorted_from = Vec::new();
        for (layer, planned, from) in layered {
            // Every item of the pass refused (each logged): no stage, as
            // the first person's layers.
            if planned.is_empty() {
                continue;
            }
            if is_sorted(layer) {
                sorted_planned.extend(planned);
                sorted_from.extend(from);
                continue;
            }
            let texaccum = frame_accumulation(&planned);
            let ops = crate::native_layers_glue::object_layer_ops(
                view,
                token,
                layer,
                Arc::clone(&layer_models),
                planned,
                texaccum,
            );
            if layer == 1 { before.extend(ops) } else { after.extend(ops) }
        }
        // The sorted list's draws, by entry, for the view's layer 15: left
        // whether layer 3 draws, holds or drops, as the frame step queued
        // them before layer 3 was planned.
        if let Some(cell) = sorted {
            let texaccum = frame_accumulation(&sorted_planned);
            let entries = sorted_of.iter().flatten().count();
            let draws = sorted_draws(sorted_planned, &sorted_from, &sorted_of, entries);
            *cell.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(crate::native_layers_glue::SortedDraws { draws, texaccum });
        }
        // A pipeline compiling holds its own draws and what samples what
        // they fill, not the view's: the rest draw. The frame is noted held
        // while any waits, so an agent's capture is not taken of it.
        let ops = match opaque(&models, scene, scene_view, instances, inputs, pending.accumulation) {
            Opaque::Draws(draws, waiting) => {
                render_bridge::frame_wait::planned(frame, "objects", waiting || pending.held);
                if !draws.is_empty() {
                    let texaccum = frame_accumulation(&draws);
                    let pass = ObjectsPass {
                        slot: frame_scene::ViewSlot::OpaqueBase,
                        view: 0,
                        models: Arc::clone(&models),
                        draws,
                        texaccum,
                        spheres: Default::default(),
                    };
                    before.push(objects_op(u32::from(view), pass));
                }
                before.extend(after);
                before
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
/// for: a draw whose pipeline is not resident yet waits (the rest draw), as
/// does one that samples the accumulation target while `accumulation_held`.
pub(super) fn opaque(
    models: &Models, scene: &FrameScene, view: &View, instances: &[Instance], inputs: &ObjectPlanInputs,
    accumulation_held: bool,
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
                    part.key.section,
                    part.key.part,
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
        return Opaque::Draws(draws, false);
    }
    let (gpu, colour, depth) = crate::native_world_glue::pipeline_target();
    let states = lit.frame_pipeline_states(&gpu, colour, depth, &draws);
    let (draws, _, waiting) = issue(draws, &states, accumulation_held, view.key.view);
    Opaque::Draws(draws, waiting)
}

/// What the layers' draws that wait on a pipeline still compiling hold
/// back, for the layers after them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Pending {
    /// A layer 1 draw waits: the accumulation target layer 3 and the
    /// later layers sample is not filled, so their draws that sample it
    /// wait with it.
    pub accumulation: bool,
    /// Some draw of the layers waits.
    pub held: bool,
}

/// Which of a set's draws are issued this frame: those whose pipeline is
/// resident, bar a draw that samples the accumulation target while a
/// layer 1 draw that fills it waits. A draw whose variant failed is never
/// issued. `states` and `texaccum` are the set's, draw by draw.
pub(super) fn admit(states: &[PipelineState], texaccum: &[bool], accumulation_held: bool) -> Vec<bool> {
    states.iter().zip(texaccum).map(|(state, &samples)| match state {
        PipelineState::Ready => !(samples && accumulation_held),
        PipelineState::Warming | PipelineState::Failed(_) => false,
    }).collect()
}

/// Keeps the draws of `set` that `admit` issues. Returns them with whether
/// one waits on a pipeline compiling; a draw whose variant failed is
/// logged, the waiting ones noted on the object tap.
fn issue(
    set: Vec<(u32, PlannedDraw)>, states: &[PipelineState], accumulation_held: bool, view: u8,
) -> (Vec<(u32, PlannedDraw)>, Vec<bool>, bool) {
    let texaccum: Vec<bool> = set.iter().map(|(_, d)| d.texaccum).collect();
    let keep = admit(states, &texaccum, accumulation_held);
    for state in states {
        if let PipelineState::Failed(why) = state {
            log_render_gap(format!("object pipeline: {why}: its draw is dropped"));
        }
    }
    let waits = |i: usize| !keep[i] && !matches!(states[i], PipelineState::Failed(_));
    let waiting = (0..set.len()).any(waits);
    tap_held(
        set.iter().enumerate().filter(|(i, _)| waits(*i)).map(|(_, d)| d),
        view,
        "an object pipeline is not resident yet: this draw is held while the rest draw",
    );
    let mut kept = keep.iter();
    let set = set.into_iter().filter(|_| kept.next().copied().unwrap_or(false)).collect();
    (set, keep, waiting)
}

/// What planning the layers besides 3 came to.
pub(super) enum Outcome {
    /// Each layer's draws with the candidate each came from, in pass order.
    Draws(Layered, Pending),
    /// The objects draw nothing this frame (logged).
    Dropped,
}

/// Plans each of `passes` from `scene`, item by item in the passes'
/// order, from `entry`: a pass that writes `c[18]` leaves its row to the
/// items after it, in this layer and the later ones; layer 1's draws of a
/// faded record take its stipple rows (`inputs`' layer 3 rows, the same
/// pattern; the stipple is off for the later layers). Then every pipeline
/// each layer's draws take is asked for, and a draw whose pipeline is not
/// resident yet waits alone (with the draws that sample what it fills).
/// `view`: the guest's view index, for the object tap.
pub(super) fn layered(
    models: &Models, scene: &FrameScene, passes: &[(u8, u32, Vec<usize>)], mut entry: ObjectLayerEntry,
    inputs: &ObjectPlanInputs, view: u8,
) -> Outcome {
    if passes.is_empty() {
        return Outcome::Draws(Vec::new(), Pending::default());
    }
    let mut lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
    let Some(lit) = lit.as_mut() else {
        render_bridge::gap::once("one_frame: mounted object geometry unavailable");
        return Outcome::Dropped;
    };
    let mut layered = Vec::with_capacity(passes.len());
    for (layer, index, owners) in passes {
        let layer = *layer;
        let Some(pass) = scene.layer_passes.get(*index as usize) else {
            log_render_gap(format!("objects: layer {layer}'s pass {index} is not in frame {}'s scene", scene.id.frame));
            continue;
        };
        let mut planned = Vec::new();
        let mut from = Vec::new();
        for (item, &owner) in scene.items_of(pass).iter().zip(owners) {
            let mut made = match lit.plan_layer_item(item.model, layer, scene, pass, item, &entry) {
                Ok(made) => made,
                // Retail's draw returns before drawing: nothing to match.
                Err(LayerPlanRefusal::InputsUnsupplied(_)) => continue,
                Err(why) => {
                    log_render_gap(format!(
                        "model {:#x} section {} part {} shader {:#x} layer {layer} pass {}: {why:?}",
                        item.model, item.key.section, item.key.part, item.key.shader, item.pass
                    ));
                    continue;
                }
            };
            if let LayerOwner::Object(key) = item.owner {
                let rows = if layer == 1 { inputs.fade(key.0, item.key.section) } else { None };
                made.iter_mut().for_each(|draw| draw.stipple = rows);
            }
            entry.c18 = lit.c18_after(item.model, entry.c18, &made);
            from.extend(std::iter::repeat_n(owner, made.len()));
            planned.extend(made.into_iter().map(|draw| (item.model, draw)));
        }
        layered.push((layer, planned, from));
    }
    let (gpu, colour, depth) = crate::native_world_glue::pipeline_target();
    // Every layer's variants are asked for before any draw waits, so they
    // compile together rather than a queue round per layer.
    let states: Vec<Vec<PipelineState>> =
        layered.iter().map(|(_, planned, _)| lit.frame_pipeline_states(&gpu, colour, depth, planned)).collect();
    let accumulation = layered.iter().zip(&states)
        .any(|((layer, ..), states)| *layer == 1 && states.contains(&PipelineState::Warming));
    let mut pending = Pending { accumulation, held: false };
    let layered = layered.into_iter().zip(states).map(|((layer, planned, from), states)| {
        let (planned, keep, waiting) = issue(planned, &states, accumulation, view);
        pending.held |= waiting;
        let mut kept = keep.into_iter();
        let from = from.into_iter().filter(|_| kept.next().unwrap_or(false)).collect();
        (layer, planned, from)
    }).collect();
    Outcome::Draws(layered, pending)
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

    fn entry() -> ObjectLayerEntry {
        ObjectLayerEntry {
            states: opaque_states(),
            c18: native_render::object_program_gpu::MaterialConstant18::new([0.0; 4], None, None),
        }
    }

    fn objects(plan: u32, models: Models) -> Box<ObjectsPlan> {
        Box::new(ObjectsPlan {
            models: Arc::new(models),
            plan,
            view: 0,
            token: 0,
            layers: LayerPlans { passes: Vec::new(), entry: entry(), sorted_of: Vec::new(), sorted: None },
            h1: vec![bind(), bind()],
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

    /// The sorted list's entries are left for the view's layer 15 even
    /// when layer 3 draws nothing: one list of draws per entry.
    #[test]
    fn the_sorted_entries_are_left_when_layer_3_drops() {
        let (scene, plan) = scene();
        let cell: Arc<crate::native_layers_glue::SortedCell> = Arc::default();
        let mut objects = objects(plan, Models::default());
        objects.layers.sorted_of = vec![Some(0), None, Some(1)];
        objects.layers.sorted = Some(Arc::clone(&cell));
        assert!(objects.plan(&scene).is_empty());
        let left = cell.lock().unwrap().take().expect("the sorted draws are left");
        assert_eq!(left.draws.len(), 2);
        assert!(left.draws.iter().all(Vec::is_empty) && left.texaccum.is_none());
    }

    /// Layer passes without the mounted geometry drop the whole objects
    /// pass: nothing is drawn and the sorted entries get no draws.
    #[test]
    fn layer_passes_without_mounted_geometry_drop_the_sorted_entries_too() {
        let (scene, plan) = scene();
        let cell: Arc<crate::native_layers_glue::SortedCell> = Arc::default();
        let mut objects = objects(plan, Models::default());
        objects.layers.passes = vec![(15, 0, vec![0])];
        objects.layers.sorted_of = vec![Some(0)];
        objects.layers.sorted = Some(Arc::clone(&cell));
        assert!(objects.plan(&scene).is_empty());
        assert!(cell.lock().unwrap().is_none());
    }

    /// One variant still compiling holds its own draw: the resident ones
    /// are issued, and a variant that failed is never issued.
    #[test]
    fn a_warming_pipeline_holds_only_its_own_draw() {
        use PipelineState::*;
        let states = [Ready, Warming, Ready, Failed("shader variant compilation failed")];
        assert_eq!(admit(&states, &[false; 4], false), [true, false, true, false]);
    }

    /// A draw that samples the accumulation target waits while a layer 1
    /// draw that fills it waits; draws that do not sample it still draw.
    #[test]
    fn accumulation_samplers_wait_with_the_draw_that_fills_it() {
        use PipelineState::*;
        let states = [Ready, Ready, Ready];
        assert_eq!(admit(&states, &[true, false, true], true), [false, true, false]);
        assert_eq!(admit(&states, &[true, false, true], false), [true, true, true]);
    }
}
