//! Plans detail substitutions for a run of an object's opaque parts from
//! the mounted model.
use super::*;
use frame_scene::ItemKey;
use render_bridge::native_scene_lists::{self, DisplayGeometry, LodDetail};

/// Plans detail substitutions, only for complete objects within one run:
/// the run's draws with each such object's display detail in place of
/// its own. `None` when nothing changes or a pipeline is still warming.
pub(super) fn plan_lod(
    models: &Models,
    mem: &dyn GuestMemory,
    scene: &FrameScene,
    view: &View,
    run: &[Entry],
    reference: &[(u32, PlannedDraw)],
    lod: LodDetail,
) -> Option<Vec<(u32, PlannedDraw)>> {
    let (entry, w_buffered) = entry_states(mem);
    let stencil = mem.u32(native_render::skip::STENCIL_OFF_FLAGS).ok()?;
    if !w_buffered || native_render::skip::fog_bytes_set(stencil) {
        return None;
    }
    let fog = device_state::fog_words(mem);
    let specular = device_specular(mem);
    let (gpu, color, depth) = crate::native_world_glue::pipeline_target();
    let mut lit = models.lit.try_lock().ok()?;
    let lit = lit.as_mut()?;
    let coverage = models.coverage.read().ok()?;
    let parts = run.iter().filter_map(|item| match item {
        Entry::Object { handle, part: Some(part) } => Some((*handle, part.key)),
        _ => None,
    }).collect::<Vec<_>>();
    if parts.len() != reference.len() {
        return None;
    }
    let mut changed = false;
    let mut display = Vec::with_capacity(reference.len());
    let mut start = 0;
    for group in parts.chunk_by(|a, b| a.0 == b.0) {
        let end = start + group.len();
        let handle = group[0].0;
        let replacement = (|| {
            let instance = scene.instance(view, InstanceKey(handle))?;
            let original = scene.parts_of(instance);
            if original.len() != group.len() || original.iter().zip(group).any(|(part, (_, key))|
                part.layer != 3 || part.key != *key || part.subparts.is_some()
                    || part.flags.contains(PartFlags::AUX_DEPTH)
                    || part.flags.contains(PartFlags::STENCIL_MARK)
            ) {
                return None;
            }
            // A different section set can replace the entire object only if
            // the retail run submitted all of its opaque parts.
            let model = reference[start].0;
            let cover = coverage.get(&TagId(model))?;
            let mounted = DisplayGeometry::One { model, node_maps: &cover.node_maps };
            let (frame, model, sections) = native_scene_lists::display_model(mem, handle, lod, Some(mounted))?;
            if sections.is_empty() {
                return None;
            }
            let mut replacement = Vec::new();
            for section in sections {
                for &(part, shader) in cover.display_parts.get(&section.section)? {
                    let key = ItemKey {
                        record: 0, shader, section: section.section, part,
                        implementation: section.implementation,
                    };
                    let mut draw = lit.plan_scene(model, &frame, &key, &section.rows, &entry.states).ok()?;
                    if draw.texaccum != reference[start].1.texaccum {
                        return None;
                    }
                    layer_draw_fog(lit, model, &mut draw, &fog, specular)?;
                    replacement.push((model, draw));
                }
            }
            if replacement.is_empty() {
                return None;
            }
            Some(replacement)
        })();
        if let Some(replacement) = replacement {
            changed = true;
            display.extend(replacement);
        } else {
            display.extend_from_slice(&reference[start..end]);
        }
        start = end;
    }
    (changed && lit.prewarm_draws(&gpu, color, depth, &display)).then_some(display)
}
