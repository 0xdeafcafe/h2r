//! Late draws of a game view, in scene-pass order.

use engine::{colour_pass, light_constants::Fpu, screen_effects};
use frame_scene::{ViewKey, late::PostEffect};
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::VISIBILITY_WALK;

use crate::{native_flare_query as query, native_post, native_world::Mem, scene_step};
use scene_extract::flares;

/// The flare walker `0x00020bb0`, which `0x0002df00` calls with the
/// reflection callback.
pub(super) const WALK: u32 = VISIBILITY_WALK.base;

/// The reflection callback `0x0002e9e0` and the class mask the draw pass
/// walks (`0x0002e18c`..`0x0002e194`).
const REFLECTION_CALLBACK: u32 = 0x0002_e9e0;
const REFLECTION_CLASSES: u32 = 0xf;
/// The late list's flag byte (`0x0002e197`); its count is
/// [`flares::LATE_COUNT`] (`0x0002e19d`).
const LATE_FLAG: u32 = 0x004c_19c0;

/// `0x00020bb0(view, classes, 0, 0, 0, callback)`: the draw pass's walk,
/// with no query.
fn walk(view: u8) -> GuestCall {
    GuestCall::new(WALK).args([
        u32::from(view),
        REFLECTION_CLASSES,
        0,
        0,
        0,
        REFLECTION_CALLBACK,
    ])
}

/// The flare draw pass's reflections for a late view: the late list reset
/// as `0x0002e197` does, then the guest's walker over the view's class
/// 0..3 flares. The callback's culls and per-reflection set-up stay the
/// guest's; its billboard site (`FLARE_REFLECTION_DRAW`) is
/// `native_billboards`' hook, which pushes each reflection to the open
/// view's effects, drawn by the frame graph's ribbon stage.
pub(super) async fn reflections(cx: &Cx, view: u8) -> Result<(), EntryError> {
    cx.write(|m| -> Result<(), MemFault> {
        m.set_u8(LATE_FLAG, 0)?;
        m.set_u32(flares::LATE_COUNT, 0)
    })?;
    cx.call(walk(view)).await?;
    Ok(())
}

pub(super) fn draw(
    mem: &mut dyn GuestMemory,
    key: ViewKey,
    placements: &[u16],
    fp: Fpu,
    scratch: u32,
    camera: frame_scene::Camera,
) -> Result<bool, MemFault> {
    let clusters = scene_step::with_open(|open| {
        let (scene, view) = open.expect("one_frame: late view");
        assert_eq!(view.key, key, "one_frame: late view key");
        scene.clusters_of(view).to_vec()
    });
    if mem.u16(0x0048_5602)? != 2 && mem.u8(0x0048_575c)? != 0 {
        crate::native_objects::frame_sky(mem)?;
    }
    if !clusters.is_empty() || !placements.is_empty() {
        if native_render::fog::layer_draws(&Mem(mem)).expect("one_frame: fog gate") {
            crate::native_fog::draw_view(mem, key, &clusters, placements);
        }
        if mem.u32(crate::native_water::WATER_GATE)? & 0x10 == 0 {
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
    }

    crate::native_layers::frame_late(mem, placements, 15);
    let primary = mem.u16(0x0048_5602)? != 2;
    let late = primary && mem.u32(colour_pass::global::VIEW_KIND)? != 6;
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
    let post = scene_extract::late::post(&Mem(mem), late, colour)
        .expect("one_frame: post scene parameters");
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
    Ok(late)
}


#[cfg(test)]
mod tests {
    use super::*;

    /// The walk is the draw pass's: the reflection callback with no query,
    /// which `native_flare_query` hands to the guest's walker.
    #[test]
    fn the_walk_is_the_draw_passes_with_the_reflection_callback() {
        let call = walk(2);
        assert_eq!(call.target, 0x0002_0bb0);
        assert_eq!(call.args, [2, 0xf, 0, 0, 0, 0x0002_e9e0]);
    }
}
