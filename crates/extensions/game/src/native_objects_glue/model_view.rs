//! A menu model widget's objects through layer 3's object programs, or the
//! sorted layer's for a section of transparent parts
//! (docs/rewrites/native-render/ui/native-menus-overlay.md, "Model views"): planned at the
//! overlay's hook as the display path plans an object outside the gather
//! ([`super::display`]: `native_scene_lists::display_model`, then
//! `LitObjects::plan_scene` with the fog its pass takes), and recorded in
//! the overlay's model view pass on its depth
//! ([`native_render::ui_gpu::OVERLAY_DEPTH`]) with the view's own
//! constants ([`native_render::ui_gpu::ModelViewObjects`]).
use super::*;
use render_bridge::native_scene_lists::{self, LodDetail};

/// The draws of a model view's objects, by handle, planned at the hook.
pub(crate) struct Planned {
    /// The map's resident models; `None` while they load, when the
    /// views draw no object yet.
    models: Option<Arc<Models>>,
    objects: HashMap<u32, Vec<(u32, PlannedDraw)>>,
}

/// Plans each of `handles` (the overlay's model views' objects) as the
/// display path plans an object: its records at the highest detail (a
/// widget's object fills its box), each section's parts through the
/// mounted model's programs, with the fog their passes take. What the
/// native programs cannot draw is left out and logged once; nothing
/// falls back to the game's draw.
pub(crate) fn plan(mem: &dyn GuestMemory, handles: &[u32]) -> Planned {
    let mut planned = Planned { models: super::layer_source_models(mem), objects: HashMap::new() };
    let Some(models) = planned.models.clone() else { return planned };
    let entry = LayerEntry::read(mem);
    let fog = device_state::fog_words(mem);
    let specular = device_specular(mem);
    // The view's inputs the sorted layer's passes read (the defaults the
    // lighting inputs fall back on, the render time, the vectors), as the
    // display frame gives its layer passes.
    let inputs = render_bridge::native_layers::layer_inputs(mem);
    let mut lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
    let Some(lit) = lit.as_mut() else {
        planned.models = None;
        return planned;
    };
    let covers = models.coverage.read().unwrap_or_else(|e| e.into_inner());
    // Sections remap their nodes from the mounted models, as the game
    // view's (`frame.rs`): the guest's geometry cache and its resource
    // queue are never serviced for a native frame.
    let maps = |model: u32| covers.get(&TagId(model)).map(|cover| cover.node_maps.as_slice());
    let mounted = native_scene_lists::DisplayGeometry::Mounted(&maps);
    for &handle in handles {
        if planned.objects.contains_key(&handle) {
            continue;
        }
        let draws = (|| -> Result<Vec<(u32, PlannedDraw)>, String> {
            let (frame, model, sections) = native_scene_lists::display_model_why(mem, handle, LodDetail::Highest, Some(mounted))
                .map_err(|why| format!("no display record: {why}"))?;
            if !models.supports_model(frame.definition, model) {
                return Err(format!("render model {model:#x} is not the mounted map's"));
            }
            let cover = covers.get(&TagId(model)).ok_or_else(|| format!("render model {model:#x} has no native programs"))?;
            let mut draws = Vec::new();
            for section in &sections {
                // A section of layer-15 parts (a menu's plasma and polygons
                // have no layer 3) draws through the sorted layer's passes.
                if let (None, Some(sorted)) = (cover.display_parts.get(&section.section), cover.layer15_parts.get(&section.section)) {
                    sorted_draws(lit, model, handle, section, sorted, &entry, &fog, specular, inputs, mem, &mut draws)?;
                    continue;
                }
                let parts = cover
                    .display_parts
                    .get(&section.section)
                    .ok_or_else(|| format!("section {} has no native parts", section.section))?;
                for &(part, shader) in parts {
                    let key = frame_scene::ItemKey {
                        record: 0,
                        shader,
                        section: section.section,
                        part,
                        implementation: section.implementation,
                    };
                    let mut draw = lit
                        .plan_scene(model, &frame, &key, &section.rows, &entry.states)
                        .map_err(|why| format!("part {part}: {why}"))?;
                    if layer_draw_fog(lit, model, &mut draw, &fog, specular).is_none() {
                        return Err(format!("part {part}: its fog does not resolve"));
                    }
                    if draw.texaccum {
                        return Err(format!("part {part} samples the accumulation target"));
                    }
                    draws.push((model, draw));
                }
            }
            Ok(draws)
        })()
        .unwrap_or_else(|why| {
            // A draw gap: the object is left out of the view, logged once.
            skipped(handle, &why);
            Vec::new()
        });
        planned.objects.insert(handle, draws);
    }
    drop(covers);
    planned
}

/// The draws of a section whose parts draw in the sorted layer alone
/// (layer 15): each part's passes through [`LitObjects::plan_layer_record`]
/// as the sorted list's handler draws an object's part (the sky's items,
/// `sky::draw`), with the overlay's device states and the fog the pass
/// takes. A pass that does not plan is the object's gap.
#[allow(clippy::too_many_arguments)]
fn sorted_draws(
    lit: &LitObjects,
    model: u32,
    handle: u32,
    section: &render_bridge::native_scene_lists::DisplaySection,
    parts: &[(u8, u32, u8)],
    entry: &LayerEntry,
    fog: &[Option<u32>; 7],
    specular: Option<u32>,
    inputs: frame_scene::LayerInputs,
    mem: &dyn GuestMemory,
    draws: &mut Vec<(u32, PlannedDraw)>,
) -> Result<(), String> {
    use frame_scene::{ItemKey, LayerItem, LayerOwner};
    use native_render::object_program_gpu::{LayerState, MaterialConstant18, ObjectLayerEntry};
    const SORTED: u8 = 15;
    // Layer fifteen never binds the layer-one material constant.
    // Its programs may still read the bank's register 2 (`c[20]`).
    let row20 = super::entry_states(mem).0.c18.row20();
    let layer_entry = ObjectLayerEntry { states: entry.states.clone(), c18: MaterialConstant18::new([0.; 4], None, None).with_row20(row20) };
    let pass = sorted_pass(SORTED, inputs);
    for &(part, shader, passes) in parts {
        for index in 0..passes {
            let item = LayerItem {
                slot: 0,
                owner: LayerOwner::Object(InstanceKey(handle)),
                key: ItemKey { record: 0, shader, section: section.section, part, implementation: 0 },
                level: 0,
                pass: index,
                model,
                rows: 0..0,
                lighting: None,
                flags: PartFlags::STRIP,
                subparts: None,
                refusal: None,
                prt: None,
            };
            let planned = lit
                .plan_layer_record(model, SORTED, &pass, &item, &section.rows, &layer_entry, None, None, LayerState::Native)
                .map_err(|why| format!("part {part} pass {index} (layer {SORTED}): {why:?}"))?;
            for mut draw in planned {
                if layer_draw_fog(lit, model, &mut draw, fog, specular).is_none() {
                    return Err(format!("part {part}: its fog does not resolve"));
                }
                if draw.texaccum {
                    return Err(format!("part {part} samples the accumulation target"));
                }
                draws.push((model, draw));
            }
        }
    }
    Ok(())
}

/// The sorted layer's pass in a model view, carrying the view's `inputs`:
/// without their defaults every pass refuses (`LayerPlanRefusal::Defaults`).
fn sorted_pass(layer: u8, inputs: frame_scene::LayerInputs) -> frame_scene::LayerPass {
    frame_scene::LayerPass { layer, stencil_off: false, texaccum: false, items: 0..0, remainder: 0, inputs }
}

/// A model view object the native programs cannot draw: logged once per
/// object and cause kind, and left out of the view.
fn skipped(handle: u32, why: &str) {
    static SEEN: std::sync::Mutex<Vec<(u32, String)>> = std::sync::Mutex::new(Vec::new());
    let kind: String = why.split(':').next().unwrap_or(why).to_owned();
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.iter().any(|(h, k)| *h == handle && *k == kind) {
        seen.push((handle, kind));
        logging::warn!(target: "ui_model", "object {handle:#x} is left out: {why}");
    }
}

/// [`Planned`]'s draws recorded on the overlay's target `t`.
pub(crate) struct Objects<'a> {
    pub planned: &'a Planned,
    pub t: &'a gfx::external::ExternalAttachments,
}

impl native_render::ui_gpu::ModelViewObjects for Objects<'_> {
    fn draws(
        &mut self,
        view: &native_render::model_view::PlanModelView,
        inputs: &ViewInputs,
        color: wgpu::TextureFormat,
        size: (u32, u32),
    ) -> Result<Vec<gfx::RecordedDraw>, &'static str> {
        // The view's dynamic lights (its widget's light list, each light
        // with its constants) draw layers 12 and 13 over its objects; the
        // overlay's pass has no light stage for them yet. That is a gap
        // of the lights, not of the objects: the objects draw under their
        // own light sample, the lights are named once and add nothing.
        if !view.lights.is_empty() {
            render_bridge::gap::once("a model view's dynamic lights (layers 12 and 13) have no light stage in the overlay's pass (its objects draw under their own sample)");
        }
        let Some(models) = &self.planned.models else { return Ok(Vec::new()) };
        let t = self.t;
        let depth = native_render::ui_gpu::OVERLAY_DEPTH;
        let mut lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
        let lit = lit.as_mut().ok_or("planned object geometry unavailable")?;
        // The widget's order; an object whose pipelines are still compiling
        // waits a frame, as the display path leaves it out, and the rest
        // draw.
        let mut draws = Vec::new();
        for handle in &view.objects {
            let Some(planned) = self.planned.objects.get(handle) else { continue };
            if planned.iter().any(|(model, draw)| !lit.has_draw_assets(*model, draw)) {
                return Err("planned object geometry or material unavailable");
            }
            if lit.prewarm_draws(&t.device, color, depth, planned) {
                draws.extend_from_slice(planned);
            }
        }
        if draws.is_empty() {
            return Ok(Vec::new());
        }
        // The view's lens is the widget's own projection (its inputs), not
        // the display's: no display factor on it.
        let recorded = lit.draws(&t.device, &t.queue, &t.uploads, color, depth, size, inputs, 1.0, &draws, None)?;
        // The persistent rows they read, written before the submission.
        for (buffer, offset, bytes) in &recorded.writes {
            t.queue.write_buffer(buffer, *offset, bytes);
        }
        Ok(recorded.packets)
    }
}

#[cfg(test)]
mod sorted_pass_tests {
    use super::*;

    #[test]
    fn the_sorted_pass_keeps_the_views_defaults() {
        let inputs = frame_scene::LayerInputs { defaults: Some(Default::default()), ..Default::default() };
        let pass = sorted_pass(15, inputs);
        assert_eq!(pass.layer, 15);
        assert_eq!(pass.inputs.defaults, inputs.defaults);
    }
}
