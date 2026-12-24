//! A view's object draws, every layer's, planned where the render thread
//! takes the sealed scene (docs/engine/frame-scene/frame-scene.md, "6.1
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
//! (`render_bridge::frame_world_ratchet`): the frame step reads the tables
//! and the plan owns only what it was handed.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use frame_scene::{FrameScene, Instance, InstanceKey, LayerOwner, ObjectPlanInputs, View};
use native_render::object_program_gpu::{
    LayerPlanRefusal, LitObjects, MaterialConstant18, ObjectLayerEntry, PipelineState, PlannedDraw,
};
use native_render::object_streams::StreamFormats;
use native_render::stage::{FrameOp, Plan};
use scene_extract::layout::structure_lit::{NO_PLACEMENT, Stream, Streams, adds_streams};

use super::frame::{is_sorted, log_render_gap, opaque_states, sorted_draws, tap_held};
use super::{Models, ObjectsPass, frame_accumulation, objects_op};

/// One view's object layers, to plan from the sealed scene, with the
/// Halo 1 opaque parts' ops the frame step made.
pub(super) struct ObjectsPlan {
    pub formation: Option<super::formation::Formation>,
    /// The models the plan was made against: held to the draw.
    pub models: Arc<Models>,
    /// The inputs' index in the scene's `object_plans`.
    pub plan: u32,
    /// The guest's view index the stage draws in.
    pub view: u8,
    /// The view in its frame (`native_world_glue::view_token`).
    pub token: u64,
    /// The view's own player, whose body (the third-person model, opaque
    /// parts) the plan keeps out of the view's draws and into the mirrors'
    /// ([`split_by`]) with each object attached to it (a held weapon);
    /// empty when the mirrors do not draw it.
    pub own_body: Vec<u32>,
    /// The layers besides 3.
    pub layers: LayerPlans,
    /// The Halo 1 opaque parts' ops, drawn after layer 3's.
    pub h1: Vec<FrameOp>,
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

/// Each layer's draws with the candidate each came from and each draw's
/// pipeline at the start of the frame, in pass order.
type Layered = Vec<(u8, Vec<(u32, PlannedDraw)>, Vec<usize>, Vec<PipelineState>)>;

/// What planning a view's layer 3 came to.
pub(super) enum Opaque {
    /// Every part's draw, in the scene's instance and part order, with
    /// each draw's pipeline at the start of the frame.
    Draws(Vec<(u32, PlannedDraw)>, Vec<PipelineState>),
    /// The objects draw nothing this frame (logged).
    Dropped,
}

impl Plan for ObjectsPlan {
    fn name(&self) -> &'static str {
        "objects"
    }

    fn plan(self: Box<Self>, scene: &FrameScene) -> Vec<FrameOp> {
        let ObjectsPlan { models, formation, plan, view, token, own_body, layers, h1 } = *self;
        let LayerPlans { passes, mut entry, sorted_of, sorted } = layers;
        let frame = scene.id.frame;
        let Some((scene_view, instances, inputs)) = scene.object_plan(plan) else {
            log_render_gap(format!("objects: plan {plan} is not in frame {frame}'s scene"));
            return Vec::new();
        };
        // In retail's order (`render_scene_passes`, `0x0002bcd0`): layer
        // 1, then layer 3's parts, then the later layers, the material
        // bank's `c[18]` and `c[20]` rows carried through all three
        // ([`layer_order`]). No mounted geometry drops the whole objects
        // pass, the sorted list's entries with it, as it did when the
        // frame step planned them.
        let (first, later) = layer_order(passes);
        let mut drawn = match layered(&models, scene, &first, &mut entry, inputs) {
            Outcome::Draws(drawn) => drawn,
            Outcome::Dropped => {
                render_bridge::frame_wait::planned(frame, "objects", false);
                return Vec::new();
            }
        };
        let opaque =
            opaque_from(&models, scene, scene_view, instances, inputs, &mut entry.c18, crate::native_world_glue::pipeline_target);
        match layered(&models, scene, &later, &mut entry, inputs) {
            Outcome::Draws(more) => drawn.extend(more),
            Outcome::Dropped => {
                render_bridge::frame_wait::planned(frame, "objects", false);
                return Vec::new();
            }
        }
        let layered = drawn;
        // An object whose layer 1 or 3 pipeline is still compiling is held
        // whole, in every layer: drawing the parts whose pipelines were
        // resident showed a cold boot's vehicles as a few dark fragments.
        let mut held = held_objects(
            layered.iter().flat_map(|(layer, planned, _, states)| set_facts(*layer, planned, states)),
        );
        if let Opaque::Draws(draws, states) = &opaque {
            held.extend(held_objects(set_facts(3, draws, states)));
        }
        let mut waiting = false;
        let layer_models: Arc<dyn crate::native_layers_glue::LayerModels> = Arc::<Models>::clone(&models);
        // The ops layer 3 draws between: layer 1 before it (it fills the
        // accumulation target layer 3 samples), the Halo 1 opaque parts and
        // the later layers after it.
        let mut before = Vec::new();
        let mut after = h1;
        // The sorted layers (15, 18, 19, 21) are one list in slot 9.
        let mut sorted_planned = Vec::new();
        let mut sorted_from = Vec::new();
        for (layer, planned, from, states) in layered {
            let (planned, keep, waits) = issue(planned, &states, &held, view);
            waiting |= waits;
            let mut kept = keep.into_iter();
            let from: Vec<usize> = from.into_iter().filter(|_| kept.next().unwrap_or(false)).collect();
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
        // A pipeline compiling holds its own object, not the view: the
        // other objects draw. The frame is noted held while any waits, so an
        // agent's capture is not taken of it.
        match opaque {
            Opaque::Draws(draws, states) => {
                let (mut draws, _, waits) = issue(draws, &states, &held, view);
                if let Some(f) = formation {
                    for (_, d) in &mut draws {
                        d.formation = f.for_body(scene.id.map_epoch, d.instance);
                    }
                }
                render_bridge::frame_wait::planned(frame, "objects", waiting || waits);
                // The owner's body draws in the mirrors alone.
                let (draws, own) = split_by(draws, |(_, d)| d.instance, &own_body.iter().map(|&h| InstanceKey(h)).collect::<Vec<_>>());
                if !draws.is_empty() || !own.is_empty() {
                    let texaccum = frame_accumulation(&draws);
                    let pass = ObjectsPass {
                        slot: frame_scene::ViewSlot::OpaqueBase,
                        view: 0,
                        models: Arc::clone(&models),
                        draws,
                        mirror_extra: own,
                        mirror_bodies: Vec::new(),
                        texaccum,
                        spheres: Default::default(),
                        bodies_after: 0,
                        sky: false,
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
        }
    }
}

/// The target mode enables stippling only for layers 1 and 3.
pub(super) fn stipple(inputs: &ObjectPlanInputs, key: InstanceKey, section: u16, layer: u8) -> Option<[u32; 32]> {
    match layer {
        1 | 3 => inputs.fade(key.0, section),
        _ => None,
    }
}

/// `items` without the ones whose instance is `own`, and those alone: the
/// view's draws and the mirrors'. With no `own` every item is the view's.
pub(super) fn split_by<T>(items: Vec<T>, instance: impl Fn(&T) -> InstanceKey, own: &[InstanceKey]) -> (Vec<T>, Vec<T>) {
    let (mine, rest): (Vec<T>, Vec<T>) = items.into_iter().partition(|item| own.contains(&instance(item)));
    (rest, mine)
}

/// Plans `instances` (`view`'s, the objects stage's) from `scene` and
/// `inputs`: each part's draw from its instance and rows, the structure's
/// streams for a structure-lit part, the fade's stipple rows, `c[20]`
/// carried from draw to draw; then every pipeline the draws take is asked
/// for on `target`'s device and formats (asked only for a draw), each
/// draw's state returned with it for [`issue`]. The game's plan and a host
/// with no game (`host::HostObjects`) both plan here.
pub(super) fn opaque(
    models: &Models, scene: &FrameScene, view: &View, instances: &[Instance], inputs: &ObjectPlanInputs,
    target: impl FnOnce() -> (wgpu::Device, wgpu::TextureFormat, wgpu::TextureFormat),
) -> Opaque {
    let mut c18 = MaterialConstant18::new([0.0; 4], None, None).with_row20(inputs.row20);
    opaque_from(models, scene, view, instances, inputs, &mut c18, target)
}

/// [`opaque`] from the material bank's rows `c18` (its `c[20]` row the
/// one the first part reads), left as the parts leave them
/// ([`LitObjects::c18_after`]): a part whose pass writes `c[18]` leaves
/// its row to the layers drawn after layer 3.
pub(super) fn opaque_from(
    models: &Models, scene: &FrameScene, view: &View, instances: &[Instance], inputs: &ObjectPlanInputs,
    c18: &mut MaterialConstant18, target: impl FnOnce() -> (wgpu::Device, wgpu::TextureFormat, wgpu::TextureFormat),
) -> Opaque {
    let entry = opaque_states();
    let mut lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
    let Some(lit) = lit.as_mut() else {
        render_bridge::gap::once("one_frame: mounted object geometry unavailable");
        return Opaque::Dropped;
    };
    let formats = inputs.stream_formats.as_deref().map(StreamFormats::from_bytes);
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
                    c18.row20(),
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
            draw.stipple = stipple(inputs, instance.key, part.key.section, 3);
            *c18 = lit.c18_after(model, *c18, std::slice::from_ref(&draw));
            draws.push((model, draw));
        }
    }
    if draws.is_empty() {
        return Opaque::Draws(draws, Vec::new());
    }
    let (gpu, colour, depth) = target();
    let states = lit.frame_pipeline_states(&gpu, colour, depth, &draws);
    Opaque::Draws(draws, states)
}

/// Whether a draw on `layer` holds its object while its variant compiles:
/// layer 3, the object's opaque parts, and layer 1, which writes the depth
/// and the accumulation layer 3 draws over, as in the first person's view
/// (`native_first_person_glue::holds_view`). A later layer's draw (an
/// illumination, a reflection, a sorted part) still compiling waits alone.
pub(super) fn holds_object(layer: u8) -> bool {
    matches!(layer, 1 | 3)
}

/// A set's draws as [`held_objects`] reads them: the layer, the object and
/// the draw's pipeline.
fn set_facts<'a>(
    layer: u8, set: &'a [(u32, PlannedDraw)], states: &'a [PipelineState],
) -> impl Iterator<Item = (u8, InstanceKey, &'a PipelineState)> + 'a {
    set.iter().zip(states).map(move |((_, d), s)| (layer, d.instance, s))
}

/// The objects held this frame: each with a draw on a layer that holds it
/// ([`holds_object`]) whose pipeline is still compiling. A held object
/// draws nothing in any layer, so it never shows only the parts whose
/// pipelines are resident.
pub(super) fn held_objects<'a>(
    draws: impl IntoIterator<Item = (u8, InstanceKey, &'a PipelineState)>,
) -> HashSet<InstanceKey> {
    draws
        .into_iter()
        .filter(|(layer, _, state)| holds_object(*layer) && **state == PipelineState::Warming)
        .map(|(_, instance, _)| instance)
        .collect()
}

/// Which of a set's draws are issued this frame: those whose pipeline is
/// resident and whose object is not `held`. A draw whose variant failed is
/// never issued. `states` and `instances` are the set's, draw by draw.
pub(super) fn admit(states: &[PipelineState], instances: &[InstanceKey], held: &HashSet<InstanceKey>) -> Vec<bool> {
    states.iter().zip(instances).map(|(state, instance)| match state {
        PipelineState::Ready => !held.contains(instance),
        PipelineState::Warming | PipelineState::Failed(_) => false,
    }).collect()
}

/// Keeps the draws of `set` that `admit` issues. Returns them, which were
/// kept, and whether one waits (on its pipeline or its object's); a draw
/// whose variant failed is logged, the waiting ones noted on the object tap.
pub(super) fn issue(
    set: Vec<(u32, PlannedDraw)>, states: &[PipelineState], held: &HashSet<InstanceKey>, view: u8,
) -> (Vec<(u32, PlannedDraw)>, Vec<bool>, bool) {
    let instances: Vec<InstanceKey> = set.iter().map(|(_, d)| d.instance).collect();
    let keep = admit(states, &instances, held);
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
        "an object pipeline is not resident yet: a layer 1 or 3 one holds the whole object, a later layer's only its own draw",
    );
    let mut kept = keep.iter();
    let set = set.into_iter().filter(|_| kept.next().copied().unwrap_or(false)).collect();
    (set, keep, waiting)
}

/// What planning the layers besides 3 came to.
pub(super) enum Outcome {
    /// Each layer's draws with the candidate each came from and their
    /// pipelines, in pass order.
    Draws(Layered),
    /// The objects draw nothing this frame (logged).
    Dropped,
}

/// `passes` (in [`LayerPlans::passes`]' order) as the plan draws them
/// around layer 3's parts: layer 1's before them, every other layer's
/// after, each side in its order. Retail's scene passes draw layer 1, then
/// 3, then 5, 8, 20, 7 and the rest (`render_scene_passes`, `0x0002bcd0`),
/// so the `c[18]` row a layer-3 part's pass writes is what a later layer's
/// pass that reads the register unset takes.
fn layer_order(passes: Vec<(u8, u32, Vec<usize>)>) -> (Vec<(u8, u32, Vec<usize>)>, Vec<(u8, u32, Vec<usize>)>) {
    passes.into_iter().partition(|(layer, ..)| *layer == 1)
}

/// Plans each of `passes` from `scene`, item by item in the passes'
/// order, from `entry`, which it leaves as the last draw does: a pass that
/// writes `c[18]` leaves its row to the items after it, in this layer and
/// the later ones; layer 1's draws of a
/// faded record take its stipple rows (`inputs`' layer 3 rows, the same
/// pattern; the stipple is off for the later layers). Then every pipeline
/// each layer's draws take is asked for, each draw's state returned with
/// it for [`issue`].
pub(super) fn layered(
    models: &Models, scene: &FrameScene, passes: &[(u8, u32, Vec<usize>)], entry: &mut ObjectLayerEntry,
    inputs: &ObjectPlanInputs,
) -> Outcome {
    if passes.is_empty() {
        return Outcome::Draws(Vec::new());
    }
    // The mounted PRT streams layer 5's PRT items read, taken before the
    // draw set is locked (the coverage is never read under it here).
    let prt_streams = prt_streams(models, scene, passes);
    let formats = inputs.stream_formats.as_deref().map(StreamFormats::from_bytes);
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
            let mut made = match lit.plan_layer_item(item.model, layer, scene, pass, item, entry) {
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
            if item.prt.is_some()
                && let Err(why) = fill_prt(lit, item.model, &mut made, prt_streams.get(&item.model), formats.as_ref())
            {
                log_render_gap(format!(
                    "model {:#x} section {} part {} shader {:#x} layer {layer} pass {}: PRT stream: {why}",
                    item.model, item.key.section, item.key.part, item.key.shader, item.pass
                ));
                continue;
            }
            if let LayerOwner::Object(key) = item.owner {
                let rows = stipple(inputs, key, item.key.section, layer);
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
    let layered = layered.into_iter().map(|(layer, planned, from)| {
        let states = lit.frame_pipeline_states(&gpu, colour, depth, &planned);
        (layer, planned, from, states)
    }).collect();
    Outcome::Draws(layered)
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

/// The mounted PRT stream of each model whose layer items in `passes`
/// carry one (`ModelCoverage::prt`), or why it is missing.
fn prt_streams(
    models: &Models, scene: &FrameScene, passes: &[(u8, u32, Vec<usize>)],
) -> HashMap<u32, Result<Arc<tags::model::PrtGeometry>, String>> {
    let coverage = models.coverage.read().unwrap_or_else(|e| e.into_inner());
    let mut out = HashMap::new();
    for (_, index, _) in passes {
        let Some(pass) = scene.layer_passes.get(*index as usize) else { continue };
        for item in scene.items_of(pass).iter().filter(|item| item.prt.is_some()) {
            out.entry(item.model).or_insert_with(|| {
                match coverage.get(&map::TagId(item.model)).map(|c| c.prt.clone()) {
                    Some(Some(stream)) => stream,
                    Some(None) => Err("its model has no PRT stream".to_owned()),
                    None => Err("its model has no coverage".to_owned()),
                }
            });
        }
    }
    out
}

/// Gathers the PRT stream of each of a layer-5 item's draws
/// (`LitObjects::fill_prt`) from the model's mounted stream: the item's
/// `PrtStream::data` is the byte offset of its section's vertices in it.
fn fill_prt(
    lit: &LitObjects, model: u32, draws: &mut [PlannedDraw], stream: Option<&Result<Arc<tags::model::PrtGeometry>, String>>,
    formats: Option<&StreamFormats>,
) -> Result<(), String> {
    let stream = stream.ok_or("its model's stream was not taken")?.as_ref().map_err(String::clone)?;
    let formats = formats.ok_or("the stream format table does not read")?;
    let read = |at: u32, len: usize| stream.vertices.get(at as usize..).and_then(|v| v.get(..len)).map(<[u8]>::to_vec);
    draws.iter_mut().try_for_each(|draw| lit.fill_prt(model, draw, formats, &read))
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
            formation: None,
            plan,
            view: 0,
            token: 0,
            own_body: Vec::new(),
            layers: LayerPlans { passes: Vec::new(), entry: entry(), sorted_of: Vec::new(), sorted: None },
            h1: vec![bind(), bind()],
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

    /// A layer 3 variant still compiling holds its whole object, in every
    /// layer: a cold boot's Warthog drew only the few dark parts whose
    /// pipelines were resident. The other objects draw, and a variant that
    /// failed is never issued.
    #[test]
    fn a_warming_body_pipeline_holds_its_whole_object() {
        use PipelineState::*;
        let (warthog, ghost) = (InstanceKey(1), InstanceKey(2));
        let states = [Ready, Warming, Ready, Ready, Failed("shader variant compilation failed")];
        let layers = [3u8, 3, 3, 3, 3];
        let objects = [warthog, warthog, warthog, ghost, ghost];
        let held = held_objects(layers.iter().zip(&objects).zip(&states).map(|((&l, &o), s)| (l, o, s)));
        assert_eq!(held, HashSet::from([warthog]));
        assert_eq!(admit(&states, &objects, &held), [false, false, false, true, false]);
        // Its draws in the other layers wait with it.
        assert_eq!(admit(&[Ready, Ready], &[warthog, ghost], &held), [false, true]);
    }

    /// Layer 1 (the depth and the accumulation layer 3 samples) holds its
    /// object as layer 3 does; a later layer's variant compiling waits
    /// alone, so a slow illumination never hides the body.
    #[test]
    fn layer_1_holds_its_object_and_a_later_layer_waits_alone() {
        use PipelineState::*;
        let (a, b) = (InstanceKey(1), InstanceKey(2));
        let facts = [(1u8, a, &Warming), (7, b, &Warming), (3, b, &Ready)];
        let held = held_objects(facts);
        assert_eq!(held, HashSet::from([a]));
        assert_eq!(admit(&[Ready, Warming, Ready], &[a, b, b], &held), [false, false, true]);
        assert!(holds_object(1) && holds_object(3));
        assert!(!holds_object(7) && !holds_object(15) && !holds_object(20));
    }

    /// Layer 1 plans before layer 3's parts and every other layer after
    /// them, each in its pass order, as retail's scene passes draw them:
    /// the `c[18]` row a layer-3 part leaves reaches layer 7.
    #[test]
    fn layer_1_plans_before_layer_3_and_the_rest_after_it() {
        let passes: Vec<(u8, u32, Vec<usize>)> =
            super::super::frame::ITEM_LAYERS.iter().enumerate().map(|(i, &l)| (l, i as u32, vec![i])).collect();
        let (first, later) = layer_order(passes);
        assert_eq!(first, [(1, 0, vec![0])]);
        let later: Vec<u8> = later.iter().map(|p| p.0).collect();
        assert_eq!(later, &super::super::frame::ITEM_LAYERS[1..]);
        assert!(later.contains(&7), "layer 7 is planned after layer 3");
    }
}

#[cfg(test)]
mod own_body_tests {
    use super::*;

    #[test]
    fn the_owners_draws_leave_the_view_and_go_to_the_mirrors() {
        let draws = vec![(0u32, InstanceKey(1)), (1, InstanceKey(9)), (2, InstanceKey(2)), (3, InstanceKey(9))];
        let (view, mirrors) = split_by(draws.clone(), |d| d.1, &[InstanceKey(9)]);
        assert_eq!(view, [(0, InstanceKey(1)), (2, InstanceKey(2))]);
        assert_eq!(mirrors, [(1, InstanceKey(9)), (3, InstanceKey(9))]);
        let (view, mirrors) = split_by(draws.clone(), |d| d.1, &[]);
        assert_eq!((view, mirrors.len()), (draws, 0), "no owner to keep out: the view draws all");
    }

    /// The owner's body walk takes its attachments: the held weapons (one
    /// a hand when dual wielding) draw with the body in the mirrors, never
    /// in the view.
    #[test]
    fn the_weapons_the_owner_holds_leave_the_view_with_its_body() {
        let draws = vec![(0u32, InstanceKey(1)), (1, InstanceKey(9)), (2, InstanceKey(5)), (3, InstanceKey(6))];
        let (view, mirrors) = split_by(draws, |d| d.1, &[InstanceKey(9), InstanceKey(5), InstanceKey(6)]);
        assert_eq!(view, [(0, InstanceKey(1))]);
        assert_eq!(mirrors.len(), 3, "the body and both hands' weapons");
    }
}
