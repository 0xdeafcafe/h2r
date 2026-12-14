//! Late draws of a game view, in scene-pass order.

use engine::{colour_pass, light_constants::Fpu, screen_effects};
use frame_scene::{ViewKey, late::PostEffect};
use guest_layout::memory::{GuestMemory, MemFault};

use crate::{native_flare_query as query, native_post, native_world::Mem, scene_step};
use scene_extract::flares;

/// The scene passes' third argument (`0x00013680` pushes it at
/// `0x00013783`): the primary view (`[0x00485602]` not 2) of a view kind
/// other than 6. It gates the light flares (`0x0002c340` at `0x0002c15f`,
/// [`super::lights`]), the flare query and the flare draw pass.
pub(super) fn gate(mem: &dyn GuestMemory) -> Result<bool, MemFault> {
    Ok(mem.u16(0x0048_5602)? != 2 && mem.u32(colour_pass::global::VIEW_KIND)? != 6)
}

pub(super) fn draw(
    mem: &mut dyn GuestMemory,
    key: ViewKey,
    placements: &[u16],
    fp: Fpu,
    scratch: u32,
    camera: frame_scene::Camera,
    markers: Option<crate::native_objects::MarkerDraw>,
) -> Result<bool, MemFault> {
    let clusters = scene_step::with_open(|open| {
        let (scene, view) = open.expect("one_frame: late view");
        assert_eq!(view.key, key, "one_frame: late view key");
        scene.clusters_of(view).to_vec()
    });
    let sky = mem.u16(0x0048_5602)? != 2 && mem.u8(0x0048_575c)? != 0;
    let order = SkyOrder::of(sky, sky && crate::native_objects::sky_after_fog(mem)?);
    if order == SkyOrder::BeforeFog {
        crate::native_objects::frame_sky(mem)?;
    }
    // The planar fog's screen quad (`0x00025d50`), between the sky and
    // layer 16 (`0x0002c0d1`): the atmosphere's haze over the world.
    crate::native_fog_quad::draw_view(mem, fp.mxcsr, fp.x87_control);
    // A Halo 1 sky draws over the haze: Halo 1 fogs its level's surfaces
    // and never its sky (docs/graphics/retire-d3d-r5.md, "The sky and
    // the fog").
    if order == SkyOrder::AfterFog {
        crate::native_objects::frame_sky(mem)?;
    }
    if !clusters.is_empty() || !placements.is_empty() {
        if native_render::fog::layer_draws(&Mem(mem)).expect("one_frame: fog gate") {
            crate::native_fog::draw_view(mem, key, &clusters, placements);
        }
        if mem.u32(crate::native_water::WATER_GATE)? & 0x10 != 0 {
            crate::water_end::not_reached(mem, true);
        } else {
            crate::native_water::draw_view(mem, key, &clusters, placements);
            let clear = scene_step::with_open(|o| {
                o.expect("one_frame: ocean view")
                    .1
                    .water
                    .as_ref()
                    .is_none_or(|layer| layer.parts.is_empty())
            });
            crate::water_end::draw_scene(mem, clear, scratch, fp);
        }
    } else {
        crate::water_end::not_reached(mem, false);
    }

    crate::native_layers::frame_late(mem, placements, 15);
    if let Some(markers) = markers { scene_step::with_builder(markers.submit); }
    // The second fog's screen fans (`0x00025dc0`, call site `0x0002c1cb`),
    // after the sorted transparents and before the first person.
    crate::native_fog_fans::draw_view(mem, fp.mxcsr, fp.x87_control, scratch);
    let primary = mem.u16(0x0048_5602)? != 2;
    let late = gate(mem)?;
    let colour = primary
        && screen_effects::full_screen_single_view(mem).expect("one_frame: screen effect viewport");
    if late && let Some(frame) = flares::walk_frame(&Mem(mem), u32::from(key.view)) {
        query::with_host(|host, state| {
            let plan = query::plan_walk(mem, host, state, u32::from(key.view), frame)?;
            let counts = query::place(mem, host, &plan)?;
            query::commit_walk(mem, state, frame, &plan, counts)
        })
        .expect("one_frame: flare query host")
        .expect("one_frame: flare visibility");
    }
    if colour {
        crate::native_layers::frame_late(mem, placements, 17);
    }
    // Scoped to the first-person scene view. Write the final world layer
    // before opening it so both keep contiguous ranges in the frame.
    crate::native_first_person::frame_draw(mem, key, camera);
    if let Some((view, frame)) = flares::read_gate(&Mem(mem)) {
        query::with_host(|host, state| query::cut_read(mem, host, state, view, frame))
            .expect("one_frame: flare read host")
            .expect("one_frame: flare visibility read");
    }
    // A game's draw ahead of the post passes, where the guest called
    // `render_screen_effects` (`crate::late_seam`).
    crate::late_seam::run(mem);
    let float = fp;
    let mut post = scene_extract::late::post(&Mem(mem), late, colour)
        .expect("one_frame: post scene parameters");
    // Diagnostic only (render.scene): an unreadable entry reads as none.
    post.functions = screen_effects::entries(mem, fp.mxcsr, fp.x87_control)
        .unwrap_or_default()
        .into_iter()
        .map(|e| frame_scene::PostFunction {
            entry: e.entry,
            datum: e.datum,
            indices: e.functions,
            inputs: e.inputs,
            values: e.values,
        })
        .collect();
    let args = if colour {
        colour_pass::arguments(mem, fp.mxcsr, fp.x87_control).expect("one_frame: glow arguments")
    } else {
        None
    };
    let effects: Vec<_> = screen_effects::drawn(mem, fp.mxcsr, fp.x87_control)
        .expect("one_frame: scenario screen effects")
        .into_iter()
        .map(|e| PostEffect {
            datum: e.datum,
            values: Some(e.values),
            columns: 2,
            rows: 2,
        })
        .collect();
    let (args, effects) = scene_step::record_post(key, post, args, &effects);
    let fp = native_post::Fp {
        mxcsr: fp.mxcsr,
        x87_control: fp.x87_control,
    };
    if let Some(args) = args {
        let params =
            colour_pass::parameters(mem, args, fp.mxcsr).expect("one_frame: glow parameters");
        params.write_reset(mem).expect("one_frame: glow reset");
        if params.draws {
            native_post::glow(mem, &params, fp);
        }
    }
    if !effects.is_empty() {
        let corners =
            screen_effects::corners(mem, fp.mxcsr).expect("one_frame: screen effect corners");
        for (i, word) in corners.into_iter().flatten().enumerate() {
            mem.set_u32(scratch + 16 + 4 * i as u32, word)?;
        }
        for effect in effects {
            for (i, word) in effect
                .values
                .expect("one_frame: screen effect values")
                .into_iter()
                .enumerate()
            {
                mem.set_u32(scratch + 4 * i as u32, word)?;
            }
            native_post::draw_effect(
                mem,
                native_post::ScreenEffect {
                    datum: effect.datum,
                    values: scratch,
                    columns: effect.columns,
                    rows: effect.rows,
                    corners: scratch + 16,
                },
                fp,
            );
        }
    }
    // The flare draw pass `0x0002df00`, the post's last call: reflections,
    // then the late glows.
    if late {
        // A pass this cannot make is a gap, logged once; only a guest
        // memory fault stops ([`crate::gap::refusal`]).
        if let Err(cause) = crate::flare_pass::draw(mem, u32::from(key.view), float) {
            crate::gap::refusal("one_frame: flare pass", cause);
        }
    }
    // The cinematic depth of field (`0x00021a80`), the end of the scene
    // wrapper `0x00013680`: after everything the scene passes drew, before
    // the HUD. The wrapper's gates are the primary view's full-screen
    // single view (`colour`) and the record's state.
    if colour {
        native_post::depth_of_field(mem, fp);
    }
    Ok(late)
}

/// Where the view's sky draws against the atmosphere's fog screen pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SkyOrder {
    /// No sky this view (the primary view's gate at `0x0048575c`).
    None,
    /// Before the fog, which then hazes it: Halo 2's order
    /// (`0x0002c0d1` follows the sky).
    BeforeFog,
    /// After the fog, unhazed: a Halo 1 sky
    /// ([`crate::native_objects::sky_after_fog`]).
    AfterFog,
}

impl SkyOrder {
    fn of(drawn: bool, after_fog: bool) -> Self {
        match (drawn, after_fog) {
            (false, _) => SkyOrder::None,
            (true, false) => SkyOrder::BeforeFog,
            (true, true) => SkyOrder::AfterFog,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SkyOrder;

    /// A Halo 2 sky draws before the fog's screen pass and takes its
    /// haze; a Halo 1 sky draws after it; no sky draws at neither.
    #[test]
    fn a_halo1_sky_draws_after_the_fog_and_a_halo2_sky_before() {
        assert_eq!(SkyOrder::of(true, false), SkyOrder::BeforeFog);
        assert_eq!(SkyOrder::of(true, true), SkyOrder::AfterFog);
        assert_eq!(SkyOrder::of(false, false), SkyOrder::None);
        assert_eq!(SkyOrder::of(false, true), SkyOrder::None);
    }
}
