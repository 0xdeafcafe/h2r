//! The guest's sky drawn from its live pose, and its ocean reflection; its
//! parts are loaded and planned by `level_objects::sky`.
use super::*;
use frame_scene::SceneBuilder;
use level_objects::sky::{Planned, plan};
pub(super) use level_objects::sky::{Section, donor_models, load, model_ids, unfogged_model_ids};
use scene_extract::layout::sky_rows;

/// The sky the ocean's reflection draws on its bound target: the same
/// draws as the view's, recorded under the mirrored view the reflection
/// made (`0x0003bd00` calls `0x00012fa0` for it, then the sky), at the
/// reflection target's guest size.
struct MirroredSky {
    pass: ObjectsPass,
    /// `c[0..12]`: the words `0x00012fa0` loads.
    words: [u32; 48],
}

/// The reflection target's guest size (512 by 256, `Game(0x15)`).
const REFLECTION_SIZE: (u32, u32) = (512, 256);

/// `request` as the mirrored view gives it: its first twelve registers
/// from the reflection's `words`, and the reflection target's guest size.
fn mirrored_view(request: &native_render::program::ViewInputs, words: &[u32; 48]) -> native_render::program::ViewInputs {
    let mut view = *request;
    for (register, row) in view.constants.iter_mut().zip(words.chunks_exact(4)) {
        *register = std::array::from_fn(|i| f32::from_bits(row[i]));
    }
    view.guest_size = REFLECTION_SIZE;
    view
}

impl native_render::stage::Stage for MirroredSky {
    fn name(&self) -> &'static str { "sky_reflection" }

    fn pass(&self) -> Option<native_render::passes::Pass> { Some(native_render::passes::Pass::Sky) }

    fn samples(&self) -> Vec<frame_types::TargetRef> { native_render::stage::Stage::samples(&self.pass) }

    fn record(&mut self, t: &gfx::external::ExternalAttachments, request: &native_render::program::ViewInputs) -> native_render::stage::StageWork {
        let view = mirrored_view(request, &self.words);
        native_render::stage::Stage::record(&mut self.pass, t, &view)
    }
}

/// The ocean's mirror of the open view: the frame's op that, with
/// Reflections at Planar, draws the view's opaque world and objects again
/// on the reflection's target under `words` (the reflection pushes it
/// after binding and clearing the target, before its sky).
pub(super) fn mirror(words: &[u32; 48], height: f32, builder: &mut SceneBuilder) {
    let (_, view) = builder.open().expect("one_frame: ocean mirror view");
    native_render::stage::frame_builder().push(native_render::stage::FrameOp::Mirror {
        view: view.key.view, words: Box::new(*words), height,
    });
}

pub(super) fn draw(glue: &Glue, mem: &dyn GuestMemory, mode: TagId, inputs: frame_scene::LayerInputs, mirror: Option<&[u32; 48]>, builder: &mut SceneBuilder) {
    // The camera's sky, whether or not its draws plan: a sky whose load
    // failed has no parts, so no body of another sky stands over it.
    native_render::sky_paint::select(mode.0);
    let Some((models, _)) = glue.load(mem) else {
        // The selected sky without its model: the map load has it resident
        // (`render_bridge::map_load`), so after it this stops by name;
        // before (a load it did not wait on) the frame is held.
        let state = glue.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = state.as_ref().filter(|s| s.generation == native_map_work::generation()) {
            if s.published.is_none() && Arc::strong_count(&s.job) == 1 {
                // A gap: the sky draws as nothing on this map.
                render_bridge::gap::once(format_args!("one_frame: sky loader for {} finished without resident models", s.name));
                return;
            }
            s.check_held_back("sky models");
        }
        render_bridge::map_load::not_resident("sky", format_args!("sky model {mode:?}"));
        return;
    };
    // The far models the 3D sky preset stands where painted parts were
    // (the ocean's reflection keeps the painted parts, [`plan`]).
    if mirror.is_none() {
        level_objects::far::draw(&models.far, mode, &inputs, builder, crate::native_world_glue::pipeline_target);
    }
    let Some(sections) = models.skies.get(&mode) else {
        render_bridge::gap::once(format_args!("one_frame: sky model {mode:?} is not loaded"));
        return;
    };
    let sections = match sections {
        Ok(sections) => sections,
        Err(why) => {
            render_bridge::gap::once(format_args!("one_frame: sky model {mode:?}: {why}"));
            return;
        }
    };
    let reader = crate::native_world_glue::ReadMemory(mem);
    if sections.iter().any(|s| !s.h3.is_empty()) {
        match mirror {
            None => draw_h3(&models, mem, mode, sections, builder),
            Some(_) => { render_bridge::gap::once("one_frame: the ocean's reflection leaves out the sky's halo 3 parts"); }
        }
    }
    let rows = |section: &Section| {
        sky_rows::rows_of(&reader, u32::from(section.index), || Ok(section.node_map.clone())).map_err(str::to_owned)
    };
    let pass = match plan(&models, mode, sections, inputs, builder, crate::native_world_glue::pipeline_target(), native_map_work::generation(), rows) {
        Ok(Planned::Pass(passes)) => passes,
        Ok(Planned::Nothing) => {
            render_bridge::native_sky::step("no_layer_15_part");
            return;
        }
        Ok(Planned::Held) => {
            render_bridge::native_sky::step("pipeline_held");
            render_bridge::frame_wait::hold("sky");
            return;
        }
        Err(why) => {
            render_bridge::gap::once(format_args!("one_frame: {why}"));
            return;
        }
    };
    // What the frame will issue, for a sky that is in the scene and not on
    // screen (`render.scene`: `sky_pushed`, `sky_draw_<shape>`).
    render_bridge::native_sky::step("pushed");
    for (_, d) in pass.0.iter().flat_map(|run| run.draws.iter()) {
        let s = &d.state;
        render_bridge::native_sky::step(render_bridge::native_sky::draw_shape(
            s.depth_compare, s.depth_write, s.blend.is_some(), s.color_writes.bits(), s.w_clamp));
    }
    let (_, view) = builder.open().expect("one_frame: sky view");
    match mirror {
        None => {
            for run in pass.0 {
                push_objects(u32::from(view.key.view), run);
            }
        }
        // Pushed in order with the reflection's bind and clear, so it
        // draws on the target they bound, run after run.
        Some(words) => {
            // With bodies drawn the reflection lays the live 3D sky after
            // each run, under its own rays (`sky_stage::reflected`), and the
            // painted parts the bodies replace stay out of it.
            let live = !native_render::sky_bodies::drawn().is_empty();
            let masks: Vec<u32> = pass.0.iter().map(|run| run.bodies_after).collect();
            let mut reflected = if live { native_render::frame_graph::sky_stage::reflected(words, &masks) } else { Vec::new() };
            for (n, mut pass) in pass.0.into_iter().enumerate() {
                // No cloud with depth draws in it: it keeps the painted ones.
                pass.given.clear();
                let extra = std::mem::take(&mut pass.mirror_extra);
                pass.extend(extra);
                // Otherwise the reflection has no bodies: it wears their painted parts.
                let bodies = std::mem::take(&mut pass.mirror_bodies);
                if !live {
                    pass.extend(bodies);
                }
                let slot = frame_types::SlotAt { slot: frame_types::Slot::AfterLights, view: view.key.view };
                native_render::stage::frame_builder().push(native_render::stage::FrameOp::Stage { slot, stage: Box::new(MirroredSky { pass, words: *words }) });
                if let Some(stage) = reflected.get_mut(n).and_then(Option::take) {
                    native_render::stage::frame_builder().push(native_render::stage::FrameOp::Stage { slot, stage });
                }
            }
        }
    }
}

/// The sky's Halo 3 parts as the family's sky stage
/// (`h3_render::objects::SkyStage`), in the view's late slot where
/// the layer-15 parts draw: each section's rows as its palette, and the
/// probe at the sky's origin (its first node), which lights a part with no
/// vertex colour.
fn draw_h3(models: &Models, mem: &dyn GuestMemory, mode: TagId, sections: &[Section], builder: &mut SceneBuilder) {
    let reader = crate::native_world_glue::ReadMemory(mem);
    let mut draws = Vec::new();
    for section in sections.iter().filter(|s| !s.h3.is_empty()) {
        let rows = match sky_rows::rows_of(&reader, u32::from(section.index), || Ok(section.node_map.clone())) {
            Ok(rows) => rows,
            Err(why) => {
                render_bridge::gap::once(format_args!("one_frame: sky section {} pose: {why}", section.index));
                return;
            }
        };
        let origin = match rows.get(..3) {
            Some([a, b, c]) => [a[3], b[3], c[3]],
            _ => [0.0; 3],
        };
        let probe = h3_render::objects::probe_at(origin);
        for &part in &section.h3 {
            // The sky is no object: its change colours are white.
            draws.push(h3_render::objects::Draw {
                sphere: None,
                key: (mode.0, section.index, part),
                palette: rows.clone(),
                probe,
                change_colours: h3_render::reference::WHITE_CHANGE_COLOURS,
                functions: Default::default(),
                scene_rows: None,
            });
        }
    }
    if draws.is_empty() {
        return;
    }
    let (_, view) = builder.open().expect("one_frame: sky view");
    render_bridge::native_sky::step("h3_pushed");
    native_render::stage::frame_builder().push(native_render::stage::FrameOp::Stage {
        slot: frame_types::SlotAt { slot: frame_types::Slot::AfterLights, view: view.key.view },
        stage: Box::new(h3_render::objects::SkyStage { objects: models.h3.clone(), draws }),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reflections_sky_takes_the_mirrored_registers_and_the_targets_size() {
        let request = native_render::program::ViewInputs {
            constants: std::array::from_fn(|_| [1.0; 4]),
            guest_size: (640, 480),
            size: (1280, 960),
            z_scale: 7.0,
            eye_view: false,
            w_clip: None,
        };
        let words: [u32; 48] = std::array::from_fn(|i| (i as f32).to_bits());
        let view = mirrored_view(&request, &words);
        assert_eq!(view.constants[0], [0.0, 1.0, 2.0, 3.0]);
        assert_eq!(view.constants[11], [44.0, 45.0, 46.0, 47.0]);
        assert_eq!(view.constants[12], [1.0; 4], "past the transform, the view's");
        assert_eq!((view.guest_size, view.size, view.z_scale), (REFLECTION_SIZE, (1280, 960), 7.0));
    }
}
