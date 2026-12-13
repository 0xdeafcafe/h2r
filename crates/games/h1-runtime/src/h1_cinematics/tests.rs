use super::*;
use guest_layout::testing::FakeGuest;

fn globals(m: &mut FakeGuest) -> u32 {
    let (sc, defs, pool, data, clock) = (0x10000, 0x20000, 0x30000, 0x40000, 0x50000);
    let n = Field::ALL.len() as u32;
    let cells = data + 8 * hs_pool::EXTERNALS + 4;
    m.map(points::SCENARIO.base, 4)
        .put_u32(points::SCENARIO.base, sc)
        .map(sc, 0x200)
        .put_u32(sc + 0x1c0, n + 5)
        .put_u32(sc + 0x1c4, defs)
        .map(defs, (n + 5) * 40)
        .map(hs_pool::GLOBALS, 4)
        .put_u32(hs_pool::GLOBALS, pool)
        .map(pool, layout::HEADER_SIZE)
        .put_u32(pool + layout::HIGH_WATER, hs_pool::EXTERNALS + n + 5)
        .put_u32(pool + layout::DATA, data)
        .map(cells, (n + 5) * 8)
        .map(points::GAME_TIME.base, 4)
        .put_u32(points::GAME_TIME.base, clock)
        .map(clock, 16);
    m.write(defs, Field::Active.name().as_bytes()).unwrap();
    m.write(defs + n * 40, MARKER.as_bytes()).unwrap();
    for (i, marker) in [
        h1_tags::ai_slots::HOOK_STATE,
        h1_tags::ai_slots::timers::PHASED_GLOBAL,
        h1_tags::ai_slots::TELEPORT_STATE,
        h1_tags::ai_slots::PERCEPTION_STATE,
    ].iter().enumerate() {
        m.write(defs + (n + 1 + i as u32) * 40, marker.as_bytes()).unwrap();
    }
    cells
}

#[test]
fn lifepod_blur_follows_the_checkpointed_campaign_clock() {
    let mut m = FakeGuest::new();
    let cells = globals(&mut m);
    for (f, word) in [
        (Field::Active, 1),
        (Field::Passes, 1),
        (Field::Kernel, 1),
        (Field::RadiusFrom, 3f32.to_bits()),
        (Field::RadiusTo, 0),
        (Field::BlurSeconds, 7f32.to_bits()),
        (Field::BlurTick, 411),
    ] {
        m.put_u32(cells + 8 * f as u32, word);
    }
    for (tick, radius) in [
        (411, Some(3.)),
        (516, Some(1.5)),
        (621, None),
        (412, Some(3. * (1. - 1. / 210.))),
    ] {
        m.put_u32(0x50008, tick);
        assert_eq!(Frame::read(&m).map(|f| f.radius), radius);
    }
    m.put_u32(cells, 0xffff_ff00);
    assert_eq!(Frame::read(&m), None);
}

#[test]
fn cinematic_filter_and_video_read_their_own_parameters() {
    let mut m = FakeGuest::new();
    let cells = globals(&mut m);
    for (f, word) in [
        (Field::Active, 1),
        (Field::DesatTo, 1f32.to_bits()),
        (Field::LightFrom, 1f32.to_bits()),
        (Field::FilterSeconds, 2f32.to_bits()),
        (Field::FilterFlag, 1),
        (Field::Red, 0.5f32.to_bits()),
        (Field::Blue, 1f32.to_bits()),
    ] {
        m.put_u32(cells + 8 * f as u32, word);
    }
    m.put_u32(0x50008, 30);
    let f = Frame::read(&m).unwrap();
    assert_eq!(
        (f.light, f.desat, f.tint, f.filtered),
        (0.5, 0.5, [0.5, 0., 1.], true)
    );
    m.put_u32(cells + 8 * Field::Red as u32, 0)
        .put_u32(cells + 8 * Field::Blue as u32, 0);
    assert_eq!(Frame::read(&m).unwrap().tint, [0., 1., 0.]);
    m.put_u32(cells + 8 * Field::Video as u32, 1)
        .put_u32(cells + 8 * Field::VideoMode as u32, 2)
        .put_u32(cells + 8 * Field::Noise as u32, 0.75f32.to_bits());
    let f = Frame::read(&m).unwrap();
    assert_eq!((f.video, f.gain, f.noise), (true, 4., 0.75));
}

#[test]
fn light_reset_preserves_live_records_their_owners_and_registered_lights() {
    let mut m = FakeGuest::new();
    let (pool, bits, rows) = (0x10000, 0x20000, 0x30000);
    m.map(OBJECT_RENDER_STATES, 4)
        .put_u32(OBJECT_RENDER_STATES, pool)
        .map(pool, layout::HEADER_SIZE)
        .put_u32(pool + layout::ELEMENT_SIZE, 0x100)
        .put_u32(pool + layout::DATA, rows)
        .put_u32(pool + layout::BITMAP, bits)
        .put_u32(pool + layout::HIGH_WATER, 3)
        .map(bits, 4)
        .put_u32(bits, 5)
        .map(rows, 0x300);
    m.write(rows, &[0x55; 0x300]).unwrap();
    let mut expected = m.bytes(rows, 0x300).unwrap();
    for i in [0, 0x200] {
        expected[i + 2] = 0;
        expected[i + 8..i + 12].fill(0xff);
    }
    reset_light_caches(&mut m).unwrap();
    assert_eq!(m.bytes(rows, 0x300).unwrap(), expected);
    assert_eq!(m.u32(bits), Ok(5));
}

#[test]
fn video_noise_uses_the_two_retail_draws_for_each_frame() {
    use render_bridge::game_random::{RANDOM_A, RANDOM_C};
    let mut seed = 0u32;
    for tick in 0..200 {
        let pair = std::array::from_fn(|_| {
            seed = seed.wrapping_mul(RANDOM_A).wrapping_add(RANDOM_C);
            (seed >> 16) as f32 / 65535.
        });
        assert_eq!(video_offset(tick), pair);
    }
}

fn reflection_shader(original: usize) -> tags::shader::ShaderPostprocess {
    use h1_contract::shader::MODEL_REFLECTION_SIGNATURE;
    let mut colors = vec![0x1111_1111; original];
    colors.extend([0x80100821, 0x00407235, 0x40000000, 0x90000000]);
    colors.push(MODEL_REFLECTION_SIGNATURE);
    tags::shader::ShaderPostprocess {
        template: map::TagId::NULL,
        bitmaps: Vec::new(),
        colors,
        vectors: vec![[0.; 4]; 12],
        lods: Vec::new(),
        layers: Vec::new(),
        passes: Vec::new(),
        implementations: Vec::new(),
        properties: Vec::new(),
        property_refs: Vec::new(),
        property_ranges: Vec::new(),
        animations: Vec::new(),
        opaque_blocks: Default::default(),
        tail: [0; 8],
    }
}

#[test]
fn the_reflection_tint_reads_while_the_script_holds_it() {
    let mut m = FakeGuest::new();
    let cells = globals(&mut m);
    assert_eq!(reflection_tint(&m), None);
    assert!(!reflection_active(&m));
    for (f, v) in [
        (Field::Reflect0, 1f32),
        (Field::Reflect1, 0.5),
        (Field::Reflect2, 0.),
        (Field::Reflect3, 0.25),
    ] {
        m.put_u32(cells + 8 * f as u32, v.to_bits());
    }
    assert_eq!(reflection_tint(&m), Some([1., 0.5, 0., 0.25]));
    assert!(reflection_active(&m));
}

#[test]
fn model_reflection_tint_changes_both_endpoints_and_leaves_the_saved_ramp() {
    // The eight-colour layout (ramp at colour 4) carries the ramp in vectors too.
    let mut sp = reflection_shader(8);
    let saved = sp.colors[8..12].to_vec();
    assert!(is_model_reflection(&sp));
    assert!(tint_model_reflection(&mut sp, [1., 0.5, 0., 0.25]));
    assert_eq!(sp.colors[4], 0xff8000);
    assert_eq!(sp.colors[5], 0xff8000);
    assert_eq!(sp.colors[6] >> 24, 64);
    assert_eq!(sp.colors[7] >> 24, 64);
    assert_eq!(sp.vectors[6], [1., 0.5, 0., 0.]);
    assert_eq!(sp.vectors[9], [0., 0., 0., 0.25]);
    assert_eq!(sp.colors[8..12], saved[..], "the authored ramp stays in the saved copy");
}

#[test]
fn a_seven_colour_reflection_changes_colours_only_and_other_shaders_are_left() {
    let mut sp = reflection_shader(7);
    assert!(tint_model_reflection(&mut sp, [0., 1., 0., 1.]));
    assert_eq!(sp.colors[1], 0x00ff00);
    assert_eq!(sp.colors[3] >> 24, 255);
    assert!(sp.vectors.iter().all(|v| *v == [0.; 4]));
    let mut plain = reflection_shader(8);
    plain.colors.pop();
    let before = plain.clone();
    assert!(!is_model_reflection(&plain));
    assert!(!tint_model_reflection(&mut plain, [1.; 4]));
    assert_eq!(plain, before);
}

#[test]
fn opening_checkpoint_inherits_a_full_frame_only_on_converted_campaigns() {
    use crate::health::CACHE_MAP_NAME;
    use engine::game_seam::clock::{BLOCK, RISING};
    use runtime::guest::Permissions;

    let mut m = runtime::Guest::new();
    let block = 0x10000;
    for address in [CACHE_MAP_NAME, BLOCK, block] {
        m.map_zeroed(address & !0xfff, 0x1000, Permissions::RW).unwrap();
    }
    m.set_u32(BLOCK, block).unwrap();
    for (name, active, skipping, initial, expected) in [
        ("c20", 0, 0, 1.0f32, 0.0f32),
        ("d40", 0, 0, 1.0, 0.0),
        ("01b_spacestation", 0, 0, 1.0, 1.0),
        ("bloodgulch", 0, 0, 1.0, 1.0),
        ("c20", 1, 0, 1.0, 1.0),
        ("c20", 0, 1, 1.0, 1.0),
        ("c20", 0, 0, 0.5, 0.5),
    ] {
        m.write_bytes(CACHE_MAP_NAME, &[0; 32], 1).unwrap();
        m.write_bytes(CACHE_MAP_NAME, name.as_bytes(), 1).unwrap();
        m.set_u32(block, initial.to_bits()).unwrap();
        m.set_u8(block + RISING, 1).unwrap();
        m.set_u8(block + 5, active).unwrap();
        m.set_u8(block + 6, skipping).unwrap();
        m.set_u8(block + 7, 0x55).unwrap();
        prepare_letterbox(&mut m).unwrap();
        assert_eq!(m.u32(block).unwrap(), expected.to_bits(), "{name}");
        assert_eq!(m.u8(block + RISING).unwrap(), u8::from(expected != 0.0));
        assert_eq!(m.u8(block + 5).unwrap(), active);
        assert_eq!(m.u8(block + 6).unwrap(), skipping);
        assert_eq!(m.u8(block + 7).unwrap(), 0x55);
    }
}
