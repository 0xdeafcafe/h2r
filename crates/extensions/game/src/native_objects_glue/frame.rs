//! Opaque object instances from the view's visibility gather.
use super::*;
use frame_scene::{InstanceInput, ItemKey, SceneBuilder};
use gfx::state::{CompareFunc, CullMode, DepthBufferMode, FillMode, FrontFace, RenderStateType as R};

/// The opaque pass opens with depth writes and clockwise culling. The
/// mounted material supplies each part's overrides when planning the draw.
pub(crate) fn opaque_states() -> EntryStates {
    EntryStates::read(|state| Some(match state {
        R::ZEnable => DepthBufferMode::W.xbox_value(),
        R::ZFunc => CompareFunc::LessEqual.xbox_value(),
        R::ZWriteEnable | R::SrcBlend => 1,
        R::ColorWriteEnable => 0x0101_0101,
        R::CullMode => CullMode::Cw.xbox_value(),
        R::FrontFace => FrontFace::Cw.xbox_value(),
        R::FillMode | R::BackFillMode => FillMode::Solid.xbox_value(),
        R::AlphaFunc | R::StencilFunc => CompareFunc::Always.xbox_value(),
        R::StencilFail | R::StencilZFail | R::StencilPass => 0x1e00,
        R::StencilMask | R::StencilWriteMask => 0xff,
        R::BlendOp => 0x8006,
        _ => 0,
    }))
}

impl Glue {
    pub(super) fn draw_frame_objects(&self, mem: &dyn GuestMemory, handles: &[u32], lod: render_bridge::native_scene_lists::LodDetail, builder: &mut SceneBuilder) {
        let owner = mem.u32(0x004c_1bd0).expect("one_frame: first-person owner");
        let drawn: Vec<u32> = handles.iter().copied()
            .filter(|&handle| handle != owner && crate::forge_controls::parked() != Some(handle))
            .collect();
        if drawn.is_empty() {
            return;
        }
        let Some((models, generation)) = self.load(mem) else {
            // Visible objects without their models: the map load has them
            // resident (`render_bridge::map_load`), so after it this stops
            // by name; before (a load it did not wait on) the frame is held.
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            // No load of this map: its name did not read, or a map change
            // raced the ask (`Glue::load`), and the next frame's ask starts it.
            let Some(state) = state.as_ref().filter(|s| s.generation == native_map_work::generation()) else {
                render_bridge::map_load::not_resident("objects", "no object load for this map");
                return;
            };
            // MapState and its loader are the job token's only owners.
            // Publication becomes visible on the following frame.
            if state.published.is_none() && Arc::strong_count(&state.job) == 1 {
                panic!("one_frame: object loader for {} finished without resident models", state.name);
            }
            state.check_held_back("object models");
            render_bridge::map_load::not_resident(
                "objects",
                format_args!("the object models for {}", state.name),
            );
            return;
        };
        self.refresh_edits(mem, &models, generation);
        let mut slot = 0;
        {
            let coverage = models.coverage.read().unwrap_or_else(|e| e.into_inner());
            // Sections remap their nodes from the mounted models, not the
            // guest's geometry cache, which one_frame never fills.
            let maps = |model: u32| coverage.get(&TagId(model)).map(|cover| cover.node_maps.as_slice());
            let mounted = render_bridge::native_scene_lists::DisplayGeometry::Mounted(&maps);
            let mut extracted = Vec::new();
            let mut seen = HashSet::new();
            for &handle in &drawn {
                let records = render_bridge::native_scene_lists::frame_models(mem, handle, lod, mounted)
                    .unwrap_or_else(|why| panic!("one_frame: object {handle:#x} model or pose extraction: {why}"));
                extracted.extend(records.into_iter().filter(|(object, model, _)| seen.insert((object.handle, *model))));
            }
            for (object, model, sections) in extracted {
                let handle = object.handle;
                let cover = coverage.get(&TagId(model))
                    .unwrap_or_else(|| panic!("one_frame: object {handle:#x} mounted model {model:#x}"));
                let instance = builder.push_instance(InstanceInput {
                    key: InstanceKey(handle), model, definition: object.definition, nodes: &object.nodes,
                    sphere: object.sphere, lighting: object.lighting, defaults: object.defaults,
                }).expect("one_frame: object instance");
                for section in sections {
                    let parts = cover.display_parts.get(&section.section)
                        .unwrap_or_else(|| panic!("one_frame: model {model:#x} opaque section {}", section.section));
                    for &(part, shader) in parts {
                        let key = ItemKey { record: 0, shader, section: section.section, part,
                            implementation: section.implementation };
                        let range = &cover.ranges[&(section.section, part)];
                        let flags = if range.triangle_list { PartFlags::NONE } else { PartFlags::STRIP };
                        builder.push_part_flagged(instance, slot, key, 3, flags, None, &section.rows)
                            .expect("one_frame: object part order");
                        slot += 1;
                    }
                }
            }
        }

        let scene = builder.scene().expect("one_frame: objects outside a scene");
        let view = builder.view().expect("one_frame: objects outside a view");
        let entry = opaque_states();
        let time = native_render::layer_pass::render_time(&crate::native_world_glue::ReadMemory(mem));
        let mut draws = Vec::new();
        {
            let mut lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
            let lit = lit.as_mut().expect("one_frame: mounted object geometry unavailable");
            for instance in scene.instances_of(view) {
                for part in scene.parts_of(instance) {
                    let draw = lit.plan_part_of(instance.model, scene, instance, part, &entry, time,
                        view.structure_parameters.as_ref()).unwrap_or_else(|why| {
                            panic!("one_frame: model {:#x} part {:?}: {why}", instance.model, part.key)
                        });
                    draws.push((instance.model, draw));
                }
            }
            if !draws.is_empty() {
                let (gpu, colour, depth) = crate::native_world_glue::pipeline_target();
                if !lit.frame_pipelines_ready(&gpu, colour, depth, &draws)
                    .unwrap_or_else(|why| panic!("one_frame: opaque object pipeline: {why}"))
                {
                    render_bridge::frame_wait::hold("objects");
                    return;
                }
            }
        }
        if !draws.is_empty() {
            let texaccum = frame_accumulation(&draws);
            push_objects(u32::from(view.key.view), ObjectsPass { slot: ViewSlot::OpaqueBase, models, draws, texaccum });
        }
    }
}
