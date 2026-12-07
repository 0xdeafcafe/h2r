//! The game's light pass, from the Rust view's flood and its scene items.

use engine::light_constants::Fpu;
use engine::render::light_gather::visible;
use guest_layout::memory::GuestMemory;
use scene_extract::lights::{candidates_with_weights, gather};
use scene_extract::visibility::objects::Clip;

/// The main view's visible lights, in the order retail's gather appends
/// them to `[0x00547f98]` (`gather::main_view`): what the light pass ranks
/// and what the late pass's light flares walk (`one_frame::lights`).
pub(crate) fn visible_handles(mem: &dyn GuestMemory, start: u16, clusters: &[u16], clip: &Clip) -> Vec<u32> {
    if start == u16::MAX && clusters.is_empty() {
        return Vec::new();
    }
    gather::main_view_why(mem, 0, start, clusters, clip).unwrap_or_else(|why| {
        // An unreadable light partition (capacity or world clusters) is a
        // render gap: the view draws no lights, it doesn't stop the game.
        crate::gap::once(format_args!("one_frame: light reference partition unreadable: {why}"));
        Vec::new()
    })
}

pub(crate) fn draw_view(
    mem: &mut dyn GuestMemory,
    start: u16,
    clusters: &[u16],
    placements: &[u16],
    clip: &Clip,
    fpu: Fpu,
) {
    let handles = visible_handles(mem, start, clusters, clip);
    // The views the light pass ran for (`native_lights_walk_views`): a
    // frame whose views gathered no light reads views above zero and
    // examined zero, one whose light pass never ran reads both zero.
    timeline::native::Stage::Lights.count(timeline::native::Metric::WalkViews, 1);
    // The lights the flood gathered for the view, before the ranking
    // (`native_lights_walk_examined`).
    timeline::native::Stage::Lights.count(timeline::native::Metric::WalkExamined, handles.len() as u64);
    let list = match visible::from_handles(mem, &handles, fpu) {
        Ok(list) => list,
        Err(why) => {
            crate::gap::once(format_args!("one_frame: light ranking refused: {why:?}"));
            return;
        }
    };
    if let Err(why) = list.writes.apply(mem) {
        crate::gap::once(format_args!("one_frame: light ranking history write: {why:?}"));
        return;
    }
    let threshold = mem
        .f32(0x0045_dc58)
        .expect("one_frame: light draw threshold");
    let rows: Vec<_> = list
        .ranked()
        .iter()
        .filter(|r| f32::from_bits(r.weight) > threshold)
        .collect();
    let selected: Vec<_> = rows.iter().map(|r| r.light).collect();
    // Gathered but not drawn: not a candidate, or ranked or faded out
    // (`native_lights_walk_suppressed`).
    timeline::native::Stage::Lights.count(
        timeline::native::Metric::WalkSuppressed,
        handles.len().saturating_sub(selected.len()) as u64,
    );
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
            let variants = c
                .constants
                .as_ref()
                .expect("one_frame: selected light constants");
            let kind = c.volume.as_ref().map_or(0, frame_scene::LightVolume::kind);
            // The shadowed set when the loop's shadow byte is set; the
            // draw goes back to the unshadowed one when the light's caster
            // list is empty (`0x0003119b`).
            item.flags = if shadow_byte(&*mem, item.handle, item.definition_flags, kind) {
                if variants.projection.is_none() {
                    // A gap: the light draws unshadowed.
                    crate::gap::once(format_args!("one_frame: light {:#x} shadow projection", item.handle));
                    variants.unshadowed.flags
                } else {
                    variants.shadowed.flags
                }
            } else {
                variants.unshadowed.flags
            };
        }
    }
    let (items, host_items) = crate::scene_step::frame_lights(mem, items, &selected);
    // Vibey's own lights beyond the guest's are the game view's whatever the
    // lighting is; the frame graph draws their stages in Vibey alone.
    let beyond = crate::scene_step::beyond_guest();
    let casts = crate::scene_step::guest_casts();
    // The view's glowing objects' lights (`glow`), drawn in frames whose
    // Lighting emits glow alone.
    let glow = crate::scene_step::glow_lights(&*mem);
    if items.is_empty() && host_items.is_empty() && beyond.is_empty() && glow.is_empty() {
        return;
    }
    let host = super::HOST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .expect("one_frame: light host");
    host.draw_view_lights(mem, &items, &host_items, &beyond, &glow, &casts, clusters, placements, fpu);
}

/// The dynamic-shadow switch the light loop reads (`0x00031e0a`).
const DYNAMIC_SHADOWS: u32 = 0x004b_a020;
/// The light record's shadow strength (`L+0xf8`).
const SHADOW_STRENGTH: u32 = 0xf8;
/// The word the strength is compared with (`0x00031e1c`; zero on the disc).
const SHADOW_THRESHOLD: u32 = 0x0045_dbd8;

/// The shadow byte the light loop hands the passes (`0x00031e02`..
/// `0x00031e37`; docs/engine/native-render/lighting/native-light-gather.md, step 8): set when
/// the definition's bit 3 is clear, the dynamic-shadow byte is set, the
/// record's strength is above the threshold word and the posed volume's
/// kind is not 0 (a sphere). The passes keep it only while the light's
/// caster list draws layer 10 (`0x0003119b`), which the draw decides
/// (`native_lights_glue`'s shadowed light). Reads the switch, the record
/// and the threshold only as far as retail's tests go.
fn shadow_byte(m: &dyn GuestMemory, handle: u32, definition_flags: u32, kind: u16) -> bool {
    if definition_flags & 8 != 0 || kind == 0 {
        return false;
    }
    let switch = m
        .u8(DYNAMIC_SHADOWS)
        .expect("one_frame: dynamic shadows flag");
    if switch == 0 {
        return false;
    }
    let table = m
        .u32(engine::render::light::ARRAY_POINTER)
        .expect("one_frame: light table");
    let record = guest_layout::datum::DatumArray::at(table)
        .try_get(m, guest_layout::handle::DatumHandle(handle))
        .expect("one_frame: shadow light datum")
        .expect("one_frame: missing shadow light");
    let strength = m
        .f32(record + SHADOW_STRENGTH)
        .expect("one_frame: dynamic shadow strength");
    let threshold = m
        .f32(SHADOW_THRESHOLD)
        .expect("one_frame: dynamic shadow threshold");
    casts(definition_flags, switch, strength, threshold, kind)
}

/// `0x00031e02`'s tests as values. `comiss` then `jbe`: a NaN strength
/// casts no shadow.
fn casts(definition_flags: u32, switch: u8, strength: f32, threshold: f32, kind: u16) -> bool {
    definition_flags & 8 == 0 && switch != 0 && strength > threshold && kind != 0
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
    fn the_shadow_byte_takes_the_loops_four_tests() {
        assert!(casts(0, 1, 0.5, 0.0, 2));
        assert!(!casts(8, 1, 0.5, 0.0, 2), "definition bit 3: no shadow");
        assert!(!casts(0, 0, 0.5, 0.0, 2), "dynamic shadows off");
        assert!(!casts(0, 1, 0.0, 0.0, 2), "a strength at the threshold");
        assert!(!casts(0, 1, f32::NAN, 0.0, 2), "a NaN strength");
        assert!(!casts(0, 1, 0.5, 0.0, 0), "a sphere");
    }

    /// Old Mombasa's case: a placed frustum lamp casts once dynamic
    /// shadows are on and its record has a strength above the threshold.
    #[test]
    fn a_placed_frustum_lamp_casts_with_dynamic_shadows_and_a_strength() {
        let mut m = placed_lamp(light::flags::LIVE | light::flags::PLACED);
        let at = RECORDS + 3 * light::RECORD_SIZE as u32;
        assert!(!shadow_byte(&m, LAMP, 0, 2), "dynamic shadows off");
        m.set_u8(DYNAMIC_SHADOWS, 1).unwrap();
        assert!(!shadow_byte(&m, LAMP, 0, 2), "no strength");
        m.set_f32(at + SHADOW_STRENGTH, 0.5).unwrap();
        assert!(shadow_byte(&m, LAMP, 0, 2));
        assert!(!shadow_byte(&m, LAMP, 8, 2), "definition bit 3");
        assert!(!shadow_byte(&m, LAMP, 0, 0), "a sphere");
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
