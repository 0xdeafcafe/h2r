//! The open view's object parts as gathered object entries
//! (`render_bridge::native_lights::chosen::first_person`,
//! docs/engine/native-render/lighting/vibey-lighting.md, "The flashlight and the first-person
//! pass"): a light draws its layers 12 and 13 over them, posed by their
//! node rows, from its constants and each part's material: the part's
//! model section from the map's model parts ([`models`]), its pass
//! resolved as a gathered object entry's ([`LightsWorld::resolve_model`]),
//! the implementation the engine picks for the light's flags and the
//! material's integer input 4 ([`wanted`], [`model_entry`]).
use super::*;
use frame_scene::{InstanceKey, LayerOwner, LightBinding, LightPose, LightStream};
use native_render::light_models::LightPart;
use render_bridge::native_lights::chosen::first_person::FirstPersonPart;

/// The passes a light draws over `parts`, as `(layer, implementation,
/// part)` in the order retail's lists draw them: layer 12 over every part
/// in order, then layer 13. A part whose shader `int_input` does not know
/// (its material is not among the models') is left out; the
/// implementation is the engine's for the light's flags and the
/// material's integer input 4 (a `spot`'s, `engine::light_passes::spot_implementation`,
/// docs/engine/native-render/lighting/flashlight-spot.md), and a layer
/// with none draws nothing.
pub(super) fn wanted(
    parts: &[FirstPersonPart],
    int_input: impl Fn(u32) -> Option<u16>,
    c: &LightConstants,
    spot: bool,
) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    for layer in [DIFFUSE_LAYER, SPECULAR_LAYER] {
        for (k, part) in parts.iter().enumerate() {
            let Some(int_input) = int_input(part.shader) else {
                continue;
            };
            let imp = if spot {
                engine::light_passes::spot_implementation(layer as u32, c.flags, c.definition_flags as u8, int_input, c.gel.is_some())
            } else {
                engine::light_passes::implementation(layer as u32, c.flags, c.definition_flags as u8, int_input)
            };
            if let Some(imp) = imp {
                out.push((layer, imp as usize, k));
            }
        }
    }
    out
}

/// `part` as a gathered object entry of its held part `held`, so it
/// resolves and draws as one ([`LightsWorld::resolve_model`]): its model,
/// section and part, the held part's raw range and topology, the
/// part's classification, its shader and the implementation chosen
/// for the light. The owner and slot are not read there.
pub(super) fn entry(
    part: &FirstPersonPart,
    held: &LightPart,
    vertex_class: u16,
    implementation: u8,
) -> LightEntry {
    LightEntry {
        slot: 0,
        record: 0,
        owner: LayerOwner::Object(InstanceKey(0)),
        model: part.model,
        stream: LightStream {
            section: part.section,
            part: part.part,
            vertex_class,
            first_index: held.first_index,
            index_count: held.index_count,
            topology: held.topology,
        },
        pose: LightPose::Rows(part.rows.clone()),
        binding: LightBinding {
            shader: part.shader,
            selector: 0,
            variant: 0,
            implementation,
        },
        state: Default::default(),
        subparts: part.emissions.clone(),
    }
}

/// `part`'s entry for `implementation`, when the map's model parts hold
/// its part with one classification.
pub(super) fn model_entry(
    lights: &models::ModelLights,
    part: &FirstPersonPart,
    implementation: u8,
) -> Option<LightEntry> {
    let section = lights
        .models
        .models
        .get(&part.model)?
        .sections
        .get(&part.section)?;
    let held = section.parts.get(&part.part)?;
    Some(entry(part, held, held.vertex_class?, implementation))
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::light_passes::flag;
    use frame_scene::Topology;
    use native_render::light_models::DeviceBuffer;
    use native_render::light_models::{LightModel, LightModels, LightSection};

    fn constants(flags: u32) -> LightConstants {
        LightConstants {
            frame: [0; 36],
            flags,
            colour_a: [0; 3],
            colour_b: [0; 3],
            mode: 0,
            definition_flags: 0,
            definition_8a: 0,
            definition_80: 0,
            falloff_0: 0,
            default_colour: [0; 3],
            gel: None,
            animated_gel: false,
        }
    }

    fn part(part: u8, shader: u32) -> FirstPersonPart {
        FirstPersonPart {
            model: 0x00f0_0001,
            section: 3,
            part,
            shader,
            rows: 7..13,
            emissions: None,
            aux_depth: None,
        }
    }

    /// Layer 12 over every part with a known material, in order, then
    /// layer 13 for a specular sphere over the material that asks.
    #[test]
    fn a_first_person_light_draws_layer_12_over_its_parts_then_13() {
        let parts = [part(0, 10), part(1, 11), part(2, 99)];
        let int_input = |shader: u32| match shader {
            10 => Some(1),
            11 => Some(0),
            _ => None,
        };
        let c = constants(flag::CONTEXT_ZERO | flag::SPECULAR);
        assert_eq!(
            wanted(&parts, int_input, &c, false),
            [(12, 1, 0), (12, 1, 1), (13, 0, 0)],
            "the unknown material is left out; layer 13 only where input 4 is set"
        );
        let diffuse = wanted(&parts, int_input, &constants(flag::CONTEXT_ZERO), false);
        assert!(
            diffuse.iter().all(|(l, ..)| *l == 12),
            "no colour B, no layer 13"
        );
    }

    /// A gelled first-person cone (the flashlight) drawn as a spot takes
    /// the gel implementation over the open view's objects; drawn as
    /// retail, the first-person program.
    #[test]
    fn a_spot_lights_the_objects_with_the_gel_program() {
        let parts = [part(0, 10)];
        let int_input = |_: u32| Some(0);
        let mut c = constants(0);
        c.definition_flags = u32::from(engine::light_passes::DEFINITION_BIT_5);
        c.gel = Some(0xe100_0906);
        assert_eq!(wanted(&parts, int_input, &c, false), [(12, 4, 0)], "retail");
        assert_eq!(wanted(&parts, int_input, &c, true), [(12, 3, 0)], "the spot");
        c.gel = None;
        assert_eq!(wanted(&parts, int_input, &c, true), [(12, 4, 0)], "no gel: retail's");
    }

    /// A first-person part made an entry finds the held part it was made
    /// from, as a gathered object entry finds its own.
    #[test]
    fn a_first_person_entry_finds_its_held_part() {
        let held = LightPart {
            vertex_class: Some(1),
            first_index: 30,
            index_count: 12,
            topology: Topology::Strip,
            indices: 0..30,
            as_list: 30..42,
            strip_map: None,
            list_map: Default::default(),
        };
        let section = LightSection {
            decompression: [[0.0; 4]; 3],
            parts: HashMap::from([(2, held.clone())]),
            indices: DeviceBuffer::new(Vec::new(), wgpu::BufferUsages::INDEX, "test"),
            buffers: Vec::new(),
        };
        let mut model = LightModel::default();
        model.sections.insert(3, section);
        let mut models = LightModels::default();
        models.models.insert(0x00f0_0001, model);
        let e = entry(&part(2, 10), &held, 1, 4);
        assert_eq!(
            (
                e.binding.shader,
                e.binding.implementation,
                e.stream.vertex_class
            ),
            (10, 4, 1)
        );
        assert_eq!(e.pose, LightPose::Rows(7..13));
        let (_, found) = models.part(&e).expect("the held part");
        assert_eq!(found, std::slice::from_ref(&held.indices));
        let other = entry(&part(1, 10), &held, 1, 4);
        assert!(models.part(&other).is_none(), "a part the section lacks");
    }
}
