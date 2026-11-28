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
            let c =
                selected_candidate(&*mem, item.handle, item.definition, item.candidate.as_ref());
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

/// The candidate of a light the ranking selected. The ranking and the
/// candidate builder apply the same eligibility (`candidate_eligible`), so
/// a selected light without one is a gap in the builder: it panics with
/// the light's handle, its definition and why its record was refused.
fn selected_candidate<'a>(
    m: &dyn GuestMemory,
    handle: u32,
    definition: u32,
    candidate: Option<&'a frame_scene::LightCandidate>,
) -> &'a frame_scene::LightCandidate {
    candidate.unwrap_or_else(|| {
        panic!(
            "one_frame: selected light {handle:#x} (definition {definition:#x}) has no candidate: {}",
            refusal(m, handle)
        )
    })
}

fn refusal(m: &dyn GuestMemory, handle: u32) -> String {
    use engine::render::light;
    match light::read(m, guest_layout::handle::DatumHandle(handle)) {
        Err(fault) => format!("the record does not read ({fault:?})"),
        Ok(None) => "the record is not in the light array".into(),
        Ok(Some(Err(why))) => format!("{why:?}"),
        Ok(Some(Ok(record))) => match record.check() {
            Err(why) => format!("{why:?}"),
            Ok(()) => "the ligh tag, the definition or the record's weight did not read".into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::light_passes as lp;
    use engine::render::light::{self, layout as record};
    use guest_layout::datum::layout as datum;
    use guest_layout::memory::FlatMemory;

    const ARRAY: u32 = 0x0058_0000;
    const RECORDS: u32 = 0x0058_1000;
    const TAGS: u32 = 0x0059_0000;
    const FRUSTUM: u32 = 0x0059_1000;
    const FRUSTUM_TAG: u32 = 0x7777_0001;
    const LAMP: u32 = 0xb123_0003;
    const FPU: Fpu = Fpu {
        mxcsr: 0x1f80,
        x87_control: 0x027f,
    };

    fn floats(m: &mut FlatMemory, at: u32, values: &[f32]) {
        for (i, &v) in values.iter().enumerate() {
            m.set_f32(at + 4 * i as u32, v).unwrap();
        }
    }

    /// One scenario-placed frustum light as the placement constructor
    /// leaves it (`0x000c0560`): flags `LIVE | PLACED`, its target the aim
    /// point ten units down `forward`, not `position + forward`.
    fn placed_lamp(flags: u16) -> FlatMemory {
        let mut m = FlatMemory::new(0x0044_0000, 0x0016_0000);
        for (at, v) in [
            (light::ARRAY_POINTER, ARRAY),
            (ARRAY + datum::MAXIMUM_COUNT, light::MAXIMUM_COUNT as u32),
            (ARRAY + datum::ELEMENT_SIZE, light::RECORD_SIZE as u32),
            (ARRAY + datum::HIGH_WATER, 4),
            (ARRAY + datum::DATA, RECORDS),
            (guest_layout::tags::TAG_ENTRIES_GLOBAL, TAGS),
        ] {
            m.set_u32(at, v).unwrap();
        }
        let entry = TAGS + 16 * u32::from(FRUSTUM_TAG as u16);
        m.set_u32(entry, u32::from_be_bytes(*b"ligh")).unwrap();
        m.set_u32(entry + 4, FRUSTUM_TAG).unwrap();
        m.set_u32(entry + 8, FRUSTUM).unwrap();
        m.set_u16(FRUSTUM + 4, 2).unwrap();
        m.set_u32(FRUSTUM + lp::DEFINITION_GEL, u32::MAX).unwrap();
        m.set_u32(FRUSTUM + lp::DEFINITION_GEL_SHADER, u32::MAX)
            .unwrap();
        floats(&mut m, FRUSTUM + 0x20, &[0.5, 0.75, 0.7, 1.0, 10.0]);

        let at = RECORDS + 3 * light::RECORD_SIZE as u32;
        let field = |offset: usize| at + offset as u32;
        m.set_u16(field(record::SALT), (LAMP >> 16) as u16).unwrap();
        m.set_u16(field(record::FLAGS), flags).unwrap();
        m.set_u32(field(record::DEFINITION), FRUSTUM_TAG).unwrap();
        m.set_u32(at + 8, u32::MAX).unwrap();
        m.set_u32(field(record::DRIVER_OBJECT), u32::MAX).unwrap();
        m.set_u32(field(record::PARENT_OBJECT), u32::MAX).unwrap();
        floats(&mut m, field(record::BOUNDS_CENTRE), &[5.0, 0.0, 0.0, 10.0]);
        floats(&mut m, field(record::POSITION), &[2.0, 0.0, 0.0]);
        floats(&mut m, field(record::TARGET), &[12.0, 0.0, 0.0]);
        floats(&mut m, field(record::FORWARD), &[1.0, 0.0, 0.0]);
        floats(&mut m, field(record::UP), &[0.0, 0.0, 1.0]);
        floats(&mut m, at + 0xc4, &[1.0]);
        floats(
            &mut m,
            field(record::INTENSITY),
            &[0.8, 0.5, 0.3, 0.1, 0.1, 0.2, 0.3],
        );
        floats(&mut m, field(record::VISIBLE_WEIGHT), &[0.6]);
        m
    }

    fn lamp(m: &FlatMemory) -> frame_scene::Light {
        let mut lights = candidates_with_weights(
            m,
            FPU,
            Some(&[LAMP]),
            &[LAMP],
            |_, _, _| Some(true),
            |_| Some(0.6),
        )
        .unwrap();
        assert_eq!(lights.len(), 1);
        lights.pop().unwrap()
    }

    #[test]
    fn a_selected_placed_light_aimed_past_its_forward_has_a_candidate() {
        let m = placed_lamp(light::flags::LIVE | light::flags::PLACED);
        let l = lamp(&m);
        let c = selected_candidate(&m, l.handle, l.definition, l.candidate.as_ref());
        assert_eq!(c.position, [2.0, 0.0, 0.0]);
        assert_eq!(c.definition_kind, 2);
    }

    #[test]
    #[should_panic(
        expected = "selected light 0xb1230003 (definition 0x77770001) has no candidate: TargetMismatch"
    )]
    fn a_selected_light_the_builder_refuses_names_its_handle_definition_and_reason() {
        let m = placed_lamp(light::flags::LIVE);
        let l = lamp(&m);
        assert!(l.candidate.is_none());
        selected_candidate(&m, l.handle, l.definition, l.candidate.as_ref());
    }
}
