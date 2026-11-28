//! The game's light pass, from the Rust view's flood and its scene items.

use engine::light_constants::Fpu;
use engine::render::light_gather::visible;
use guest_layout::memory::GuestMemory;
use scene_extract::lights::{candidates_with_weights, gather};
use scene_extract::visibility::objects::Clip;

pub(crate) fn draw_view(
    mem: &mut dyn GuestMemory,
    start: u16,
    clusters: &[u16],
    placements: &[u16],
    clip: &Clip,
    fpu: Fpu,
) {
    let handles = if start == u16::MAX && clusters.is_empty() {
        Vec::new()
    } else {
        gather::main_view(mem, 0, start, clusters, clip)
            .expect("one_frame: light reference partition")
    };
    let list = visible::from_handles(mem, &handles, fpu)
        .unwrap_or_else(|why| panic!("one_frame: light ranking {why:?}"));
    list.writes
        .apply(mem)
        .expect("one_frame: light ranking history write");
    let threshold = mem
        .f32(0x0045_dc58)
        .expect("one_frame: light draw threshold");
    let rows: Vec<_> = list
        .ranked()
        .iter()
        .filter(|r| f32::from_bits(r.weight) > threshold)
        .collect();
    let selected: Vec<_> = rows.iter().map(|r| r.light).collect();
    let weight = |handle| {
        rows.iter()
            .find(|r| r.light == handle)
            .map(|r| f32::from_bits(r.weight))
    };
    let mut items = candidates_with_weights(
        mem,
        fpu,
        Some(&handles),
        &selected,
        |r, d, f| crate::native_scene_lists::light_candidate_eligible(mem, r, d, f),
        weight,
    )
    .expect("one_frame: light candidates");
    for item in &mut items {
        item.guest_weight = weight(item.handle);
        item.guest_selected = item.guest_weight.is_some();
        if item.guest_selected {
            let c = item
                .candidate
                .as_ref()
                .expect("one_frame: selected light candidate");
            if item.definition_flags & 8 == 0
                && matches!(&c.volume, Some(frame_scene::LightVolume::Projected { .. }))
                && mem
                    .u8(0x004b_a020)
                    .expect("one_frame: dynamic shadows flag")
                    != 0
            {
                let table = mem
                    .u32(engine::render::light::ARRAY_POINTER)
                    .expect("one_frame: light table");
                let record = guest_layout::datum::DatumArray::at(table)
                    .try_get(mem, guest_layout::handle::DatumHandle(item.handle))
                    .expect("one_frame: shadow light datum")
                    .expect("one_frame: missing shadow light");
                if mem
                    .f32(record + 0xf8)
                    .expect("one_frame: dynamic shadow strength")
                    > 0.0
                {
                    panic!(
                        "one_frame: light {:#x} shadow caster and receiver groups",
                        item.handle
                    );
                }
            }
            item.flags = c
                .constants
                .as_ref()
                .expect("one_frame: selected light constants")
                .unshadowed
                .flags;
        }
    }
    let (items, host_items) = crate::scene_step::frame_lights(mem, items, &selected);
    if items.is_empty() && host_items.is_empty() {
        return;
    }
    let host = super::HOST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .expect("one_frame: light host");
    host.draw_view_lights(mem, &items, &host_items, clusters, placements, fpu);
}
