//! The readers over invented tags (no game data).

use super::*;

fn put(d: &mut [u8], at: usize, v: u32) {
    d[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn word(code: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*code)
}

/// A reference field naming `id` of group `code`.
fn put_ref(d: &mut [u8], at: usize, code: &[u8; 4], id: u32) {
    put(d, at, word(code));
    put(d, at + 12, id);
}

/// A root of `group` with every slot of its shape null.
fn root(group: Group) -> Vec<u8> {
    let mut d = vec![0u8; group.root_len()];
    for s in group.shape().refs {
        put_ref(&mut d, s.at, s.target, NULL_ID);
    }
    d
}

fn no_blocks() -> Box<Resolve<'static>> {
    Box::new(|_, _| None)
}

#[test]
fn every_group_has_one_code_and_one_type_word_per_origin() {
    for g in Group::ALL {
        assert_eq!(Group::from_code(&g.code()), Some(g));
        assert_eq!(g.name().as_bytes(), &g.code());
        assert_eq!(Group::from_type_word(Origin::Ce, g.ce_type()), Some(g));
        if let Some(t) = g.xbox_type() {
            assert_eq!(Group::from_type_word(Origin::Xbox, t), Some(g));
        }
    }
    assert_eq!(Group::from_code(b"shad"), None);
    assert_eq!(Group::from_code(b"shdr"), None);
    assert!(Group::is_shader_code(b"shdr"));
}

#[test]
fn the_type_numbering_differs_after_scex() {
    // Xbox: 3 to 10 with no scex. Custom Edition: scex is 7, the rest one up.
    assert_eq!(Group::ChicagoExtended.xbox_type(), None);
    assert_eq!(Group::from_type_word(Origin::Xbox, 7), Some(Group::Water));
    assert_eq!(
        Group::from_type_word(Origin::Ce, 7),
        Some(Group::ChicagoExtended)
    );
    assert_eq!(Group::from_type_word(Origin::Ce, 8), Some(Group::Water));
    assert_eq!(Group::from_type_word(Origin::Ce, 11), Some(Group::Plasma));
    assert_eq!(Group::from_type_word(Origin::Xbox, 11), None);
    for g in [Group::Environment, Group::Model, Group::Generic, Group::Chicago] {
        assert_eq!(g.xbox_type(), Some(g.ce_type()), "{g}");
    }
}

#[test]
fn a_shape_lies_inside_its_root_and_its_elements() {
    fn block(group: Group, parent: usize, b: &BlockShape) {
        assert!(b.at + BLOCK_LEN <= parent, "{group} block +{:#x}", b.at);
        for s in b.refs {
            assert!(s.at + REF_LEN <= b.stride, "{group} {} in {}", s.role, b.role);
        }
        for c in b.blocks {
            block(group, b.stride, c);
        }
    }
    for g in Group::ALL {
        let shape = g.shape();
        for s in shape.refs {
            assert!(s.at >= HEADER_LEN && s.at + REF_LEN <= g.root_len(), "{g} {}", s.role);
            assert!(matches!(s.target, b"bitm" | b"lens" | b"shdr"));
        }
        for b in shape.blocks {
            block(g, g.root_len(), b);
        }
        // No two fields overlap.
        let mut spans: Vec<(usize, usize)> = shape
            .refs
            .iter()
            .map(|s| (s.at, REF_LEN))
            .chain(shape.blocks.iter().map(|b| (b.at, BLOCK_LEN)))
            .collect();
        spans.sort();
        for w in spans.windows(2) {
            assert!(w[0].0 + w[0].1 <= w[1].0, "{g} fields overlap at {:#x}", w[1].0);
        }
    }
}

#[test]
fn an_environment_reads_its_maps_and_scales() {
    let mut d = root(Group::Environment);
    put_ref(&mut d, environment::BASE, b"bitm", 5);
    put_ref(&mut d, environment::MICRO, b"bitm", 7);
    put(&mut d, environment::MICRO - 4, 60f32.to_bits());
    put(&mut d, environment::FLAGS, 1);
    put(&mut d, environment::PERPENDICULAR_BRIGHTNESS, 0.5f32.to_bits());
    let e = environment::Environment::read(&d).unwrap();
    assert!(e.alpha_tested());
    assert_eq!(e.micro, (Some(Ref { group: *b"bitm", id: 7 }), 60.0));
    assert_eq!(e.perpendicular_brightness, 0.5);
    let m = maps(Group::Environment, &d, &*no_blocks()).unwrap();
    assert_eq!(m.base.map(|r| r.id), Some(5));
    assert_eq!(m.detail.map(|r| r.id), Some(7), "micro detail stands in for a null primary");
    assert_eq!(m.bump, None);
}

#[test]
fn a_model_reads_its_flag_and_detail_scale() {
    let mut d = root(Group::Model);
    put_ref(&mut d, model::BASE, b"bitm", 1);
    put_ref(&mut d, model::DETAIL, b"bitm", 2);
    put(&mut d, model::DETAIL_SCALE, 16f32.to_bits());
    put(&mut d, model::DETAIL_V_SCALE, 1f32.to_bits());
    let m = model::Model::read(&d).unwrap();
    assert_eq!(m.detail_scale, [16.0, 1.0]);
    assert!(!m.xbox_channel_order());
    d[model::FLAGS] = 1 << 6;
    assert!(model::Model::read(&d).unwrap().xbox_channel_order());
}

#[test]
fn a_chicago_reads_its_first_map_through_the_block() {
    let mut d = root(Group::Chicago);
    put(&mut d, chicago::MAPS, 2);
    put(&mut d, chicago::MAPS + 4, 0x1000);
    let mut e = vec![0u8; 2 * chicago::MAP_STRIDE];
    for (i, id) in [3u32, 4].into_iter().enumerate() {
        let at = i * chicago::MAP_STRIDE;
        put_ref(&mut e, at + chicago::MAP_BITMAP, b"bitm", id);
        put(&mut e, at + chicago::MAP_U_SCALE, (i as f32 + 1.0).to_bits());
        e[at + chicago::MAP_COLOR_FUNCTION] = 2;
    }
    let resolve = |b: BlockField, stride: usize| {
        (b.address == 0x1000 && stride == chicago::MAP_STRIDE).then_some(&e[..])
    };
    let c = chicago::Chicago::read(Group::Chicago, &d).unwrap();
    let list = c.maps_list(&resolve).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[1].u_scale, 2.0);
    assert_eq!(list[0].color_function, 2);
    assert_eq!(c.maps(&resolve).unwrap().base.map(|r| r.id), Some(3));
    // A block the map does not hold is a named error, not an empty list.
    let err = c.maps_list(&|_, _| None).unwrap_err();
    assert!(err.to_string().contains("not in the map"), "{err}");
}

#[test]
fn a_chicago_extended_has_a_second_maps_block_and_a_longer_root() {
    assert_eq!(Group::ChicagoExtended.root_len(), Group::Chicago.root_len() + 12);
    let mut d = root(Group::ChicagoExtended);
    put(&mut d, chicago::MAPS_TWO_STAGE, 1);
    put(&mut d, chicago::MAPS_TWO_STAGE + 4, 0x2000);
    let mut e = vec![0u8; chicago::MAP_STRIDE];
    put_ref(&mut e, chicago::MAP_BITMAP, b"bitm", 9);
    let resolve = |b: BlockField, _| (b.address == 0x2000).then_some(&e[..]);
    let c = chicago::Chicago::read(Group::ChicagoExtended, &d).unwrap();
    assert_eq!(c.maps(&resolve).unwrap().base.map(|r| r.id), Some(9));
    assert_eq!(c.extra_flags(), None);
}

#[test]
fn a_generic_reads_maps_stages_and_extra_layers() {
    let mut d = root(Group::Generic);
    for (at, n, a) in [(generic::LAYERS, 1, 0x100), (generic::MAPS, 1, 0x200), (generic::STAGES, 2, 0x300)] {
        put(&mut d, at, n);
        put(&mut d, at + 4, a);
    }
    let mut layer = vec![0u8; generic::LAYER_STRIDE];
    put_ref(&mut layer, 0, b"sotr", 11);
    let mut map = vec![0u8; generic::MAP_STRIDE];
    put_ref(&mut map, generic::MAP_BITMAP, b"bitm", 6);
    put(&mut map, generic::MAP_SCALE, 2f32.to_bits());
    put(&mut map, generic::MAP_SCALE + 4, 3f32.to_bits());
    let mut stages = vec![0u8; 2 * generic::STAGE_STRIDE];
    put(&mut stages, generic::STAGE_SUM_OUT + generic::STAGE_STRIDE, 1);
    put(&mut stages, generic::STAGE_INPUTS + generic::STAGE_STRIDE, 21 | 8 << 16);
    let resolve = |b: BlockField, _| match b.address {
        0x100 => Some(&layer[..]),
        0x200 => Some(&map[..]),
        0x300 => Some(&stages[..]),
        _ => None,
    };
    let g = generic::Generic::read(&d).unwrap();
    assert_eq!(g.layers(&resolve).unwrap()[0].id, 11);
    assert_eq!(g.maps_list(&resolve).unwrap()[0].scale, [2.0, 3.0]);
    let s = g.stages(&resolve).unwrap();
    assert_eq!((s.len(), s[1].sum_output, s[1].inputs[0]), (2, 1, (21, 8)));
    check(Group::Generic, &d, &resolve).unwrap();
}

/// A ripples block's elements read their contribution, angle, velocity and
/// repeats; at most four are read; a ripple's vector gives them back.
#[test]
fn water_ripples_read_and_travel_in_a_vector() {
    let element = |c: f32, a: f32, v: f32, r: u16| {
        let mut e = vec![0u8; water::RIPPLE_STRIDE];
        e[0x04..][..4].copy_from_slice(&c.to_le_bytes());
        e[0x28..][..4].copy_from_slice(&a.to_le_bytes());
        e[0x2c..][..4].copy_from_slice(&v.to_le_bytes());
        e[0x30..][..4].copy_from_slice(&a.to_le_bytes());
        e[0x34..][..4].copy_from_slice(&c.to_le_bytes());
        e[0x38..][..2].copy_from_slice(&r.to_le_bytes());
        e
    };
    let bytes: Vec<u8> = (0..5).flat_map(|k| element(0.1 * (k + 1) as f32, k as f32, 0.01, 2 + k as u16)).collect();
    let all = water::Ripple::read_all(&bytes);
    assert_eq!(all.len(), water::MAX_RIPPLES);
    assert_eq!(all[1], water::Ripple { contribution: 0.2, angle: 1.0, velocity: 0.01, offset: [1.0, 0.2], repeats: 3 });
    for n in 1..=all.len() {
        let mut vectors = Vec::new();
        water::Ripple::append_layers(&all[..n], &mut vectors);
        assert_eq!(water::Ripple::layers(n, &vectors), all[..n]);
    }
    assert!(water::Ripple::read_all(&bytes[..water::RIPPLE_STRIDE - 1]).is_empty());
}

/// Battle Creek's `beaver water` has flags 3 and b30's `water` flags 1
/// (both read off the disc): only bit 1 multiplies the scene behind by the
/// base map's colour.
#[test]
fn water_flag_bit_1_modulates_the_background() {
    let mut d = root(Group::Water);
    assert!(!water::modulates_background(&d));
    d[water::FLAGS] = 1;
    assert!(!water::modulates_background(&d));
    d[water::FLAGS] = 3;
    assert!(water::modulates_background(&d));
    assert!(!water::modulates_background(&d[..water::FLAGS]));
}

#[test]
fn water_glass_meter_and_plasma_read_their_maps() {
    let mut d = root(Group::Water);
    put_ref(&mut d, water::BASE, b"bitm", 1);
    put_ref(&mut d, water::RIPPLE_MAP, b"bitm", 2);
    put(&mut d, water::RIPPLE_SCALE, 40f32.to_bits());
    let w = water::Water::read(&d).unwrap();
    assert_eq!((w.base.map(|r| r.id), w.ripple_map.map(|r| r.id), w.ripple_scale), (Some(1), Some(2), 40.0));
    assert_eq!(w.ripples, 0);

    // The reflection (a cube) comes before the diffuse map in the root;
    // only the diffuse map is the glass's picture.
    let mut d = root(Group::Glass);
    put_ref(&mut d, glass::REFLECTION, b"bitm", 6);
    put_ref(&mut d, glass::DIFFUSE, b"bitm", 3);
    let g = glass::Glass::read(&d).unwrap();
    assert_eq!(g.maps().base.map(|r| r.id), Some(3));
    assert_eq!((g.reflection().map(|r| r.id), g.diffuse().map(|r| r.id)), (Some(6), Some(3)));
    let mut d = root(Group::Glass);
    put_ref(&mut d, glass::REFLECTION, b"bitm", 6);
    assert_eq!(glass::Glass::read(&d).unwrap().maps().base, None);

    let mut d = root(Group::Meter);
    put_ref(&mut d, meter::MAP, b"bitm", 4);
    assert_eq!(meter::Meter::read(&d).unwrap().maps().base.map(|r| r.id), Some(4));

    let mut d = root(Group::Plasma);
    put_ref(&mut d, plasma::SECOND_MAP, b"bitm", 5);
    let p = plasma::Plasma::read(&d).unwrap();
    assert_eq!((p.map, p.second_map.map(|r| r.id)), (None, Some(5)));
}

#[test]
fn a_plasma_reads_the_numbers_the_draw_routine_reads() {
    let mut d = root(Group::Plasma);
    d[plasma::INTENSITY_SOURCE..plasma::INTENSITY_SOURCE + 2].copy_from_slice(&1u16.to_le_bytes());
    put(&mut d, plasma::INTENSITY_EXPONENT, 2f32.to_bits());
    d[plasma::OFFSET_SOURCE..plasma::OFFSET_SOURCE + 2].copy_from_slice(&3u16.to_le_bytes());
    put(&mut d, plasma::OFFSET_SCALE, 0.05f32.to_bits());
    put(&mut d, plasma::OFFSET_EXPONENT, 5f32.to_bits());
    for (k, v) in [1.0f32, 0.1, 0.2, 0.3].into_iter().enumerate() {
        put(&mut d, plasma::COLOUR_A + 4 * k, v.to_bits());
        put(&mut d, plasma::COLOUR_B + 4 * k, (v + 0.5).to_bits());
    }
    d[plasma::TINT_SOURCE..plasma::TINT_SOURCE + 2].copy_from_slice(&4u16.to_le_bytes());
    put(&mut d, plasma::FIRST_PERIOD, 2.1f32.to_bits());
    put(&mut d, plasma::FIRST_VELOCITY + 8, (-0.3f32).to_bits());
    put(&mut d, plasma::FIRST_SCALE, 2f32.to_bits());
    put(&mut d, plasma::SECOND_PERIOD, 3f32.to_bits());
    put(&mut d, plasma::SECOND_VELOCITY + 4, 2f32.to_bits());
    put(&mut d, plasma::SECOND_SCALE, 6f32.to_bits());
    let p = plasma::Plasma::read(&d).unwrap().params;
    assert_eq!((p.intensity_source, p.intensity_exponent), (1, 2.0));
    assert_eq!((p.offset_source, p.offset_scale, p.offset_exponent), (3, 0.05, 5.0));
    assert_eq!((p.colour_a, p.colour_b), ([1.0, 0.1, 0.2, 0.3], [1.5, 0.6, 0.7, 0.8]));
    assert_eq!(p.tint_source, 4);
    assert_eq!(p.noise[0], plasma::Noise { period: 2.1, velocity: [0.0, 0.0, -0.3], scale: 2.0 });
    assert_eq!(p.noise[1], plasma::Noise { period: 3.0, velocity: [0.0, 2.0, 0.0], scale: 6.0 });
}

#[test]
fn a_tag_the_layout_cannot_read_is_a_named_error() {
    for g in Group::ALL {
        let d = root(g);
        let err = check(g, &d[..d.len() - 1], &*no_blocks()).unwrap_err();
        assert!(matches!(err, Error::TooShort { group, .. } if group == g), "{g}: {err}");
        assert!(err.to_string().contains(g.name()), "{err}");
    }
    // A reference naming another group.
    let mut d = root(Group::Model);
    put_ref(&mut d, model::BASE, b"snd!", 3);
    let err = model::Model::read(&d).unwrap_err();
    assert_eq!(
        err.to_string(),
        "soso shader: the reference at +0xa4 names a `snd!`, not a `bitm`"
    );
    // A block whose elements are not where it says.
    let mut d = root(Group::Generic);
    put(&mut d, generic::MAPS, 3);
    put(&mut d, generic::MAPS + 4, 0x40);
    let err = check(Group::Generic, &d, &|_, _| Some(&[0u8; 8][..])).unwrap_err();
    assert!(err.to_string().contains("count times stride"), "{err}");
}

#[test]
fn a_shader_reference_may_name_any_of_the_nine_groups() {
    let mut d = root(Group::Generic);
    put(&mut d, generic::LAYERS, 1);
    put(&mut d, generic::LAYERS + 4, 0x10);
    let mut e = vec![0u8; generic::LAYER_STRIDE];
    put_ref(&mut e, 0, b"schi", 2);
    check(Group::Generic, &d, &|_, _| Some(&e[..])).unwrap();
    put_ref(&mut e, 0, b"bitm", 2);
    assert!(check(Group::Generic, &d, &|_, _| Some(&e[..])).is_err());
}
