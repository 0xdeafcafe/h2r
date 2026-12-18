//! A menu model widget's objects through layer 3's object programs, and
//! the passes of layers 5, 8, 20, 7, 2 and the sorted layer 15 for the
//! parts that have them ([`VIEW_LAYERS`])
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
    /// Each object's draws, each with its layer's place in [`VIEW_LAYERS`].
    objects: HashMap<u32, (Vec<usize>, Vec<(u32, PlannedDraw)>)>,
}

/// The layers a model view draws its objects in, in retail's order: the
/// view call `0x0002c560` runs `render_scene_passes` (`0x0002bcd0`) as view
/// kind 2 with the transparents byte set (`0x0002c75d`..`0x0002c769`),
/// which draws the base layers 1, 3, 5, 8 and 20, then layer 7 and, after
/// the dynamic lights, layer 2, then (for every kind) layer 15
/// (docs/engine/engine/render-loop.md, `render_scene_passes`). Each layer
/// is drawn for every object of the view before the next one. Layer 1 is
/// left out: its passes fill the accumulation target only layer 3's
/// `_combined` passes sample, which a model view refuses.
pub(crate) const VIEW_LAYERS: [u8; 7] = [3, 5, 8, 20, 7, 2, SORTED];

/// The layers besides 3 and 15 a model view draws a part in, each pass an
/// item as the layer's record walk makes it ([`VIEW_LAYERS`]).
const ITEM_LAYERS: [u8; 5] = [5, 8, 20, 7, 2];

/// The sorted layer.
const SORTED: u8 = 15;

/// `layer`'s place in [`VIEW_LAYERS`].
fn layer_rank(layer: u8) -> usize {
    VIEW_LAYERS.iter().position(|&l| l == layer).unwrap_or(VIEW_LAYERS.len())
}

/// `draws` (each with its layer's [`layer_rank`]) in the order the view
/// draws them: layer by layer, and within a layer in the order given (the
/// widget's objects, each object's sections and parts).
fn layer_major<T>(mut draws: Vec<(usize, T)>) -> Vec<T> {
    draws.sort_by_key(|(rank, _)| *rank);
    draws.into_iter().map(|(_, draw)| draw).collect()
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
        let draws = (|| -> Result<Vec<(usize, (u32, PlannedDraw))>, String> {
            let (frame, model, sections) = native_scene_lists::display_model_why(mem, handle, LodDetail::Highest, Some(mounted))
                .map_err(|why| format!("no display record: {why}"))?;
            if !models.supports_model(frame.definition, model) {
                return Err(format!("render model {model:#x} is not the mounted map's"));
            }
            let cover = covers.get(&TagId(model)).ok_or_else(|| format!("render model {model:#x} has no native programs"))?;
            let mut draws = Vec::new();
            for section in &sections {
                // Each part's passes in the layers besides 3 and 15 (a
                // self-illuminated screen's layer 7, an emblem's layer 2),
                // from the parts' shaders as the record walk keys them.
                let shaders = cover.part_shaders.get(&section.section).map(Vec::as_slice).unwrap_or(&[]);
                let others = item_layer_parts(shaders, &|layer, part, shader| {
                    lit.layer_pass_count(model, layer, 0, section.section, part, shader)
                });
                let empty = ViewSection::default();
                let view = cover.view_sections.get(&section.section).unwrap_or(&empty);
                if view.is_empty() && others.is_empty() {
                    return Err(format!("section {} has no native parts{}", section.section, neither_note(&view.neither)));
                }
                let neither = in_no_layer(&view.neither, &others);
                if !neither.is_empty() {
                    let named: Vec<String> = neither.iter().map(|&part| match cover.unlayered.get(&(section.section, part)) {
                        Some(what) => format!("{part} ({what})"),
                        None => part.to_string(),
                    }).collect();
                    uncovered(handle, section.section, &named);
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
                    draws.push((layer_rank(3), (model, draw)));
                }
                // The parts' passes in layers 5, 8, 20, 7 and 2: a part
                // whose pass does not plan is left out of that layer alone
                // (logged once), the rest of the object still draws.
                for &(layer, part, shader, passes) in &others {
                    let mut made = Vec::new();
                    let parts = [(part, shader, passes)];
                    match layer_draws(lit, model, handle, section, layer, &parts, &cover.triangle_lists, &entry, &fog, specular, inputs, mem, &mut made) {
                        Ok(()) => draws.extend(made.into_iter().map(|d| (layer_rank(layer), d))),
                        Err(why) => skipped(handle, &format!("only {why}")),
                    }
                }
                // The parts of the sorted layer (a menu's plasma and
                // polygons, a visor): drawn after every object's others.
                if !view.sorted.is_empty() {
                    let mut made = Vec::new();
                    layer_draws(lit, model, handle, section, SORTED, &view.sorted, &cover.triangle_lists, &entry, &fog, specular, inputs, mem, &mut made)?;
                    draws.extend(made.into_iter().map(|d| (layer_rank(SORTED), d)));
                }
            }
            Ok(draws)
        })()
        .unwrap_or_else(|why| {
            // A draw gap: the object is left out of the view, logged once.
            skipped(handle, &why);
            Vec::new()
        });
        planned.objects.insert(handle, draws.into_iter().unzip());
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

/// The draws of a section's parts in `layer` (one of [`ITEM_LAYERS`] or
/// the sorted layer 15): each part's passes through
/// [`LitObjects::plan_layer_record`] as the layer's record walk draws an
/// object's part (the sorted list's handler, the sky's items, `sky::draw`),
/// strip or list as the part is (`triangle_lists`), with the overlay's
/// device states and the fog the pass takes. The first pass that does not
/// plan is the error.
#[allow(clippy::too_many_arguments)]
fn layer_draws(
    lit: &LitObjects,
    model: u32,
    handle: u32,
    section: &render_bridge::native_scene_lists::DisplaySection,
    layer: u8,
    parts: &[(u8, u32, u8)],
    triangle_lists: &HashMap<(u16, u8), bool>,
    entry: &LayerEntry,
    fog: &[Option<u32>; 7],
    specular: Option<u32>,
    inputs: frame_scene::LayerInputs,
    mem: &dyn GuestMemory,
    draws: &mut Vec<(u32, PlannedDraw)>,
) -> Result<(), String> {
    use frame_scene::{ItemKey, LayerItem, LayerOwner};
    use native_render::object_program_gpu::{LayerState, MaterialConstant18, ObjectLayerEntry};
    // Only layers 1 and 17 bind the layer-one material constant, and the
    // view draws neither. Its programs may still read the bank's register
    // 2 (`c[20]`).
    let row20 = super::entry_states(mem).0.c18.row20();
    let layer_entry = ObjectLayerEntry { states: entry.states.clone(), c18: MaterialConstant18::new([0.; 4], None, None).with_row20(row20) };
    let pass = sorted_pass(layer, inputs);
    for &(part, shader, passes) in parts {
        let flags = part_flags(triangle_lists, section.section, part);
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
                flags,
                subparts: None,
                refusal: None,
                prt: None,
            };
            let planned = lit
                .plan_layer_record(model, layer, &pass, &item, &section.rows, &layer_entry, None, None, LayerState::Native)
                .map_err(|why| format!("part {part} pass {index} (layer {layer}): {why:?}"))?;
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

/// A part's strip flag: a triangle list draws without it, as the game
/// view's items (`frame.rs`) and the pose stage's (`host.rs`); a part the
/// coverage does not list is a strip.
fn part_flags(triangle_lists: &HashMap<(u16, u8), bool>, section: u16, part: u8) -> PartFlags {
    if triangle_lists.get(&(section, part)).copied().unwrap_or(false) { PartFlags::NONE } else { PartFlags::STRIP }
}

/// Each of a section's `parts` (part, shader) with passes at level 0 in
/// one of [`ITEM_LAYERS`] (`passes`, `LitObjects::layer_pass_count`), as
/// (layer, part, shader, passes), layer by layer in the view's order.
fn item_layer_parts(parts: &[(u8, u32)], passes: &dyn Fn(u8, u8, u32) -> Option<usize>) -> Vec<(u8, u8, u32, u8)> {
    ITEM_LAYERS
        .iter()
        .flat_map(|&layer| {
            parts.iter().filter_map(move |&(part, shader)| {
                let n = passes(layer, part, shader).and_then(|n| u8::try_from(n).ok()).filter(|&n| n > 0)?;
                Some((layer, part, shader, n))
            })
        })
        .collect()
}

/// The parts of `neither` (in neither layer 3 nor 15) that no other layer
/// of the view draws either (`others`, [`item_layer_parts`]).
fn in_no_layer(neither: &[usize], others: &[(u8, u8, u32, u8)]) -> Vec<usize> {
    neither.iter().copied().filter(|&part| !others.iter().any(|o| usize::from(o.1) == part)).collect()
}

/// ` (parts [..] are in no layer ...)` for the drawn parts of a section
/// that no layer of the model view's object stage draws, or nothing.
fn neither_note(parts: &[usize]) -> String {
    if parts.is_empty() {
        String::new()
    } else {
        format!(" (parts {parts:?} are in no layer a model view draws: {VIEW_LAYERS:?})")
    }
}

/// A section's parts the object stage has no layer for (each named with
/// why, `ModelCoverage::unlayered`), left out while the rest of the
/// section draws: logged once per object and section.
fn uncovered(handle: u32, section: u16, parts: &[String]) {
    static SEEN: std::sync::Mutex<Vec<(u32, u16)>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.contains(&(handle, section)) {
        seen.push((handle, section));
        logging::warn!(target: "ui_model", "object {handle:#x}: section {section} is drawn without parts {parts:?}: they are in no layer a model view draws ({VIEW_LAYERS:?})");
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
        // Layer by layer, in the widget's order within each; an object
        // whose pipelines are still compiling waits a frame, as the display
        // path leaves it out, and the rest draw.
        let mut ranked = Vec::new();
        for handle in &view.objects {
            let Some((ranks, planned)) = self.planned.objects.get(handle) else { continue };
            if planned.iter().any(|(model, draw)| !lit.has_draw_assets(*model, draw)) {
                return Err("planned object geometry or material unavailable");
            }
            if lit.prewarm_draws(&t.device, color, depth, planned) {
                ranked.extend(ranks.iter().copied().zip(planned.iter().cloned()));
            }
        }
        if ranked.is_empty() {
            return Ok(Vec::new());
        }
        let draws = layer_major(ranked);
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

#[cfg(test)]
mod view_layer_tests {
    use super::*;

    /// Retail's kind-2 scene passes: 3, then 5, 8, 20, then 7, then 2
    /// after the lights, then the sorted layer; a layer it does not draw
    /// sorts last.
    #[test]
    fn the_view_draws_its_layers_in_the_scene_passes_order() {
        let ranks: Vec<usize> = [3, 5, 8, 20, 7, 2, 15].into_iter().map(layer_rank).collect();
        assert_eq!(ranks, [0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(layer_rank(1), VIEW_LAYERS.len(), "layer 1 is not drawn");
        assert_eq!(layer_rank(17), VIEW_LAYERS.len(), "kind 2 skips the after passes' layer 17");
    }

    /// Two objects, each with an opaque part, a layer-7 part and a sorted
    /// part: every object's layer 3 first, then every layer 7, then every
    /// layer 15, each layer in the widget's order.
    #[test]
    fn every_objects_layer_draws_before_the_next_layer() {
        let a = vec![(layer_rank(3), "a3"), (layer_rank(7), "a7"), (layer_rank(15), "a15")];
        let b = vec![(layer_rank(3), "b3"), (layer_rank(7), "b7"), (layer_rank(15), "b15")];
        let order = layer_major(a.into_iter().chain(b).collect());
        assert_eq!(order, ["a3", "b3", "a7", "b7", "a15", "b15"]);
    }

    /// The log's `section 25 is drawn without parts [3]`: a part whose only
    /// passes are in layer 7 (a self-illuminated screen) is drawn there and
    /// no longer named; a part in no layer the view draws still is.
    #[test]
    fn a_part_with_only_a_layer_7_pass_draws_in_layer_7() {
        let parts = [(2, 0xe000_0010), (3, 0xe000_0011), (4, 0xe000_0012)];
        let passes = |layer: u8, part: u8, _shader: u32| match (layer, part) {
            (7, 3) => Some(1),
            (2, 3) => Some(2),
            (5, 4) => Some(0),
            _ => None,
        };
        let others = item_layer_parts(&parts, &passes);
        assert_eq!(others, [(7, 3, 0xe000_0011, 1), (2, 3, 0xe000_0011, 2)], "layer by layer, empty layers left out");
        assert_eq!(in_no_layer(&[3, 4], &others), [4]);
        assert!(neither_note(&[4]).contains("[4]"));
    }

    /// A part's strip flag follows the coverage's triangle-list table.
    #[test]
    fn a_triangle_list_part_draws_without_the_strip_flag() {
        let lists = HashMap::from([((25, 3), true), ((25, 4), false)]);
        assert_eq!(part_flags(&lists, 25, 3), PartFlags::NONE);
        assert_eq!(part_flags(&lists, 25, 4), PartFlags::STRIP);
        assert_eq!(part_flags(&lists, 25, 5), PartFlags::STRIP);
    }
}
