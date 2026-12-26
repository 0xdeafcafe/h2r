//! Planning a view's layer-3 object parts from a sealed scene
//! (docs/engine/frame-scene/frame-scene.md, "6.1 Object planning on the
//! render thread"): the game's plan (`native_objects_glue/plan.rs`) and a
//! host with no game ([`crate::host::HostObjects`]) both plan here.

use super::*;
use frame_scene::{Instance, ObjectPlanInputs};
use native_render::object_program_gpu::{MaterialConstant18, PipelineState};
use scene_extract::layout::structure_lit::{NO_PLACEMENT, Stream, Streams, adds_streams};

/// What planning a view's layer 3 came to.
pub enum Opaque {
    /// Every part's draw, in the scene's instance and part order, with
    /// each draw's pipeline at the start of the frame.
    Draws(Vec<(u32, PlannedDraw)>, Vec<PipelineState>),
    /// The objects draw nothing this frame (logged).
    Dropped,
}

/// The target mode enables stippling only for layers 1 and 3.
pub fn stipple(inputs: &ObjectPlanInputs, key: InstanceKey, section: u16, layer: u8) -> Option<[u32; 32]> {
    match layer {
        1 | 3 => inputs.fade(key.0, section),
        _ => None,
    }
}

/// Plans `instances` (`view`'s, the objects stage's) from `scene` and
/// `inputs`: each part's draw from its instance and rows, the structure's
/// streams for a structure-lit part, the fade's stipple rows, `c[20]`
/// carried from draw to draw; then every pipeline the draws take is asked
/// for on `target`'s device and formats (asked only for a draw), each
/// draw's state returned with it for [`issue`]. The game's plan and a host
/// with no game (`host::HostObjects`) both plan here.
pub fn opaque(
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
pub fn opaque_from(
    models: &Models, scene: &FrameScene, view: &View, instances: &[Instance], inputs: &ObjectPlanInputs,
    c18: &mut MaterialConstant18, target: impl FnOnce() -> (wgpu::Device, wgpu::TextureFormat, wgpu::TextureFormat),
) -> Opaque {
    let entry = opaque_states();
    let mut lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
    let Some(lit) = lit.as_mut() else {
        gap::once("one_frame: mounted object geometry unavailable");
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
pub fn holds_object(layer: u8) -> bool {
    matches!(layer, 1 | 3)
}

/// A set's draws as [`held_objects`] reads them: the layer, the object and
/// the draw's pipeline.
pub fn set_facts<'a>(
    layer: u8, set: &'a [(u32, PlannedDraw)], states: &'a [PipelineState],
) -> impl Iterator<Item = (u8, InstanceKey, &'a PipelineState)> + 'a {
    set.iter().zip(states).map(move |((_, d), s)| (layer, d.instance, s))
}

/// The objects held this frame: each with a draw on a layer that holds it
/// ([`holds_object`]) whose pipeline is still compiling. A held object
/// draws nothing in any layer, so it never shows only the parts whose
/// pipelines are resident.
pub fn held_objects<'a>(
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
pub fn admit(states: &[PipelineState], instances: &[InstanceKey], held: &HashSet<InstanceKey>) -> Vec<bool> {
    states.iter().zip(instances).map(|(state, instance)| match state {
        PipelineState::Ready => !held.contains(instance),
        PipelineState::Warming | PipelineState::Failed(_) => false,
    }).collect()
}

/// Keeps the draws of `set` that `admit` issues. Returns them, which were
/// kept, and whether one waits (on its pipeline or its object's); a draw
/// whose variant failed is logged, the waiting ones noted on the object tap.
pub fn issue(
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

/// The structure streams a structure-lit part's draw adds
/// (`LitObjects::fill_structure_lit`), from what the frame step took: the
/// section's streams, the format table and the streams' bytes.
pub fn gather(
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
