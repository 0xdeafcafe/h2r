//! BSP material passes for the current portal-visible clusters and placements.
use std::collections::HashSet;

use super::*;
use frame_scene::{ItemKey, LayerInputs, SceneBuilder};
use frame_types::TargetRef;

pub(super) fn draw(state: &State, mem: &dyn GuestMemory, builder: &mut SceneBuilder,
    placements: &[u16], layer: u8, inputs: LayerInputs) {
    let (scene, view) = builder.open().expect("one_frame: BSP layer without a view");
    let view_index = view.key.view;
    let camera = view.camera;
    let token = crate::native_world_glue::view_token(scene.id.frame, u32::from(view_index));
    let owners: HashSet<_> = scene.clusters_of(view).iter().map(|&i| Owner::Cluster(i.into()))
        .chain(placements.iter().map(|&i| Owner::Instance(i.into()))).collect();
    let frames = frame_builder();
    // Layer three samples target one even when layer one emitted no geometry.
    if layer == 1 {
        frames.push(FrameOp::Clear {
            colour: TargetRef::Game(1),
            depth: TargetRef::None,
            clear: gfx::state::Clear {
                color: Some([0.0; 4]),
                depth: None,
                stencil: None,
            },
        });
    }
    if owners.is_empty() {
        return;
    }
    let ready = {
        let state = state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ready) = crate::native_world_glue::ready_or_pending(&state, mem, "layers") else {
            return;
        };
        ready
    };
    let Some((layers, _)) = ready.stage(&ready.layers, "layers") else {
        return;
    };
    // The load keeps only the layers the BSP's materials draw.
    let Some(data) = layers.layers.get(&layer) else {
        return;
    };
    if let Some((owner, part, material, reason)) = data
        .unavailable
        .iter()
        .find(|(owner, ..)| owners.contains(owner))
    {
        let why = data
            .material_refused
            .get(material)
            .map_or("", String::as_str);
        panic!(
            "one_frame: BSP layer {layer} {owner:?} part {part}, material {material}: {reason}: {why}"
        );
    }
    let mut parts: Vec<_> = data
        .parts
        .iter()
        .map(|&(part, _)| part)
        .filter(|(owner, _)| owners.contains(owner))
        .collect();
    if parts.is_empty() {
        return;
    }
    if layer == 15 {
        let bounds = ready.part_bounds.read().unwrap_or_else(|e| e.into_inner());
        let depth = |part| {
            let b = bounds.get(&part).unwrap_or_else(|| panic!("one_frame: transparent BSP part {part:?} bounds"));
            (0..3).map(|i| ((b.min[i] + b.max[i]) * 0.5 - camera.position[i]) * camera.forward[i]).sum::<f32>()
        };
        parts.sort_by(|a, b| depth(*b).total_cmp(&depth(*a)));
    }
    let pass = LayerPass { layer, stencil_off: true, texaccum: true, items: 0..0, remainder: 0, inputs };
    let index = builder.push_layer(pass).expect("one_frame: BSP material pass");
    for (slot, &(owner, part)) in parts.iter().enumerate() {
        let &(_, shader) = data.part_set.get(&(owner, part))
            .unwrap_or_else(|| panic!("one_frame: BSP layer {layer} geometry {owner:?} part {part}"));
        let owner = match owner {
            Owner::Cluster(i) => LayerOwner::Cluster(u16::try_from(i).expect("one_frame: BSP cluster index")),
            Owner::Instance(i) => LayerOwner::Placement(u16::try_from(i).expect("one_frame: BSP placement index")),
        };
        builder.push_layer_item(LayerItem {
            slot: slot as u32, owner, key: ItemKey { record: 0, shader, section: 0, part, implementation: 0 },
            level: 0, pass: 0, model: u32::MAX, rows: 0..0, lighting: None, flags: PartFlags::NONE,
            subparts: None, refusal: None, prt: None,
        }, &[]).expect("one_frame: BSP material item");
    }
    let scene = builder.scene().expect("one_frame: BSP material scene");
    let pass = &scene.layer_passes[index as usize];
    let mut samples = LayerSamples::new();
    let mut fogs = HashMap::new();
    // The material's fog overrides the native pass's initial, disabled fog.
    let base_fog = [Some(0), Some(0), Some(0), Some(1.0f32.to_bits()), Some(1.0f32.to_bits()), Some(0), Some(0)];
    for item in scene.items_of(pass) {
        let (material, _) = data.part_set[&parts[item.slot as usize]];
        if fogs.contains_key(&material) { continue; }
        let draw = layer_pass::plan_item(pass, item, &mut Loaded(layers))
            .unwrap_or_else(|why| panic!("one_frame: BSP layer {layer} material {material}: {why:?}"));
        if let Some(constants) = sampled_constants(&draw) { samples.insert(material, constants); }
        let words = data.words[&material].resolve(&base_fog).expect("one_frame: material fog");
        fogs.insert(material, fog_of(&words));
    }
    // The render-target engine textures the parts' passes sample, as the
    // frame graph's targets (`LayerViewPass::samples`).
    let mut ids: Vec<u8> = parts.iter()
        .flat_map(|key| data.engine_textures(data.part_set[key].0))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    // What each id binds this frame: the one supply every stage shares
    // (`native_render::screen_look::bound`), over the words the switch reads.
    let words = engine_words(mem);
    let mut wanted: Vec<u8> = Vec::new();
    let mut engines = Vec::new();
    let mut world_view = false;
    for id in ids {
        use native_render::screen_look::Bound;
        let target = match native_render::screen_look::bound(id, &words) {
            Bound::Target(t) => t,
            Bound::Slot(address) => mem.u32(address)
                .unwrap_or_else(|_| panic!("one_frame: BSP layer {layer} engine texture {id}: the slot word {address:#x} does not read")),
            // The words choose the rasterizer default texture (18, 27):
            // the set binds it as a tag bitmap, so the draw gives no view
            // (`FogSet::supply`).
            Bound::Bitmap { offset, image: 0 } if offset == tags::material::RASTERIZER_DEFAULT && matches!(id, 18 | 27) => continue,
            // The widget's bitmap (16, `0x00019817` into `0x000143c0`): a
            // datum of -1 binds the default texture, as 18 and 27 do.
            Bound::Global => {
                let datum = mem.u32(0x004e_6978)
                    .unwrap_or_else(|_| panic!("one_frame: BSP layer {layer} engine texture {id}: the widget bitmap word does not read"));
                if datum != u32::MAX {
                    panic!(
                        "one_frame: BSP layer {layer} samples engine texture {id} with the widget bitmap {datum:#x} set: \
                         a layer pass is not given a widget's bitmap"
                    );
                }
                continue;
            }
            // The bound colour, copied before the layer's pass.
            Bound::View => {
                world_view = true;
                continue;
            }
            other => panic!(
                "one_frame: BSP layer {layer} samples engine texture {id}, which binds {other:?} this frame: \
                 a layer pass is not given it"
            ),
        };
        let target = u8::try_from(target)
            .unwrap_or_else(|_| panic!("one_frame: BSP layer {layer} engine texture {id} names no render target ({target:#x})"));
        let at = wanted.iter().position(|&w| w == target).unwrap_or_else(|| { wanted.push(target); wanted.len() - 1 });
        engines.push((id, at));
    }
    let (targets, _) = crate::native_ocean_glue::sampled_targets(mem, &wanted)
        .unwrap_or_else(|why| panic!("one_frame: BSP layer {layer} engine texture targets {wanted:?}: {why}"));
    let slot = match layer { 2 => Slot::AfterLights, 15 | 17 => Slot::Transparents, _ => Slot::Opaque };
    if layer == 1 {
        frames.push(FrameOp::Bind { colour: TargetRef::Game(1), depth: TargetRef::SceneDepth });
    }
    frames.push(FrameOp::Stage {
        slot: SlotAt { slot, view: view_index },
        stage: Box::new(LayerViewPass {
            ready: Some(ready), objects: None, texaccum: None, layer, runs: vec![LayerRun::World(parts)],
            samples, fogs, stencil: gfx::state::StencilState::default(), copy_at: None, camera: None, token, targets, engines, world_view,
        }),
    });
    if layer == 1 {
        frames.push(FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth });
    }
}

/// The words the engine-texture switch (`0x00019530`) reads, as the guest
/// holds them now (`native_render::screen_look::EngineWords`).
pub(super) fn engine_words(mem: &dyn GuestMemory) -> native_render::screen_look::EngineWords {
    let byte = |address| mem.u8(address).is_ok_and(|b| b != 0);
    native_render::screen_look::EngineWords {
        light_context: mem.u32(0x0048_58c8).is_ok_and(|w| w & 0xffff != 0),
        fog: byte(0x0048_5a76),
        flag_485607: byte(0x0048_5607),
        // `0x00025960`: the first live of targets `0x14` and `0x12`.
        target_18: [0x14u32, 0x12].into_iter().find(|&t| crate::native_shadows_glue::target_header(mem, t).is_some()),
    }
}
