//! Late draws of a game view, in scene-pass order.

use engine::{colour_pass, light_constants::Fpu, screen_effects};
use frame_scene::{ViewKey, late::PostEffect};
use guest_layout::memory::{GuestMemory, MemFault};

use crate::{native_flare_query as query, native_post, native_world::Mem, scene_step};
use scene_extract::flares;

pub(super) fn draw(
    mem: &mut dyn GuestMemory,
    key: ViewKey,
    placements: &[u16],
    fp: Fpu,
    scratch: u32,
    camera: frame_scene::Camera,
) -> Result<(), MemFault> {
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
    if late {
        reflections(mem, u32::from(key.view))?;
    }
    Ok(())
}

/// The reflection writer resets the four-entry list before visiting this
/// view's class 0..3 flares. Only entries with visible reflections need
/// the per-reflection material, transform and billboard producer.
fn reflections(mem: &mut dyn GuestMemory, view: u32) -> Result<(), MemFault> {
    mem.set_u8(0x004c_19c0, 0)?;
    mem.set_u32(flares::LATE_COUNT, 0)?;
    if flares::walk_frame(&Mem(mem), view).is_none() {
        return Ok(());
    }
    let count = flares::count(&Mem(mem)).expect("one_frame: reflection entry count");
    for i in 0..count {
        let entry = flares::Entry::read(&Mem(mem), i).expect("one_frame: reflection entry");
        if !entry.active() || entry.view() != view || entry.class() >= 4 || entry.datum == u32::MAX
        {
            continue;
        }
        let table = mem.u32(flares::TAGS)?;
        let lens = mem.u32(table.wrapping_add((entry.datum & 0xffff) * 16 + 8))?;
        if mem.u32(lens.wrapping_add(0x40))? as i32 <= 0 {
            continue;
        }
        if mem.u8(lens.wrapping_add(0x28))? & 2 == 0 && entry.flags & 1 != 0 {
            let scale = mem.f32(0x0052_34c8)?;
            let visible = |byte: u8| (f32::from(byte) * scale).clamp(0.0, 1.0) > 0.0;
            if !visible(entry.byte()) {
                continue;
            }
            let linked = entry.flags >> 7 & 0x1ff;
            if linked != 0x1ff && linked < count {
                let other = flares::Entry::read(&Mem(mem), linked)
                    .expect("one_frame: linked reflection entry");
                if other.view() == view && other.flags & 0xff83 == 0xff83 && !visible(other.byte())
                {
                    continue;
                }
            }
        }
        unimplemented!(
            "one_frame: reflection billboards for lens {:#x}",
            entry.datum
        );
    }
    Ok(())
}
