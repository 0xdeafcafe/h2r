//! The family switch, the chart keys and the stored material: invented
//! picks and values only.

use super::*;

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
    // Detail bump and parallax draw as plain bump and flat, named.
    assert!(approximations(&picks(&[])).is_empty());
    for (c, o) in [("bump_mapping", "detail"), ("parallax", "simple"), ("parallax", "interpolated")] {
        assert_eq!(family(&picks(&[(c, o)])), Ok(Family::Standard), "{c}={o}");
        assert_eq!(approximations(&picks(&[(c, o)])).len(), 1, "{c}={o}");
    }
    for (c, o) in [
        ("albedo", "two_detail"),
        ("alpha_test", "simple"),
        ("self_illumination", "simple"),
        ("blend_mode", "alpha_blend"),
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
    assert_eq!(k.group, tags::h3_shader::GROUP);
    assert_eq!(k.path, "halo3\\levels\\multi\\guardian\\shaders\\wall@page0");
    assert_eq!(Chart::split(&k.path), Some(("halo3\\levels\\multi\\guardian\\shaders\\wall", Chart::Page(0))));
    assert_eq!(Chart::split("a\\b@vertex"), Some(("a\\b", Chart::None)));
    assert_eq!(Chart::split("a\\b@page12"), Some(("a\\b", Chart::Page(12))));
    assert_eq!(Chart::split("a\\b"), None);
    assert_eq!(Chart::split("a\\b@pagex"), None);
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
    };
    let s = stored(Family::Standard, &picks(&[]), &params, Chart::Page(0));
    assert_eq!(s.shader.page, Some(0));
    assert!(s.shader.bump);
    assert_eq!(s.shader.albedo_color, [0.5, 0.6, 0.7, 1.0]);
    assert_eq!(s.shader.diffuse_coefficient, 0.8);
    assert_eq!(s.shader.transforms, [[2.0, 3.0, 0.25, 0.5], [16.0, 16.0, 0.0, 0.0], [4.0, 4.0, 0.0, 0.0]]);
    assert_eq!(s.bitmaps, [Some("a\\base".into()), Some("a\\detail".into()), Some("a\\bump".into())]);
    // The maps by their texture pack keys, never as tags.
    assert_eq!(s.shader.maps, ["a\\base", "a\\detail", "a\\bump"].map(|p| Some(tags::h3_shader::map_key(p))));
    let detail = stored(Family::Standard, &picks(&[("bump_mapping", "detail")]), &params, Chart::None);
    assert!(detail.shader.bump && detail.bitmaps[2].is_some(), "detail bump draws its bump_map");

    // bump_mapping=off: no bump map, whatever the template samples.
    let off = stored(Family::Standard, &picks(&[("bump_mapping", "off")]), &params, Chart::None);
    assert!(!off.shader.bump);
    assert_eq!(off.shader.page, None);
    assert_eq!(off.bitmaps[2], None);
    assert_eq!(off.shader.maps[2], None);
    // No values: the defaults (identity transforms, white, coefficient 1).
    let bare = stored(Family::Standard, &picks(&[]), &Params::default(), Chart::None);
    assert_eq!(bare.shader, Halo3Shader { bump: true, ..Default::default() });
}
