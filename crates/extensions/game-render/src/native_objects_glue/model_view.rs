//! A menu model widget's objects through layer 3's object programs, or the
//! sorted layer's for a section of transparent parts
//! (docs/engine/native-render/ui/native-menus-overlay.md, "Model views"): planned at the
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
    let entry = view_entry(mem);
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
                let view = cover.view_sections.get(&section.section).filter(|v| !v.is_empty()).ok_or_else(|| {
                    let neither = cover.view_sections.get(&section.section).map(|v| v.neither.as_slice()).unwrap_or(&[]);
                    format!("section {} has no native parts{}", section.section, neither_note(neither))
                })?;
                if !view.neither.is_empty() {
                    uncovered(handle, section.section, &view.neither);
                }
                for &(part, shader) in &view.layer3 {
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
                // The parts of the sorted layer (a menu's plasma and
                // polygons, a visor): drawn after the section's opaque ones.
                if !view.sorted.is_empty() {
                    sorted_draws(lit, model, handle, section, &view.sorted, &entry, &fog, specular, inputs, mem, &mut draws)?;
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

/// The state a model view's draws inherit: the device's render states as
/// the guest's shadow holds them, with the layer setup applied
/// ([`after_layer_setup`]). The view call `0x0002c560` sets the setup byte
/// `0x004670bc` (`0x000132d0`) before its scene passes, so the first shader
/// draw begin `0x0001bbf0` runs it ahead of every draw of the view; the
/// native pipeline never runs that code, so the shadow holds whatever the
/// menu's own draws left.
fn view_entry(mem: &dyn GuestMemory) -> LayerEntry {
    let mut entry = LayerEntry::read(mem);
    entry.states = after_layer_setup(entry.states);
    entry.w_buffered = true;
    entry
}

/// `states` with what the layer setup sets: `ZENABLE` `D3DZB_USEW`
/// (`0x0001bc11`, [`LAYER_BEGIN_ZENABLE`]), `CULLMODE` and `FRONTFACE`
/// clockwise (`0x0001bc5b`, `0x0001bc6b`: `0x900` to `0x003f53d0` and
/// `0x003f5450`; `native_render::fog_gpu::layer_cull`). A pass that sets
/// none of them inherits these; the shadow's words for them are not the
/// draw's (the front face may not even decode).
pub(crate) fn after_layer_setup(mut states: EntryStates) -> EntryStates {
    use gfx::state::RenderStateType as R;
    let (cull, front) = native_render::fog_gpu::layer_cull();
    let set = [(R::ZEnable, LAYER_BEGIN_ZENABLE), (R::CullMode, cull.xbox_value()), (R::FrontFace, front.xbox_value())];
    states.0.retain(|(t, _)| !set.iter().any(|(s, _)| s == t));
    states.0.extend(set);
    states
}

/// The draws of a section's parts that draw in the sorted layer (layer 15):
/// each part's passes through [`LitObjects::plan_layer_record`]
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

/// ` (parts [..] are in neither layer ...)` for the drawn parts of a
/// section that no layer of the model view's object stage draws, or
/// nothing.
fn neither_note(parts: &[usize]) -> String {
    if parts.is_empty() {
        String::new()
    } else {
        format!(" (parts {parts:?} are in neither layer 3 nor layer 15)")
    }
}

/// A section's parts the object stage has no layer for, left out while the
/// rest of the section draws: logged once per object and section.
fn uncovered(handle: u32, section: u16, parts: &[usize]) {
    static SEEN: std::sync::Mutex<Vec<(u32, u16)>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.contains(&(handle, section)) {
        seen.push((handle, section));
        logging::warn!(target: "ui_model", "object {handle:#x}: section {section} is drawn without parts {parts:?}: they are in neither layer 3 nor layer 15");
    }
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
        // A widget's model is no part of the world: it keeps its colour in a debug view.
        lit.set_debug_grey(false);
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

#[cfg(test)]
mod view_entry_tests {
    use super::*;
    use gfx::state::{CullMode, FrontFace, RenderStateType as R};

    /// The log's `FrontFace is inherited and the device's does not read or
    /// decode`: a shadow whose front face is not an enum value (or absent)
    /// resolves once the layer setup's is put over it.
    #[test]
    fn a_front_face_the_shadow_does_not_decode_is_the_layer_setups() {
        let pass_sets_nothing: [tags::shader::RenderStateValue; 0] = [];
        let base = crate::native_objects_glue::frame::opaque_states();
        let mut stale = base.clone();
        stale.0.retain(|(t, _)| *t != R::FrontFace);
        stale.0.push((R::FrontFace, 0));
        let refused = native_render::object_state::resolve_layer(&pass_sets_nothing, &stale, None);
        assert!(refused.is_err_and(|why| why.contains("FrontFace")));
        let fixed = after_layer_setup(stale);
        assert_eq!(fixed.get(R::FrontFace), Some(FrontFace::Cw.xbox_value()));
        assert_eq!(fixed.get(R::CullMode), Some(CullMode::Cw.xbox_value()));
        assert_eq!(fixed.get(R::ZEnable), Some(LAYER_BEGIN_ZENABLE));
        assert!(native_render::object_state::resolve_layer(&pass_sets_nothing, &fixed, None).is_ok());
    }

    #[test]
    fn the_layer_setup_adds_what_the_shadow_lacks() {
        let fixed = after_layer_setup(EntryStates::default());
        assert_eq!(fixed.0.len(), 3);
        assert_eq!(fixed.get(R::FrontFace), Some(FrontFace::Cw.xbox_value()));
    }
}

#[cfg(test)]
mod view_section_tests {
    use super::*;

    const fn part(part: usize, layer3: Option<u32>, sorted: Option<(u32, u8)>) -> ViewPart {
        ViewPart { part, layer3, sorted }
    }

    /// A helmet's opaque parts and its transparent visor: one section with
    /// layer-3 parts and a layer-15 part, neither all-layer-3 nor
    /// all-layer-15 (`section 16 has no native parts`).
    #[test]
    fn a_section_of_opaque_and_transparent_parts_draws_both() {
        let section = ViewSection::of(&[part(0, Some(10), None), part(1, Some(11), None), part(2, None, Some((12, 1)))]);
        assert_eq!(section.layer3, [(0, 10), (1, 11)]);
        assert_eq!(section.sorted, [(2, 12, 1)]);
        assert!(section.neither.is_empty() && !section.is_empty());
    }

    /// A part with a layer 3 and a layer 15 draws in both, as its layer
    /// word's two bits give two items.
    #[test]
    fn a_part_with_both_layers_draws_in_both() {
        let section = ViewSection::of(&[part(3, Some(7), Some((7, 2)))]);
        assert_eq!(section.layer3, [(3, 7)]);
        assert_eq!(section.sorted, [(3, 7, 2)]);
    }

    /// A part in neither is named, and a section of nothing else is empty.
    #[test]
    fn a_part_in_neither_layer_is_named() {
        let section = ViewSection::of(&[part(4, None, None)]);
        assert!(section.is_empty());
        assert_eq!(section.neither, [4]);
        assert!(neither_note(&section.neither).contains("[4]"));
        let mixed = ViewSection::of(&[part(0, Some(1), None), part(1, None, None)]);
        assert!(!mixed.is_empty());
        assert_eq!(mixed.neither, [1]);
    }

    /// A part a key cannot name (index past a byte) is left out and named.
    #[test]
    fn a_part_past_a_byte_is_named_not_wrapped() {
        let section = ViewSection::of(&[part(256, Some(1), None)]);
        assert!(section.is_empty());
        assert_eq!(section.neither, [256]);
    }
}
