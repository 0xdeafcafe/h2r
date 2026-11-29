//! The selected sky uses the first permutation of each region at detail level four.
use super::*;
use frame_scene::{ItemKey, LayerItem, LayerOwner, LayerPass, SceneBuilder};
use gfx::state::{CullMode, RenderStateType};
use native_render::object_program_gpu::{MaterialConstant18, ObjectLayerEntry};
use native_render::sky_rows;

const LAYER: u8 = 15;

/// `D3DDCC_DEPTHCLAMP`: the sky renderer `0x0004c690` pushes it to
/// `NV097_SET_ZMIN_MAX_CONTROL` (`0x1d78`, its shadow `0x004075e0`) at
/// its entry and 0 at its exit (`0x0004c9e9`), so the sky's far geometry
/// is clamped to the far plane rather than clipped.
const SKY_DEPTH_CLAMP: u32 = 0x10;

/// The device states the sky's strips inherit: the opaque pass's, no
/// cull, and the depth clamp `0x0004c690` sets around its draws.
pub(super) fn sky_states() -> EntryStates {
    let mut states = opaque_states();
    for (ty, word) in &mut states.0 {
        match *ty {
            RenderStateType::CullMode => *word = CullMode::None.xbox_value(),
            RenderStateType::DepthClipControl => *word = SKY_DEPTH_CLAMP,
            _ => {}
        }
    }
    states
}

pub(super) struct Section {
    index: u16,
    parts: Vec<(u8, u32, u8)>,
}

pub(super) fn model_ids(opened: &Opened) -> HashSet<TagId> {
    opened.map.tags().iter().filter(|tag| tag.group == map::FourCC(*b"sky ")).filter_map(|tag| {
        let root = tag.location?.address;
        let bytes = opened.ctx.meta.slice(root + 4, 4).expect("sky: render model reference");
        let mode = TagId(u32::from_le_bytes(bytes.try_into().expect("sky: render model datum")));
        (mode != TagId::NULL).then_some(mode)
    }).collect()
}

pub(super) fn load(opened: &mut Opened, mode: TagId, device: &wgpu::Device, queue: &wgpu::Queue,
    lit: &mut Option<LitObjects>) -> Result<Vec<Section>, String> {
    let (cpu, _, geo) = load_model(opened, mode).map_err(|e| e.to_string())?;
    let mut sections = Vec::new();
    for region in &geo.regions {
        let Some(section) = region.permutations.first().and_then(|p| p.lod_sections[4]) else { continue };
        let geometry = &geo.sections.get(section).ok_or("sky section outside model")?.geometry;
        let mut parts = Vec::new();
        for (i, p) in geometry.parts.iter().enumerate() {
            if !p.is_drawn() || p.kind == 1 || p.material == u16::MAX || p.index_count == 0 { continue; }
            let shader = geo.materials.get(usize::from(p.material)).ok_or("sky part material")?.shader.id;
            if shader == TagId::NULL { continue; }
            let material = opened.lib.material(shader, None).map_err(|e| e.to_string())?;
            let Some(layer) = material.layers.iter().find(|l| l.lod == 0 && l.layer == usize::from(LAYER)) else { continue };
            parts.push((u8::try_from(i).map_err(|_| "sky part index")?, shader.0,
                u8::try_from(layer.passes.len()).map_err(|_| "sky pass count")?));
        }
        if !parts.is_empty() {
            sections.push(Section { index: u16::try_from(section).map_err(|_| "sky section index")?, parts });
        }
    }
    let models = lit.get_or_insert_with(|| LitObjects::new(device));
    if !sections.is_empty() && !models.has(mode.0) {
        if let Some(texture) = &cpu.normalization { models.set_normalization(device, queue, texture); }
        if !models.add_model(device, queue, mode.0, cpu.lit) { return Err("sky geometry or material upload".into()); }
    }
    Ok(sections)
}

pub(super) fn draw(glue: &Glue, mem: &dyn GuestMemory, mode: TagId, inputs: frame_scene::LayerInputs, builder: &mut SceneBuilder) {
    let Some((models, _)) = glue.load(mem) else {
        // The selected sky waits on its model: this frame is not the scene.
        render_bridge::frame_wait::hold("sky");
        let state = glue.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = state.as_ref().filter(|s| s.generation == native_map_work::generation()) {
            if s.published.is_none() && Arc::strong_count(&s.job) == 1 {
                panic!("one_frame: sky loader for {} finished without resident models", s.name);
            }
            s.check_held_back("sky models");
        }
        // The loader is still running, or published since the last Swap.
        return;
    };
    let sections = models.skies.get(&mode).unwrap_or_else(|| panic!("one_frame: sky model {mode:?}"))
        .as_ref().unwrap_or_else(|why| panic!("one_frame: sky model {mode:?}: {why}"));
    if sections.is_empty() { return; }
    let reader = crate::native_world_glue::ReadMemory(mem);
    let index = builder.push_layer(LayerPass {
        layer: LAYER, stencil_off: false, texaccum: false, items: 0..0, remainder: 0, inputs,
    }).expect("one_frame: sky material pass");
    let mut slot = 0;
    for section in sections {
        let rows = sky_rows::rows_of(&reader, u32::from(section.index))
            .unwrap_or_else(|why| panic!("one_frame: sky section {} pose: {why}", section.index));
        for &(part, shader, passes) in &section.parts {
            for pass in 0..passes {
                builder.push_layer_item(LayerItem {
                    slot, owner: LayerOwner::Object(InstanceKey(mode.0)),
                    key: ItemKey { record: 0, shader, section: section.index, part, implementation: 0 },
                    level: 0, pass, model: mode.0, rows: 0..0, lighting: None,
                    flags: PartFlags::STRIP | PartFlags::STENCIL_MARK, subparts: None, refusal: None, prt: None,
                }, &rows).expect("one_frame: sky material item");
                slot += 1;
            }
        }
    }
    let (scene, view) = builder.open().expect("one_frame: sky view");
    let pass = &scene.layer_passes[index as usize];
    // Layer fifteen never binds the layer-one/bloom material constant.
    let entry = ObjectLayerEntry { states: sky_states(), c18: MaterialConstant18::new([0.; 4], None, None) };
    let mut draws = Vec::new();
    {
        let mut lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
        let lit = lit.as_mut().expect("one_frame: sky GPU geometry");
        for item in scene.items_of(pass) {
            let planned = lit.plan_layer_item(mode.0, LAYER, scene, pass, item, &entry)
                .unwrap_or_else(|why| panic!("one_frame: sky {:?} pass {}: {why:?}", item.key, item.pass));
            draws.extend(planned.into_iter().map(|draw| (mode.0, draw)));
        }
        let (gpu, colour, depth) = crate::native_world_glue::pipeline_target();
        if !lit.frame_pipelines_ready(&gpu, colour, depth, &draws)
            .unwrap_or_else(|why| panic!("one_frame: sky pipeline: {why}"))
        {
            render_bridge::frame_wait::hold("sky");
            return;
        }
    }
    push_objects(u32::from(view.key.view), ObjectsPass { slot: ViewSlot::Late, models, draws, texaccum: None });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sky's strips draw unculled and with their depth clamped
    /// (`0x0004c690`'s `0x10` to `0x1d78`): the resolved draw clamps W, so
    /// a sky past the far plane fills the background instead of clipping
    /// away.
    #[test]
    fn the_sky_draws_unculled_with_its_depth_clamped() {
        let states = sky_states();
        assert_eq!(states.get(RenderStateType::DepthClipControl), Some(SKY_DEPTH_CLAMP));
        assert_eq!(states.get(RenderStateType::CullMode), Some(CullMode::None.xbox_value()));
        let draw = native_render::object_state::resolve(&[], &states, None).unwrap();
        assert!(draw.w_clamp);
        let opaque = native_render::object_state::resolve(&[], &opaque_states(), None).unwrap();
        assert!(!opaque.w_clamp, "the opaque pass clips");
    }
}
