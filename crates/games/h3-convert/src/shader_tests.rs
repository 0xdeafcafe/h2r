//! The family switch, the chart keys and the stored material: invented
//! picks and values, plus a disc check of the first-person material constants.

use super::*;
use h3_tags::shader::Layer;

fn picks(over: &[(&str, &str)]) -> Picks {
    let base = [
        ("albedo", "default"),
        ("bump_mapping", "standard"),
        ("alpha_test", "none"),
        ("specular_mask", "specular_mask_from_diffuse"),
        ("material_model", "two_lobe_phong"),
        ("environment_mapping", "dynamic"),
        ("self_illumination", "off"),
        ("blend_mode", "opaque"),
        ("parallax", "off"),
        ("misc", "first_person_never"),
    ];
    base.iter()
        .map(|&(c, o)| {
            let o = over.iter().find(|(k, _)| *k == c).map_or(o, |(_, v)| v);
            (c.to_owned(), o.to_owned())
        })
        .collect()
}

#[test]
fn the_standard_family_covers_the_commonest_level_set_and_names_what_it_refuses() {
    // materials.md: the commonest set (27 level materials).
    assert_eq!(family(&picks(&[])), Ok(Family::Standard));
    // Its specular, cube map and misc picks do not decide the family.
    assert_eq!(
        family(&picks(&[("material_model", "diffuse_only"), ("environment_mapping", "none"), ("bump_mapping", "off")])),
        Ok(Family::Standard)
    );
    // Detail bump and parallax are drawn whole: nothing named.
    assert!(approximations(&picks(&[])).is_empty());
    for (c, o) in [("bump_mapping", "detail"), ("parallax", "simple"), ("parallax", "interpolated")] {
        assert_eq!(family(&picks(&[(c, o)])), Ok(Family::Standard), "{c}={o}");
        assert!(approximations(&picks(&[(c, o)])).is_empty(), "{c}={o}");
    }
    // The change colours are the object's, read at its draw: drawn whole.
    for (c, o) in [("albedo", "two_change_color"), ("albedo", "four_change_color"), ("self_illumination", "self_illum_times_diffuse")] {
        assert_eq!(family(&picks(&[(c, o)])), Ok(Family::Standard), "{c}={o}");
        assert!(approximations(&picks(&[(c, o)])).is_empty(), "{c}={o}");
    }
    for (c, o) in [
        ("self_illumination", "multilayer_additive"),
        ("parallax", "simple_detail"),
    ] {
        assert_eq!(family(&picks(&[(c, o)])), Err(format!("{c}={o}")));
    }
    // A missing category is refused by name, never taken as covered.
    let mut short = picks(&[]);
    short.retain(|(c, _)| c != "parallax");
    assert_eq!(family(&short), Err("parallax=".into()));
}

#[test]
fn a_chart_key_names_its_page_and_splits_back() {
    let k = chart_key("halo3\\", "Levels\\Multi\\Guardian\\Shaders\\Wall", Chart::Page(0));
    assert_eq!(k.group, h3_tags::shader::GROUP);
    assert_eq!(k.path, "halo3\\levels\\multi\\guardian\\shaders\\wall@page0");
    assert_eq!(Chart::split(&k.path), Some(("halo3\\levels\\multi\\guardian\\shaders\\wall", Chart::Page(0))));
    assert_eq!(Chart::split("a\\b@vertex"), Some(("a\\b", Chart::Vertex)));
    assert_eq!(Chart::split("a\\b@none"), Some(("a\\b", Chart::None)));
    assert_eq!(chart_key("", "a", Chart::Vertex).path, "a@vertex");
    assert_eq!(Chart::split("a\\b@page12"), Some(("a\\b", Chart::Page(12))));
    assert_eq!(Chart::split("a\\b"), None);
    assert_eq!(Chart::split("a\\b@pagex"), None);
}

#[test]
fn two_lobe_phong_keeps_charted_highlights_independent_of_environment_mapping() {
    let mut params = Params {
        floats: vec![
            ("specular_coefficient".into(), [0.2; 4]),
            ("area_specular_contribution".into(), [0.4; 4]),
            ("analytical_specular_contribution".into(), [0.5; 4]),
            ("environment_map_specular_contribution".into(), [0.6; 4]),
            ("normal_specular_tint".into(), [0.1, 0.25, 0.75, 1.0]),
            ("normal_specular_power".into(), [100.0; 4]),
            ("glancing_specular_tint".into(), [0.8, 0.2, 0.3, 1.0]),
            ("glancing_specular_power".into(), [10.0; 4]),
            ("fresnel_curve_steepness".into(), [5.0; 4]),
            ("albedo_specular_tint_blend".into(), [0.3; 4]),
            ("analytical_anti_shadow_control".into(), [0.15; 4]),
            ("env_tint_color".into(), [0.5, 0.7, 0.9, 1.0]),
            ("env_roughness_scale".into(), [2.0; 4]),
        ],
        ..Default::default()
    };
    let p = picks(&[]);
    for chart in [Chart::Vertex, Chart::Page(0)] {
        let shader = stored(Family::Standard, &p, &params, chart).shader;
        let phong = shader.phong.unwrap();
        assert_eq!(
            phong.rows(),
            [
                [0.2, 0.4, 0.5, 0.6],
                [0.1, 0.25, 0.75, 100.0],
                [0.8, 0.2, 0.3, 10.0],
                [5.0, 0.3, 0.15, 0.0],
            ]
        );
        assert_eq!(phong.dynamic, Some([0.5, 0.7, 0.9, 2.0]));
        assert_eq!(shader.cook, None);
    }
    assert!(
        stored(Family::Standard, &p, &params, Chart::None)
            .shader
            .phong
            .is_none()
    );
    for option in [
        ("specular_mask", "none"),
        ("environment_mapping", "per_pixel"),
        ("material_model", "cook_torrance"),
        ("blend_mode", "alpha_blend"),
    ] {
        assert!(params.phong(&picks(&[option])).is_none());
    }
    params.floats.last_mut().unwrap().1[0] = f32::NAN;
    assert!(params.phong(&p).is_none());
    params.floats.pop();
    assert!(params.phong(&p).is_none());
    params.floats.retain(|(n, _)| !n.starts_with("env"));
    let no_cube = picks(&[("environment_mapping", "none")]);
    let shader = stored(Family::Standard, &no_cube, &params, Chart::Vertex).shader;
    let phong = Halo3Shader::parse(&shader.to_bytes()).unwrap().phong.unwrap();
    assert_eq!(phong.rows()[0], [0.2, 0.4, 0.5, 0.0]);
    assert_eq!(phong.dynamic, None);
}

#[test]
#[ignore = "reads the owner's Halo 3 disc"]
fn disc_valhalla_dam_phong_materials() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("no Halo 3 disc");
        return;
    };
    let mut set = h3_map::disc::open_set(
        || std::fs::File::open(&path).map(std::io::BufReader::new),
        "riverworld",
    )
    .unwrap();
    for (index, diffuse, strengths, power, anti_shadow) in [
        (9101, 0.65, [1.0, 0.0, 1.0, 0.5], 10.0, 0.15),
        (9129, 0.5, [1.0, 0.2, 1.0, 0.5], 10.0, 0.15),
        (9131, 0.5, [0.1, 0.0, 1.0, 0.5], 10.0, 0.1),
        (9134, 1.0, [0.1, 0.0, 1.0, 1.0], 100.0, 0.15),
        (9137, 1.0, [0.1, 0.0, 1.0, 1.0], 100.0, 0.15),
    ] {
        let id = set.main.tag_id(index).unwrap();
        let m = read(&mut set.main, id).unwrap();
        assert_eq!(m.picks, picks(&[("bump_mapping", "detail")]), "{index}");
        let s = stored(
            family(&m.picks).unwrap(),
            &m.picks,
            &m.params,
            Chart::Page(0),
        )
        .shader;
        let back = Halo3Shader::parse(&s.to_bytes()).unwrap();
        assert_eq!(back.layers[0].diffuse_coefficient, diffuse);
        assert!(back.detail_bump.is_some());
        let phong = back.phong.unwrap_or_else(|| panic!("missing {index}"));
        assert_eq!(phong.rows()[0], strengths, "{index}");
        assert_eq!(phong.rows()[3], [5.0, 0.0, anti_shadow, 0.0]);
        assert_eq!((phong.normal_power, phong.glancing_power), (power, 10.0));
        assert_eq!(
            phong.normal_tint[..],
            m.params.float("normal_specular_tint").unwrap()[..3]
        );
        assert_eq!(
            phong.glancing_tint[..],
            m.params.float("glancing_specular_tint").unwrap()[..3]
        );
        assert_eq!(phong.dynamic, Some([1.0; 4]));
    }
}

#[test]
fn cook_torrance_only_uses_supported_constant_object_materials() {
    let mut params = Params {
        floats: vec![
            ("use_material_texture".into(), [0.0; 4]),
            ("specular_coefficient".into(), [0.2; 4]),
            ("roughness".into(), [0.35; 4]),
            ("area_specular_contribution".into(), [0.4; 4]),
            ("analytical_specular_contribution".into(), [0.5; 4]),
            ("specular_tint".into(), [0.1, 0.25, 0.75, 1.0]),
            ("albedo_blend".into(), [0.75; 4]),
            ("fresnel_color".into(), [0.5, 0.1, 0.3, 1.0]),
        ],
        ..Default::default()
    };
    let cook = ("material_model", "cook_torrance");
    let p = picks(&[cook]);
    let shader = stored(Family::Standard, &p, &params, Chart::None).shader;
    assert_eq!(shader.cook.unwrap().rows(), [
        [0.2, 0.35, 0.4, 0.5], [0.1, 0.25, 0.75, 0.75], [0.5, 0.1, 0.3, 0.0],
    ]);
    assert!(stored(Family::Standard, &p, &params, Chart::Page(0)).shader.cook.is_none());
    assert!(stored(Family::Halogram, &p, &params, Chart::None).shader.cook.is_none());
    assert!(params.cook(&picks(&[])).is_none());
    assert!(params.cook(&picks(&[cook, ("specular_mask", "none")])).is_none());
    assert!(params.cook(&picks(&[cook, ("blend_mode", "additive")])).is_none());
    params.floats[0].1 = [1.0; 4];
    assert!(params.cook(&p).is_none());
    params.floats[0].1 = [0.0; 4];
    params.floats[2].1 = [f32::NAN; 4];
    assert!(params.cook(&p).is_none());
    params.floats.remove(2);
    assert!(params.cook(&p).is_none());
}

#[test]
#[ignore = "reads the owner's Halo 3 disc"]
fn disc_cook_torrance_arm_materials() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("no Halo 3 disc");
        return;
    };
    for (stem, prefix, metal, environment) in [
        ("010_jungle", r"objects\characters\masterchief\fp\shaders\efp_arms", [0.25, 0.2, 0.4, 1.0], 0.25),
        ("guardian", r"objects\characters\masterchief\shaders\efp_mp_arms", [0.5, 0.25, 0.2, 1.0], 0.5),
    ] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), stem).unwrap();
        for (part, strengths, blend, env) in [
            ("metal", metal, 0.75, environment),
            ("rubber", [0.25, 0.35, 0.5, 0.5], 0.0, 0.0),
        ] {
            let name = format!("{prefix}_{part}");
            let id = find(&set.main, &name).unwrap();
            let m = read(&mut set.main, id).unwrap();
            let family = family(&m.picks).unwrap();
            let s = stored(family, &m.picks, &m.params, Chart::None).shader;
            let back = Halo3Shader::parse(&s.to_bytes()).unwrap();
            let cook = back.cook.unwrap_or_else(|| panic!("missing {name}"));
            assert_eq!(cook.rows()[0], strengths, "{name}");
            assert_eq!(cook.albedo_blend, blend, "{name}");
            assert_eq!(cook.environment, env, "{name}");
            if env > 0.0 {
                let dynamic = cook.dynamic.expect("dynamic arm reflection");
                assert_eq!(dynamic[..3], m.params.float("env_tint_color").unwrap()[..3]);
                assert_eq!(dynamic[3], m.params.float("env_roughness_scale").unwrap()[0]);
            } else {
                assert_eq!(cook.dynamic, None);
            }
            assert_eq!(cook.tint[..], m.params.float("specular_tint").unwrap()[..3]);
            assert_eq!(cook.fresnel[..], m.params.float("fresnel_color").unwrap()[..3]);
        }
    }
}

#[test]
fn a_stored_material_takes_the_postprocess_values_by_name() {
    let params = Params {
        floats: vec![
            ("albedo_color".into(), [0.5, 0.6, 0.7, 1.0]),
            ("base_map".into(), [2.0, 3.0, 0.25, 0.5]),
            ("detail_map".into(), [16.0, 16.0, 0.0, 0.0]),
            ("diffuse_coefficient".into(), [0.8, 0.0, 0.0, 0.0]),
            ("bump_xform".into(), [4.0, 4.0, 0.0, 0.0]),
        ],
        textures: vec![
            ("base_map".into(), Some("a\\base".into()), Some(1)),
            ("detail_map".into(), Some("a\\detail".into()), None),
            // The transform by index, not by name.
            ("bump_map".into(), Some("a\\bump".into()), Some(4)),
        ],
        ..Default::default()
    };
    let s = stored(Family::Standard, &picks(&[]), &params, Chart::Page(0));
    assert_eq!(s.shader.page, Some(0));
    assert_eq!(s.shader.layers.len(), 1);
    let l = &s.shader.layers[0];
    assert!(l.bump);
    assert_eq!(s.shader.albedo_color, [0.5, 0.6, 0.7, 1.0]);
    assert_eq!(l.diffuse_coefficient, 0.8);
    assert_eq!(l.transforms, [[2.0, 3.0, 0.25, 0.5], [16.0, 16.0, 0.0, 0.0], [4.0, 4.0, 0.0, 0.0]]);
    assert_eq!(s.bitmaps, ["a\\base", "a\\detail", "a\\bump"]);
    // The maps by their texture pack keys, never as tags.
    assert_eq!(l.maps, ["a\\base", "a\\detail", "a\\bump"].map(|p| Some(h3_tags::shader::map_key(p))));
    assert_eq!(s.shader.map_keys().count(), 3);
    let detail = stored(Family::Standard, &picks(&[("bump_mapping", "detail")]), &params, Chart::None);
    assert!(detail.shader.layers[0].bump && detail.bitmaps.len() == 3, "detail bump draws its bump_map");

    // bump_mapping=off: no bump map, whatever the template samples.
    let off = stored(Family::Standard, &picks(&[("bump_mapping", "off")]), &params, Chart::None);
    assert!(!off.shader.layers[0].bump);
    assert_eq!(off.shader.page, None);
    assert_eq!(off.bitmaps.len(), 2);
    assert_eq!(off.shader.layers[0].maps[2], None);
    // No values: the defaults (identity transforms, white, coefficient 1).
    let bare = stored(Family::Standard, &picks(&[]), &Params::default(), Chart::None);
    assert_eq!(bare.shader, Halo3Shader { layers: vec![Layer { bump: true, ..Default::default() }], ..Default::default() });
}

#[test]
fn a_stored_self_illumination_names_its_maps_and_values() {
    let params = Params {
        floats: vec![
            ("self_illum_color".into(), [1.0, 0.5, 0.25, 1.0]),
            ("self_illum_intensity".into(), [3.0, 0.0, 0.0, 0.0]),
            ("self_illum_map_xform".into(), [2.0, 2.0, 0.0, 0.0]),
        ],
        textures: vec![
            ("base_map".into(), Some("a\\base".into()), None),
            ("self_illum_map".into(), Some("a\\glow".into()), Some(2)),
            ("self_illum_detail_map".into(), Some("a\\glow_detail".into()), None),
        ],
        ..Default::default()
    };
    assert_eq!(family_for(RMSH, &picks(&[("self_illumination", "simple")])), Ok(Family::Standard));
    assert_eq!(family_for(RMSH, &picks(&[("self_illumination", "illum_detail")])), Ok(Family::Standard));
    let simple = stored(Family::Standard, &picks(&[("self_illumination", "simple")]), &params, Chart::None);
    let s = simple.shader.self_illum.clone().expect("self-illuminated");
    assert!(!s.detail);
    assert_eq!((s.color, s.intensity, s.transforms[0]), ([1.0, 0.5, 0.25, 1.0], 3.0, [2.0, 2.0, 0.0, 0.0]));
    assert_eq!(s.maps, [Some(h3_tags::shader::map_key("a\\glow")), None], "simple reads no detail map");
    assert_eq!(simple.bitmaps.last().map(String::as_str), Some("a\\glow"));
    let detail = stored(Family::Standard, &picks(&[("self_illumination", "illum_detail")]), &params, Chart::None);
    assert!(detail.shader.self_illum.as_ref().is_some_and(|s| s.detail && s.maps[1].is_some()));
    let beam = halogram_picks(&[("self_illumination", "illum_detail")]);
    assert_eq!(family_for(RMHG, &beam), Ok(Family::Halogram));
    let light = stored(Family::Halogram, &beam, &params, Chart::None);
    assert_eq!(light.shader.self_illum, detail.shader.self_illum);
    // The bitmaps follow map_keys, the self-illumination's last.
    let keys: Vec<u64> = detail.shader.map_keys().collect();
    assert_eq!(keys, detail.bitmaps.iter().map(|p| h3_tags::shader::map_key(p)).collect::<Vec<_>>());
    assert_eq!(stored(Family::Standard, &picks(&[]), &params, Chart::None).shader.self_illum, None);
    assert_eq!(s.times_diffuse, None, "simple is not times diffuse");
}

/// self_illum_times_diffuse (mp_masterchief's, the Spartan's lights): the
/// map, colour and intensity as `simple`'s, and its
/// primary_change_color_blend (0 where the template names none).
#[test]
fn a_stored_self_illumination_times_diffuse_keeps_its_blend() {
    let mut params = Params {
        floats: vec![
            ("self_illum_color".into(), [1.0, 1.0, 1.0, 1.0]),
            ("self_illum_intensity".into(), [2.5, 2.5, 2.5, 2.5]),
            ("primary_change_color_blend".into(), [0.25, 0.25, 0.25, 0.25]),
        ],
        textures: vec![
            ("base_map".into(), Some("a\\base".into()), None),
            ("change_color_map".into(), Some("a\\cc".into()), None),
            ("self_illum_map".into(), Some("a\\illum".into()), None),
        ],
        ..Default::default()
    };
    let over = picks(&[("albedo", "two_change_color"), ("self_illumination", "self_illum_times_diffuse")]);
    assert_eq!(family(&over), Ok(Family::Standard));
    let s = stored(Family::Standard, &over, &params, Chart::None).shader;
    let glow = s.self_illum.clone().expect("self-illuminated");
    assert_eq!((glow.detail, glow.intensity, glow.times_diffuse), (false, 2.5, Some(0.25)));
    assert_eq!(glow.maps, [Some(h3_tags::shader::map_key("a\\illum")), None]);
    assert_eq!(s.albedo, h3_tags::shader::Albedo::TwoChangeColor);
    let panel = halogram_picks(&[("self_illumination", "self_illum_times_diffuse"), ("edge_fade", "none")]);
    assert_eq!(family_for(RMHG, &panel), Ok(Family::Halogram));
    let stored_panel = stored(Family::Halogram, &panel, &params, Chart::None).shader;
    assert_eq!(stored_panel.self_illum.as_ref(), Some(&glow));
    assert_eq!(stored_panel.layers[0].maps[0], s.layers[0].maps[0]);
    params.floats.retain(|(n, _)| n != "primary_change_color_blend");
    assert_eq!(stored(Family::Standard, &over, &params, Chart::None).shader.self_illum.unwrap().times_diffuse, Some(0.0));
}

#[test]
fn a_stored_albedo_option_names_its_second_map_and_colours() {
    use h3_tags::shader::Albedo;
    let params = Params {
        floats: vec![
            ("albedo_color".into(), [0.9, 0.8, 0.7, 1.0]),
            ("albedo_color2".into(), [0.1, 0.2, 0.3, 1.0]),
            ("albedo_color3".into(), [0.4, 0.5, 0.6, 1.0]),
            ("neutral_gray".into(), [0.5, 0.5, 0.5, 1.0]),
            ("color_mask_map_xform".into(), [3.0, 3.0, 0.0, 0.0]),
        ],
        textures: vec![
            ("base_map".into(), Some("a\\base".into()), None),
            ("color_mask_map".into(), Some("a\\mask".into()), Some(4)),
            ("detail_map2".into(), Some("a\\detail2".into()), None),
            ("alpha_test_map".into(), Some("a\\cut".into()), None),
            ("change_color_map".into(), Some("a\\cc".into()), None),
        ],
        ..Default::default()
    };
    let of = |over: &[(&str, &str)]| stored(Family::Standard, &picks(over), &params, Chart::None);
    let mask = of(&[("albedo", "color_mask")]);
    assert_eq!(mask.shader.albedo, Albedo::ColorMask);
    assert_eq!(mask.shader.second, Some(h3_tags::shader::map_key("a\\mask")));
    assert_eq!(mask.shader.second_transform, [3.0, 3.0, 0.0, 0.0]);
    assert_eq!(mask.shader.mask_colors, [[0.1, 0.2, 0.3, 1.0], [0.4, 0.5, 0.6, 1.0], [0.5, 0.5, 0.5, 1.0]]);
    assert_eq!(mask.shader.albedo_color, [0.9, 0.8, 0.7, 1.0], "albedo_color is the first mask colour");
    let two = of(&[("albedo", "two_detail")]);
    assert_eq!((two.shader.albedo, two.shader.second), (Albedo::TwoDetail, Some(h3_tags::shader::map_key("a\\detail2"))));
    let constant = of(&[("albedo", "constant_color"), ("alpha_test", "simple")]);
    assert_eq!((constant.shader.albedo, constant.shader.second), (Albedo::ConstantColor, None));
    assert_eq!(constant.shader.alpha_test, Some(Some(h3_tags::shader::map_key("a\\cut"))));
    assert_eq!(of(&[]).shader.alpha_test, None);
    // two_change_color (efp_mp_arms_metal): the change colour map in the
    // second slot.
    let cc = of(&[("albedo", "two_change_color")]);
    assert_eq!((cc.shader.albedo, cc.shader.second), (Albedo::TwoChangeColor, Some(h3_tags::shader::map_key("a\\cc"))));
    assert_eq!(family(&picks(&[("albedo", "two_change_color"), ("bump_mapping", "detail")])), Ok(Family::Standard));
    // four_change_color (mp_cobra, mp_intruder): the same map, its four
    // channels the four colours.
    let four = of(&[("albedo", "four_change_color")]);
    assert_eq!((four.shader.albedo, four.shader.second), (Albedo::FourChangeColor, Some(h3_tags::shader::map_key("a\\cc"))));
    for s in [&mask, &two, &constant, &cc, &four] {
        let keys: Vec<u64> = s.shader.map_keys().collect();
        assert_eq!(keys, s.bitmaps.iter().map(|p| h3_tags::shader::map_key(p)).collect::<Vec<_>>(), "bitmaps in map_keys order");
    }
}

/// The sky's cloud and mountain options (Valhalla's): `detail_map2` the
/// second map, `detail_map3` or `detail_map_overlay` the third.
#[test]
fn the_skys_albedo_options_name_their_detail_maps() {
    use h3_tags::shader::Albedo;
    let params = Params {
        floats: vec![("detail_map3_xform".into(), [2.0, 2.0, 0.0, 0.0])],
        textures: vec![
            ("base_map".into(), Some("a\\base".into()), None),
            ("detail_map".into(), Some("a\\d1".into()), None),
            ("detail_map2".into(), Some("a\\d2".into()), None),
            ("detail_map3".into(), Some("a\\d3".into()), Some(0)),
            ("detail_map_overlay".into(), Some("a\\over".into()), None),
        ],
        ..Default::default()
    };
    let of = |option: &str| stored(Family::Standard, &picks(&[("albedo", option)]), &params, Chart::None).shader;
    let key = |p: &str| Some(h3_tags::shader::map_key(p));
    for (option, albedo, third) in [
        ("detail_blend", Albedo::DetailBlend, None),
        ("two_detail_black_point", Albedo::TwoDetailBlackPoint, None),
        ("two_detail_overlay", Albedo::TwoDetailOverlay, key("a\\over")),
        ("three_detail_blend", Albedo::ThreeDetailBlend, key("a\\d3")),
    ] {
        let s = of(option);
        assert_eq!((s.albedo, s.second, s.third), (albedo, key("a\\d2"), third), "{option}");
        assert_eq!(family_for(RMSH, &picks(&[("albedo", option)])), Ok(Family::Standard), "{option}");
    }
    assert_eq!(of("three_detail_blend").third_transform, [2.0, 2.0, 0.0, 0.0]);
}

fn terrain_picks(materials: [&str; 4]) -> Picks {
    let mut p: Picks = vec![("blending".into(), "morph".into()), ("environment_map".into(), "none".into())];
    p.extend(materials.iter().enumerate().map(|(i, o)| (format!("material_{i}"), (*o).to_owned())));
    p
}

#[test]
fn the_terrain_family_takes_up_to_four_layers() {
    assert_eq!(family_for(RMTR, &terrain_picks(["diffuse_only", "diffuse_plus_specular", "off", "off"])), Ok(Family::Terrain));
    // Riverworld's four-material picks (riverworld_ground, _snow, _cliff).
    for four in [
        ["diffuse_only", "diffuse_only", "diffuse_only", FOUR_MATERIAL_SPECULAR],
        ["off", "diffuse_only", "diffuse_only", FOUR_MATERIAL_SPECULAR],
        ["diffuse_plus_specular", "off", "diffuse_only", FOUR_MATERIAL_DIFFUSE],
        ["off", "off", "off", FOUR_MATERIAL_DIFFUSE],
    ] {
        assert_eq!(family_for(RMTR, &terrain_picks(four)), Ok(Family::Terrain), "{four:?}");
    }
    // material_3 has no plain diffuse_only option: a name outside the
    // definition's is refused by name.
    assert_eq!(family_for(RMTR, &terrain_picks(["diffuse_only", "off", "off", "diffuse_only"])), Err("material_3=diffuse_only".into()));
    assert_eq!(family_for(RMTR, &terrain_picks(["off", "off", "off", "off"])), Err("material_0..3=off".into()));
    assert!(family_for("rmhg", &[]).is_err());
    assert_eq!(family_for(RMSH, &picks(&[])), Ok(Family::Standard));
    // Only the dynamic environment map is approximated.
    let mut spec = terrain_picks(["diffuse_plus_specular", "off", "off", "off"]);
    assert!(approximations(&spec).is_empty());
    assert!(approximations(&terrain_picks(["off", "off", "off", FOUR_MATERIAL_SPECULAR])).is_empty());
    assert!(approximations(&terrain_picks(["off", "off", "off", FOUR_MATERIAL_DIFFUSE])).is_empty());
    spec[1].1 = "per_pixel".into();
    assert!(approximations(&spec).is_empty());
    spec[1].1 = "dynamic".into();
    assert_eq!(approximations(&spec).len(), 1);
}

#[test]
fn terrain_highlights_keep_their_own_channels_without_a_cube() {
    let mut params = Params::default();
    // riverworld_ground_snow: the alpha channel is a shiny layer.
    for (name, value) in [
        ("specular_coefficient", 0.5), ("specular_power", 1.0), ("specular_tint", 1.0),
        ("fresnel_curve_steepness", 5.0), ("area_specular_contribution", 0.1),
        ("analytical_specular_contribution", 1.0), ("albedo_specular_tint_blend", 0.0),
    ] {
        for i in [1, 3] {
            params.floats.push((format!("{name}_m_{i}"), [value; 4]));
        }
    }
    let picks = terrain_picks(["off", "diffuse_only", "diffuse_only", FOUR_MATERIAL_SPECULAR]);
    let t = stored(Family::Terrain, &picks, &params, Chart::Page(0)).shader;
    assert_eq!(t.terrain_specular, [None, None, None, Some(h3_tags::shader::TerrainSpecular {
        coefficient: 0.5, power: 1.0, area: 0.1, analytical: 1.0, albedo_blend: 0.0,
    })]);
    let env = t.env.unwrap();
    assert_eq!(env.map, None);
    assert_eq!(env.layers[3], [0.0, 5.0, 1.0, 1.0, 1.0]);
    assert_eq!(Halo3Shader::parse(&t.to_bytes()), Some(t));
    params.floats.pop();
    let incomplete = stored(Family::Terrain, &picks, &params, Chart::Page(0)).shader;
    assert_eq!(incomplete.terrain_specular, [None; 4]);
    assert_eq!(incomplete.env, None);
}

#[test]
fn terrain_detail_bumps_keep_their_blend_channels_and_template_transforms() {
    let mut params = Params::default();
    for i in 0..4 {
        params.floats.push((format!("xform_{i}"), [i as f32, 2.0, 0.5, 0.25]));
        params.textures.push((format!("bump_map_m_{i}"), Some(format!("b{i}")), None));
        params.textures.push((format!("detail_bump_m_{i}"), Some(format!("d{i}")), Some(i)));
    }
    for mask in 1..16 {
        let channels = std::array::from_fn(|i| match (mask & (1 << i) != 0, i) {
            (false, _) => "off",
            (true, 3) => FOUR_MATERIAL_SPECULAR,
            (true, _) => "diffuse_only",
        });
        let s = stored(Family::Terrain, &terrain_picks(channels), &params, Chart::Page(0));
        for i in 0..4 {
            let path = format!("d{i}");
            let want = mask != 15 && mask & (1 << i) != 0;
            let key = h3_tags::shader::map_key(&path);
            assert_eq!(s.bitmaps.contains(&path), want);
            assert_eq!(s.shader.map_keys().any(|k| k == key), want);
            assert_eq!(s.shader.terrain_bumps[i], want.then_some(DetailBump {
                map: Some(key),
                transform: [i as f32, 2.0, 0.5, 0.25],
            }));
        }
        assert_eq!(Halo3Shader::parse(&s.shader.to_bytes()), Some(s.shader));
    }
}

#[test]
fn a_stored_terrain_names_its_blend_map_and_each_layer() {
    let mut params = Params {
        floats: vec![("global_albedo_tint".into(), [0.9, 0.8, 0.7, 0.5]), ("blend_xform".into(), [1.0, 1.0, 0.0, 0.0])],
        textures: vec![("blend_map".into(), Some("t\\blend".into()), Some(1))],
        ..Default::default()
    };
    for i in 0..3 {
        for (k, map) in ["base_map", "detail_map", "bump_map"].iter().enumerate() {
            params.floats.push((format!("{map}_m_{i}"), [(i * 3 + k + 2) as f32, 1.0, 0.0, 0.0]));
            params.textures.push((format!("{map}_m_{i}"), Some(format!("t\\{map}{i}")), None));
        }
    }
    params.floats.push(("diffuse_coefficient_m_0".into(), [0.25, 0.0, 0.0, 0.0]));
    params.floats.push(("diffuse_coefficient_m_1".into(), [0.5, 0.0, 0.0, 0.0]));
    let s = stored(Family::Terrain, &terrain_picks(["diffuse_only", "diffuse_plus_specular", "off", "off"]), &params, Chart::Page(0));
    let t = &s.shader;
    // The tint's red alone, as the albedo entry point reads it.
    assert_eq!((t.family, t.albedo_color), (Family::Terrain, [0.9, 0.9, 0.9, 1.0]));
    assert_eq!(t.blend, Some(h3_tags::shader::map_key("t\\blend")));
    // The off third layer is dropped from the end; layers keep their
    // blend channel by place.
    assert_eq!(t.layers.len(), 2);
    // Only a diffuse_plus_specular layer reads its coefficient.
    assert_eq!(t.layers[1].diffuse_coefficient, 0.5);
    assert_eq!(t.layers[0].diffuse_coefficient, 1.0);
    assert!(t.layers.iter().all(|l| l.bump));
    assert_eq!(t.layers[1].transforms[0], [5.0, 1.0, 0.0, 0.0]);
    assert_eq!(s.bitmaps[0], "t\\blend");
    assert_eq!(s.bitmaps.len(), 7);
    // A middle layer off keeps its place, undrawn.
    let gap = stored(Family::Terrain, &terrain_picks(["diffuse_only", "off", "diffuse_only", "off"]), &params, Chart::None);
    assert_eq!(gap.shader.layers.len(), 3);
    assert_eq!((gap.shader.layers[1].drawn, gap.shader.layers[1].maps), (false, [None; 3]));
    assert_eq!(h3_tags::shader::Halo3Shader::parse(&gap.shader.to_bytes()), Some(gap.shader.clone()));
    // A fourth material (Riverworld's riverworld_ground): layer 3 reads
    // its maps and, for the specular option, its coefficient.
    for (k, map) in ["base_map", "detail_map", "bump_map"].iter().enumerate() {
        params.floats.push((format!("{map}_m_3"), [(k + 20) as f32, 1.0, 0.0, 0.0]));
        params.textures.push((format!("{map}_m_3"), Some(format!("t\\{map}3")), None));
    }
    params.floats.push(("diffuse_coefficient_m_3".into(), [0.75, 0.0, 0.0, 0.0]));
    let four = stored(Family::Terrain, &terrain_picks(["diffuse_only", "diffuse_only", "diffuse_only", FOUR_MATERIAL_SPECULAR]), &params, Chart::Page(0));
    assert_eq!(four.shader.layers.len(), 4);
    let l3 = &four.shader.layers[3];
    assert!(l3.drawn && l3.bump);
    assert_eq!(l3.diffuse_coefficient, 0.75);
    assert_eq!(l3.transforms[0], [20.0, 1.0, 0.0, 0.0]);
    assert_eq!(l3.maps[0], Some(h3_tags::shader::map_key("t\\base_map3")));
    assert_eq!(four.bitmaps.len(), 13);
    assert_eq!(h3_tags::shader::Halo3Shader::parse(&four.shader.to_bytes()), Some(four.shader.clone()));
    let diffuse = stored(Family::Terrain, &terrain_picks(["off", "off", "off", FOUR_MATERIAL_DIFFUSE]), &params, Chart::None);
    assert_eq!(diffuse.shader.layers.len(), 4);
    assert_eq!(diffuse.shader.layers[3].diffuse_coefficient, 1.0, "a diffuse_only material lights at 1");
}

#[test]
#[ignore = "reads the Halo 3 campaign disc ($H3_ISO)"]
fn disc_cortana_light_beams_use_additive_detail() {
    use h3_tags::shader::{BlendMode, map_key};
    let path = crate::tests::iso_path().expect("set H3_ISO");
    let mut set = h3_map::disc::open_set(
        || std::fs::File::open(&path).map(std::io::BufReader::new), "110_hc",
    ).unwrap();
    let mut pages = h3_map::bitmap::Pages::default();
    for name in ["god_rays", "god_rays_blue", "cov_center_console"] {
        let path = format!(r"objects\levels\solo\110_hc\shaders\{name}");
        let id = find(&set.main, &path).unwrap();
        assert_eq!(native_of(&mut set.main, id), Ok((Family::Halogram, BlendMode::ADDITIVE)), "{path}");
        let rm = read(&mut set.main, id).unwrap();
        let output = stored(Family::Halogram, &rm.picks, &rm.params, Chart::None);
        let shader = Halo3Shader::parse(&output.shader.to_bytes()).unwrap();
        let glow = shader.self_illum.unwrap();
        assert!(glow.detail && glow.maps.iter().all(Option::is_some), "{path}");
        if name != "cov_center_console" {
            assert_eq!(glow.animation[2], [0.0, 1.0, 100.0], "{path}");
            let scale_x = if name == "god_rays_blue" { 0.5 } else { 1.0 };
            assert_eq!(glow.transforms[1], [scale_x, 1.0, 0.0, 0.0], "{path}");
            assert_eq!(glow.maps, [
                Some(map_key(r"levels\solo\010_jungle\bitmaps\fx\god_rays")),
                Some(map_key(r"levels\shared\bitmaps\nature\effects\light_beam_detail")),
            ]);
        }
        for key in glow.maps.into_iter().flatten() {
            let image = output.bitmaps.iter().find(|p| map_key(p) == key).unwrap();
            crate::textures::texture(&mut set, &mut pages, image)
                .unwrap_or_else(|e| panic!("{path}: {image}: {e}"));
        }
    }
}

fn halogram_picks(over: &[(&str, &str)]) -> Picks {
    let base = [
        ("albedo", "default"),
        ("self_illumination", "simple"),
        ("blend_mode", "additive"),
        ("misc", "first_person_never"),
        ("warp", "none"),
        ("overlay", "none"),
        ("edge_fade", "simple"),
    ];
    base.iter()
        .map(|&(c, o)| (c.to_owned(), over.iter().find(|(k, _)| *k == c).map_or(o, |(_, v)| v).to_owned()))
        .collect()
}

#[test]
fn wispy_snow_keeps_both_scrolling_details_and_the_alpha_overlay() {
    let snow = halogram_picks(&[("albedo", "two_detail_overlay"), ("blend_mode", "alpha_blend")]);
    let params = Params {
        blend_mode: BlendMode::ALPHA_BLEND,
        textures: vec![
            ("detail_map2".into(), Some("a\\second".into()), None),
            ("detail_map_overlay".into(), Some("a\\overlay".into()), None),
        ],
        animated: vec![
            ("detail_map".into(), 5, [0.0, -1.0, 15.0]),
            ("detail_map".into(), 6, [0.0, 1.0, 3.0]),
            ("detail_map2".into(), 5, [0.0, 1.0, 12.0]),
            ("detail_map2".into(), 6, [0.0, 1.0, 2.0]),
        ],
        ..Default::default()
    };
    let family = family_for(RMHG, &snow).unwrap();
    assert_eq!(family, Family::Halogram);
    let s = stored(family, &snow, &params, Chart::None).shader;
    let s = Halo3Shader::parse(&s.to_bytes()).unwrap();
    assert_eq!(s.albedo, h3_tags::shader::Albedo::TwoDetailOverlay);
    assert_eq!(s.blend_mode, BlendMode::ALPHA_BLEND);
    assert_eq!(s.second, Some(h3_tags::shader::map_key("a\\second")));
    assert_eq!(s.third, Some(h3_tags::shader::map_key("a\\overlay")));
    assert_eq!(s.scroll.unwrap().map(|r| r[2]), [15.0, 3.0, 12.0, 2.0, 0.0, 0.0]);
    for conflict in [("overlay", "additive"), ("self_illumination", "plasma")] {
        let picks = halogram_picks(&[("albedo", "two_detail_overlay"), conflict]);
        assert!(family_for(RMHG, &picks).is_err());
    }
}

/// The halogram draws plasma, from_diffuse and scope_blur glows, a
/// constant_color albedo and the two additive overlays; the scope's
/// heat colour and the overlay's maps and tint are stored.
#[test]
fn the_halogram_stores_scope_blur_plasma_and_its_overlay() {
    use h3_tags::shader::{Glow, OverlayKind};
    for illum in ["plasma", "from_diffuse", "scope_blur"] {
        assert_eq!(family_for(RMHG, &halogram_picks(&[("self_illumination", illum)])), Ok(Family::Halogram), "{illum}");
    }
    assert_eq!(family_for(RMHG, &halogram_picks(&[("albedo", "constant_color")])), Ok(Family::Halogram));
    for overlay in ["additive_detail", "multiply_and_additive_detail", "multiply"] {
        assert_eq!(family_for(RMHG, &halogram_picks(&[("overlay", overlay)])), Ok(Family::Halogram), "{overlay}");
    }
    assert_eq!(family_for(RMHG, &halogram_picks(&[("overlay", "other")])), Err("overlay=other".into()));
    let scope = Params {
        floats: vec![
            ("self_illum_color".into(), [0.0, 0.7, 0.0, 1.0]),
            ("self_illum_heat_color".into(), [0.1, 1.0, 0.1, 1.0]),
            ("self_illum_intensity".into(), [1.5; 4]),
            ("overlay_tint".into(), [0.5, 0.25, 1.0, 1.0]),
            ("overlay_intensity".into(), [2.0; 4]),
        ],
        textures: vec![
            ("self_illum_map".into(), Some("p\\readout".into()), None),
            ("overlay_map".into(), Some("p\\dither".into()), None),
            ("overlay_detail_map".into(), Some("p\\grain".into()), None),
            ("overlay_multiply_map".into(), Some("p\\grid".into()), None),
        ],
        ..Default::default()
    };
    let picks = halogram_picks(&[("self_illumination", "scope_blur"), ("overlay", "additive_detail"), ("edge_fade", "none")]);
    let h = stored(Family::Halogram, &picks, &scope, Chart::None);
    let s = h.shader.self_illum.clone().expect("self-illuminated");
    assert_eq!((s.glow, s.color, s.colors[0], s.intensity), (Glow::ScopeBlur, [0.0, 0.7, 0.0, 1.0], [0.1, 1.0, 0.1, 1.0], 1.5));
    assert_eq!(s.maps[0], Some(h3_tags::shader::map_key("p\\readout")));
    let o = h.shader.overlay.clone().expect("an overlay");
    assert_eq!((o.kind, o.tint, o.intensity), (OverlayKind::AdditiveDetail, [0.5, 0.25, 1.0, 1.0], 2.0));
    assert_eq!(o.maps, [None, Some(h3_tags::shader::map_key("p\\dither")), Some(h3_tags::shader::map_key("p\\grain"))], "no multiply map for additive_detail");
    let both = halogram_picks(&[("self_illumination", "multilayer_additive"), ("overlay", "multiply_and_additive_detail")]);
    let o = stored(Family::Halogram, &both, &scope, Chart::None).shader.overlay.expect("an overlay");
    assert_eq!((o.kind, o.maps[0]), (OverlayKind::MultiplyAndAdditiveDetail, Some(h3_tags::shader::map_key("p\\grid"))));
    let additive = halogram_picks(&[("self_illumination", "illum_detail"), ("overlay", "additive")]);
    assert_eq!(family_for(RMHG, &additive), Ok(Family::Halogram));
    let single = stored(Family::Halogram, &additive, &scope, Chart::None).shader.overlay.unwrap();
    assert_eq!((single.kind, single.maps), (OverlayKind::Additive, [None, Some(h3_tags::shader::map_key("p\\dither")), None]));
    assert_eq!((single.tint, single.intensity), ([0.5, 0.25, 1.0, 1.0], 2.0));
    let multiply = halogram_picks(&[("self_illumination", "plasma"), ("overlay", "multiply")]);
    let o = stored(Family::Halogram, &multiply, &scope, Chart::None).shader.overlay.expect("an overlay");
    assert_eq!((o.kind, o.maps), (OverlayKind::Multiply, [None, Some(h3_tags::shader::map_key("p\\dither")), None]));
    assert!(stored(Family::Halogram, &halogram_picks(&[]), &scope, Chart::None).shader.overlay.is_none());
    // warp=from_texture: the map and its amounts.
    let warp = Params {
        floats: vec![("warp_amount_x".into(), [0.25; 4]), ("warp_amount_y".into(), [-0.5; 4]), ("warp_map".into(), [5.0, 8.0, 0.0, 0.0])],
        textures: vec![("warp_map".into(), Some("p\\static".into()), None)],
        ..Default::default()
    };
    let w = stored(Family::Halogram, &halogram_picks(&[("warp", "from_texture")]), &warp, Chart::None).shader.warp.expect("a warp");
    assert_eq!((w.map, w.transform, w.amount), (Some(h3_tags::shader::map_key("p\\static")), [5.0, 8.0, 0.0, 0.0], [0.25, -0.5]));
    assert!(stored(Family::Halogram, &halogram_picks(&[]), &warp, Chart::None).shader.warp.is_none());
}

/// Glass and the halogram (Guardian's picks): the blended options are
/// covered, the halogram is its own family, and each stores its blend
/// mode and its own values.
#[test]
fn glass_and_the_halogram_store_their_blend_mode_and_values() {
    use h3_tags::shader::BlendMode;
    for o in ["additive", "multiply", "alpha_blend", "double_multiply", "pre_multiplied_alpha"] {
        assert_eq!(family(&picks(&[("blend_mode", o)])), Ok(Family::Standard), "{o}");
    }
    assert_eq!(family_for(RMHG, &halogram_picks(&[])), Ok(Family::Halogram));
    // edge_fade=none draws the glow whole, with no fade.
    assert_eq!(family_for(RMHG, &halogram_picks(&[("edge_fade", "none")])), Ok(Family::Halogram));
    assert_eq!(family_for(RMHG, &halogram_picks(&[("warp", "distort")])), Err("warp=distort".into()));
    assert_eq!(family_for(RMHG, &halogram_picks(&[("warp", "from_texture")])), Ok(Family::Halogram));
    assert_eq!(family_for(RMHG, &halogram_picks(&[("albedo", "detail")])), Err("albedo=detail".into()));

    let glass = Params {
        floats: vec![
            ("fresnel_coefficient".into(), [0.1, 0.0, 0.0, 0.0]),
            ("fresnel_curve_steepness".into(), [5.0, 0.0, 0.0, 0.0]),
            ("fresnel_curve_bias".into(), [0.05, 0.0, 0.0, 0.0]),
        ],
        textures: vec![("base_map".into(), Some("g\\base".into()), None)],
        blend_mode: BlendMode::PRE_MULTIPLIED_ALPHA,
        ..Default::default()
    };
    let picks_glass = picks(&[("material_model", "glass"), ("blend_mode", "pre_multiplied_alpha")]);
    let s = stored(Family::Standard, &picks_glass, &glass, Chart::None).shader;
    assert_eq!((s.blend_mode, s.fresnel, s.edge_fade), (BlendMode::PRE_MULTIPLIED_ALPHA, Some([0.1, 5.0, 0.05]), None));
    assert_eq!(stored(Family::Standard, &picks(&[]), &glass, Chart::None).shader.fresnel, None, "two_lobe_phong has no Fresnel alpha");

    let halogram = Params {
        floats: vec![
            ("albedo_color".into(), [0.51, 0.83, 1.0, 0.2]),
            ("self_illum_intensity".into(), [0.3, 0.0, 0.0, 0.0]),
            ("edge_fade_edge_tint".into(), [0.0, 0.0, 0.0, 1.0]),
            ("edge_fade_center_tint".into(), [1.0, 1.0, 1.0, 1.0]),
            ("edge_fade_power".into(), [2.0, 0.0, 0.0, 0.0]),
        ],
        textures: vec![("self_illum_map".into(), Some("g\\glow".into()), None)],
        blend_mode: BlendMode::ADDITIVE,
        ..Default::default()
    };
    let h = stored(Family::Halogram, &halogram_picks(&[]), &halogram, Chart::None).shader;
    assert_eq!((h.family, h.blend_mode), (Family::Halogram, BlendMode::ADDITIVE));
    let e = h.edge_fade.clone().expect("edge fade");
    assert_eq!((e.edge_tint, e.center_tint, e.power), ([0.0; 3], [1.0; 3], 2.0));
    assert!(h.self_illum.as_ref().is_some_and(|s| s.intensity == 0.3));
    assert_eq!(h3_tags::shader::Halo3Shader::parse(&h.to_bytes()), Some(h.clone()));
}

/// Every retail foliage material's picks (Valhalla's pines and the BSP's
/// trees): `shaders\foliage_templates\_0_1_0`.
fn foliage_picks(over: &[(&str, &str)]) -> Picks {
    [("albedo", "default"), ("alpha_test", "simple"), ("material_model", "default")]
        .iter()
        .map(|&(c, o)| (c.to_owned(), over.iter().find(|(k, _)| *k == c).map_or(o, |(_, v)| v).to_owned()))
        .collect()
}

#[test]
fn foliage_draws_as_the_standard_family_alpha_tested_unbumped() {
    use h3_tags::shader::BlendMode;
    assert_eq!(family_for(RMFL, &foliage_picks(&[])), Ok(Family::Standard));
    assert_eq!(family_for(RMFL, &foliage_picks(&[("alpha_test", "none")])), Ok(Family::Standard));
    assert_eq!(family_for(RMFL, &foliage_picks(&[("material_model", "flat")])), Err("material_model=flat".into()));
    assert_eq!(family_for(RMFL, &foliage_picks(&[("albedo", "simple")])), Err("albedo=simple".into()));
    // The per-vertex lighting is named; the wind sway is drawn.
    let group = h3_map::FourCc::new(RMFL).unwrap();
    assert_eq!(approximations_of(group, &foliage_picks(&[])), FOLIAGE_APPROXIMATED.to_vec());
    assert!(approximations_of(h3_map::FourCc::new(RMSH).unwrap(), &picks(&[])).is_empty());
    // cit_tree_leafa's postprocess: no diffuse_coefficient, so the layer
    // lights at 1, as foliage's lighting entry points do.
    let leaf = Params {
        floats: vec![
            ("base_map".into(), [1.0, 1.0, 0.0, 0.0]),
            ("detail_map".into(), [1.0, 1.0, 0.0, 0.0]),
            ("albedo_color".into(), [0.592, 0.592, 0.592, 1.0]),
            ("alpha_test_map".into(), [1.0, 1.0, 0.0, 0.0]),
            ("animation_amplitude_horizontal".into(), [0.04; 4]),
        ],
        textures: vec![
            ("base_map".into(), Some("l\\leafa".into()), Some(0)),
            ("detail_map".into(), Some("d\\default_detail".into()), Some(1)),
            ("alpha_test_map".into(), Some("l\\leafa".into()), Some(3)),
        ],
        blend_mode: BlendMode::OPAQUE,
        ..Default::default()
    };
    let s = stored(Family::Standard, &foliage_picks(&[]), &leaf, Chart::None);
    let sh = &s.shader;
    assert_eq!(sh.layers.len(), 1);
    assert!(!sh.layers[0].bump);
    assert_eq!(sh.layers[0].diffuse_coefficient, 1.0);
    assert_eq!(sh.albedo_color, [0.592, 0.592, 0.592, 1.0]);
    assert_eq!(sh.sway, Some(0.04), "animation_amplitude_horizontal is the sway");
    assert_eq!(stored(Family::Standard, &picks(&[]), &Params::default(), Chart::None).shader.sway, None);
    assert_eq!(sh.alpha_test, Some(Some(h3_tags::shader::map_key("l\\leafa"))));
    assert_eq!(sh.blend_mode, BlendMode::OPAQUE);
    assert!(sh.self_illum.is_none());
    assert!(s.bitmaps.iter().any(|b| b == "l\\leafa"));
}

/// plasma, 3_channel_self_illum, multilayer_additive and a custom shader's
/// multiply_map (docs/games/h3/materials.md, "Self-illumination options"):
/// picks and values invented.
#[test]
fn the_self_illumination_options_and_the_custom_shader_store_their_values() {
    use h3_tags::shader::{Glow, map_key};
    let plasma_picks = picks(&[("albedo", "constant_color"), ("self_illumination", "plasma"), ("blend_mode", "additive")]);
    assert_eq!(family_for(RMSH, &plasma_picks), Ok(Family::Standard));
    assert_eq!(family_for(RMCS, &plasma_picks), Ok(Family::Standard));
    // The alpha mask map takes the third albedo map's slot: the two do not
    // draw together.
    for o in ["two_detail_overlay", "three_detail_blend"] {
        assert_eq!(family(&picks(&[("albedo", o), ("self_illumination", "plasma")])), Err(format!("self_illumination=plasma with albedo={o}")));
    }
    assert_eq!(family(&picks(&[("albedo", "two_detail_overlay"), ("self_illumination", "simple")])), Ok(Family::Standard));
    assert!(approximations(&plasma_picks).is_empty(), "a plasma's colour functions are drawn");

    let params = Params {
        floats: vec![
            ("noise_map_a".into(), [1.0, 2.0, 0.0, 0.0]),
            ("noise_map_b".into(), [3.0, 3.0, 0.5, 0.0]),
            ("alpha_mask_map".into(), [4.0, 4.0, 0.0, 0.25]),
            ("color_medium".into(), [0.0, 0.5, 1.0, 1.0]),
            ("color_wide".into(), [0.1, 0.2, 0.3, 0.4]),
            ("color_sharp".into(), [1.0, 1.0, 1.0, 1.0]),
            ("self_illum_intensity".into(), [4.0; 4]),
            ("thinness_medium".into(), [16.0; 4]),
            ("thinness_wide".into(), [4.0; 4]),
            ("thinness_sharp".into(), [32.0; 4]),
        ],
        textures: vec![
            ("noise_map_a".into(), Some("p\\noise_a".into()), None),
            ("noise_map_b".into(), Some("p\\noise_b".into()), None),
            ("alpha_mask_map".into(), Some("p\\mask".into()), None),
        ],
        ..Default::default()
    };
    let plasma = stored(Family::Standard, &plasma_picks, &params, Chart::None).shader;
    let s = plasma.self_illum.clone().expect("self-illuminated");
    assert_eq!(s.glow, Glow::Plasma);
    assert_eq!(s.maps, [Some(map_key("p\\noise_a")), Some(map_key("p\\noise_b"))]);
    assert_eq!(s.transforms, [[1.0, 2.0, 0.0, 0.0], [3.0, 3.0, 0.5, 0.0]]);
    assert_eq!((s.color, s.colors), ([0.0, 0.5, 1.0, 1.0], [[0.1, 0.2, 0.3, 0.4], [1.0; 4]]));
    assert_eq!((s.intensity, &s.scalars[0..3]), (4.0, &[16.0, 4.0, 32.0][..]));
    assert_eq!(s.scalars[3], 0.0, "ordinary masks retain their own alpha");
    let y8 = Params { plasma_mask_luminance: true, ..params.clone() };
    let masked = stored(Family::Standard, &plasma_picks, &y8, Chart::None).shader;
    assert_eq!(Halo3Shader::parse(&masked.to_bytes()).unwrap().self_illum.unwrap().scalars[3], 1.0);
    assert_eq!((plasma.third, plasma.third_transform), (Some(map_key("p\\mask")), [4.0, 4.0, 0.0, 0.25]));
    assert_eq!(h3_tags::shader::Halo3Shader::parse(&plasma.to_bytes()), Some(plasma));

    let three = Params {
        floats: vec![
            ("channel_a".into(), [1.0, 0.0, 0.0, 0.5]),
            ("channel_b".into(), [0.0, 1.0, 0.0, 0.25]),
            ("channel_c".into(), [0.0, 0.0, 1.0, 1.0]),
            ("self_illum_intensity".into(), [0.02; 4]),
        ],
        textures: vec![("self_illum_map".into(), Some("p\\circuits".into()), None)],
        ..Default::default()
    };
    let channels = picks(&[("self_illumination", "3_channel_self_illum")]);
    assert_eq!(family_for(RMSH, &channels), Ok(Family::Standard));
    let s = stored(Family::Standard, &channels, &three, Chart::None).shader.self_illum.expect("self-illuminated");
    assert_eq!((s.glow, s.color, s.colors, s.intensity), (Glow::ThreeChannel, [1.0, 0.0, 0.0, 0.5], [[0.0, 1.0, 0.0, 0.25], [0.0, 0.0, 1.0, 1.0]], 0.02));
    assert_eq!(s.maps[0], Some(map_key("p\\circuits")));

    let layers = Params {
        floats: vec![
            ("self_illum_color".into(), [0.4, 1.0, 0.9, 1.0]),
            ("self_illum_intensity".into(), [3.0; 4]),
            ("layer_depth".into(), [0.03; 4]),
            ("layer_contrast".into(), [2.0; 4]),
            ("layers_of_4".into(), [4.0; 4]),
            ("texcoord_aspect_ratio".into(), [4.0; 4]),
            ("depth_darken".into(), [1.0; 4]),
        ],
        textures: vec![("self_illum_map".into(), Some("p\\scroll".into()), None)],
        ..Default::default()
    };
    let multilayer = halogram_picks(&[("self_illumination", "multilayer_additive"), ("edge_fade", "none")]);
    assert_eq!(family_for(RMHG, &multilayer), Ok(Family::Halogram));
    let h = stored(Family::Halogram, &multilayer, &layers, Chart::None).shader;
    let s = h.self_illum.clone().expect("self-illuminated");
    assert_eq!((s.glow, s.color, s.intensity), (Glow::Multilayer, [0.4, 1.0, 0.9, 1.0], 3.0));
    assert_eq!(&s.scalars[0..5], &[0.03, 2.0, 4.0, 4.0, 1.0]);
    assert_eq!(h.edge_fade, None, "edge_fade=none draws no fade");
    assert_eq!(s.animation, [[0.0; 3]; 5], "nothing moves unless the tag animates it");
    // A holo panel's moving parameters: the map's scroll in y and the
    // intensity pulse; a translation of a map the glow does not read is
    // left out.
    let moving = Params {
        animated: vec![
            ("self_illum_map".into(), 6, [0.0, 1.0, 8.0]),
            ("self_illum_intensity".into(), 0, [0.5, 2.0, 3.0]),
            ("some_other_map".into(), 5, [0.0, 1.0, 1.0]),
        ],
        ..layers.clone()
    };
    let s = stored(Family::Halogram, &multilayer, &moving, Chart::None).shader.self_illum.expect("self-illuminated");
    assert_eq!(s.animation, [[0.0; 3], [0.0, 1.0, 8.0], [0.0; 3], [0.0; 3], [0.5, 2.0, 3.0]]);
    // The standard (rmsh) family has no such option.
    assert_eq!(family(&picks(&[("self_illumination", "multilayer_additive")])), Err("self_illumination=multilayer_additive".into()));

    // Holographic weapon panels: the assault rifle's compass
    // (simple_with_alpha_mask) and the Covenant gauges (meter).
    let compass = Params {
        floats: vec![("self_illum_color".into(), [0.0, 1.0, 1.0, 1.0]), ("self_illum_intensity".into(), [3.0; 4])],
        textures: vec![("self_illum_map".into(), Some("p\\compass".into()), None)],
        frames: vec![("self_illum_map".into(), "compass".into())],
        ..Default::default()
    };
    let masked = picks(&[("albedo", "constant_color"), ("self_illumination", "simple_with_alpha_mask"), ("blend_mode", "additive")]);
    assert_eq!(family_for(RMSH, &masked), Ok(Family::Standard));
    let made = stored(Family::Standard, &masked, &compass, Chart::None);
    assert_eq!(made.framed, ["p\\compass"], "the compass's every image is packed");
    let s = made.shader.self_illum.expect("self-illuminated");
    assert_eq!(s.frame, Some(h3_tags::shader::FrameInput::Compass));
    assert_eq!((s.glow, s.color, s.intensity, s.maps[0]), (Glow::MapAlpha, [0.0, 1.0, 1.0, 1.0], 3.0, Some(map_key("p\\compass"))));
    let gauge = Params {
        floats: vec![
            ("meter_color_on".into(), [0.0, 1.0, 0.0, 1.0]),
            ("meter_color_off".into(), [1.0, 0.0, 0.0, 1.0]),
            ("meter_value".into(), [0.5; 4]),
        ],
        textures: vec![("meter_map".into(), Some("p\\gauge".into()), None)],
        scalar_overlays: vec!["ammo".into()],
        ..Default::default()
    };
    let meter = picks(&[("albedo", "constant_color"), ("self_illumination", "meter"), ("blend_mode", "additive")]);
    assert_eq!(family_for(RMSH, &meter), Ok(Family::Standard));
    assert!(approximations(&meter).is_empty());
    let made = stored(Family::Standard, &meter, &gauge, Chart::None);
    assert!(made.framed.is_empty(), "a meter's input is a value, not an image");
    let s = made.shader.self_illum.expect("self-illuminated");
    assert_eq!(s.frame, Some(h3_tags::shader::FrameInput::Ammo));
    assert_eq!((s.glow, s.color, s.colors[0], s.scalars[0], s.maps[0]), (Glow::Meter, [0.0, 1.0, 0.0, 1.0], [1.0, 0.0, 0.0, 1.0], 0.5, Some(map_key("p\\gauge"))));

    // A decal render method (`rmd `) on an object model (the drum's
    // `military_decals`) takes the decal family; a pick it does not draw
    // names its category.
    let picks_of = |v: &[(&str, &str)]| -> Picks { v.iter().map(|(c, o)| ((*c).to_owned(), (*o).to_owned())).collect() };
    let decal = picks_of(&[("albedo", "diffuse_only"), ("blend_mode", "alpha_blend"), ("bump_mapping", "leave"), ("tinting", "none")]);
    assert_eq!(family_for(RMD, &decal), Ok(Family::Decal));
    let tinted = picks_of(&[("albedo", "diffuse_only"), ("blend_mode", "alpha_blend"), ("bump_mapping", "leave"), ("tinting", "fixed")]);
    assert_eq!(family_for(RMD, &tinted), Err("tinting=fixed".to_owned()));
    // from_diffuse (the Chill sun ring): the albedo is the glow, so it keeps
    // no map and its colour and intensity are the shader's.
    let sun = Params {
        floats: vec![("self_illum_color".into(), [1.0, 0.5, 0.25, 1.0]), ("self_illum_intensity".into(), [2.0; 4])],
        textures: vec![("base_map".into(), Some("p\\ring".into()), None)],
        ..Default::default()
    };
    let from_diffuse = picks(&[("albedo", "default"), ("self_illumination", "from_diffuse"), ("blend_mode", "additive")]);
    assert_eq!(family_for(RMSH, &from_diffuse), Ok(Family::Standard));
    let made = stored(Family::Standard, &from_diffuse, &sun, Chart::None);
    let s = made.shader.self_illum.clone().expect("self-illuminated");
    assert_eq!((s.glow, s.color, s.intensity, s.maps), (Glow::FromDiffuse, [1.0, 0.5, 0.25, 1.0], 2.0, [None, None]));
    assert_eq!(h3_tags::shader::Halo3Shader::parse(&made.shader.to_bytes()), Some(made.shader));

    // alpha_test=multiply_map (a custom shader): the alpha test map and the
    // multiply map, each with its transform.
    let net = Params {
        floats: vec![("alpha_test_map".into(), [128.0, 128.0, 0.0, 0.0]), ("multiply_map".into(), [2.0, 2.0, 0.5, 0.0])],
        textures: vec![
            ("alpha_test_map".into(), Some("d\\net".into()), None),
            ("multiply_map".into(), Some("d\\canopy".into()), None),
        ],
        ..Default::default()
    };
    let cut = picks(&[("alpha_test", "multiply_map")]);
    assert_eq!(family_for(RMCS, &cut), Ok(Family::Standard));
    let c = stored(Family::Standard, &cut, &net, Chart::None);
    assert_eq!(c.shader.alpha_test, Some(Some(map_key("d\\net"))));
    assert_eq!((c.shader.alpha_multiply, c.shader.alpha_multiply_transform), (Some(map_key("d\\canopy")), [2.0, 2.0, 0.5, 0.0]));
    assert_eq!(c.shader.alpha_test_transform, [128.0, 128.0, 0.0, 0.0]);
    assert_eq!(c.bitmaps, ["d\\net", "d\\canopy"]);
    assert_eq!(c.shader.map_keys().count(), 2);
    // The simple test names no multiply map.
    assert_eq!(stored(Family::Standard, &picks(&[("alpha_test", "simple")]), &net, Chart::None).shader.alpha_multiply, None);
}

/// Kind 8 and linear scalar transitions carry the endpoints of a ramp
/// (docs/games/h3/materials.md, "Animated parameters").
#[test]
fn only_a_moving_linear_function_is_a_ramp() {
    let blob = |kind: u8, a: f32, b: f32| {
        let mut v = vec![kind, 0x34, 0, 0];
        v.extend_from_slice(&a.to_be_bytes());
        v.extend_from_slice(&b.to_be_bytes());
        v
    };
    let mut transition = blob(2, 1.0, 0.0);
    transition.resize(0x2c, 0);
    transition[0x1c..0x20].copy_from_slice(&12u32.to_be_bytes());
    transition[0x28..].copy_from_slice(&1.0f32.to_be_bytes());
    assert_eq!(ramp_of(&transition), Some((1.0, 0.0)));
    assert_eq!(ramp_of(&transition[..0x2b]), None, "truncated transition");
    transition[0x20] = 5;
    assert_eq!(ramp_of(&transition), None, "nonlinear transition");
    transition[0x20] = 0;
    transition[0x28..].copy_from_slice(&0.5f32.to_be_bytes());
    assert_eq!(ramp_of(&transition), None, "partial input interval");
    assert_eq!(ramp_of(&blob(8, 0.0, 10.0)), Some((0.0, 10.0)));
    assert_eq!(ramp_of(&blob(8, 1.0, -1.0)), Some((1.0, -1.0)));
    assert_eq!(ramp_of(&blob(8, 2.0, 2.0)), None, "equal values hold still");
    assert_eq!(ramp_of(&blob(1, 0.0, 1.0)), None, "a constant holds still");
    assert_eq!(ramp_of(&blob(3, 0.0, 1.0)), None, "no periodic payload");
    assert_eq!(ramp_of(&blob(8, f32::NAN, 1.0)), None);
    assert_eq!(ramp_of(&[8, 0, 0, 0, 0]), None, "short");
}

#[test]
fn only_a_scalar_unit_sawtooth_is_a_looping_ramp() {
    let mut saw = vec![3, 0x34, 0, 0];
    saw.extend_from_slice(&1.0f32.to_be_bytes());
    saw.resize(0x1c, 0);
    saw.extend_from_slice(&20u32.to_be_bytes());
    saw.extend_from_slice(&[6, 0xcd, 0xcd, 0xcd]);
    for value in [1.0f32, 0.0, 0.0, 1.0] {
        saw.extend_from_slice(&value.to_be_bytes());
    }
    assert_eq!(ramp_of(&saw), Some((1.0, 0.0)));
    assert_eq!(ramp_of(&saw[..0x33]), None);
    for (offset, byte) in [(2, 2), (0x1f, 16), (0x20, 2), (0x24, 0x40), (0x28, 0x3f), (0x2c, 0x3f), (0x30, 0)] {
        let mut other = saw.clone();
        other[offset] = byte;
        assert_eq!(ramp_of(&other), None, "changed byte {offset:#x}");
    }
}

#[test]
#[ignore = "reads the owner's Halo 3 disc"]
fn disc_narrows_plasma_noise_maps_scroll_in_opposite_directions() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("no Halo 3 disc");
        return;
    };
    let mut set = h3_map::disc::open_set(
        || std::fs::File::open(&path).map(std::io::BufReader::new),
        "chill",
    )
    .unwrap();
    for index in [8759, 8766] {
        let id = set.main.tag_id(index).unwrap();
        let m = read(&mut set.main, id).unwrap();
        let shader = stored(family(&m.picks).unwrap(), &m.picks, &m.params, Chart::Page(0)).shader;
        let back = Halo3Shader::parse(&shader.to_bytes()).unwrap();
        let glow = back.self_illum.unwrap();
        assert_eq!(glow.glow, h3_tags::shader::Glow::Plasma);
        assert_eq!(glow.scalars[3], 1.0, "Narrows' Y8 beam mask carries coverage in red");
        assert_eq!(glow.transforms, [[1.0, 1.0, 0.0, 1.0], [1.0, 1.0, 0.0, 0.0]]);
        assert_eq!(glow.animation, [[0.0; 3], [1.0, 0.0, 2.0], [0.0; 3], [0.0, 1.0, 1.0], [0.0; 3]]);
        assert_eq!(back.third, Some(h3_tags::shader::map_key(r"levels\solo\100_citadel\bitmaps\plasma_mask")));
    }
}

/// A Halo 3 colour function blob (big-endian, 0x34 bytes): `kind`, `count`
/// colours (words at +4, +8, +0x10) and the payload words from +0x20.
fn colour_blob(kind: u8, count: u8, colours: [u32; 3], payload: [u32; 5]) -> Vec<u8> {
    let mut b = vec![0u8; 0x34];
    b[0] = kind;
    b[1] = 0x34;
    b[2] = count;
    for (o, w) in [(4, colours[0]), (8, if count == 3 { colours[1] } else { 0 }), (0x10, colours[if count == 3 { 2 } else { 1 }])] {
        b[o..o + 4].copy_from_slice(&w.to_be_bytes());
    }
    b[0x1c..0x20].copy_from_slice(&0x14u32.to_be_bytes());
    for (k, w) in payload.iter().enumerate() {
        b[0x20 + 4 * k..0x24 + 4 * k].copy_from_slice(&w.to_be_bytes());
    }
    b
}

#[test]
fn a_colour_function_is_read_as_the_retail_blobs_are() {
    // chill's `channel_a` periodic blob: two colours 0xca3f00 and 0xff9e07,
    // wave 2 here, frequency 0.5, phase 0, minimum 0, maximum 1.
    let periodic = colour_blob(3, 2, [0x00ca3f00, 0x00ff9e07, 0], [2 << 24, 0.5f32.to_bits(), 0, 0, 1.0f32.to_bits()]);
    let ColourRead::Moves(f) = colour_fn(&periodic, "", 2.0) else { panic!("moves") };
    assert!(f.periodic);
    assert_eq!((f.wave, f.count, f.frequency, f.phase, f.from, f.to), (2, 2, 0.5, 0.0, 0.0, 1.0));
    assert_eq!(f.colours[0], [f32::from(0xcau8) / 255.0, f32::from(0x3fu8) / 255.0, 0.0]);
    assert_eq!(f.colours[1], [1.0, f32::from(0x9eu8) / 255.0, f32::from(7u8) / 255.0]);
    // A three-colour multi-spline over its period (type 8, one piece: the
    // identity, slope 1 and intercept 0, to the end of x).
    let ramp = colour_blob(8, 3, [0x00981111, 0x00080922, 0x0000ffff], [1, 0x0400_0000, 0x7f7f_ffff, 1.0f32.to_bits(), 0]);
    let ColourRead::Moves(r) = colour_fn(&ramp, "", 4.0) else { panic!("moves") };
    assert!(!r.periodic);
    assert_eq!((r.count, r.period, r.input, r.piece_count), (3, 4.0, 0, 1));
    assert_eq!(r.pieces[0], [f32::from_bits(0x7f7f_ffff), 1.0, 0.0]);
    assert_eq!(r.colours[2], [0.0, 1.0, 1.0]);
    // ghost_metal's occupied_boost: two pieces, flat to 0.475, then rising,
    // of an object function.
    let mut boost = vec![0u8; 0x44];
    boost[..0x34].copy_from_slice(&colour_blob(8, 2, [0, 0x00436fe9, 0], [2, 0x0400_00cd, 0x3ef3_3333, 0, 0]));
    for (k, w) in [0x0400_0000u32, 0x7f7f_ffff, 0x3ff3_cf3e, 0xbf67_9e7b].into_iter().enumerate() {
        boost[0x34 + 4 * k..0x38 + 4 * k].copy_from_slice(&w.to_be_bytes());
    }
    let ColourRead::Moves(b) = colour_fn(&boost, "occupied_boost", 0.0) else { panic!("moves") };
    assert_eq!((b.input, b.piece_count), (h3_tags::shader::FrameInput::OccupiedBoost as u8, 2));
    assert!((b.piece_at(0.25) - 0.0).abs() < 1e-6 && (b.piece_at(1.0) - 1.0).abs() < 1e-2);
    // The object's glow, speech and driver seat are inputs a draw can give;
    // a function with no value (the vehicle's engine power) is not.
    use h3_tags::shader::FrameInput;
    for (name, input) in [("random_glow", FrameInput::RandomGlow), ("talking", FrameInput::Talking), ("driver_seat_power", FrameInput::DriverSeatPower)] {
        let ColourRead::Moves(f) = colour_fn(&boost, name, 0.0) else { panic!("moves") };
        assert_eq!(f.input, input as u8, "{name}");
    }
    let ColourRead::Moves(e) = colour_fn(&boost, "engine_power", 0.0) else { panic!("moves") };
    assert_eq!(e.input, h3_tags::shader::INPUT_UNSEEN);
    // A weapon function a draw can give is its input.
    let ColourRead::Moves(heat) = colour_fn(&ramp, "heat", 0.0) else { panic!("moves") };
    assert_eq!(heat.input, h3_tags::shader::FrameInput::Heat as u8);
    // The object's vitalities are inputs a draw can give.
    let ColourRead::Moves(v) = colour_fn(&ramp, "shield_vitality", 0.0) else { panic!("moves") };
    assert_eq!(v.input, h3_tags::shader::FrameInput::ShieldVitality as u8);
    let ColourRead::Moves(v) = colour_fn(&ramp, "body_vitality", 0.0) else { panic!("moves") };
    assert_eq!(v.input, h3_tags::shader::FrameInput::BodyVitality as u8);
    // A transition of an object function: its shape, from and to
    // (plasma_pistol_display's meter_color_on).
    let transition = colour_blob(2, 2, [0x0022ff2b, 0, 0x00ff1315], [1 << 24, 0, 1.0f32.to_bits(), 0, 0]);
    let ColourRead::Moves(t) = colour_fn(&transition, "heat", 0.0) else { panic!("moves") };
    assert!(t.transition);
    assert_eq!((t.wave, t.from, t.to), (1, 0.0, 1.0));
    // A ramp with no period holds its first colour; a constant and a
    // one-colour graph hold still.
    assert_eq!(colour_fn(&ramp, "", 0.0), ColourRead::Still);
    assert_eq!(colour_fn(&colour_blob(1, 1, [0x00d9d9b0, 0, 0x00d9d9b0], [0; 5]), "", 10.0), ColourRead::Still);
    // A transition over time, and a type not read, are lost.
    assert_eq!(colour_fn(&colour_blob(2, 2, [1, 0, 2], [0; 5]), "", 1.0), ColourRead::Lost(ColourLost::Kind));
    assert_eq!(colour_fn(&colour_blob(5, 2, [1, 0, 2], [0; 5]), "heat", 1.0), ColourRead::Lost(ColourLost::Kind));
    assert_eq!(colour_fn(&[], "", 1.0), ColourRead::Still);
}

#[test]
fn a_standard_material_stores_its_detail_bump_parallax_and_animated_colours() {
    use h3_tags::shader::map_key;
    let detailed = picks(&[("bump_mapping", "detail"), ("parallax", "interpolated"), ("self_illumination", "3_channel_self_illum")]);
    let f = ColourFn { periodic: true, wave: 2, count: 2, period: 0.0, frequency: 0.5, phase: 0.0, from: 0.0, to: 1.0, colours: [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]], ..Default::default() };
    let params = Params {
        floats: vec![
            ("bump_detail_map".into(), [3.0, 4.0, 0.5, 0.25]),
            ("height_map".into(), [2.0, 2.0, 0.0, 0.0]),
            ("height_scale".into(), [0.02; 4]),
        ],
        textures: vec![
            ("bump_map".into(), Some("p\\bump".into()), None),
            ("bump_detail_map".into(), Some("p\\dbump".into()), Some(0)),
            ("height_map".into(), Some("p\\height".into()), Some(1)),
            ("self_illum_map".into(), Some("p\\illum".into()), None),
        ],
        colour_fns: vec![("channel_b".into(), f)],
        ..Default::default()
    };
    let made = stored(Family::Standard, &detailed, &params, Chart::None);
    let s = &made.shader;
    assert_eq!(s.detail_bump.map(|d| (d.map, d.transform)), Some((Some(map_key("p\\dbump")), [3.0, 4.0, 0.5, 0.25])));
    let p = s.parallax.expect("parallax");
    assert_eq!((p.map, p.transform, p.scale, p.interpolated), (Some(map_key("p\\height")), [2.0, 2.0, 0.0, 0.0], 0.02, true));
    assert_eq!(s.colour_fns, [None, Some(f), None], "channel_b is the second colour slot");
    assert!(made.bitmaps.contains(&"p\\dbump".to_owned()) && made.bitmaps.contains(&"p\\height".to_owned()));
    // Without the picks none is stored.
    let plain = stored(Family::Standard, &picks(&[]), &params, Chart::None);
    assert_eq!((plain.shader.detail_bump, plain.shader.parallax), (None, None));
    // The functions it could not read are the loss lines.
    let lost = Params { colour_lost: vec![("meter_color_on".into(), ColourLost::Input), ("x".into(), ColourLost::Kind)], ..Default::default() };
    assert_eq!(value_approximations(&lost), vec![COLOUR_LOSS_INPUT, COLOUR_LOSS_KIND]);
    assert!(value_approximations(&Params::default()).is_empty());
}

/// A decal's change_color (`mp_personal_decals`, the Spartan's and the
/// Elite's) and tinting=fully_modulated (`elite_inscriptions`, the
/// Scorpion's `no_step`) each draw: their own albedo option, the maps and
/// colours they read. Both together, and emblem_change_color, do not.
#[test]
fn a_decals_change_color_and_fully_modulated_tint_are_native() {
    use h3_tags::shader::Albedo;
    let params = Params {
        floats: vec![
            ("tint_color".into(), [0.85, 0.5, 0.25, 1.0]),
            ("intensity".into(), [2.0, 2.0, 2.0, 2.0]),
            ("change_color_map_xform".into(), [2.0, 2.0, 0.0, 0.0]),
        ],
        textures: vec![
            ("base_map".into(), Some("a\\base".into()), None),
            ("change_color_map".into(), Some("a\\cc".into()), Some(2)),
        ],
        ..Default::default()
    };
    let decal = |albedo: &str, tinting: &str| -> Picks {
        [("albedo", albedo), ("blend_mode", "alpha_blend"), ("bump_mapping", "leave"), ("tinting", tinting)]
            .iter()
            .map(|(c, o)| ((*c).to_owned(), (*o).to_owned()))
            .collect()
    };
    let change = decal("change_color", "none");
    assert_eq!(family_for(RMD, &change), Ok(Family::Decal));
    let s = stored(Family::Decal, &change, &params, Chart::None);
    assert_eq!((s.shader.albedo, s.shader.second), (Albedo::DecalChangeColor, Some(h3_tags::shader::map_key("a\\cc"))));
    assert_eq!(s.shader.second_transform, [2.0, 2.0, 0.0, 0.0]);
    let keys: Vec<u64> = s.shader.map_keys().collect();
    assert_eq!(keys, s.bitmaps.iter().map(|p| h3_tags::shader::map_key(p)).collect::<Vec<_>>(), "bitmaps in map_keys order");

    let tinted = decal("diffuse_only", "fully_modulated");
    assert_eq!(family_for(RMD, &tinted), Ok(Family::Decal));
    let s = stored(Family::Decal, &tinted, &params, Chart::None).shader;
    assert_eq!(s.albedo, Albedo::DecalFullyModulated);
    assert_eq!(s.albedo_color, [0.85, 0.5, 0.25, 1.0]);
    assert_eq!(s.mask_colors[0], [2.0; 4], "the intensity");

    let plain = stored(Family::Decal, &decal("diffuse_only", "none"), &params, Chart::None).shader;
    assert_eq!(plain.albedo, Albedo::Default);

    let both = decal("change_color", "fully_modulated");
    assert!(family_for(RMD, &both).is_err());
    assert_eq!(family_for(RMD, &decal("emblem_change_color", "none")), Err("albedo=emblem_change_color".into()));
    assert!(refusal_note("albedo=emblem_change_color").contains("emblem"));
    assert_eq!(refusal_note("albedo=palettized"), "");
}

#[test]
fn sky_detail_scrolls_follow_the_bound_layers_and_leave_static_masks_alone() {
    let params = Params {
        animated: vec![
            ("detail_map".into(), 5, [0.0, -1.0, 225.0]),
            ("detail_map2".into(), 6, [0.0, -1.0, 300.0]),
            ("detail_map_overlay".into(), 5, [0.0, 1.0, 22.0]),
            ("self_illum_map".into(), 6, [0.0, 1.0, 8.0]),
        ],
        ..Default::default()
    };
    for (option, period) in [("two_detail_black_point", 0.0), ("two_detail_overlay", 22.0)] {
        let sky = stored(Family::Standard, &picks(&[("albedo", option)]), &params, Chart::None).shader;
        let ramps = Halo3Shader::parse(&sky.to_bytes()).unwrap().scroll.unwrap();
        assert_eq!(ramps.map(|r| r[2]), [225.0, 0.0, 0.0, 300.0, period, 0.0]);
        assert_eq!(ramps[0][1], -1.0);
    }
}

/// A custom shader's albedo=waterfall: the mask, three layers, bump maps
/// in the slots the maths reads, the transparency weights and the layers'
/// scrolling ramps.
#[test]
fn a_waterfall_stores_its_layers_weights_and_scrolls() {
    use h3_tags::shader::Albedo;
    let params = Params {
        floats: vec![
            ("transparency_frothy_weight".into(), [0.8; 4]),
            ("transparency_base_weight".into(), [3.0; 4]),
            ("transparency_bias".into(), [-2.5; 4]),
            ("waterfall_layer0_xform".into(), [8.0, 1.2, 0.0, 0.0]),
        ],
        textures: vec![
            ("waterfall_base_mask".into(), Some("a\\mask".into()), None),
            ("waterfall_layer0".into(), Some("a\\diff".into()), Some(3)),
            ("waterfall_layer1".into(), Some("a\\diff".into()), None),
            ("waterfall_layer2".into(), Some("a\\spray".into()), None),
            ("bump_map".into(), Some("a\\bump".into()), None),
        ],
        animated: vec![
            ("waterfall_layer0".into(), 6, [0.0, 1.0, 4.0]),
            ("waterfall_layer2".into(), 5, [0.0, -1.0, 2.0]),
            ("self_illum_map".into(), 6, [0.0, 1.0, 9.0]),
        ],
        ..Default::default()
    };
    let over = picks(&[("albedo", "waterfall"), ("bump_mapping", "detail"), ("blend_mode", "alpha_blend")]);
    assert_eq!(family_for(RMCS, &over), Ok(Family::Standard));
    let s = stored(Family::Standard, &over, &params, Chart::None).shader;
    assert_eq!(s.albedo, Albedo::Waterfall);
    let key = |p: &str| Some(h3_tags::shader::map_key(p));
    assert_eq!((s.layers[0].maps[0], s.layers[0].maps[1], s.layers[0].maps[2]), (key("a\\mask"), key("a\\diff"), key("a\\bump")));
    assert_eq!((s.second, s.third), (key("a\\diff"), key("a\\spray")));
    assert_eq!(s.layers[0].transforms[1], [8.0, 1.2, 0.0, 0.0]);
    assert_eq!(&s.mask_colors[0][..3], &[0.8, 3.0, -2.5]);
    let scroll = s.scroll.expect("scrolls");
    assert_eq!((scroll[1], scroll[4], scroll[0]), ([0.0, 1.0, 4.0], [0.0, -1.0, 2.0], [0.0; 3]));
    // A waterfall that holds still stores no scroll.
    let still = Params { animated: Vec::new(), ..params };
    assert_eq!(stored(Family::Standard, &over, &still, Chart::None).shader.scroll, None);
    // The plasma's alpha mask map takes the third slot a waterfall uses.
    let clash = picks(&[("albedo", "waterfall"), ("self_illumination", "plasma")]);
    assert!(family_for(RMCS, &clash).is_err());
}

/// A monitor's base map is the texture camera's picture. What it names is
/// still stored, for when no camera is on.
#[test]
fn a_screen_says_which_of_its_maps_the_texture_camera_fills() {
    let on = |targets: &[(&str, i64)]| Params {
        textures: vec![
            ("base_map".into(), Some("p\\blank".into()), None),
            ("self_illum_map".into(), Some("p\\black".into()), None),
        ],
        targets: targets.iter().map(|&(name, mode)| (name.to_owned(), mode)).collect(),
        ..Default::default()
    };
    let screens = |family: Family, params: &Params| {
        let picks = if family == Family::Standard { picks(&[]) } else { halogram_picks(&[]) };
        let shader = stored(family, &picks, params, Chart::None).shader;
        assert_eq!(shader.layers[0].maps[0], Some(h3_tags::shader::map_key("p\\blank")));
        shader.screens
    };
    let monitor = on(&[("base_map", TEXTURE_CAMERA)]);
    assert_eq!(screens(Family::Standard, &monitor), [true, false]);
    assert!(value_approximations(&monitor).is_empty());
    let both = on(&[("base_map", TEXTURE_CAMERA), ("self_illum_map", TEXTURE_CAMERA)]);
    assert_eq!(screens(Family::Halogram, &both), [true, true]);
    let scope = on(&[("self_illum_map", SCOPE_CAMERA), ("base_map", SCOPE_CAMERA)]);
    assert_eq!(screens(Family::Halogram, &scope), [false, false]);
    assert_eq!(value_approximations(&scope), [SCOPE_LOSS]);
    let visor = on(&[("environment_map", TEXTURE_CAMERA), ("bump_map", 3)]);
    assert_eq!(screens(Family::Standard, &visor), [false, false]);
    assert_eq!(value_approximations(&visor), [SCREEN_LOSS, TARGET_LOSS]);
}
